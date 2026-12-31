//! Async subprocess reactor for `child_process.spawn` — #1934.
//!
//! A live child needs this: `stdin.write()` must have something to write to, `kill()`
//! something to signal, and stdout must arrive as produced, not in one post-exit lump.
//!
//! This reactor launches the child without blocking and wires three background
//! threads per child:
//!   * a stdout reader and a stderr reader that read pipe chunks and push them
//!     onto [`CP_EVENT_QUEUE`], and
//!   * a waiter that blocks on `Child::wait()` and pushes the exit status.
//!     Each producer calls [`js_notify_main_thread`] so the event loop wakes
//!     immediately. The main-thread [`cp_reactor_pump`] (driven from
//!     `js_run_stdlib_pump`, which both the end-of-main event loop and the `await`
//!     poll loop call) drains the queue, builds `Buffer`s, and emits `spawn` /
//!     `data` / `end` / `exit` / `close` on the ChildProcess. Live children keep
//!     the event loop alive via [`cp_reactor_has_live`] (wired into
//!     `js_stdlib_has_active_handles`).
//!
//! Background threads never touch JSValues (those are thread-local); they move
//! only raw bytes / exit codes across the boundary. The ChildProcess object is
//! kept reachable across ticks by [`cp_reactor_scan_roots_mut`], a registered
//! GC mutable-root scanner.

#[cfg(windows)]
use super::windows_child::Child;
use std::collections::HashMap;
#[cfg(any(unix, windows))]
use std::io::BufRead;
use std::io::{Read, Write};
#[cfg(not(windows))]
use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

// Brings in the `cp_*` helpers, `CpFn`, `CP_SHAPE_ID`, the `TAG_*` consts, and
// (since this is a descendant module) `mod.rs`'s `use` bindings such as
// `ClosureHeader` / `JSValue`.
use super::*;

#[cfg(unix)]
type IpcStream = std::os::unix::net::UnixStream;
#[cfg(windows)]
type IpcStream = super::ipc_transport::IpcStream;
#[cfg(not(any(unix, windows)))]
type IpcStream = ();

#[cfg(not(unix))]
type CpReader = Box<dyn Read + Send>;
#[cfg(not(unix))]
type CpWriter = Box<dyn Write + Send>;
type CpWaiter = Box<dyn FnOnce() -> (Option<i32>, Option<i32>) + Send>;

// The pre-socket stdio path: thread/loop readers and the stdin writer. On unix
// every pipe slot is a net.Socket over a socketpair (`pipe_sockets`).
#[cfg(not(unix))]
mod stdin;
#[cfg(not(unix))]
use stdin::CpStdin;
/// turnloop P2: the child's readable pipes as loop entries (split out only to
/// keep this file under the 2000-line cap; it is one subject with the reader
/// call sites above).
#[cfg(not(unix))]
mod streams;
#[cfg(not(unix))]
pub(super) use stdin::CP_STDIN_HIGH_WATER_MARK;
#[cfg(not(unix))]
pub(crate) use streams::cp_release_loop_streams;
#[cfg(all(not(unix), not(target_arch = "wasm32")))]
pub(crate) use streams::on_stream_completion;
#[cfg(not(unix))]
use streams::{
    CpPipe, cp_pipe_from_child_stderr, cp_pipe_from_child_stdout, cp_pipe_from_file,
    cp_spawn_reader,
};
mod exec_async;
mod pipe_sockets;
#[cfg(unix)]
use exec_async::cp_exec_collect;
use exec_async::{CpExecOutput, cp_abort_child, cp_exec_fire_close};
pub(super) use exec_async::{cp_defer_exec_callback, cp_exec_async};
#[cfg(not(unix))]
use exec_async::{cp_exec_data, cp_is_exec};
pub(super) use pipe_sockets::*;

/// Monotonic registry key for live children.
static CP_NEXT_LIVE_ID: AtomicU64 = AtomicU64::new(1);

/// Number of live (spawned, not-yet-`close`d) children. A lock-free fast-path
/// gate: the pump and the active-handle check both bail on zero without taking
/// any lock, so the hot async loop pays a single relaxed load per tick.
static CP_LIVE_COUNT: AtomicU64 = AtomicU64::new(0);

/// Live children which currently keep the event loop alive. `unref()` only
/// changes this count; the total live count above continues to gate pumping
/// and GC scanning while the runtime is alive for another reason.
static CP_REFED_COUNT: AtomicU64 = AtomicU64::new(0);

/// An event produced by a child's background thread, consumed by the pump.
enum CpEvent {
    /// A stdout (`stderr == false`) or stderr chunk.
    #[cfg(not(unix))]
    Data {
        handle: u64,
        fd: usize,
        bytes: Vec<u8>,
    },
    /// End-of-file on a stream — the reader thread finished.
    #[cfg(not(unix))]
    Eof { handle: u64, fd: usize },
    /// The child process terminated (`code` xor `signal`).
    Exited {
        handle: u64,
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// #1933: one IPC line (`process.send` on the child side) — raw JSON to be
    /// parsed + delivered as a `'message'` event on the main thread.
    Message { handle: u64, json: String },
    /// #2130: one IPC frame under `serialization: 'advanced'` — the raw V8
    /// structured-clone payload (header included, length prefix stripped) to be
    /// deserialized + delivered as a `'message'` event on the main thread.
    MessageAdvanced { handle: u64, bytes: Vec<u8> },
    /// #1933: the IPC channel closed (child disconnected or exited) — flip
    /// `connected`/`channel` and emit `'disconnect'`.
    IpcClosed { handle: u64 },
    /// Timeout expired; terminate the live child with this signal on the main
    /// thread so JS-visible `killed` is updated with the same event ordering.
    Timeout { handle: u64, signal: i32 },
    /// `AbortSignal` attached through `options.signal` fired.
    Abort { handle: u64 },
    /// #9493: the stdin drain thread wrote `len` queued bytes (`len == 0` is
    /// the main thread asking for a `'drain'` after an over-the-mark write
    /// the pipe took whole). `broken` — the pipe is gone (EPIPE): the queue
    /// is abandoned and stdin closed.
    #[cfg(not(unix))]
    StdinWritten {
        handle: u64,
        len: usize,
        broken: bool,
    },
}

static CP_EVENT_QUEUE: Mutex<Vec<CpEvent>> = Mutex::new(Vec::new());

/// Per-child reactor state. The `Child` itself is owned by the waiter thread
/// (so reaping blocks off the main thread); here we keep only what the main
/// thread needs: the GC-rooted ChildProcess value, the live `pid` for
/// `kill()`, the writable `stdin`, and progress flags.
struct LiveChild {
    /// The agent (main thread or worker) that spawned the child. Its
    /// ChildProcess and stream objects live on that agent's heap and its
    /// listeners are that agent's closures, so only that agent's pump emits
    /// this child's events, roots its values and counts it as a loop handle.
    /// The registry and the event queue are process-global; every other
    /// agent's pump leaves this entry and its queued events untouched.
    owner: crate::agent::AgentId,
    /// NaN-boxed ChildProcess object — a GC root (see `cp_reactor_scan_roots_mut`).
    cp_bits: u64,
    process_ids: crate::async_hook_slots::AsyncResourceIds,
    pipe_ids: [crate::async_hook_slots::AsyncResourceIds; 3],
    pipe_bits: [u64; 3],
    pid: i32,
    #[cfg(not(unix))]
    stdin: Option<CpStdin>,
    #[cfg(not(unix))]
    stdout_open: bool,
    #[cfg(not(unix))]
    stderr_open: bool,
    /// Hold stdout EOF until stderr EOF when both pipes exist. Node drains
    /// stderr before stdout for a child that closes both descriptors together.
    #[cfg(not(unix))]
    stdout_eof_pending: bool,
    #[cfg(not(unix))]
    extra_open: Vec<usize>,
    /// turnloop entries carrying this child's readable pipes, as
    /// `(fd, entry id)`. Empty on the thread fallback, and drained at EOF and
    /// at teardown so the driver never keeps a descriptor the child is done
    /// with.
    #[cfg(not(unix))]
    loop_streams: Vec<(usize, u64)>,
    /// Whether the `spawn` event has been emitted yet.
    spawned: bool,
    /// `Some((code, signal))` once the waiter reported termination.
    exited: Option<(Option<i32>, Option<i32>)>,
    /// Whether `exit` has been emitted. `close` follows on the next pump.
    exit_emitted: bool,
    /// Node's `maybeClose` counters (mirrored on the ChildProcess as
    /// `_closesNeeded`/`_closesGot`): 1 for the exit, 1 per readable pipe,
    /// 1 for the IPC channel. `close` is emitted once they are equal.
    closes_needed: u32,
    closes_got: u32,
    /// Whether `close` has been emitted (terminal state).
    closed: bool,
    /// Whether this process currently contributes an active event-loop handle.
    refed: bool,
    /// #1933: the parent end of the IPC socket for a `fork()`ed child (a clone
    /// for `child.send()` / `child.disconnect()`; the reader thread owns
    /// another clone). `None` for plain `spawn`.
    ipc_send: Option<IpcStream>,
    /// #2130: whether the IPC channel uses V8 structured-clone framing
    /// (`serialization: 'advanced'`) rather than newline-delimited JSON.
    ipc_advanced: bool,
    /// NaN-boxed AbortSignal value for listener cleanup/GC rooting.
    abort_signal_bits: u64,
    /// NaN-boxed abort-listener closure value for listener cleanup/GC rooting.
    abort_listener_bits: u64,
    /// Signal number used when `options.signal` aborts this child.
    abort_kill_signal: i32,
    /// Windows: the signal number of a successful `kill()` / timeout / abort
    /// termination. On Windows the child dies via `TerminateProcess(h, 1)`, so
    /// the waiter's `Child::wait()` reports the synthetic exit code 1 and no
    /// signal; Node (via libuv's `uv_process_kill`) instead reports
    /// `code: null, signal: <requested>`. Recording the requested signal here
    /// lets the pump substitute the Node shape when the `Exited` event
    /// arrives, keeping the JS-visible exit identical to the unix arm's.
    #[cfg(windows)]
    win_kill_signal: Option<i32>,
    /// Windows: a process handle duplicated at spawn time
    /// (`cp_win_dup_proc_handle`), stored as a raw `isize` so the registry
    /// stays `Send`. The kill paths act on THIS handle, never the pid: the
    /// waiter thread's `Child::wait()` reaps the process (freeing the pid for
    /// OS reuse) *before* its `Exited` event reaches the pump, so a `kill()`
    /// racing into that window could otherwise `OpenProcess` a recycled pid
    /// and terminate an innocent process. A held handle keeps naming the
    /// original process object forever — the same strategy as libuv's
    /// `uv_process_kill`. `0` if duplication failed. Closed by `Drop`.
    #[cfg(windows)]
    win_proc_handle: isize,
    /// Present for the children of `exec`/`execFile`: their stdout and stderr
    /// are collected as well as emitted, and the callback, if there is one,
    /// gets `(err, stdout, stderr)` on `close` or on an abort (#4912). `None`
    /// for `spawn`/`fork`.
    exec: Option<Box<CpExecPending>>,
}

#[cfg(windows)]
impl Drop for LiveChild {
    /// Close the process handle duplicated at spawn. The registry entry is
    /// the single owner: Phase B's `map.remove` drops the entry once the
    /// child has fully closed (exit reported + streams at EOF), and process
    /// teardown drops whatever remains.
    fn drop(&mut self) {
        if self.win_proc_handle != 0 {
            unsafe {
                let _ = windows_sys::Win32::Foundation::CloseHandle(
                    self.win_proc_handle as windows_sys::Win32::Foundation::HANDLE,
                );
            }
        }
    }
}

/// What an `exec`/`execFile` child's callback still needs (#4912).
pub(super) struct CpExecPending {
    /// NaN-boxed callback closure — a GC root until the callback fires.
    cb_bits: u64,
    stdout: CpExecOutput,
    stderr: CpExecOutput,
    /// `maxBuffer` / `timeout` / `killSignal` limits + the error shape source.
    run_options: CpRunOptions,
    /// The encoding of stdout and stderr; `None` for Buffers.
    encoding: Option<&'static str>,
    /// Human-readable command, for the error `.cmd` field.
    cmd: String,
    /// Program actually launched, for the spawn-failure `syscall`/`path`.
    file: String,
    /// The stream whose output passed `maxBuffer` (the child is then killed).
    exceeded: Option<&'static str>,
    /// Set when the `timeout` fired before the callback was called.
    timed_out: bool,
    /// The running `timeout`: it ends with this record, not with the child's
    /// exit, as Node's timer does.
    _timer: Option<std::sync::mpsc::Sender<()>>,
    /// Set when an abort gave the callback its error before the child closed.
    settled: bool,
}

impl CpExecPending {
    fn output(&mut self, stderr: bool) -> &mut CpExecOutput {
        if stderr {
            &mut self.stderr
        } else {
            &mut self.stdout
        }
    }
}

static CP_LIVE: Mutex<Option<HashMap<u64, LiveChild>>> = Mutex::new(None);

fn cp_init_async_resources(
    cp: f64,
    stdin_obj: Option<f64>,
    stdout_obj: f64,
    stderr_obj: f64,
) -> (
    crate::async_hook_slots::AsyncResourceIds,
    [crate::async_hook_slots::AsyncResourceIds; 3],
) {
    // Each `init_resource` can allocate and collect: the pipe objects are
    // rooted across each resource's init and read back for the next one.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdio = [stdin_obj, Some(stdout_obj), Some(stderr_obj)]
        .map(|object| object.map(|object| scope.root_nanbox_f64(object)));
    let process_ids = crate::async_hook_slots::init_resource("PROCESSWRAP", cp, true);
    // A slot that is not a pipe (`null` on unix) has no pipe resource.
    let pipe = |object: &Option<crate::gc::RuntimeHandle<'_>>| match object {
        Some(object) if cp_object_ptr(object.get_nanbox_f64()).is_some() => {
            crate::async_hook_slots::init_resource("PIPEWRAP", object.get_nanbox_f64(), true)
        }
        _ => crate::async_hook_slots::AsyncResourceIds {
            async_id: 0,
            trigger_async_id: 0,
        },
    };
    let pipe_ids = [pipe(&stdio[0]), pipe(&stdio[1]), pipe(&stdio[2])];
    (process_ids, pipe_ids)
}

thread_local! {
    /// Re-entrancy guard — an emitted handler may itself drive the event loop
    /// (`await`), which re-enters `js_run_stdlib_pump` → `cp_reactor_pump`.
    static CP_PUMPING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run one JS turn the reactor starts (a listener, or the exec callback) the
/// way the timer loop runs a callback: a throw is the process's uncaught
/// exception, and once an `uncaughtException` listener took it the pump goes
/// on with the next event. A throw that unwound the whole pump instead would
/// leave `CP_PUMPING` set and the child's record half-closed, so no child
/// event would be delivered again.
pub(super) fn cp_loop_turn<F: FnOnce()>(f: F) {
    crate::exception::with_uncaught_trap(f);
}

#[inline]
/// Register [`release_cp_children_in_freed_ranges`] before the first
/// `CP_LIVE` insert (#11541). Every insert calls this first; named in
/// `arena::thread_exit`'s dispatcher instead, the release (and `LiveChild`'s
/// drop glue) was linked into every binary.
fn register_thread_exit_release() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        crate::arena::thread_exit::register_thread_exit_range_hook(
            release_cp_children_in_freed_ranges,
        );
    });
}

fn cp_live_lock() -> std::sync::MutexGuard<'static, Option<HashMap<u64, LiveChild>>> {
    CP_LIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

#[inline]
fn cp_queue_lock() -> std::sync::MutexGuard<'static, Vec<CpEvent>> {
    CP_EVENT_QUEUE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn cp_push_event(ev: CpEvent) {
    cp_queue_lock().push(ev);
    crate::event_pump::js_notify_main_thread();
}

impl CpEvent {
    fn handle(&self) -> u64 {
        match self {
            #[cfg(not(unix))]
            CpEvent::Data { handle, .. } | CpEvent::Eof { handle, .. } => *handle,
            #[cfg(not(unix))]
            CpEvent::StdinWritten { handle, .. } => *handle,
            CpEvent::Exited { handle, .. }
            | CpEvent::Message { handle, .. }
            | CpEvent::MessageAdvanced { handle, .. }
            | CpEvent::IpcClosed { handle }
            | CpEvent::Timeout { handle, .. }
            | CpEvent::Abort { handle } => *handle,
        }
    }
}

/// Take the queued events this agent's pump may deliver, in queue order: those
/// of children it spawned, plus events for children no longer registered
/// (which every pump drops). Events of a child another agent spawned stay in
/// the queue, in order, for that agent's pump — they are never taken out, so
/// the owner cannot miss them between a foreign take and a put-back.
fn cp_take_own_events() -> Vec<CpEvent> {
    let foreign: std::collections::HashSet<u64> = match cp_live_lock().as_ref() {
        Some(map) => map
            .iter()
            .filter(|(_, lc)| !crate::agent::owns(lc.owner))
            .map(|(h, _)| *h)
            .collect(),
        None => std::collections::HashSet::new(),
    };
    let mut queue = cp_queue_lock();
    if foreign.is_empty() {
        return std::mem::take(&mut *queue);
    }
    let (kept, own): (Vec<CpEvent>, Vec<CpEvent>) = std::mem::take(&mut *queue)
        .into_iter()
        .partition(|ev| foreign.contains(&ev.handle()));
    *queue = kept;
    own
}

#[inline]
fn libc_sigterm() -> i32 {
    #[cfg(unix)]
    {
        libc::SIGTERM
    }
    #[cfg(not(unix))]
    {
        15
    }
}

/// IPC reader (#1933): read newline-delimited JSON from the parent socket and
/// push each line for main-thread parse + `'message'` delivery. For
/// `serialization: 'advanced'` (#2130) the framing is instead a 4-byte
/// big-endian length prefix followed by that many V8-serialized payload bytes
/// (Node's `parseChannelMessages` shape).
#[cfg(any(unix, windows))]
fn cp_spawn_ipc_reader(handle: u64, sock: IpcStream, advanced: bool) {
    if advanced {
        cp_spawn_ipc_reader_advanced(handle, sock);
        return;
    }
    std::thread::spawn(move || {
        let reader = std::io::BufReader::new(sock);
        for line in reader.lines() {
            match line {
                Ok(l) if !l.is_empty() => cp_push_event(CpEvent::Message { handle, json: l }),
                Ok(_) => {} // blank keep-alive line
                Err(_) => break,
            }
        }
        // Channel closed (child disconnected / exited).
        cp_push_event(CpEvent::IpcClosed { handle });
    });
}

/// Advanced (#2130) IPC reader: accumulate bytes and emit one
/// [`CpEvent::MessageAdvanced`] per `[u32 BE length][payload]` frame. Robust to
/// a length field or payload split across socket reads (the
/// `advanced-serialization-splitted-length-field` case).
#[cfg(any(unix, windows))]
fn cp_spawn_ipc_reader_advanced(handle: u64, mut sock: IpcStream) {
    std::thread::spawn(move || {
        let mut acc: Vec<u8> = Vec::with_capacity(8192);
        let mut chunk = [0u8; 8192];
        loop {
            let n = match sock.read(&mut chunk) {
                Ok(0) => break, // EOF
                Ok(n) => n,
                Err(_) => break,
            };
            acc.extend_from_slice(&chunk[..n]);
            // Drain every complete frame currently buffered.
            let mut consumed = 0;
            while acc.len() - consumed >= 4 {
                let len = u32::from_be_bytes([
                    acc[consumed],
                    acc[consumed + 1],
                    acc[consumed + 2],
                    acc[consumed + 3],
                ]) as usize;
                if acc.len() - consumed - 4 < len {
                    break; // payload not fully arrived yet
                }
                let start = consumed + 4;
                let bytes = acc[start..start + len].to_vec();
                cp_push_event(CpEvent::MessageAdvanced { handle, bytes });
                consumed = start + len;
            }
            if consumed > 0 {
                acc.drain(..consumed);
            }
        }
        cp_push_event(CpEvent::IpcClosed { handle });
    });
}

/// The child object and its streams.
pub(super) struct ChildObjects {
    pub(super) cp: f64,
    pub(super) stdout_obj: f64,
    pub(super) stderr_obj: f64,
    pub(super) stdin_obj: f64,
}

/// When the child is ended, and with which signal.
pub(super) struct KillAfter {
    pub(super) timeout: Option<Duration>,
    pub(super) kill_signal: i32,
}

/// Register a freshly-spawned child: take its stdio pipes, insert the registry
/// entry (with the optional IPC socket for `fork`), start the reader/waiter (+
/// IPC reader) threads, and set `pid`/`__cpHandle` on the ChildProcess + stdio
/// sub-objects. Shared by `spawn` (#1934) and `fork` (#1933). Returns the
/// registry handle.
pub(super) fn cp_register_live_child(
    ChildObjects {
        cp,
        stdout_obj,
        stderr_obj,
        stdin_obj,
    }: ChildObjects,
    #[cfg(not(unix))] extra_pipes: Vec<(usize, f64, std::fs::File)>,
    readable_sockets: u32,
    #[cfg_attr(unix, allow(unused_mut))] mut child: Child,
    ipc: Option<IpcStream>,
    ipc_advanced: bool,
    KillAfter {
        timeout,
        kill_signal,
    }: KillAfter,
) -> u64 {
    let pid = child.id();
    // Duplicate the process handle BEFORE `child` moves to the waiter thread —
    // the kill paths act on it instead of the recyclable pid.
    #[cfg(windows)]
    let win_proc_handle = cp_win_dup_proc_handle(&child);

    // On unix every pipe slot is a socket the caller attached; the child has
    // no std pipes left to take.
    #[cfg(not(unix))]
    let pipes = ChildPipes {
        stdin: child
            .stdin
            .take()
            .map(|pipe| CpStdin::new(Box::new(pipe) as CpWriter)),
        stdout: child.stdout.take().map(cp_pipe_from_child_stdout),
        stderr: child.stderr.take().map(cp_pipe_from_child_stderr),
        extra: extra_pipes,
    };
    let waiter: CpWaiter = Box::new(move || match child.wait() {
        Ok(status) => {
            #[cfg(unix)]
            let signal = {
                use std::os::unix::process::ExitStatusExt;
                status.signal()
            };
            #[cfg(not(unix))]
            let signal: Option<i32> = None;
            (status.code(), signal)
        }
        Err(_) => (Some(-1), None),
    });
    cp_register_live_child_parts(
        ChildObjects {
            cp,
            stdout_obj,
            stderr_obj,
            stdin_obj,
        },
        #[cfg(not(unix))]
        pipes,
        readable_sockets,
        ChildProcess {
            pid,
            waiter,
            #[cfg(windows)]
            win_proc_handle,
        },
        ipc,
        ipc_advanced,
        KillAfter {
            timeout,
            kill_signal,
        },
    )
}

#[cfg(windows)]
pub(super) fn cp_register_windows_live_child(
    objects: ChildObjects,
    extra_pipes: Vec<(usize, f64, std::fs::File)>,
    child: super::windows_fork::WindowsForkChild,
    ipc: IpcStream,
    ipc_advanced: bool,
    kill_after: KillAfter,
) -> u64 {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, WaitForSingleObject,
    };

    let super::windows_fork::WindowsForkChild {
        process,
        pid,
        stdin,
        stdout,
        stderr,
        hosted,
    } = child;
    let win_proc_handle = cp_win_dup_raw_proc_handle(process.as_raw_handle());
    let waiter: CpWaiter = Box::new(move || {
        let raw = process.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
        if unsafe { WaitForSingleObject(raw, INFINITE) } == u32::MAX {
            return (Some(-1), None);
        }
        // A host-claimed child: the exit code is the host's.
        if let Some(hosted) = &hosted {
            return (Some(hosted.exit_code()), None);
        }
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(raw, &mut code) } == 0 {
            (Some(-1), None)
        } else {
            (Some(code as i32), None)
        }
    });

    cp_register_live_child_parts(
        objects,
        ChildPipes {
            stdin: stdin.map(|pipe| CpStdin::new(Box::new(pipe) as CpWriter)),
            stdout: stdout.map(cp_pipe_from_file),
            stderr: stderr.map(cp_pipe_from_file),
            extra: extra_pipes,
        },
        0,
        ChildProcess {
            pid,
            waiter,
            win_proc_handle,
        },
        Some(ipc),
        ipc_advanced,
        kill_after,
    )
}

/// The parent's ends of the child's pipes. The readers stay owned handles and
/// become readers at read time (`CpPipe::into_reader`).
#[cfg(not(unix))]
struct ChildPipes {
    stdin: Option<CpStdin>,
    stdout: Option<CpPipe>,
    stderr: Option<CpPipe>,
    /// Each with its descriptor number and stream object.
    extra: Vec<(usize, f64, std::fs::File)>,
}

/// The process itself and how its end is waited for.
struct ChildProcess {
    pid: u32,
    waiter: CpWaiter,
    #[cfg(windows)]
    win_proc_handle: isize,
}

fn cp_register_live_child_parts(
    ChildObjects {
        cp,
        stdout_obj,
        stderr_obj,
        stdin_obj,
    }: ChildObjects,
    #[cfg(not(unix))] ChildPipes {
        stdin: stdin_pipe,
        stdout: stdout_pipe,
        stderr: stderr_pipe,
        extra: extra_pipes,
    }: ChildPipes,
    readable_sockets: u32,
    ChildProcess {
        pid,
        waiter,
        #[cfg(windows)]
        win_proc_handle,
    }: ChildProcess,
    ipc: Option<IpcStream>,
    ipc_advanced: bool,
    KillAfter {
        timeout,
        kill_signal,
    }: KillAfter,
) -> u64 {
    // Every field store allocates its key, and each async-hooks `init` can run
    // user code: the ChildProcess and its stdio objects are rooted, and the
    // live-child record takes their current values after the last of them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let [stdin_obj, stdout_obj, stderr_obj] =
        [stdin_obj, stdout_obj, stderr_obj].map(|object| scope.root_nanbox_f64(object));
    cp_set_field(cp.get_nanbox_f64(), b"pid", pid as f64);
    #[cfg(not(unix))]
    let stdout_open = stdout_pipe.is_some();
    #[cfg(not(unix))]
    let stderr_open = stderr_pipe.is_some();
    #[cfg(not(unix))]
    let readers = stdout_open as u32 + stderr_open as u32 + extra_pipes.len() as u32;
    #[cfg(unix)]
    let readers = 0;
    let closes_needed = 1 + readable_sockets + readers + ipc.is_some() as u32;
    cp_set_field(cp.get_nanbox_f64(), b"_closesNeeded", closes_needed as f64);
    cp_set_field(cp.get_nanbox_f64(), b"_closesGot", 0.0);

    let handle = CP_NEXT_LIVE_ID.fetch_add(1, Ordering::SeqCst);
    let handle_f = handle as f64;
    cp_set_field(cp.get_nanbox_f64(), b"__cpHandle", handle_f);
    // The reader/writer stream objects find their child by this key; a pipe
    // socket (unix) is the socket's own and carries none.
    #[cfg(not(unix))]
    {
        cp_set_field(stdin_obj.get_nanbox_f64(), b"__cpHandle", handle_f);
        cp_set_field(stdout_obj.get_nanbox_f64(), b"__cpHandle", handle_f);
        cp_set_field(stderr_obj.get_nanbox_f64(), b"__cpHandle", handle_f);
        for (_, stream, _) in &extra_pipes {
            cp_set_field(*stream, b"__cpHandle", handle_f);
        }
    }
    let (process_ids, pipe_ids) = cp_init_async_resources(
        cp.get_nanbox_f64(),
        Some(stdin_obj.get_nanbox_f64()),
        stdout_obj.get_nanbox_f64(),
        stderr_obj.get_nanbox_f64(),
    );

    // For fork, keep a clone of the IPC socket for send/disconnect; the reader
    // thread owns the original.
    #[cfg(any(unix, windows))]
    let ipc_send = ipc.as_ref().and_then(|s| s.try_clone().ok());
    #[cfg(not(any(unix, windows)))]
    let ipc_send = {
        let _ = &ipc;
        None
    };

    {
        register_thread_exit_release();
        let mut guard = cp_live_lock();
        let map = guard.get_or_insert_with(HashMap::new);
        map.insert(
            handle,
            LiveChild {
                owner: crate::agent::current_agent(),
                cp_bits: cp.get_nanbox_u64(),
                process_ids,
                pipe_ids,
                pipe_bits: [
                    stdin_obj.get_nanbox_u64(),
                    stdout_obj.get_nanbox_u64(),
                    stderr_obj.get_nanbox_u64(),
                ],
                pid: pid as i32,
                #[cfg(not(unix))]
                stdin: stdin_pipe,
                #[cfg(not(unix))]
                stdout_open,
                #[cfg(not(unix))]
                stderr_open,
                #[cfg(not(unix))]
                stdout_eof_pending: false,
                #[cfg(not(unix))]
                extra_open: extra_pipes.iter().map(|(fd, _, _)| *fd).collect(),
                #[cfg(not(unix))]
                loop_streams: Vec::new(),
                spawned: false,
                exited: None,
                exit_emitted: false,
                closes_needed,
                closes_got: 0,
                closed: false,
                refed: true,
                ipc_send,
                ipc_advanced,
                abort_signal_bits: 0,
                abort_listener_bits: 0,
                abort_kill_signal: libc_sigterm(),
                #[cfg(windows)]
                win_kill_signal: None,
                #[cfg(windows)]
                win_proc_handle,
                exec: None,
            },
        );
    }
    crate::stdlib_pump::register_runtime_pump(0, cp_reactor_pump_extern);
    CP_LIVE_COUNT.fetch_add(1, Ordering::SeqCst);
    CP_REFED_COUNT.fetch_add(1, Ordering::SeqCst);

    #[cfg(not(unix))]
    {
        if let Some(o) = stdout_pipe {
            cp_spawn_reader(handle, o, 1);
        }
        if let Some(e) = stderr_pipe {
            cp_spawn_reader(handle, e, 2);
        }
        for (fd, _, pipe) in extra_pipes {
            cp_spawn_reader(handle, cp_pipe_from_file(pipe), fd);
        }
    }
    cp_spawn_waiter(
        handle,
        waiter,
        timeout.map(|timeout| (timeout, kill_signal)),
    );
    #[cfg(any(unix, windows))]
    {
        if let Some(sock) = ipc {
            cp_spawn_ipc_reader(handle, sock, ipc_advanced);
        }
    }
    // Wake the loop so 'spawn' fires on the next tick.
    crate::event_pump::js_notify_main_thread();
    handle
}

extern "C" fn cp_abort_listener(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let handle = js_closure_get_capture_ptr(closure, 0) as u64;
    cp_push_event(CpEvent::Abort { handle });
    cp_undefined()
}

pub(super) fn cp_install_abort_signal(handle: u64, signal: Option<f64>, opts_val: f64) {
    let Some(signal) = signal else {
        return;
    };
    if crate::event_target_hook_slots::abort_signal_ptr_from_value(signal).is_none() {
        return;
    }
    // The listener closure, the `killSignal` Get (a getter) and the event name
    // can each collect: the signal, the options and the listener are rooted,
    // and what the live-child record and the signal receive is read from the
    // roots after the last of them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal);
    let opts = scope.root_nanbox_f64(opts_val);

    let listener = js_closure_alloc(crate::fn_info!(cp_abort_listener, 0; with_declared(0)), 1);
    crate::closure::closure_set_capture_word(listener, 0, handle as i64);
    let listener = scope.root_nanbox_f64(cp_box_ptr(listener as *const u8));
    let kill_signal = cp_read_abort_kill_signal(opts.get_nanbox_f64());
    let event = scope.root_nanbox_f64(cp_box_string("abort"));

    // From here on nothing allocates: the record's slots are roots of their
    // own, and the signal's address is derived from the root now.
    if let Some(map) = cp_live_lock().as_mut()
        && let Some(lc) = map.get_mut(&handle)
    {
        lc.abort_signal_bits = signal.get_nanbox_u64();
        lc.abort_listener_bits = listener.get_nanbox_u64();
        lc.abort_kill_signal = kill_signal;
    }
    let Some(signal_ptr) =
        crate::event_target_hook_slots::abort_signal_ptr_from_value(signal.get_nanbox_f64())
    else {
        return;
    };
    if crate::event_target_hook_slots::js_abort_signal_is_aborted(signal_ptr) != 0 {
        cp_push_event(CpEvent::Abort { handle });
    } else {
        crate::event_target_hook_slots::js_abort_signal_add_listener(
            signal_ptr,
            event.get_nanbox_f64(),
            listener.get_nanbox_f64(),
        );
    }
}

fn cp_read_abort_kill_signal(opts_val: f64) -> i32 {
    if cp_object_ptr(opts_val).is_none() {
        return libc_sigterm();
    }
    let signal = cp_get_field(opts_val, b"killSignal");
    if JSValue::from_bits(signal.to_bits()).is_undefined() {
        return libc_sigterm();
    }
    cp_signal_from_value(signal)
}

fn cp_take_abort_fields(handle: u64) -> Option<(i32, u64, u64)> {
    let mut guard = cp_live_lock();
    let lc = guard.as_mut()?.get_mut(&handle)?;
    let fields = (
        lc.abort_kill_signal,
        lc.abort_signal_bits,
        lc.abort_listener_bits,
    );
    lc.abort_signal_bits = 0;
    lc.abort_listener_bits = 0;
    Some(fields)
}

fn cp_cleanup_abort_listener(signal_bits: u64, listener_bits: u64) {
    if signal_bits == 0 || listener_bits == 0 {
        return;
    }
    // The bits left the live-child record (no longer a root) and the event
    // name allocates: both are rooted across it, and the signal's address is
    // derived after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let signal = scope.root_nanbox_u64(signal_bits);
    let listener = scope.root_nanbox_u64(listener_bits);
    let event = cp_box_string("abort");
    let Some(signal_ptr) =
        crate::event_target_hook_slots::abort_signal_ptr_from_value(signal.get_nanbox_f64())
    else {
        return;
    };
    crate::event_target_hook_slots::js_abort_signal_remove_listener(
        signal_ptr,
        event,
        listener.get_nanbox_f64(),
    );
}

/// `child.send(message)` — serialize `message` to JSON (main thread) and write
/// it newline-delimited to the IPC socket. Returns whether the write
/// succeeded. #1933.
pub(super) fn cp_ipc_send(handle: u64, message: f64) -> bool {
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (handle, message);
        return false;
    }

    #[cfg(any(unix, windows))]
    {
        // Determine the channel's framing without holding the lock across the
        // (potentially GC-triggering) serialization below.
        let advanced = {
            let guard = cp_live_lock();
            guard
                .as_ref()
                .and_then(|map| map.get(&handle))
                .map(|lc| lc.ipc_advanced)
                .unwrap_or(false)
        };

        let frame: Vec<u8> = if advanced {
            // #2130: 4-byte big-endian length prefix + V8 structured-clone payload.
            let payload = super::v8_serde::v8_serialize(message);
            let mut f = Vec::with_capacity(payload.len() + 4);
            f.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            f.extend_from_slice(&payload);
            f
        } else {
            let sh = unsafe { crate::json::js_json_stringify(message, 0) };
            if sh.is_null() {
                return false;
            }
            let mut line = unsafe {
                let len = (*sh).byte_len as usize;
                let data = (sh as *const u8).add(std::mem::size_of::<StringHeader>());
                std::slice::from_raw_parts(data, len).to_vec()
            };
            line.push(b'\n');
            line
        };

        let mut guard = cp_live_lock();
        if let Some(map) = guard.as_mut()
            && let Some(lc) = map.get_mut(&handle)
            && let Some(sock) = lc.ipc_send.as_mut()
        {
            return sock.write_all(&frame).is_ok();
        }
        false
    }
}

/// Write an already-serialized JSON line on a child's IPC channel (newline
/// appended). Used by the cluster primary's `queryServerReply` (#4962); shares
/// the live-child lock so it never interleaves with `cp_ipc_send`.
pub fn cp_ipc_send_raw_json(handle: u64, json: &str) -> bool {
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (handle, json);
        return false;
    }
    #[cfg(any(unix, windows))]
    {
        use std::io::Write;
        // Match the channel's selected framing. Cluster's query-server reply
        // is built as JSON in Rust, but an advanced channel still requires a
        // V8-serialized payload just like every user-visible IPC message.
        let advanced = {
            let guard = cp_live_lock();
            guard
                .as_ref()
                .and_then(|map| map.get(&handle))
                .map(|lc| lc.ipc_advanced)
                .unwrap_or(false)
        };
        let frame = if advanced {
            let sh = crate::string::js_string_from_bytes(json.as_ptr(), json.len() as u32);
            let message = f64::from_bits(unsafe { crate::json::js_json_parse(sh) }.bits());
            let payload = super::v8_serde::v8_serialize(message);
            let mut frame = Vec::with_capacity(payload.len() + 4);
            frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            frame.extend_from_slice(&payload);
            frame
        } else {
            let mut frame = Vec::with_capacity(json.len() + 1);
            frame.extend_from_slice(json.as_bytes());
            frame.push(b'\n');
            frame
        };
        let mut guard = cp_live_lock();
        if let Some(map) = guard.as_mut()
            && let Some(lc) = map.get_mut(&handle)
            && let Some(sock) = lc.ipc_send.as_mut()
        {
            return sock.write_all(&frame).is_ok();
        }
        false
    }
}

/// Serialize the indexed listener reply and its descriptor with child IPC writes.
#[cfg(unix)]
pub(crate) fn cp_ipc_listener_reply(
    handle: u64,
    request: u64,
    result: i32,
    fd: Option<i32>,
    rr: bool,
) -> bool {
    let guard = cp_live_lock();
    guard
        .as_ref()
        .and_then(|map| map.get(&handle))
        .and_then(|child| child.ipc_send.as_ref())
        .is_some_and(|socket| {
            crate::cluster_sched::send_listener_reply(socket, request, result, fd, rr)
        })
}

/// Send `header` and a reference to `socket` that only this child can open.
#[cfg(windows)]
pub(crate) fn cp_ipc_send_socket(
    handle: u64,
    header: &[u8],
    socket: Option<std::os::windows::io::RawSocket>,
) -> bool {
    let mut guard = cp_live_lock();
    let Some(child) = guard.as_mut().and_then(|map| map.get_mut(&handle)) else {
        return false;
    };
    let pid = child.pid as u32;
    let frame = crate::cluster_sched::indexed::windows::socket_frame(header, socket, pid);
    match (frame, child.ipc_send.as_mut()) {
        (Ok(frame), Some(channel)) => channel.write_all(&frame).is_ok(),
        _ => false,
    }
}

/// Pass a connection fd to a child over its IPC socketpair via `SCM_RIGHTS`
/// (#4962 SCHED_RR). Holds the live-child lock so the framed send is atomic
/// against `cp_ipc_send`. Returns false (caller closes the fd) when the child
/// is gone.
#[cfg(unix)]
pub fn cp_ipc_send_fd(handle: u64, key_id: u32, payload_fd: std::os::unix::io::RawFd) -> bool {
    use std::os::unix::io::AsRawFd;
    let guard = cp_live_lock();
    let Some(map) = guard.as_ref() else {
        return false;
    };
    let Some(lc) = map.get(&handle) else {
        return false;
    };
    let Some(sock) = lc.ipc_send.as_ref() else {
        return false;
    };
    crate::cluster_sched::send_fd_over(sock.as_raw_fd(), key_id, payload_fd)
}

/// `child.disconnect()` — shut the IPC socket down (the reader thread then sees
/// EOF and exits). Returns whether a channel was present. #1933.
pub(super) fn cp_ipc_disconnect(handle: u64) -> bool {
    #[cfg(not(any(unix, windows)))]
    {
        let _ = handle;
        return false;
    }

    #[cfg(any(unix, windows))]
    {
        let mut guard = cp_live_lock();
        if let Some(map) = guard.as_mut()
            && let Some(lc) = map.get_mut(&handle)
            && let Some(sock) = lc.ipc_send.take()
        {
            #[cfg(unix)]
            let _ = sock.shutdown(std::net::Shutdown::Both);
            #[cfg(windows)]
            let _ = sock.shutdown();
            return true;
        }
        false
    }
}

// Rule R-SPAWN (lane SPAWN1): what node 26 lib/child_process.js does to the
// operands of spawn / spawnSync / execFile / execFileSync / exec / execSync
// (normalizeSpawnArguments, getValidStdio, validateAbortSignal):
// - file: validateString (a non-string is ERR_INVALID_ARG_TYPE, whose
//   message inspects it); perry's codegen ToStrings it (slot_str_ptr), so
//   ToPrimitive is declared too (a superset of node).
// - args: an Array is copied (ArrayPrototypeSlice) and each element is
//   ToString'd by validateArgumentNullCheck (StringPrototypeIncludes); a
//   non-array object in that place is the options.
// - options: copied by `{ __proto__: null, ...options }` (each own
//   enumerable value read once, own getters run); `cwd` is a PathLike;
//   `env` (truthy) is for-in enumerated, each value read and ToString'd
//   (`${key}=${value}`); NODE_V8_COVERAGE / NODE_OPTIONS may be copied
//   INTO the caller's env object from process.env (copyProcessEnvToEnv,
//   copyPermissionModelFlagsToEnv): a string store; a `stdio` element
//   that is an object is read for `fd` / `_handle`; `signal` is read for
//   `aborted` / `reason` and gets addEventListener('abort', host listener,
//   options) called on it; every other option is type-checked only (an
//   ERR_INVALID_ARG_TYPE message inspects the value).
// Nothing else of the operands is kept, and nothing writes a builtin
// prototype. The ChildProcess spawn / exec / execFile return stays
// `unknown` (a host object whose listeners the model does not yet run);
// spawnSync's result is the fresh record below; a callback is called with
// (null | the error, stdout, stderr) as strings or Buffers (`encoding`),
// this = undefined. The error of a failed run holds `spawnargs` (an array)
// or the sync result fields, so it is `unknown` too.
crate::realm_decl! { "node:child_process.spawn", effects = { coerce(arg(0), ToPrimitive); coerce(arg(0), ShallowInspect); reads(arg(1)); coerce(elems(arg(1)), ToPrimitive); coerce(arg(1), ShallowInspect); reads(values(arg(1))); coerce(values(arg(1)), ShallowInspect); path(field(arg(1), cwd)); coerce(field(arg(1), env), OwnKeys); coerce(values(field(arg(1), env)), ToPrimitive); coerce(values(proto(field(arg(1), env))), ToPrimitive); stores(prim(str) -> field(field(arg(1), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(1), env), NODE_OPTIONS)); reads(field(elems(field(arg(1), stdio)), fd), field(elems(field(arg(1), stdio)), _handle)); reads(field(field(arg(1), signal), aborted), field(field(arg(1), signal), reason)); calls(field(field(arg(1), signal), addEventListener), this = field(arg(1), signal), args = [prim(str), unknown, fresh(Object.prototype)]); reads(values(arg(2))); coerce(values(arg(2)), ShallowInspect); path(field(arg(2), cwd)); coerce(field(arg(2), env), OwnKeys); coerce(values(field(arg(2), env)), ToPrimitive); coerce(values(proto(field(arg(2), env))), ToPrimitive); stores(prim(str) -> field(field(arg(2), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(2), env), NODE_OPTIONS)); reads(field(elems(field(arg(2), stdio)), fd), field(elems(field(arg(2), stdio)), _handle)); reads(field(field(arg(2), signal), aborted), field(field(arg(2), signal), reason)); calls(field(field(arg(2), signal), addEventListener), this = field(arg(2), signal), args = [prim(str), unknown, fresh(Object.prototype)]); throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | runtime_error); stores(fresh); returns(unknown) } }
/// `child_process.spawn(command[, args][, options])` — returns a live streaming
/// ChildProcess (#1934). `cmd_ptr` is a raw `StringHeader` pointer; `args` and
/// `options` are the operands' JS values (`undefined` when absent). The
/// object SHAPE matches the former buffered implementation (`pid`, `exitCode`,
/// `signalCode`, `killed`, `connected`, `spawnargs`, `spawnfile`, `stdout`,
/// `stderr`, `stdin`, `stdio`) plus the hidden `__cpHandle` registry key.
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_spawn_streams(cmd_ptr: i64, args: f64, options: f64) -> f64 {
    cp_require_process_support();
    let cmd_str = unsafe { cp_read_string_header(cmd_ptr) };
    // Every argument and option read is a Get that can run a getter and
    // collect, and every object built below allocates: the operands, the
    // option bag, the signal and the ChildProcess are rooted here and read
    // back from their roots at each use, as `spawn_sync` does.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_nanbox_f64(args);
    let options = scope.root_nanbox_f64(options);
    let arg_strs = cp_args_from_value(args.get_nanbox_f64());
    validate::cp_validate_no_null_bytes("file", &cmd_str);
    args.set_nanbox_f64(validate::cp_validate_args(args.get_nanbox_f64()));

    let opts = scope.root_nanbox_f64(cp_options_from_args(
        args.get_nanbox_f64(),
        options.get_nanbox_f64(),
    ));
    let abort_signal =
        cp_read_abort_signal(opts.get_nanbox_f64()).map(|signal| scope.root_nanbox_f64(signal));

    // stdout/stderr Readable + stdin Writable sub-objects (unix: pipe
    // sockets, built once the spawn succeeded).
    #[cfg(not(unix))]
    let stdout_obj = scope.root_nanbox_f64(cp_build_readable());
    #[cfg(not(unix))]
    let stderr_obj = scope.root_nanbox_f64(cp_build_readable());
    #[cfg(not(unix))]
    let stdin_obj = scope.root_nanbox_f64(cp_build_writable());
    let stdio_count = cp_stdio_slots(opts.get_nanbox_f64());
    let stdio_kinds = cp_read_stdio(opts.get_nanbox_f64(), stdio_count);
    let timeout = cp_read_timeout(opts.get_nanbox_f64());
    let kill_signal = cp_read_kill_signal(opts.get_nanbox_f64());

    // spawnargs = [argv0 ?? command, ...args]
    let argv0 = cp_spawnargs_argv0(&cmd_str, opts.get_nanbox_f64());
    let spawnargs = {
        let items: Vec<&str> = std::iter::once(argv0.as_str())
            .chain(arg_strs.iter().map(String::as_str))
            .collect();
        scope.root_nanbox_f64(cp_box_string_array(&items))
    };

    let cp_methods: [(&str, CpFn); 11] = [
        ("on", crate::fn_info!(cp_method_on, 2; with_declared(2))),
        ("once", crate::fn_info!(cp_method_on, 2; with_declared(2))),
        (
            "addListener",
            crate::fn_info!(cp_method_on, 2; with_declared(2)),
        ),
        (
            "prependListener",
            crate::fn_info!(cp_method_on, 2; with_declared(2)),
        ),
        (
            "removeListener",
            crate::fn_info!(cp_method_remove_listener, 2; with_declared(2)),
        ),
        (
            "off",
            crate::fn_info!(cp_method_remove_listener, 2; with_declared(2)),
        ),
        (
            "removeAllListeners",
            crate::fn_info!(cp_method_remove_all_listeners, 1; with_declared(1)),
        ),
        ("emit", crate::fn_info!(cp_method_emit, 2; with_declared(2))),
        ("kill", crate::fn_info!(cp_method_kill, 1; with_declared(1))),
        ("ref", crate::fn_info!(cp_method_ref, 0; with_declared(0))),
        (
            "unref",
            crate::fn_info!(cp_method_unref, 0; with_declared(0)),
        ),
    ];
    let cp_obj = cp_build_object(&cp_methods, CP_SHAPE_ID + cp_methods.len() as u32);
    let cp = scope.root_nanbox_f64(cp_box_ptr(cp_obj as *const u8));
    cp_install_dispose(cp.get_nanbox_f64());

    #[cfg(not(unix))]
    for (key, kind, object) in [
        (&b"stdout"[..], stdio_kinds[1], &stdout_obj),
        (b"stderr", stdio_kinds[2], &stderr_obj),
        (b"stdin", stdio_kinds[0], &stdin_obj),
    ] {
        let value = cp_stdio_js_value(kind, object.get_nanbox_f64());
        cp_set_field(cp.get_nanbox_f64(), key, value);
    }
    #[cfg(not(unix))]
    let extra_streams = {
        let mut stdio = crate::array::js_array_alloc(stdio_count as u32);
        stdio = crate::array::js_array_push_f64(
            stdio,
            cp_stdio_js_value(stdio_kinds[0], stdin_obj.get_nanbox_f64()),
        );
        stdio = crate::array::js_array_push_f64(
            stdio,
            cp_stdio_js_value(stdio_kinds[1], stdout_obj.get_nanbox_f64()),
        );
        stdio = crate::array::js_array_push_f64(
            stdio,
            cp_stdio_js_value(stdio_kinds[2], stderr_obj.get_nanbox_f64()),
        );
        let mut extra_streams = Vec::new();
        for (fd, kind) in stdio_kinds.iter().copied().enumerate().skip(3) {
            let stream = if kind == CpStdio::Pipe {
                cp_build_readable()
            } else {
                TAG_NULL_F64
            };
            if kind == CpStdio::Pipe {
                extra_streams.push((fd, stream));
            }
            stdio = crate::array::js_array_push_f64(stdio, cp_stdio_js_value(kind, stream));
        }
        cp_set_field(
            cp.get_nanbox_f64(),
            b"stdio",
            cp_box_ptr(stdio as *const u8),
        );
        extra_streams
    };

    cp_set_field(cp.get_nanbox_f64(), b"exitCode", TAG_NULL_F64);
    cp_set_field(cp.get_nanbox_f64(), b"signalCode", TAG_NULL_F64);
    cp_set_field(cp.get_nanbox_f64(), b"killed", TAG_FALSE_F64);
    cp_set_field(cp.get_nanbox_f64(), b"connected", TAG_FALSE_F64);
    cp_set_field(
        cp.get_nanbox_f64(),
        b"spawnargs",
        spawnargs.get_nanbox_f64(),
    );
    let spawnfile = cp_box_string(&cmd_str);
    cp_set_field(cp.get_nanbox_f64(), b"spawnfile", spawnfile);

    // Build + launch the child (honoring `shell`/`cwd`/`env`), non-blocking.
    let mut command = cp_build_command(&cmd_str, &arg_strs, opts.get_nanbox_f64());
    // A failed launch keeps the pipes it made: Node wraps them anyway.
    let launch = cp_apply_live_stdio(&mut command, &stdio_kinds)
        .map_err(|error| (error, Vec::new()))
        .and_then(|pipes| {
            #[cfg(not(windows))]
            let launch = crate::agent_state::spawn::refuse_unclaimed_self(
                &command.get_program().to_string_lossy(),
            )
            .and_then(|()| super::default_signals::spawn(&mut command));
            #[cfg(windows)]
            let launch = super::windows_child::spawn(
                &mut command,
                &stdio_kinds,
                super::options::cp_read_argv0(opts.get_nanbox_f64()).as_deref(),
                cp_object_ptr(cp_get_field(opts.get_nanbox_f64(), b"env")).is_some(),
                cp_get_field(opts.get_nanbox_f64(), b"detached").to_bits()
                    == TAG_TRUE_F64.to_bits(),
            );
            match launch {
                Ok(child) => Ok((child, pipes)),
                Err(error) => Err((error, pipes)),
            }
        });

    match launch {
        #[cfg(unix)]
        Ok((child, parents)) => {
            let sockets =
                cp_attach_pipe_sockets(&scope, cp.get_nanbox_f64(), &stdio_kinds, parents);
            let handle = cp_register_live_child(
                ChildObjects {
                    cp: cp.get_nanbox_f64(),
                    stdout_obj: sockets.slot(1),
                    stderr_obj: sockets.slot(2),
                    stdin_obj: sockets.slot(0),
                },
                sockets.readable.len() as u32,
                child,
                None,
                false,
                KillAfter {
                    timeout,
                    kill_signal,
                },
            );
            cp_watch_pipe_closes(handle, &sockets);
            cp_install_abort_signal(
                handle,
                abort_signal.as_ref().map(|signal| signal.get_nanbox_f64()),
                opts.get_nanbox_f64(),
            );
        }
        #[cfg(not(unix))]
        Ok((child, extra_readers)) => {
            let handle = cp_register_live_child(
                ChildObjects {
                    cp: cp.get_nanbox_f64(),
                    stdout_obj: stdout_obj.get_nanbox_f64(),
                    stderr_obj: stderr_obj.get_nanbox_f64(),
                    stdin_obj: stdin_obj.get_nanbox_f64(),
                },
                extra_readers
                    .into_iter()
                    .filter_map(|(fd, pipe)| {
                        extra_streams
                            .iter()
                            .find(|(stream_fd, _)| *stream_fd == fd)
                            .map(|(_, stream)| (fd, *stream, pipe))
                    })
                    .collect(),
                0,
                child,
                None,
                false,
                KillAfter {
                    timeout,
                    kill_signal,
                },
            );
            cp_install_abort_signal(
                handle,
                abort_signal.as_ref().map(|signal| signal.get_nanbox_f64()),
                opts.get_nanbox_f64(),
            );
        }
        Err((e, pipes)) => {
            // Spawn failure (e.g. ENOENT): Node emits a single `error` event and
            // never `spawn`/`exit`. Defer it so a synchronously-registered
            // handler is present. The error carries Node's errno shape:
            // `code`/`errno`/`syscall`/`path`/`spawnargs`, message
            // `spawn <cmd> <CODE>`.
            cp_set_field(cp.get_nanbox_f64(), b"pid", cp_undefined());
            let code = super::cp_io_error_code(&e);
            let syscall = format!("spawn {cmd_str}");
            // A spawn an embedding host refused names the reason.
            let message = if code == "ENOTSUP" {
                format!("{syscall} {code}: {e}")
            } else {
                format!("{syscall} {code}")
            };
            // Node's error `spawnargs` excludes argv0 (internally `slice(1)`
            // of the handle's spawnargs), unlike `child.spawnargs`.
            let err =
                super::cp_make_launch_error(&message, code, &syscall, &cmd_str, Some(&arg_strs));
            cp_set_field(cp.get_nanbox_f64(), b"__cpError", err);
            cp_set_field(
                cp.get_nanbox_f64(),
                b"__cpSpawnErrno",
                super::cp_errno_number(code),
            );
            cp_set_field(
                cp.get_nanbox_f64(),
                b"exitCode",
                super::cp_errno_number(code),
            );
            #[cfg(unix)]
            cp_attach_failed_pipe_sockets(cp.get_nanbox_f64(), &stdio_kinds, pipes, false);
            #[cfg(not(unix))]
            drop(pipes);
            let emit_closure = crate::closure::js_closure_alloc(
                crate::fn_info!(super::failed_spawn::emit_error_then_close, 0; with_declared(0)),
                1,
            );
            crate::closure::js_closure_set_capture_ptr(emit_closure, 0, cp.get_nanbox_u64() as i64);
            crate::builtins::js_queue_next_tick(emit_closure as i64);
        }
    }

    cp.get_nanbox_f64()
}

/// Deferred single-`error` emit for the spawn/fork failure path. Slot 0
/// captures the ChildProcess value.
#[cfg(not(unix))]
pub(super) extern "C" fn cp_emit_spawn_error(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let unhandled = super::failed_spawn::emit_spawn_error(cp_this(this, closure));
    super::failed_spawn::throw_if_unhandled(unhandled);
    cp_undefined()
}

/// Node's `onexit` destroys the stdin socket before `'exit'` (or a failed
/// spawn's `'error'`).
#[cfg(unix)]
pub(super) fn cp_destroy_pipe(cp: f64, name: &[u8]) {
    let socket = cp_get_field(cp, name);
    if super::cp_object_ptr(socket).is_some() {
        // SAFETY: a pipe socket; `destroy` is its own method.
        unsafe {
            crate::object::js_native_call_method(
                socket,
                b"destroy".as_ptr() as *const i8,
                7,
                std::ptr::null(),
                0,
            );
        }
    }
}

/// Node's `onexit` ends with `process.nextTick(flushStdio)`: every readable
/// socket in `stdio` is resumed, so a pipe the program never read drains its
/// bytes and its EOF and reaches `'close'`, which the ChildProcess's own
/// `'close'` waits for. The tick gives the `'exit'` listeners one last chance
/// to start reading first. (Node skips a stream used as another child's
/// stdio; perry's `stdio` option takes no streams, so none is.)
#[cfg(unix)]
fn cp_queue_flush_stdio(cp: f64) {
    // The closure allocates and may collect: the ChildProcess is rooted across
    // it and captured from the root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let closure =
        crate::closure::js_closure_alloc(crate::fn_info!(cp_flush_stdio, 0; with_declared(0)), 1);
    crate::closure::js_closure_set_capture_ptr(closure, 0, cp.get_nanbox_u64() as i64);
    crate::builtins::js_queue_next_tick(closure as i64);
}

#[cfg(unix)]
extern "C" fn cp_flush_stdio(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp_this(this, closure));
    let stdio = scope.root_nanbox_f64(cp_get_field(cp.get_nanbox_f64(), b"stdio"));
    let Some(array) = super::cp_array_ptr(stdio.get_nanbox_f64()) else {
        return cp_undefined();
    };
    let count = crate::array::js_array_length(array);
    for index in 0..count {
        let Some(array) = super::cp_array_ptr(stdio.get_nanbox_f64()) else {
            break;
        };
        let stream = scope.root_nanbox_f64(crate::array::js_array_get_f64(array, index));
        if super::cp_object_ptr(stream.get_nanbox_f64()).is_none()
            || crate::value::js_is_truthy(cp_get_field(stream.get_nanbox_f64(), b"readable")) == 0
        {
            continue;
        }
        // SAFETY: a stdio socket; `resume` is its own method.
        unsafe {
            crate::object::js_native_call_method(
                stream.get_nanbox_f64(),
                b"resume".as_ptr() as *const i8,
                6,
                std::ptr::null(),
                0,
            );
        }
    }
    cp_undefined()
}

#[cfg(not(unix))]
pub(super) extern "C" fn cp_emit_spawn_close(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp_this(this, closure));
    super::failed_spawn::finish_outputs(cp.get_nanbox_f64());
    let code = cp_get_field(cp.get_nanbox_f64(), b"exitCode");
    cp_loop_turn(|| {
        cp_emit(cp.get_nanbox_f64(), "close", &[code, TAG_NULL_F64]);
    });
    cp_undefined()
}

// ============================================================================
// Main-thread pump
// ============================================================================

/// Drive the reactor one tick: emit pending `spawn`/`data`/`end`/`exit`/`close`
/// for all live children. Called from `js_run_stdlib_pump`.
///
/// `extern "C"` wrapper registered into the armed runtime-pump slots on the
/// first live child (see `stdlib_pump::register_runtime_pump`) — programs
/// that never spawn link no reactor code.
extern "C" fn cp_reactor_pump_extern() {
    cp_reactor_pump();
}

pub(crate) fn cp_reactor_pump() {
    if CP_LIVE_COUNT.load(Ordering::Relaxed) == 0 {
        return;
    }
    if CP_PUMPING.with(|p| p.replace(true)) {
        return; // already pumping (re-entrant await inside a handler)
    }
    // turnloop P2: a child's pipes are loop operations now, so their bytes
    // exist only once the loop has been turned. A caller that drives this pump
    // without parking — the `await` poll loop, and the lifecycle tests below —
    // would otherwise spin against a queue nothing can fill. (wasm32 has no
    // turnloop, so nothing is adopted and there is nothing to drain.)
    #[cfg(all(not(unix), not(target_arch = "wasm32")))]
    crate::turnloop_proc::drain_pending();
    cp_reactor_pump_inner();
    CP_PUMPING.with(|p| p.set(false));
}

/// Turns that a reaped child's output gets before its `exit`.
#[cfg(all(unix, not(target_arch = "wasm32")))]
const OUTPUT_TURNS: usize = 4;

fn cp_reactor_pump_inner() {
    // --- Phase 0: emit `spawn` for newly-registered children. ---
    // Snapshot under a brief lock, then emit OUTSIDE the lock (emit calls user
    // callbacks which allocate / can trigger GC; the GC root scanner also locks
    // CP_LIVE, so holding it across an allocation would deadlock the same
    // thread).
    let to_spawn: Vec<u64> = {
        let guard = cp_live_lock();
        match guard.as_ref() {
            Some(map) => map
                .iter()
                .filter(|(_, lc)| crate::agent::owns(lc.owner) && !lc.spawned)
                .map(|(h, _)| *h)
                .collect(),
            None => Vec::new(),
        }
    };
    for &handle in &to_spawn {
        // Earlier listeners can move every child in the registry.
        let Some(cp_bits) = cp_lookup_cp_bits(handle) else {
            continue;
        };
        cp_loop_turn(|| {
            cp_emit(f64::from_bits(cp_bits), "spawn", &[]);
        });
        crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
        if let Some(map) = cp_live_lock().as_mut()
            && let Some(lc) = map.get_mut(&handle)
        {
            lc.spawned = true;
        }
    }
    // A listener can spawn another child. Give that child its spawn event
    // before consuming any of its queued output.
    if !to_spawn.is_empty()
        && cp_live_lock().as_ref().is_some_and(|map| {
            map.values()
                .any(|lc| crate::agent::owns(lc.owner) && !lc.spawned)
        })
    {
        return;
    }

    // Unix stdio lives in net.Socket. On Windows the first turn can just
    // arm the pipe read, so collect its completion after spawn as well.
    #[cfg(not(target_arch = "wasm32"))]
    if cfg!(unix) || !to_spawn.is_empty() {
        crate::event_pump::settle_loop_once();
    }

    // --- Phase A: drain queued data/eof/exited events. ---
    let events = cp_take_own_events();
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    let reaped_child = events
        .iter()
        .any(|event| matches!(event, CpEvent::Exited { .. }));
    for ev in events {
        match ev {
            #[cfg(not(unix))]
            CpEvent::Data { handle, fd, bytes } => {
                if let Some(cp_bits) = cp_lookup_cp_bits(handle) {
                    let cp = f64::from_bits(cp_bits);
                    let stream = cp_stdio_stream(cp, fd);
                    if cp_is_exec(handle) {
                        cp_exec_data(handle, stream, fd, &bytes, false);
                    } else if super::cp_object_ptr(stream).is_some() {
                        cp_loop_turn(|| {
                            let encoding =
                                cp_value_to_string(cp_get_field(stream, b"__cpEncoding"));
                            let chunk = match encoding {
                                Some(encoding) => cp_box_output(&bytes, &CpOutput::Text(encoding)),
                                None => cp_make_buffer(&bytes),
                            };
                            cp_emit(stream, "data", &[chunk]);
                        });
                    }
                }
            }
            #[cfg(not(unix))]
            CpEvent::Eof { handle, fd } => {
                let mut end_fds = Vec::new();
                if let Some(map) = cp_live_lock().as_mut()
                    && let Some(lc) = map.get_mut(&handle)
                {
                    match fd {
                        1 if lc.stderr_open => lc.stdout_eof_pending = true,
                        1 => {
                            lc.stdout_open = false;
                            end_fds.push(1);
                        }
                        2 => {
                            lc.stderr_open = false;
                            end_fds.push(2);
                            if lc.stdout_eof_pending {
                                lc.stdout_eof_pending = false;
                                lc.stdout_open = false;
                                end_fds.push(1);
                            }
                        }
                        _ => {
                            lc.extra_open.retain(|extra_fd| *extra_fd != fd);
                            end_fds.push(fd);
                        }
                    }
                }
                for fd in &end_fds {
                    if cp_is_exec(handle)
                        && let Some(cp_bits) = cp_lookup_cp_bits(handle)
                    {
                        let stream = cp_stdio_stream(f64::from_bits(cp_bits), *fd);
                        cp_exec_data(handle, stream, *fd, &[], true);
                    }
                    if let Some(cp_bits) = cp_lookup_cp_bits(handle) {
                        let stream = cp_stdio_stream(f64::from_bits(cp_bits), *fd);
                        if super::cp_object_ptr(stream).is_some() {
                            super::cp_readable_end(stream);
                        }
                    }
                }
                for _ in end_fds {
                    cp_count_close(handle);
                }
            }
            CpEvent::Exited {
                handle,
                code,
                signal,
            } => {
                if let Some(map) = cp_live_lock().as_mut()
                    && let Some(lc) = map.get_mut(&handle)
                {
                    // Windows: a kill()/timeout/abort termination surfaces
                    // here as the synthetic `TerminateProcess` exit code
                    // with no signal. Substitute the signal recorded at
                    // kill time so the exit event carries Node's
                    // `(code: null, signal: <requested>)` shape — see
                    // `LiveChild::win_kill_signal`.
                    #[cfg(windows)]
                    let (code, signal) = match lc.win_kill_signal {
                        Some(sig) if signal.is_none() => (None, Some(sig)),
                        _ => (code, signal),
                    };
                    lc.exited = Some((code, signal));
                }
            }
            CpEvent::Message { handle, json } => {
                // #1933: parse the IPC line on the main thread and deliver it as
                // a `'message'` event on the ChildProcess.
                if let Some(cp_bits) = cp_lookup_cp_bits(handle) {
                    let cp = f64::from_bits(cp_bits);
                    let sh = crate::string::js_string_from_bytes(json.as_ptr(), json.len() as u32);
                    cp_loop_turn(|| {
                        let msg = f64::from_bits(unsafe { crate::json::js_json_parse(sh) }.bits());
                        cp_emit(cp, "message", &[msg]);
                    });
                }
            }
            CpEvent::MessageAdvanced { handle, bytes } => {
                // #2130: deserialize the V8 structured-clone payload on the main
                // thread and deliver it as a `'message'` event.
                if let Some(cp_bits) = cp_lookup_cp_bits(handle) {
                    let cp = f64::from_bits(cp_bits);
                    cp_loop_turn(|| {
                        let msg = super::v8_serde::v8_deserialize(&bytes);
                        cp_emit(cp, "message", &[msg]);
                    });
                }
            }
            CpEvent::IpcClosed { handle } => {
                // Disconnect first, as Node does: the last counted close
                // drops the registry entry that leads to the ChildProcess.
                if let Some(cp_bits) = cp_lookup_cp_bits(handle) {
                    let scope = crate::gc::RuntimeHandleScope::new();
                    let cp = scope.root_nanbox_u64(cp_bits);
                    let connected = cp_get_field(cp.get_nanbox_f64(), b"connected");
                    if connected.to_bits() == TAG_TRUE_F64.to_bits() {
                        super::emitter::cp_begin_disconnect(cp.get_nanbox_f64());
                    }
                }
                cp_count_close(handle);
                crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
            }
            CpEvent::Timeout { handle, signal } => {
                // `Some(settled)` for an exec child, whose callback error tells
                // that the timeout fired.
                let exec = cp_live_lock()
                    .as_mut()
                    .and_then(|map| map.get_mut(&handle)?.exec.as_mut())
                    .map(|exec| {
                        exec.timed_out |= !exec.settled;
                        exec.settled
                    });
                // Node's timer goes once the callback was called.
                if exec == Some(true) {
                    continue;
                }
                if let Some(cp_bits) = cp_live_kill_signum(handle, signal) {
                    cp_set_field(f64::from_bits(cp_bits), b"killed", TAG_TRUE_F64);
                }
                // Node's `execFile` destroys stdout and stderr too: a pipe that
                // a grandchild holds open does not delay the callback.
                #[cfg(unix)]
                if exec.is_some()
                    && let Some(cp_bits) = cp_lookup_cp_bits(handle)
                {
                    let scope = crate::gc::RuntimeHandleScope::new();
                    let cp = scope.root_nanbox_u64(cp_bits);
                    cp_loop_turn(|| {
                        cp_destroy_pipe(cp.get_nanbox_f64(), b"stdout");
                        cp_destroy_pipe(cp.get_nanbox_f64(), b"stderr");
                    });
                }
            }
            CpEvent::Abort { handle } => {
                let Some((kill_signal, signal_bits, listener_bits)) = cp_take_abort_fields(handle)
                else {
                    continue;
                };
                // The listener's removal, the error, the callback and the
                // listeners of `error` allocate.
                let scope = crate::gc::RuntimeHandleScope::new();
                let abort_signal = scope.root_nanbox_u64(signal_bits);
                cp_cleanup_abort_listener(signal_bits, listener_bits);
                if !cp_live_kill_signal(handle, kill_signal) {
                    continue;
                }
                let Some(cp_bits) = cp_lookup_cp_bits(handle) else {
                    continue;
                };
                let cp = scope.root_nanbox_u64(cp_bits);
                cp_set_field(cp.get_nanbox_f64(), b"killed", TAG_TRUE_F64);
                let error =
                    cp_abort_child(handle, cp.get_nanbox_f64(), abort_signal.get_nanbox_f64());
                cp_loop_turn(|| {
                    cp_emit(cp.get_nanbox_f64(), "error", &[error]);
                });
            }
            #[cfg(not(unix))]
            CpEvent::StdinWritten {
                handle,
                len,
                broken,
            } => cp_stdin_written(handle, len, broken),
        }
    }

    // A reaped peer has closed its descriptors. Collect its socket completions
    // before onexit destroys stdin and cancels pending writes with a generic
    // error. Socket-backed stdio does not populate turnloop_proc's table.
    // libuv gives the rest of the output and its end ahead of the exit. The bound
    // is for a pipe that a grandchild keeps open.
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    for _ in 0..if reaped_child { OUTPUT_TURNS } else { 0 } {
        crate::turnloop_net::poll_phase_begin();
        crate::event_pump::settle_loop_once();
        crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
        while crate::turnloop_net::deliver_parked_eof() {
            crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
        }
    }

    // --- Phase B: emit `exit` once a child has exited, and `close` once every
    // close it waits for (exit, readable pipes, IPC) has happened. `close` is
    // never in exit's pump: it is deliberately left for a later pump: Node delivers it in the close-callback phase,
    // after check-phase `setImmediate` callbacks. For exec/execFile (#4912),
    // the buffered callback accompanies `close` on that following pump. ---
    let to_finish: Vec<CpCloseItem> = {
        let mut guard = cp_live_lock();
        let mut out = Vec::new();
        if let Some(map) = guard.as_mut() {
            for (h, lc) in map.iter_mut() {
                if !crate::agent::owns(lc.owner) || lc.closed || !lc.spawned {
                    continue;
                }
                if let Some((code, signal)) = lc.exited
                    && (!lc.exit_emitted || lc.closes_got >= lc.closes_needed)
                {
                    let close = lc.exit_emitted;
                    lc.exit_emitted = true;
                    lc.closed = close;
                    out.push(CpCloseItem {
                        handle: *h,
                        code,
                        signal,
                        pid: lc.pid,
                        abort_signal_bits: if close { lc.abort_signal_bits } else { 0 },
                        abort_listener_bits: if close { lc.abort_listener_bits } else { 0 },
                        exec: if close { lc.exec.take() } else { None },
                        process_ids: lc.process_ids,
                        pipe_ids: lc.pipe_ids,
                        refed: lc.refed,
                        close,
                    });
                    if close {
                        lc.abort_signal_bits = 0;
                        lc.abort_listener_bits = 0;
                    }
                }
            }
        }
        out
    };
    // The taken values left the live table (no longer scanned) and each item
    // runs user code (exit/close listeners, exec callbacks) that allocates:
    // every item's abort signal, listener and exec callback is rooted for the
    // whole drain and handed on from the roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let held: crate::gc::RootedSlice = to_finish
        .iter()
        .flat_map(|item| {
            let cb_bits = item.exec.as_ref().map_or(0, |exec| exec.cb_bits);
            [item.abort_signal_bits, item.abort_listener_bits, cb_bits]
                .map(|bits| scope.root_nanbox_u64(bits))
        })
        .collect();
    for (mut item, held) in to_finish.into_iter().zip(held.chunks_exact(3)) {
        item.abort_signal_bits = held[0].get_nanbox_u64();
        item.abort_listener_bits = held[1].get_nanbox_u64();
        if let Some(exec) = item.exec.as_mut() {
            exec.cb_bits = held[2].get_nanbox_u64();
        }
        if !item.close {
            // `close` (or the exec callback) is this child's next pump, and no
            // producer will wake the loop for it: every pipe is at EOF and the
            // waiter is done. Ask this agent's loop for that turn, or it parks
            // until some unrelated wake (its idle cap: a 1 s stall per child).
            crate::event_pump::js_notify_main_thread();
            let Some(cp_bits) = cp_lookup_cp_bits(item.handle) else {
                continue;
            };
            // The signal name, the field keys and the listeners allocate: the
            // ChildProcess and the signal name are rooted across them.
            let item_scope = crate::gc::RuntimeHandleScope::new();
            let cp = item_scope.root_nanbox_u64(cp_bits);
            let code_f = item.code.map(cp_exit_code_number).unwrap_or(TAG_NULL_F64);
            let signal_f = item_scope.root_nanbox_f64(
                item.signal
                    .map(|s| cp_box_string(cp_signal_name(s)))
                    .unwrap_or(TAG_NULL_F64),
            );
            // Node populates exitCode/signalCode before emitting `exit`, and
            // destroys stdin first (`onexit`: `this.stdin.destroy()`).
            cp_set_field(cp.get_nanbox_f64(), b"exitCode", code_f);
            cp_set_field(
                cp.get_nanbox_f64(),
                b"signalCode",
                signal_f.get_nanbox_f64(),
            );
            #[cfg(unix)]
            cp_destroy_pipe(cp.get_nanbox_f64(), b"stdin");
            cp_loop_turn(|| {
                cp_emit(
                    cp.get_nanbox_f64(),
                    "exit",
                    &[code_f, signal_f.get_nanbox_f64()],
                );
            });
            #[cfg(unix)]
            cp_queue_flush_stdio(cp.get_nanbox_f64());
            cp_count_close(item.handle);
            continue;
        }

        cp_finish_close(item);
    }
}

/// The ChildProcess's terminal step: the exec/execFile callback, `'close'`,
/// then the registry entry and its async resources go. Phase B runs it a pump
/// after `exit`; a pipe socket's `'close'` that is the last close runs it
/// right away, as Node's `maybeClose` does inside that socket's `'close'`.
fn cp_finish_close(item: CpCloseItem) {
    cp_cleanup_abort_listener(item.abort_signal_bits, item.abort_listener_bits);
    if let Some(exec) = item.exec {
        // exec's callback is node's reaction to the last stdio pipe closing
        // (node 26.12.1 reports PIPEWRAP), so it runs in the stdout pipe's
        // resource; a child without one falls back to the process resource.
        let ids = if item.pipe_ids[1].async_id != 0 {
            item.pipe_ids[1]
        } else {
            item.process_ids
        };
        crate::async_hook_slots::enter_resource_scope(ids);
        cp_loop_turn(|| cp_exec_fire_close(item.handle, exec, item.code, item.signal, item.pid));
        crate::async_hook_slots::leave_resource_scope(ids.async_id);
    }
    if let Some(cp_bits) = cp_lookup_cp_bits(item.handle) {
        // Each field key allocates: the ChildProcess and the values read are
        // rooted across the reads.
        let scope = crate::gc::RuntimeHandleScope::new();
        let cp = scope.root_nanbox_u64(cp_bits);
        let code_f = scope.root_nanbox_f64(cp_get_field(cp.get_nanbox_f64(), b"exitCode"));
        let signal_f = scope.root_nanbox_f64(cp_get_field(cp.get_nanbox_f64(), b"signalCode"));
        cp_loop_turn(|| {
            cp_emit(
                cp.get_nanbox_f64(),
                "close",
                &[code_f.get_nanbox_f64(), signal_f.get_nanbox_f64()],
            );
        });
    }
    // Release any loop entry still carrying one of this child's pipes
    // BEFORE the registry entry goes, because that is where the ids live.
    #[cfg(not(unix))]
    cp_release_loop_streams(item.handle);
    // #11471: the entry may already be gone — a thread exit released it
    // (`release_cp_children_in_freed_ranges`), and that release owns the
    // counter decrement. Decrement only for the removal made here.
    let removed = cp_live_lock()
        .as_mut()
        .and_then(|map| map.remove(&item.handle))
        .is_some();
    crate::async_hook_slots::destroy(item.process_ids.async_id);
    for pipe in item.pipe_ids {
        crate::async_hook_slots::destroy(pipe.async_id);
    }
    if removed {
        CP_LIVE_COUNT.fetch_sub(1, Ordering::SeqCst);
        if item.refed {
            CP_REFED_COUNT.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// A child ready to enter its terminal step in Phase B — either `exit`/`close`
/// events (`exec` is `None`) or an exec/execFile callback (`exec` is `Some`).
struct CpCloseItem {
    handle: u64,
    code: Option<i32>,
    signal: Option<i32>,
    pid: i32,
    abort_signal_bits: u64,
    abort_listener_bits: u64,
    exec: Option<Box<CpExecPending>>,
    process_ids: crate::async_hook_slots::AsyncResourceIds,
    pipe_ids: [crate::async_hook_slots::AsyncResourceIds; 3],
    refed: bool,
    close: bool,
}

impl CpCloseItem {
    /// Holds what the item took out of the live table, which was its root.
    fn held(&self) -> crate::gc::PinnedValues {
        let callback = self.exec.as_ref().map_or(0, |exec| exec.cb_bits);
        crate::gc::PinnedValues::new(
            [self.abort_signal_bits, self.abort_listener_bits, callback].map(f64::from_bits),
        )
    }
}

/// #11471: drop every live child registered by a thread whose arena is being
/// freed.
///
/// A [`LiveChild`] holds the spawning thread's ChildProcess and stdio stream
/// objects, its AbortSignal/listener, an exec callback and stdin write
/// callbacks — all GC-rooted by `cp_reactor_scan_roots_mut`, and all emitted
/// on by the process-global pump. Left behind by an exited thread, every later
/// collection would mark/rewrite memory another arena may have reused, the
/// pump would emit `'exit'`/`'data'` onto it, and [`CP_REFED_COUNT`] would keep
/// the event loop alive forever. Values never cross threads, so an entry that
/// names the dead heap anywhere is wholly the dead thread's.
///
/// Runs in the exiting thread's TLS destructor (see `arena::thread_exit`): no
/// thread-locals, no JS, no async_hooks `destroy`. The child process itself is
/// NOT killed (Node does not kill a worker's children either); its reader and
/// waiter threads keep running and their events for this handle are skipped by
/// the pump, which already tolerates a missing entry. Dropping the entry
/// closes the retained stdin writer and IPC clone. A turnloop entry carrying a
/// pipe (`loop_streams`) lives on the dead thread's loop and goes down with it
/// rather than through `cp_release_loop_streams`, which needs that thread's
/// loop state. The counters are decremented here, for exactly the entries
/// removed here (Phase B only decrements for a removal it makes itself).
pub(crate) fn release_cp_children_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    if CP_LIVE_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let removed: Vec<LiveChild> = {
        let mut guard = cp_live_lock();
        let Some(map) = guard.as_mut() else {
            return;
        };
        let dead: Vec<u64> = map
            .iter()
            .filter(|(_, lc)| {
                freed.holds_bits(lc.cp_bits)
                    || lc.pipe_bits.iter().any(|&bits| freed.holds_bits(bits))
                    || freed.holds_bits(lc.abort_signal_bits)
                    || freed.holds_bits(lc.abort_listener_bits)
                    || lc
                        .exec
                        .as_ref()
                        .is_some_and(|exec| freed.holds_bits(exec.cb_bits))
                    || cp_stdin_holds_freed(lc, freed)
            })
            .map(|(handle, _)| *handle)
            .collect();
        dead.iter()
            .filter_map(|handle| map.remove(handle))
            .collect()
    };
    for lc in &removed {
        CP_LIVE_COUNT.fetch_sub(1, Ordering::SeqCst);
        if lc.refed {
            CP_REFED_COUNT.fetch_sub(1, Ordering::SeqCst);
        }
    }
    // Dropped after the lock is released: closing the stdin writer and IPC
    // clone are syscalls, and nothing here needs the registry any more.
    drop(removed);
}

/// Test probe (#11471): register a live-child entry for `cp` exactly as a
/// spawn would, minus the OS process: no pipes, no reader/waiter threads, and
/// already `spawned` and un-`ref`'d so no pump acts on it and no event loop
/// is held open by it. Returns the registry handle.
#[doc(hidden)]
pub fn cp_register_idle_live_child_for_test(cp: f64) -> u64 {
    let handle = CP_NEXT_LIVE_ID.fetch_add(1, Ordering::SeqCst);
    let no_ids = crate::async_hook_slots::AsyncResourceIds {
        async_id: 0,
        trigger_async_id: 0,
    };
    register_thread_exit_release();
    cp_live_lock().get_or_insert_with(HashMap::new).insert(
        handle,
        LiveChild {
            owner: crate::agent::current_agent(),
            cp_bits: cp.to_bits(),
            process_ids: no_ids,
            pipe_ids: [no_ids; 3],
            pipe_bits: [0; 3],
            pid: 0,
            #[cfg(not(unix))]
            stdin: None,
            #[cfg(not(unix))]
            stdout_open: false,
            #[cfg(not(unix))]
            stderr_open: false,
            #[cfg(not(unix))]
            stdout_eof_pending: false,
            #[cfg(not(unix))]
            extra_open: Vec::new(),
            #[cfg(not(unix))]
            loop_streams: Vec::new(),
            spawned: true,
            exited: None,
            exit_emitted: false,
            closes_needed: 1,
            closes_got: 0,
            closed: false,
            refed: false,
            ipc_send: None,
            ipc_advanced: false,
            abort_signal_bits: 0,
            abort_listener_bits: 0,
            abort_kill_signal: libc_sigterm(),
            #[cfg(windows)]
            win_kill_signal: None,
            #[cfg(windows)]
            win_proc_handle: 0,
            exec: None,
        },
    );
    CP_LIVE_COUNT.fetch_add(1, Ordering::SeqCst);
    handle
}

/// Test probe (#11471): is child `handle` still registered?
#[doc(hidden)]
pub fn cp_live_child_registered_for_test(handle: u64) -> bool {
    cp_live_lock()
        .as_ref()
        .is_some_and(|map| map.contains_key(&handle))
}

/// Test probes (#11471) for the reactor group's tables whose own modules are
/// `pub(crate)` (`pty::reactor`, `os::signal`), re-exported so the
/// thread-exit regression tests in `perry-stdlib` can reach them.
#[doc(hidden)]
pub mod thread_exit_test_probes {
    #[cfg(unix)]
    pub use crate::os::signal::process_signal_subscription_for_test;
    pub use crate::os::signal::set_process_signal_listener_count_for_test;
    #[cfg(any(unix, windows))]
    pub use crate::pty::reactor::pty_live_registered_for_test;
    #[cfg(unix)]
    pub use crate::pty::reactor::pty_register_idle_live_for_test;
}

/// A stdin completion callback still queued behind the writer lives in a
/// freed range (the unix stdin is a socket that owns its own callbacks).
#[cfg(not(unix))]
fn cp_stdin_holds_freed(lc: &LiveChild, freed: &crate::arena::thread_exit::FreedRanges) -> bool {
    lc.stdin
        .as_ref()
        .is_some_and(|stdin| stdin.callbacks.iter().any(|&bits| freed.holds_bits(bits)))
}
#[cfg(unix)]
fn cp_stdin_holds_freed(_: &LiveChild, _: &crate::arena::thread_exit::FreedRanges) -> bool {
    false
}

fn cp_lookup_cp_bits(handle: u64) -> Option<u64> {
    cp_live_lock()
        .as_ref()
        .and_then(|map| map.get(&handle).map(|lc| lc.cp_bits))
}

pub(super) fn cp_async_scope_for_target(
    handle: u64,
    target: f64,
) -> Option<crate::async_hook_slots::AsyncResourceIds> {
    let target_bits = target.to_bits();
    let guard = cp_live_lock();
    let child = guard.as_ref()?.get(&handle)?;
    if target_bits == child.cp_bits {
        return Some(child.process_ids);
    }
    child
        .pipe_bits
        .iter()
        .enumerate()
        .filter(|(index, bits)| *index != 0 || **bits != TAG_NULL_F64.to_bits())
        .find(|(_, bits)| **bits == target_bits)
        .map(|(index, _)| child.pipe_ids[index])
}

// ============================================================================
// Live `stdin.write()` / `kill()` — called from the mod.rs method bodies.
// ============================================================================

#[cfg(not(unix))]
/// What `stdin.write()` hands back to the method body (#9493).
pub(super) struct CpStdinWriteOutcome {
    /// Node's return value: the queued length, chunk included, was below the
    /// high-water mark.
    pub(super) below_high_water_mark: bool,
    /// Bytes still queued behind the pipe afterwards — `writableLength`.
    pub(super) writable_length: usize,
    /// The completion callback was taken over by the drain: it fires, in
    /// order, once the queue empties. Otherwise the caller defers it as before.
    pub(super) callback_queued: bool,
}

/// Write `bytes` to a live child's stdin — libuv's try-write (#9493). Returns
/// `None` when there is no live child, no open stdin, or `end()` already ran;
/// the caller then keeps its pre-existing completion path.
#[cfg(not(unix))]
pub(super) fn cp_live_stdin_write(
    handle: u64,
    bytes: &[u8],
    callback_bits: Option<u64>,
) -> Option<CpStdinWriteOutcome> {
    let mut guard = cp_live_lock();
    let lc = guard.as_mut()?.get_mut(&handle)?;
    let stdin = lc.stdin.as_mut()?;
    if stdin.end_pending {
        return None;
    }
    // Node counts the chunk into `writableLength` BEFORE dispatching it and
    // judges the return value against that: a chunk at or above the mark
    // returns `false` even when the pipe took all of it, and `'drain'` then
    // follows on the next turn.
    let length_with_chunk = stdin.queued.saturating_add(bytes.len());
    let below_high_water_mark = length_with_chunk < CP_STDIN_HIGH_WATER_MARK;
    let mut offset = 0;
    if stdin.queued == 0 {
        offset = stdin.try_write(bytes);
    }
    let remainder = &bytes[offset..];
    if !remainder.is_empty() {
        stdin.queued = stdin.queued.saturating_add(remainder.len());
        stdin.enqueue(handle, remainder.to_vec());
    }
    let mut callback_queued = false;
    if !below_high_water_mark {
        stdin.need_drain = true;
    }
    if !remainder.is_empty() || !below_high_water_mark {
        if let Some(bits) = callback_bits {
            stdin.callbacks.push(bits);
        }
        callback_queued = true;
        if remainder.is_empty() {
            // Written whole but over the mark: the callback and `'drain'` land
            // on the next turn, through the pump like a drained queue would.
            cp_push_event(CpEvent::StdinWritten {
                handle,
                len: 0,
                broken: false,
            });
        }
    }
    Some(CpStdinWriteOutcome {
        below_high_water_mark,
        writable_length: stdin.queued,
        callback_queued,
    })
}

/// Close a live child's stdin (`stdin.end()`). Returns `true` when the pipe
/// closed now (the child sees EOF); `false` when bytes are still queued, in
/// which case the close — and a callback queued through
/// `cp_live_stdin_queue_callback` — happens once the drain thread reports
/// them written (#9493). No-op if already closed / unknown.
#[cfg(not(unix))]
pub(super) fn cp_live_stdin_close(handle: u64) -> bool {
    if let Some(map) = cp_live_lock().as_mut()
        && let Some(lc) = map.get_mut(&handle)
    {
        if let Some(stdin) = lc.stdin.as_mut()
            && stdin.queued > 0
        {
            stdin.end_pending = true;
            return false;
        }
        lc.stdin = None;
    }
    true
}

/// Queue a completion callback behind the stdin bytes still in flight.
/// Returns `false` (nothing queued) when the queue is already empty.
#[cfg(not(unix))]
pub(super) fn cp_live_stdin_queue_callback(handle: u64, callback_bits: u64) -> bool {
    if let Some(map) = cp_live_lock().as_mut()
        && let Some(lc) = map.get_mut(&handle)
        && let Some(stdin) = lc.stdin.as_mut()
        && stdin.queued > 0
    {
        stdin.callbacks.push(callback_bits);
        return true;
    }
    false
}

mod integration;
mod kill;
// The lifecycle tests drive the reader/stdin-writer path; on unix the pipe
// slots are net sockets, covered by the child stdio gap tests.
#[cfg(all(test, windows))]
mod lifecycle_tests;
#[cfg(not(unix))]
mod stdin_drain;
mod timeout;
#[cfg(all(test, windows))]
#[path = "reactor/windows_kill_tests.rs"]
mod windows_kill_tests;
pub(crate) use integration::*;
pub(crate) use kill::*;
#[cfg(not(unix))]
use stdin_drain::*;
use timeout::*;
