//! WASIp2 stream transport for the shared Perry net ABI.
//!
//! wasi-sdk owns socket layouts and WASI imports. This module owns nonblocking
//! handles and native byte queues; the existing extension sink owns JS values.
//! Completions are delivered after releasing every state borrow, so sinks can
//! submit more work or close handles safely.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString};
use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};

#[path = "../turnloop_net/abi.rs"]
pub mod abi;
pub use abi::BindOptions;
#[path = "../event_pump/service_errors.rs"]
pub(crate) mod errors;
#[cfg(all(target_os = "wasi", target_env = "p1"))]
mod p1;
#[path = "../turnloop_net/sink.rs"]
mod sink;
pub mod transport;
pub use errors::NodeError;
pub use sink::{
    MAX_LINK_ROUTES, MAX_SUBSYSTEMS, NetCompletion, register_link_sink, register_sink,
    sink_installed,
};
// The completion kinds, as the native `turnloop_net` exports them.
#[cfg(all(target_os = "wasi", target_env = "p1"))]
pub(crate) use p1::drain_signals;
pub use sink::{
    NET_ACCEPT, NET_ATTEMPT, NET_CLOSED, NET_CONNECT, NET_DATA, NET_EOF, NET_ERROR,
    NET_FLAG_HANDLE_PARTS, NET_FLAG_LINK, NET_FLAG_PLAINTEXT, NET_FLAG_STALE, NET_SHUTDOWN,
    NET_TIMER, NET_WROTE,
};
pub use transport::{TRANSPORT_CORE_WORDS, TransportCore, TransportPayload};
type NetResult<T> = Result<T, NodeError>;

unsafe extern "C" {
    fn perry_wasi_tcp_open(
        host: *const i8,
        port: u16,
        listening: i32,
        backlog: i32,
        reuse_port: i32,
        nodelay: i32,
        pending: *mut i32,
    ) -> i32;
    fn perry_wasi_socket_nonblock(fd: i32) -> i32;
    fn perry_wasi_socket_connect_ready(fd: i32) -> i32;
    fn perry_wasi_socket_accept(fd: i32, nodelay: i32) -> i32;
    fn perry_wasi_socket_read(fd: i32, bytes: *mut u8, len: u32) -> i32;
    fn perry_wasi_socket_write(fd: i32, bytes: *const u8, len: u32) -> i32;
    fn perry_wasi_socket_shutdown(fd: i32) -> i32;
    fn perry_wasi_socket_close(fd: i32) -> i32;
    fn perry_wasi_socket_address(
        fd: i32,
        peer: i32,
        text: *mut i8,
        cap: u32,
        port: *mut u16,
    ) -> i32;
    fn perry_wasi_poll(
        fds: *const i32,
        kinds: *const u8,
        n: u32,
        timeout_ns: u64,
        ready: *mut u8,
    ) -> i32;
}

/// Read interest in a descriptor the park waits on.
pub(crate) const READ: u8 = 1;
/// Write interest in a descriptor the park waits on.
pub(crate) const WRITE: u8 = 2;
const STDIN_FD: i32 = 0;

/// Check for data, EOF or an error without consuming it.
fn read_ready(fd: i32) -> bool {
    let mut ready = 0;
    let result = unsafe { perry_wasi_poll(&fd, &READ, 1, 0, &mut ready) };
    result > 0 && ready != 0
}

/// Service stdin without waiting: a loop that never parks (a self-rearming
/// `setImmediate`) must still receive piped input and its EOF, so the ordinary
/// pump asks fd 0 whether it is readable with a zero-timeout poll. WASI has no
/// threads, so there is no reader thread to do it (#13953).
pub(crate) fn poll_stdin() {
    if crate::os::wasi_stdin_wanted() && read_ready(STDIN_FD) {
        crate::os::wasi_stdin_ready();
    }
}

/// The event-loop park of a WASI guest, which has no helper threads: sleep in
/// one host poll until a descriptor the loop waits on is ready or `budget` (the
/// time the timers left) runs out. The descriptors are every TCP handle with
/// interest (read while reading or accepting; write while writes queue or a
/// connect is pending, which the host reports writable once it settles), every
/// `node:dgram` socket (`dgram_reactor::interest`), the preview 1 signal stream
/// and fd 0 while the program reads stdin. Preview 1 polls with
/// `poll_oneoff`, preview 2 with libc `poll()` over the sockets' pollables.
/// With no descriptor the poll carries only its clock. That wait, unlike a
/// plain sleep, subscribes with nonzero precision, which is how the host knows
/// the event loop (and not `Bun.sleepSync`) may be woken by a response. Returns
/// false, having slept nothing, when the poll failed; the caller then uses its
/// ordinary timed sleep.
pub(crate) fn park(budget: Duration) -> bool {
    let stdin = crate::os::wasi_stdin_wanted();
    let mut fds = Vec::new();
    let mut kinds = Vec::new();
    STATE.with(|s| {
        for h in s.borrow().handles.values() {
            let mut kind = 0u8;
            if !h.writes.is_empty() || h.connecting {
                kind |= WRITE;
            }
            if h.reading || (h.listener && h.accepting) {
                kind |= READ;
            }
            if kind != 0 {
                fds.push(h.fd);
                kinds.push(kind);
            }
        }
    });
    crate::module_hooks::dgram_interest(&mut fds, &mut kinds);
    #[cfg(all(target_os = "wasi", target_env = "p1"))]
    if let Some(signal) = p1::signal_fd() {
        fds.push(signal);
        kinds.push(READ);
    }
    if stdin {
        fds.push(STDIN_FD);
        kinds.push(READ);
    }
    let mut ready = vec![0u8; fds.len()];
    let timeout = budget.as_nanos().min(u64::MAX as u128) as u64;
    let result = unsafe {
        perry_wasi_poll(
            fds.as_ptr(),
            kinds.as_ptr(),
            fds.len() as u32,
            timeout,
            ready.as_mut_ptr(),
        )
    };
    if result > 0 && stdin && ready[fds.len() - 1] != 0 {
        crate::os::wasi_stdin_ready();
    }
    // A failed poll slept nothing; let the caller's timed sleep bound the wait.
    result >= 0
}

struct Write {
    bytes: Vec<u8>,
    offset: usize,
    user: u64,
}
struct Handle {
    owner: Option<transport::Pin>,
    fd: i32,
    subsystem: u8,
    listener: bool,
    accepting: bool,
    connecting: bool,
    connected_event: bool,
    reading: bool,
    /// `read_once`: stop after one buffer until the caller rearms.
    read_once: bool,
    nodelay: bool,
    /// What `server.address()` reports when the host cannot be asked: preview 1
    /// has no `getsockname`, so this is the address the caller requested.
    #[cfg(all(target_os = "wasi", target_env = "p1"))]
    bound: Option<SocketAddr>,
    referenced: bool,
    writes: VecDeque<Write>,
    shutdown: Option<u64>,
    write_closed: bool,
    /// Addresses a multi-address connect has not tried yet.
    remaining: VecDeque<SocketAddr>,
    /// The attempt in flight; `Some` only for a multi-address connect, whose
    /// attempts are reported as `NET_ATTEMPT`.
    attempt: Option<SocketAddr>,
    /// The attempt's start is not reported yet.
    announce: bool,
    attempt_timeout: Option<Duration>,
    attempt_deadline: Option<Instant>,
    last_error: Option<NodeError>,
}
impl Handle {
    fn new(fd: i32, subsystem: u8) -> Self {
        Self {
            fd,
            owner: None,
            subsystem,
            listener: false,
            accepting: false,
            connecting: false,
            connected_event: false,
            reading: false,
            read_once: false,
            nodelay: false,
            #[cfg(all(target_os = "wasi", target_env = "p1"))]
            bound: None,
            referenced: true,
            writes: VecDeque::new(),
            shutdown: None,
            write_closed: false,
            remaining: VecDeque::new(),
            attempt: None,
            announce: false,
            attempt_timeout: None,
            attempt_deadline: None,
            last_error: None,
        }
    }
    fn queued(&self) -> usize {
        self.writes.iter().map(|w| w.bytes.len() - w.offset).sum()
    }

    fn holds_loop(&self) -> bool {
        // ID-based callers manage their own references, including between one-shot reads.
        if self.owner.is_none() {
            return self.referenced;
        }
        // Like the native transport, unref() releases the read or listener, but
        // each request holds the loop. connected_event covers a pending connect too.
        self.connected_event
            || !self.writes.is_empty()
            || self.shutdown.is_some()
            || (self.referenced && (self.reading || self.listener))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe {
                perry_wasi_socket_close(self.fd);
            }
        }
    }
}
struct Timer {
    owner: Option<transport::Pin>,
    subsystem: u8,
    deadline: Option<Instant>,
}
enum Event {
    Completion(u8, NetCompletion, Vec<u8>, Option<transport::Pin>),
    Accepted(u8, i64, Handle, Option<transport::Pin>),
}
/// A `Closed` owed to the close-callbacks phase.
struct Closing {
    subsystem: u8,
    id: i64,
    owner: Option<transport::Pin>,
}
#[derive(Default)]
struct State {
    handles: HashMap<i64, Handle>,
    timers: HashMap<i64, Timer>,
    events: VecDeque<Event>,
    /// Closes in call order, delivered by [`close_phase`].
    closing: Vec<Closing>,
    /// Check phases begun.
    phase: u64,
    /// `NET_TIMER`s owed to a sink: the phase each waits for, subsystem and id.
    wakes: Vec<(u64, u8, i64)>,
}
crate::perry_thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); }

fn would_block(result: i32) -> bool {
    result == -libc::EAGAIN || result == -libc::EWOULDBLOCK || result == -libc::EINTR
}
fn valid_registration(
    state: &State,
    id: i64,
    subsystem: u8,
    syscall: &'static str,
) -> NetResult<()> {
    if id <= 0
        || state.handles.contains_key(&id)
        || state.timers.contains_key(&id)
        || !sink_installed(subsystem)
    {
        return Err(errors::invalid_input(syscall));
    }
    Ok(())
}
fn initialize() {
    crate::stdlib_pump::js_register_aux_pump(pump);
    crate::stdlib_pump::js_register_aux_has_active(has_active);
}
/// Put the pump on the event loop without opening a socket: a guest that only
/// reads stdin (or, on preview 1, waits for a host signal) still needs the
/// ordinary pump to watch those descriptors when its loop never parks.
pub(crate) fn register_pump() {
    initialize();
}
pub fn available() -> bool {
    initialize();
    true
}

pub fn tcp_listen(
    id: i64,
    subsystem: u8,
    addr: SocketAddr,
    backlog: u32,
    options: impl Into<abi::BindOptions>,
    nodelay: bool,
) -> NetResult<SocketAddr> {
    // An IPv6 socket of WASI takes no IPv4 client in any case.
    let reuse_port = options.into().reuse_port;
    initialize();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        valid_registration(&state, id, subsystem, "listen")?;
        let host = CString::new(addr.ip().to_string()).unwrap();
        let mut pending = 0;
        let fd = unsafe {
            perry_wasi_tcp_open(
                host.as_ptr(),
                addr.port(),
                1,
                backlog.min(i32::MAX as u32) as i32,
                reuse_port as i32,
                nodelay as i32,
                &mut pending,
            )
        };
        if fd < 0 {
            return Err(errors::from_os(-fd, "listen"));
        }
        let mut handle = Handle::new(fd, subsystem);
        handle.listener = true;
        handle.nodelay = nodelay;
        #[cfg(all(target_os = "wasi", target_env = "p1"))]
        {
            handle.bound = Some(addr);
        }
        state.handles.insert(id, handle);
        Ok(())
    })?;
    // The bound address, which `listen(0)` callers report as `server.address()`.
    Ok(local_addr(id).unwrap_or(addr))
}
pub fn tcp_connect_host(
    id: i64,
    subsystem: u8,
    host: &str,
    port: u16,
    nodelay: bool,
) -> NetResult<()> {
    initialize();
    let host = CString::new(host).map_err(|_| errors::invalid_input("connect"))?;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        valid_registration(&state, id, subsystem, "connect")?;
        let mut pending = 0;
        let fd = unsafe {
            perry_wasi_tcp_open(host.as_ptr(), port, 0, 0, 0, nodelay as i32, &mut pending)
        };
        if fd < 0 {
            return Err(errors::from_os(-fd, "connect"));
        }
        let mut handle = Handle::new(fd, subsystem);
        handle.connecting = pending != 0;
        handle.connected_event = true;
        state.handles.insert(id, handle);
        Ok(())
    })
}
/// Open a nonblocking connect to the next address that accepts one, recording
/// the errors of those that refuse at once. Returns whether the connect is
/// still pending.
fn open_next(h: &mut Handle, first: bool) -> Result<bool, NodeError> {
    let mut failure = errors::invalid_input("connect");
    while let Some(addr) = h.remaining.pop_front() {
        let host = CString::new(addr.ip().to_string()).unwrap();
        let mut pending = 0;
        let fd = unsafe {
            perry_wasi_tcp_open(
                host.as_ptr(),
                addr.port(),
                0,
                0,
                0,
                h.nodelay as i32,
                &mut pending,
            )
        };
        if fd < 0 {
            failure = errors::from_os(-fd, "connect");
            continue;
        }
        if !first {
            unsafe { perry_wasi_socket_close(h.fd) };
        }
        h.fd = fd;
        h.attempt = Some(addr);
        h.announce = true;
        h.attempt_deadline = h
            .attempt_timeout
            .filter(|_| !h.remaining.is_empty())
            .map(|t| Instant::now() + t);
        return Ok(pending != 0);
    }
    Err(failure)
}
/// Connect to addresses the caller resolved, in order. WASI has no connect
/// race: each attempt runs alone, and with `attempt_timeout` and more than one
/// address a pending attempt that outlives it gives way to the next (the last
/// attempt is bounded only by the host).
pub fn tcp_connect_addrs(
    id: i64,
    subsystem: u8,
    addrs: Vec<SocketAddr>,
    nodelay: bool,
    attempt_timeout: Option<Duration>,
) -> NetResult<()> {
    initialize();
    if addrs.is_empty() {
        return Err(errors::invalid_input("connect"));
    }
    let multi = addrs.len() > 1;
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        valid_registration(&state, id, subsystem, "connect")?;
        // A placeholder descriptor is never closed: `open_next` installs the
        // first real one, and the handle is only inserted on success.
        let mut handle = Handle::new(-1, subsystem);
        handle.nodelay = nodelay;
        handle.remaining = addrs.into();
        handle.attempt_timeout = attempt_timeout.filter(|_| multi);
        handle.connected_event = true;
        handle.connecting = open_next(&mut handle, true)?;
        if !multi {
            handle.attempt = None;
            handle.announce = false;
        }
        state.handles.insert(id, handle);
        Ok(())
    })
}
pub fn pipe_listen(_: i64, _: u8, _: &Path, _: u32) -> NetResult<()> {
    Err(errors::unsupported("listen"))
}
pub fn pipe_connect(_: i64, _: u8, _: &Path) -> NetResult<()> {
    Err(errors::unsupported("connect"))
}
pub fn adopt_fd(id: i64, subsystem: u8, fd: i32) -> NetResult<()> {
    initialize();
    // Ownership is consumed even on registration failure.
    let handle = Handle::new(fd, subsystem);
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        valid_registration(&state, id, subsystem, "adopt")?;
        let result = unsafe { perry_wasi_socket_nonblock(fd) };
        if result < 0 {
            return Err(errors::from_os(-result, "adopt"));
        }
        state.handles.insert(id, handle);
        Ok(())
    })
}
fn with_handle<T>(
    id: i64,
    syscall: &'static str,
    f: impl FnOnce(&mut Handle) -> NetResult<T>,
) -> NetResult<T> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        f(state
            .handles
            .get_mut(&id)
            .ok_or_else(|| errors::from_os(libc::EBADF, syscall))?)
    })
}
pub fn accept_start(id: i64) -> NetResult<()> {
    with_handle(id, "accept", |h| {
        if !h.listener {
            return Err(errors::invalid_input("accept"));
        }
        h.accepting = true;
        Ok(())
    })
}
pub fn read_start(id: i64) -> NetResult<()> {
    with_handle(id, "read", |h| {
        h.reading = true;
        h.read_once = false;
        Ok(())
    })
}
/// libuv's `readStop`: no read is delivered until `read_start`. Fails when no
/// read is running (an EOF or error already ended it).
pub fn read_stop(id: i64) -> NetResult<()> {
    with_handle(id, "read", |h| {
        if !h.reading {
            return Err(errors::from_os(libc::ENOENT, "read"));
        }
        h.reading = false;
        h.read_once = false;
        Ok(())
    })
}

/// Read one buffer; the caller rearms after consuming it, so downstream
/// backpressure leaves the socket unread without closing it.
pub fn read_once(id: i64) -> NetResult<()> {
    with_handle(id, "read", |h| {
        h.reading = true;
        h.read_once = true;
        Ok(())
    })
}
pub fn write(id: i64, bytes: Vec<u8>, user: u64) -> NetResult<usize> {
    with_handle(id, "write", |h| {
        if h.listener || h.write_closed {
            return Err(errors::from_os(libc::EPIPE, "write"));
        }
        h.writes.push_back(Write {
            bytes,
            offset: 0,
            user,
        });
        Ok(h.queued())
    })
}
pub fn shutdown(id: i64, user: u64) -> NetResult<()> {
    with_handle(id, "shutdown", |h| {
        if h.listener {
            return Err(errors::invalid_input("shutdown"));
        }
        if h.write_closed {
            return Err(errors::from_os(libc::EPIPE, "shutdown"));
        }
        h.write_closed = true;
        h.shutdown = Some(user);
        Ok(())
    })
}
pub fn close(id: i64) -> NetResult<()> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if let Some(h) = state.handles.remove(&id) {
            state.closing.push(Closing {
                subsystem: h.subsystem,
                id,
                owner: h.owner.clone(),
            });
        }
        state.timers.remove(&id);
        Ok(())
    })
}
/// Node's close-callbacks phase, which follows the check phase: a socket's
/// `'close'` comes from its handle's close callback, so it runs after the poll
/// phase of the iteration that closed it. libuv runs the phase newest close
/// first and drains ticks and microtasks after each callback. A close the phase
/// itself starts waits for the next one.
pub(crate) fn close_phase() {
    let mut closing = STATE.with(|s| std::mem::take(&mut s.borrow_mut().closing));
    while let Some(c) = closing.pop() {
        transport::emit(c.subsystem, NetCompletion::closed(c.id), c.owner.as_ref());
        crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
    }
}
/// How many check phases have begun, as the native transport counts them.
pub fn check_phases() -> u64 {
    STATE.with(|s| s.borrow().phase)
}
pub(crate) fn check_phase_begin() {
    STATE.with(|s| s.borrow_mut().phase += 1);
}
/// Deliver a `NET_TIMER` for `id` once `phase` check phases have begun. The
/// [`pump`] delivers it behind what it reads in that turn, so an EOF that has
/// arrived reaches the sink first.
pub fn wake_at_phase(id: i64, subsystem: u8, phase: u64) {
    initialize();
    STATE.with(|s| s.borrow_mut().wakes.push((phase, subsystem, id)));
}
/// Whether the peer sent something unread: this transport cannot ask.
pub fn has_unread(_id: i64) -> bool {
    false
}
pub fn set_ref(id: i64, referenced: bool) -> NetResult<()> {
    with_handle(id, "ref", |h| {
        h.referenced = referenced;
        Ok(())
    })
}
pub fn queued_bytes(id: i64) -> usize {
    STATE.with(|s| s.borrow().handles.get(&id).map_or(0, Handle::queued))
}
pub fn is_live(id: i64) -> bool {
    STATE.with(|s| s.borrow().handles.contains_key(&id))
}
pub fn live_handles() -> usize {
    STATE.with(|s| s.borrow().handles.len())
}
pub fn transfer(id: i64, subsystem: u8) -> NetResult<()> {
    if !sink_installed(subsystem) {
        return Err(errors::invalid_input("transfer"));
    }
    with_handle(id, "transfer", |h| {
        h.subsystem = subsystem;
        Ok(())
    })
}
pub fn timer_arm(id: i64, subsystem: u8, delay_ms: u64) -> NetResult<()> {
    initialize();
    if !sink_installed(subsystem) {
        return Err(errors::invalid_input("timer"));
    }
    let deadline = Instant::now()
        .checked_add(Duration::from_millis(delay_ms))
        .ok_or_else(|| errors::invalid_input("timer"))?;
    STATE.with(|s| {
        s.borrow_mut().timers.insert(
            id,
            Timer {
                owner: None,
                subsystem,
                deadline: Some(deadline),
            },
        )
    });
    Ok(())
}
pub fn timer_cancel(id: i64) -> NetResult<()> {
    STATE.with(|s| s.borrow_mut().timers.remove(&id));
    Ok(())
}
pub fn timer_park(id: i64) -> NetResult<()> {
    STATE.with(|s| {
        if let Some(t) = s.borrow_mut().timers.get_mut(&id) {
            t.deadline = None;
        }
    });
    Ok(())
}
fn address(id: i64, peer: bool) -> Option<SocketAddr> {
    STATE.with(|s| handle_address(s.borrow().handles.get(&id)?, peer))
}
fn handle_address(h: &Handle, peer: bool) -> Option<SocketAddr> {
    let mut text = [0i8; 64];
    let mut port = 0;
    let result = unsafe {
        perry_wasi_socket_address(
            h.fd,
            peer as i32,
            text.as_mut_ptr(),
            text.len() as u32,
            &mut port,
        )
    };
    if result < 0 {
        #[cfg(all(target_os = "wasi", target_env = "p1"))]
        return if peer { None } else { h.bound };
        #[cfg(not(all(target_os = "wasi", target_env = "p1")))]
        return None;
    }
    let ip = unsafe { CStr::from_ptr(text.as_ptr()) }
        .to_str()
        .ok()?
        .parse()
        .ok()?;
    Some(SocketAddr::new(ip, port))
}
pub fn local_addr(id: i64) -> Option<SocketAddr> {
    address(id, false)
}
pub fn peer_addr(id: i64) -> Option<SocketAddr> {
    address(id, true)
}

extern "C" fn has_active() -> i32 {
    STATE.with(|s| {
        let s = s.borrow();
        i32::from(
            !s.events.is_empty()
                || !s.closing.is_empty()
                || !s.wakes.is_empty()
                || s.handles.values().any(Handle::holds_loop),
        )
    })
}
/// The bound this transport puts on the event-loop park. The park (`park`)
/// wakes on socket readiness itself, so sockets add no polling interval: only
/// work the pump owes right now or a timer deadline bound it.
pub(crate) fn next_wake_ms() -> f64 {
    STATE.with(|s| {
        let s = s.borrow();
        // A wake waits for a check phase, which only a loop that turns reaches.
        if !s.events.is_empty() || !s.closing.is_empty() || !s.wakes.is_empty() {
            return 0.0;
        }
        // A connect still pending (`connecting`) is not work: its descriptor
        // is in the park's write subscriptions and the host wakes the loop.
        if s.handles.values().any(|h| {
            !h.connecting && (h.connected_event || (h.shutdown.is_some() && h.writes.is_empty()))
        }) {
            return 0.0;
        }
        let mut next = f64::INFINITY;
        let now = Instant::now();
        for deadline in s.handles.values().filter_map(|h| h.attempt_deadline) {
            next = next.min(deadline.saturating_duration_since(now).as_secs_f64() * 1000.0);
        }
        for timer in s.timers.values() {
            if let Some(d) = timer.deadline {
                next = next.min(d.saturating_duration_since(now).as_secs_f64() * 1000.0);
            }
        }
        if next.is_finite() { next } else { -1.0 }
    })
}
fn completion(
    events: &mut VecDeque<Event>,
    subsystem: u8,
    owner: Option<&transport::Pin>,
    c: NetCompletion,
) {
    events.push_back(Event::Completion(subsystem, c, Vec::new(), owner.cloned()));
}

/// Report an attempt of a multi-address connect. The address text lives in
/// the event's byte buffer, which stays alive through the sink call.
fn attempt_event(
    events: &mut VecDeque<Event>,
    id: i64,
    h: &Handle,
    kind: u64,
    err: Option<NodeError>,
) {
    let Some(addr) = h.attempt else {
        return;
    };
    let ip = addr.ip().to_string();
    let c = NetCompletion::attempt(id, kind, &ip, addr.port(), err);
    events.push_back(Event::Completion(
        h.subsystem,
        c,
        ip.into_bytes(),
        h.owner.clone(),
    ));
}
/// Start the next address after an attempt failed or timed out. False when
/// none is left, with the last error kept in `last_error`.
fn advance_attempt(h: &mut Handle) -> bool {
    match open_next(h, false) {
        Ok(pending) => {
            h.connecting = pending;
            h.connected_event = true;
            true
        }
        Err(err) => {
            h.last_error = Some(err);
            false
        }
    }
}

extern "C" fn pump() -> i32 {
    #[cfg(all(target_os = "wasi", target_env = "p1"))]
    drain_signals();
    // A phase wake keeps the loop from parking. Preview 2's asynchronous
    // input stream needs a poll with a live deadline to observe peer EOF
    // before the wake releases a request onto the idle connection.
    let due = STATE.with(|s| {
        let s = s.borrow();
        s.wakes.iter().any(|&(at, _, _)| at <= s.phase)
    });
    if cfg!(target_env = "p2") && due {
        park(Duration::from_millis(1));
    } else {
        poll_stdin();
    }
    let mut events = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let State {
            handles,
            timers,
            events,
            phase,
            wakes,
            ..
        } = &mut *s;
        for (&id, h) in handles.iter_mut() {
            if h.announce {
                h.announce = false;
                attempt_event(events, id, h, sink::NET_ATTEMPT_START, None);
            }
            if h.connecting {
                let ready = unsafe { perry_wasi_socket_connect_ready(h.fd) };
                let timed_out =
                    ready == 0 && h.attempt_deadline.is_some_and(|d| d <= Instant::now());
                if ready == 0 && !timed_out {
                    continue;
                }
                h.connecting = false;
                if timed_out || ready < 0 {
                    let err = if timed_out {
                        errors::from_os(libc::ETIMEDOUT, "connect")
                    } else {
                        errors::from_os(-ready, "connect")
                    };
                    if h.attempt.is_some() {
                        let kind = if timed_out {
                            sink::NET_ATTEMPT_TIMEOUT
                        } else {
                            sink::NET_ATTEMPT_FAILED
                        };
                        attempt_event(events, id, h, kind, (!timed_out).then_some(err));
                        h.last_error = Some(err);
                        if advance_attempt(h) {
                            continue;
                        }
                        let err = h.last_error.take().unwrap_or(err);
                        h.attempt = None;
                        h.attempt_deadline = None;
                        h.connected_event = false;
                        completion(
                            events,
                            h.subsystem,
                            h.owner.as_ref(),
                            NetCompletion::error(id, 0, h.queued(), err, true),
                        );
                        continue;
                    }
                    h.connected_event = false;
                    completion(
                        events,
                        h.subsystem,
                        h.owner.as_ref(),
                        NetCompletion::error(id, 0, h.queued(), err, true),
                    );
                    continue;
                }
            }
            if h.connected_event {
                h.connected_event = false;
                h.attempt = None;
                h.attempt_deadline = None;
                h.remaining.clear();
                completion(
                    events,
                    h.subsystem,
                    h.owner.as_ref(),
                    NetCompletion::connect(id),
                );
            }
            if h.accepting {
                for _ in 0..32 {
                    let fd = unsafe { perry_wasi_socket_accept(h.fd, h.nodelay as i32) };
                    if would_block(fd) {
                        break;
                    }
                    if fd < 0 {
                        completion(
                            events,
                            h.subsystem,
                            h.owner.as_ref(),
                            NetCompletion::error(id, 0, 0, errors::from_os(-fd, "accept"), false),
                        );
                        break;
                    }
                    events.push_back(Event::Accepted(
                        h.subsystem,
                        id,
                        Handle::new(fd, h.subsystem),
                        h.owner.clone(),
                    ));
                }
            }
            while let Some(w) = h.writes.front_mut() {
                if w.offset != w.bytes.len() {
                    let remaining = &w.bytes[w.offset..];
                    let n = unsafe {
                        perry_wasi_socket_write(
                            h.fd,
                            remaining.as_ptr(),
                            remaining.len().min(i32::MAX as usize) as u32,
                        )
                    };
                    if would_block(n) || n == 0 {
                        break;
                    }
                    if n < 0 {
                        let user = w.user;
                        h.writes.pop_front();
                        completion(
                            events,
                            h.subsystem,
                            h.owner.as_ref(),
                            NetCompletion::error(
                                id,
                                user,
                                h.queued(),
                                errors::from_os(-n, "write"),
                                true,
                            ),
                        );
                        break;
                    }
                    w.offset += n as usize;
                    if w.offset != w.bytes.len() {
                        break;
                    }
                }
                let w = h.writes.pop_front().unwrap();
                completion(
                    events,
                    h.subsystem,
                    h.owner.as_ref(),
                    NetCompletion::wrote(id, w.user, w.bytes.len(), h.queued()),
                );
            }
            if h.writes.is_empty()
                && let Some(user) = h.shutdown.take()
            {
                let result = unsafe { perry_wasi_socket_shutdown(h.fd) };
                completion(
                    events,
                    h.subsystem,
                    h.owner.as_ref(),
                    if result < 0 {
                        NetCompletion::error(
                            id,
                            user,
                            0,
                            errors::from_os(-result, "shutdown"),
                            true,
                        )
                    } else {
                        NetCompletion::shutdown(id, user)
                    },
                );
            }
            if h.reading {
                for _ in 0..32 {
                    let mut bytes = vec![0u8; 16 * 1024];
                    let n = unsafe {
                        perry_wasi_socket_read(h.fd, bytes.as_mut_ptr(), bytes.len() as u32)
                    };
                    if would_block(n) {
                        break;
                    }
                    if n <= 0 {
                        h.reading = false;
                        completion(
                            events,
                            h.subsystem,
                            h.owner.as_ref(),
                            if n == 0 {
                                NetCompletion::eof(id)
                            } else {
                                NetCompletion::error(
                                    id,
                                    0,
                                    h.queued(),
                                    errors::from_os(-n, "read"),
                                    true,
                                )
                            },
                        );
                        break;
                    }
                    bytes.truncate(n as usize);
                    events.push_back(Event::Completion(
                        h.subsystem,
                        NetCompletion::data(id, &bytes),
                        bytes,
                        h.owner.clone(),
                    ));
                    if h.read_once {
                        h.reading = false;
                        break;
                    }
                }
            }
        }
        let now = Instant::now();
        timers.retain(|&id, t| {
            if t.deadline.is_some_and(|d| d <= now) {
                completion(
                    events,
                    t.subsystem,
                    t.owner.as_ref(),
                    NetCompletion::timer(id),
                );
                false
            } else {
                true
            }
        });
        wakes.retain(|&(at, subsystem, id)| {
            let waits = at > *phase;
            if !waits {
                completion(events, subsystem, None, NetCompletion::timer(id));
            }
            waits
        });
        std::mem::take(events)
    });
    let count = events.len().min(i32::MAX as usize) as i32;
    while let Some(event) = events.pop_front() {
        match event {
            Event::Completion(subsystem, c, bytes, owner) => {
                if c.kind == sink::NET_CLOSED || c.kind == sink::NET_TIMER || is_live(c.id) {
                    transport::emit(subsystem, c, owner.as_ref());
                }
                drop(bytes); // The read payload stays alive through the sink call.
            }
            Event::Accepted(subsystem, server, handle, owner) => {
                if !is_live(server) {
                    continue;
                }
                if let Some(owner) = owner.as_ref() {
                    transport::accepted(subsystem, server, handle, owner);
                    continue;
                }
                let Some(id) = sink::allocate_id(subsystem) else {
                    continue;
                };
                STATE.with(|s| s.borrow_mut().handles.insert(id, handle));
                sink::emit(subsystem, NetCompletion::accept(server, id, peer_addr(id)));
            }
        }
    }
    // What the sinks just received (a request, a read) is consumed by the next
    // turn's pumps. Nothing else tells the loop it owes that turn, so without
    // this the guest would park on its idle cap with the work queued.
    if count > 0 {
        crate::event_pump::js_notify_main_thread();
    }
    count
}
