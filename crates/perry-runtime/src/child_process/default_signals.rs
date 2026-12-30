//! A child starts with every signal at its default and none blocked, as libuv
//! starts one. `exec` keeps an ignored signal ignored, and the mask.

use std::process::{Child, Command};

/// `command.spawn()` of a program that does not inherit the signals this process
/// ignores (`nohup`) or blocks.
///
/// An ignored signal has a handler that does nothing while the child starts:
/// `exec` puts a caught signal back to its default. The signal still does not
/// end this process, and `Command` keeps to `posix_spawn`, which a `pre_exec`
/// hook would rule out (`options::cp_command_for_program`).
#[cfg(unix)]
pub(crate) fn spawn(command: &mut Command) -> std::io::Result<Child> {
    use std::sync::{Mutex, PoisonError};
    // Two agents that start children at once would take each other's handlers
    // for the program's own.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _lock = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);

    if blocks_signals() {
        use std::os::unix::process::CommandExt;
        // SAFETY: the hook only calls async-signal-safe functions.
        unsafe {
            command.pre_exec(|| {
                let mut none = std::mem::zeroed();
                libc::sigemptyset(&mut none);
                if libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let _caught = CaughtSignals::new();
    command.spawn()
}

#[cfg(not(unix))]
pub(crate) fn spawn(command: &mut Command) -> std::io::Result<Child> {
    command.spawn()
}

#[cfg(unix)]
fn blocks_signals() -> bool {
    // SAFETY: only reads the mask of this thread into a local.
    unsafe {
        let mut mask = std::mem::zeroed();
        libc::pthread_sigmask(libc::SIG_SETMASK, std::ptr::null(), &mut mask) == 0
            // The real-time signals of Linux too; elsewhere they are no members.
            && (1..=64).any(|signal| libc::sigismember(&mask, signal) == 1)
    }
}

#[cfg(unix)]
extern "C" fn do_nothing(_: libc::c_int) {}

/// The ignored signals that have [`do_nothing`] until this is dropped.
#[cfg(unix)]
struct CaughtSignals(Vec<(libc::c_int, libc::sigaction)>);

#[cfg(unix)]
impl CaughtSignals {
    fn new() -> Self {
        let mut caught = Vec::new();
        // The signals libuv resets. `Command` resets SIGPIPE, which every Perry
        // program ignores.
        for signal in (1..32).filter(|signal| *signal != libc::SIGPIPE) {
            // SAFETY: `sigaction` reads and writes locals; the handler does nothing.
            unsafe {
                let mut ignored: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, std::ptr::null(), &mut ignored) != 0
                    || ignored.sa_sigaction != libc::SIG_IGN
                {
                    continue;
                }
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = do_nothing as *const () as usize;
                action.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut action.sa_mask);
                if libc::sigaction(signal, &action, &mut ignored) != 0 {
                    continue;
                }
                if ignored.sa_sigaction == libc::SIG_IGN {
                    caught.push((signal, ignored));
                } else {
                    // Another thread subscribed to the signal since the look above.
                    libc::sigaction(signal, &ignored, std::ptr::null_mut());
                }
            }
        }
        Self(caught)
    }
}

#[cfg(unix)]
impl Drop for CaughtSignals {
    fn drop(&mut self) {
        for (signal, ignored) in &self.0 {
            // SAFETY: as in `new`.
            unsafe {
                let mut current: libc::sigaction = std::mem::zeroed();
                libc::sigaction(*signal, ignored, &mut current);
                // Another thread subscribed to the signal meanwhile: its handler stays.
                if current.sa_sigaction != do_nothing as *const () as usize {
                    libc::sigaction(*signal, &current, std::ptr::null_mut());
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    /// The signal that ends a shell which sends itself `name`; `None` when it survives.
    fn ended_by(name: &str) -> Option<i32> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &format!("kill -{name} $$")]);
        spawn(&mut command).unwrap().wait().unwrap().signal()
    }

    /// SIGVTALRM and SIGPROF end a program, and nothing else here uses them.
    #[test]
    fn a_child_starts_with_the_signals_its_parent_ignores_or_blocks() {
        // SAFETY: the disposition and the mask of this thread are put back below.
        unsafe {
            let before = libc::signal(libc::SIGVTALRM, libc::SIG_IGN);
            let ended = ended_by("VTALRM");
            assert_eq!(libc::signal(libc::SIGVTALRM, before), libc::SIG_IGN);
            assert_eq!(ended, Some(libc::SIGVTALRM));

            let (mut blocked, mut mask) = (std::mem::zeroed(), std::mem::zeroed());
            libc::sigemptyset(&mut blocked);
            libc::sigaddset(&mut blocked, libc::SIGPROF);
            libc::pthread_sigmask(libc::SIG_BLOCK, &blocked, &mut mask);
            let ended = ended_by("PROF");
            assert!(blocks_signals());
            libc::pthread_sigmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut());
            assert_eq!(ended, Some(libc::SIGPROF));
        }
    }
}
