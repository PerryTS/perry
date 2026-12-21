//! Crash log persistence — writes panic/signal info to ~/.hone/crash.log
//! so the TypeScript telemetry layer can report it via Chirp on next launch.
//!
//! On the sandboxed systems `$HOME` is the app container, so the file lands
//! inside it.

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::sync::atomic::{AtomicBool, Ordering};

/// Only the user may read the file: a panic message can hold data of the program.
const PRIVATE: u32 = 0o600;

/// The file holds the message of a panic. The abort that follows must not replace it.
static PANIC_SAVED: AtomicBool = AtomicBool::new(false);

/// Pre-computed crash log path as a null-terminated C string for signal-handler safety.
static mut CRASH_LOG_PATH_BUF: [u8; 512] = [0u8; 512];
static mut CRASH_LOG_PATH_LEN: usize = 0;

/// Get the crash log path (~/.hone/crash.log), ensuring the directory exists.
fn crash_log_path() -> Option<String> {
    if let Ok(home) = std::env::var("HOME") {
        let dir = format!("{}/.hone", home);
        let _ = std::fs::create_dir_all(&dir);
        Some(format!("{}/crash.log", dir))
    } else {
        None
    }
}

/// Write a crash entry to the crash log file (overwrites any previous entry).
fn write_crash(crash_type: &str, message: &str) -> std::io::Result<()> {
    let path = crash_log_path().ok_or(std::io::ErrorKind::NotFound)?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(PRIVATE)
        .open(path)?;
    // `mode` applies only to a file that `open` creates.
    f.set_permissions(std::fs::Permissions::from_mode(PRIVATE))?;
    writeln!(f, "{crash_type}:{message}")
}

/// Install global panic hook and signal handlers.
pub fn install_crash_hooks() {
    // Pre-compute the path as a C string for signal handler use
    if let Some(path) = crash_log_path() {
        let bytes = path.as_bytes();
        let len = bytes.len().min(511);
        unsafe {
            CRASH_LOG_PATH_BUF[..len].copy_from_slice(&bytes[..len]);
            CRASH_LOG_PATH_BUF[len] = 0;
            CRASH_LOG_PATH_LEN = len;
        }
    }

    std::panic::set_hook(Box::new(|info| {
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown".to_string()
        };

        let location = if let Some(loc) = info.location() {
            format!(" at {}:{}", loc.file(), loc.line())
        } else {
            String::new()
        };

        if write_crash("panic", &format!("{}{}", msg, location)).is_ok() {
            PANIC_SAVED.store(true, Ordering::Release);
        }
        #[cfg(target_os = "macos")]
        eprintln!("[hone] FATAL: {}{}", msg, location);
        #[cfg(not(target_os = "macos"))]
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/tmp/hone-crash.log")
        {
            let _ = writeln!(f, "[hone] FATAL: {}{}", msg, location);
        }
    }));

    unsafe {
        libc::signal(
            libc::SIGSEGV,
            signal_handler as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGBUS,
            signal_handler as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGABRT,
            signal_handler as *const () as libc::sighandler_t,
        );
    }
}

extern "C" fn signal_handler(sig: libc::c_int) {
    let msg: &[u8] = match sig {
        libc::SIGSEGV => b"signal:SIGSEGV\n",
        libc::SIGBUS => b"signal:SIGBUS\n",
        libc::SIGABRT => b"signal:SIGABRT\n",
        _ => b"signal:unknown\n",
    };

    let panic_saved = sig == libc::SIGABRT && PANIC_SAVED.load(Ordering::Acquire);
    unsafe {
        if CRASH_LOG_PATH_LEN > 0 && !panic_saved {
            let fd = libc::open(
                (&raw const CRASH_LOG_PATH_BUF).cast::<libc::c_char>(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
                PRIVATE as libc::c_uint,
            );
            if fd >= 0 {
                libc::write(fd, msg.as_ptr() as *const libc::c_void, msg.len());
                libc::close(fd);
            }
        }

        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    const CRASH: &str = "PERRY_TEST_CRASH";

    /// The program that crashes. It does nothing unless `crash` starts it.
    #[test]
    fn child() {
        let Ok(crash) = std::env::var(CRASH) else {
            return;
        };
        install_crash_hooks();
        match crash.as_str() {
            "panic" => panic!("the message"),
            "segv" => {
                PANIC_SAVED.store(true, Ordering::Release);
                unsafe { libc::raise(libc::SIGSEGV) };
            }
            _ => {}
        }
        std::process::abort();
    }

    /// Crash a child whose log already exists and is public, and return the log.
    fn crash(how: &str) -> String {
        let home = std::env::temp_dir().join(format!("perry-crash-{}-{how}", std::process::id()));
        let log = home.join(".hone/crash.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, "old").unwrap();
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_log::tests::child"])
            .env("HOME", &home)
            .env(CRASH, how)
            .output()
            .unwrap()
            .status;
        assert!(!status.success());
        let text = std::fs::read_to_string(&log).unwrap();
        if text.starts_with("panic:") {
            let mode = std::fs::metadata(&log).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, PRIVATE);
        }
        std::fs::remove_dir_all(home).unwrap();
        text
    }

    #[test]
    fn the_abort_of_a_panic_keeps_its_message() {
        assert!(crash("panic").starts_with("panic:the message at "));
    }

    #[test]
    fn another_signal_is_recorded() {
        assert_eq!(crash("abort"), "signal:SIGABRT\n");
        assert_eq!(crash("segv"), "signal:SIGSEGV\n");
    }
}
