//! Owner-link adapter for the WASI socket driver. Incarnations are fresh
//! driver ids, never OS descriptors (which can be reused after close).
use super::*;
use crate::native_payload::{self as np, OwnerLink};
use std::cell::Cell;
use std::ffi::c_void;

pub const TRANSPORT_CORE_WORDS: usize = 39;
#[repr(C, align(8))]
pub struct TransportCore {
    id: Option<i64>,
    timer: Option<i64>,
    route: u8,
    referenced: bool,
    /// A multi-address connect still choosing its address.
    plan: Option<Box<ConnectPlan>>,
}
/// The addresses a connect tries in order. With `attempt_timeout`, an attempt
/// still pending when it expires gives way to the next address, and every
/// attempt is reported to the binding (`NET_ATTEMPT`).
struct ConnectPlan {
    nodelay: bool,
    /// Addresses not yet attempted.
    remaining: VecDeque<SocketAddr>,
    attempt_timeout: Option<Duration>,
    /// The pending attempt's address.
    attempt: Option<SocketAddr>,
    /// The pending attempt's timer.
    timer: Option<i64>,
    /// The most recent failure, reported if the list runs out.
    last_error: Option<NodeError>,
    /// Queued before any attempt succeeded, while none is installed.
    backlog: Backlog,
    /// Names the plan across sink calls that may replace it.
    incarnation: i64,
}
const _: () = assert!(std::mem::size_of::<TransportCore>() <= TRANSPORT_CORE_WORDS * 8);
/// A family payload that owns a transport: the core first, so the runtime
/// reads it at offset 0 of the payload a link names.
#[repr(C)]
pub struct TransportPayload<E> {
    pub core: TransportCore,
    pub ext: E,
}

pub const HANDLE_SNAPSHOT_WORDS: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HandleSnapshot(i64);
const _: () = assert!(std::mem::size_of::<HandleSnapshot>() <= HANDLE_SNAPSHOT_WORDS * 8);

crate::perry_thread_local! { static NEXT_ID: Cell<i64> = const { Cell::new(1 << 48) }; }
fn next_id() -> i64 {
    NEXT_ID.with(|id| {
        let next = id.get();
        id.set(next.checked_add(1).expect("WASI socket ids exhausted"));
        next
    })
}

/// Pins the owner's stable cell until the driver resource or queued event is
/// retired. It does not hold a pointer into Perry's moving heap.
pub(super) struct Pin(pub OwnerLink);
impl Pin {
    unsafe fn new(link: OwnerLink) -> Self {
        np::link_ref(link);
        Self(link)
    }
}
impl Clone for Pin {
    fn clone(&self) -> Self {
        unsafe { Self::new(self.0) }
    }
}
impl Drop for Pin {
    fn drop(&mut self) {
        unsafe { np::link_unref(self.0) };
    }
}
pub(super) fn bad(syscall: &'static str) -> NodeError {
    errors::invalid_input(syscall)
}
unsafe fn bind<'a>(
    core: *mut TransportCore,
    link: OwnerLink,
    syscall: &'static str,
) -> NetResult<&'a mut TransportCore> {
    if core.is_null() || link.0 == 0 || np::link_open_payload(link) != core.cast::<c_void>() {
        return Err(bad(syscall));
    }
    let core = &mut *core;
    if !sink::is_link_route(core.route) {
        return Err(bad(syscall));
    }
    Ok(core)
}
unsafe fn current<'a>(link: OwnerLink) -> Option<&'a mut TransportCore> {
    np::link_open_payload(link).cast::<TransportCore>().as_mut()
}
fn idle(core: &TransportCore, syscall: &'static str) -> NetResult<()> {
    if core.id.is_some() || core.plan.is_some() {
        Err(bad(syscall))
    } else {
        Ok(())
    }
}
unsafe fn attach(core: &mut TransportCore, link: OwnerLink, id: i64) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let handle = state.handles.get_mut(&id).expect("installed WASI handle");
        handle.owner = Some(Pin::new(link));
        handle.referenced = core.referenced;
    });
    core.id = Some(id);
}
pub(super) unsafe fn core_init(core: *mut TransportCore, route: u8) {
    // GC_STORE_AUDIT(POINTER_FREE): TransportCore initializer writes id=None,timer=None,route u8,referenced bool,plan=None; no owner link or pointer is installed.
    core.write(TransportCore {
        id: None,
        timer: None,
        route,
        referenced: true,
        plan: None,
    });
}
pub(super) unsafe fn core_drop(core: *mut TransportCore) {
    std::ptr::drop_in_place(core);
}

pub unsafe fn tcp_listen(
    core: *mut TransportCore,
    link: OwnerLink,
    addr: SocketAddr,
    backlog: u32,
    reuse_port: bool,
    nodelay: bool,
) -> NetResult<SocketAddr> {
    let core = bind(core, link, "listen")?;
    idle(core, "listen")?;
    let id = next_id();
    let local = super::tcp_listen(id, core.route, addr, backlog, reuse_port, nodelay)?;
    attach(core, link, id);
    Ok(local)
}
pub unsafe fn tcp_connect(
    core: *mut TransportCore,
    link: OwnerLink,
    host: &str,
    port: u16,
    nodelay: bool,
) -> NetResult<()> {
    let core = bind(core, link, "connect")?;
    idle(core, "connect")?;
    let id = next_id();
    super::tcp_connect_host(id, core.route, host, port, nodelay)?;
    attach(core, link, id);
    Ok(())
}
/// Connect to addresses the caller resolved, tried in order until one
/// connects. With `attempt_timeout` and more than one address, an attempt still
/// pending when it expires gives way to the next, and each attempt is reported
/// as `NET_ATTEMPT`.
///
/// # Safety
/// `core` points at a live `TransportCore`; `bind` refuses one that `link` does not open.
pub unsafe fn tcp_connect_addrs(
    core: *mut TransportCore,
    link: OwnerLink,
    addrs: Vec<SocketAddr>,
    nodelay: bool,
    attempt_timeout: Option<Duration>,
) -> NetResult<()> {
    let core = bind(core, link, "connect")?;
    idle(core, "connect")?;
    match addrs[..] {
        [] => Err(bad("connect")),
        [addr] => connect_addr(core, link, addr, nodelay),
        _ => {
            core.plan = Some(Box::new(ConnectPlan {
                nodelay,
                remaining: addrs.into(),
                attempt_timeout,
                attempt: None,
                timer: None,
                last_error: None,
                backlog: Backlog::default(),
                incarnation: next_id(),
            }));
            attempt_next_address(link);
            Ok(())
        }
    }
}
/// One connect attempt: a fresh handle, installed.
unsafe fn connect_addr(
    core: &mut TransportCore,
    link: OwnerLink,
    addr: SocketAddr,
    nodelay: bool,
) -> NetResult<()> {
    let id = next_id();
    super::tcp_connect_addr(id, core.route, addr, nodelay)?;
    attach(core, link, id);
    Ok(())
}
/// Report a multi-address plan's attempt to the binding. The sink may run JS
/// that closes or reconnects the socket, so callers re-read the core after.
fn emit_attempt(route: u8, link: OwnerLink, kind: u64, addr: SocketAddr, err: Option<NodeError>) {
    let ip = addr.ip().to_string();
    sink::emit(
        route,
        NetCompletion::attempt(link.0 as i64, kind, &ip, addr.port(), err).linked(),
    );
}
/// Whether `link` still runs the plan `incarnation` names.
unsafe fn plan_is(link: OwnerLink, incarnation: i64) -> bool {
    current(link)
        .and_then(|core| core.plan.as_deref())
        .is_some_and(|plan| plan.incarnation == incarnation)
}
/// Start the timer of the attempt just submitted when addresses remain. Node's
/// keeps the loop alive, even for an unref'd socket.
unsafe fn arm_attempt_timer(core: &mut TransportCore, link: OwnerLink) {
    let route = core.route;
    let Some(plan) = core.plan.as_deref_mut() else {
        return;
    };
    let Some(timeout) = plan.attempt_timeout.filter(|_| !plan.remaining.is_empty()) else {
        return;
    };
    let id = next_id();
    let delay = timeout.as_millis().min(u64::MAX as u128) as u64;
    if super::timer_arm(id, route, delay).is_err() {
        return;
    }
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let timer = state.timers.get_mut(&id).expect("armed WASI timer");
        timer.owner = Some(Pin::new(link));
        timer.referenced = true;
    });
    plan.timer = Some(id);
}
fn disarm_attempt_timer(plan: &mut ConnectPlan) {
    if let Some(timer) = plan.timer.take() {
        let _ = super::timer_cancel(timer);
    }
}
/// Detach the pending attempt before it is reported failed or timed out, as
/// Node's `internalConnectMultiple` replaces the handle. Its own late
/// completions no longer name a live handle.
fn abandon_attempt(core: &mut TransportCore) {
    if let (Some(id), Some(plan)) = (core.id.take(), core.plan.as_deref_mut()) {
        plan.backlog = super::abandon(id);
    }
}
/// Start the plan's next address, or report its final failure.
unsafe fn attempt_next_address(link: OwnerLink) {
    loop {
        let Some(core) = current(link) else {
            return;
        };
        let route = core.route;
        let Some(plan) = core.plan.as_deref_mut() else {
            return;
        };
        let incarnation = plan.incarnation;
        let multi = plan.attempt_timeout.is_some();
        let (nodelay, last_error) = (plan.nodelay, plan.last_error);
        let Some(addr) = plan.remaining.pop_front() else {
            core.plan = None;
            let err = last_error.unwrap_or_else(|| errors::from_os(libc::ECONNREFUSED, "connect"));
            sink::emit(
                route,
                NetCompletion::error(link.0 as i64, 0, 0, err, true).linked(),
            );
            return;
        };
        // A later attempt gets a fresh handle, which an earlier `unref()` did
        // not reach (Node's `kReinitializeHandle`).
        let reinitialize = multi && plan.attempt.is_some();
        plan.attempt = Some(addr);
        if multi {
            emit_attempt(route, link, sink::NET_ATTEMPT_START, addr, None);
            if !plan_is(link, incarnation) {
                return;
            }
        }
        let Some(core) = current(link) else {
            return;
        };
        if reinitialize {
            core.referenced = true;
        }
        let submitted = connect_addr(core, link, addr, nodelay);
        let (Some(plan), id) = (core.plan.as_deref_mut(), core.id) else {
            return;
        };
        match (submitted, id) {
            (Ok(()), Some(id)) => {
                let _ = super::resume(id, std::mem::take(&mut plan.backlog));
                arm_attempt_timer(core, link);
                return;
            }
            (Ok(()), None) => return,
            // Submission itself failed: record it and try the next one.
            (Err(err), _) => {
                plan.last_error = Some(err);
                if multi {
                    emit_attempt(route, link, sink::NET_ATTEMPT_FAILED, addr, Some(err));
                    if !plan_is(link, incarnation) {
                        return;
                    }
                }
            }
        }
    }
}
unsafe fn attempt_timed_out(core: &mut TransportCore, link: OwnerLink) {
    abandon_attempt(core);
    let route = core.route;
    let Some(plan) = core.plan.as_deref_mut() else {
        return;
    };
    plan.timer = None;
    plan.last_error = Some(errors::from_os(libc::ETIMEDOUT, "connect"));
    let (incarnation, Some(addr)) = (plan.incarnation, plan.attempt) else {
        return;
    };
    emit_attempt(route, link, sink::NET_ATTEMPT_TIMEOUT, addr, None);
    if plan_is(link, incarnation) {
        attempt_next_address(link);
    }
}
/// A connect attempt failed: true when absorbed into a retry, false when the
/// failure is the socket's own.
unsafe fn connect_failed(core: &mut TransportCore, link: OwnerLink, err: NodeError) -> bool {
    let route = core.route;
    let Some(plan) = core.plan.as_deref_mut() else {
        return false;
    };
    disarm_attempt_timer(plan);
    plan.last_error = Some(err);
    let (incarnation, last) = (plan.incarnation, plan.remaining.is_empty());
    if let (Some(addr), true) = (plan.attempt, plan.attempt_timeout.is_some()) {
        abandon_attempt(core);
        emit_attempt(route, link, sink::NET_ATTEMPT_FAILED, addr, Some(err));
        if !plan_is(link, incarnation) {
            return true;
        }
        if last {
            if let Some(core) = current(link) {
                core.plan = None;
            }
            return false;
        }
    } else if last {
        core.plan = None;
        return false;
    } else {
        abandon_attempt(core);
    }
    attempt_next_address(link);
    true
}
/// The Node error an error completion carries; its names are static.
unsafe fn completion_error(event: &NetCompletion) -> NodeError {
    let name = |data: *const u8, len: usize| -> &'static str {
        if data.is_null() {
            return "";
        }
        std::str::from_utf8(std::slice::from_raw_parts(data, len)).unwrap_or("")
    };
    NodeError {
        code: name(event.code, event.code_len),
        errno: event.errno,
        syscall: name(event.syscall, event.syscall_len),
    }
}
pub unsafe fn pipe_listen(
    core: *mut TransportCore,
    link: OwnerLink,
    _: &Path,
    _: u32,
) -> NetResult<()> {
    bind(core, link, "listen")?;
    Err(errors::unsupported("listen"))
}
pub unsafe fn pipe_connect(core: *mut TransportCore, link: OwnerLink, _: &Path) -> NetResult<()> {
    bind(core, link, "connect")?;
    Err(errors::unsupported("connect"))
}
pub unsafe fn adopt_stream(core: *mut TransportCore, link: OwnerLink, fd: i32) -> NetResult<()> {
    // Ownership transfers on every outcome, including invalid owner/core pairs.
    let handle = Handle::new(fd, 0);
    let core = bind(core, link, "adopt")?;
    idle(core, "adopt")?;
    let id = next_id();
    std::mem::forget(handle);
    super::adopt_fd(id, core.route, fd)?;
    attach(core, link, id);
    Ok(())
}
pub unsafe fn accept_start(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let id = bind(core, link, "accept")?
        .id
        .ok_or_else(|| bad("accept"))?;
    super::accept_start(id)
}
pub unsafe fn read_start(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let id = bind(core, link, "read")?.id.ok_or_else(|| bad("read"))?;
    super::read_start(id)
}
/// Stop reading until the next `read_start`.
///
/// # Safety
/// `core` points at a live `TransportCore`; `bind` refuses one that `link` does not open.
pub unsafe fn read_stop(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let id = bind(core, link, "read")?.id.ok_or_else(|| bad("read"))?;
    super::read_stop(id)
}
pub unsafe fn write(
    core: *mut TransportCore,
    link: OwnerLink,
    bytes: Vec<u8>,
    user: u64,
) -> NetResult<usize> {
    let core = bind(core, link, "write")?;
    if let Some(id) = core.id {
        return super::write(id, bytes, user);
    }
    // Between two attempts of a plan: held for the one that succeeds.
    let backlog = &mut core
        .plan
        .as_deref_mut()
        .ok_or_else(|| bad("write"))?
        .backlog;
    if backlog.shutdown.is_some() {
        return Err(errors::from_os(libc::EPIPE, "write"));
    }
    backlog.writes.push_back(Write {
        bytes,
        offset: 0,
        user,
    });
    Ok(backlog.queued())
}
pub unsafe fn shutdown(core: *mut TransportCore, link: OwnerLink, user: u64) -> NetResult<()> {
    let core = bind(core, link, "shutdown")?;
    if let Some(id) = core.id {
        return super::shutdown(id, user);
    }
    let plan = core.plan.as_deref_mut().ok_or_else(|| bad("shutdown"))?;
    if plan.backlog.shutdown.is_some() {
        return Err(errors::from_os(libc::EPIPE, "shutdown"));
    }
    plan.backlog.shutdown = Some(user);
    Ok(())
}
pub unsafe fn close(core: *mut TransportCore, link: OwnerLink) -> NetResult<bool> {
    let core = bind(core, link, "close")?;
    if let Some(timer) = core.timer.take() {
        super::timer_cancel(timer)?;
    }
    let mut plan = core.plan.take();
    if let Some(plan) = plan.as_deref_mut() {
        disarm_attempt_timer(plan);
    }
    let Some(id) = core.id.take() else {
        if plan.is_none() {
            return Ok(false);
        }
        // Between two attempts: owed like a handle's close.
        super::closed_without_handle(next_id(), core.route, Pin::new(link));
        return Ok(true);
    };
    super::close(id)?;
    Ok(true)
}
pub unsafe fn set_ref(
    core: *mut TransportCore,
    link: OwnerLink,
    referenced: bool,
) -> NetResult<()> {
    let core = bind(core, link, "ref")?;
    core.referenced = referenced;
    if let Some(id) = core.id {
        super::set_ref(id, referenced)?;
    }
    Ok(())
}
pub unsafe fn set_route(core: *mut TransportCore, link: OwnerLink, route: u8) -> NetResult<()> {
    let core = bind(core, link, "route")?;
    if !sink::is_link_route(route) {
        return Err(bad("route"));
    }
    if let Some(id) = core.id {
        super::transfer(id, route)?;
    }
    core.route = route;
    Ok(())
}
pub unsafe fn queued_bytes(core: *mut TransportCore, link: OwnerLink) -> usize {
    let Ok(core) = bind(core, link, "write") else {
        return 0;
    };
    match (core.id, core.plan.as_deref()) {
        (Some(id), _) => super::queued_bytes(id),
        (None, Some(plan)) => plan.backlog.queued(),
        (None, None) => 0,
    }
}
pub unsafe fn retained_bytes(core: *mut TransportCore, link: OwnerLink) -> usize {
    let Ok(core) = bind(core, link, "memory") else {
        return 0;
    };
    let queued = |writes: &VecDeque<Write>| {
        writes.capacity() * std::mem::size_of::<Write>()
            + writes.iter().map(|w| w.bytes.capacity()).sum::<usize>()
    };
    let plan = core.plan.as_deref().map_or(0, |plan| {
        std::mem::size_of::<ConnectPlan>()
            + plan.remaining.capacity() * std::mem::size_of::<SocketAddr>()
            + queued(&plan.backlog.writes)
    });
    let handle = core.id.map_or(0, |id| {
        STATE.with(|state| {
            let state = state.borrow();
            state.handles.get(&id).map_or(0, |h| queued(&h.writes))
        })
    });
    plan + handle
}
pub unsafe fn local_addr(core: *mut TransportCore, link: OwnerLink) -> Option<SocketAddr> {
    bind(core, link, "address")
        .ok()?
        .id
        .and_then(super::local_addr)
}
pub unsafe fn peer_addr(core: *mut TransportCore, link: OwnerLink) -> Option<SocketAddr> {
    bind(core, link, "address")
        .ok()?
        .id
        .and_then(super::peer_addr)
}
pub unsafe fn snapshot_handle(core: *mut TransportCore, link: OwnerLink) -> Option<HandleSnapshot> {
    bind(core, link, "handle").ok()?.id.map(HandleSnapshot)
}
fn parts(id: i64) -> [u32; 4] {
    [0, 0, id as u32, (id as u64 >> 32) as u32]
}
pub unsafe fn snapshot_handle_parts(core: *mut TransportCore, link: OwnerLink) -> Option<[u32; 4]> {
    snapshot_handle(core, link).map(|s| parts(s.0))
}
pub unsafe fn handle_matches(
    core: *mut TransportCore,
    link: OwnerLink,
    snapshot: HandleSnapshot,
) -> bool {
    snapshot_handle(core, link) == Some(snapshot)
}
pub unsafe fn deadline_arm(
    core: *mut TransportCore,
    link: OwnerLink,
    delay_ms: u64,
) -> NetResult<()> {
    let core = bind(core, link, "timer")?;
    // A fresh id invalidates a timer already queued before a callback re-arms it.
    if let Some(old) = core.timer.take() {
        super::timer_cancel(old)?;
    }
    let id = next_id();
    super::timer_arm(id, core.route, delay_ms)?;
    STATE
        .with(|state| state.borrow_mut().timers.get_mut(&id).unwrap().owner = Some(Pin::new(link)));
    core.timer = Some(id);
    Ok(())
}
pub unsafe fn deadline_cancel(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let core = bind(core, link, "timer")?;
    if let Some(id) = core.timer.take() {
        super::timer_cancel(id)?;
    }
    Ok(())
}
pub unsafe fn deadline_park(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    deadline_cancel(core, link)
}
pub unsafe fn dispatch_plaintext(
    core: *mut TransportCore,
    link: OwnerLink,
    bytes: &[u8],
    eof: bool,
) -> NetResult<()> {
    let route = bind(core, link, "plaintext")?.route;
    let pin = Pin::new(link);
    let mut event = if eof {
        NetCompletion::eof(link.0 as i64)
    } else {
        NetCompletion::data(link.0 as i64, bytes)
    }
    .linked();
    event.flags |= sink::NET_FLAG_PLAINTEXT;
    sink::emit(route, event);
    drop(pin);
    Ok(())
}

/// Dispatch without retaining a payload borrow across the sink's JS calls.
pub(super) fn emit(route: u8, mut event: NetCompletion, pin: Option<&Pin>) {
    let Some(pin) = pin else {
        sink::emit(route, event);
        return;
    };
    let id = event.id;
    let mut route = route;
    let mut stale = false;
    unsafe {
        if let Some(core) = current(pin.0) {
            route = core.route;
            if event.kind == sink::NET_TIMER {
                let attempt = core.plan.as_ref().and_then(|plan| plan.timer);
                if attempt == Some(id) {
                    attempt_timed_out(core, pin.0);
                    return;
                }
                if core.timer != Some(id) {
                    return;
                }
                core.timer = None;
            } else if event.kind == sink::NET_CLOSED {
                stale = core.id.is_some_and(|current| current != id);
            } else if core.id != Some(id) {
                return;
            } else if event.kind == sink::NET_CONNECT {
                if let Some(mut plan) = core.plan.take() {
                    disarm_attempt_timer(&mut plan);
                }
            } else if event.kind == sink::NET_ERROR
                && core.plan.is_some()
                && connect_failed(core, pin.0, completion_error(&event))
            {
                return;
            }
        } else if event.kind != sink::NET_CLOSED {
            return;
        }
    }
    event.id = pin.0 .0 as i64;
    event = event.linked();
    let parts = parts(id);
    if event.kind == sink::NET_CLOSED {
        event.flags |= sink::NET_FLAG_HANDLE_PARTS;
        event.data = parts.as_ptr().cast();
        event.len = std::mem::size_of_val(&parts);
        if stale {
            event.flags |= sink::NET_FLAG_STALE;
        }
    }
    sink::emit(route, event);
}

struct AcceptSlot(Option<Handle>);
pub(super) fn accepted(_route: u8, id: i64, handle: Handle, pin: &Pin) {
    let Some(core) = (unsafe { current(pin.0) }) else {
        return;
    };
    if core.id != Some(id) {
        return;
    }
    let route = core.route;
    let mut slot = AcceptSlot(Some(handle));
    let event =
        NetCompletion::accept(pin.0 .0 as i64, &mut slot as *mut AcceptSlot as i64, None).linked();
    sink::emit(route, event); // An unclaimed Handle is closed by Drop.
}
pub unsafe fn install_accepted(
    core: *mut TransportCore,
    link: OwnerLink,
    completion: *const NetCompletion,
) -> NetResult<()> {
    let core = bind(core, link, "accept")?;
    idle(core, "accept")?;
    let event = completion.as_ref().ok_or_else(|| bad("accept"))?;
    if event.kind != sink::NET_ACCEPT || event.flags & sink::NET_FLAG_LINK == 0 || event.conn == 0 {
        return Err(bad("accept"));
    }
    // The slot is lent by accepted() for exactly this sink invocation.
    let mut handle = (*(event.conn as *mut AcceptSlot))
        .0
        .take()
        .ok_or_else(|| bad("accept"))?;
    handle.subsystem = core.route;
    let id = next_id();
    STATE.with(|state| state.borrow_mut().handles.insert(id, handle));
    attach(core, link, id);
    Ok(())
}
