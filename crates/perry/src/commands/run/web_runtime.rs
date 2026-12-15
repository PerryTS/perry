//! `perry run web-runtime`: compile a page, serve it on loopback, open it.

use anyhow::{anyhow, Context, Result};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::static_server::StaticServer;
use crate::OutputFormat;

/// The `--target` name `perry run web-runtime` compiles for.
pub(super) const TARGET: &str = "web-runtime";

/// A page is built locally and has no command line to receive arguments.
pub(super) fn check_args(args: &super::RunArgs) -> Result<()> {
    if args.remote {
        anyhow::bail!("web-runtime builds locally only; drop --remote");
    }
    if !args.program_args.is_empty() {
        anyhow::bail!("a web-runtime page has no command line; drop the arguments after `--`");
    }
    Ok(())
}

static STOP: AtomicBool = AtomicBool::new(false);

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
    extern "C" fn on_signal(_: libc::c_int) {
        STOP.store(true, Ordering::SeqCst);
    }
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as libc::sighandler_t);
    }
}

// Without a handler Ctrl-C ends the process by default; the output directory
// under the system temp directory is then left behind.
#[cfg(not(unix))]
fn stop_on_interrupt() {}

fn open_browser(url: &str) -> Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]);
        command
    } else {
        Command::new("xdg-open")
    };
    let status = command
        .arg(url)
        .status()
        .map_err(|e| anyhow!("Failed to open browser: {e}"))?;
    if !status.success() {
        anyhow::bail!("The browser opener exited with {status}");
    }
    Ok(())
}

/// Serve the directory holding `index` until interrupted.
pub(super) fn serve(index: &Path, no_open: bool, format: OutputFormat) -> Result<()> {
    let dir = index
        .parent()
        .ok_or_else(|| anyhow!("web-runtime output {} has no directory", index.display()))?;
    let server = StaticServer::start(dir).context("start the local web server")?;
    let url = server.url();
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
    stop_on_interrupt();
    if open {
        if let Err(error) = open_browser(&url) {
            eprintln!("{error}; open {url} yourself.");
        }
    }
    while !STOP.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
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
    fn web_keeps_the_legacy_target_and_web_runtime_is_its_own() {
        use super::super::{parse_platform, resolve_target};
        let target = |name| resolve_target(parse_platform(name), &args()).unwrap().0;
        assert_eq!(target("web").as_deref(), Some("web"));
        assert_eq!(target("web-runtime").as_deref(), Some(TARGET));
        assert_eq!(target("Web-Runtime").as_deref(), Some(TARGET));
    }

    #[test]
    fn a_page_takes_no_remote_build_and_no_program_arguments() {
        assert!(check_args(&args()).is_ok());
        let remote = super::super::RunArgs {
            remote: true,
            ..args()
        };
        assert!(check_args(&remote)
            .unwrap_err()
            .to_string()
            .contains("--remote"));
        let with_args = super::super::RunArgs {
            program_args: vec!["--flag".into()],
            ..args()
        };
        assert!(check_args(&with_args)
            .unwrap_err()
            .to_string()
            .contains("no command line"));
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
}
