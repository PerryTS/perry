//! Dev command - watch TypeScript source and auto-recompile on changes.
//!
//! Usage:
//!   perry dev src/main.ts
//!   perry dev src/server.ts --watch extra/dir -- --port 8080
//!
//! Watches the project tree (rooted at the nearest `package.json` / `perry.toml`,
//! or the entry's parent directory), recompiles on any `.ts` / `.tsx` / `.json`
//! / `.toml` change, kills the previous child process, and relaunches the new
//! binary. Events are debounced over a short window so editor "save storms"
//! trigger a single rebuild.
//!
//! It runs the pipeline of `perry compile` and relies on Perry's auto-optimize
//! library cache for speed.
//!
//! A `perry dev` session keeps what collecting each module read, and the lowered
//! and transformed module. A rebuild takes both over where every question the work
//! asked, of the files and of the rest of the program, has the same answer
//! (`compile/dev_session.rs`). Files are compared by content, so timestamp-only
//! touches and git checkouts redo nothing. Per-module objects are reused from
//! disk. Parsed files are not kept, but where the program is too large for a
//! session (`compile/parse_cache.rs`). Set `PERRY_DEV_VERBOSE=1` to print per
//! rebuild what was taken over and how many files were parsed.

use anyhow::{Result, anyhow};
use clap::Args;
use console::style;
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::compile::{CompileArgs, DevSession, verify_requested};
use crate::OutputFormat;

/// How long to wait after the first event before triggering a rebuild,
/// so that a burst of save events collapses into one build.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Directory names that are never watched and never trigger rebuilds.
const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    ".git",
    "dist",
    "build",
    ".perry-dev",
    // The default cache dir is now `node_modules/.cache/perry`, already
    // covered by the `node_modules` entry above. Kept so a legacy
    // `.perry-cache/` dir (or a `--cache-dir .perry-cache` override) still
    // never triggers a rebuild.
    ".perry-cache",
];

/// File extensions whose changes should trigger a rebuild.
const TRIGGER_EXTS: &[&str] = &["ts", "tsx", "mts", "cts", "json", "toml"];

#[derive(Args, Debug)]
#[command(after_help = "\
Examples:
  perry dev src/main.ts
  perry dev src/server.ts -- --port 3000")]
pub struct DevArgs {
    /// The TypeScript file the program starts with
    pub input: PathBuf,

    /// Where to write the program (default: .perry-dev/<name>)
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<PathBuf>,

    /// Another directory to watch (repeatable, or comma-separated)
    #[arg(long, value_delimiter = ',', value_name = "DIR")]
    pub watch: Vec<PathBuf>,

    /// Rebuild for each line on standard input instead of watching files, and
    /// launch nothing (for tests and measurements)
    #[arg(long, hide = true)]
    pub rebuild_on_stdin: bool,

    /// Arguments for the program, after --
    #[arg(last = true)]
    pub child_args: Vec<String>,
}

pub fn run(args: DevArgs, quiet: bool, use_color: bool, verbose: u8) -> Result<()> {
    let input = args
        .input
        .canonicalize()
        .map_err(|e| anyhow!("cannot resolve entry '{}': {}", args.input.display(), e))?;
    if !input.is_file() {
        return Err(anyhow!("entry is not a file: {}", input.display()));
    }
    if input.extension().and_then(|e| e.to_str()) != Some("ts") {
        return Err(anyhow!("entry must be a .ts file: {}", input.display()));
    }

    let output_path = resolve_output(&args.output, &input)?;
    super::compile::use_dev_budget();

    let entry_dir = input
        .parent()
        .ok_or_else(|| anyhow!("entry has no parent directory"))?
        .to_path_buf();
    let project_root = find_project_root(&entry_dir);

    let mut watch_roots = vec![project_root.clone()];
    for extra in &args.watch {
        match extra.canonicalize() {
            Ok(p) => watch_roots.push(p),
            Err(e) => eprintln!(
                "{} skipping --watch {}: {}",
                paint("!", "yellow", use_color),
                extra.display(),
                e
            ),
        }
    }

    print_banner(&project_root, &input, &output_path, &watch_roots, use_color);

    // Kept alive across rebuilds, so that unchanged files skip parse+lower on
    // the hot path. See module-level docs for details.
    let mut session = DevSession::new();
    let verbose_cache = std::env::var("PERRY_DEV_VERBOSE").ok().as_deref() == Some("1");

    // The child writes its State values here; rebuild restarts read them back.
    // A new dev session starts from a clean slate.
    let state_file = output_path.with_extension("state");
    let _ = std::fs::remove_file(&state_file);

    if args.rebuild_on_stdin {
        let mut build = || {
            let started = Instant::now();
            let built = build_once(
                &input,
                &output_path,
                verbose,
                &mut session,
                quiet,
                verbose_cache,
                use_color,
            );
            let ms = started.elapsed().as_millis();
            match built {
                Ok(()) => println!("rebuilt in {ms}ms"),
                Err(error) => println!("build failed in {ms}ms: {error:#}"),
            }
        };
        build();
        for line in std::io::stdin().lines() {
            line?;
            build();
        }
        return Ok(());
    }

    // Initial build + spawn.
    let mut child: Option<Child> = match build_once(
        &input,
        &output_path,
        verbose,
        &mut session,
        quiet,
        verbose_cache,
        use_color,
    ) {
        Ok(()) => spawn_child(&output_path, &args.child_args, &state_file, use_color).ok(),
        Err(e) => {
            eprintln!(
                "{} initial build failed: {:#}",
                paint("✗", "red", use_color),
                e
            );
            eprintln!("  {}", paint("waiting for changes...", "dim", use_color));
            None
        }
    };

    // Set up the watcher. Events arrive on `rx`.
    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher =
        notify::recommended_watcher(tx).map_err(|e| anyhow!("failed to create watcher: {}", e))?;
    for root in &watch_roots {
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(|e| anyhow!("failed to watch {}: {}", root.display(), e))?;
    }

    // Main loop: wait for relevant change, debounce, rebuild, relaunch.
    loop {
        // Block until something happens.
        let first = match rx.recv() {
            Ok(ev) => ev,
            Err(_) => break, // sender dropped; exit cleanly
        };
        if !is_relevant(&first, &watch_roots) {
            continue;
        }

        // Debounce: swallow any follow-up events within DEBOUNCE.
        let deadline = Instant::now() + DEBOUNCE;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match rx.recv_timeout(remaining) {
                Ok(_) => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    cleanup_child(&mut child);
                    return Ok(());
                }
            }
        }

        eprintln!(
            "{} change detected — rebuilding...",
            paint("⟳", "yellow", use_color)
        );

        // Kill any running child before we rebuild — the binary file is about
        // to be overwritten and a running child would block the link step on
        // some OSes (and race on all of them).
        cleanup_child(&mut child);

        let started = Instant::now();
        match build_once(
            &input,
            &output_path,
            verbose,
            &mut session,
            quiet,
            verbose_cache,
            use_color,
        ) {
            Ok(()) => {
                let ms = started.elapsed().as_millis();
                eprintln!("{} rebuilt in {}ms", paint("✓", "green", use_color), ms);
                match spawn_child(&output_path, &args.child_args, &state_file, use_color) {
                    Ok(c) => child = Some(c),
                    Err(e) => {
                        eprintln!("{} failed to launch: {:#}", paint("✗", "red", use_color), e)
                    }
                }
            }
            Err(e) => {
                eprintln!("{} build failed: {:#}", paint("✗", "red", use_color), e);
                eprintln!(
                    "  {}",
                    paint("waiting for next change...", "dim", use_color)
                );
            }
        }
    }

    cleanup_child(&mut child);
    Ok(())
}

fn resolve_output(output: &Option<PathBuf>, input: &Path) -> Result<PathBuf> {
    if let Some(o) = output {
        return Ok(o.clone());
    }
    let cwd = std::env::current_dir().map_err(|e| anyhow!("cannot read cwd: {}", e))?;
    let dir = cwd.join(".perry-dev");
    std::fs::create_dir_all(&dir).map_err(|e| anyhow!("cannot create {}: {}", dir.display(), e))?;
    let stem = input.file_stem().and_then(|s| s.to_str()).unwrap_or("app");
    Ok(dir.join(stem))
}

fn find_project_root(start: &Path) -> PathBuf {
    let mut cur = start.to_path_buf();
    loop {
        if cur.join("package.json").is_file() || cur.join("perry.toml").is_file() {
            return cur;
        }
        if !cur.pop() {
            return start.to_path_buf();
        }
    }
}

/// Decide whether a raw watcher event should trigger a rebuild. We accept
/// modify/create/remove events on files whose extension is in `TRIGGER_EXTS`
/// and whose path below a watched directory traverses no ignored one: the
/// project itself may lie in a directory named `build`.
fn is_relevant(res: &notify::Result<Event>, watch_roots: &[PathBuf]) -> bool {
    let event = match res {
        Ok(e) => e,
        Err(_) => return false,
    };
    match event.kind {
        EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_) => {}
        _ => return false,
    }
    event.paths.iter().any(|path| {
        let mut below = watch_roots
            .iter()
            .filter_map(|root| path.strip_prefix(root).ok())
            .peekable();
        if below.peek().is_none() {
            return is_trigger_path(path);
        }
        below.any(is_trigger_path)
    })
}

fn is_trigger_path(path: &Path) -> bool {
    for comp in path.components() {
        if let Component::Normal(name) = comp
            && let Some(s) = name.to_str()
            && IGNORED_DIRS.contains(&s)
        {
            return false;
        }
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => TRIGGER_EXTS.contains(&ext),
        None => false,
    }
}

fn build_once(
    input: &Path,
    output: &Path,
    verbose: u8,
    session: &mut DevSession,
    quiet: bool,
    verbose_cache: bool,
    use_color: bool,
) -> Result<()> {
    let args = compile_args(input, output, quiet);
    session.parse_cache().reset_counters();
    let result = super::compile::run_in_session(args, session, OutputFormat::Text, true, verbose);
    let summary = session.summary().filter(|_| verbose_cache);
    if let Some(summary) = summary {
        eprintln!("  {} session: {summary}", paint("•", "dim", use_color));
    }
    let compiled = result.as_ref().is_ok_and(|built| {
        built
            .codegen_cache_stats
            .is_none_or(|(_, misses, ..)| misses > 0)
    });
    if compiled {
        session.return_freed_once();
    }
    if let Some(large) = session.forget_if_large() {
        eprintln!("  {} {large}", paint("•", "dim", use_color));
    }
    let result = result?;
    if verify_requested() {
        verify(input, output, session, quiet, verbose)?;
    }
    if verbose_cache {
        let parse_cache = session.parse_cache();
        let hits = parse_cache.hits();
        let misses = parse_cache.misses();
        let total = hits + misses;
        if total > 0 {
            eprintln!(
                "  {} parse cache: {}/{} hit ({} miss)",
                paint("•", "dim", use_color),
                hits,
                total,
                misses
            );
        }
        if let Some((h, m, _stores, _errs)) = result.codegen_cache_stats {
            let total = h + m;
            if total > 0 {
                eprintln!(
                    "  {} codegen cache: {}/{} hit ({} miss)",
                    paint("•", "dim", use_color),
                    h,
                    total,
                    m
                );
            }
        }
    }
    Ok(())
}

/// `PERRY_DEV_VERIFY`: build once more with nothing kept, in memory or on
/// disk, and fail when the program is another one.
fn verify(
    input: &Path,
    output: &Path,
    session: &DevSession,
    quiet: bool,
    verbose: u8,
) -> Result<()> {
    let of_session = output.with_extension("session");
    std::fs::rename(output, &of_session)?;
    let mut args = compile_args(input, output, quiet);
    args.no_cache = true;
    let mut full = DevSession::for_one_build();
    super::compile::run_in_session(args, &mut full, OutputFormat::Text, true, verbose)?;
    super::compile::compare_units(session, &full)?;
    if std::fs::read(output)? != std::fs::read(&of_session)? {
        return Err(anyhow!(
            "dev session: {} differs from a full build ({})",
            of_session.display(),
            output.display()
        ));
    }
    eprintln!("dev session verified: the program is the one of a full build");
    std::fs::remove_file(&of_session)?;
    Ok(())
}

fn compile_args(input: &Path, output: &Path, quiet: bool) -> CompileArgs {
    CompileArgs {
        define: Vec::new(),
        source_root: None,
        source_root_target: None,
        macro_import_stack: Vec::new(),
        quiet,
        input: input.to_path_buf(),
        output: Some(output.to_path_buf()),
        keep_intermediates: false,
        print_hir: false,
        emit_intents: None,
        emit_types: None,
        intents_format: Default::default(),
        no_link: false,
        no_codegen: false,
        enable_wasm_runtime: false,
        target: None,
        platform: super::compile::JavaScriptPlatform::Node,
        libc: None,
        march: None,
        app_bundle_id: None,
        output_type: "executable".to_string(),
        unloadable_image: false,
        native_class_id_start: None,
        native_browser_code_type: None,
        host_surface: Vec::new(),
        native_class_id_limit: None,
        native_class_id_receipt: None,
        native_dynamic_layouts: false,
        native_layout_worker_rows: 0,
        native_layout_worker_families: 0,
        native_layout_bands: None,
        native_worker_image: false,
        bundle_extensions: None,
        embed: Vec::new(),
        sea: false,
        bunfs_root: None,
        asset_module: Vec::new(),
        module_alias: Vec::new(),
        type_check: false,
        minify: false,
        brotli: false,
        wasi_preview: None,
        features: None,
        enable_geisterhand: false,
        geisterhand_port: None,
        minimal_stdlib: false,
        no_auto_optimize: false,
        debug_symbols: false,
        native_debug: false,
        native_sanitize: None,
        // The save-to-restart time is what `perry dev` is for.
        debug: true,
        report_size: false,
        record_function_order: false,
        function_order: None,
        function_source: None,
        no_cache: false,
        // `perry dev` has no `--cache-dir` flag of its own; the resolver
        // still honors `PERRY_CACHE_DIR` / perry.toml `[perry] cacheDir` /
        // package.json `perry.cacheDir`.
        cache_dir: None,
        fast_math: false,
        facts: None,
        facts_budget: None,
        facts_memory: None,
        facts_stop_at: None,
        facts_list_unknown: false,
        allow_computed_proto_writes: false,
        allow_computed_builtin_writes: false,
        fp_contract: None,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        explain_lowering: false,
        typed_feedback_profile: None,
        typed_feedback_sites: None,
        opt_report: None,
        statepoint_report: None,
        emit_attest: false,
        emit_sandbox: false,
        lockdown: false,
        strict_dynamic_import: false,
        strict_unimplemented: false,
        min_windows_version: "10".to_string(),
        windows_subsystem: "auto".to_string(),
        // Phase 2 v7: harmonyos signing flags. `perry dev` is the watch
        // mode for local iteration; unsigned HAPs are fine, fall through
        // to env / saved config.
        p12_keystore: None,
        p12_password: None,
        harmonyos_cert: None,
        harmonyos_profile: None,
        harmonyos_key_alias: None,
        skip_swift_build: false,
        trace: None,
        focus: None,
    }
}

fn spawn_child(
    bin: &Path,
    child_args: &[String],
    state_file: &Path,
    use_color: bool,
) -> Result<Child> {
    eprintln!(
        "{} launching {}",
        paint("▶", "cyan", use_color),
        bin.display()
    );
    let mut command = Command::new(bin);
    // The debug build's own settings must not reach the program.
    crate::commands::compile::detach_program(&mut command);
    command
        .args(child_args)
        .env("PERRY_DEV_STATE", state_file)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| anyhow!("failed to spawn {}: {}", bin.display(), e))
}

fn cleanup_child(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn print_banner(
    project_root: &Path,
    input: &Path,
    output: &Path,
    watch_roots: &[PathBuf],
    use_color: bool,
) {
    eprintln!(
        "{} {} watching {}",
        paint("●", "cyan", use_color),
        paint("perry dev", "bold", use_color),
        project_root.display()
    );
    eprintln!("  entry:  {}", input.display());
    eprintln!("  output: {}", output.display());
    if watch_roots.len() > 1 {
        for extra in &watch_roots[1..] {
            eprintln!("  watch:  {}", extra.display());
        }
    }
    eprintln!();
}

fn paint(s: &str, color: &str, enabled: bool) -> String {
    if !enabled {
        return s.to_string();
    }
    let styled = match color {
        "red" => style(s).red().bold(),
        "green" => style(s).green().bold(),
        "yellow" => style(s).yellow().bold(),
        "cyan" => style(s).cyan().bold(),
        "dim" => style(s).dim(),
        "bold" => style(s).bold(),
        _ => style(s),
    };
    styled.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, DataChange, ModifyKind, RemoveKind};
    use std::fs;

    fn ev(kind: EventKind, path: &str) -> notify::Result<Event> {
        Ok(Event::new(kind).add_path(PathBuf::from(path)))
    }

    fn is_relevant(res: &notify::Result<Event>) -> bool {
        super::is_relevant(res, &[])
    }

    #[test]
    fn trigger_path_accepts_ts_family() {
        assert!(is_trigger_path(Path::new("src/main.ts")));
        assert!(is_trigger_path(Path::new("src/App.tsx")));
        assert!(is_trigger_path(Path::new("src/lib.mts")));
        assert!(is_trigger_path(Path::new("src/lib.cts")));
        assert!(is_trigger_path(Path::new("package.json")));
        assert!(is_trigger_path(Path::new("perry.toml")));
    }

    #[test]
    fn trigger_path_rejects_other_extensions() {
        assert!(!is_trigger_path(Path::new("src/main.js")));
        assert!(!is_trigger_path(Path::new("README.md")));
        assert!(!is_trigger_path(Path::new("image.png")));
        assert!(!is_trigger_path(Path::new("no_extension")));
    }

    #[test]
    fn trigger_path_rejects_ignored_dirs() {
        assert!(!is_trigger_path(Path::new("node_modules/pkg/index.ts")));
        assert!(!is_trigger_path(Path::new("target/debug/build.ts")));
        assert!(!is_trigger_path(Path::new(".git/HEAD.ts")));
        assert!(!is_trigger_path(Path::new("project/dist/out.ts")));
        assert!(!is_trigger_path(Path::new(".perry-dev/app.ts")));
        assert!(!is_trigger_path(Path::new(".perry-cache/x.ts")));
        assert!(!is_trigger_path(Path::new("a/build/b/c.ts")));
    }

    #[test]
    fn relevant_accepts_modify_create_remove_of_ts() {
        assert!(is_relevant(&ev(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            "src/main.ts"
        )));
        assert!(is_relevant(&ev(
            EventKind::Create(CreateKind::File),
            "src/new.ts"
        )));
        assert!(is_relevant(&ev(
            EventKind::Remove(RemoveKind::File),
            "src/gone.ts"
        )));
    }

    #[test]
    fn relevant_rejects_non_trigger_paths_and_kinds() {
        assert!(!is_relevant(&ev(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            "src/main.js"
        )));
        assert!(!is_relevant(&ev(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            "node_modules/x.ts"
        )));
        assert!(!is_relevant(&ev(
            EventKind::Access(notify::event::AccessKind::Read),
            "src/main.ts"
        )));
        assert!(!is_relevant(&Err(notify::Error::generic("boom"))));
    }

    #[test]
    fn only_the_path_below_a_watched_directory_is_ignored() {
        let roots = ["/x/build/app", "/x/dist"].map(PathBuf::from);
        let relevant = |path: &str| {
            let modify = EventKind::Modify(ModifyKind::Data(DataChange::Content));
            super::is_relevant(&ev(modify, path), &roots)
        };
        assert!(relevant("/x/build/app/src/main.ts"));
        assert!(relevant("/x/dist/shared.ts"));
        assert!(!relevant("/x/build/app/build/main.ts"));
        assert!(!relevant("/x/build/app/node_modules/pkg/index.ts"));
        assert!(!relevant("/x/dist/target/shared.ts"));
    }

    #[test]
    fn project_root_finds_package_json() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let nested = root.join("a").join("b").join("c");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        assert_eq!(find_project_root(&nested), root);
    }

    #[test]
    fn project_root_finds_perry_toml() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let nested = root.join("src");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("perry.toml"), "").unwrap();
        assert_eq!(find_project_root(&nested), root);
    }

    #[test]
    fn project_root_falls_back_to_start_when_no_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let start = tmp.path().canonicalize().unwrap().join("lonely");
        fs::create_dir_all(&start).unwrap();
        assert_eq!(find_project_root(&start), start);
    }
}
