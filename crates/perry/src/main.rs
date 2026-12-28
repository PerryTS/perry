//! Perry - Native TypeScript Compiler
//!
//! CLI driver for compiling TypeScript to native executables.

mod apple_jwt;
mod cli;
mod commands;
mod compat_reports;
mod embedded_wasm_ld;
mod install_channel;
#[cfg(test)]
mod panic_profile_contract;
mod release_source;
mod shadow_layout_contract;
mod telemetry;
#[cfg(test)]
mod test_env_lock;
mod update_checker;
mod update_policy;

use crate::cli::{compile_line, dotenv, logger, terminal_progress, utc};

// mimalloc for the compiler process (compiled programs get theirs from perry-runtime).
// Not in test builds: the dev-dependency perry-runtime already sets a global allocator there.
#[cfg(all(unix, target_pointer_width = "64", not(test)))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use std::io::IsTerminal;

/// Native TypeScript Compiler
#[derive(Parser, Debug)]
#[command(name = "perry")]
#[command(author, version, about = "Compile TypeScript to native executables")]
#[command(propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Output format
    #[arg(long, global = true, default_value = "text")]
    format: OutputFormat,

    /// Show more. A compile in a terminal shows one progress line, warnings,
    /// errors and the result; -v shows the time, memory and units of each
    /// phase instead, and -vv every step
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,

    /// Suppress non-error output
    #[arg(short, long, global = true)]
    quiet: bool,

    /// Disable colored output
    #[arg(long, global = true)]
    no_color: bool,

    /// Emit the structured manifest of supported stdlib APIs and exit.
    /// The same source-of-truth that the unimplemented-API check (#463)
    /// consults. Three formats:
    /// - `json` (default): structured machine-readable manifest;
    /// - `markdown`: Markdown reference page for docs (#465);
    /// - `dts`: TypeScript declaration file for editor squiggles.
    /// No subcommand is required — `perry --print-api-manifest` and
    /// `perry --print-api-manifest=markdown` both work on their own.
    #[arg(
        long,
        global = true,
        value_enum,
        num_args = 0..=1,
        default_missing_value = "json"
    )]
    print_api_manifest: Option<ApiManifestFormat>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ApiManifestFormat {
    Json,
    Markdown,
    Dts,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
}

/// Target platform for run/publish commands.
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Platform {
    Macos,
    Ios,
    Visionos,
    Watchos,
    Tvos,
    Android,
    /// Wear OS — Android on a watch. Shares the perry-ui-android backend and
    /// `aarch64-linux-android` toolchain; only the APK packaging differs.
    #[value(alias = "wear", alias = "wear-os")]
    Wearos,
    Linux,
    Windows,
    /// A page directory: a Preview 1 module plus `perry-host.js`.
    Web,
    /// A deprecated spelling of `web`, accepted with a warning.
    WebRuntime,
    /// A deprecated spelling of `web`, accepted with a warning.
    Wasm,
    /// The previous browser backend; goes away in the next release. `perry run` only.
    WebLegacy,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Compile TypeScript file(s) to native executable
    #[command(alias = "build")]
    Compile(commands::compile::CompileArgs),

    /// Check TypeScript compatibility without compiling
    Check(commands::check::CheckArgs),

    /// Initialize a new perry project
    Init(commands::init::InitArgs),

    /// Install npm packages with a malware-scan gate.
    ///
    /// Wraps `bun install --ignore-scripts` (or `npm install --ignore-scripts`
    /// as fallback) so no package code executes during install. After
    /// extraction, scans `node_modules/` with bundled offline rules and
    /// only then runs lifecycle scripts explicitly approved through
    /// `perry.allowScripts`, `--run-scripts`, or `--run-scripts-all`.
    Install(commands::install::InstallArgs),

    /// Check environment and dependencies
    Doctor(commands::doctor::DoctorArgs),

    /// Explain an error code
    Explain(commands::explain::ExplainArgs),

    /// Build, sign, package and publish your app
    #[cfg(feature = "publish-cli")]
    Publish(commands::publish::PublishArgs),

    /// Set up credentials for App Store or Google Play distribution
    #[cfg(feature = "mobile-cli")]
    Setup(commands::setup::SetupArgs),

    /// Check for updates and self-update Perry
    Update(commands::update::UpdateArgs),

    /// Scan TypeScript source for security vulnerabilities
    #[cfg(feature = "audit-cli")]
    Audit(commands::audit::AuditArgs),

    /// Submit compiled binary for runtime verification
    #[cfg(feature = "audit-cli")]
    Verify(commands::verify::VerifyArgs),

    /// Compile and run a TypeScript file in one step
    Run(commands::run::RunArgs),

    /// Watch TypeScript source and auto-recompile on changes
    #[cfg(feature = "watch-cli")]
    Dev(commands::dev::DevArgs),

    /// Internationalization tools (extract strings, manage locales)
    I18n(commands::i18n::I18nArgs),

    /// Log in to your Perry account (GitHub OAuth)
    Login(commands::login::LoginArgs),

    /// App Store management (release notes, metadata)
    #[cfg(feature = "mobile-cli")]
    Appstore(commands::appstore::AppStoreArgs),

    /// Generate TypeScript type stubs for Perry built-in modules
    Types(commands::types::TypesArgs),

    /// Manage Perry's on-disk cache (default `node_modules/.cache/perry`)
    Cache(commands::cache::CacheArgs),

    /// Install, list or remove cross-target libraries (`perry target add android`)
    Target(commands::target::TargetArgs),

    /// Sign-side tooling for `@perry/updater` (closes #229).
    ///
    /// `perry updater keygen` — generate Ed25519 keypair.
    /// `perry updater sign`   — sign a binary for a v2 manifest entry.
    /// `perry updater verify` — sanity-check a v2 signature locally.
    /// `perry updater sign-cli-manifest` — sign an authenticated CLI update manifest.
    #[cfg(feature = "updater-cli")]
    Updater(commands::updater::UpdaterArgs),

    /// Native-bindings package tooling (#466 Phase 3).
    ///
    /// `perry native init <name>`  — scaffold a new wrapper package.
    /// `perry native validate`     — diff the manifest vs. the
    ///                                 staticlib's exported symbols.
    /// `perry native list`         — list bundled well-known bindings.
    #[cfg(feature = "native-cli")]
    Native(commands::native::NativeArgs),

    /// WidgetKit / Glance build glue (issue #676).
    ///
    /// `perry widget init <name>` — scaffold a SwiftUI WidgetKit source
    /// tree under `ios-widgets/<name>/` and append a `[[widget]]` entry
    /// to `perry.toml` so the next `perry compile --target ios` builds
    /// the widget and embeds the produced `.appex` under
    /// `<output>.app/Frameworks/`.
    #[cfg(feature = "mobile-cli")]
    Widget(commands::widget::WidgetArgs),

    /// Supply-chain lockfile for `perry.nativeLibrary` archives (#498).
    ///
    /// `perry lock`                 - verify-and-write the lockfile
    ///                                 (default mode); equivalent to
    ///                                 the gate `perry compile` runs.
    /// `perry lock --update <pkg>`  - refresh `<pkg>`'s hashes after
    ///                                 a deliberate upgrade.
    /// `perry lock --frozen`        - CI verification only; refuses to
    ///                                 extend the lockfile.
    Lock(commands::lock::LockArgs),
}

/// Check if the first non-flag argument looks like a TypeScript file
fn is_legacy_invocation(args: &[String]) -> bool {
    for arg in args.iter().skip(1) {
        // Skip flags
        if arg.starts_with('-') {
            continue;
        }
        // Check if it looks like a TypeScript file (and not a subcommand)
        if arg.ends_with(".ts")
            || arg.ends_with(".tsx")
            || arg.ends_with(".mts")
            || arg.ends_with(".cts")
        {
            return true;
        }
        // If it's a known subcommand, not legacy
        if matches!(
            arg.as_str(),
            "compile"
                | "check"
                | "build"
                | "init"
                | "doctor"
                | "explain"
                | "install"
                | "publish"
                | "update"
                | "setup"
                | "audit"
                | "verify"
                | "run"
                | "dev"
                | "appstore"
                | "types"
                | "cache"
                | "updater"
                | "native"
                | "widget"
                | "lock"
                | "help"
        ) {
            return false;
        }
        // First non-flag, non-subcommand arg
        break;
    }
    false
}

/// Transform legacy args (perry file.ts -o out) to subcommand form
fn transform_legacy_args(args: Vec<String>) -> Vec<String> {
    let mut new_args = vec![args[0].clone(), "compile".to_string()];
    new_args.extend(args.into_iter().skip(1));
    new_args
}

const MAX_STACK_MB: usize = 16 * 1024;

fn requested_stack_mb() -> Option<usize> {
    std::env::var("PERRY_MAIN_STACK_MB")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .filter(|mb: &usize| *mb > 0)
}

/// Stack size of the compiler thread (`PERRY_MAIN_STACK_MB`, default 128 MB,
/// clamped to 16 GB). Threads that run front-end work for it (source
/// preparation workers) use the same size: they run the same recursive
/// parsers and scanners on the same inputs.
pub(crate) fn compiler_stack_bytes() -> usize {
    requested_stack_mb()
        .map(|mb| mb.min(MAX_STACK_MB))
        .unwrap_or(128)
        .checked_mul(1024 * 1024)
        .expect("stack size in bytes fits usize (clamped above)")
}

fn main() -> Result<()> {
    embedded_wasm_ld::run_if_requested();
    // Install a panic hook that prints a Perry-formatted `Error:` line before
    // the default backtrace dump. Without this, a panic deep in the compile
    // pipeline (or a stack overflow that DOES surface as a panic before the
    // runtime aborts) shows only the raw Rust panic message at the very end
    // of hundreds of "Warning:" lines — easy to miss, looks like a silent
    // exit to anyone scanning the tail of the output.
    //
    // Note: this hook does NOT fire for `fatal runtime error: stack overflow,
    // aborting` — that path is a libstd abort() that bypasses the Rust panic
    // infrastructure entirely. For that case, the join-error branch below
    // can't help either (abort kills the whole process; the parent thread
    // never returns). The best we can do for hard aborts is print a hint at
    // exit time, which we now do via a `Drop` guard in `main_inner`.
    install_panic_hook();

    // Use a thread with a large stack (128 MB) to avoid stack overflow on
    // large codebases. Bumped from 64 MB in v0.5.973 — ioredis-via-
    // compilePackages (~30 transitive CJS modules) overflowed 64 MB in the
    // collect/lower walk on the perry-main thread.
    //
    // PERRY_MAIN_STACK_MB overrides the size (in MB) without a rebuild —
    // useful both for diagnosing suspected-unbounded recursion (bump it and
    // see whether the overflow moves, #6593) and as an escape hatch for
    // legitimately deep inputs that outgrow the default (already happened
    // twice: v0.5.973, #6593). Invalid or zero values fall back to 128;
    // values above 16384 (16 GB) clamp so the MB→bytes conversion cannot
    // overflow usize and the spawn below cannot fail on an absurd request.
    if let Some(mb) = requested_stack_mb().filter(|mb| *mb > MAX_STACK_MB) {
        eprintln!(
            "perry: PERRY_MAIN_STACK_MB={mb} exceeds the {MAX_STACK_MB} MB ceiling; clamping"
        );
    }
    let stack_bytes = compiler_stack_bytes();
    let builder = std::thread::Builder::new()
        .name("perry-main".into())
        .stack_size(stack_bytes);
    let handler = match builder.spawn(main_inner) {
        Ok(handler) => handler,
        Err(err) => {
            return Err(anyhow::anyhow!(
                "failed to spawn the perry-main compiler thread \
                 (stack size {} MB; try a smaller PERRY_MAIN_STACK_MB): {err}",
                stack_bytes / (1024 * 1024)
            ));
        }
    };
    match handler.join() {
        Ok(result) => result,
        Err(panic_payload) => {
            // Worker thread panicked. Extract the panic message (if it's a
            // String/&str) and surface it as a Perry-formatted error. The
            // panic hook already printed the raw panic location; this gives
            // the user one final clearly-prefixed line so they don't have to
            // scroll back through the output to find it.
            Err(anyhow::anyhow!(
                "perry compiler panicked: {}",
                extract_panic_message(&panic_payload)
            ))
        }
    }
}

/// Extract a human-readable panic message from a payload returned by
/// `JoinHandle::join`. Rust panics carry either a `&'static str`, a `String`,
/// or an opaque payload (rare). Tested below.
fn extract_panic_message(payload: &Box<dyn std::any::Any + Send + 'static>) -> String {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "no message — see backtrace above".to_string()
    }
}

/// Install a panic hook that prepends an `Error:` line to the default panic
/// dump. Keeps the existing backtrace behaviour (RUST_BACKTRACE still works)
/// while making the failure mode obvious in the user's terminal.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        eprintln!();
        eprintln!("Error: perry crashed unexpectedly.");
        eprintln!("       Please report this at https://github.com/PerryTS/perry/issues");
        eprintln!("       with the command line you ran and the output below.");
        eprintln!();
        default_hook(info);
    }));
}

/// The CLI's own arguments, decoded leniently (#9401).
///
/// `std::env::args()` panics on an argument that is not valid Unicode, so
/// `perry compile $'\xff'.ts` aborted with a raw Rust backtrace instead of a
/// diagnostic. A non-UTF-8 path is an ordinary Linux filename.
fn argv_lossy() -> Vec<String> {
    std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

fn main_inner() -> Result<()> {
    logger::init();
    #[cfg(windows)]
    {
        let raw_args: Vec<String> = argv_lossy();
        if let Some(result) = update_checker::maybe_run_windows_update_helper(&raw_args) {
            return result;
        }
    }
    update_checker::recover_interrupted_self_update()?;

    // Handle legacy invocation (perry file.ts -o out)
    let args: Vec<String> = argv_lossy();
    let effective_args = if is_legacy_invocation(&args) {
        transform_legacy_args(args)
    } else {
        args
    };

    let cli = Cli::parse_from(effective_args);

    // Determine if colors should be used
    let use_color = !cli.no_color && !cli.quiet && std::io::stdout().is_terminal();

    // `--print-api-manifest[=<format>]` short-circuits before any
    // subcommand dispatch — emits the manifest in the requested format
    // and exits 0. Drives docs / .d.ts generation (#465) and lets
    // editor tooling discover the supported surface without reading
    // Rust source. Default format is JSON to preserve compatibility
    // with the bare-flag form added in v0.5.528.
    if let Some(format) = cli.print_api_manifest {
        let version = env!("CARGO_PKG_VERSION");
        match format {
            ApiManifestFormat::Json => {
                let entries: Vec<serde_json::Value> = perry_api_manifest::iter_entries()
                    .map(|entry| {
                        let mut value = serde_json::to_value(entry)?;
                        if let Some(object) = value.as_object_mut() {
                            object.insert(
                                "module_export".to_string(),
                                serde_json::json!(
                                    perry_api_manifest::entry_is_public_named_export(entry)
                                ),
                            );
                        }
                        Ok::<_, serde_json::Error>(value)
                    })
                    .collect::<Result<_, _>>()?;
                let payload = serde_json::json!({
                    "version": version,
                    "entries": entries,
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
            }
            ApiManifestFormat::Markdown => {
                print!("{}", perry_api_manifest::emit_markdown(version));
            }
            ApiManifestFormat::Dts => {
                print!("{}", perry_api_manifest::emit_dts(version));
            }
        }
        return Ok(());
    }

    // Handle no command case
    if cli.command.is_none() {
        let mut cmd = <Cli as clap::CommandFactory>::command();
        cmd.print_help()?;
        println!();
        return Ok(());
    }

    // Check telemetry consent (prompts once on first interactive run)
    let telemetry_active = if !cli.quiet {
        telemetry::init_and_check_consent()
    } else {
        false
    };

    // #849: install the compat-report sink so diagnostic emission sites
    // can enqueue reports. The first-run `telemetry.enabled` consent is the
    // master gate; `compatibility_reports = "off"` and the environment-level
    // overrides can disable this channel further.
    compat_reports::install_sink();

    // Resolve the update policy ONCE, here, and use it at both hook sites: two
    // independent reads could disagree, and a user who set `mode = "off"` would
    // still get notices from the warm-cache path.
    let is_update_cmd = matches!(cli.command, Some(Commands::Update(_)));
    let update_policy = update_policy::UpdatePolicy::resolve();
    let update_surface_active = !cli.quiet && !is_update_cmd && update_policy.is_active();
    let bg_check = if update_surface_active
        && update_checker::is_cache_stale_with(update_policy.check_interval)
    {
        let (_handle, rx) = update_checker::spawn_background_check();
        Some(rx)
    } else {
        None
    };

    let command = cli.command.unwrap();
    let command_name = match &command {
        Commands::Compile(_) => Some("compile"),
        Commands::Init(_) => Some("init"),
        #[cfg(feature = "publish-cli")]
        Commands::Publish(_) => Some("publish"),
        Commands::Doctor(_) => Some("doctor"),
        Commands::Update(_) => Some("update"),
        Commands::Run(_) => Some("run"),
        _ => None, // check, explain, setup — no telemetry
    };

    let result = match command {
        Commands::Compile(mut args) => {
            args.quiet = cli.quiet;
            let target = args.target.as_deref().unwrap_or("native").to_string();
            let started = std::time::Instant::now();
            let (input, debug) = (args.input.clone(), args.debug);
            let r = commands::compile::run(args, cli.format, use_color, cli.verbose);
            let hint = compile_line::fast_mode_hint(
                started.elapsed(),
                &input,
                debug || commands::compile::is_debug_build(),
                cli.format,
                cli.quiet,
                cli.verbose,
                compile_line::stderr_is_terminal(),
            );
            if let Some(hint) = hint.filter(|_| r.is_ok()) {
                eprintln!("{hint}");
            }
            if telemetry_active {
                let status = if r.is_ok() { "success" } else { "error" };
                telemetry::send_event(
                    "compile",
                    &[
                        ("platform", std::env::consts::OS),
                        ("target", &target),
                        ("version", env!("CARGO_PKG_VERSION")),
                        ("status", status),
                    ],
                );
            }
            r.map(|_| ())
        }
        Commands::Run(args) => {
            commands::run::run(args, cli.format, use_color, cli.verbose, cli.quiet)
        }
        #[cfg(feature = "watch-cli")]
        Commands::Dev(args) => commands::dev::run(args, cli.quiet, use_color, cli.verbose),
        Commands::Check(args) => commands::check::run(args, cli.format, use_color, cli.verbose),
        Commands::Init(args) => commands::init::run(args, cli.format, use_color),
        Commands::Install(args) => commands::install::run(args, cli.format, use_color),
        Commands::Doctor(args) => commands::doctor::run(args, cli.format, use_color),
        Commands::Explain(args) => commands::explain::run(args, cli.format, use_color),
        #[cfg(feature = "publish-cli")]
        Commands::Publish(args) => commands::publish::run(args, cli.format, use_color, cli.verbose),
        #[cfg(feature = "mobile-cli")]
        Commands::Setup(args) => commands::setup::run(args),
        Commands::Update(args) => {
            commands::update::run(args, cli.format, use_color, cli.verbose, cli.quiet)
        }
        #[cfg(feature = "audit-cli")]
        Commands::Audit(args) => commands::audit::run(args, cli.format, use_color),
        #[cfg(feature = "audit-cli")]
        Commands::Verify(args) => commands::verify::run(args, cli.format, use_color),
        Commands::I18n(args) => commands::i18n::run(args, cli.format),
        Commands::Login(args) => commands::login::run(args, cli.format, use_color),
        #[cfg(feature = "mobile-cli")]
        Commands::Appstore(args) => commands::appstore::run(args),
        Commands::Types(args) => commands::types::run(args, cli.format, use_color),
        Commands::Cache(args) => commands::cache::run(args, cli.format),
        Commands::Target(args) => commands::target::run(args),
        #[cfg(feature = "updater-cli")]
        Commands::Updater(args) => commands::updater::run(args),
        #[cfg(feature = "native-cli")]
        Commands::Native(args) => commands::native::run(args, cli.format, use_color),
        #[cfg(feature = "mobile-cli")]
        Commands::Widget(args) => commands::widget::run(args, cli.format, use_color),
        Commands::Lock(args) => commands::lock::run(args, cli.format, use_color),
    };

    // Send telemetry for non-compile commands (compile is handled above for target/status)
    if telemetry_active {
        if let Some(name) = command_name {
            if name != "compile" {
                telemetry::send_event(
                    name,
                    &[
                        ("platform", std::env::consts::OS),
                        ("version", env!("CARGO_PKG_VERSION")),
                    ],
                );
            }
        }
    }

    // Print update notice if available (to stderr, non-blocking)
    if update_surface_active {
        // The config complaint, if any, goes out only now — this is the first
        // point at which we know the run is allowed to say anything at all.
        if let Some(warning) = update_policy.config_warning {
            eprintln!("{warning}");
        }
        let use_stderr_color = !cli.no_color && std::io::stderr().is_terminal();
        // A background check that has not answered within 100 ms falls back to
        // the cache rather than saying nothing. Reading the timeout as "no
        // update" suppressed a notice the previous run had already earned — the
        // check being slow is not evidence that the version is current.
        let status = bg_check
            .and_then(|rx| rx.recv_timeout(std::time::Duration::from_millis(100)).ok())
            .or_else(|| Some(update_checker::check_cached_status()));

        if let Some(update_checker::UpdateStatus::UpdateAvailable {
            current,
            latest,
            release_url,
        }) = status
        {
            // `notify_interval_hours` throttles repeats of the SAME available
            // update. It defaults to 0 — a notice every run, which is what
            // Perry did before — so this is inert until someone asks for it.
            let cached = update_checker::load_cache();
            // Passed DOWN rather than wrapped around the call below. Wrapping it
            // threw away `auto` mode's install along with the repeat notice.
            let notice_throttled = !update_policy::should_notify(
                update_policy.notify_interval,
                cached.as_ref().and_then(|c| c.last_notification.as_deref()),
                cached
                    .as_ref()
                    .and_then(|c| c.last_notified_version.as_deref()),
                &latest,
                &update_checker::now_rfc3339_public(),
            );
            update_policy::run_teardown_action(
                &update_policy,
                &update_checker::UpdateStatus::UpdateAvailable {
                    current,
                    latest,
                    release_url,
                },
                result.is_ok(),
                use_stderr_color,
                cli.verbose > 0,
                notice_throttled,
            );
        }
    }

    // #849: drain queued compat reports (prompts the user once in `ask`
    // mode) before flushing generic telemetry. Runs even when the
    // command succeeded — reports fire on *warnings* too (e.g. NoOpStub).
    compat_reports::flush();

    // Wait for any pending telemetry events to be delivered before exiting
    telemetry::flush();

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: ioredis-via-compilePackages (and any other "worker panics
    /// deep in the pipeline" shape) must not surface as a stack overflow with
    /// no Perry-prefixed error message. The join-error branch in `main()`
    /// wraps any worker panic in a clear `perry compiler panicked: …`
    /// anyhow error so the user sees something obvious at exit time, even
    /// when the panic message itself is buried in thousands of compile
    /// warnings.
    #[test]
    fn extract_panic_message_handles_string_panic() {
        // Under the workspace's `panic = "abort"` a panicking thread aborts the
        // process, so the join-error payload is built the way `panic!` with
        // format args boxes it: a `String`.
        let err: Box<dyn std::any::Any + Send> =
            Box::new(String::from("synthetic panic from String"));
        let msg = extract_panic_message(&err);
        assert_eq!(msg, "synthetic panic from String");
    }

    #[test]
    fn extract_panic_message_handles_static_str_panic() {
        // The payload of `panic_any("a static str")` and of a format-args-free
        // `panic!`: a `&'static str`.
        let err: Box<dyn std::any::Any + Send> = Box::new("a static str");
        let msg = extract_panic_message(&err);
        assert_eq!(msg, "a static str");
    }

    #[test]
    fn extract_panic_message_handles_opaque_payload() {
        // panic_any with a non-string payload — most panic-hook frameworks
        // box something weird in here. Confirm we don't crash and emit the
        // documented fallback so the user at least sees `Error: …` instead
        // of a silent abort.
        let err: Box<dyn std::any::Any + Send> = Box::new(42_i32);
        let msg = extract_panic_message(&err);
        assert!(msg.contains("no message"), "got {:?}", msg);
    }
}
