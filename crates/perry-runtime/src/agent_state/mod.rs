//! Per-program process state for a program embedded as one agent of a larger
//! host process (`perry_embedded_agent_run_v2`).
//!
//! A Node program assumes it owns its process: the current directory, the
//! environment block, argv/execPath/title, the standard descriptors, signal
//! disposition and the right to end the process. An embedder that runs several
//! compiled programs inside one host process (each program a separately linked
//! image with its own runtime, each on its own host thread) needs every one of
//! those to be the program's own, or one program's `process.chdir` moves every
//! other program's relative paths and its `process.exit` ends the host.
//!
//! This module is the single owner of that state. With no agent configuration
//! installed (every stock executable) each accessor falls back to the OS, so
//! stock programs behave exactly as before. With a configuration
//! ([`PerryAgentConfigV1`], installed by `perry_embedded_agent_run_v2`):
//!
//! - **cwd** ([`cwd`], [`set_cwd`], [`os_path`]): `process.chdir` never calls
//!   `SetCurrentDirectory`/`chdir(2)`; relative paths are resolved against the
//!   agent's directory at the syscall boundary. Error messages keep the path
//!   as the program wrote it, as Node does.
//! - **env** ([`env`]): one environment per JS agent (the program's main agent
//!   and each `worker_threads` Worker, which starts from a copy), never the
//!   process environment block.
//! - **argv / execPath / title**: from the configuration.
//! - **stdio** ([`stdio`]): descriptors 0..N are handles the host passed in
//!   (duplicated at install); `isTTY` is false for them.
//! - **signals**: delivered by the host (`perry_embedded_agent_signal_v1`), no
//!   console control handler is installed.
//! - **ending the program** ([`terminate`]): `process.abort()`, a fatal stack
//!   overflow, the soft heap limit and the runtime's own fatal exits end the
//!   agent, not the host, and are reported to the host's fatal callback.
//! - **child processes** ([`spawn`]): the host may claim a spawn as an
//!   in-process agent; a spawn of the agent's own executable that the host
//!   declines fails with a clear error instead of starting a second host.
//!
//! The runtime is linked once per program image, so these statics are per
//! program; the host must not run two agents from the same image.

mod cwd;
pub mod env;
pub mod fs;
pub mod spawn;
pub mod stdio;
#[cfg(test)]
mod tests;

pub(crate) use cwd::{current_cwd_string, process_dir_changed};
pub use cwd::{cwd, cwd_string, os_path, os_path_str, set_cwd};

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, RwLock};

/// Fatal-report kinds passed to [`PerryAgentConfigV1::fatal`].
pub const PERRY_AGENT_FATAL_ABORT: u32 = 1;
pub const PERRY_AGENT_FATAL_STACK_OVERFLOW: u32 = 2;
pub const PERRY_AGENT_FATAL_HEAP_LIMIT: u32 = 3;
pub const PERRY_AGENT_FATAL_PANIC: u32 = 4;
pub const PERRY_AGENT_FATAL_RUNTIME: u32 = 5;

/// What an embedder passes to `perry_embedded_agent_run_v2`. Every pointer is
/// borrowed for the duration of that call only: strings are copied and
/// handles duplicated before the program starts. Strings are NUL-terminated
/// UTF-8. A null pointer / zero count means "not configured" for that item,
/// with the default noted on each field.
#[repr(C)]
pub struct PerryAgentConfigV1 {
    /// `size_of::<PerryAgentConfigV1>()` as the host compiled it.
    pub struct_size: u32,
    /// Reserved, must be 0.
    pub flags: u32,
    /// A name for this agent in fatal reports (default: the exec path).
    pub label: *const c_char,
    /// The command line as the OS would give it: `argv[0]` is the launch
    /// name, then the user arguments. `process.argv` is
    /// `[execPath, entryPath, ...argv[1..]]`, as in Node. Default: the host's.
    pub argc: usize,
    pub argv: *const *const c_char,
    /// `process.argv[1]` (default: the entry path compiled into the program).
    pub entry_path: *const c_char,
    /// `process.execPath` (default: the host executable).
    pub exec_path: *const c_char,
    /// `process.title` (default: `argv[0]`).
    pub title: *const c_char,
    /// Initial working directory, absolute (default: the host's at start).
    pub cwd: *const c_char,
    /// Initial environment, `KEY=VALUE` entries (default: a copy of the
    /// host's environment block at start). `envp` non-null with `envc == 0`
    /// is an empty environment.
    pub envc: usize,
    pub envp: *const *const c_char,
    /// OS handles (Windows `HANDLE`, POSIX descriptor) for descriptors
    /// `0..stdio_count`. `0` or `-1` is "not open": descriptors 0-2 then read
    /// from / write to the null device, higher ones are closed (EBADF).
    /// Default (null): stdin is the null device, stdout/stderr are the host's.
    pub stdio_count: usize,
    pub stdio: *const isize,
    /// Soft heap limit in bytes (0 = none): once a collection leaves more
    /// live heap than this, the agent ends with "JavaScript heap out of
    /// memory" (exit code 134) and a `PERRY_AGENT_FATAL_HEAP_LIMIT` report.
    pub heap_limit_bytes: u64,
    /// Passed back to every callback.
    pub host_data: *mut c_void,
    /// A child-process spawn by this agent (see [`spawn`]): return
    /// `PERRY_AGENT_SPAWN_CLAIMED` after filling `result`, or
    /// `PERRY_AGENT_SPAWN_DECLINED`; anything else is an OS error code the
    /// spawn fails with. Null: every spawn is declined.
    pub spawn: Option<
        unsafe extern "C" fn(
            host_data: *mut c_void,
            request: *const spawn::PerryAgentSpawnRequestV1,
            result: *mut spawn::PerryAgentSpawnResultV1,
        ) -> i32,
    >,
    /// Exit code of a claimed child whose wait handle is signaled.
    pub child_exit_code:
        Option<unsafe extern "C" fn(host_data: *mut c_void, child: *mut c_void) -> i32>,
    /// Deliver `signo` to a claimed child; 0 when delivered.
    pub child_kill:
        Option<unsafe extern "C" fn(host_data: *mut c_void, child: *mut c_void, signo: i32) -> i32>,
    /// The runtime holds no more references to a claimed child.
    pub child_release: Option<unsafe extern "C" fn(host_data: *mut c_void, child: *mut c_void)>,
    /// A fatal condition attributed to this agent (`PERRY_AGENT_FATAL_*`) with
    /// a one-line message. Informational: the runtime then ends the agent (or,
    /// off the agent's thread, the process).
    pub fatal:
        Option<unsafe extern "C" fn(host_data: *mut c_void, kind: u32, message: *const c_char)>,
}

/// The configuration as owned Rust data.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct AgentProcess {
    pub(crate) label: String,
    pub(crate) argv: Option<Vec<String>>,
    pub(crate) entry_path: Option<String>,
    pub(crate) exec_path: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) heap_limit: u64,
    pub(crate) host: HostCallbacks,
}

#[derive(Clone, Copy)]
// The child callbacks serve claimed spawns, a Windows-only path.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct HostCallbacks {
    pub(crate) data: usize,
    pub(crate) spawn: Option<
        unsafe extern "C" fn(
            *mut c_void,
            *const spawn::PerryAgentSpawnRequestV1,
            *mut spawn::PerryAgentSpawnResultV1,
        ) -> i32,
    >,
    pub(crate) child_exit_code: Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>,
    pub(crate) child_kill: Option<unsafe extern "C" fn(*mut c_void, *mut c_void, i32) -> i32>,
    pub(crate) child_release: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    pub(crate) fatal: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_char)>,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static AGENT: RwLock<Option<Arc<AgentProcess>>> = RwLock::new(None);

/// Whether a program-embedding configuration is installed. False in every
/// stock executable: all accessors then use the OS.
#[inline]
pub fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub(crate) fn current() -> Option<Arc<AgentProcess>> {
    if !active() {
        return None;
    }
    AGENT.read().ok().and_then(|guard| guard.clone())
}

unsafe fn c_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned(),
    )
}

unsafe fn c_strings(count: usize, ptr: *const *const c_char) -> Option<Vec<String>> {
    if ptr.is_null() {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        out.push(unsafe { c_string(*ptr.add(i)) }.unwrap_or_default());
    }
    Some(out)
}

/// Why a configuration was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownVersion,
    RelativeCwd(String),
    Stdio(String),
}

/// Install `config` for the program in this image. The previous one (an
/// earlier agent run) is replaced; nothing of it survives.
///
/// # Safety
/// Every pointer in `config` must be valid as documented on its field.
pub unsafe fn install(config: &PerryAgentConfigV1) -> Result<(), ConfigError> {
    if (config.struct_size as usize) < std::mem::size_of::<PerryAgentConfigV1>()
        || config.flags != 0
    {
        return Err(ConfigError::UnknownVersion);
    }
    let cwd = match unsafe { c_string(config.cwd) } {
        Some(dir) => {
            let path = std::path::PathBuf::from(&dir);
            if !path.is_absolute() {
                return Err(ConfigError::RelativeCwd(dir));
            }
            path
        }
        // The one read of the process directory: the agent's starting point.
        None => std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/")),
    };
    let env = if config.envp.is_null() {
        std::env::vars_os()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.to_string_lossy().into_owned(),
                )
            })
            .collect()
    } else {
        unsafe { c_strings(config.envc, config.envp) }
            .unwrap_or_default()
            .into_iter()
            .filter_map(|entry| env::split_entry(&entry))
            .collect()
    };
    let handles = if config.stdio.is_null() {
        None
    } else {
        Some(unsafe { std::slice::from_raw_parts(config.stdio, config.stdio_count) }.to_vec())
    };
    let stdio = stdio::AgentStdio::from_host(handles.as_deref())
        .map_err(|e| ConfigError::Stdio(e.to_string()))?;

    let exec_path = unsafe { c_string(config.exec_path) };
    let label = unsafe { c_string(config.label) }
        .or_else(|| exec_path.clone())
        .unwrap_or_else(|| "agent".to_string());
    let process = AgentProcess {
        label,
        argv: unsafe { c_strings(config.argc, config.argv) }.filter(|argv| !argv.is_empty()),
        entry_path: unsafe { c_string(config.entry_path) },
        exec_path,
        title: unsafe { c_string(config.title) },
        heap_limit: config.heap_limit_bytes,
        host: HostCallbacks {
            data: config.host_data as usize,
            spawn: config.spawn,
            child_exit_code: config.child_exit_code,
            child_kill: config.child_kill,
            child_release: config.child_release,
            fatal: config.fatal,
        },
    };
    cwd::install(cwd);
    env::install_primary(env);
    stdio::install(stdio);
    *AGENT.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(process));
    PENDING_EXIT.store(NO_PENDING_EXIT, Ordering::SeqCst);
    ACTIVE.store(true, Ordering::Release);
    Ok(())
}

/// Remove the configuration: the image is back to stock behavior.
pub fn uninstall() {
    ACTIVE.store(false, Ordering::Release);
    *AGENT.write().unwrap_or_else(|e| e.into_inner()) = None;
    cwd::uninstall();
    env::uninstall_primary();
    stdio::uninstall();
}

/// `process.argv` OS-style command line (`argv[0]` = launch name).
pub(crate) fn argv() -> Option<Vec<String>> {
    current().and_then(|agent| agent.argv.clone())
}

pub(crate) fn entry_path() -> Option<String> {
    current().and_then(|agent| agent.entry_path.clone())
}

pub(crate) fn exec_path() -> Option<String> {
    current().and_then(|agent| agent.exec_path.clone())
}

pub(crate) fn title() -> Option<String> {
    current().and_then(|agent| agent.title.clone())
}

pub(crate) fn heap_limit() -> u64 {
    current().map_or(0, |agent| agent.heap_limit)
}

pub(crate) fn host() -> Option<HostCallbacks> {
    current().map(|agent| agent.host)
}

/// Report a fatal condition to the host, attributed to this agent: the
/// message goes to the agent's stderr and to the host's fatal callback.
pub fn report_fatal(kind: u32, message: &str) {
    let Some(agent) = current() else {
        return;
    };
    stdio::write_stderr_line(message);
    if let Some(fatal) = agent.host.fatal {
        let text = format!("[{}] {}", agent.label, message.trim_end());
        let text = std::ffi::CString::new(text.replace('\0', " ")).unwrap_or_default();
        unsafe { fatal(agent.host.data as *mut c_void, kind, text.as_ptr()) };
    }
}

// ─── ending the agent ────────────────────────────────────────────────────────

const NO_PENDING_EXIT: i32 = i32::MIN;
/// The exit code of a termination requested from outside the agent's JS (a
/// host signal with no listener, the heap limit), read by `run_v2` when the
/// agent lands at its base trap as terminated.
static PENDING_EXIT: AtomicI32 = AtomicI32::new(NO_PENDING_EXIT);
static TERMINATION: RwLock<Option<crate::loop_interrupt::TerminationHandle>> = RwLock::new(None);

/// Called by `run_v2` on the agent's thread before the program starts.
pub(crate) fn arm_termination(handle: crate::loop_interrupt::TerminationHandle) {
    *TERMINATION.write().unwrap_or_else(|e| e.into_inner()) = Some(handle);
}

pub(crate) fn disarm_termination() {
    if let Some(handle) = TERMINATION
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        handle.retire();
    }
}

/// The exit code of a requested termination, once.
pub(crate) fn take_pending_exit() -> Option<i32> {
    let code = PENDING_EXIT.swap(NO_PENDING_EXIT, Ordering::SeqCst);
    (code != NO_PENDING_EXIT).then_some(code)
}

/// Ask the agent to end with `code` at its next interrupt point (a loop
/// back-edge, a microtask checkpoint, an event-loop wake). Any thread. The
/// first request wins. Returns false when no agent is running.
pub fn request_termination(code: i32) -> bool {
    let guard = TERMINATION.read().unwrap_or_else(|e| e.into_inner());
    let Some(handle) = guard.as_ref() else {
        return false;
    };
    let _ =
        PENDING_EXIT.compare_exchange(NO_PENDING_EXIT, code, Ordering::SeqCst, Ordering::SeqCst);
    handle.request();
    crate::event_pump::js_notify_main_thread();
    true
}

/// End the calling agent with `code`, without its `exit` event, when this
/// thread runs an embedded agent's JS (or a Worker of one) under its base
/// trap. Returns only when it cannot (no configuration, or not such a
/// thread); the caller then does what a stock executable does.
pub(crate) fn end_agent_here(code: i32) {
    if !active() || !crate::exception::in_worker_base() {
        return;
    }
    // The agent's status is its `process.exitCode`, as after
    // `process.exit` on a Worker; the handoff is the same controlled stop.
    crate::process::js_process_exit_code_set(code as f64);
    crate::loop_interrupt::exit_current_worker();
}

/// The runtime's fatal exits (`ExitProcess`/`exit` with a status) in an
/// embedded agent (callers check [`active`] first and keep their stock exit
/// otherwise): report it to the host attributed to the agent, then end the
/// agent if this is its thread; off the agent's thread nothing can be
/// unwound, so the process aborts after the report.
pub fn terminate_agent(code: i32, kind: u32, message: &str) -> ! {
    report_fatal(kind, message);
    end_agent_here(code);
    std::process::abort();
}

// ─── one program run per image ──────────────────────────────────────────────

/// The `perry_embedded_agent_run_v2` call running on this thread (0: none).
static NEXT_RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
crate::perry_thread_local! {
    static CURRENT_RUN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// The run that entered this image's program first.
static PROGRAM_RUN: std::sync::Mutex<u64> = std::sync::Mutex::new(0);

pub(crate) const PROGRAM_IMAGE_RERUN_MESSAGE: &str =
    "perry: this program image already ran in this process (an earlier perry_embedded_agent_run_v2 \
     entered its program). Its static program state (RegExp literal sites, realm image cells, \
     runtime registries) belongs to that run, so the image cannot run its program again: load a \
     fresh copy of the image for each run, as a new process would.";

/// `perry_embedded_agent_run_v2` marks the calling thread as running a new
/// program run, and unmarks it when the run returns.
pub(crate) fn begin_program_run() {
    let run = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
    CURRENT_RUN.with(|current| current.set(run));
}

pub(crate) fn end_program_run() {
    CURRENT_RUN.with(|current| current.set(0));
}

/// The program's first runtime call (`js_gc_init_with_layouts`) inside an
/// embedded run: the image's static program state (RegExp literal site words,
/// realm image cells, the runtime's process-wide registries) is initialized
/// once and then belongs to that run. A later run of the same image would
/// start on it (a RegExp literal reads matcher data from the first run's heap),
/// so it ends with a clear fatal error instead. Repeated module
/// initialization within one run, and programs outside an embedded run (a
/// stock executable, a worker thread), are not affected.
pub fn enter_program_image() {
    let run = CURRENT_RUN.with(std::cell::Cell::get);
    if run == 0 {
        return;
    }
    let fresh = {
        let mut owner = PROGRAM_RUN.lock().unwrap_or_else(|e| e.into_inner());
        if *owner == 0 {
            *owner = run;
        }
        *owner == run
    };
    if !fresh {
        terminate_agent(1, PERRY_AGENT_FATAL_RUNTIME, PROGRAM_IMAGE_RERUN_MESSAGE);
    }
}

/// Tests: forget which run entered the program.
#[cfg(test)]
pub(crate) fn forget_program_run_for_tests() {
    *PROGRAM_RUN.lock().unwrap_or_else(|e| e.into_inner()) = 0;
}

// ─── fatal reports for panics ────────────────────────────────────────────────

static PANIC_HOOK: std::sync::Once = std::sync::Once::new();

/// In an embedded agent, a Rust panic (or an allocation failure the runtime
/// turns into one) names the agent on its stderr and in the host's fatal
/// callback before the default hook runs.
pub(crate) fn install_panic_report() {
    PANIC_HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if active() {
                report_fatal(PERRY_AGENT_FATAL_PANIC, &format!("perry: fatal: {info}"));
            }
            previous(info);
        }));
    });
}

// ─── soft heap limit ─────────────────────────────────────────────────────────

static HEAP_LIMIT_HIT: AtomicBool = AtomicBool::new(false);

/// After a collection: past the configured soft limit the agent ends with
/// Node's out-of-memory report and exit code 134. The request is taken at
/// the agent's next interrupt point, never inside the collector.
pub(crate) fn check_heap_limit(live_bytes: u64) {
    let limit = heap_limit();
    if limit == 0 || live_bytes <= limit {
        return;
    }
    if HEAP_LIMIT_HIT.swap(true, Ordering::SeqCst) {
        return;
    }
    report_fatal(
        PERRY_AGENT_FATAL_HEAP_LIMIT,
        &format!(
            "FATAL ERROR: Reached heap limit Allocation failed - JavaScript heap out of memory ({live_bytes} live bytes, limit {limit})"
        ),
    );
    request_termination(134);
}

pub(crate) fn reset_heap_limit_latch() {
    HEAP_LIMIT_HIT.store(false, Ordering::SeqCst);
}

/// Defaults a child process takes from this agent: its working directory and
/// its environment (an explicit `cwd` / `env` option applied afterwards
/// overrides them). A stock program's main agent leaves the command as std
/// builds it (the process's directory and environment).
pub fn apply_command_defaults(command: &mut std::process::Command) {
    if !active() {
        return;
    }
    if let Ok(dir) = cwd() {
        command.current_dir(dir);
    }
    if let Some(vars) = crate::process::private_environment_snapshot() {
        command.env_clear().envs(vars);
    }
}
