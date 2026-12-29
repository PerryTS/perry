//! Doc-example test harness.
//!
//! Discovers `.ts` files under `docs/examples/`, compiles each with `perry`,
//! runs the resulting binary (with `PERRY_UI_TEST_MODE=1` for UI examples),
//! and reports pass/fail. Optionally diffs stdout against `_expected/*.stdout`.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use clap::Parser;
use serde::Serialize;

mod image_diff;
mod lint;
#[cfg(test)]
mod tests;

#[derive(Parser, Debug)]
#[command(name = "doc-tests", about = "Perry documentation-example test harness")]
struct Cli {
    /// Only run examples whose relative path contains this substring.
    #[arg(long)]
    filter: Option<String>,

    /// Skip examples whose relative path contains any of these substrings.
    /// Repeat the flag to exclude multiple paths.
    #[arg(long)]
    filter_exclude: Vec<String>,

    /// Write a JSON report to this path.
    #[arg(long)]
    json: Option<PathBuf>,

    /// Emit verbose per-example progress to stderr.
    #[arg(long, short)]
    verbose: bool,

    /// Override the perry binary to use (defaults to `./target/release/perry`).
    #[arg(long)]
    perry: Option<PathBuf>,

    /// Override the docs/examples root (defaults to `./docs/examples`).
    #[arg(long)]
    examples_dir: Option<PathBuf>,

    /// Skip compiling; rerun against binaries already in the out dir.
    #[arg(long)]
    no_compile: bool,

    /// Regenerate screenshot baselines for this host OS instead of diffing.
    #[arg(long)]
    bless: bool,

    /// Instead of running examples, scan the given markdown directory and
    /// report fenced `typescript` blocks that are neither `{{#include}}`
    /// directives nor annotated with `,no-test`.
    #[arg(long)]
    lint: Option<PathBuf>,

    /// Skip the host-platform run phase; only run the `targets:` cross-compile.
    #[arg(long)]
    xcompile_only: bool,

    /// Skip the `targets:` cross-compile phase entirely.
    #[arg(long)]
    skip_xcompile: bool,

    /// Restrict the cross-compile phase to just these targets (comma-separated).
    /// Each must still appear in an example's banner `targets:` list —
    /// this acts as an include-filter on top of the banner. `web` needs a perry
    /// built with `target-wasi` and is compiled only when asked for here. A banner
    /// `web` is compiled for each of `web` and `web-legacy` named here.
    #[arg(long, value_delimiter = ',')]
    xcompile_only_target: Vec<String>,
}

#[derive(Serialize, Debug, Clone)]
struct ExampleReport {
    file: String,
    kind: ExampleKind,
    status: Status,
    detail: String,
    duration_ms: u128,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pass,
    CompileFail,
    RunFail,
    StdoutDiff,
    ScreenshotDiff,
    Timeout,
    Skip,
    Blessed,
    CrossCompilePass,
    CrossCompileFail,
    CrossCompileSkip,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ExampleKind {
    Ui,
    Runtime,
}

#[derive(Serialize, Debug)]
struct FullReport {
    total: usize,
    passed: usize,
    failed: usize,
    skipped: usize,
    host_platform: &'static str,
    results: Vec<ExampleReport>,
}

fn main() {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("doc-tests: fatal: {e:#}");
            std::process::exit(2);
        }
    }
}

fn run(cli: &Cli) -> Result<i32> {
    let repo_root = find_repo_root()?;

    if let Some(lint_dir) = &cli.lint {
        return run_lint(lint_dir);
    }

    let examples_dir = cli
        .examples_dir
        .clone()
        .unwrap_or_else(|| repo_root.join("docs/examples"));
    let perry_bin = cli.perry.clone().unwrap_or_else(|| {
        repo_root.join(if cfg!(windows) {
            "target/release/perry.exe"
        } else {
            "target/release/perry"
        })
    });

    if !examples_dir.is_dir() {
        return Err(anyhow!(
            "examples directory not found: {}",
            examples_dir.display()
        ));
    }
    if !cli.no_compile && !perry_bin.is_file() {
        return Err(anyhow!(
            "perry binary not found at {} — run `cargo build --release -p perry` first",
            perry_bin.display()
        ));
    }

    let host = host_platform();
    let out_dir = repo_root.join("target/perry-doc-tests");
    std::fs::create_dir_all(&out_dir).ok();

    let examples = discover_examples(&examples_dir)?;
    let mut results = Vec::with_capacity(examples.len());

    for ex in examples {
        let rel = pathdiff(&examples_dir, &ex.path);
        if let Some(f) = &cli.filter
            && !rel.contains(f)
        {
            continue;
        }
        if cli.filter_exclude.iter().any(|f| rel.contains(f)) {
            continue;
        }

        if !cli.xcompile_only {
            if !ex.platforms.contains(host) {
                results.push(ExampleReport {
                    file: rel.clone(),
                    kind: ex.kind,
                    status: Status::Skip,
                    detail: format!("platform `{host}` not listed in banner"),
                    duration_ms: 0,
                });
            } else {
                let started = Instant::now();
                if cli.verbose {
                    eprintln!("[run] {rel}");
                }
                let mut report = run_one(
                    &ex,
                    &rel,
                    &Run {
                        examples_dir: &examples_dir,
                        perry_bin: &perry_bin,
                        out_dir: &out_dir,
                        no_compile: cli.no_compile,
                        host,
                        bless: cli.bless,
                    },
                );
                report.duration_ms = started.elapsed().as_millis();
                if cli.verbose {
                    eprintln!("   -> {:?} ({} ms)", report.status, report.duration_ms);
                }
                results.push(report);
            }
        }

        if cli.skip_xcompile {
            continue;
        }

        // Cross-compile phase: for each extra target listed in the banner,
        // invoke `perry compile --target <t>` and check exit + artifact. No
        // execution — this catches drift in platform-specific code paths.
        let targets = ex
            .targets
            .iter()
            .flat_map(|banner| xcompile_targets(banner, &cli.xcompile_only_target));
        for target in targets {
            if web_not_asked(target, &cli.xcompile_only_target) {
                continue;
            }
            if !cli.xcompile_only_target.is_empty()
                && !cli.xcompile_only_target.iter().any(|t| t == target)
            {
                continue;
            }
            if let Some(reason) = target_buildable_reason(target, host) {
                results.push(ExampleReport {
                    file: rel.clone(),
                    kind: ex.kind,
                    status: Status::CrossCompileSkip,
                    detail: format!("target=`{target}`: {reason}"),
                    duration_ms: 0,
                });
                continue;
            }
            if is_widget_target(target) && ex.widget_bundle_id.is_none() {
                results.push(ExampleReport {
                    file: rel.clone(),
                    kind: ex.kind,
                    status: Status::CrossCompileSkip,
                    detail: format!(
                        "target=`{target}`: widget target requires \
                         // widget-bundle-id: <com.example.id> banner directive"
                    ),
                    duration_ms: 0,
                });
                continue;
            }
            let started = Instant::now();
            if cli.verbose {
                eprintln!("[xcompile] {rel} --target {target}");
            }
            let mut report = cross_compile_one(
                &ex,
                &rel,
                &perry_bin,
                &out_dir,
                target,
                ex.widget_bundle_id.as_deref(),
            );
            report.duration_ms = started.elapsed().as_millis();
            if cli.verbose {
                eprintln!("   -> {:?} ({} ms)", report.status, report.duration_ms);
            }
            results.push(report);
        }
    }

    if cli.xcompile_only && results.is_empty() {
        eprintln!(
            "--xcompile-only selected no examples; check --xcompile-only-target and the banners"
        );
        return Ok(1);
    }

    let (passed, failed, skipped) = count(&results);
    let total = results.len();
    print_summary(total, passed, failed, skipped, &results);

    if let Some(path) = &cli.json {
        let full = FullReport {
            total,
            passed,
            failed,
            skipped,
            host_platform: host,
            results: results.clone(),
        };
        let contents = serde_json::to_string_pretty(&full).context("serializing JSON report")?;
        std::fs::write(path, contents).context("writing JSON report")?;
    }

    Ok(if failed == 0 { 0 } else { 1 })
}

fn run_lint(dir: &Path) -> Result<i32> {
    let violations = lint::run(dir)?;
    if violations.is_empty() {
        println!("lint: {} ok — no untagged typescript fences", dir.display());
        return Ok(0);
    }
    println!(
        "lint: {} untagged typescript fence(s) in {}:",
        violations.len(),
        dir.display()
    );
    for v in &violations {
        println!("  {}:{} `{}`", v.file.display(), v.line, v.fence);
        if !v.first_body_line.is_empty() {
            println!("    | {}", v.first_body_line);
        }
    }
    println!();
    println!(
        "Each fence must either be a pure `{{{{#include ...}}}}` directive or declare \
         `typescript,no-test` to opt out of compile-testing.",
    );
    Ok(1)
}

fn count(results: &[ExampleReport]) -> (usize, usize, usize) {
    let mut passed = 0;
    let mut failed = 0;
    let mut skipped = 0;
    for r in results {
        match r.status {
            Status::Pass | Status::Blessed | Status::CrossCompilePass => passed += 1,
            Status::Skip | Status::CrossCompileSkip => skipped += 1,
            _ => failed += 1,
        }
    }
    (passed, failed, skipped)
}

fn print_summary(
    total: usize,
    passed: usize,
    failed: usize,
    skipped: usize,
    results: &[ExampleReport],
) {
    for r in results {
        let tag = match r.status {
            Status::Pass => "PASS",
            Status::Blessed => "BLESSED",
            Status::CompileFail => "COMPILE_FAIL",
            Status::RunFail => "RUN_FAIL",
            Status::StdoutDiff => "STDOUT_DIFF",
            Status::ScreenshotDiff => "SCREENSHOT_DIFF",
            Status::Timeout => "TIMEOUT",
            Status::Skip => "SKIP",
            Status::CrossCompilePass => "XCOMPILE_PASS",
            Status::CrossCompileFail => "XCOMPILE_FAIL",
            Status::CrossCompileSkip => "XCOMPILE_SKIP",
        };
        println!("{tag:<13} {} ({} ms)  {}", r.file, r.duration_ms, r.detail);
    }
    println!();
    println!("doc-tests: {passed}/{total} passed, {failed} failed, {skipped} skipped",);
}

#[derive(Debug)]
struct Example {
    path: PathBuf,
    kind: ExampleKind,
    platforms: BTreeSet<String>,
    targets: BTreeSet<String>,
    compile_only: bool,
    requires_auto_optimize: bool,
    widget_bundle_id: Option<String>,
}

fn discover_examples(root: &Path) -> Result<Vec<Example>> {
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|s| s.to_str()) != Some("ts") {
            continue;
        }
        // Skip harness/support files. `_fixtures` holds illustrative
        // snippets that docs pages pull in via `{{#include}}` — they're
        // expected to drift-protect via PR diff, not via compile-testing
        // (a fixture may legitimately import a package that doesn't exist
        // in-tree, see docs/examples/_fixtures/native-libraries/).
        if path.components().any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some("_harness")
                    | Some("_baselines")
                    | Some("_expected")
                    | Some("_reports")
                    | Some("_fixtures")
            )
        }) {
            continue;
        }
        let banner = read_banner(path)?;
        let kind = if path.components().any(|c| c.as_os_str() == "ui") {
            ExampleKind::Ui
        } else {
            ExampleKind::Runtime
        };
        out.push(Example {
            path: path.to_path_buf(),
            kind,
            platforms: banner.platforms,
            targets: banner.targets,
            compile_only: banner.compile_only,
            requires_auto_optimize: banner.requires_auto_optimize,
            widget_bundle_id: banner.widget_bundle_id,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

#[derive(Debug, Default)]
struct Banner {
    platforms: BTreeSet<String>,
    targets: BTreeSet<String>,
    /// When true, the harness compiles the example but doesn't run it.
    /// Useful for programs that bind ports, depend on external services,
    /// or otherwise can't be driven to a clean exit under the default
    /// single-program timeout. Catches API/TS drift without the
    /// integration-test overhead.
    compile_only: bool,
    requires_auto_optimize: bool,
    /// Required for any `*-widget` / `wearos-tile` target — passed as
    /// `--app-bundle-id` on the perry compile invocation.
    widget_bundle_id: Option<String>,
}

fn read_banner(path: &Path) -> Result<Banner> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut b = Banner::default();
    let mut platforms_seen = false;
    for line in text.lines().take(15) {
        let line = line.trim_start();
        if !line.starts_with("//") {
            break;
        }
        let body = line.trim_start_matches("//").trim();
        if let Some(rest) = body.strip_prefix("platforms:") {
            platforms_seen = true;
            for item in rest.split(',') {
                let t = item.trim();
                if !t.is_empty() {
                    b.platforms.insert(t.to_string());
                }
            }
        } else if let Some(rest) = body.strip_prefix("targets:") {
            for item in rest.split(',') {
                let t = item.trim();
                if !t.is_empty() {
                    b.targets.insert(t.to_string());
                }
            }
        } else if let Some(rest) = body.strip_prefix("run:") {
            let v = rest.trim();
            if v.eq_ignore_ascii_case("false") || v == "0" || v.eq_ignore_ascii_case("no") {
                b.compile_only = true;
            }
        } else if let Some(rest) = body.strip_prefix("requires:") {
            for requirement in rest.split(',').map(str::trim) {
                match requirement {
                    "auto-optimize" => b.requires_auto_optimize = true,
                    _ => {
                        return Err(anyhow!(
                            "{}: unknown doc-example requirement `{requirement}`",
                            path.display()
                        ));
                    }
                }
            }
        } else if let Some(rest) = body.strip_prefix("widget-bundle-id:") {
            let v = rest.trim();
            if !v.is_empty() {
                b.widget_bundle_id = Some(v.to_string());
            }
        }
    }
    // Default to "all hosts" only when no `platforms:` directive was given.
    // An explicit empty `// platforms:` (no values) is the way an example
    // opts out of the host run phase entirely — used by examples whose
    // `declare function` FFI imports only resolve under `--target wasm` /
    // `--target web`, where they lower to WASM imports instead of host
    // linker externs.
    if !platforms_seen {
        for p in ["macos", "linux", "windows"] {
            b.platforms.insert(p.to_string());
        }
    }
    Ok(b)
}

/// What every example of one invocation shares.
struct Run<'a> {
    examples_dir: &'a Path,
    perry_bin: &'a Path,
    out_dir: &'a Path,
    no_compile: bool,
    host: &'static str,
    bless: bool,
}

fn run_one(ex: &Example, rel: &str, run: &Run<'_>) -> ExampleReport {
    let &Run {
        examples_dir,
        perry_bin,
        out_dir,
        no_compile,
        host,
        bless,
    } = run;
    let stem = safe_stem(rel);
    let bin_path = out_dir.join(if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.clone()
    });

    if !no_compile && let Err(e) = compile(perry_bin, ex, &bin_path) {
        return ExampleReport {
            file: rel.to_string(),
            kind: ex.kind,
            status: Status::CompileFail,
            detail: trim_detail(&e.to_string()),
            duration_ms: 0,
        };
    }

    // `// run: false` — compile-only examples (servers that bind ports,
    // programs that need external services, etc.) just verify the TS
    // compiles and links cleanly. Drift protection for the API shape
    // without the integration-test overhead.
    if ex.compile_only {
        return ExampleReport {
            file: rel.to_string(),
            kind: ex.kind,
            status: Status::Pass,
            detail: "compile-only (`run: false` banner)".to_string(),
            duration_ms: 0,
        };
    }

    let expected_stdout = load_expected_stdout(examples_dir, rel);
    let baseline_name = baseline_name_for(rel);
    let screenshot_path = baseline_name
        .as_ref()
        .map(|name| out_dir.join(format!("{name}_{host}.png")));

    let mut cmd = Command::new(&bin_path);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    match ex.kind {
        ExampleKind::Ui => {
            cmd.env("PERRY_UI_TEST_MODE", "1");
            cmd.env("PERRY_UI_TEST_EXIT_AFTER_MS", "500");
            if let Some(sp) = &screenshot_path {
                cmd.env("PERRY_UI_SCREENSHOT_PATH", sp);
            }
        }
        ExampleKind::Runtime => {}
    }

    let timeout = match ex.kind {
        ExampleKind::Ui => Duration::from_secs(15),
        ExampleKind::Runtime => Duration::from_secs(10),
    };

    match run_with_timeout(&mut cmd, timeout) {
        Ok(out) => {
            if !out.status.success() {
                return ExampleReport {
                    file: rel.to_string(),
                    kind: ex.kind,
                    status: Status::RunFail,
                    detail: format!(
                        "{} {}",
                        exit_description(&out.status),
                        combine_stdio(&out.stdout, &out.stderr),
                    ),
                    duration_ms: 0,
                };
            }
            if let Some(expected) = expected_stdout {
                let actual = String::from_utf8_lossy(&out.stdout).to_string();
                if normalize(&actual) != normalize(&expected) {
                    return ExampleReport {
                        file: rel.to_string(),
                        kind: ex.kind,
                        status: Status::StdoutDiff,
                        detail: stdout_diff_summary(&expected, &actual),
                        duration_ms: 0,
                    };
                }
            }

            // Screenshot diff for the widget gallery (Phase 2).
            if let (Some(name), Some(sp)) = (&baseline_name, &screenshot_path) {
                return compare_or_bless_screenshot(
                    rel,
                    ex.kind,
                    examples_dir,
                    name,
                    sp,
                    host,
                    bless,
                );
            }

            ExampleReport {
                file: rel.to_string(),
                kind: ex.kind,
                status: Status::Pass,
                detail: String::new(),
                duration_ms: 0,
            }
        }
        Err(RunError::Timeout) => ExampleReport {
            file: rel.to_string(),
            kind: ex.kind,
            status: Status::Timeout,
            detail: format!("exceeded {:?}", timeout),
            duration_ms: 0,
        },
        Err(RunError::Io(e)) => ExampleReport {
            file: rel.to_string(),
            kind: ex.kind,
            status: Status::RunFail,
            detail: trim_detail(&e.to_string()),
            duration_ms: 0,
        },
    }
}

/// Reason the target can't be built from this host, or None if it can.
fn target_buildable_reason(target: &str, host: &str) -> Option<String> {
    match target {
        "watchos" | "watchos-simulator" | "visionos" | "visionos-simulator" => {
            // Rust Tier-3 — requires nightly + `-Zbuild-std`. Skip in the
            // generic cross-compile until we wire up a dedicated job.
            Some(format!(
                "target=`{target}` is Rust Tier-3 (nightly + -Zbuild-std); not yet wired"
            ))
        }
        "ios"
        | "ios-simulator"
        | "tvos"
        | "tvos-simulator"
        | "macos"
        | "ios-widget"
        | "ios-widget-simulator"
        | "watchos-widget"
        | "watchos-widget-simulator" => {
            if host != "macos" {
                Some(format!(
                    "needs Xcode — host `{host}` can't build `{target}`"
                ))
            } else if !has_xcode() {
                Some(format!(
                    "Xcode command-line tools not installed (target=`{target}`)"
                ))
            } else {
                None
            }
        }
        "android" | "android-widget" | "wearos-tile" => {
            if host != "linux" && host != "macos" {
                Some(format!(
                    "android cross-compile unsupported on host `{host}`"
                ))
            } else if std::env::var("ANDROID_NDK_HOME").is_err()
                && std::env::var("ANDROID_NDK_ROOT").is_err()
            {
                Some("ANDROID_NDK_HOME/ROOT not set".to_string())
            } else {
                None
            }
        }
        "linux" if host != "linux" => {
            Some(format!("linux cross-compile unsupported on host `{host}`"))
        }
        "windows" if host != "windows" => Some(format!(
            "windows cross-compile unsupported on host `{host}`"
        )),
        "linux" | "windows" | "web" | "web-legacy" => None,
        other => Some(format!("unknown target `{other}`")),
    }
}

/// A banner `web` stands for each browser target asked for: `web` (the page)
/// and `web-legacy`, which a host without WASI can still compile.
fn xcompile_targets<'a>(banner: &'a str, only: &'a [String]) -> Vec<&'a str> {
    if banner != "web" || only.is_empty() {
        return vec![banner];
    }
    ["web", "web-legacy"]
        .into_iter()
        .filter(|name| only.iter().any(|t| t == name))
        .collect()
}

/// `web` needs a WASI-enabled perry, so only an explicit `--xcompile-only-target=web` compiles it.
fn web_not_asked(target: &str, only: &[String]) -> bool {
    target == "web" && !only.iter().any(|t| t == "web")
}

fn is_widget_target(target: &str) -> bool {
    matches!(
        target,
        "ios-widget"
            | "ios-widget-simulator"
            | "watchos-widget"
            | "watchos-widget-simulator"
            | "android-widget"
            | "wearos-tile"
    )
}

fn has_xcode() -> bool {
    Command::new("xcrun")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn cross_compile_one(
    ex: &Example,
    rel: &str,
    perry_bin: &Path,
    out_dir: &Path,
    target: &str,
    widget_bundle_id: Option<&str>,
) -> ExampleReport {
    let stem = safe_stem(rel);
    // Output-path extension: perry itself creates the .app bundle directory
    // from a plain executable path (see crates/perry/src/commands/compile.rs
    // where `exe_path.with_extension("app")` sets up the bundle). If we
    // pass `foo.app` as -o, perry links a FILE at `foo.app`, then tries to
    // mkdir at the same path and copy the file into it — ENOTDIR.
    let ext = match target {
        "web-legacy" => ".html",
        "windows" => ".exe",
        "android" => ".apk",
        _ => "",
    };
    let out = out_dir.join(format!("{stem}__{target}{ext}"));

    // Determine where to find the artifact after a successful compile.
    //
    // Apple app-bundle targets (ios, tvos, …) create `<out>.app/` alongside
    // the linked binary. Widget targets (ios-widget, android-widget, …) write
    // source bundles directly into the `-o` directory, so `out` IS the artifact
    // directory — no `.app` suffix appended.
    let artifact_check = match target {
        "ios" | "ios-simulator" | "visionos" | "visionos-simulator" | "tvos" | "tvos-simulator"
        | "watchos" | "watchos-simulator" => out.with_extension("app"),
        // Widget targets: perry writes the source bundle into `-o` itself.
        _ => out.clone(),
    };

    // Sentinel file expected inside a widget bundle directory.
    // Apple widget dirs contain Info.plist; Android widget dirs contain
    // AndroidManifest_snippet.xml. If present, we check for the sentinel
    // instead of a raw non-empty-dir test.
    let sentinel: Option<&str> = match target {
        "ios-widget" | "ios-widget-simulator" | "watchos-widget" | "watchos-widget-simulator" => {
            Some("Info.plist")
        }
        "android-widget" | "wearos-tile" => Some("AndroidManifest_snippet.xml"),
        _ => None,
    };

    let mut cmd = Command::new(perry_bin);
    configure_compile_environment(&mut cmd, ex);
    cmd.arg("compile")
        .arg(&ex.path)
        .arg("--target")
        .arg(target)
        .arg("-o")
        .arg(&out);
    if let Some(bid) = widget_bundle_id {
        cmd.arg("--app-bundle-id").arg(bid);
    }

    let output = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            return ExampleReport {
                file: rel.to_string(),
                kind: ex.kind,
                status: Status::CrossCompileFail,
                detail: format!("target=`{target}`: spawn failed: {e}"),
                duration_ms: 0,
            };
        }
    };

    if !output.status.success() {
        return ExampleReport {
            file: rel.to_string(),
            kind: ex.kind,
            status: Status::CrossCompileFail,
            detail: format!(
                "target=`{target}`: perry {}: {}",
                exit_description(&output.status),
                combine_stdio(&output.stdout, &output.stderr),
            ),
            duration_ms: 0,
        };
    }

    // Verify the artifact landed. Widget targets produce source-bundle
    // directories; check for the sentinel file inside rather than just
    // directory non-emptiness, so a zero-widget compile doesn't pass.
    let ok = if let Some(s) = sentinel {
        artifact_check.is_dir() && artifact_check.join(s).is_file()
    } else if artifact_check.is_dir() {
        std::fs::read_dir(&artifact_check)
            .map(|it| it.count() > 0)
            .unwrap_or(false)
    } else {
        artifact_check
            .metadata()
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    };
    if !ok {
        return ExampleReport {
            file: rel.to_string(),
            kind: ex.kind,
            status: Status::CrossCompileFail,
            detail: format!(
                "target=`{target}`: artifact missing or empty at {}",
                artifact_check.display()
            ),
            duration_ms: 0,
        };
    }

    ExampleReport {
        file: rel.to_string(),
        kind: ex.kind,
        status: Status::CrossCompilePass,
        detail: format!("target=`{target}`"),
        duration_ms: 0,
    }
}

fn configure_compile_environment(cmd: &mut Command, example: &Example) {
    // The host wrappers select prebuilt libraries for the ordinary examples.
    // Fastify requires a specialized stdlib with its request pump, so remove
    // the override only from this compiler child. Never mutate the harness's
    // environment: subsequent examples still benefit from the prebuilt libs.
    if example.requires_auto_optimize {
        cmd.env_remove("PERRY_NO_AUTO_OPTIMIZE");
    }
}

fn compile(perry_bin: &Path, example: &Example, out: &Path) -> Result<()> {
    let mut cmd = Command::new(perry_bin);
    configure_compile_environment(&mut cmd, example);
    let out_status = cmd
        .arg(&example.path)
        .arg("-o")
        .arg(out)
        .output()
        .with_context(|| format!("launching perry for {}", example.path.display()))?;
    if !out_status.status.success() {
        return Err(anyhow!(
            "perry {}: {}",
            exit_description(&out_status.status),
            combine_stdio(&out_status.stdout, &out_status.stderr),
        ));
    }
    Ok(())
}

/// Preserve the actual termination reason on Unix instead of collapsing every
/// signal to the indistinguishable sentinel `exit=-1`.
fn exit_description(status: &std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit={code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("signal={signal}");
        }
    }
    "exit=unknown".to_string()
}

/// Merge child stdout + stderr for error reporting. MSVC `link.exe` on
/// Windows writes LNKxxxx errors to stdout, not stderr, so failing to
/// include both hid the real linker diagnostic behind a generic perry
/// "Linking failed" message.
fn combine_stdio(stdout: &[u8], stderr: &[u8]) -> String {
    let o = String::from_utf8_lossy(stdout);
    let e = String::from_utf8_lossy(stderr);
    let merged = match (o.trim().is_empty(), e.trim().is_empty()) {
        (true, _) => e.to_string(),
        (false, true) => o.to_string(),
        (false, false) => format!("{e}\n--- stdout ---\n{o}"),
    };
    trim_detail(&merged)
}

enum RunError {
    Timeout,
    Io(std::io::Error),
}

struct RunOutput {
    status: std::process::ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn run_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
) -> std::result::Result<RunOutput, RunError> {
    let mut child = cmd.spawn().map_err(RunError::Io)?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut s) = child.stdout.take() {
                    let _ = std::io::Read::read_to_end(&mut s, &mut stdout);
                }
                if let Some(mut s) = child.stderr.take() {
                    let _ = std::io::Read::read_to_end(&mut s, &mut stderr);
                }
                return Ok(RunOutput {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(RunError::Io(e)),
        }
    }
}

/// The screenshot-tested examples. Only files listed here get their output
/// diffed against a checked-in baseline — every other UI example just needs
/// to launch + exit cleanly (Phase 1).
fn baseline_name_for(rel: &str) -> Option<String> {
    match rel {
        "ui/gallery.ts" => Some("gallery".to_string()),
        _ => None,
    }
}

fn compare_or_bless_screenshot(
    rel: &str,
    kind: ExampleKind,
    examples_dir: &Path,
    baseline_name: &str,
    screenshot_path: &Path,
    host: &'static str,
    bless: bool,
) -> ExampleReport {
    let baseline_dir = examples_dir.join("_baselines").join(host);
    let baseline_path = baseline_dir.join(format!("{baseline_name}.png"));

    if !screenshot_path.is_file() {
        return ExampleReport {
            file: rel.to_string(),
            kind,
            status: Status::ScreenshotDiff,
            detail: format!(
                "no screenshot captured at {} — backend may not honor PERRY_UI_SCREENSHOT_PATH on this platform",
                screenshot_path.display()
            ),
            duration_ms: 0,
        };
    }

    if bless {
        if let Err(e) = std::fs::create_dir_all(&baseline_dir) {
            return ExampleReport {
                file: rel.to_string(),
                kind,
                status: Status::ScreenshotDiff,
                detail: format!("creating baseline dir: {e}"),
                duration_ms: 0,
            };
        }
        if let Err(e) = std::fs::copy(screenshot_path, &baseline_path) {
            return ExampleReport {
                file: rel.to_string(),
                kind,
                status: Status::ScreenshotDiff,
                detail: format!("writing baseline: {e}"),
                duration_ms: 0,
            };
        }
        return ExampleReport {
            file: rel.to_string(),
            kind,
            status: Status::Blessed,
            detail: format!("baseline written to {}", baseline_path.display()),
            duration_ms: 0,
        };
    }

    if !baseline_path.is_file() {
        return ExampleReport {
            file: rel.to_string(),
            kind,
            status: Status::ScreenshotDiff,
            detail: format!(
                "no baseline at {} — run with --bless to create one",
                baseline_path.display()
            ),
            duration_ms: 0,
        };
    }

    let thresholds_file = examples_dir.join("_baselines/thresholds.json");
    let threshold = image_diff::threshold_for(&thresholds_file, baseline_name, host);

    match image_diff::diff(screenshot_path, &baseline_path, threshold) {
        Ok(outcome) if outcome.passed() => ExampleReport {
            file: rel.to_string(),
            kind,
            status: Status::Pass,
            detail: format!("dssim={:.5} <= {:.5}", outcome.distance, outcome.threshold),
            duration_ms: 0,
        },
        Ok(outcome) => ExampleReport {
            file: rel.to_string(),
            kind,
            status: Status::ScreenshotDiff,
            detail: format!(
                "dssim={:.5} > {:.5} (actual={} baseline={})",
                outcome.distance,
                outcome.threshold,
                screenshot_path.display(),
                baseline_path.display(),
            ),
            duration_ms: 0,
        },
        Err(e) => ExampleReport {
            file: rel.to_string(),
            kind,
            status: Status::ScreenshotDiff,
            detail: format!("dssim error: {e}"),
            duration_ms: 0,
        },
    }
}

fn load_expected_stdout(examples_dir: &Path, rel: &str) -> Option<String> {
    let candidate = examples_dir
        .join("_expected")
        .join(format!("{}.stdout", rel.trim_end_matches(".ts")));
    std::fs::read_to_string(candidate).ok()
}

fn normalize(s: &str) -> String {
    s.replace("\r\n", "\n").trim_end().to_string()
}

fn stdout_diff_summary(expected: &str, actual: &str) -> String {
    let e_lines: Vec<&str> = expected.lines().collect();
    let a_lines: Vec<&str> = actual.lines().collect();
    let common = e_lines
        .iter()
        .zip(a_lines.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let first_diff_line = common + 1;
    let e_snippet = e_lines.get(common).unwrap_or(&"");
    let a_snippet = a_lines.get(common).unwrap_or(&"");
    format!(
        "first diff at line {first_diff_line}: expected={:?} actual={:?}",
        trim_detail(e_snippet),
        trim_detail(a_snippet)
    )
}

fn trim_detail(s: &str) -> String {
    let s = s.trim();
    if s.len() > 4000 {
        // Keep both ends — head has "Compiling libc v0.2.184..." noise but
        // the real error usually sits at the tail.
        let head = &s[..1000];
        let tail = &s[s.len() - 2500..];
        format!("{head}\n  ... [truncated] ...\n{tail}")
    } else {
        s.to_string()
    }
}

fn safe_stem(rel: &str) -> String {
    rel.trim_end_matches(".ts")
        .replace(['/', '\\', ' ', '.'], "_")
}

fn pathdiff(base: &Path, child: &Path) -> String {
    child
        .strip_prefix(base)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| child.to_string_lossy().to_string())
}

fn host_platform() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "linux")]
    {
        "linux"
    }
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        "unknown"
    }
}

fn find_repo_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    let mut cur: &Path = &cwd;
    loop {
        if cur.join("Cargo.toml").is_file() && cur.join("crates").is_dir() {
            return Ok(cur.to_path_buf());
        }
        match cur.parent() {
            Some(p) => cur = p,
            None => {
                return Err(anyhow!(
                    "could not find repo root (no Cargo.toml with crates/ above {})",
                    cwd.display()
                ));
            }
        }
    }
}
