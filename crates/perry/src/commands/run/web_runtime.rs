//! `perry run web`: compile a page, serve it on loopback, open it.

use anyhow::{Context, Result, anyhow};
use std::path::Path;
use std::process::{Child, Command};
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::static_server::StaticServer;
use super::web_target;
use crate::OutputFormat;

/// The `--target` name `perry run web` compiles for.
pub(super) const TARGET: &str = web_target::WEB;

/// Flags only a page understands, and the ones it cannot honour. Runs before
/// anything is built or uploaded.
pub(super) fn check_args(args: &super::RunArgs, target: Option<&str>) -> Result<()> {
    if target == Some(web_target::WEB_LEGACY) && args.remote {
        anyhow::bail!(
            "`perry run web-legacy --remote` is not available: the build hub has no target by that name. Build the previous backend locally with `perry run web-legacy`."
        );
    }
    if target != Some(TARGET) {
        if args.no_open {
            anyhow::bail!("--no-open only applies to `perry run web`");
        }
        return Ok(());
    }
    if args.remote {
        anyhow::bail!(
            "a web page builds locally only; drop --remote (`perry publish web` is the remote route)"
        );
    }
    if !args.program_args.is_empty() {
        anyhow::bail!("a web page has no command line; drop the arguments after `--`");
    }
    Ok(())
}

static STOP: AtomicBool = AtomicBool::new(false);
/// The signal that set `STOP`.
#[cfg(unix)]
static SIGNAL: AtomicI32 = AtomicI32::new(0);

/// Whether to open a browser: not on request, not for machine-readable output,
/// not on CI, and not on a Linux session without a display.
pub(super) fn should_open(
    no_open: bool,
    format: OutputFormat,
    env: impl Fn(&str) -> Option<String>,
) -> bool {
    let set = |name: &str| env(name).is_some_and(|value| !value.is_empty());
    if no_open || matches!(format, OutputFormat::Json) || set("CI") {
        return false;
    }
    !cfg!(target_os = "linux") || set("DISPLAY") || set("WAYLAND_DISPLAY")
}

#[cfg(unix)]
fn stop_on_interrupt() {
    extern "C" fn on_signal(signal: libc::c_int) {
        SIGNAL.store(signal, Ordering::SeqCst);
        STOP.store(true, Ordering::SeqCst);
    }
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

// Without a handler Ctrl-C ends the process by default; the output directory
// under the system temp directory is then left behind.
#[cfg(not(unix))]
fn stop_on_interrupt() {}

/// Held while the page compiles. An interrupt in that window removes `dir`
/// and then ends the process by the signal it received, which is how it ended
/// before the directory existed; once `serve` runs, the interrupt is a clean
/// stop instead. Dropping the guard waits for the watcher, so an interrupt
/// received before the drop is never lost to a compile that failed because the
/// same signal reached its children.
pub(super) struct CompileGuard {
    done: Arc<AtomicBool>,
    watcher: Option<std::thread::JoinHandle<()>>,
}

impl Drop for CompileGuard {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(watcher) = self.watcher.take() {
            watcher.thread().unpark();
            let _ = watcher.join();
        }
    }
}

pub(super) fn guard_compile(dir: &Path) -> CompileGuard {
    let done = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    let watcher = {
        stop_on_interrupt();
        let (done, dir) = (done.clone(), dir.to_path_buf());
        Some(std::thread::spawn(move || {
            loop {
                if STOP.load(Ordering::SeqCst) {
                    remove_page_dir(&dir);
                    let signal = SIGNAL.load(Ordering::SeqCst);
                    // SAFETY: restoring the default action and re-raising ends the process.
                    unsafe {
                        libc::signal(signal, libc::SIG_DFL);
                        libc::raise(signal);
                    }
                }
                if done.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::park_timeout(Duration::from_millis(20));
            }
        }))
    };
    #[cfg(not(unix))]
    let watcher = {
        let _ = dir;
        None
    };
    CompileGuard { done, watcher }
}

/// The compiler can still be writing into `dir` while it winds down, which
/// makes a removal fail half way.
#[cfg(unix)]
fn remove_page_dir(dir: &Path) {
    for _ in 0..10 {
        if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn open_browser(url: &str) -> Result<Child> {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]);
        command
    } else {
        Command::new("xdg-open")
    };
    command
        .arg(url)
        .spawn()
        .map_err(|e| anyhow!("Failed to open browser: {e}"))
}

/// Poll until `stop` is set. An opener that stays in the foreground must not
/// hold up Ctrl-C, and one that fails leaves the URL to the user.
fn wait_until_stopped(
    stop: &AtomicBool,
    mut opener: Option<Child>,
    url: &str,
    report: &mut dyn FnMut(String),
) {
    while !stop.load(Ordering::SeqCst) {
        if let Some(child) = opener.as_mut() {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) if status.success() => opener = None,
                Ok(Some(status)) => {
                    report(format!(
                        "The browser opener exited with {status}; open {url} yourself."
                    ));
                    opener = None;
                }
                Err(error) => {
                    report(format!(
                        "The browser opener failed: {error}; open {url} yourself."
                    ));
                    opener = None;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Serve the directory holding `index` until interrupted.
pub(super) fn serve(index: &Path, no_open: bool, format: OutputFormat) -> Result<()> {
    let dir = index
        .parent()
        .ok_or_else(|| anyhow!("web output {} has no directory", index.display()))?;
    let server = StaticServer::start(dir).context("start the local web server")?;
    let url = server.url();
    stop_on_interrupt();
    let open = should_open(no_open, format, |name| std::env::var(name).ok());
    match format {
        OutputFormat::Text => {
            println!();
            println!("Serving {} at {url}", dir.display());
            println!("Press Ctrl-C to stop.");
        }
        OutputFormat::Json => println!(
            "{}",
            serde_json::json!({ "target": TARGET, "url": url, "directory": dir })
        ),
    }
    let opener = open
        .then(|| open_browser(&url))
        .and_then(|started| match started {
            Ok(child) => Some(child),
            Err(error) => {
                eprintln!("{error}; open {url} yourself.");
                None
            }
        });
    wait_until_stopped(&STOP, opener, &url, &mut |line| eprintln!("{line}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, v)| v.to_string())
        }
    }

    fn args() -> super::super::RunArgs {
        super::super::RunArgs {
            positional: Vec::new(),
            simulator: None,
            device: None,
            enable_wasm_runtime: false,
            type_check: false,
            libc: None,
            local: false,
            remote: false,
            enable_geisterhand: false,
            geisterhand_port: None,
            no_open: false,
            program_args: Vec::new(),
        }
    }

    #[test]
    fn web_is_the_page_and_the_old_spellings_and_the_legacy_backend_resolve() {
        use super::super::{parse_platform, resolve_target};
        let target = |name| resolve_target(parse_platform(name), &args()).unwrap().0;
        for name in ["web", "web-runtime", "Web-Runtime", "wasm"] {
            assert_eq!(target(name).as_deref(), Some(TARGET), "{name}");
        }
        assert_eq!(
            target("web-legacy").as_deref(),
            Some(web_target::WEB_LEGACY)
        );
    }

    #[test]
    fn a_page_takes_no_remote_build_and_no_program_arguments() {
        assert!(check_args(&args(), Some(TARGET)).is_ok());
        let remote = super::super::RunArgs {
            remote: true,
            ..args()
        };
        assert!(
            check_args(&remote, Some(TARGET))
                .unwrap_err()
                .to_string()
                .contains("`perry publish web` is the remote route")
        );
        let with_args = super::super::RunArgs {
            program_args: vec!["--flag".into()],
            ..args()
        };
        assert!(
            check_args(&with_args, Some(TARGET))
                .unwrap_err()
                .to_string()
                .contains("no command line")
        );
    }

    #[test]
    fn the_previous_backend_takes_no_remote_build() {
        let remote = super::super::RunArgs {
            remote: true,
            ..args()
        };
        let message = check_args(&remote, Some(web_target::WEB_LEGACY))
            .unwrap_err()
            .to_string();
        assert!(message.contains("no target by that name"), "{message}");
        assert!(check_args(&args(), Some(web_target::WEB_LEGACY)).is_ok());
        assert!(check_args(&remote, Some("linux")).is_ok());
    }

    #[test]
    fn no_open_belongs_to_web_runtime_alone() {
        let quiet = super::super::RunArgs {
            no_open: true,
            ..args()
        };
        assert!(check_args(&quiet, Some(TARGET)).is_ok());
        assert!(
            check_args(&quiet, Some("linux"))
                .unwrap_err()
                .to_string()
                .contains("--no-open only applies")
        );
        assert!(check_args(&args(), Some("linux")).is_ok());
    }

    #[test]
    fn a_browser_opens_only_when_someone_can_see_it() {
        let display = [("DISPLAY", ":0")];
        assert!(
            should_open(false, OutputFormat::Text, env(&display)) || !cfg!(target_os = "linux")
        );
        assert!(!should_open(true, OutputFormat::Text, env(&display)));
        assert!(!should_open(false, OutputFormat::Json, env(&display)));
        assert!(!should_open(
            false,
            OutputFormat::Text,
            env(&[("CI", "true"), ("DISPLAY", ":0")])
        ));
        assert!(
            should_open(false, OutputFormat::Text, env(&[("CI", "")])) || cfg!(target_os = "linux")
        );
        if cfg!(target_os = "linux") {
            assert!(!should_open(false, OutputFormat::Text, env(&[])));
            assert!(should_open(
                false,
                OutputFormat::Text,
                env(&[("WAYLAND_DISPLAY", "wayland-0")])
            ));
        }
    }

    #[cfg(unix)]
    fn watch(script: &str, stop_after: Duration) -> (Vec<String>, Duration) {
        let stop = AtomicBool::new(false);
        let child = Command::new("sh").args(["-c", script]).spawn().unwrap();
        let started = std::time::Instant::now();
        let mut lines = Vec::new();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(stop_after);
                stop.store(true, Ordering::SeqCst);
            });
            wait_until_stopped(&stop, Some(child), "http://127.0.0.1:1/", &mut |line| {
                lines.push(line)
            });
        });
        (lines, started.elapsed())
    }

    #[cfg(unix)]
    #[test]
    fn a_foreground_opener_does_not_delay_the_interrupt() {
        let (lines, took) = watch("sleep 3", Duration::from_millis(300));
        assert!(lines.is_empty(), "{lines:?}");
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_opener_leaves_the_url_to_the_user() {
        let (lines, _) = watch("exit 3", Duration::from_millis(500));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("open http://127.0.0.1:1/ yourself"),
            "{lines:?}"
        );
    }
}
