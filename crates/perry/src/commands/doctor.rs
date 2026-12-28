//! Doctor command - check environment and dependencies

use anyhow::Result;
use clap::Args;
use console::{Emoji, style};
use std::path::PathBuf;
use std::process::Command;

use crate::OutputFormat;
use crate::update_checker;

#[derive(Args, Debug)]
pub struct DoctorArgs {
    /// Run checks silently and only report failures
    #[arg(long)]
    pub quiet: bool,

    /// #849: print queued opt-in compatibility reports (the redacted
    /// payloads that would be sent on next compile) and exit. Lets
    /// users inspect what compat telemetry would look like before
    /// opting in.
    #[arg(long)]
    pub show_pending_reports: bool,

    /// #849: clear the local 30-day dedup cache at
    /// `~/.perry/.report-cache`. Next time a previously-suppressed
    /// gap fires, it'll be reported again.
    #[arg(long)]
    pub clear_report_cache: bool,
}

static CHECK: Emoji<'_, '_> = Emoji("✓ ", "[OK] ");
static CROSS: Emoji<'_, '_> = Emoji("✗ ", "[FAIL] ");
static WARN: Emoji<'_, '_> = Emoji("⚠ ", "[WARN] ");

struct CheckResult {
    name: String,
    status: CheckStatus,
    details: Option<String>,
}

enum CheckStatus {
    Ok,
    Warning,
    Error,
}

#[cfg(target_os = "windows")]
fn msvc_vswhere_installation_path_args() -> [&'static str; 8] {
    [
        "-products",
        "*",
        // Without the VC tools filter, `-latest` can select Management Studio.
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-latest",
        "-property",
        "installationPath",
        "-nologo",
    ]
}

fn check_perry_version() -> CheckResult {
    CheckResult {
        name: "perry version".to_string(),
        status: CheckStatus::Ok,
        details: Some(env!("CARGO_PKG_VERSION").to_string()),
    }
}

const CLANG_CHECK: &str = "clang (Windows --embed, PERRY_LLVM_INPROCESS=0)";

/// An unusable host clang fails every compile on the external backend, and
/// only Windows `--embed` on the bundled LLVM.
fn unusable_clang(external_backend: bool) -> CheckStatus {
    if external_backend {
        CheckStatus::Error
    } else {
        CheckStatus::Warning
    }
}

fn check_clang() -> CheckResult {
    let external_backend = perry_codegen::linker::host_clang_emits_objects();
    match perry_codegen::linker::find_clang() {
        Some(path) => {
            let version_output = perry_codegen::linker::clang_version_output(&path);
            classify_clang(&path, version_output.as_deref(), external_backend)
        }
        None => {
            let hint = if cfg!(windows) {
                "not found - install with `winget install LLVM.LLVM` (or choco/scoop install llvm) or set PERRY_LLVM_CLANG"
            } else if cfg!(target_os = "macos") {
                "not found - install with `brew install llvm` or `xcode-select --install`, or set PERRY_LLVM_CLANG"
            } else {
                "not found - install via your package manager (apt/dnf/pacman install clang) or set PERRY_LLVM_CLANG"
            };
            CheckResult {
                name: CLANG_CHECK.to_string(),
                status: unusable_clang(external_backend),
                details: Some(hint.to_string()),
            }
        }
    }
}

fn classify_clang(
    path: &std::path::Path,
    version_output: Option<&str>,
    external_backend: bool,
) -> CheckResult {
    let version = version_output
        .and_then(|output| output.lines().next())
        .unwrap_or("unknown clang version");
    let major = version_output.and_then(perry_codegen::linker::parse_clang_major_version);
    if let Some(major) = major {
        if major < perry_codegen::linker::MINIMUM_CLANG_MAJOR {
            return CheckResult {
                name: CLANG_CHECK.to_string(),
                status: unusable_clang(external_backend),
                details: Some(format!(
                    "{} at {} is too old ({} < {}); install clang-{}+ or set \
                     PERRY_LLVM_CLANG to a supported binary",
                    version,
                    path.display(),
                    major,
                    perry_codegen::linker::MINIMUM_CLANG_MAJOR,
                    perry_codegen::linker::MINIMUM_CLANG_MAJOR,
                )),
            };
        }
    }
    if major.is_none() {
        return CheckResult {
            name: CLANG_CHECK.to_string(),
            status: CheckStatus::Warning,
            details: Some(format!(
                "could not determine the version of {} (clang {}+ is supported)",
                path.display(),
                perry_codegen::linker::MINIMUM_CLANG_MAJOR,
            )),
        };
    }
    CheckResult {
        name: CLANG_CHECK.to_string(),
        status: CheckStatus::Ok,
        details: Some(format!("{} ({})", version, path.display())),
    }
}

#[cfg(target_os = "windows")]
fn find_xwin_sysroot() -> Option<PathBuf> {
    let explicit = std::env::var("PERRY_WINDOWS_SYSROOT")
        .ok()
        .map(PathBuf::from);
    let default = dirs::data_local_dir().map(|p| p.join("perry").join("windows-sdk"));
    for candidate in [explicit, default].into_iter().flatten() {
        if candidate.join("crt").join("lib").join("x86_64").exists()
            || candidate.join("crt").join("lib").join("x64").exists()
        {
            return Some(candidate);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_lld_link() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PERRY_LLD_LINK") {
        let candidate = PathBuf::from(p);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let standalone = PathBuf::from(r"C:\Program Files\LLVM\bin\lld-link.exe");
    if standalone.exists() {
        return Some(standalone);
    }
    None
}

fn check_system_linker() -> CheckResult {
    #[cfg(target_os = "windows")]
    {
        // Two valid toolchains — either suffices. Prefer xwin when present
        // (matches compile.rs precedence: user ran `perry setup windows` ⇒ opted in).
        let xwin = find_xwin_sysroot();
        let lld = find_lld_link();
        if let (Some(sysroot), Some(lld_path)) = (&xwin, &lld) {
            return CheckResult {
                name: "system linker (lld-link + xwin sysroot)".to_string(),
                status: CheckStatus::Ok,
                details: Some(format!("{} + {}", lld_path.display(), sysroot.display())),
            };
        }

        // Fall back to MSVC detection
        let mut linker = PathBuf::from("link.exe");
        let vswhere =
            PathBuf::from(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe");
        if vswhere.exists() {
            if let Ok(output) = Command::new(&vswhere)
                .args(msvc_vswhere_installation_path_args())
                .output()
            {
                let install_path = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !install_path.is_empty() {
                    let msvc_dir = PathBuf::from(&install_path).join(r"VC\Tools\MSVC");
                    if let Ok(entries) = std::fs::read_dir(&msvc_dir) {
                        let mut versions: Vec<_> = entries.filter_map(|e| e.ok()).collect();
                        versions.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
                        for entry in versions {
                            let link = entry.path().join(r"bin\Hostx64\x64\link.exe");
                            if link.exists() {
                                linker = link;
                                break;
                            }
                        }
                    }
                }
            }
        }
        let output = Command::new(&linker).arg("/NOLOGO").output();
        match output {
            Ok(_) => CheckResult {
                name: "system linker (MSVC link.exe)".to_string(),
                status: CheckStatus::Ok,
                details: Some(linker.display().to_string()),
            },
            Err(_) => {
                // Neither path is complete. Report partial state when possible.
                let hint = match (xwin, lld) {
                    (Some(sysroot), None) => format!(
                        "xwin sysroot at {} but lld-link.exe missing — run `winget install LLVM.LLVM`",
                        sysroot.display()
                    ),
                    (None, Some(lld_path)) => format!(
                        "lld-link at {} but no Windows SDK libs — run `perry setup windows`",
                        lld_path.display()
                    ),
                    _ => String::from(
                        "no Windows linker. Install EITHER (lightweight ~1.5 GB):\n      \
                         winget install LLVM.LLVM && perry setup windows\n      \
                         OR (MSVC ~8 GB): Visual Studio Installer → Modify → \"Desktop development with C++\"",
                    ),
                };
                CheckResult {
                    name: "system linker".to_string(),
                    status: CheckStatus::Error,
                    details: Some(hint),
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let output = Command::new("cc").arg("--version").output();
        match output {
            Ok(output) if output.status.success() => {
                let version = String::from_utf8_lossy(&output.stdout);
                let first_line = version.lines().next().unwrap_or("unknown");
                CheckResult {
                    name: "system linker (cc)".to_string(),
                    status: CheckStatus::Ok,
                    details: Some(first_line.to_string()),
                }
            }
            Ok(_) => CheckResult {
                name: "system linker (cc)".to_string(),
                status: CheckStatus::Error,
                details: Some("cc command failed".to_string()),
            },
            Err(e) => CheckResult {
                name: "system linker (cc)".to_string(),
                status: CheckStatus::Error,
                details: Some(format!("cc not found: {}", e)),
            },
        }
    }
}

fn check_runtime_library() -> CheckResult {
    // Delegate to the same search machinery `perry compile` uses, so the
    // doctor view stays in sync with the linker's actual lookup paths
    // (env-var overrides, WinGet Packages dir, brew/usr-local, etc).
    let lib_name = if cfg!(target_os = "windows") {
        "perry_runtime.lib"
    } else {
        "libperry_runtime.a"
    };
    if let Some(path) = crate::commands::compile::find_library(lib_name, None) {
        let library_status = crate::commands::compile::runtime_library_status(&path);
        return match &library_status {
            crate::commands::compile::RuntimeLibraryStatus::Compatible(_) => CheckResult {
                name: "runtime library".to_string(),
                status: CheckStatus::Ok,
                details: Some(crate::commands::compile::runtime_library_diagnostic(
                    &path,
                    &library_status,
                )),
            },
            _ => CheckResult {
                name: "runtime library".to_string(),
                status: CheckStatus::Error,
                details: Some(crate::commands::compile::runtime_library_diagnostic(
                    &path,
                    &library_status,
                )),
            },
        };
    }
    CheckResult {
        name: "runtime library".to_string(),
        status: CheckStatus::Warning,
        details: Some("not found - run: cargo build --release -p perry-runtime-static".to_string()),
    }
}

fn check_update_available() -> CheckResult {
    // Say which mode is in effect and who owns this binary. Both are things a
    // user asks `doctor` about precisely when updates are not behaving as they
    // expect — "why did it not install" is almost always one of the two.
    let policy = crate::update_policy::UpdatePolicy::resolve();
    let channel = crate::install_channel::detect();
    // Configured, not effective: `doctor --format json` and `doctor | less` both
    // suppress the update surface for their own run, so reporting the effective
    // mode would answer "off" to the very question being asked.
    let mut detail = format!(" (mode: {}", policy.configured_mode.label());
    if !policy.is_active() && policy.configured_mode != crate::update_policy::UpdateMode::Off {
        detail.push_str("; suppressed for this run");
    }
    if let Some(command) = channel.upgrade_command() {
        detail.push_str(&format!(
            "; installed by {} — upgrade with `{}`",
            channel.label(),
            command
        ));
    }
    detail.push(')');
    let context = detail;

    match update_checker::check_cached_status() {
        update_checker::UpdateStatus::UpdateAvailable { latest, .. } => CheckResult {
            name: "update status".to_string(),
            status: CheckStatus::Warning,
            details: Some(format!(
                "v{} available — run `perry update`{}",
                latest, context
            )),
        },
        update_checker::UpdateStatus::UpToDate => CheckResult {
            name: "update status".to_string(),
            status: CheckStatus::Ok,
            details: Some(format!("up to date{}", context)),
        },
        update_checker::UpdateStatus::CheckFailed => CheckResult {
            name: "update status".to_string(),
            status: CheckStatus::Ok,
            details: Some("no cached info (run `perry update --check-only`)".to_string()),
        },
    }
}

/// #849: surface compatibility-report mode + cumulative counters.
/// Always `Ok` — the channel is opt-in, so "off" is a valid state, not
/// an error. The detail line tells the user where to look to flip it.
fn check_compat_reports() -> CheckResult {
    let mode = crate::compat_reports::active_mode();
    let counters = crate::compat_reports::current_counters();
    let cache_path = crate::compat_reports::cache_path();
    let cache_exists = cache_path.exists();
    let details = format!(
        "mode={} (sent={}, suppressed-by-dedup={}, queued={}, cache={})",
        mode.as_str(),
        counters.sent,
        counters.suppressed_by_dedup,
        counters.queued,
        if cache_exists { "present" } else { "empty" },
    );
    CheckResult {
        name: "compatibility reports (#849)".to_string(),
        status: CheckStatus::Ok,
        details: Some(details),
    }
}

fn check_project_config() -> CheckResult {
    let config_path = PathBuf::from("perry.toml");
    if config_path.exists() {
        CheckResult {
            name: "project config (perry.toml)".to_string(),
            status: CheckStatus::Ok,
            details: Some("found".to_string()),
        }
    } else {
        CheckResult {
            name: "project config (perry.toml)".to_string(),
            status: CheckStatus::Warning,
            details: Some("not found - run: perry init".to_string()),
        }
    }
}

pub fn run(args: DoctorArgs, format: OutputFormat, use_color: bool) -> Result<()> {
    // #849: fast-paths that don't need the full environment-checks rundown.
    if args.clear_report_cache {
        let cleared = crate::compat_reports::clear_cache();
        if cleared {
            println!(
                "Cleared compatibility-report dedup cache at {}",
                crate::compat_reports::cache_path().display()
            );
        } else {
            println!("No compatibility-report cache to clear.");
        }
        return Ok(());
    }
    if args.show_pending_reports {
        let pending = crate::compat_reports::drain_for_display();
        if pending.is_empty() {
            println!("No pending compatibility reports.");
            println!("Reports are populated during a compile run, not by `perry doctor` itself.");
            println!(
                "To exercise the path, run a compile that fires an unsupported-feature diagnostic."
            );
        } else {
            for r in &pending {
                println!("{}", serde_json::to_string_pretty(r).unwrap_or_default());
                println!();
            }
            println!("Total pending: {} (after redaction)", pending.len());
        }
        return Ok(());
    }

    let checks = vec![
        check_perry_version(),
        check_update_available(),
        check_clang(),
        check_system_linker(),
        check_runtime_library(),
        check_project_config(),
        check_compat_reports(),
    ];

    let has_errors = checks
        .iter()
        .any(|check| matches!(check.status, CheckStatus::Error));
    let has_warnings = checks
        .iter()
        .any(|check| matches!(check.status, CheckStatus::Warning));

    match format {
        OutputFormat::Text => {
            if !args.quiet {
                println!("Perry Doctor\n");
                println!("Environment Checks");
                println!("──────────────────");
            }

            for check in &checks {
                let (emoji, color_fn): (_, fn(&str) -> console::StyledObject<&str>) =
                    match check.status {
                        CheckStatus::Ok => (CHECK, |s| style(s).green()),
                        CheckStatus::Warning => (WARN, |s| style(s).yellow()),
                        CheckStatus::Error => (CROSS, |s| style(s).red()),
                    };

                let status_str = match check.status {
                    CheckStatus::Ok => "OK",
                    CheckStatus::Warning => "WARN",
                    CheckStatus::Error => "FAIL",
                };

                if args.quiet && matches!(check.status, CheckStatus::Ok) {
                    continue;
                }

                if use_color {
                    print!("  {}{}: ", emoji, check.name);
                    if let Some(ref details) = check.details {
                        println!("{}", color_fn(details));
                    } else {
                        println!("{}", color_fn(status_str));
                    }
                } else {
                    print!("  [{}] {}: ", status_str, check.name);
                    if let Some(ref details) = check.details {
                        println!("{}", details);
                    } else {
                        println!();
                    }
                }
            }

            if !args.quiet {
                println!();
                if has_errors {
                    println!("Some checks failed. Please fix the issues above.");
                } else if has_warnings {
                    println!("All critical checks passed with some warnings.");
                } else {
                    println!("All checks passed!");
                }
            }
        }
        OutputFormat::Json => {
            let results: Vec<_> = checks
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "name": c.name,
                        "status": match c.status {
                            CheckStatus::Ok => "ok",
                            CheckStatus::Warning => "warning",
                            CheckStatus::Error => "error",
                        },
                        "details": c.details,
                    })
                })
                .collect();

            let output = serde_json::json!({
                "success": !has_errors,
                "checks": results,
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
    }

    if has_errors {
        std::process::exit(1);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CheckStatus, classify_clang};
    use std::path::Path;

    #[test]
    fn clang_14_is_an_error_only_on_the_external_backend() {
        let classify = |external_backend| {
            classify_clang(
                Path::new("/usr/bin/clang"),
                Some("Ubuntu clang version 14.0.0-1ubuntu1.1"),
                external_backend,
            )
        };
        assert!(matches!(classify(true).status, CheckStatus::Error));
        let result = classify(false);
        assert!(matches!(result.status, CheckStatus::Warning));
        let details = result
            .details
            .expect("old clang should explain the failure");
        assert!(details.contains("too old (14 < 15)"));
        assert!(details.contains("PERRY_LLVM_CLANG"));
    }

    #[test]
    fn clang_15_is_accepted_and_unknown_wrappers_warn() {
        let supported = classify_clang(
            Path::new("/usr/bin/clang-15"),
            Some("Debian clang version 15.0.6"),
            true,
        );
        assert!(matches!(supported.status, CheckStatus::Ok));

        let unknown = classify_clang(
            Path::new("/opt/toolchain/clang"),
            Some("custom wrapper"),
            true,
        );
        assert!(matches!(unknown.status, CheckStatus::Warning));
    }
}
