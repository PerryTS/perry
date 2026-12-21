//! Shared UI test-mode plumbing used by every perry-ui-* backend.
//!
//! When `PERRY_UI_TEST_MODE=1` is set, UI backends schedule an early exit
//! after rendering a frame. Optional `PERRY_UI_SCREENSHOT_PATH` writes a PNG
//! of the main window before exiting. This exists so documentation-example
//! programs can be compiled and launched in CI without a human.

use crate::screenshot::Capture;
use std::io::Write;
use std::time::Duration;

const ENV_TEST_MODE: &str = "PERRY_UI_TEST_MODE";
const ENV_EXIT_DELAY_MS: &str = "PERRY_UI_TEST_EXIT_AFTER_MS";
const ENV_SCREENSHOT_PATH: &str = "PERRY_UI_SCREENSHOT_PATH";

const DEFAULT_EXIT_DELAY_MS: u32 = 200;

/// How long the program runs before it ends by itself, or `None` outside of the test mode. A
/// backend then calls [`save_screenshot`] and ends the program, with [`exit`] where its run loop
/// has no end.
pub fn exit_delay() -> Option<Duration> {
    is_test_mode().then(|| Duration::from_millis(exit_delay_ms().into()))
}

/// Write the picture of the window to `PERRY_UI_SCREENSHOT_PATH`, when that is set.
pub fn save_screenshot(capture: Capture) {
    let Some(path) = screenshot_path() else {
        return;
    };
    let Some(png) = crate::screenshot::png(capture) else {
        eprintln!("perry/ui: no window to write to {path}");
        return;
    };
    if let Err(error) = std::fs::write(&path, png) {
        eprintln!("perry/ui: {path}: {error}");
    }
}

pub fn exit() -> ! {
    // What the program printed is what a test reads.
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::exit(0);
}

fn is_test_mode() -> bool {
    match std::env::var(ENV_TEST_MODE) {
        Ok(v) => {
            let v = v.trim();
            !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
        }
        Err(_) => false,
    }
}

fn exit_delay_ms() -> u32 {
    std::env::var(ENV_EXIT_DELAY_MS)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(DEFAULT_EXIT_DELAY_MS)
}

fn screenshot_path() -> Option<String> {
    std::env::var(ENV_SCREENSHOT_PATH)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Serialize env-mutation tests. cargo test runs each `#[test]` in
    // parallel by default (one thread per CPU), and `std::env::set_var` /
    // `remove_var` are process-global — two tests touching the same env
    // var at once will see each other's mutations and race their
    // assertions. macos-14's CI runner has 3 vCPUs which made this rare;
    // the ubuntu-latest migration in v0.5.392 bumped that to 4 vCPUs and
    // surfaced `test_mode_off_for_falsy_values` as a flake. The Mutex
    // serializes EVERY env-mutating test in this mod regardless of which
    // var it touches, which is overkill but cheap (each test runs in
    // microseconds) and prevents future env-var collisions.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn with_env<F: FnOnce()>(key: &str, value: Option<&str>, f: F) {
        // Hold the lock for the entire setup → run → restore window so
        // concurrent tests can't observe partial state. PoisonError ignored
        // — a panicking test still leaves a usable lock for others.
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let prev = std::env::var(key).ok();
        match value {
            Some(v) => unsafe { std::env::set_var(key, v) },
            None => unsafe { std::env::remove_var(key) },
        }
        f();
        match prev {
            Some(v) => unsafe { std::env::set_var(key, v) },
            None => unsafe { std::env::remove_var(key) },
        }
    }

    #[test]
    fn test_mode_off_by_default() {
        with_env(ENV_TEST_MODE, None, || {
            assert!(!is_test_mode());
        });
    }

    #[test]
    fn test_mode_on_for_truthy_values() {
        with_env(ENV_TEST_MODE, Some("1"), || assert!(is_test_mode()));
        with_env(ENV_TEST_MODE, Some("true"), || assert!(is_test_mode()));
        with_env(ENV_TEST_MODE, Some("yes"), || assert!(is_test_mode()));
    }

    #[test]
    fn test_mode_off_for_falsy_values() {
        with_env(ENV_TEST_MODE, Some(""), || assert!(!is_test_mode()));
        with_env(ENV_TEST_MODE, Some("0"), || assert!(!is_test_mode()));
        with_env(ENV_TEST_MODE, Some("false"), || assert!(!is_test_mode()));
        with_env(ENV_TEST_MODE, Some("FALSE"), || assert!(!is_test_mode()));
    }

    #[test]
    fn exit_delay_default_and_override() {
        with_env(ENV_EXIT_DELAY_MS, None, || {
            assert_eq!(exit_delay_ms(), DEFAULT_EXIT_DELAY_MS);
        });
        with_env(ENV_EXIT_DELAY_MS, Some("750"), || {
            assert_eq!(exit_delay_ms(), 750);
        });
        with_env(ENV_EXIT_DELAY_MS, Some("garbage"), || {
            assert_eq!(exit_delay_ms(), DEFAULT_EXIT_DELAY_MS);
        });
    }

    #[test]
    fn screenshot_path_trims_and_rejects_empty() {
        with_env(ENV_SCREENSHOT_PATH, None, || {
            assert_eq!(screenshot_path(), None);
        });
        with_env(ENV_SCREENSHOT_PATH, Some("  "), || {
            assert_eq!(screenshot_path(), None);
        });
        with_env(ENV_SCREENSHOT_PATH, Some("/tmp/foo.png"), || {
            assert_eq!(screenshot_path().as_deref(), Some("/tmp/foo.png"));
        });
    }

    #[test]
    fn the_screenshot_is_written_where_the_variable_says() {
        use crate::screenshot::tests::{no_window, picture};
        let path = std::env::temp_dir().join(format!("perry-ui-shot-{}.png", std::process::id()));
        with_env(ENV_SCREENSHOT_PATH, path.to_str(), || {
            save_screenshot(no_window);
            assert!(!path.exists());
            save_screenshot(picture);
            assert_eq!(std::fs::read(&path).unwrap(), b"png");
        });
        std::fs::remove_file(&path).unwrap();
    }
}
