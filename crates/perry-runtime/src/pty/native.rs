//! POSIX pseudo-terminal primitives for the node-pty surface (#6563).
//!
//! Pure OS layer — no JSValues anywhere in this file, so every function is
//! callable from background threads and directly unit-testable. The JS-facing
//! wiring (IPty object, event pump) lives in `mod.rs` / `reactor.rs`.
//!
//! Model:
//! * [`open_pty_pair`] — `openpty(3)` with node-pty's sane default termios
//!   (echo on, canonical mode, ISIG, 38400 baud) and the requested winsize.
//! * [`spawn_in_pty`] uses std process creation with a pre-exec hook that takes
//!   the slave as the controlling terminal. Rust's exec error pipe reports
//!   invalid programs, arguments, and working directories to the parent.
//! * [`wait_child`] — blocking `waitpid` reap (run on a dedicated thread by
//!   the reactor), decoded to node's `(exitCode, signal)` split.
//! * [`resize_pty`] / [`signal_pid`] — `TIOCSWINSZ` and `kill(2)`.
//!
//! Works headless: the pty pair is allocated fresh — no controlling tty on
//! the parent is required (CI runners included).

use std::io;
use std::os::unix::io::RawFd;

/// Everything needed to launch one pty child. Built on the main thread from
/// the JS `spawn(file, args, options)` call.
pub(crate) struct PtySpawnRequest {
    pub file: String,
    pub args: Vec<String>,
    /// Full child environment (`TERM` already folded in by the caller).
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
}

/// A successfully launched pty child: the process id and the master side of
/// the pty (the slave lives on as fds 0/1/2 of the child only).
pub(crate) struct PtyChild {
    pub pid: i32,
    pub master: RawFd,
}

/// Another hold on the master; its descriptor is closed once, by the pump.
pub(super) fn share_master(master: &RawFd) -> RawFd {
    *master
}

/// node-pty's default termios (deps/pty.cc `assign(...)`): interactive line
/// discipline — canonical mode, echo on, ISIG — exactly what a real terminal
/// hands a login shell.
fn sane_termios() -> libc::termios {
    let mut term: libc::termios = unsafe { std::mem::zeroed() };
    term.c_iflag = libc::ICRNL | libc::IXON | libc::IXANY | libc::IMAXBEL | libc::BRKINT;
    term.c_iflag |= libc::IUTF8;
    term.c_oflag = libc::OPOST | libc::ONLCR;
    term.c_cflag = libc::CREAD | libc::CS8 | libc::HUPCL;
    term.c_lflag = libc::ICANON
        | libc::ISIG
        | libc::IEXTEN
        | libc::ECHO
        | libc::ECHOE
        | libc::ECHOK
        | libc::ECHOKE
        | libc::ECHOCTL;
    term.c_cc[libc::VEOF] = 4; // ^D
    term.c_cc[libc::VEOL] = 0xff; // disabled
    term.c_cc[libc::VEOL2] = 0xff;
    term.c_cc[libc::VERASE] = 0x7f; // DEL
    term.c_cc[libc::VWERASE] = 23; // ^W
    term.c_cc[libc::VKILL] = 21; // ^U
    term.c_cc[libc::VREPRINT] = 18; // ^R
    term.c_cc[libc::VINTR] = 3; // ^C
    term.c_cc[libc::VQUIT] = 0x1c; // ^\
    term.c_cc[libc::VSUSP] = 26; // ^Z
    term.c_cc[libc::VSTART] = 17; // ^Q
    term.c_cc[libc::VSTOP] = 19; // ^S
    term.c_cc[libc::VLNEXT] = 22; // ^V
    term.c_cc[libc::VDISCARD] = 15; // ^O
    term.c_cc[libc::VMIN] = 1;
    term.c_cc[libc::VTIME] = 0;
    unsafe {
        libc::cfsetispeed(&mut term, libc::B38400);
        libc::cfsetospeed(&mut term, libc::B38400);
    }
    term
}

fn winsize(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

/// Allocate a fresh master/slave pty pair with the sane termios + winsize
/// applied. The master is marked CLOEXEC so unrelated children (including
/// this pty's own exec'd child) never inherit it.
pub(crate) fn open_pty_pair(cols: u16, rows: u16) -> io::Result<(RawFd, RawFd)> {
    let mut master: libc::c_int = -1;
    let mut slave: libc::c_int = -1;
    let mut term = sane_termios();
    let mut ws = winsize(cols, rows);
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            &mut term,
            &mut ws,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    unsafe {
        libc::fcntl(master, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(slave, libc::F_SETFD, libc::FD_CLOEXEC);
    }
    Ok((master, slave))
}

/// Spawn with the slave as stdio and the controlling terminal. Rust's exec
/// error pipe reports cwd/exec failures synchronously and reaps failed children.
/// The pre_exec hook performs only async-signal-safe OS calls.
pub(crate) fn spawn_in_pty(req: &PtySpawnRequest) -> io::Result<PtyChild> {
    use std::os::unix::io::{FromRawFd, IntoRawFd};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    // A later FFI panic can abort libtest before captured native-test failures
    // are flushed. Test builds report each parent-side failure directly to
    // stderr; production expands each step to its original operation.
    macro_rules! spawn_step {
        ($stage:literal, $operation:expr_2021) => {{
            #[cfg(test)]
            let result = $operation.inspect_err(|error| {
                use std::io::Write;
                let _ = writeln!(
                    io::stderr().lock(),
                    "[pty-spawn-failed] stage={} file={:?} kind={:?} errno={:?}: {error}",
                    $stage,
                    req.file,
                    error.kind(),
                    error.raw_os_error(),
                );
            });
            #[cfg(not(test))]
            let result = $operation;
            result
        }};
    }
    let (master, slave) = spawn_step!("openpty", open_pty_pair(req.cols, req.rows))?;
    let master = unsafe { std::fs::File::from_raw_fd(master) };
    let slave = unsafe { std::fs::File::from_raw_fd(slave) };
    let mut command = Command::new(&req.file);
    command
        .args(&req.args)
        .env_clear()
        .envs(req.env.iter().cloned());
    if let Some(cwd) = &req.cwd {
        command.current_dir(cwd);
    }
    command.stdin(Stdio::from(spawn_step!("stdin clone", slave.try_clone())?));
    command.stdout(Stdio::from(spawn_step!("stdout clone", slave.try_clone())?));
    command.stderr(Stdio::from(slave));
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = spawn_step!(
        "spawn/exec",
        crate::child_process::default_signals::spawn(&mut command)
    )?;
    let pid = child.id() as i32;
    // Child::drop does not reap: the reactor's waiter owns waitpid.
    drop(child);
    Ok(PtyChild {
        pid,
        master: master.into_raw_fd(),
    })
}

/// Blocking reap of `pid`. Returns node-pty's `(exitCode, signal)` split:
/// a normal exit yields `(Some(status), None)`; death-by-signal yields
/// `(None, Some(signo))`.
pub(crate) fn wait_child(pid: i32) -> (Option<i32>, Option<i32>) {
    let mut status: libc::c_int = 0;
    loop {
        let r = unsafe { libc::waitpid(pid, &mut status, 0) };
        if r == -1 {
            if io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return (Some(-1), None);
        }
        break;
    }
    if libc::WIFEXITED(status) {
        (Some(libc::WEXITSTATUS(status)), None)
    } else if libc::WIFSIGNALED(status) {
        (None, Some(libc::WTERMSIG(status)))
    } else {
        (Some(-1), None)
    }
}

/// `TIOCSWINSZ` on the master — the kernel delivers `SIGWINCH` to the child's
/// foreground process group.
pub(crate) fn resize_pty(master: RawFd, cols: u16, rows: u16) -> bool {
    let ws = winsize(cols, rows);
    unsafe { libc::ioctl(master, libc::TIOCSWINSZ as _, &ws) == 0 }
}

/// Switch the slave-side line discipline through the master descriptor. A
/// disabled raw mode restores the same deterministic cooked settings used at
/// PTY creation, which is the useful Bun.Terminal contract for reusable
/// terminals.
pub(crate) fn set_raw_mode(master: RawFd, enabled: bool) -> bool {
    let term = if enabled {
        let mut current: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(master, &mut current) } != 0 {
            return false;
        }
        unsafe { libc::cfmakeraw(&mut current) };
        current
    } else {
        sane_termios()
    };
    unsafe { libc::tcsetattr(master, libc::TCSANOW, &term) == 0 }
}

/// `kill(2)` — deliver `signo` to `pid`.
pub(crate) fn signal_pid(pid: i32, signo: i32) -> bool {
    unsafe { libc::kill(pid, signo) == 0 }
}

/// Read the current winsize back off a pty fd (test support).
#[cfg(test)]
pub(crate) fn read_winsize(fd: RawFd) -> Option<(u16, u16)> {
    let mut ws = winsize(0, 0);
    let rc = unsafe { libc::ioctl(fd, libc::TIOCGWINSZ as _, &mut ws) };
    if rc == 0 {
        Some((ws.ws_col, ws.ws_row))
    } else {
        None
    }
}

/// Test gate: can this host open a pseudo-terminal at all?
///
/// A host without a mounted `devpts` (a minimal container, a locked-down CI
/// box) fails `openpty` for every caller, so every spawn-in-a-pty fixture
/// fails there for a reason that has nothing to do with the code under test.
/// Worse, the JS-facing `js_pty_spawn` is an `extern "C"` function that
/// reports the failure by throwing, and an exception unwinding out of it
/// aborts the whole libtest process, taking every other test down with it.
/// Such a fixture therefore skips (loudly) on a host that cannot open a pty;
/// `PERRY_REQUIRE_PTY=1` turns the skip into a failure for hosts that are
/// supposed to have ptys.
#[cfg(test)]
pub(crate) fn host_has_ptys() -> bool {
    match open_pty_pair(80, 24) {
        Ok((master, slave)) => {
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            true
        }
        Err(err) => {
            assert!(
                crate::agent_state::env::std_var_os("PERRY_REQUIRE_PTY").is_none(),
                "PERRY_REQUIRE_PTY is set but this host cannot open a pty: {err}"
            );
            eprintln!(
                "SKIPPED: this host cannot open a pty ({err}); mount devpts, or set \
                 PERRY_REQUIRE_PTY=1 to make this a failure"
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::io::FromRawFd;

    fn base_env() -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = crate::agent_state::env::std_vars().collect();
        env.retain(|(k, _)| k != "TERM");
        env.push(("TERM".to_string(), "xterm-256color".to_string()));
        env
    }

    /// Read the master until EOF/EIO (child exited and released the slave).
    fn drain_master(master: RawFd) -> Vec<u8> {
        // Take ownership so the fd closes at the end of the test.
        let mut f = unsafe { std::fs::File::from_raw_fd(master) };
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match f.read(&mut buf) {
                Ok(0) | Err(_) => break, // Linux reports EIO at pty EOF
                Ok(n) => out.extend_from_slice(&buf[..n]),
            }
        }
        out
    }

    #[test]
    fn pty_shell_echo_roundtrip_and_clean_exit() {
        if !host_has_ptys() {
            return;
        }
        // Headless-safe: the pty pair is allocated fresh; no controlling tty
        // on the test process is needed.
        let child = spawn_in_pty(&PtySpawnRequest {
            file: "sh".to_string(),
            args: Vec::new(),
            env: base_env(),
            cwd: None,
            cols: 80,
            rows: 24,
        })
        .expect("spawn sh in pty");
        assert!(child.pid > 0);

        // The command's echo prints "PTY_%s" while the output prints
        // "PTY_OK", so the assertion can't be satisfied by the echo alone.
        let script = b"printf 'PTY_%s\\n' OK\nexit\n";
        let n = unsafe {
            libc::write(
                child.master,
                script.as_ptr() as *const libc::c_void,
                script.len(),
            )
        };
        assert_eq!(n as usize, script.len(), "write to pty master");

        let out = drain_master(child.master);
        let text = String::from_utf8_lossy(&out);
        assert!(
            text.contains("PTY_OK"),
            "shell output must round-trip through the pty; got: {text:?}"
        );

        let (code, signal) = wait_child(child.pid);
        assert_eq!(code, Some(0), "clean `exit` must reap as exit code 0");
        assert_eq!(signal, None);
    }

    #[test]
    fn pty_kill_sigterm_reports_signal() {
        if !host_has_ptys() {
            return;
        }
        // `sleep` (not an interactive shell — interactive shells ignore
        // SIGTERM) so the signal actually terminates the child.
        let child = spawn_in_pty(&PtySpawnRequest {
            file: "sleep".to_string(),
            args: vec!["30".to_string()],
            env: base_env(),
            cwd: None,
            cols: 80,
            rows: 24,
        })
        .expect("spawn sleep in pty");

        // Give it a beat to exec, then terminate.
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(signal_pid(child.pid, libc::SIGTERM), "kill(SIGTERM)");

        let (code, signal) = wait_child(child.pid);
        assert_eq!(signal, Some(libc::SIGTERM), "must reap as signal death");
        assert_eq!(code, None);
        unsafe {
            libc::close(child.master);
        }
    }

    #[test]
    fn pty_resize_applies_winsize() {
        if !host_has_ptys() {
            return;
        }
        let (master, slave) = open_pty_pair(80, 24).expect("openpty");
        assert_eq!(read_winsize(master), Some((80, 24)));
        assert!(resize_pty(master, 120, 40));
        assert_eq!(read_winsize(slave), Some((120, 40)));
        unsafe {
            libc::close(master);
            libc::close(slave);
        }
    }

    #[test]
    fn pty_spawn_enoent_is_reported() {
        if !host_has_ptys() {
            return;
        }
        let err = spawn_in_pty(&PtySpawnRequest {
            file: "definitely-not-a-real-binary-6563".to_string(),
            args: Vec::new(),
            env: vec![("PATH".to_string(), "/nonexistent-dir".to_string())],
            cwd: None,
            cols: 80,
            rows: 24,
        });
        let error = err
            .err()
            .expect("exec failure must reach the spawning thread");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
