//! Transport cores: turnloop sockets owned by native payloads
//! (NET-TRANSPORT-DESIGN P0, #11919).
//!
//! A link-routed socket keeps no entry in this module's id maps. Its state is a
//! [`TransportCore`] at offset 0 of the family's payload ([`TransportPayload`]),
//! and every submission's token names the payload *cell*, so a completion
//! finds its socket with no lookup:
//!
//! ```text
//! token = 0b11 (link tag) | route:4 | op:4 | (cell >> 3):54
//! dispatch: link = cell; owner = link_event_owner(link)?; core = link_open_payload(link)
//! ```
//!
//! The cell is malloc'd, never moves and outlives its payload, so the token
//! stays valid across every collection. Three rules make that safe:
//!
//! 1. **The token is the route.** It carries the cell, the operation class and
//!    the sink route; no map is consulted.
//! 2. **A live driver resource pins its cell.** Each terminal completion the
//!    driver still owes holds one `link_ref` from submission until it is
//!    dispatched: a socket or listener handle's `Closed`, a resolve's result, a
//!    deadline timer handle's `Closed`. Reads, accepts and writes need no ref:
//!    they finish before their handle's `Closed` (DESIGN D4). So the sweep never
//!    finalizes a payload that holds a driver handle, `Drop for T` only frees
//!    memory, and no completion can reach a freed or reused cell.
//! 3. **Release moves the handle into the close.** [`close`] takes the handle
//!    out of the core and submits the driver's close under the cell's token;
//!    the binding then releases the payload (`native_payload::close`). The
//!    driver owns the descriptor until its `Closed`, which is dispatched
//!    through `link_event_owner` (it answers for a CLOSED cell) and unrefs.
//!
//! **Incarnation** is the driver's generational handle: a completion mutates
//! the core only when `core.entry.handle == completion.handle` (the plan's
//! resolve op for a resolve, `core.deadline` for a timer). A stale `Closed`
//! still delivers the owner-level `close` and its unref; any other stale
//! result is dropped, and a stale accept closes the new connection.
//!
//! The id route (`super::dispatch`'s maps) stays as it is until each binding
//! converts; [`owns`] is the transitional fork.

use std::borrow::Cow;
use std::cell::Cell;
use std::ffi::c_void;
use std::net::SocketAddr;
use std::path::Path;

use super::write_queue::{Eager, due_failure, hold_failure};
use super::*;
#[cfg(any(unix, windows))]
use crate::cluster_sched::indexed::{ListenerDescriptor, Registration};
use crate::native_payload::{self as np, OwnerLink};

pub(super) mod accept_retry;
mod attempt;
#[cfg(all(test, windows))]
mod pipe_ref_tests;
use attempt::{
    attempt_next_address, connect_addr, connect_failed, disarm_attempt_timer,
    dispatch_attempt_timer,
};

/// Bits 63..62 set: a link token. The id route's op classes are 1..=10, the
/// process, pool and posted-job spaces sit at 0x10..=0x3F in the top byte and
/// the JS timer is `u64::MAX`, which no link token equals (its cell bits would
/// name an address at 2^57 - 8, above `LINK_ADDRESS_LIMIT`).
const LINK_TAG: u64 = 0b11 << 62;
const ROUTE_SHIFT: u32 = 58;
const OP_SHIFT: u32 = 54;
const CELL_MASK: u64 = (1 << OP_SHIFT) - 1;
/// A link token naming no cell: for a close whose `Closed` nobody waits on (a
/// refused accepted connection, an expired timer's handle has its own token).
pub(super) const LINK_NULL: Token = Token(LINK_TAG);

/// Words of the opaque block perry-ffi reserves for a [`TransportCore`]
/// (`perry_ffi::turnloop_net::TransportCore`). Folded into the ABI digest
/// (`js_perry_net_abi_layout`), so a binding built against another block size
/// is refused at registration; the assertion below keeps the core inside it.
#[cfg(not(windows))]
pub const TRANSPORT_CORE_WORDS: usize = 39;
/// Windows' `Entry` carries the pipe drain and EOF-timer fields (48 bytes)
/// and a wider `PathBuf` (8): 46 words by construction, reserved with a
/// two-word margin because no Windows build checked it exactly; the
/// assertion below fails that build if the estimate is short.
#[cfg(windows)]
pub const TRANSPORT_CORE_WORDS: usize = 48;

const _: () = assert!(
    std::mem::size_of::<TransportCore>() <= TRANSPORT_CORE_WORDS * 8
        && std::mem::align_of::<TransportCore>() <= 8,
    "TransportCore outgrew the opaque block perry-ffi reserves: raise TRANSPORT_CORE_WORDS \
     here AND in perry-ffi (the ABI digest then refuses bindings built against the old size)"
);

/// One socket or listener's transport state, owned by its payload.
///
/// Plain Rust data: no JS value, no GC pointer, no thread-local, so dropping
/// it only frees memory (the payload rule). A driver `Handle` is a plain
/// generational id; while one is installed the cell is pinned (rule 2), so the
/// sweep never drops a core that names a live descriptor. Worker teardown may
/// drop one that still names a handle: by then `Loop::drop` released it.
pub struct TransportCore {
    /// The installed handle and its stream or listener state. `None` while
    /// idle, resolving, or after [`close`] took the handle.
    entry: Option<Entry>,
    /// Writes and an `end()` waiting for a connect or for the write in flight.
    backlog: Backlog,
    /// A client connect still choosing an address; `plan.op` is the pending
    /// resolve's incarnation.
    plan: Option<Box<ConnectPlan>>,
    /// The socket's one-shot deadline (server timeouts, `setTimeout`).
    deadline: Option<Handle>,
    /// The sink this socket's completions go to.
    route: u8,
    /// Node's `ref()` state, applied to every handle this core installs.
    referenced: bool,
}

impl TransportCore {
    /// An idle core whose completions go to the link sink `route`.
    pub fn new(route: u8) -> Self {
        Self {
            entry: None,
            backlog: Backlog::default(),
            plan: None,
            deadline: None,
            route,
            referenced: true,
        }
    }

    /// The handle this core holds now (its incarnation), if any.
    pub fn handle(&self) -> Option<Handle> {
        self.entry.as_ref().map(|e| e.handle)
    }

    #[cfg(test)]
    pub(crate) fn read_operation(&self) -> Option<OpId> {
        self.read_op()
    }

    /// The armed read operation, for transport identity witnesses. Submits
    /// no work and takes no ref.
    pub fn read_op(&self) -> Option<OpId> {
        self.entry.as_ref().and_then(|e| e.read_op)
    }

    /// Whether a write completion is still owed: a driver write in flight,
    /// a posted whole-write completion not yet dispatched, or a caller
    /// write not yet acknowledged. Submits no work and takes no ref.
    pub fn write_owed(&self) -> bool {
        self.entry
            .as_ref()
            .is_some_and(|e| e.inflight != 0 || e.posted || !e.writes.is_empty())
    }

    /// The sink route.
    pub fn route(&self) -> u8 {
        self.route
    }

    /// Move the socket to another link sink (an HTTP upgrade hands the
    /// connection to `net`). Outstanding operations keep their tokens; every
    /// completion is delivered to the route current at dispatch.
    pub fn set_route(&mut self, route: u8) {
        self.route = route;
    }

    /// Heap capacity owned by this core, excluding the inline core and the
    /// driver's buffers. This query submits no work and takes no ref.
    fn retained_bytes(&self) -> usize {
        use std::mem::size_of;
        let mut bytes = self.backlog.bytes.capacity()
            + self.backlog.writes.capacity() * size_of::<PendingWrite>();
        if let Some(entry) = &self.entry {
            bytes += entry.writes.capacity() * size_of::<PendingWrite>();
            if let Some(path) = &entry.path {
                bytes += path.as_os_str().len();
            }
        }
        if let Some(plan) = &self.plan {
            bytes += size_of::<ConnectPlan>() + plan.remaining.capacity() * size_of::<SocketAddr>();
        }
        bytes
    }
}

/// Deliver TLS plaintext to this cell's current route. No driver operation:
/// no token, multishot read or ref changes. The core borrow ends before the
/// sink runs, which may close or reopen the rooted owner.
///
/// # Safety
/// core/link name an OPEN payload whose owner is rooted; bytes outlives the
/// sink call. The caller re-projects before any later core use.
pub(super) unsafe fn dispatch_plaintext(
    core: *mut TransportCore,
    link: OwnerLink,
    bytes: &[u8],
    eof: bool,
) -> NetResult<()> {
    let route = {
        let (core, _) = bind(core, link, "plaintext")?;
        core.route
    };
    let mut event = if eof {
        NetCompletion::eof(link.as_raw() as i64)
    } else {
        NetCompletion::data(link.as_raw() as i64, bytes)
    }
    .linked();
    if !sabotage("plaintext_flag") {
        event.flags |= sink::NET_FLAG_PLAINTEXT;
    }
    sink::emit(route, event);
    Ok(())
}

/// # Safety
/// As bind.
pub(super) unsafe fn retained_bytes(core: *mut TransportCore, link: OwnerLink) -> usize {
    bind(core, link, "retained_bytes")
        .map(|(core, _)| core.retained_bytes())
        .unwrap_or(0)
}

/// An ephemeral copy of the driver's capability for checking the incarnation
/// after JS re-entry. A hostname connect may hold only its resolve OpId.
/// Neither variant mints an identity or holds a ref.
#[derive(Clone, Copy)]
pub(super) enum HandleSnapshot {
    Handle(Handle),
    Resolve(OpId),
}

pub(super) const HANDLE_SNAPSHOT_WORDS: usize = 4;
const _: () = assert!(
    std::mem::size_of::<HandleSnapshot>() <= HANDLE_SNAPSHOT_WORDS * 8
        && std::mem::align_of::<HandleSnapshot>() <= 8
);

/// The driver's generational handle as four u32s (each exact as a JS
/// number). No identity is minted.
pub(super) fn handle_parts(handle: Handle) -> [u32; 4] {
    let owner = handle.owner();
    let key = handle.key();
    [
        owner as u32,
        (owner >> 32) as u32,
        key as u32,
        (key >> 32) as u32,
    ]
}

/// # Safety
/// As bind.
pub(super) unsafe fn snapshot_handle_parts(
    core: *mut TransportCore,
    link: OwnerLink,
) -> Option<[u32; 4]> {
    let (core, _) = bind(core, link, "handle").ok()?;
    core.handle().map(handle_parts)
}

/// # Safety
/// As bind; the caller roots the owner across the JS call that follows.
pub(super) unsafe fn snapshot_handle(
    core: *mut TransportCore,
    link: OwnerLink,
) -> Option<HandleSnapshot> {
    let (core, _) = bind(core, link, "handle").ok()?;
    core.handle().map(HandleSnapshot::Handle).or_else(|| {
        core.plan
            .as_ref()
            .and_then(|plan| plan.op)
            .map(HandleSnapshot::Resolve)
    })
}

/// # Safety
/// As bind. Compare against the newly projected core, never an address saved
/// from an earlier payload.
pub(super) unsafe fn handle_matches(
    core: *mut TransportCore,
    link: OwnerLink,
    snapshot: HandleSnapshot,
) -> bool {
    if sabotage("continuation_handle") {
        return true;
    }
    bind(core, link, "handle").is_ok_and(|(core, _)| match snapshot {
        HandleSnapshot::Handle(handle) => core.handle() == Some(handle),
        HandleSnapshot::Resolve(op) => core.plan.as_ref().and_then(|plan| plan.op) == Some(op),
    })
}

/// A family payload that owns a transport: the core first, so the runtime
/// reads it at offset 0 of the payload a link names.
#[repr(C)]
pub struct TransportPayload<E> {
    pub core: TransportCore,
    pub ext: E,
}
/// A transport: a descriptor, TLS state and the driver's records.
impl<E: 'static> crate::native_payload::Payload for TransportPayload<E> {
    const RELEASE: crate::native_payload::ReleaseKind = crate::native_payload::ReleaseKind::Foreign;
}

/// An accepted connection in flight to the sink (`NetCompletion::conn`).
pub(super) struct AcceptSlot {
    conn: Option<Handle>,
    peer: Option<SocketAddr>,
}

crate::perry_thread_local! {
    /// Set by agent teardown: link completions are discarded, never
    /// dereferenced (LIFECYCLE-DESIGN L8). The thread's loop is dropped next
    /// and its heap teardown finalizes the cells.
    static TEARDOWN: Cell<bool> = const { Cell::new(false) };
    /// Driver resources this thread's link routes still hold a ref for:
    /// installed handles, pending resolves, deadline timers and pipe jobs.
    static LINK_RESOURCES: Cell<usize> = const { Cell::new(0) };
}

/// Whether `t` is a link token (the transitional fork in `super::dispatch`).
#[inline]
pub(super) fn owns(t: Token) -> bool {
    t.0 & LINK_TAG == LINK_TAG
}

#[inline]
pub(super) fn link_token(route: u8, op: u64, cell: usize) -> Token {
    debug_assert!(route < 16 && op < 16 && cell & 7 == 0);
    debug_assert!((cell as u64) < np::LINK_ADDRESS_LIMIT);
    Token(LINK_TAG | (route as u64) << ROUTE_SHIFT | op << OP_SHIFT | (cell as u64) >> 3)
}

#[inline]
fn link_parts(t: Token) -> (u8, u64, usize) {
    (
        ((t.0 >> ROUTE_SHIFT) & 0xF) as u8,
        (t.0 >> OP_SHIFT) & 0xF,
        ((t.0 & CELL_MASK) << 3) as usize,
    )
}

/// Driver resources held by link routes on this thread (`live_handles`).
pub(super) fn outstanding() -> usize {
    LINK_RESOURCES.with(Cell::get)
}

pub(super) fn begin_teardown() {
    TEARDOWN.with(|t| t.set(true));
    #[cfg(unix)]
    accept_retry::release_descriptor();
}

/// Whether agent teardown began: no close-callbacks phase runs again.
pub(super) fn tearing_down() -> bool {
    TEARDOWN.with(Cell::get)
}

#[cfg(test)]
pub(super) fn reset_for_test() {
    TEARDOWN.with(|t| t.set(false));
    LINK_RESOURCES.with(|n| n.set(0));
}

// Test-only: a guard under which any driver access panics. A payload `Drop`
// runs inside a collection or at thread teardown and must never reach the
// loop (N7); the witness drops payloads under this guard.
#[cfg(test)]
crate::perry_thread_local! {
    static DRIVER_FORBIDDEN: Cell<bool> = const { Cell::new(false) };
    /// Link completions the teardown rule discarded: the witness asserts its
    /// subject ran.
    static DISCARDED: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn discarded_for_test() -> usize {
    DISCARDED.with(Cell::get)
}

#[cfg(test)]
pub(crate) fn begin_teardown_for_test() {
    begin_teardown();
}

#[cfg(test)]
pub(super) fn assert_driver_access_allowed() {
    assert!(
        !DRIVER_FORBIDDEN.with(Cell::get),
        "the turnloop driver was reached where it is forbidden (a payload Drop)"
    );
}

#[cfg(test)]
pub(crate) struct ForbidDriver;

#[cfg(test)]
impl ForbidDriver {
    pub(crate) fn new() -> Self {
        DRIVER_FORBIDDEN.with(|f| f.set(true));
        ForbidDriver
    }
}

#[cfg(test)]
impl Drop for ForbidDriver {
    fn drop(&mut self) {
        DRIVER_FORBIDDEN.with(|f| f.set(false));
    }
}

/// Sabotage hooks for the P0 witnesses, compiled only into test binaries.
#[inline]
pub(super) fn sabotage(fault: &str) -> bool {
    #[cfg(test)]
    {
        std::env::var("PERRY_TEST_NET_SABOTAGE").as_deref() == Ok(fault)
    }
    #[cfg(not(test))]
    {
        let _ = fault;
        false
    }
}

/// Take one ref for a driver resource that will end in one terminal
/// completion on this cell.
unsafe fn hold(link: OwnerLink) {
    if sabotage("skip_ref") {
        return;
    }
    np::link_ref(link);
    LINK_RESOURCES.with(|n| n.set(n.get() + 1));
}

/// Drop the ref of a resource whose terminal completion was just dispatched,
/// or that will never produce one.
unsafe fn release(link: OwnerLink) {
    np::link_unref(link);
    LINK_RESOURCES.with(|n| n.set(n.get().saturating_sub(1)));
}

pub(super) fn bad(syscall: &'static str) -> NodeError {
    map_error(Error::new(ErrorKind::InvalidInput), syscall)
}

/// Validate a submission's `(core, link)` pair: the link's payload is OPEN on
/// this thread and `core` is its first field, and the core's route is a link
/// sink.
///
/// # Safety
/// `link` came from `owner_link` on this thread and its cell is alive (the
/// caller holds the owner).
unsafe fn bind<'a>(
    core: *mut TransportCore,
    link: OwnerLink,
    syscall: &'static str,
) -> NetResult<(&'a mut TransportCore, Name)> {
    if core.is_null() || link.as_raw() == 0 || np::link_open_payload(link) != core.cast::<c_void>()
    {
        return Err(bad(syscall));
    }
    let c = &mut *core;
    if !sink::is_link_route(c.route) {
        return Err(bad(syscall));
    }
    let name = Name::Link {
        route: c.route,
        cell: link.as_raw(),
    };
    Ok((c, name))
}

/// The OPEN core behind `link`, for dispatch.
///
/// # Safety
/// The cell is alive (a ref is held for the completion being dispatched).
unsafe fn core_of<'a>(link: OwnerLink) -> Option<&'a mut TransportCore> {
    let p = np::link_open_payload(link);
    (!p.is_null()).then(|| &mut *(p as *mut TransportCore))
}

/// The OPEN core behind `link` when it still holds `handle`: the incarnation
/// that submitted the operation now completing.
unsafe fn current<'a>(link: OwnerLink, handle: Option<Handle>) -> Option<&'a mut TransportCore> {
    let c = core_of(link)?;
    let matches = c.entry.as_ref().is_some_and(|e| Some(e.handle) == handle);
    (matches || (c.entry.is_some() && sabotage("handle_check"))).then_some(c)
}

/// Change only the route; existing multishot tokens keep naming this cell.
/// # Safety
/// Same live payload/link contract as tcp_listen.
pub unsafe fn set_route(core: *mut TransportCore, link: OwnerLink, route: u8) -> NetResult<()> {
    let (c, _) = bind(core, link, "route")?;
    if !sink::is_link_route(route) {
        return Err(bad("route"));
    }
    c.set_route(route);
    #[cfg(test)]
    if sabotage("route_resubmit") {
        let old = c.entry.as_mut().and_then(|e| e.read_op.take());
        if let Some(old) = old {
            let _ = with_driver(|driver| driver.cancel(old));
            read_start(core, link)?;
        }
    }
    Ok(())
}

/// Install a handle the driver just created, referenced, for this core (+1 ref).
unsafe fn install(
    driver: &mut turnloop::Loop,
    c: &mut TransportCore,
    link: OwnerLink,
    mut entry: Entry,
) {
    if !holds_loop(&entry, &c.backlog, c.referenced) {
        let _ = driver.set_ref(entry.handle, false);
        entry.referenced = false;
    }
    c.entry = Some(entry);
    hold(link);
}

fn idle_or(c: &TransportCore, syscall: &'static str) -> NetResult<()> {
    if c.entry.is_some() || c.plan.is_some() {
        return Err(bad(syscall));
    }
    Ok(())
}

// ── Submission ──────────────────────────────────────────────────────────────

/// Bind and listen on a TCP address; returns the actual local address.
///
/// # Safety
/// See [`bind`].
pub unsafe fn tcp_listen(
    core: *mut TransportCore,
    link: OwnerLink,
    addr: SocketAddr,
    backlog: u32,
    options: impl Into<BindOptions>,
    nodelay: bool,
) -> NetResult<SocketAddr> {
    let options = options.into();
    let (c, _) = bind(core, link, "listen")?;
    idle_or(c, "listen")?;
    with_driver(|driver| {
        let handle = open_listener(driver, addr, backlog, options, nodelay)?;
        let local = driver.local_addr(handle).unwrap_or(addr);
        let mut entry = Entry::new(handle, c.route, true);
        entry.local = Some(local);
        install(driver, c, link, entry);
        Ok(local)
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// The handle of what the primary sent, and the operation that receives its
/// connections.
#[cfg(unix)]
fn attach_shared(
    driver: &mut turnloop::Loop,
    descriptor: ListenerDescriptor,
    token: Token,
    _: OwnerLink,
    _: &mut Registration,
    _nodelay: bool,
) -> NetResult<(Handle, Option<OpId>)> {
    let (detached, rr) = match descriptor {
        ListenerDescriptor::ListeningSocket(fd) => {
            (turnloop::Detached::from_listener_fd(fd), false)
        }
        ListenerDescriptor::AcceptedSocketChannel(fd) => (turnloop::Detached::from_fd(fd), true),
    };
    let handle = detached
        .and_then(|detached| driver.attach(detached, token))
        .map_err(|e| map_error(e, "listen"))?;
    let accept = if rr {
        driver.recv_handle(handle, token)
    } else {
        driver.accept_start(handle, token)
    };
    armed_or_closed(driver, handle, accept)
}

/// The handle of what the primary sent, and the operation that accepts on it.
/// Without one the primary accepts, for [`cluster_connection`].
#[cfg(windows)]
fn attach_shared(
    driver: &mut turnloop::Loop,
    descriptor: ListenerDescriptor,
    token: Token,
    link: OwnerLink,
    registration: &mut Registration,
    nodelay: bool,
) -> NetResult<(Handle, Option<OpId>)> {
    let (socket, target) = match descriptor {
        ListenerDescriptor::ListeningSocket(socket) => (socket, None),
        ListenerDescriptor::AcceptedSocketChannel(socket, target) => (socket, Some(target)),
    };
    // An accepted socket inherits it, whichever process accepts.
    let _ = socket2::SockRef::from(&socket).set_tcp_nodelay(nodelay);
    let handle = turnloop::Detached::from_socket(socket)
        .and_then(|detached| driver.attach(detached, token))
        .map_err(|e| map_error(e, "listen"))?;
    if let Some(target) = target {
        registration.receive_for(target, link, handle);
        return Ok((handle, None));
    }
    let accept = driver.accept_start(handle, token);
    armed_or_closed(driver, handle, accept)
}

#[cfg(any(unix, windows))]
fn armed_or_closed(
    driver: &mut turnloop::Loop,
    handle: Handle,
    accept: turnloop::Result<OpId>,
) -> NetResult<(Handle, Option<OpId>)> {
    match accept {
        Ok(op) => Ok((handle, Some(op))),
        Err(error) => {
            let _ = driver.close(handle, LINK_NULL);
            Err(map_error(error, "accept"))
        }
    }
}

/// Attach this worker's descriptor and arm acceptance before publishing the
/// handle. RR receives connected sockets on the listener's private channel, and
/// on Windows through [`cluster_connection`].
#[cfg(any(unix, windows))]
pub(crate) unsafe fn cluster_listen(
    core: *mut TransportCore,
    link: OwnerLink,
    addr: SocketAddr,
    explicit_host: bool,
    backlog: u32,
    ipv6_only: bool,
    nodelay: bool,
) -> NetResult<Registration> {
    let (c, name) = bind(core, link, "listen")?;
    idle_or(c, "listen")?;
    // A connection can follow the reply at once, and its thread posts to this loop.
    #[cfg(windows)]
    with_driver(|_| ()).ok_or_else(no_loop)?;
    let (mut registration, descriptor, local) =
        Registration::open(addr, explicit_host, backlog, ipv6_only)
            .map_err(|e| errors::from_os(e.raw_os_error().unwrap_or(libc::EIO), "listen"))?;
    let rr = matches!(descriptor, ListenerDescriptor::AcceptedSocketChannel(..));
    let result = with_driver(|driver| {
        let token = name.token(OP_ACCEPT);
        let (handle, op) =
            attach_shared(driver, descriptor, token, link, &mut registration, nodelay)?;
        let mut entry = Entry::new(handle, c.route, true);
        entry.local = Some(local);
        entry.accept_op = op;
        entry.channel = rr;
        if op.is_some() {
            census::note_submit(OP_ACCEPT);
        }
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()));
    match result {
        Ok(()) => Ok(registration),
        Err(error) => {
            registration.release();
            Err(error)
        }
    }
}

/// The primary accepted `socket` for `listener`, the current handle of `link`.
/// A connection for a listener that closed is closed.
///
/// # Safety
/// `link`'s cell is alive.
#[cfg(windows)]
pub(crate) unsafe fn cluster_connection(link: OwnerLink, listener: Handle, socket: AdoptedSocket) {
    let peer = socket2::SockRef::from(&socket).peer_addr();
    let peer = peer.ok().and_then(|peer| peer.as_socket());
    let conn = with_driver(|driver| {
        let detached = turnloop::Detached::from_socket(socket).ok()?;
        driver.attach(detached, LINK_NULL).ok()
    });
    if let Some(conn) = conn.flatten() {
        accepted(link, Some(listener), conn, peer);
    }
}

/// Bind and listen on a Unix-domain socket path or a Windows named pipe.
/// Unlinking a stale or closed socket file is the binding's job, done
/// synchronously at close (a deferred unlink would delete a reopened
/// listener's path).
///
/// # Safety
/// See [`bind`].
pub unsafe fn pipe_listen(
    core: *mut TransportCore,
    link: OwnerLink,
    path: &Path,
    backlog: u32,
) -> NetResult<()> {
    let (c, _) = bind(core, link, "listen")?;
    idle_or(c, "listen")?;
    with_driver(|driver| {
        let opts = ListenOpts {
            reuse_port: ReusePort::No,
            backlog,
            ..ListenOpts::default()
        };
        let handle = driver
            .pipe_listen(&PipeName(path.to_path_buf()), &opts)
            .map_err(pipe_listen_error)?;
        let mut entry = Entry::new(handle, c.route, true);
        entry.path = Some(path.into());
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// `server.listen({ fd })`: listen on the program's bound stream socket `fd`,
/// of an address or a path, and own it from now on. A standard stream is
/// duplicated, as in [`adopt_descriptor`]. Any other descriptor is refused with
/// `EINVAL` and stays the program's.
///
/// # Safety
/// See [`bind`]. Above 2, nothing else may use or close `fd` after a
/// successful call.
#[cfg(unix)]
pub unsafe fn listen_descriptor(
    core: *mut TransportCore,
    link: OwnerLink,
    fd: i32,
    backlog: u32,
) -> NetResult<()> {
    use std::os::fd::{BorrowedFd, FromRawFd, OwnedFd};
    let (c, _) = bind(core, link, "listen")?;
    idle_or(c, "listen")?;
    // SAFETY: F_GETFD only reads the descriptor flags of `fd`.
    if fd < 0 || crate::fs::fd_is_embedded(fd) || unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
        return Err(errors::from_os(libc::EINVAL, "listen"));
    }
    // SAFETY: `fd` is open (checked above), and the borrow ends before it is owned.
    let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
    let socket = socket2::SockRef::from(&borrowed);
    if !matches!(socket.r#type(), Ok(socket2::Type::STREAM)) {
        return Err(errors::from_os(libc::EINVAL, "listen"));
    }
    let os_error =
        |e: std::io::Error| errors::from_os(e.raw_os_error().unwrap_or(libc::EIO), "listen");
    socket
        .listen(backlog.min(i32::MAX as u32) as i32)
        .map_err(os_error)?;
    let local = socket.local_addr().ok().and_then(|local| local.as_socket());
    if local.is_some() {
        // An accepted connection takes it from its listener.
        let _ = socket.set_tcp_nodelay(true);
    }
    let owned = if fd <= 2 {
        borrowed.try_clone_to_owned().map_err(os_error)?
    } else {
        // SAFETY: `fd` is open and the caller hands it over.
        unsafe { OwnedFd::from_raw_fd(fd) }
    };
    with_driver(move |driver| {
        let handle = turnloop::Detached::from_listener_fd(owned)
            .and_then(|listener| driver.attach(listener, LINK_NULL))
            .map_err(|e| map_error(e, "listen"))?;
        let mut entry = Entry::new(handle, c.route, true);
        entry.local = local;
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Start the listener's multishot accept.
///
/// # Safety
/// See [`bind`].
pub unsafe fn accept_start(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let (c, name) = bind(core, link, "accept")?;
    with_driver(|driver| {
        let entry = c
            .entry
            .as_mut()
            .filter(|e| e.listener && !e.closing)
            .ok_or_else(|| not_found("accept"))?;
        if entry.accept_op.is_some() || cfg!(windows) && entry.channel {
            return Ok(());
        }
        #[cfg(unix)]
        accept_retry::reserve_descriptor();
        #[cfg(unix)]
        let op = if entry.channel {
            driver.recv_handle(entry.handle, name.token(OP_ACCEPT))
        } else {
            driver.accept_start(entry.handle, name.token(OP_ACCEPT))
        };
        #[cfg(not(unix))]
        let op = driver.accept_start(entry.handle, name.token(OP_ACCEPT));
        let op = op.map_err(|e| map_error(e, "accept"))?;
        entry.accept_op = Some(op);
        census::note_submit(OP_ACCEPT);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// The sink borrows an unclaimed accept slot only for its dispatch.
pub(super) unsafe fn accepted_addr(slot: i64, peer: bool) -> Option<SocketAddr> {
    // SAFETY: the caller holds the link accept completion that lent the slot.
    let slot = unsafe { &*(slot as *const AcceptSlot) };
    let conn = slot.conn?;
    if peer {
        slot.peer
    } else {
        with_driver(|driver| driver.local_addr(conn).ok()).flatten()
    }
}

/// Install the connection an accept completion carries into a fresh payload's
/// core. Valid only inside the sink call that received `completion`; a
/// connection the sink does not install is closed by the runtime after the
/// sink returns.
///
/// # Safety
/// See [`bind`]; `completion` is the pointer the sink was called with.
pub unsafe fn install_accepted(
    core: *mut TransportCore,
    link: OwnerLink,
    completion: *const NetCompletion,
) -> NetResult<()> {
    let (c, _) = bind(core, link, "accept")?;
    idle_or(c, "accept")?;
    let Some(completion) = completion.as_ref() else {
        return Err(bad("accept"));
    };
    if completion.kind != sink::NET_ACCEPT
        || completion.flags & sink::NET_FLAG_LINK == 0
        || completion.conn == 0
    {
        return Err(bad("accept"));
    }
    let slot = &mut *(completion.conn as *mut AcceptSlot);
    let Some(conn) = slot.conn.take() else {
        return Err(bad("accept"));
    };
    let peer = slot.peer;
    with_driver(|driver| {
        let mut entry = Entry::new(conn, c.route, false);
        entry.local = driver.local_addr(conn).ok();
        entry.peer = peer;
        install(driver, c, link, entry);
    })
    .ok_or_else(no_loop)
}

/// Connect a TCP client to `host:port`, resolving a hostname off the loop
/// thread first (a resolve holds its own ref until its result is dispatched).
///
/// # Safety
/// See [`bind`].
pub unsafe fn tcp_connect(
    core: *mut TransportCore,
    link: OwnerLink,
    host: &str,
    port: u16,
    nodelay: bool,
) -> NetResult<()> {
    let (c, name) = bind(core, link, "connect")?;
    idle_or(c, "connect")?;
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return with_driver(|driver| {
            connect_addr(driver, c, link, SocketAddr::new(ip, port), nodelay)
        })
        .unwrap_or_else(|| Err(no_loop()));
    }
    with_driver(|driver| {
        let request = turnloop::DnsRequest {
            host: host.to_string(),
            port,
        };
        let op = driver
            .resolve(request, name.token(OP_RESOLVE))
            .map_err(|e| map_error(e, "getaddrinfo"))?;
        census::note_submit(OP_RESOLVE);
        c.plan = Some(Box::new(ConnectPlan {
            subsystem: c.route,
            nodelay,
            op: Some(op),
            incarnation: next_incarnation(),
            ..ConnectPlan::default()
        }));
        hold(link);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Begin a connect whose addresses the caller is still resolving;
/// [`tcp_connect_addrs`] continues it. Until then the core is in the state of
/// a hostname connect whose resolve completed: writes and `end()` wait for the
/// attempt that succeeds, and [`close`] owes a `Closed`. It owns no driver
/// resource, so it neither holds the loop nor pins the cell.
///
/// # Safety
/// See [`bind`].
pub unsafe fn tcp_connect_pending(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let (c, _) = bind(core, link, "connect")?;
    idle_or(c, "connect")?;
    c.plan = Some(Box::new(ConnectPlan {
        subsystem: c.route,
        incarnation: next_incarnation(),
        ..ConnectPlan::default()
    }));
    Ok(())
}

/// Connect a TCP client to addresses the caller resolved, tried in order as a
/// resolved hostname's are. With `attempt_timeout` and more than one address,
/// an attempt still pending when it expires gives way to the next, and each
/// attempt is reported as `NET_ATTEMPT`. A hostname connect whose resolve
/// completed hands its plan to the binding this way, and a
/// [`tcp_connect_pending`] connect continues here.
///
/// # Safety
/// See [`bind`].
pub unsafe fn tcp_connect_addrs(
    core: *mut TransportCore,
    link: OwnerLink,
    addrs: Vec<SocketAddr>,
    nodelay: bool,
    attempt_timeout: Option<std::time::Duration>,
) -> NetResult<()> {
    let (c, _) = bind(core, link, "connect")?;
    let resolved = c.entry.is_none() && c.plan.as_ref().is_some_and(|plan| plan.op.is_none());
    if !resolved {
        idle_or(c, "connect")?;
    }
    if addrs.is_empty() {
        return Err(super::errors::invalid_input("connect"));
    }
    let multi = addrs.len() > 1;
    c.plan = Some(Box::new(ConnectPlan {
        subsystem: c.route,
        nodelay,
        remaining: addrs.into(),
        attempt_timeout: attempt_timeout.filter(|_| multi),
        incarnation: next_incarnation(),
        ..ConnectPlan::default()
    }));
    if multi {
        attempt_next_address(link);
        return Ok(());
    }
    let first = c.plan.as_mut().and_then(|plan| plan.remaining.pop_front());
    let submitted = first
        .map(|addr| {
            with_driver(|driver| connect_addr(driver, c, link, addr, nodelay))
                .unwrap_or_else(|| Err(no_loop()))
        })
        .unwrap_or_else(|| Err(no_loop()));
    if submitted.is_err() {
        c.plan = None;
    }
    submitted
}

crate::perry_thread_local! {
    /// The last link plan's incarnation; a reconnect's plan never reuses one.
    static PLANS: Cell<u64> = const { Cell::new(0) };
}

fn next_incarnation() -> u64 {
    PLANS.with(|plans| {
        plans.set(plans.get() + 1);
        plans.get()
    })
}

/// Connect to a Unix-domain socket or a Windows named pipe.
///
/// # Safety
/// See [`bind`].
pub unsafe fn pipe_connect(
    core: *mut TransportCore,
    link: OwnerLink,
    path: &Path,
) -> NetResult<()> {
    let (c, name) = bind(core, link, "connect")?;
    idle_or(c, "connect")?;
    with_driver(|driver| {
        let handle = driver
            .pipe_connect(&PipeName(path.to_path_buf()), name.token(OP_CONNECT))
            .map_err(|e| pipe_connect_error(e, path))?;
        let mut entry = Entry::new(handle, c.route, false);
        entry.path = Some(path.into());
        entry.connecting = true;
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Adopt an already-connected stream socket. `socket` is consumed on every
/// outcome, as on the id route.
///
/// # Safety
/// See [`bind`].
#[cfg(any(unix, windows))]
pub unsafe fn adopt_stream(
    core: *mut TransportCore,
    link: OwnerLink,
    socket: AdoptedSocket,
) -> NetResult<()> {
    let (c, name) = bind(core, link, "adopt")?;
    idle_or(c, "adopt")?;
    let (local, peer) = {
        let sock = socket2::SockRef::from(&socket);
        (
            sock.local_addr().ok().and_then(|a| a.as_socket()),
            sock.peer_addr().ok().and_then(|a| a.as_socket()),
        )
    };
    with_driver(move |driver| {
        #[cfg(unix)]
        let detached = turnloop::Detached::from_fd(socket);
        #[cfg(windows)]
        let detached = turnloop::Detached::from_socket(socket);
        let detached = detached.map_err(|e| map_error(e, "adopt"))?;
        let handle = driver
            .attach(detached, name.token(OP_READ))
            .map_err(|e| map_error(e, "adopt"))?;
        let mut entry = Entry::new(handle, c.route, false);
        entry.local = local;
        entry.peer = peer;
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// `new net.Socket({ fd })`: the socket takes the program's descriptor `fd`
/// (a pipe, FIFO, tty or socket) as its open stream and owns it from now on,
/// as libuv's `uv_pipe_open` does under Node: closing the socket closes `fd`.
/// A descriptor `fs.open` returned moves out of the fs registry; any other
/// number names the process descriptor (an inherited pipe). The standard
/// streams 0..=2 are the exception, as in libuv, which never closes them
/// (`uv__stream_close`): the socket owns a duplicate, so after it closes the
/// descriptor and its fs entry stay open. On Windows the CRT descriptor's
/// handle is duplicated and, above 2, the descriptor is closed, which
/// transfers the same ownership.
///
/// # Safety
/// See [`bind`]. Above 2, nothing else may use or close `fd` after a
/// successful call.
#[cfg(any(unix, windows))]
pub unsafe fn adopt_descriptor(
    core: *mut TransportCore,
    link: OwnerLink,
    fd: i32,
) -> NetResult<()> {
    let (c, name) = bind(core, link, "adopt")?;
    idle_or(c, "adopt")?;
    if fd < 0 {
        return Err(map_error(Error::new(ErrorKind::InvalidInput), "adopt"));
    }
    let stdio = fd <= 2;
    if crate::fs::fd_is_embedded(fd) {
        return Err(map_error(Error::new(ErrorKind::InvalidInput), "adopt"));
    }
    let registered = if stdio {
        None
    } else {
        crate::fs::take_registered_fd(fd)
    };
    #[cfg(unix)]
    let owned = if let Some(file) = registered {
        std::os::fd::OwnedFd::from(file)
    } else if stdio {
        use std::os::fd::FromRawFd;
        // SAFETY: F_DUPFD_CLOEXEC only reads `fd` and returns a new
        // descriptor or -1.
        let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3) };
        if dup < 0 {
            return Err(map_error(std::io::Error::last_os_error().into(), "adopt"));
        }
        // SAFETY: `dup` is a fresh descriptor nothing else owns.
        unsafe { std::os::fd::OwnedFd::from_raw_fd(dup) }
    } else {
        use std::os::fd::FromRawFd;
        // SAFETY: F_GETFD only reads the descriptor flags of `fd`.
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
            return Err(map_error(std::io::Error::last_os_error().into(), "adopt"));
        }
        // SAFETY: `fd` is open (checked above) and the caller hands it over.
        unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) }
    };
    #[cfg(windows)]
    let owned = if let Some(file) = registered {
        std::os::windows::io::OwnedHandle::from(file)
    } else {
        use std::os::windows::io::{BorrowedHandle, RawHandle};
        // SAFETY: the CRT reports the handle behind its descriptor table entry.
        let raw = unsafe { libc::get_osfhandle(fd) };
        if raw == -1 || raw == -2 || raw == 0 {
            return Err(map_error(Error::new(ErrorKind::InvalidInput), "adopt"));
        }
        // SAFETY: the CRT owns `raw` until the descriptor is closed below.
        let borrowed = unsafe { BorrowedHandle::borrow_raw(raw as RawHandle) };
        let owned = borrowed
            .try_clone_to_owned()
            .map_err(|e| map_error(e.into(), "adopt"))?;
        if !stdio {
            // SAFETY: the duplicate is ours; closing the descriptor ends the CRT's copy.
            unsafe { libc::close(fd) };
        }
        owned
    };
    with_driver(move |driver| {
        #[cfg(unix)]
        let detached = turnloop::Detached::from_fd(owned);
        #[cfg(windows)]
        let detached = turnloop::Detached::from_handle(owned);
        let detached = detached.map_err(|e| map_error(e, "adopt"))?;
        let handle = driver
            .attach(detached, name.token(OP_READ))
            .map_err(|e| map_error(e, "adopt"))?;
        let entry = Entry::new(handle, c.route, false);
        install(driver, c, link, entry);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Start the multishot read, or restart one [`read_stop`] stopped.
///
/// # Safety
/// See [`bind`].
pub unsafe fn read_start(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let (c, name) = bind(core, link, "read")?;
    with_driver(|driver| {
        let entry = c.entry.as_mut().ok_or_else(|| not_found("read"))?;
        if entry.read_op.is_some() || entry.closing || entry.eof {
            return Ok(());
        }
        let op = driver
            .read_start(entry.handle, name.token(OP_READ))
            .map_err(|e| map_error(e, "read"))?;
        entry.read_op = Some(op);
        census::note_submit(OP_READ);
        settle_ref(driver, c);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// libuv's `readStop`: stop the multishot read until [`read_start`]. Results
/// the stopped operation already produced are still delivered. Fails when no
/// read is running (an EOF already ended it), so a caller never records a
/// stop it would later try to undo.
///
/// # Safety
/// See [`bind`].
pub unsafe fn read_stop(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let (c, _) = bind(core, link, "read")?;
    with_driver(|driver| {
        let entry = c.entry.as_mut().ok_or_else(|| not_found("read"))?;
        let op = entry.read_op.take().ok_or_else(|| not_found("read"))?;
        driver.stop(op);
        settle_ref(driver, c);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Queue `bytes`; returns the socket's total queued bytes (`writableLength`).
/// The same queue discipline as the id route (`write_queue`): one driver write
/// in flight, the rest coalesced in the backlog, writes before `Connected`
/// held for the attempt that succeeds.
///
/// # Safety
/// See [`bind`].
pub unsafe fn write<'a>(
    core: *mut TransportCore,
    link: OwnerLink,
    bytes: impl Into<Cow<'a, [u8]>>,
    user: u64,
) -> NetResult<usize> {
    // SAFETY: the caller's.
    unsafe { write_two(core, link, &[], bytes, user) }
}

/// [`write`] of `head` and `bytes` behind it as one write. Borrowed bytes are
/// copied only when the kernel does not take them at once.
///
/// # Safety
/// See [`bind`].
pub unsafe fn write_two<'a>(
    core: *mut TransportCore,
    link: OwnerLink,
    head: &'a [u8],
    bytes: impl Into<Cow<'a, [u8]>>,
    user: u64,
) -> NetResult<usize> {
    let bytes = write_queue::Bytes {
        head,
        body: bytes.into(),
    };
    let (c, name) = bind(core, link, "write")?;
    with_driver(|driver| unsafe {
        let queued = accept_write(driver, c, name, link, bytes, user);
        settle_ref(driver, c);
        queued
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// `end()`: shut the write side down behind every write accepted before it.
///
/// # Safety
/// See [`bind`].
pub unsafe fn shutdown(core: *mut TransportCore, link: OwnerLink, user: u64) -> NetResult<()> {
    let (c, name) = bind(core, link, "shutdown")?;
    with_driver(|driver| {
        let submitted = accept_shutdown(driver, c, name, link, user);
        settle_ref(driver, c);
        submitted
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Release the core's driver resources (rule 3). Takes the handle out and
/// submits its close under the cell's token, closes the deadline, cancels a
/// pending resolve and drops the backlog. Returns whether a `Closed` (a
/// `NET_CLOSED` completion for this link) will follow: a resolving connect's
/// comes from the close-callbacks phase (`closing`), carrying no handle parts.
/// When it is `false` there was neither a handle nor a connect, and a binding
/// that owes a `close` event emits it itself. The binding releases the payload
/// afterwards.
///
/// # Safety
/// See [`bind`].
pub unsafe fn close(core: *mut TransportCore, link: OwnerLink) -> NetResult<bool> {
    let (c, name) = bind(core, link, "close")?;
    with_driver(|driver| {
        if let Some(timer) = c.deadline.take()
            && driver.close(timer, name.token(OP_TIMER)).is_err()
        {
            release(link);
        }
        let plan = c.plan.take();
        if let Some(op) = plan.as_ref().and_then(|plan| plan.op) {
            // Its terminal (`Cancelled`) result carries the resolve's ref.
            driver.cancel(op);
        }
        if let Some(timer) = plan.as_ref().and_then(|plan| plan.timer)
            && driver.close(timer, name.token(OP_ATTEMPT)).is_err()
        {
            release(link);
        }
        c.backlog = Backlog::default();
        let Some(mut entry) = c.entry.take() else {
            if plan.is_none() {
                return Ok(false);
            }
            // Still resolving: owed like a handle's close.
            if closing::queue(link, c.route, None, true) {
                hold(link);
            }
            return Ok(true);
        };
        #[cfg(windows)]
        {
            windows_pipe::cancel_eof(driver, name, &mut entry);
            if let Some(op) = entry.pipe_drain.take() {
                driver.cancel(op);
            }
        }
        if entry.closing {
            // A failed connect attempt's close is already in flight; its
            // `Closed` no longer matches the core and is delivered as this
            // socket's close.
            if closing::queue(link, c.route, Some(entry.handle), true) {
                hold(link);
            }
            return Ok(true);
        }
        census::note_submit(OP_CLOSE);
        if !entry.referenced {
            // A close is owed whatever the handle's ref, as libuv's closing handle.
            if driver.set_ref(entry.handle, true).is_ok() {
                entry.referenced = true;
            }
        }
        match driver.close(entry.handle, name.token(OP_CLOSE)) {
            Ok(()) => {
                if closing::queue(link, c.route, Some(entry.handle), true) {
                    hold(link);
                }
                Ok(true)
            }
            Err(e) => {
                // The handle is still live: keep it (and its ref) so no
                // completion can outlive the cell.
                c.entry = Some(entry);
                Err(map_error(e, "close"))
            }
        }
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// A zero linger: the close discards unsent bytes and sends RST.
///
/// # Safety
/// See [`bind`].
pub unsafe fn reset_on_close(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let (c, _) = bind(core, link, "reset")?;
    with_driver(|driver| match c.entry.as_ref() {
        Some(entry) if !entry.closing => driver
            .set_option(
                entry.handle,
                turnloop::SocketOption::Linger(Some(std::time::Duration::ZERO)),
            )
            .map_err(|e| map_error(e, "reset")),
        _ => Err(not_found("reset")),
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Before a close whose last bytes the peer has to get: drop what it sent, on
/// the system where unread bytes turn the close into a reset that loses them.
///
/// # Safety
/// See [`bind`].
pub unsafe fn discard_unread(core: *mut TransportCore, link: OwnerLink) {
    #[cfg(windows)]
    if let Ok((c, _)) = bind(core, link, "")
        && let Some(entry) = c.entry.as_ref().filter(|e| !e.connecting && !e.closing)
    {
        with_driver(|driver| super::write_queue::discard_unread(driver, entry.handle));
    }
    #[cfg(not(windows))]
    let _ = (core, link);
}

/// Node's `ref()`/`unref()`: remembered on the core, so a handle installed
/// later inherits it.
///
/// # Safety
/// See [`bind`].
pub unsafe fn set_ref(
    core: *mut TransportCore,
    link: OwnerLink,
    referenced: bool,
) -> NetResult<()> {
    let (c, _) = bind(core, link, "")?;
    c.referenced = referenced;
    let Some(entry) = c.entry.as_mut() else {
        return Ok(());
    };
    let wanted = holds_loop(entry, &c.backlog, referenced);
    if entry.referenced == wanted {
        return Ok(());
    }
    entry.referenced = wanted;
    let handle = entry.handle;
    with_driver(|driver| driver.set_ref(handle, wanted).map_err(|e| map_error(e, "")))
        .unwrap_or_else(|| Err(no_loop()))
}

/// libuv's loop liveness for one stream: its handle is active while it reads
/// or listens, which `unref()` gives up; a connect, write, shutdown or close
/// request keeps the loop alive whatever the handle's ref. The driver counts
/// an open socket itself, so the core's reference is withdrawn otherwise.
fn holds_loop(entry: &Entry, backlog: &Backlog, referenced: bool) -> bool {
    owes_request(entry, backlog) || (referenced && (entry.read_op.is_some() || entry.listener))
}

/// A Windows pipe's drain counts while it is in flight, like libuv's shutdown
/// request. Its EOF timer is not a request: libuv `uv_unref`s it, so it holds
/// the loop only through the stream's reading state.
fn owes_request(entry: &Entry, backlog: &Backlog) -> bool {
    #[cfg(windows)]
    if entry.pipe_drain.is_some() {
        return true;
    }
    entry.connecting
        || entry.closing
        || entry.posted
        || entry.inflight > 0
        || !entry.writes.is_empty()
        || !backlog.is_idle()
}

/// Re-derive a stream's reference after its reading or owed work changed.
fn settle_ref(driver: &mut turnloop::Loop, c: &mut TransportCore) {
    let Some(entry) = c.entry.as_mut() else {
        return;
    };
    let wanted = holds_loop(entry, &c.backlog, c.referenced);
    if entry.referenced != wanted && driver.set_ref(entry.handle, wanted).is_ok() {
        entry.referenced = wanted;
    }
}

/// Bytes accepted and not yet reported written.
///
/// # Safety
/// See [`bind`].
pub unsafe fn queued_bytes(core: *mut TransportCore, link: OwnerLink) -> usize {
    bind(core, link, "").map_or(0, |(c, _)| total_queued(c))
}

/// Whether the kernel holds data, an end or a failure of this connection that
/// the loop has not read. `false` while it connects, and on Windows, where the
/// read the loop has posted takes them before they can be seen.
///
/// # Safety
/// See [`bind`].
pub unsafe fn has_pending_read(core: *mut TransportCore, link: OwnerLink) -> bool {
    let Ok((c, _)) = bind(core, link, "") else {
        return false;
    };
    let Some(entry) = c.entry.as_ref().filter(|e| !e.connecting && !e.closing) else {
        return false;
    };
    with_driver(|driver| super::write_queue::unread(driver, entry.handle)).unwrap_or(false)
}

/// The local endpoint (`server.address()`, `socket.localAddress`).
///
/// # Safety
/// See [`bind`].
pub unsafe fn local_addr(core: *mut TransportCore, link: OwnerLink) -> Option<SocketAddr> {
    let (c, _) = bind(core, link, "").ok()?;
    c.entry.as_ref().and_then(|e| e.local)
}

/// The peer endpoint (`socket.remoteAddress`).
///
/// # Safety
/// See [`bind`].
pub unsafe fn peer_addr(core: *mut TransportCore, link: OwnerLink) -> Option<SocketAddr> {
    let (c, _) = bind(core, link, "").ok()?;
    c.entry.as_ref().and_then(|e| e.peer)
}

/// Arm, or move, the socket's one-shot deadline `delay_ms` from now. Never
/// keeps the loop alive on its own. Its expiry is delivered as `NET_TIMER`.
///
/// # Safety
/// See [`bind`].
pub unsafe fn deadline_arm(
    core: *mut TransportCore,
    link: OwnerLink,
    delay_ms: u64,
) -> NetResult<()> {
    let (c, name) = bind(core, link, "timer")?;
    with_driver(|driver| {
        let at = driver.now() + std::time::Duration::from_millis(delay_ms);
        if let Some(timer) = c.deadline {
            if driver.timer_reset(timer, at) {
                census::note_timer_reset();
                return Ok(());
            }
            // Fired (its expiry not yet dispatched) or closing: replace it.
            // Its `Closed` releases its ref; a pending expiry no longer
            // matches `deadline` and is dropped.
            c.deadline = None;
            if driver.close(timer, name.token(OP_TIMER)).is_err() {
                release(link);
            }
        }
        let timer = driver
            .timer(at, None, name.token(OP_TIMER))
            .map_err(|e| map_error(e, "timer"))?;
        census::note_timer_create();
        let _ = driver.set_ref(timer, false);
        c.deadline = Some(timer);
        hold(link);
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Disarm the deadline but keep its handle (see the id route's `timer_park`).
///
/// # Safety
/// See [`bind`].
pub unsafe fn deadline_park(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let (c, name) = bind(core, link, "timer")?;
    let Some(timer) = c.deadline else {
        return Ok(());
    };
    with_driver(|driver| {
        if let Some(at) = driver.now().checked_add(PARK_AHEAD)
            && driver.timer_reset(timer, at)
        {
            census::note_timer_park();
            return Ok(());
        }
        c.deadline = None;
        census::note_submit(OP_TIMER);
        if driver.close(timer, name.token(OP_TIMER)).is_err() {
            release(link);
        }
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Cancel the deadline. Idempotent.
///
/// # Safety
/// See [`bind`].
pub unsafe fn deadline_cancel(core: *mut TransportCore, link: OwnerLink) -> NetResult<()> {
    let (c, name) = bind(core, link, "timer")?;
    let Some(timer) = c.deadline.take() else {
        return Ok(());
    };
    with_driver(|driver| {
        census::note_submit(OP_TIMER);
        if driver.close(timer, name.token(OP_TIMER)).is_err() {
            release(link);
        }
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

// ── Write queue on a core (the id route's `write_queue`, per socket) ────────

fn total_queued(c: &TransportCore) -> usize {
    c.entry.as_ref().map_or(0, |e| e.queued) + c.backlog.bytes.len()
}

/// Caller writes a backlog flush could not hand to the driver.
struct Failure {
    error: NodeError,
    users: Vec<u64>,
}

unsafe fn accept_write(
    driver: &mut turnloop::Loop,
    c: &mut TransportCore,
    name: Name,
    link: OwnerLink,
    bytes: write_queue::Bytes<'_>,
    user: u64,
) -> NetResult<usize> {
    let retrying = c.plan.as_ref().is_some_and(|p| p.retrying);
    match c.entry.as_mut() {
        Some(entry) if !retrying => {
            if entry.listener || entry.closing {
                return Err(bad("write"));
            }
            let waiting = !c.backlog.is_idle();
            if !entry.connecting && !waiting && entry.inflight < MAX_INFLIGHT_WRITES {
                let len = bytes.len();
                let eager = write_queue::submit_bytes_eager(driver, name, entry, bytes)
                    .map_err(|e| map_error(e, "write"))?;
                let posted = matches!(eager, Eager::Whole)
                    && post_whole(driver, entry, name, link).map_err(|e| map_error(e, "write"))?;
                let sent = match eager {
                    Eager::Whole => len,
                    Eager::Part(sent) => sent,
                };
                entry.writes.push_back(PendingWrite {
                    user,
                    len,
                    sent,
                    sync: sent == len,
                    posted,
                    last: true,
                });
            } else {
                if c.backlog.shutdown.is_some() {
                    return Err(bad("write"));
                }
                c.backlog.push(bytes.into_rest(0), user);
            }
        }
        // Resolving, or between two attempts of a plan.
        _ if c.plan.is_some() => {
            if c.backlog.shutdown.is_some() {
                return Err(bad("write"));
            }
            c.backlog.push(bytes.into_rest(0), user);
        }
        _ => return Err(not_found("write")),
    }
    Ok(total_queued(c))
}

unsafe fn accept_shutdown(
    driver: &mut turnloop::Loop,
    c: &mut TransportCore,
    name: Name,
    link: OwnerLink,
    user: u64,
) -> NetResult<()> {
    let retrying = c.plan.as_ref().is_some_and(|p| p.retrying);
    let deferred = match c.entry.as_ref() {
        Some(_) if retrying => true,
        Some(entry) if entry.listener || entry.closing => return Err(bad("shutdown")),
        Some(entry) => entry.connecting,
        None if c.plan.is_some() => true,
        None => return Err(not_found("shutdown")),
    };
    if c.backlog.shutdown.is_some() {
        return Err(bad("shutdown"));
    }
    c.backlog.shutdown = Some(user);
    if deferred {
        return Ok(());
    }
    match flush(driver, c, name, link, true) {
        Some(failure) => Err(failure.error),
        None => Ok(()),
    }
}

/// Hand the backlog (and a deferred shutdown) to the driver if the socket can
/// take it now; `force` ignores the in-flight cap.
unsafe fn flush(
    driver: &mut turnloop::Loop,
    c: &mut TransportCore,
    name: Name,
    link: OwnerLink,
    force: bool,
) -> Option<Failure> {
    let entry = c.entry.as_mut()?;
    if entry.connecting || entry.closing {
        return None;
    }
    let backlog = &mut c.backlog;
    let mut failure = None;
    if !backlog.writes.is_empty() {
        if !force && entry.inflight >= MAX_INFLIGHT_WRITES {
            return None;
        }
        let bytes = std::mem::take(&mut backlog.bytes);
        let mut writes = std::mem::take(&mut backlog.writes);
        let bytes = write_queue::Bytes {
            head: &[],
            body: bytes.into(),
        };
        let submitted = write_queue::submit_bytes_eager(driver, name, entry, bytes).and_then(
            |eager| match eager {
                Eager::Whole => Ok((usize::MAX, unsafe {
                    post_whole(driver, entry, name, link)
                }?)),
                Eager::Part(sent) => Ok((sent, false)),
            },
        );
        match submitted {
            Ok((mut sent, posted)) => {
                // The kernel took a prefix: it belongs to the oldest writes.
                for w in writes.iter_mut() {
                    w.sent = w.len.min(sent);
                    sent -= w.sent;
                    w.posted = posted;
                }
                if let Some(tail) = writes.last_mut() {
                    tail.last = true;
                }
                entry.writes.extend(writes);
            }
            Err(e) => {
                let mut users: Vec<u64> = writes.iter().map(|w| w.user).collect();
                users.extend(backlog.shutdown.take());
                failure = Some(Failure {
                    error: map_error(e, "write"),
                    users,
                });
            }
        }
    }
    #[cfg(windows)]
    if failure.is_none()
        && backlog.shutdown.is_some()
        && entry.inflight > 0
        && windows_pipe::is_pipe(driver, entry)
    {
        return None;
    }
    if failure.is_none()
        && let Some(user) = backlog.shutdown.take()
    {
        match write_queue::submit_shutdown(driver, name, entry, user) {
            // A Windows pipe drain is a job, not a handle operation: it
            // holds its own ref until its terminal result.
            Ok(true) => hold(link),
            Ok(false) => {}
            Err(e) => {
                failure = Some(Failure {
                    error: map_error(e, "shutdown"),
                    users: vec![user],
                })
            }
        }
    }
    failure
}

/// [`flush`] from a completion; a refused flush is reported like a failed
/// write.
unsafe fn flush_after(link: OwnerLink, force: bool) {
    let Some(c) = core_of(link) else {
        return;
    };
    let route = c.route;
    let name = Name::Link {
        route,
        cell: link.as_raw(),
    };
    let failure = with_driver(|driver| flush(driver, c, name, link, force)).flatten();
    if let Some(failure) = failure {
        let queued = core_of(link).map_or(0, |c| total_queued(c));
        report_error(route, link, &failure.users, queued, failure.error, false);
    }
}

/// The kernel took a write whole and no driver write carries it: node's
/// `onwrite` for a synchronous write defers `afterWrite` with
/// `process.nextTick`, queued inside the caller's `write()`, so its `Wrote`
/// comes from that tick, before ticks queued after the write and before the
/// loop's next phase. One tick per socket at a time retires every such write
/// in front. Returns whether the write is posted.
unsafe fn post_whole(
    _driver: &mut turnloop::Loop,
    entry: &mut Entry,
    _name: Name,
    link: OwnerLink,
) -> Result<bool, Error> {
    if entry.posted {
        return Ok(true);
    }
    // The tick's ref: its completion dereferences the cell.
    hold(link);
    entry.posted = true;
    let tick = crate::closure::js_closure_alloc(crate::fn_info!(posted_tick, 0), 1);
    crate::closure::js_closure_set_capture_f64(tick, 0, link.as_raw() as f64);
    crate::builtins::js_queue_next_tick(tick as i64);
    Ok(true)
}

extern "C" fn posted_tick(
    c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let link = OwnerLink::of_token(crate::closure::js_closure_get_capture_f64(c, 0) as usize);
    unsafe { complete_posted(link) };
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// The completion of writes the kernel took whole (`post_whole`). A retire
/// may already have reported them; then nothing is left.
unsafe fn complete_posted(link: OwnerLink) {
    if let Some(c) = core_of(link) {
        let route = c.route;
        if let Some(entry) = c.entry.as_mut() {
            entry.posted = false;
            // Detach the entire posted prefix before a callback can queue another write.
            if let Some(first) = pop_posted(entry) {
                if entry.writes.front().is_some_and(|w| w.posted) {
                    let mut retired = vec![first];
                    retire_posted(entry, &mut retired);
                    emit_wrote(route, link, &retired);
                } else {
                    emit_wrote(route, link, &[first]);
                }
            }
        }
        if let Some(c) = core_of(link) {
            with_driver(|driver| settle_ref(driver, c));
        }
    }
    release(link);
}

/// One retired caller write: `(user, len, the part of len the driver wrote,
/// sync, posted)`.
type Retired = (u64, usize, usize, bool, bool);

fn pop_posted(entry: &mut Entry) -> Option<Retired> {
    if !entry.writes.front()?.posted {
        return None;
    }
    let w = entry.writes.pop_front()?;
    Some((w.user, w.len, 0, w.sync, true))
}

/// Pop the posted writes now in front: the kernel took them whole, and they
/// complete before anything written after them.
fn retire_posted(entry: &mut Entry, retired: &mut Vec<Retired>) {
    while let Some(write) = pop_posted(entry) {
        retired.push(write);
    }
}

/// Retire the caller writes one driver write (or shutdown) covered, oldest
/// first, with the posted writes in front of and right behind them.
fn retire(c: &mut TransportCore, op_class: u64) -> Vec<Retired> {
    let Some(entry) = c.entry.as_mut() else {
        return Vec::new();
    };
    if op_class == OP_WRITE {
        entry.inflight = entry.inflight.saturating_sub(1);
    }
    let mut retired = Vec::new();
    retire_posted(entry, &mut retired);
    while let Some(w) = entry.writes.pop_front() {
        entry.queued = entry.queued.saturating_sub(w.len - w.sent);
        retired.push((w.user, w.len, w.len - w.sent, w.sync, false));
        if w.last {
            break;
        }
    }
    retire_posted(entry, &mut retired);
    retired
}

/// Report retired writes that completed: one `Wrote` each, with the socket's
/// queued bytes as they stand now.
unsafe fn emit_wrote(route: u8, link: OwnerLink, retired: &[Retired]) {
    let id = link.as_raw() as i64;
    let queued = core_of(link).map_or(0, |c| total_queued(c));
    for &(user, len, _, sync, _) in retired {
        let mut wrote = NetCompletion::wrote(id, user, len, queued).linked();
        if sync {
            wrote.flags |= sink::NET_FLAG_SYNC_WRITE;
        }
        sink::emit(route, wrote);
    }
}

fn report_error(
    route: u8,
    link: OwnerLink,
    users: &[u64],
    queued: usize,
    error: NodeError,
    terminal: bool,
) {
    let id = link.as_raw() as i64;
    let mut reported = false;
    for &user in users.iter().filter(|&&user| user != 0) {
        sink::emit(
            route,
            NetCompletion::error(id, user, queued, error, terminal).linked(),
        );
        reported = true;
    }
    if !reported {
        sink::emit(
            route,
            NetCompletion::error(id, 0, queued, error, terminal).linked(),
        );
    }
}

// ── Dispatch ────────────────────────────────────────────────────────────────

/// Route one link-token completion. Called by `super::dispatch` after the
/// turn, outside every loop borrow, so a sink may run JS and submit.
pub(super) fn dispatch(completion: Completion) {
    let (route, op, cell) = link_parts(completion.token);
    census::note_completion(op);
    if cell == 0 {
        // LINK_NULL: a close nobody waits on.
        return;
    }
    if TEARDOWN.with(Cell::get) && !sabotage("teardown_dispatch") {
        // Never dereference a token once the thread is going away.
        #[cfg(test)]
        DISCARDED.with(|n| n.set(n.get() + 1));
        return;
    }
    let link = OwnerLink::of_token(cell);
    // SAFETY: a ref held for this completion's resource keeps the cell alive
    // (rule 2); a finalized cell answers None and is never touched again.
    if unsafe { np::link_event_owner(link) }.is_none() {
        census::note_no_entry();
        return;
    }
    let Completion {
        result,
        terminal,
        op: op_id,
        handle,
        ..
    } = completion;
    // SAFETY: as above, for every helper below.
    unsafe {
        match op {
            OP_TIMER => dispatch_timer(link, handle, result),
            OP_ATTEMPT => dispatch_attempt_timer(link, handle, result),
            OP_ABANDON => {
                if matches!(result, OpResult::Closed) {
                    release(link);
                }
            }
            OP_RESOLVE => dispatch_resolve(link, op_id, terminal, result),
            #[cfg(windows)]
            OP_PIPE_EOF => dispatch_pipe_eof(link, handle, result),
            #[cfg(windows)]
            OP_PIPE_DRAIN => dispatch_pipe_drain(link, op_id, terminal, result),
            _ => {
                hold(link);
                dispatch_stream(route, op, op_id, link, handle, terminal, result);
                if let Some(c) = core_of(link) {
                    with_driver(|driver| settle_ref(driver, c));
                }
                release(link);
            }
        }
    }
}

unsafe fn dispatch_timer(link: OwnerLink, handle: Option<Handle>, result: OpResult) {
    census::note_timer_result(&result);
    match result {
        OpResult::Timer => {
            let Some(c) = core_of(link) else {
                return;
            };
            let (Some(timer), true) = (handle, c.deadline == handle) else {
                // Replaced or cancelled before this expiry was dispatched;
                // whoever did so closed the handle.
                return;
            };
            c.deadline = None;
            let listener = c.entry.as_ref().is_some_and(|entry| entry.listener);
            let route = c.route;
            let name = Name::Link {
                route,
                cell: link.as_raw(),
            };
            // A fired one-shot keeps its handle until closed; the `Closed`
            // releases the deadline's ref.
            let closed = with_driver(|driver| driver.close(timer, name.token(OP_TIMER)).is_ok());
            if closed != Some(true) {
                release(link);
            }
            if listener {
                accept_retry::resume(c, link);
                return;
            }
            sink::emit(route, NetCompletion::timer(link.as_raw() as i64).linked());
        }
        OpResult::Closed => release(link),
        _ => {}
    }
}

unsafe fn dispatch_resolve(link: OwnerLink, op_id: Option<OpId>, terminal: bool, result: OpResult) {
    let current = core_of(link).filter(|c| {
        c.plan
            .as_ref()
            .is_some_and(|p| p.op.is_some() && p.op == op_id)
            || (c.plan.is_some() && sabotage("plan_check"))
    });
    match result {
        OpResult::Resolved(addresses) => {
            if let Some(c) = current {
                let text = addresses
                    .iter()
                    .map(|a| a.ip().to_string())
                    .collect::<Vec<_>>();
                let route = c.route;
                let Some(plan) = c.plan.as_mut() else {
                    return finish_resolve(link, terminal);
                };
                plan.op = None;
                plan.remaining = addresses.into_iter().collect();
                let plan_id = plan.incarnation;
                sink::emit(
                    route,
                    NetCompletion::lookup(link.as_raw() as i64, &text.join("\n")).linked(),
                );
                // A 'lookup' listener may destroy or reconnect the socket; a new
                // connect either resolves again or already owns a handle.
                let same_plan = core_of(link).is_some_and(|c| {
                    c.entry.is_none()
                        && c.plan
                            .as_deref()
                            .is_some_and(|plan| plan.incarnation == plan_id && plan.op.is_none())
                });
                if same_plan {
                    attempt_next_address(link);
                }
            }
        }
        OpResult::Err(err) => {
            if let Some(c) = current {
                c.plan = None;
                c.backlog = Backlog::default();
                let route = c.route;
                let mut mapped = map_error(err, "getaddrinfo");
                // libuv (and so node) reports any failed lookup as ENOTFOUND.
                mapped.code = "ENOTFOUND";
                sink::emit(
                    route,
                    NetCompletion::error(link.as_raw() as i64, 0, 0, mapped, true).linked(),
                );
            }
        }
        OpResult::Cancelled | OpResult::Stopped => {
            if let Some(c) = current {
                c.plan = None;
                c.backlog = Backlog::default();
            }
        }
        _ => {}
    }
    finish_resolve(link, terminal);
}

unsafe fn finish_resolve(link: OwnerLink, terminal: bool) {
    if terminal {
        release(link);
    }
}

/// An empty read result of `handle` on `link`, as a turn reports one.
#[cfg(test)]
pub(crate) fn read_result_for_test(link: OwnerLink, route: u8, handle: Handle) -> Completion {
    Completion {
        token: link_token(route, OP_READ, link.as_raw()),
        op: None,
        handle: Some(handle),
        terminal: false,
        result: OpResult::Read { n: 0, lease: None },
    }
}

/// Inspect a resolve incarnation in acceptance tests.
///
/// # Safety
/// `cell` is a live transport payload cell on this thread.
#[cfg(any(test, feature = "native-payload-test-census"))]
pub unsafe fn pending_resolve_for_test(cell: usize) -> Option<OpId> {
    core_of(OwnerLink::of_token(cell)).and_then(|core| core.plan.as_ref().and_then(|plan| plan.op))
}

/// Replay a resolve completion in acceptance tests. Nonterminal: the real
/// driver completion still owns its ref.
///
/// # Safety
/// As [`pending_resolve_for_test`].
#[cfg(any(test, feature = "native-payload-test-census"))]
pub unsafe fn replay_resolve_for_test(cell: usize, op: OpId, addresses: Vec<SocketAddr>) {
    dispatch_resolve(
        OwnerLink::of_token(cell),
        Some(op),
        false,
        OpResult::Resolved(addresses),
    );
}

/// A restarted read's operation survives the stopped one's last completion.
fn clear_op(c: &mut TransportCore, op_class: u64, op_id: Option<OpId>) {
    if let Some(entry) = c.entry.as_mut() {
        match op_class {
            OP_ACCEPT => entry.accept_op = None,
            OP_READ if entry.read_op == op_id => entry.read_op = None,
            _ => {}
        }
    }
}

fn close_null(conn: Handle) {
    let _ = with_driver(|driver| driver.close(conn, LINK_NULL));
}

unsafe fn dispatch_stream(
    route: u8,
    op: u64,
    op_id: Option<OpId>,
    link: OwnerLink,
    handle: Option<Handle>,
    terminal: bool,
    result: OpResult,
) {
    let id = link.as_raw() as i64;
    match result {
        OpResult::Closed => {
            let mut route = route;
            let mut retry = false;
            let mut stale = false;
            if let Some(c) = current(link, handle) {
                route = c.route;
                c.entry = None;
                match c.plan.as_mut() {
                    Some(plan) if plan.retrying => {
                        plan.retrying = false;
                        retry = true;
                    }
                    _ => {
                        c.plan = None;
                        c.backlog = Backlog::default();
                    }
                }
            } else if let Some(c) = core_of(link) {
                route = c.route;
                stale = true;
            }
            if retry {
                // A failed attempt's handle, not the socket the caller sees.
                attempt_next_address(link);
            } else if !handle.is_some_and(|h| {
                closing::mark_closed(closing::Owner::Cell(link.as_raw()), h, stale)
            }) {
                // A `Closed` no close queued still belongs to the phase.
                hold(link);
                closing::queue_closed(closing::Owner::Cell(link.as_raw()), route, handle, stale);
            }
            for _ in 0..defer_eof::purge(defer_eof::Key::Link(link.as_raw()), handle) {
                release(link);
            }
            // The handle's ref, taken at install. Last: the sink ran with the
            // cell pinned.
            release(link);
        }
        OpResult::Accepted { conn, peer } => accepted(link, handle, conn, Some(peer)),
        #[cfg(unix)]
        OpResult::HandleReceived { handle: conn } => {
            use std::os::fd::BorrowedFd;
            let Some(c) = current(link, handle) else {
                close_null(conn);
                return;
            };
            let entry = c.entry.as_mut().expect("current listener has its handle");
            entry.accept_op = None;
            accept_retry::resume(c, link);
            let peer = with_driver(|driver| {
                let turnloop::RawTransport::Fd(fd) = driver.raw_transport(conn).ok()? else {
                    return None;
                };
                // SAFETY: the driver owns this connected socket throughout getsockname/getpeername.
                let fd = unsafe { BorrowedFd::borrow_raw(fd) };
                socket2::SockRef::from(&fd).peer_addr().ok()?.as_socket()
            })
            .flatten();
            accepted(link, handle, conn, peer);
        }
        OpResult::PipeAccepted { conn } => accepted(link, handle, conn, None),
        OpResult::Connected => {
            let Some(c) = current(link, handle) else {
                return;
            };
            if c.plan.as_ref().is_some_and(|plan| plan.retrying) {
                // Its timer abandoned this attempt; the handle is closing.
                return;
            }
            disarm_attempt_timer(c, link);
            let route = c.route;
            let local =
                handle.and_then(|h| with_driver(|driver| driver.local_addr(h).ok()).flatten());
            if let Some(entry) = c.entry.as_mut() {
                entry.local = local;
                entry.connecting = false;
            }
            c.plan = None;
            sink::emit(route, NetCompletion::connect(id).linked());
            // Writes (and an `end()`) issued while connecting go out now.
            flush_after(link, true);
        }
        OpResult::Read { n, lease } => {
            let Some(c) = current(link, handle) else {
                return;
            };
            let route = c.route;
            #[cfg(windows)]
            {
                let name = Name::Link {
                    route,
                    cell: link.as_raw(),
                };
                if let Some(entry) = c.entry.as_mut()
                    && entry.pipe_eof_timer.is_some()
                {
                    let created = with_driver(|driver| windows_pipe::arm_eof(driver, name, entry));
                    if matches!(created, Some(Ok(true))) {
                        hold(link);
                    }
                }
            }
            let bytes = lease.as_ref().map(|l| l.as_slice()).unwrap_or(&[]);
            debug_assert!(bytes.len() == n || lease.is_none());
            if n != 0 {
                defer_eof::note_data(defer_eof::Key::Link(link.as_raw()));
            }
            let failed = c.entry.as_ref().is_some_and(|e| e.failed.is_some());
            sink::emit(route, NetCompletion::data(id, bytes).linked());
            drop(lease);
            if failed {
                report_failed_write(link, handle);
            }
        }
        OpResult::Eof => {
            let Some(c) = current(link, handle) else {
                return;
            };
            let route = c.route;
            if let Some(entry) = c.entry.as_mut() {
                #[cfg(windows)]
                {
                    let name = Name::Link {
                        route,
                        cell: link.as_raw(),
                    };
                    let _ = with_driver(|driver| windows_pipe::cancel_eof(driver, name, entry));
                }
                entry.eof = true;
                // A stopped read's EOF ends a read restarted behind it.
                if let Some(restarted) = entry.read_op.take().filter(|&id| Some(id) != op_id) {
                    let _ = with_driver(|driver| driver.cancel(restarted));
                }
            }
            if report_failed_write(link, handle) {
                return;
            }
            if defer_eof::park(defer_eof::Key::Link(link.as_raw()), route, handle) {
                // Pins the cell until the parked EOF is delivered or dropped.
                hold(link);
            } else {
                sink::emit(route, NetCompletion::eof(id).linked());
            }
        }
        OpResult::Wrote(n) => {
            let Some(c) = current(link, handle) else {
                return;
            };
            let route = c.route;
            let retired = retire(c, OP_WRITE);
            debug_assert!(
                retired.is_empty() || retired.iter().map(|r| r.2).sum::<usize>() == n,
                "a write completes its whole buffer"
            );
            // Node's `onwrite`: the completion first writes the buffered
            // chunks (whatever the kernel takes now completes synchronously),
            // and `afterWrite` then decides `'drain'` on what is left. So every
            // retired write reports the length after that flush (perry#9493).
            flush_after(link, false);
            emit_wrote(route, link, &retired);
        }
        OpResult::Posted(_) => complete_posted(link),
        OpResult::Shutdown => {
            let Some(c) = current(link, handle) else {
                return;
            };
            let route = c.route;
            let (written, shut): (Vec<Retired>, Vec<Retired>) =
                retire(c, OP_SHUTDOWN).into_iter().partition(|r| r.4);
            emit_wrote(route, link, &written);
            let user = shut.first().map_or(0, |r| r.0);
            sink::emit(route, NetCompletion::shutdown(id, user).linked());
        }
        OpResult::Err(err) if op == OP_ACCEPT => {
            accept_retry::accept_failed(link, handle, map_error(err, "accept"), terminal);
        }
        OpResult::Err(err) => {
            let Some(c) = current(link, handle) else {
                return;
            };
            let route = c.route;
            let (written, failed): (Vec<Retired>, Vec<Retired>) =
                if op == OP_WRITE || op == OP_SHUTDOWN {
                    retire(c, op).into_iter().partition(|r| r.4)
                } else {
                    Default::default()
                };
            let users: Vec<u64> = failed.into_iter().map(|r| r.0).collect();
            if !written.is_empty() {
                // The kernel took these whole before the failing write.
                emit_wrote(route, link, &written);
            }
            let Some(c) = current(link, handle) else {
                return;
            };
            if terminal {
                clear_op(c, op, op_id);
            }
            if op == OP_READ && report_failed_write(link, handle) {
                return;
            }
            let Some(c) = current(link, handle) else {
                return;
            };
            let queued = total_queued(c);
            let mapped = map_error(err, syscall_for(op));
            if op == OP_CONNECT && connect_failed(c, link, mapped) {
                return;
            }
            let entry = c
                .entry
                .as_mut()
                .filter(|_| op == OP_WRITE || op == OP_SHUTDOWN);
            let users = match entry {
                Some(entry) => {
                    with_driver(|driver| hold_failure(driver, entry, op, users, mapped)).flatten()
                }
                None => Some(users),
            };
            if let Some(users) = users {
                report_error(route, link, &users, queued, mapped, terminal);
            }
        }
        OpResult::Cancelled | OpResult::Stopped => {
            if let Some(c) = current(link, handle) {
                clear_op(c, op, op_id);
                if op == OP_WRITE || op == OP_SHUTDOWN {
                    retire(c, op);
                }
                if op == OP_READ {
                    report_failed_write(link, handle);
                }
            }
        }
        _ => {}
    }
}

/// Report the failed write the socket holds back, when nothing is left to read.
unsafe fn report_failed_write(link: OwnerLink, handle: Option<Handle>) -> bool {
    let Some(c) = current(link, handle) else {
        return false;
    };
    let due = |entry| with_driver(|driver| due_failure(driver, entry)).flatten();
    let Some(failed) = c.entry.as_mut().and_then(due) else {
        return false;
    };
    let (route, queued) = (c.route, total_queued(c));
    report_error(route, link, &failed.users, queued, failed.error, true);
    true
}

/// Deliver an EOF `defer_eof` parked, if the incarnation that read it is
/// still installed, then drop the ref the park took.
///
/// # Safety
/// The parked EOF's ref pins `link`'s cell.
pub(super) unsafe fn deliver_parked_eof(link: OwnerLink, handle: Option<Handle>) {
    if !TEARDOWN.with(Cell::get)
        && np::link_event_owner(link).is_some()
        && let Some(c) = current(link, handle)
    {
        let route = c.route;
        sink::emit(route, NetCompletion::eof(link.as_raw() as i64).linked());
    }
    release(link);
}

/// The payload cell a link completion names.
pub(crate) fn link_cell(completion: &Completion) -> Option<usize> {
    owns(completion.token).then(|| link_parts(completion.token).2)
}

/// Whether `completion` is the `Closed` of a handle [`close`] queued.
pub(super) fn is_queued_close(completion: &Completion) -> bool {
    let (_, op, cell) = link_parts(completion.token);
    owns(completion.token)
        && op == OP_CLOSE
        && matches!(completion.result, OpResult::Closed)
        && completion
            .handle
            .is_some_and(|h| closing::awaits(closing::Owner::Cell(cell), h))
}

/// Whether `earlier`, staged ahead of the queued `closed` of its cell, is
/// dispatched with it: a terminal acknowledgement, or a result of the closed
/// handle that no longer reaches the binding.
pub(super) fn retires_with(earlier: &Completion, closed: &Completion) -> bool {
    if matches!(
        earlier.result,
        OpResult::Closed | OpResult::Cancelled | OpResult::Stopped
    ) {
        return true;
    }
    let link = OwnerLink::of_token(link_parts(earlier.token).2);
    earlier.handle.is_some()
        && earlier.handle == closed.handle
        // SAFETY: the queued close's ref pins the cell.
        && unsafe { current(link, earlier.handle) }.is_none()
}

/// Deliver a `Closed` the close-callbacks phase owed, building its event.
/// Callback context belongs to the closing incarnation even if the owner
/// already has a new payload, so the handle's parts go with it; a resolving
/// connect's carries none. When the binding released the payload with the
/// close, any payload on the cell now is a newer incarnation.
///
/// # Safety
/// The queued ref pins `link`'s cell; this call releases it.
pub(super) unsafe fn deliver_closed(
    link: OwnerLink,
    route: u8,
    handle: Option<Handle>,
    released: bool,
    stale: bool,
) {
    if !TEARDOWN.with(Cell::get) && np::link_event_owner(link).is_some() {
        let mut event = NetCompletion::closed(link.as_raw() as i64).linked();
        let parts = handle.map(handle_parts);
        if let Some(parts) = parts.as_ref() {
            event.flags |= sink::NET_FLAG_HANDLE_PARTS;
            event.data = parts.as_ptr().cast();
            event.len = std::mem::size_of_val(parts);
        }
        let stale = stale || released && core_of(link).is_some();
        if stale && !sabotage("stale_closed_flag") {
            event.flags |= sink::NET_FLAG_STALE;
        }
        sink::emit(route, event);
    }
    release(link);
}

/// Drop the ref of an EOF `defer_eof` parked, or of a `Closed` `closing`
/// queued, that will never be delivered.
///
/// # Safety
/// As [`deliver_parked_eof`].
pub(super) unsafe fn release_parked_eof(cell: usize) {
    release(OwnerLink::of_token(cell));
}

unsafe fn accepted(
    link: OwnerLink,
    handle: Option<Handle>,
    conn: Handle,
    peer: Option<SocketAddr>,
) {
    let Some(c) = current(link, handle) else {
        // A stale listener's connection: nobody can own it.
        close_null(conn);
        return;
    };
    let route = c.route;
    let mut slot = AcceptSlot {
        conn: Some(conn),
        peer,
    };
    let completion = NetCompletion::accept(
        link.as_raw() as i64,
        &mut slot as *mut AcceptSlot as i64,
        peer,
    );
    sink::emit(route, completion.linked());
    if let Some(conn) = slot.conn.take() {
        // The sink refused (or could not allocate) the connection.
        close_null(conn);
    }
}

#[cfg(windows)]
unsafe fn dispatch_pipe_eof(link: OwnerLink, handle: Option<Handle>, result: OpResult) {
    match result {
        OpResult::Timer => {
            let Some(c) = core_of(link) else {
                return;
            };
            let live = c
                .entry
                .as_ref()
                .is_some_and(|e| !e.closing && e.pipe_eof_timer == handle);
            if !live {
                return;
            }
            let route = c.route;
            let name = Name::Link {
                route,
                cell: link.as_raw(),
            };
            sink::emit(route, NetCompletion::eof(link.as_raw() as i64).linked());
            close_stream(link, name);
        }
        // The EOF timer handle's own `Closed`: its ref.
        OpResult::Closed => release(link),
        _ => {}
    }
}

#[cfg(windows)]
unsafe fn dispatch_pipe_drain(
    link: OwnerLink,
    op_id: Option<OpId>,
    terminal: bool,
    result: OpResult,
) {
    let live = core_of(link).and_then(|c| {
        let route = c.route;
        c.entry
            .as_ref()
            .is_some_and(|e| !e.closing && e.pipe_drain == op_id)
            .then_some(route)
    });
    if let Some(route) = live {
        let name = Name::Link {
            route,
            cell: link.as_raw(),
        };
        match result {
            OpResult::Blocking(_) => {
                let Some(c) = core_of(link) else {
                    return;
                };
                if let Some(entry) = c.entry.as_mut() {
                    entry.pipe_drain = None;
                }
                let user = retire(c, OP_SHUTDOWN).first().map_or(0, |r| r.0);
                sink::emit(
                    route,
                    NetCompletion::shutdown(link.as_raw() as i64, user).linked(),
                );
                let armed = core_of(link)
                    .and_then(|c| c.entry.as_mut())
                    .and_then(|entry| {
                        with_driver(|driver| windows_pipe::arm_eof(driver, name, entry))
                    });
                match armed {
                    Some(Ok(true)) => hold(link),
                    Some(Ok(false)) => {}
                    _ => {
                        sink::emit(route, NetCompletion::eof(link.as_raw() as i64).linked());
                        close_stream(link, name);
                    }
                }
            }
            OpResult::Err(error) => {
                let users: Vec<u64> = core_of(link)
                    .map(|c| retire(c, OP_SHUTDOWN).into_iter().map(|r| r.0).collect())
                    .unwrap_or_default();
                report_error(route, link, &users, 0, map_error(error, "shutdown"), true);
                close_stream(link, name);
            }
            _ => {}
        }
        if let Some(c) = core_of(link) {
            with_driver(|driver| settle_ref(driver, c));
        }
    }
    if terminal {
        release(link);
    }
}

/// The runtime's own close of a stream (a Windows pipe's EOF): the handle
/// stays in the core, closing, and its `Closed` is delivered as the close.
#[cfg(windows)]
unsafe fn close_stream(link: OwnerLink, name: Name) {
    let Some(c) = core_of(link) else {
        return;
    };
    let route = c.route;
    let Some(entry) = c.entry.as_mut() else {
        return;
    };
    if entry.closing {
        return;
    }
    entry.closing = true;
    let _ = with_driver(|driver| windows_pipe::cancel_eof(driver, name, entry));
    if let Some(op) = entry.pipe_drain.take() {
        let _ = with_driver(|driver| driver.cancel(op));
    }
    census::note_submit(OP_CLOSE);
    let handle = entry.handle;
    // The close is owed even when the stream is `unref()`'d.
    let _ = with_driver(|driver| settle_ref(driver, c));
    if with_driver(|driver| driver.close(handle, name.token(OP_CLOSE)).is_ok()) == Some(true) {
        // The binding keeps this payload until the `Closed` is delivered.
        if closing::queue(link, route, Some(handle), false) {
            hold(link);
        }
    }
}

// ── The core as an ABI value ────────────────────────────────────────────────

/// Construct a core in place (perry-ffi's `TransportCore::new`).
///
/// # Safety
/// `core` is writable for `TRANSPORT_CORE_WORDS` words, 8-aligned.
pub(super) unsafe fn core_init(core: *mut TransportCore, route: u8) {
    // GC_STORE_AUDIT(POINTER_FREE): a binding's payload memory on the Rust
    // heap (or its stack); a TransportCore holds no GC reference.
    std::ptr::write(core, TransportCore::new(route));
}

/// Drop a core in place (perry-ffi's `Drop for TransportCore`).
///
/// # Safety
/// `core` was initialized by [`core_init`] and is not used afterwards.
pub(super) unsafe fn core_drop(core: *mut TransportCore) {
    std::ptr::drop_in_place(core);
}

/// Frees memory only: a core is dropped inside a collection, at release, or
/// at thread teardown, so it never reaches the loop or any other thread-local
/// (rule 2 guarantees a swept core holds no live handle). The body exists for
/// the N7 sabotage alone and is empty in a production build.
impl Drop for TransportCore {
    fn drop(&mut self) {
        if sabotage("drop_closes") {
            // The defect the rule forbids: a Drop that releases its handle.
            let handle = self.handle();
            let _ = with_driver(|driver| {
                if let Some(handle) = handle {
                    let _ = driver.close(handle, LINK_NULL);
                }
            });
        }
    }
}
