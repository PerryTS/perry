//! Per-program process state (`perry_embedded_agent_run_v2`). These tests
//! install and remove the image-wide agent configuration: run them with
//! `RUST_TEST_THREADS=1`, like every perry-runtime test.

use super::*;
use crate::embedded_agent::{EmbeddedMain, perry_embedded_agent_run_v2};
use std::ffi::CString;
use std::path::Path;
use std::sync::Mutex;

/// What a test's agent `main` reports back to the test thread.
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn seen(line: impl Into<String>) {
    SEEN.lock().unwrap().push(line.into());
}

fn take_seen() -> Vec<String> {
    std::mem::take(&mut *SEEN.lock().unwrap())
}

/// Owned C strings for one `PerryAgentConfigV1`.
#[derive(Default)]
struct Config {
    argv: Vec<CString>,
    argv_ptrs: Vec<*const c_char>,
    env: Vec<CString>,
    env_ptrs: Vec<*const c_char>,
    exec_path: Option<CString>,
    title: Option<CString>,
    entry_path: Option<CString>,
    cwd: Option<CString>,
    stdio: Vec<isize>,
    heap_limit: u64,
}

impl Config {
    fn raw(&mut self) -> PerryAgentConfigV1 {
        self.argv_ptrs = self.argv.iter().map(|s| s.as_ptr()).collect();
        self.env_ptrs = self.env.iter().map(|s| s.as_ptr()).collect();
        let opt = |s: &Option<CString>| s.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
        PerryAgentConfigV1 {
            struct_size: std::mem::size_of::<PerryAgentConfigV1>() as u32,
            flags: 0,
            label: std::ptr::null(),
            argc: self.argv_ptrs.len(),
            argv: if self.argv.is_empty() {
                std::ptr::null()
            } else {
                self.argv_ptrs.as_ptr()
            },
            entry_path: opt(&self.entry_path),
            exec_path: opt(&self.exec_path),
            title: opt(&self.title),
            cwd: opt(&self.cwd),
            envc: self.env_ptrs.len(),
            envp: if self.env.is_empty() {
                std::ptr::null()
            } else {
                self.env_ptrs.as_ptr()
            },
            stdio_count: self.stdio.len(),
            stdio: if self.stdio.is_empty() {
                std::ptr::null()
            } else {
                self.stdio.as_ptr()
            },
            heap_limit_bytes: self.heap_limit,
            host_data: std::ptr::null_mut(),
            spawn: None,
            child_exit_code: None,
            child_kill: None,
            child_release: None,
            fatal: None,
        }
    }
}

fn c(s: &str) -> CString {
    CString::new(s).unwrap()
}

/// Run `entry` as an embedded agent on its own thread (as a host does).
fn run(config: &mut Config, entry: EmbeddedMain) -> i32 {
    let raw = config.raw();
    let raw_addr = &raw as *const PerryAgentConfigV1 as usize;
    std::thread::scope(|scope| {
        scope
            .spawn(move || unsafe {
                perry_embedded_agent_run_v2(entry, raw_addr as *const PerryAgentConfigV1)
            })
            .join()
            .expect("agent thread panicked")
    })
}

/// Poll this agent's interrupt point until a requested termination lands
/// (it unwinds out of here), or give up after 5 s.
fn poll_until_terminated() -> i32 {
    for _ in 0..5000 {
        crate::loop_interrupt::js_loop_interrupt();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    99
}

// ─── os_path ─────────────────────────────────────────────────────────────────

#[cfg(windows)]
#[test]
fn os_path_resolves_every_windows_form_against_the_agent_directory() {
    let dir = Path::new(r"D:\work\app");
    let cases = [
        ("x.txt", r"D:\work\app\x.txt"),
        (r"..\y", r"D:\work\app\..\y"),
        (r".\z", r"D:\work\app\.\z"),
        (r"\root.txt", r"D:\root.txt"),
        ("D:rel", r"D:\work\app\rel"),
        ("d:rel", r"D:\work\app\rel"),
        ("E:rel", r"E:\rel"),
        (r"C:\abs\p", r"C:\abs\p"),
        (r"\\server\share\f", r"\\server\share\f"),
        (r"\\?\C:\verbatim", r"\\?\C:\verbatim"),
        ("", ""),
    ];
    for (input, want) in cases {
        let got = cwd::resolve_against(dir, Path::new(input));
        assert_eq!(
            got.as_os_str(),
            std::ffi::OsStr::new(want),
            "input {input:?}"
        );
    }
    let unc = Path::new(r"\\server\share\proj");
    assert_eq!(
        cwd::resolve_against(unc, Path::new(r"\top")).as_os_str(),
        std::ffi::OsStr::new(r"\\server\share\top")
    );
    assert_eq!(
        cwd::normalize(Path::new(r"C:\a\b\..\.\c")),
        Path::new(r"C:\a\c")
    );
    assert_eq!(cwd::normalize(Path::new(r"C:\..")), Path::new(r"C:\"));
}

#[cfg(unix)]
#[test]
fn os_path_resolves_relative_paths_against_the_agent_directory() {
    let dir = Path::new("/work/app");
    assert_eq!(
        cwd::resolve_against(dir, Path::new("x")),
        Path::new("/work/app/x")
    );
    assert_eq!(
        cwd::resolve_against(dir, Path::new("../y")),
        Path::new("/work/app/../y")
    );
    assert_eq!(
        cwd::resolve_against(dir, Path::new("/abs")),
        Path::new("/abs")
    );
}

#[test]
fn a_stock_program_sees_the_os_paths_unchanged() {
    uninstall();
    assert!(!active());
    assert_eq!(os_path(Path::new("rel")), Path::new("rel"));
    assert_eq!(cwd().unwrap(), std::env::current_dir().unwrap());
}

#[test]
fn env_entries_split_like_the_windows_block() {
    assert_eq!(env::split_entry("A=1"), Some(("A".into(), "1".into())));
    assert_eq!(env::split_entry("A=b=c"), Some(("A".into(), "b=c".into())));
    assert_eq!(
        env::split_entry("=C:=C:\\x"),
        Some(("=C:".into(), "C:\\x".into()))
    );
    assert_eq!(env::split_entry("novalue"), None);
}

// ─── cwd and env isolation ───────────────────────────────────────────────────

extern "C-unwind" fn chdir_and_set_env() -> i32 {
    seen(cwd_string());
    // A relative chdir resolves against the agent's directory.
    if set_cwd("sub").is_err() {
        return 10;
    }
    seen(cwd_string());
    seen(format!("rel-exists={}", fs::path_exists("marker.txt")));
    seen(format!(
        "host-var={:?}",
        env::var("PERRY_AGENT_TEST_HOST_VAR")
    ));
    seen(format!("given={:?}", env::var("AGENT_GIVEN")));
    env::set_var("PERRY_AGENT_TEST_AGENT_VAR", "from-agent");
    let err = set_cwd("does-not-exist").unwrap_err();
    seen(format!("missing={:?}", err.kind()));
    7
}

#[test]
fn run_v2_isolates_cwd_and_env_in_both_directions() {
    let _cwd_lock = crate::test_support::process_cwd_test_lock();
    let base = std::env::temp_dir().join(format!("perry-agent-state-{}", std::process::id()));
    let sub = base.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("marker.txt"), "x").unwrap();
    let host_cwd = std::env::current_dir().unwrap();
    unsafe { std::env::set_var("PERRY_AGENT_TEST_HOST_VAR", "from-host") };
    unsafe { std::env::remove_var("PERRY_AGENT_TEST_AGENT_VAR") };

    let mut config = Config {
        cwd: Some(c(&base.to_string_lossy())),
        env: vec![c("AGENT_GIVEN=yes")],
        ..Config::default()
    };
    let code = run(&mut config, chdir_and_set_env);
    let lines = take_seen();
    assert_eq!(code, 7, "{lines:?}");
    assert_eq!(lines[0], base.to_string_lossy());
    assert_eq!(lines[1], sub.to_string_lossy());
    assert_eq!(lines[2], "rel-exists=true");
    assert_eq!(
        lines[3], "host-var=None",
        "the host's variable is not the agent's"
    );
    assert_eq!(lines[4], "given=Some(\"yes\")");
    assert_eq!(lines[5], "missing=NotFound");
    // The host's state did not move.
    assert_eq!(std::env::current_dir().unwrap(), host_cwd);
    assert!(std::env::var_os("PERRY_AGENT_TEST_AGENT_VAR").is_none());
    assert!(!active(), "the configuration ends with the run");
    unsafe { std::env::remove_var("PERRY_AGENT_TEST_HOST_VAR") };
    let _ = std::fs::remove_dir_all(&base);
}

extern "C-unwind" fn win32_resolve_relative() -> i32 {
    let leaf = crate::string::js_string_from_bytes(b"leaf".as_ptr(), 4);
    let arg = f64::from_bits(crate::value::JSValue::string_ptr(leaf).bits());
    let out = crate::path::path_resolve_args(&[arg], true);
    let len = unsafe { (*out).byte_len as usize };
    let bytes = unsafe { std::slice::from_raw_parts(crate::string::string_data(out), len) };
    seen(String::from_utf8_lossy(bytes).into_owned());
    0
}

/// `path.win32.resolve("leaf")` in an embedded agent resolves against the
/// agent's directory, not the host's, as every other relative path does.
#[test]
fn win32_resolve_reads_the_agent_directory() {
    let _cwd_lock = crate::test_support::process_cwd_test_lock();
    let base = std::env::temp_dir().join(format!("perry-agent-w32-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    let mut config = Config {
        cwd: Some(c(&base.to_string_lossy())),
        ..Config::default()
    };
    assert_eq!(run(&mut config, win32_resolve_relative), 0);
    let lines = take_seen();
    let expected = format!("{}\\leaf", base.to_string_lossy().replace('/', "\\"));
    assert_eq!(lines, [expected]);
    let _ = std::fs::remove_dir_all(&base);
}

extern "C-unwind" fn win32_resolve_drive_relative() -> i32 {
    let leaf = crate::string::js_string_from_bytes(b"D:leaf".as_ptr(), 6);
    let arg = f64::from_bits(crate::value::JSValue::string_ptr(leaf).bits());
    let out = crate::path::path_resolve_args(&[arg], true);
    let len = unsafe { (*out).byte_len as usize };
    let bytes = unsafe { std::slice::from_raw_parts(crate::string::string_data(out), len) };
    seen(String::from_utf8_lossy(bytes).into_owned());
    0
}

/// `path.win32.resolve("D:leaf")` reads the drive's directory from the
/// agent's `=D:` variable, not the host's environment block.
#[test]
fn win32_resolve_reads_the_agent_drive_variable() {
    let mut config = Config {
        env: vec![c(r"=D:=D:\agent")],
        ..Config::default()
    };
    assert_eq!(run(&mut config, win32_resolve_drive_relative), 0);
    assert_eq!(take_seen(), [r"D:\agent\leaf"]);
}

// ─── argv / execPath / title ─────────────────────────────────────────────────

extern "C-unwind" fn report_identity() -> i32 {
    seen(
        crate::process::process_args_lossy()
            .collect::<Vec<_>>()
            .join("|"),
    );
    seen(crate::process::process_exec_path_string());
    seen(title().unwrap_or_default());
    seen(entry_path().unwrap_or_default());
    0
}

#[test]
fn run_v2_injects_argv_exec_path_and_title() {
    let mut config = Config {
        argv: vec![c("launcher"), c("--bootstrap-fd"), c("3")],
        exec_path: Some(c(r"C:\apps\host.exe")),
        title: Some(c("host")),
        entry_path: Some(c(r"C:\apps\server\bin.mjs")),
        ..Config::default()
    };
    assert_eq!(run(&mut config, report_identity), 0);
    assert_eq!(
        take_seen(),
        [
            "launcher|--bootstrap-fd|3",
            r"C:\apps\host.exe",
            "host",
            r"C:\apps\server\bin.mjs"
        ]
    );
    // Stock again afterwards.
    assert_ne!(
        crate::process::process_exec_path_string(),
        r"C:\apps\host.exe"
    );
}

// ─── stdio ───────────────────────────────────────────────────────────────────

extern "C-unwind" fn write_and_read_fds() -> i32 {
    use std::io::{Read, Write};
    let _ = stdio::stdout().lock().write_all(b"to-stdout\n");
    stdio::write_stderr_line("to-stderr");
    seen(format!("tty={}", stdio::stdout().is_terminal()));
    let mut buf = Vec::new();
    seen(format!(
        "stdin={:?}",
        stdio::read_stdin_to_end(&mut buf).map(|_| buf.len()).ok()
    ));
    let mut fd3 = stdio::clone_fd(3).expect("fd 3 is open");
    let mut text = String::new();
    fd3.read_to_string(&mut text).unwrap();
    seen(format!("fd3={text}"));
    seen(format!("fd4={}", stdio::clone_fd(4).is_some()));
    let seed = stdio::registry_seed().unwrap();
    seen(format!(
        "registry={:?}",
        seed.iter().map(|(fd, _)| *fd).collect::<Vec<_>>()
    ));
    0
}

#[cfg(windows)]
fn raw(handle: &impl std::os::windows::io::AsRawHandle) -> isize {
    handle.as_raw_handle() as isize
}

#[cfg(unix)]
fn raw(handle: &impl std::os::fd::AsRawFd) -> isize {
    handle.as_raw_fd() as isize
}

#[test]
fn run_v2_uses_the_host_handles_for_stdio_and_fd_3() {
    use std::io::{Read, Write};
    let (mut out_r, out_w) = std::io::pipe().unwrap();
    let (mut err_r, err_w) = std::io::pipe().unwrap();
    let (fd3_r, mut fd3_w) = std::io::pipe().unwrap();
    fd3_w.write_all(b"{\"bootstrap\":1}").unwrap();
    drop(fd3_w);
    let mut config = Config {
        // stdin not given (0): the null device.
        stdio: vec![0, raw(&out_w), raw(&err_w), raw(&fd3_r)],
        ..Config::default()
    };
    assert_eq!(run(&mut config, write_and_read_fds), 0);
    // The runtime duplicated the handles; ours close here, so EOF follows.
    drop((out_w, err_w, fd3_r));
    let mut out = String::new();
    out_r.read_to_string(&mut out).unwrap();
    let mut err = String::new();
    err_r.read_to_string(&mut err).unwrap();
    assert_eq!(out, "to-stdout\n");
    assert_eq!(err.trim_end(), "to-stderr");
    assert_eq!(
        take_seen(),
        [
            "tty=false",
            "stdin=Some(0)",
            "fd3={\"bootstrap\":1}",
            "fd4=false",
            "registry=[0, 1, 2, 3]"
        ]
    );
}

// ─── child processes ─────────────────────────────────────────────────────────

extern "C-unwind" fn spawn_reports_cwd_and_env() -> i32 {
    let mut command = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/d", "/c", "cd & echo %AGENT_CHILD_VAR%"]);
        c
    } else {
        let mut c = std::process::Command::new("/bin/sh");
        c.args(["-c", "pwd; echo $AGENT_CHILD_VAR"]);
        c
    };
    apply_command_defaults(&mut command);
    // `cmd` and `sh` need their own variables (SystemRoot, PATH).
    for name in ["SystemRoot", "PATH", "ComSpec"] {
        if let Some(v) = std::env::var_os(name) {
            command.env(name, v);
        }
    }
    let out = command.output().expect("spawn");
    seen(String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"));
    0
}

#[test]
fn a_child_process_starts_in_the_agent_directory_with_the_agent_environment() {
    let base = std::env::temp_dir().join(format!("perry-agent-child-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    // The child reports its directory resolved (macOS: /var is /private/var).
    let base = std::fs::canonicalize(&base).unwrap();
    unsafe { std::env::remove_var("AGENT_CHILD_VAR") };
    let mut config = Config {
        cwd: Some(c(&base.to_string_lossy())),
        env: vec![c("AGENT_CHILD_VAR=agent-env")],
        ..Config::default()
    };
    assert_eq!(run(&mut config, spawn_reports_cwd_and_env), 0);
    let out = take_seen().join("");
    let mut lines = out.lines();
    assert_eq!(
        lines.next().map(|l| l.trim().to_lowercase()),
        // A child started in a verbatim directory reports the plain one.
        Some(
            base.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_lowercase()
        )
    );
    assert_eq!(lines.next().map(str::trim), Some("agent-env"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_spawn_of_the_agents_own_executable_is_recognized() {
    let mut config = Config {
        exec_path: Some(c(if cfg!(windows) {
            r"C:\apps\Host.exe"
        } else {
            "/apps/host"
        })),
        cwd: Some(c(if cfg!(windows) { r"C:\apps" } else { "/apps" })),
        ..Config::default()
    };
    let raw = config.raw();
    unsafe { install(&raw).unwrap() };
    if cfg!(windows) {
        assert!(spawn::is_self_program(r"C:\apps\host.exe"));
        assert!(spawn::is_self_program("C:/apps/HOST.EXE"));
        assert!(spawn::is_self_program(r".\host.exe"));
        assert!(spawn::is_self_program("host"));
        assert!(!spawn::is_self_program("node"));
    } else {
        assert!(spawn::is_self_program("/apps/host"));
        assert!(spawn::is_self_program("./host"));
        assert!(!spawn::is_self_program("node"));
    }
    // No spawn callback: the host declines, a self spawn fails clearly, any
    // other program goes to the OS.
    let self_name = if cfg!(windows) {
        r"C:\apps\Host.exe"
    } else {
        "/apps/host"
    };
    let err = match spawn::offer(self_name, &[], "/", &[], &[]) {
        Err(err) => err,
        Ok(_) => panic!("a declined self spawn must fail"),
    };
    assert_eq!(err.kind(), std::io::ErrorKind::Unsupported);
    assert!(matches!(
        spawn::offer("node", &[], "/", &[], &[]),
        Ok(spawn::HostAnswer::Declined)
    ));
    uninstall();
    assert!(!spawn::is_self_program(self_name));
}

// ─── host spawn hook (claimed child) ─────────────────────────────────────────

#[cfg(windows)]
mod claimed {
    use super::*;
    use std::sync::atomic::{AtomicI32, AtomicUsize};

    pub(super) static REQUESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    pub(super) static KILLED: AtomicI32 = AtomicI32::new(0);
    pub(super) static RELEASED: AtomicUsize = AtomicUsize::new(0);

    pub(super) unsafe extern "C" fn host_spawn(
        _data: *mut c_void,
        request: *const spawn::PerryAgentSpawnRequestV1,
        result: *mut spawn::PerryAgentSpawnResultV1,
    ) -> i32 {
        use windows_sys::Win32::System::Threading::CreateEventW;
        let request = unsafe { &*request };
        let file = unsafe { std::ffi::CStr::from_ptr(request.file) }
            .to_string_lossy()
            .into_owned();
        let env: Vec<String> = (0..request.envc)
            .map(|i| {
                unsafe { std::ffi::CStr::from_ptr(*request.envp.add(i)) }
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        REQUESTS.lock().unwrap().push(format!(
            "file={file} self={} stdio={} env_has_agent_var={}",
            request.is_self,
            request.stdio_count,
            env.iter().any(|e| e == "CLAIM_VAR=1")
        ));
        if request.is_self == 0 {
            return spawn::PERRY_AGENT_SPAWN_DECLINED;
        }
        // The "in-process child": write to its stdout pipe, then signal.
        let stdout = unsafe { *request.stdio.add(1) };
        let mut out = std::fs::File::from(
            unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(stdout as _) }
                .try_clone_to_owned()
                .unwrap(),
        );
        use std::io::Write;
        out.write_all(b"hello from the claimed child\n").unwrap();
        drop(out);
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 1, std::ptr::null()) };
        unsafe {
            (*result).pid = 4242;
            (*result).wait_handle = event as isize;
            (*result).child = 77usize as *mut c_void;
        }
        spawn::PERRY_AGENT_SPAWN_CLAIMED
    }

    pub(super) unsafe extern "C" fn host_exit_code(_data: *mut c_void, child: *mut c_void) -> i32 {
        if child as usize == 77 { 5 } else { -1 }
    }

    pub(super) unsafe extern "C" fn host_kill(
        _data: *mut c_void,
        _child: *mut c_void,
        signo: i32,
    ) -> i32 {
        KILLED.store(signo, std::sync::atomic::Ordering::SeqCst);
        0
    }

    pub(super) unsafe extern "C" fn host_release(_data: *mut c_void, _child: *mut c_void) {
        RELEASED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(windows)]
#[test]
fn a_claimed_spawn_runs_through_the_host_and_a_declined_one_through_the_os() {
    use std::sync::atomic::Ordering;
    let exe = std::env::current_exe().unwrap();
    let mut config = Config {
        exec_path: Some(c(&exe.to_string_lossy())),
        env: vec![
            c("CLAIM_VAR=1"),
            c(&format!(
                "SystemRoot={}",
                std::env::var("SystemRoot").unwrap()
            )),
        ],
        ..Config::default()
    };
    let mut raw_config = config.raw();
    raw_config.spawn = Some(claimed::host_spawn);
    raw_config.child_exit_code = Some(claimed::host_exit_code);
    raw_config.child_kill = Some(claimed::host_kill);
    raw_config.child_release = Some(claimed::host_release);
    unsafe { install(&raw_config).unwrap() };

    // A spawn of the agent's own executable: claimed, driven like an OS child.
    let mut command = std::process::Command::new(&exe);
    command.arg("--as-node");
    apply_command_defaults(&mut command);
    let stdio = [
        crate::child_process::CpStdio::Pipe,
        crate::child_process::CpStdio::Pipe,
        crate::child_process::CpStdio::Pipe,
    ];
    let mut child =
        crate::child_process::windows_child_spawn_for_test(&mut command, &stdio).unwrap();
    assert_eq!(child.id(), 4242);
    let mut out = String::new();
    use std::io::Read;
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert_eq!(out, "hello from the claimed child\n");
    child.kill().unwrap();
    assert_eq!(claimed::KILLED.load(Ordering::SeqCst), 9);
    assert_eq!(child.wait().unwrap().code(), Some(5));
    drop(child);
    assert_eq!(claimed::RELEASED.load(Ordering::SeqCst), 1);

    // Any other program: declined, an OS process.
    let mut command = std::process::Command::new("cmd");
    command.args(["/d", "/c", "exit 3"]);
    apply_command_defaults(&mut command);
    let mut child =
        crate::child_process::windows_child_spawn_for_test(&mut command, &stdio).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(3));
    let requests = std::mem::take(&mut *claimed::REQUESTS.lock().unwrap());
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests[0].contains("self=1 stdio=3 env_has_agent_var=true"),
        "{requests:?}"
    );
    assert!(requests[1].contains("self=0"), "{requests:?}");
    uninstall();
    drop(config);
}

// ─── signals, kill, abort, heap limit ────────────────────────────────────────

extern "C-unwind" fn wait_for_signal_listener() -> i32 {
    crate::os::signal::set_process_signal_listener_count_for_test("SIGTERM", 1);
    seen("ready");
    for _ in 0..5000 {
        let pending = crate::os::signal::take_pending_process_signals();
        if !pending.is_empty() {
            seen(pending.join(","));
            crate::os::signal::set_process_signal_listener_count_for_test("SIGTERM", 0);
            return 3;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    99
}

extern "C-unwind" fn wait_without_listener() -> i32 {
    seen("ready");
    poll_until_terminated()
}

fn signal_once_ready(signo: i32) -> std::thread::JoinHandle<i32> {
    std::thread::spawn(move || {
        while SEEN.lock().unwrap().is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        crate::embedded_agent::perry_embedded_agent_signal_v1(signo)
    })
}

#[test]
fn a_host_signal_reaches_the_listener_or_ends_the_agent() {
    take_seen();
    let sender = signal_once_ready(15);
    assert_eq!(run(&mut Config::default(), wait_for_signal_listener), 3);
    assert_eq!(sender.join().unwrap(), 1, "delivered to a listener");
    assert_eq!(take_seen(), ["ready", "SIGTERM"]);

    let sender = signal_once_ready(15);
    assert_eq!(run(&mut Config::default(), wait_without_listener), 1);
    assert_eq!(sender.join().unwrap(), 0, "no listener: the agent ended");
    take_seen();
    assert_eq!(
        crate::embedded_agent::perry_embedded_agent_signal_v1(15),
        -1,
        "no agent running"
    );
}

extern "C-unwind" fn kill_own_pid() -> i32 {
    let pid = crate::os::current_process_id() as f64;
    crate::os::signal::js_process_kill(pid, f64::from_bits(crate::value::TAG_UNDEFINED));
    seen("kill returned");
    poll_until_terminated()
}

extern "C-unwind" fn abort_agent() -> i32 {
    crate::process::js_process_abort();
    99
}

#[test]
fn kill_of_the_own_pid_and_abort_end_only_the_agent() {
    take_seen();
    assert_eq!(run(&mut Config::default(), kill_own_pid), 1);
    assert_eq!(take_seen(), ["kill returned"]);
    assert_eq!(run(&mut Config::default(), abort_agent), 134);
}

/// The collector reports the live heap after each full collection
/// (`gc/mod.rs`); a compiled program drives that in the gaps fixture. Here the
/// report itself: under the limit nothing happens, past it the agent ends.
extern "C-unwind" fn report_heap_past_the_limit() -> i32 {
    check_heap_limit(512);
    seen(format!(
        "under={}",
        PENDING_EXIT.load(Ordering::SeqCst) == NO_PENDING_EXIT
    ));
    check_heap_limit(4096);
    poll_until_terminated()
}

#[test]
fn the_soft_heap_limit_ends_the_agent_with_134() {
    let mut config = Config {
        heap_limit: 1024,
        ..Config::default()
    };
    take_seen();
    assert_eq!(run(&mut config, report_heap_past_the_limit), 134);
    assert_eq!(take_seen(), ["under=true"]);
}

// ─── Worker environments ─────────────────────────────────────────────────────

extern "C-unwind" fn worker_copies_the_agent_environment() -> i32 {
    let state = crate::process::WorkerProcessState::capture(None);
    std::thread::spawn(move || {
        state.install();
        seen(format!("given={:?}", env::var("AGENT_GIVEN")));
        env::set_var("PERRY_AGENT_WORKER_ONLY", "worker");
        seen(format!("worker={:?}", env::var("PERRY_AGENT_WORKER_ONLY")));
    })
    .join()
    .unwrap();
    seen(format!("agent={:?}", env::var("PERRY_AGENT_WORKER_ONLY")));
    0
}

/// A Worker of an embedded agent starts from a copy of the agent's
/// environment; its writes reach neither the agent nor the process block.
#[test]
fn a_worker_of_an_embedded_agent_copies_its_environment() {
    unsafe { std::env::remove_var("PERRY_AGENT_WORKER_ONLY") };
    let mut config = Config {
        env: vec![c("AGENT_GIVEN=yes")],
        ..Config::default()
    };
    take_seen();
    assert_eq!(run(&mut config, worker_copies_the_agent_environment), 0);
    assert_eq!(
        take_seen(),
        [
            "given=Some(\"yes\")",
            "worker=Some(\"worker\")",
            "agent=None"
        ]
    );
    assert!(std::env::var_os("PERRY_AGENT_WORKER_ONLY").is_none());
    assert!(!active());
}

// ─── one program run per image ───────────────────────────────────────

extern "C-unwind" fn enters_program_twice() -> i32 {
    // Module initialization may repeat within one run.
    crate::agent_state::enter_program_image();
    crate::agent_state::enter_program_image();
    0
}

#[test]
fn run_v2_refuses_a_second_run_of_the_same_program_image() {
    let _cwd_lock = crate::test_support::process_cwd_test_lock();
    crate::agent_state::forget_program_run_for_tests();
    let mut config = Config::default();
    assert_eq!(run(&mut config, enters_program_twice), 0, "first run");
    // A second run of the image (as a host restarting a crashed child would)
    // ends with the clear fatal error, not on the first run's state.
    assert_eq!(run(&mut config, enters_program_twice), 1, "second run");
    assert_eq!(run(&mut config, enters_program_twice), 1, "third run");
    // Outside an embedded run (a stock executable, a worker thread) nothing
    // is checked.
    crate::agent_state::enter_program_image();
    crate::agent_state::forget_program_run_for_tests();
}
