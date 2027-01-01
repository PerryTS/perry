//! turnloop P1: Perry's stream networking on turnloop handles
//! (DESIGN §12 "P1", §5a.5, and the P1 row of the migration audit).
//!
//! P0 handed turnloop only the *wait*. P1 hands it the sockets: a TCP or local
//! listener, its multishot accept, every accepted connection, every client
//! connect, the reads, the writes, the write-side shutdown and the close all
//! become operations on the primary agent's `turnloop::Loop`. What that
//! deletes on the caller's side is one tokio task per listener, one per
//! connection, and the per-socket `mpsc` command channel those tasks selected
//! on (`perry-ext-net/src/lib.rs`'s `run_socket_task`).
//!
//! # Why the core lives here and not in the `net` binding
//!
//! The loop is per agent and thread-local, and perry-runtime owns it
//! (`event_pump/agent_loop.rs`). A binding crate is a separately linked
//! `staticlib` with no Cargo edge to perry-runtime, so it cannot hold a
//! `&mut Loop`. Everything that must touch the driver therefore lives here,
//! and the bindings reach it through the C ABI in [`abi`] (perry-ffi wraps
//! that for ext crates the same way it wraps the event pump).
//!
//! # Completion routing
//!
//! turnloop is pull-based (DESIGN D1): nothing is called from inside the
//! driver. `agent_loop` turns the loop, drains the completion buffer, and only
//! then calls [`dispatch`], which routes each completion to the *subsystem*
//! that submitted it. A subsystem registers one sink plus one id allocator
//! ([`register_sink`]); the allocator exists because an accepted connection is
//! a resource turnloop creates, and the id space it must be named in belongs
//! to the binding (`perry_ffi::reserve_handle_id_in_domain`).
//!
//! Routing needs no side table: the submission `Token` *is* the route. Its top
//! 8 bits are the operation class and its low 56 bits are the Perry-side id,
//! so a completion identifies its socket and its syscall without a lookup, and
//! a stale token from a closed socket finds no entry and is dropped.
//!
//! # GC
//!
//! **No JS heap memory is ever handed to the driver.** Reads land in
//! turnloop's own pooled buffers and are copied into JS values by the sink,
//! on the owning thread, inside the dispatch call; writes arrive as an owned
//! `Vec<u8>` the caller already copied out of the JS value (which is what
//! `perry-ext-net`'s `jsvalue_to_socket_bytes` has always done). So there is
//! no buffer to root across a collection and no pointer for a moving
//! collector to invalidate — strictly stronger than the "root from submit to
//! completion" rule in DESIGN D3, and it is the reason this module registers
//! no GC root scanner. The JS-side records (listener closures, completion
//! callbacks) stay where they are, under the binding's existing scanner.
//!
//! Exactly-once release (DESIGN D4) is what makes that safe to *state*: every
//! accepted operation ends in exactly one terminal completion, and the entry —
//! with its queued writes — is dropped only when the handle's final `Closed`
//! arrives.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::path::Path;

use turnloop::{
    Completion, Error, ErrorKind, Handle, ListenOpts, OpId, OpResult, PipeName, ReusePort, TcpOpts,
    Token, WriteBuf,
};

pub mod abi;
pub use abi::BindOptions;
pub mod census;
mod closing;
mod defer_eof;
pub(crate) mod errors;
mod sink;
pub mod transport;
#[cfg(windows)]
mod windows_pipe;
mod write_queue;

#[cfg(test)]
#[path = "tests.rs"]
pub(crate) mod tests;

pub(crate) use closing::{
    is_queued_close, pending as close_queued, ready as close_ready, run as close_phase,
};
#[cfg(unix)]
pub(crate) use defer_eof::deliver_parked_eof;
pub(crate) use defer_eof::{
    check_phase_begin, check_phase_end, deliver_due_eof, pending as eof_parked, poll_phase_begin,
};
pub use defer_eof::{check_phases, wake_at_phase};
pub use errors::{NodeError, map_error};
pub use sink::{
    MAX_LINK_ROUTES, MAX_SUBSYSTEMS, NetCompletion, SinkFn, register_link_sink, register_sink,
    sink_installed,
};
pub use transport::{TRANSPORT_CORE_WORDS, TransportCore, TransportPayload};
// P6: the completion kinds, for an in-tree subsystem. A separately linked
// binding reads them through `perry_ffi::turnloop_net`, which declares its
// own copy; perry-stdlib has a Cargo edge to this crate and must not need a
// second declaration to keep in step with.
pub use sink::{
    NET_ACCEPT, NET_ATTEMPT, NET_ATTEMPT_FAILED, NET_ATTEMPT_START, NET_ATTEMPT_TIMEOUT,
    NET_CLOSED, NET_CONNECT, NET_DATA, NET_EOF, NET_ERROR, NET_FLAG_HANDLE_PARTS, NET_FLAG_LINK,
    NET_FLAG_PLAINTEXT, NET_FLAG_STALE, NET_SHUTDOWN, NET_TIMER, NET_WROTE,
};

/// Install this service in the common pump before a binding submits work.
/// Called by the existing net installer and the C-ABI sink installers.
pub fn install() {
    crate::feature_hooks::js_runtime_install_turnloop();
    crate::event_pump::service_hooks::install_net();
}

// ── Operation classes, carried in the top 8 bits of every submission token ──
const OP_ACCEPT: u64 = 1;
const OP_READ: u64 = 2;
const OP_WRITE: u64 = 3;
const OP_SHUTDOWN: u64 = 4;
const OP_CONNECT: u64 = 5;
const OP_CLOSE: u64 = 6;
const OP_RESOLVE: u64 = 7;
/// P5: a subsystem-owned one-shot deadline (server timeouts).
const OP_TIMER: u64 = 8;
/// A link connect attempt's `autoSelectFamilyAttemptTimeout` timer.
const OP_ATTEMPT: u64 = 11;
/// The close of a racing connect's abandoned attempt handle.
const OP_ABANDON: u64 = 12;
#[cfg(windows)]
const OP_PIPE_DRAIN: u64 = 9;
#[cfg(windows)]
const OP_PIPE_EOF: u64 = 10;

/// The low 56 bits of a token hold the Perry-side id.
const ID_BITS: u32 = 56;
const ID_MASK: u64 = (1 << ID_BITS) - 1;

fn token(op: u64, id: i64) -> Token {
    debug_assert!(id > 0 && (id as u64) <= ID_MASK, "id {id} fits a token");
    Token((op << ID_BITS) | (id as u64 & ID_MASK))
}

fn token_parts(t: Token) -> (u64, i64) {
    ((t.0 >> ID_BITS), (t.0 & ID_MASK) as i64)
}

/// How a socket's submissions are named in their tokens: by the binding's id
/// (the id route, phases P1-P7), or by its payload cell (a link route,
/// NET-TRANSPORT-DESIGN). The write queue and the Windows pipe helpers serve
/// both, so they take this rather than an id.
#[derive(Clone, Copy, Debug)]
pub(super) enum Name {
    Id(i64),
    Link { route: u8, cell: usize },
}

impl Name {
    #[inline]
    fn token(self, op: u64) -> Token {
        match self {
            Name::Id(id) => token(op, id),
            Name::Link { route, cell } => transport::link_token(route, op, cell),
        }
    }
}

/// The `syscall` string Node reports for a failure of each operation class.
fn syscall_for(op: u64) -> &'static str {
    match op {
        OP_ACCEPT => "accept",
        OP_READ => "read",
        OP_WRITE => "write",
        OP_SHUTDOWN => "shutdown",
        OP_CONNECT => "connect",
        OP_CLOSE => "close",
        OP_RESOLVE => "getaddrinfo",
        OP_TIMER => "timer",
        _ => "",
    }
}

/// One write the caller handed over, still owned by the driver.
struct PendingWrite {
    /// The caller's completion token, echoed back on the `Wrote` completion.
    /// Zero means "no callback"; it is never used for routing.
    user: u64,
    len: usize,
    /// Bytes of this write the kernel took at submission (libuv's
    /// `uv_try_write`, [`write_queue::submit_bytes_eager`]); only `len - sent`
    /// went to the driver and counts in [`Entry::queued`].
    sent: usize,
    /// The kernel took the whole write when the caller wrote it (`sent ==
    /// len` on the direct path, never a backlog flush): Node's
    /// `req.async === false`, reported as [`sink::NET_FLAG_SYNC_WRITE`]. On the
    /// id route: the kernel took it, and its completion is still to come.
    sync: bool,
    /// The kernel took this write whole and no driver write carries it: its
    /// `Wrote` comes from the socket's posted completion
    /// ([`Entry::posted`]), or from the next retire that finds it in front.
    posted: bool,
    /// The final caller write covered by one driver operation. A backlog
    /// flush hands the driver many caller writes as ONE buffer, so a single
    /// `Wrote` completion retires every entry up to and including this one.
    last: bool,
}

/// How many driver write operations one socket may have outstanding.
///
/// Every `socket.write()` used to become its own driver operation. The
/// operation table is shared by every handle on the loop and bounded
/// (`agent_loop::net_config`'s `max_operations`), so one burst of small
/// writes — 40,000 × 64 bytes, perry#11106 — filled it: the 32,769th
/// submission failed `ENOMEM`, the socket was destroyed, and the close
/// cancelled every queued byte. The peer received nothing.
///
/// Node never has that shape either: libuv runs one write request per stream
/// at a time and `stream.Writable` buffers the rest, flushing them together
/// (`writev`) when the active one finishes. This mirrors it — writes that
/// arrive while one is in flight wait in the socket's [`Backlog`], and each
/// completion submits the whole backlog as one buffer.
const MAX_INFLIGHT_WRITES: usize = 1;

/// Writes (and a deferred `end()`) accepted from the caller but not yet
/// handed to the driver.
///
/// Held outside [`Entry`] so it survives a connect plan's failed attempts: a
/// write issued while `localhost` is still resolving, or while the first
/// family's attempt is failing, belongs to the connection that finally
/// succeeds (perry#11106's pre-connect sibling). Before this, a write with no
/// entry yet answered `ENOENT` and a write queued on a failed attempt was
/// cancelled with that attempt's handle.
#[derive(Default)]
struct Backlog {
    bytes: Vec<u8>,
    writes: Vec<PendingWrite>,
    /// `end()` arrived while writes were still waiting here or the socket was
    /// still connecting; the shutdown is submitted right behind them.
    shutdown: Option<u64>,
}

impl Backlog {
    fn push(&mut self, bytes: Vec<u8>, user: u64) {
        let len = bytes.len();
        if self.bytes.is_empty() {
            // The common case is a single waiting write: keep its buffer
            // rather than copying it.
            self.bytes = bytes;
        } else {
            self.bytes.extend_from_slice(&bytes);
        }
        self.writes.push(PendingWrite {
            user,
            len,
            sent: 0,
            sync: false,
            posted: false,
            last: false,
        });
    }

    fn is_idle(&self) -> bool {
        self.writes.is_empty() && self.shutdown.is_none()
    }
}

/// Everything Perry knows about one turnloop-backed socket or listener.
///
/// Deliberately holds no JS value and no GC pointer (see the module note): a
/// binding keeps its own JS-side record keyed by the same id.
struct Entry {
    handle: Handle,
    subsystem: u8,
    /// A listener answers `accept`, never `read`/`write`. Kept so a misrouted
    /// submission is rejected here instead of by the backend.
    listener: bool,
    accept_op: Option<OpId>,
    read_op: Option<OpId>,
    writes: VecDeque<PendingWrite>,
    /// Bytes handed to the driver and not yet reported written. Together with
    /// the socket's [`Backlog`] this is Node's `socket.writableLength`, and
    /// the input to its `write()` return value ([`queued_bytes`]).
    queued: usize,
    /// Driver write operations outstanding, bounded by [`MAX_INFLIGHT_WRITES`].
    inflight: usize,
    /// A completion is posted on the loop for writes the kernel took whole
    /// (one per socket at a time; it retires every such write in front).
    posted: bool,
    /// A client connect has not completed yet. Writes wait in the backlog
    /// until `Connected`, so a failed attempt cannot take them with it.
    connecting: bool,
    /// `close` was submitted; the entry survives until its `Closed` arrives.
    closing: bool,
    /// The listener receives accepted connections from the cluster primary.
    channel: bool,
    /// The peer's EOF was read; its delivery may still be parked.
    eof: bool,
    referenced: bool,
    /// The connection broke under a write, and its last bytes are still to read.
    failed: Option<Box<write_queue::FailedWrite>>,
    #[cfg(windows)]
    pipe_drain: Option<OpId>,
    #[cfg(windows)]
    pipe_eof_timer: Option<Handle>,
    local: Option<SocketAddr>,
    peer: Option<SocketAddr>,
    /// Bound path of a local listener, so the caller can unlink it on close.
    path: Option<Box<Path>>,
}

impl Entry {
    fn new(handle: Handle, subsystem: u8, listener: bool) -> Self {
        Self {
            handle,
            subsystem,
            listener,
            accept_op: None,
            read_op: None,
            writes: VecDeque::new(),
            queued: 0,
            inflight: 0,
            posted: false,
            connecting: false,
            closing: false,
            channel: false,
            eof: false,
            referenced: true,
            failed: None,
            #[cfg(windows)]
            pipe_drain: None,
            #[cfg(windows)]
            pipe_eof_timer: None,
            local: None,
            peer: None,
            path: None,
        }
    }

    /// Whether the kernel took every write handed to the driver. A shutdown
    /// handed to it counts as one that is still to go.
    fn all_sent(&self) -> bool {
        self.writes.iter().all(|w| w.sync)
    }
}

/// A client connect that is still choosing an address.
///
/// It starts with no handle at all (the hostname is still resolving), and
/// afterwards outlives each failed attempt: a name that resolves to both
/// families — `localhost` on any dual-stack host — must not fail because the
/// first family's listener does not exist. Node calls this `autoSelectFamily`
/// and has it on by default since v20; the tokio path got it free from
/// `TcpStream::connect(&str)`, which walks the whole address list.
///
/// One attempt runs at a time, each failure closing its handle before the
/// next is created. A link plan with an `attempt_timeout` is Node's
/// `internalConnectMultiple`: an attempt still pending when it expires is
/// abandoned for the next address, and every attempt is reported to the
/// binding (`NET_ATTEMPT`).
#[derive(Default)]
struct ConnectPlan {
    subsystem: u8,
    nodelay: bool,
    /// Addresses not yet attempted, in resolver order.
    remaining: std::collections::VecDeque<SocketAddr>,
    /// Set while the failed attempt's handle is being closed; its `Closed`
    /// starts the next attempt instead of reaching the binding.
    retrying: bool,
    /// The most recent failure, reported if the list runs out.
    last_error: Option<NodeError>,
    /// The pending resolve of a link-routed plan: its incarnation. A resolve
    /// completion whose op is not this one belongs to an earlier connect of
    /// the same socket and must not start an attempt. Always `None` on the id
    /// route, whose plan map already forgets a superseded plan.
    op: Option<OpId>,
    /// How long an attempt may stay pending while addresses remain.
    attempt_timeout: Option<std::time::Duration>,
    /// The pending attempt's address.
    attempt: Option<SocketAddr>,
    /// The pending attempt's `attempt_timeout` timer.
    timer: Option<Handle>,
    /// Names a link plan across sink calls that may replace it.
    incarnation: u64,
}

/// A subsystem-owned one-shot deadline (P5).
///
/// Perry's server timeouts — `keepAliveTimeout`, `headersTimeout`,
/// `requestTimeout`, a TLS handshake deadline, a lingering close — are
/// deadlines on a *connection*, not JS timers, and a binding has no way to
/// create a JS timer. Arming them here puts them in `Loop::next_deadline()`,
/// so a park that has nothing but an idle keep-alive connection still ends on
/// time instead of blocking until the peer does something.
///
/// Deliberately **unreferenced**, like the agent's JS-timer deadline: a
/// pending deadline must never keep the process alive on its own. An idle
/// connection is kept alive by its own read operation, which is the thing the
/// deadline is there to end.
struct TimerEntry {
    handle: Handle,
    subsystem: u8,
}

#[derive(Default)]
struct NetState {
    entries: HashMap<i64, Entry>,
    plans: HashMap<i64, ConnectPlan>,
    timers: HashMap<i64, TimerEntry>,
    /// Keyed like `entries`; see [`Backlog`] for why it is not a field there.
    backlogs: HashMap<i64, Backlog>,
    /// The sink refused the address that the innermost attempt asks about.
    refused: bool,
}

crate::perry_thread_local! {
    /// Per agent, like the loop itself. A socket belongs to the thread that
    /// created it; there is no cross-thread map to race on.
    static NET: RefCell<NetState> = RefCell::new(NetState::default());
}

/// Number of live turnloop-backed sockets and listeners on this thread.
///
/// The keep-alive answer a binding needs, and the assertion a test needs: a
/// "turnloop drove this workload" claim is only worth making if this was ever
/// nonzero (DESIGN §11, "a benchmark must assert its subject ran").
pub fn live_handles() -> usize {
    NET.with(|net| {
        let net = net.borrow();
        net.entries.len() + net.plans.len() + net.timers.len()
    }) + transport::outstanding()
}

/// Whether this thread can take the turnloop net path at all.
///
/// True on every thread that runs a JS agent's event loop, since turnloop P9
/// gave every agent a loop. False on a host where loop creation failed, and
/// on a second thread acting for an agent another thread already owns (a
/// host pump thread). A caller that gets `false` must keep its existing
/// transport — that is the P1 coexistence rule, and it is why the tokio
/// socket task is not deleted outright.
pub fn available() -> bool {
    crate::event_pump::net_loop_available()
}

/// Errors this module reports to its callers, before any completion exists.
pub type NetResult<T> = Result<T, NodeError>;

fn no_loop() -> NodeError {
    NodeError {
        code: "ENOTSUP",
        errno: 0,
        syscall: "",
    }
}

fn not_found(syscall: &'static str) -> NodeError {
    map_error(Error::new(ErrorKind::NotFound), syscall)
}

/// Run `f` against this agent's driver, creating a net-sized loop first.
fn with_driver<R>(f: impl FnOnce(&mut turnloop::Loop) -> R) -> Option<R> {
    #[cfg(test)]
    transport::assert_driver_access_allowed();
    crate::event_pump::with_net_driver(f)
}

// ── Submission ──────────────────────────────────────────────────────────────

/// Bind and listen on a TCP address. Synchronous, like `bind(2)`: a failure
/// here is the `EADDRINUSE` / `EACCES` the caller must surface as `'error'`.
///
/// The listener options, as a pure function of the three things a caller asks
/// for, so the mapping from argument to field is testable without a driver.
///
/// It exists because that mapping is exactly what went wrong: `perry-ext-http`
/// passed `server.noDelay` into the `reuse_port` position, which both set
/// `SO_REUSEPORT` on every HTTP listener and left `TCP_NODELAY` unset on every
/// accepted connection. Two defects, one misplaced argument, and nothing in
/// between could observe it.
///
/// `reuse_port: true` maps to [`ReusePort::Share`] and NOT to
/// [`ReusePort::Distribute`], which is the variant that sounds right and is
/// wrong. turnloop 0.1.0-alpha.6 split the old `bool` into three:
///
/// * `No` — exclusive bind.
/// * `Share` — permit the duplicate bind, promise nothing about delivery.
///   `SO_REUSEPORT` everywhere it exists: Linux, Android, macOS, the BSDs.
/// * `Distribute` — permit the duplicate bind **and** spread connections
///   across every listener holding the address. Linux/Android `SO_REUSEPORT`
///   and FreeBSD `SO_REUSEPORT_LB` only; `Unsupported` on macOS, NetBSD,
///   OpenBSD, DragonFly, Windows, WASI and the web, because none of them can
///   distribute and setting plain `SO_REUSEPORT` there would produce exactly
///   the silently-starved listener the variant exists to prevent.
///
/// `Share` is what `perry-ext-http`'s `cluster_bind.rs` already does by hand
/// (`socket.set_reuse_port(true)`), so mapping to it preserves behaviour on
/// every platform Perry ships. `Distribute` is the kernel-balanced route a
/// cluster wants, but it is an opt-in a caller must make deliberately, on a
/// platform that has it — not something to inherit from a `bool` that has
/// meant `Share` all along.
pub(crate) fn listen_opts(backlog: u32, reuse_port: bool, nodelay: bool) -> ListenOpts {
    ListenOpts {
        reuse_port: if reuse_port {
            ReusePort::Share
        } else {
            ReusePort::No
        },
        backlog,
        // turnloop 0.1.0-alpha.5 applies these to every accepted socket before
        // the `Accepted` completion reaches the host, which is where Node
        // applies `noDelay`: a *server* option (`http.createServer({ noDelay })`,
        // default true since v16.5.0) set on each incoming connection as it
        // arrives, not something a program opts into per socket afterwards.
        // Perry's own hyper path does the same by hand (`apply_accept_no_delay`
        // on every accepted stream), so leaving this at `Default` made the
        // turnloop transport the only one running with Nagle on.
        //
        // `keep_alive` stays absent: `server.keepAlive` /
        // `keepAliveInitialDelay` are wired on neither transport, and inventing
        // a default here would be a behaviour change no measurement asked for.
        accept_defaults: turnloop::AcceptDefaults {
            nodelay,
            keep_alive: None,
        },
    }
}

fn open_listener(
    driver: &mut turnloop::Loop,
    addr: SocketAddr,
    backlog: u32,
    options: BindOptions,
    nodelay: bool,
) -> NetResult<Handle> {
    // turnloop binds an IPv6 listener as the system makes it: for both families
    // on Unix, for IPv6 alone on Windows and WASI.
    #[cfg(windows)]
    if addr.is_ipv6() && !options.ipv6_only && !options.reuse_port {
        return listening_socket(addr, backlog, false, nodelay)
            .map_err(Error::from)
            .and_then(turnloop::Detached::from_socket)
            .and_then(|listener| driver.attach(listener, transport::LINK_NULL))
            .map_err(|e| map_error(e, "listen"));
    }
    #[cfg(unix)]
    if options.ipv6_only && addr.is_ipv6() {
        let socket = ipv6_only_listener(addr, backlog, options.reuse_port, nodelay)
            .map_err(|e| errors::from_os(e.raw_os_error().unwrap_or(libc::EIO), "listen"))?;
        return turnloop::Detached::from_listener_fd(socket.into())
            .and_then(|listener| driver.attach(listener, transport::LINK_NULL))
            .map_err(|e| map_error(e, "listen"));
    }
    driver
        .tcp_listen(addr, &listen_opts(backlog, options.reuse_port, nodelay))
        .map_err(|e| map_error(e, "listen"))
}

/// `IPV6_V6ONLY` must be set before the bind, and turnloop has no option for
/// it. An accepted connection takes `TCP_NODELAY` from its listener.
#[cfg(unix)]
fn ipv6_only_listener(
    addr: SocketAddr,
    backlog: u32,
    reuse_port: bool,
    nodelay: bool,
) -> std::io::Result<socket2::Socket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
    socket.set_only_v6(true)?;
    socket.set_reuse_address(true)?;
    if reuse_port {
        socket.set_reuse_port(true)?;
    }
    socket.set_tcp_nodelay(nodelay)?;
    socket.set_nonblocking(true)?;
    socket.bind(&addr.into())?;
    socket.listen(backlog.min(i32::MAX as u32) as i32)?;
    Ok(socket)
}

#[cfg(windows)]
pub(crate) fn listening_socket(
    addr: SocketAddr,
    backlog: u32,
    ipv6_only: bool,
    nodelay: bool,
) -> std::io::Result<AdoptedSocket> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{SO_EXCLUSIVEADDRUSE, SOL_SOCKET, setsockopt};

    let socket = socket2::Socket::new(
        socket2::Domain::for_address(addr),
        socket2::Type::STREAM,
        Some(socket2::Protocol::TCP),
    )?;
    if addr.is_ipv6() {
        // Fails only on a host without IPv4, where there is nothing to share.
        let _ = socket.set_only_v6(ipv6_only);
    }
    let exclusive = 1i32;
    // SAFETY: a live socket and an initialized integer option.
    let set = unsafe {
        setsockopt(
            socket.as_raw_socket() as usize,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            (&raw const exclusive).cast(),
            size_of::<i32>() as i32,
        )
    };
    if set != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // An accepted socket inherits the option from its listener.
    socket.set_tcp_nodelay(nodelay)?;
    socket.bind(&addr.into())?;
    socket.listen(backlog.min(i32::MAX as u32) as i32)?;
    Ok(socket.into())
}

/// Returns the *actual* local address, which is what `server.address()` must
/// report after a `listen(0)` ephemeral bind.
pub fn tcp_listen(
    id: i64,
    subsystem: u8,
    addr: SocketAddr,
    backlog: u32,
    options: impl Into<BindOptions>,
    nodelay: bool,
) -> NetResult<SocketAddr> {
    let options = options.into();
    with_driver(|driver| {
        let handle = open_listener(driver, addr, backlog, options, nodelay)?;
        let local = driver.local_addr(handle).unwrap_or(addr);
        let mut entry = Entry::new(handle, subsystem, true);
        entry.local = Some(local);
        NET.with(|net| net.borrow_mut().entries.insert(id, entry));
        Ok(local)
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// libuv answers a missing directory of a local endpoint with EACCES, and on
/// Windows also a name that is no pipe. A pipe with an owner denies access there.
fn pipe_listen_error(error: Error) -> NodeError {
    let error = map_error(error, "listen");
    #[cfg(unix)]
    if error.code == "ENOENT" {
        return errors::from_os(libc::EACCES, "listen");
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Networking::WinSock::{WSAEACCES, WSAEADDRINUSE};
        match error.code {
            "EINVAL" | "ENOENT" => return errors::from_os(WSAEACCES, "listen"),
            "EACCES" => return errors::from_os(WSAEADDRINUSE, "listen"),
            _ => {}
        }
    }
    error
}

/// The loop refuses a name that is no pipe before it asks Windows, where such a
/// file is no socket or is not there.
fn pipe_connect_error(error: Error, path: &Path) -> NodeError {
    let error = map_error(error, "connect");
    #[cfg(windows)]
    if error.code == "EINVAL" {
        use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
        use windows_sys::Win32::Networking::WinSock::WSAENOTSOCK;
        let os = match path.exists() {
            true => WSAENOTSOCK,
            false => ERROR_FILE_NOT_FOUND.cast_signed(),
        };
        return errors::from_os(os, "connect");
    }
    let _ = path;
    error
}

/// Bind and listen on a local endpoint: a Unix-domain socket path, or a
/// Windows named pipe (`\\.\pipe\...`). Removing a stale socket file is the
/// caller's job, as it is in Node.
pub fn pipe_listen(id: i64, subsystem: u8, path: &Path, backlog: u32) -> NetResult<()> {
    with_driver(|driver| {
        let opts = ListenOpts {
            // A UDS listener cannot share an address; turnloop reports
            // `Unsupported` for anything but `No` on a local listener.
            reuse_port: ReusePort::No,
            backlog,
            ..ListenOpts::default()
        };
        let name = PipeName(path.to_path_buf());
        let handle = driver
            .pipe_listen(&name, &opts)
            .map_err(pipe_listen_error)?;
        let mut entry = Entry::new(handle, subsystem, true);
        entry.path = Some(path.into());
        NET.with(|net| net.borrow_mut().entries.insert(id, entry));
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Start accepting. Multishot (DESIGN D4): one submission yields a completion
/// per connection until it is stopped, cancelled or errors — no resubmission
/// per accept, and no task to hold the runtime open between them.
pub fn accept_start(id: i64) -> NetResult<()> {
    with_driver(|driver| {
        NET.with(|net| {
            let mut net = net.borrow_mut();
            let entry = net
                .entries
                .get_mut(&id)
                .ok_or_else(|| not_found("accept"))?;
            if entry.accept_op.is_some() {
                return Ok(());
            }
            #[cfg(unix)]
            transport::accept_retry::reserve_descriptor();
            let op = driver
                .accept_start(entry.handle, token(OP_ACCEPT, id))
                .map_err(|e| map_error(e, "accept"))?;
            entry.accept_op = Some(op);
            census::note_submit(OP_ACCEPT);
            Ok(())
        })
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Connect a TCP client socket. The `Connected` (or error) completion arrives
/// on a later turn; nothing blocks here.
pub fn tcp_connect(id: i64, subsystem: u8, addr: SocketAddr, nodelay: bool) -> NetResult<()> {
    with_driver(|driver| {
        let handle = driver
            .tcp_connect(
                addr,
                &TcpOpts {
                    nodelay,
                    ..TcpOpts::default()
                },
                token(OP_CONNECT, id),
            )
            .map_err(|e| map_error(e, "connect"))?;
        let mut entry = Entry::new(handle, subsystem, false);
        entry.peer = Some(addr);
        entry.connecting = true;
        NET.with(|net| net.borrow_mut().entries.insert(id, entry));
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Connect a TCP client socket to `host:port`, resolving a hostname first.
///
/// An IP literal connects immediately. A name goes to `Loop::resolve`, which
/// uses the backend's own resolver where it has one and the shared blocking
/// pool otherwise — `getaddrinfo` never runs on the event-loop thread, which
/// is the property the tokio path had and a naive `to_socket_addrs()` here
/// would have silently lost.
pub fn tcp_connect_host(
    id: i64,
    subsystem: u8,
    host: &str,
    port: u16,
    nodelay: bool,
) -> NetResult<()> {
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return tcp_connect(id, subsystem, SocketAddr::new(ip, port), nodelay);
    }
    with_driver(|driver| {
        let request = turnloop::DnsRequest {
            host: host.to_string(),
            port,
        };
        driver
            .resolve(request, token(OP_RESOLVE, id))
            .map_err(|e| map_error(e, "getaddrinfo"))?;
        NET.with(|net| {
            net.borrow_mut().plans.insert(
                id,
                ConnectPlan {
                    subsystem,
                    nodelay,
                    remaining: std::collections::VecDeque::new(),
                    ..ConnectPlan::default()
                },
            )
        });
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Connect to a Unix-domain socket or a Windows named pipe.
pub fn pipe_connect(id: i64, subsystem: u8, path: &Path) -> NetResult<()> {
    with_driver(|driver| {
        let name = PipeName(path.to_path_buf());
        let handle = driver
            .pipe_connect(&name, token(OP_CONNECT, id))
            .map_err(|e| pipe_connect_error(e, path))?;
        let mut entry = Entry::new(handle, subsystem, false);
        entry.path = Some(path.into());
        entry.connecting = true;
        NET.with(|net| net.borrow_mut().entries.insert(id, entry));
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// An already-connected stream socket a host created outside the loop.
///
/// A file descriptor on Unix and a `SOCKET` on Windows — the two platforms
/// whose turnloop backend can adopt a foreign transport.
#[cfg(unix)]
pub type AdoptedSocket = std::os::fd::OwnedFd;
/// See the Unix definition.
#[cfg(windows)]
pub type AdoptedSocket = std::os::windows::io::OwnedSocket;

/// Adopt an already-connected stream socket as a connected socket on this
/// agent's loop, under the caller's `id`.
///
/// This is how a connection some *other* transport produced becomes a
/// turnloop socket: the HTTP client's raw `'upgrade'` hands its connection to
/// `node:net`, and that connection was opened by a transport that is not this
/// loop's. Before this existed the only way to keep such a stream alive was a
/// tokio socket task in the receiving binding.
///
/// The endpoints are read off the descriptor *before* it is handed over,
/// because turnloop reports addresses only for sockets it connected or
/// accepted itself.
///
/// Ownership of `socket` passes here on every outcome: a refusal — no loop on
/// this thread, a descriptor turnloop cannot classify, the handle ceiling —
/// closes it rather than handing it back, so a caller never has to decide
/// whether it still owns a descriptor.
#[cfg(any(unix, windows))]
pub fn adopt_stream(id: i64, subsystem: u8, socket: AdoptedSocket) -> NetResult<()> {
    if subsystem as usize >= sink::MAX_SUBSYSTEMS {
        return Err(map_error(Error::new(ErrorKind::InvalidInput), "adopt"));
    }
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
            .attach(detached, token(OP_READ, id))
            .map_err(|e| map_error(e, "adopt"))?;
        let mut entry = Entry::new(handle, subsystem, false);
        entry.local = local;
        entry.peer = peer;
        NET.with(|net| net.borrow_mut().entries.insert(id, entry));
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Arm — or move — a subsystem-owned one-shot deadline `delay_ms` from now.
///
/// `id` is the caller's own id for the deadline; it must not collide with a
/// socket id, which the shared handle-id allocator already guarantees. Arming
/// an id that already has a deadline moves it, so a per-connection timeout can
/// be refreshed on every read without churning handles.
pub fn timer_arm(id: i64, subsystem: u8, delay_ms: u64) -> NetResult<()> {
    with_driver(|driver| {
        let at = driver.now() + std::time::Duration::from_millis(delay_ms);
        let existing = NET.with(|net| net.borrow().timers.get(&id).map(|t| t.handle));
        if let Some(handle) = existing {
            if driver.timer_reset(handle, at) {
                census::note_timer_reset();
                return Ok(());
            }
            // The timer already fired or is closing: replace it below.
            let _ = driver.close(handle, token(OP_TIMER, id));
            NET.with(|net| net.borrow_mut().timers.remove(&id));
        }
        let handle = driver
            .timer(at, None, token(OP_TIMER, id))
            .map_err(|e| map_error(e, "timer"))?;
        census::note_timer_create();
        // Must not hold the loop alive on its own (see `TimerEntry`).
        let _ = driver.set_ref(handle, false);
        NET.with(|net| {
            net.borrow_mut()
                .timers
                .insert(id, TimerEntry { handle, subsystem })
        });
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Hand a live socket to another subsystem, keeping its id and every
/// outstanding operation (P5).
///
/// An HTTP `'upgrade'` is exactly this: the server crate decoded the head and
/// the rest of the connection belongs to `net` as a raw `net.Socket`. The
/// multishot read is deliberately **not** cancelled — the token carries only
/// the id, and routing reads the subsystem out of the entry at dispatch time,
/// so the very next `Read` completion is delivered to the new owner with no
/// gap and no resubmission. Anything the old owner had already buffered it
/// hands over itself (Node's `'upgrade'` `head` argument).
pub fn transfer(id: i64, subsystem: u8) -> NetResult<()> {
    if subsystem as usize >= sink::MAX_SUBSYSTEMS {
        return Err(map_error(Error::new(ErrorKind::InvalidInput), "transfer"));
    }
    NET.with(|net| {
        let mut net = net.borrow_mut();
        match net.entries.get_mut(&id) {
            Some(entry) => {
                entry.subsystem = subsystem;
                Ok(())
            }
            None => Err(not_found("transfer")),
        }
    })
}

/// How far out a parked deadline is moved. Long enough that no process
/// outlives it, so a parked timer is observably identical to a cancelled one;
/// short enough to stay well inside `Instant`'s range on every platform.
const PARK_AHEAD: std::time::Duration = std::time::Duration::from_secs(365 * 24 * 60 * 60);

/// Disarm a deadline without destroying its handle.
///
/// A connection that disarms its timeout on every read and re-arms it on every response
/// (what an HTTP keep-alive connection does) would pay a handle per request through
/// `timer_cancel`, which closes the handle, and turnloop
/// answers a close with *two* completions: the pending timer operation's
/// `Cancelled`, then the handle's own `Closed`. Neither routes anywhere,
/// because [`dispatch`] drops an unfired deadline. Moving the deadline out of
/// reach instead keeps the handle alive, so both the disarm and the later
/// re-arm are a `timer_reset` — no completion at all, and one handle for the
/// life of the connection rather than one per request.
///
/// Idempotent, and observably identical to [`timer_cancel`]: the only thing
/// that could tell them apart is the deadline firing, which is what
/// `timer_cancel` prevented and what a park a year out prevents too. A timer
/// that has already fired or is closing cannot be moved, so that case falls
/// back to destroying the handle rather than leaving a live deadline armed.
pub fn timer_park(id: i64) -> NetResult<()> {
    let handle = NET.with(|net| net.borrow().timers.get(&id).map(|t| t.handle));
    let Some(handle) = handle else {
        return Ok(());
    };
    with_driver(|driver| {
        if let Some(at) = driver.now().checked_add(PARK_AHEAD)
            && driver.timer_reset(handle, at)
        {
            census::note_timer_park();
            return Ok(());
        }
        // Expired, closing, or a clock near the end of its range: fall back to
        // the destroying path, which is what the caller asked for.
        NET.with(|net| net.borrow_mut().timers.remove(&id));
        census::note_submit(OP_TIMER);
        let _ = driver.close(handle, token(OP_TIMER, id));
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Cancel a deadline. Idempotent: an id with no deadline is not an error,
/// because a connection cancels its timeout on every completion path.
pub fn timer_cancel(id: i64) -> NetResult<()> {
    let handle = NET.with(|net| net.borrow_mut().timers.remove(&id).map(|t| t.handle));
    let Some(handle) = handle else {
        return Ok(());
    };
    with_driver(|driver| {
        census::note_submit(OP_TIMER);
        let _ = driver.close(handle, token(OP_TIMER, id));
        Ok(())
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Start reading. Multishot into turnloop's buffer pool: the read side needs
/// no per-socket buffer and no resubmission, and pool exhaustion applies
/// backpressure by leaving the read pending rather than by allocating.
pub fn read_start(id: i64) -> NetResult<()> {
    with_driver(|driver| {
        NET.with(|net| {
            let mut net = net.borrow_mut();
            let entry = net.entries.get_mut(&id).ok_or_else(|| not_found("read"))?;
            if entry.read_op.is_some() || entry.closing {
                return Ok(());
            }
            let op = driver
                .read_start(entry.handle, token(OP_READ, id))
                .map_err(|e| map_error(e, "read"))?;
            entry.read_op = Some(op);
            census::note_submit(OP_READ);
            Ok(())
        })
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Stop reading until [`read_start`]. What the stopped read already produced is
/// still delivered.
pub fn read_stop(id: i64) {
    with_driver(|driver| {
        NET.with(|net| {
            let mut net = net.borrow_mut();
            if let Some(op) = net.entries.get_mut(&id).and_then(|e| e.read_op.take()) {
                driver.stop(op);
            }
        })
    });
}

/// Read one pooled buffer. The caller explicitly rearms after consuming it,
/// so downstream backpressure leaves the socket unread without closing it.
pub fn read_once(id: i64) -> NetResult<()> {
    with_driver(|driver| {
        NET.with(|net| {
            let mut net = net.borrow_mut();
            let entry = net.entries.get_mut(&id).ok_or_else(|| not_found("read"))?;
            if entry.read_op.is_some() || entry.closing {
                return Ok(());
            }
            let op = driver
                .read(entry.handle, turnloop::ReadBuf::Pooled, token(OP_READ, id))
                .map_err(|e| map_error(e, "read"))?;
            entry.read_op = Some(op);
            census::note_submit(OP_READ);
            Ok(())
        })
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Hand `bytes` to the driver. Returns the number of bytes now queued on this
/// socket — everything `socket.write()` needs to decide its `false` return,
/// and everything `writableLength` reports.
///
/// Ordering is turnloop's: `write` completes the *whole* buffer, and queued
/// writes on one handle preserve submission order, so there is no partial-write
/// bookkeeping here and no per-write channel.
///
/// At most [`MAX_INFLIGHT_WRITES`] of a socket's writes are driver operations
/// at once; the rest wait in its [`Backlog`] and go out together
/// (`write_queue`). A write issued before the connect completes waits there
/// too, so it reaches the connection that succeeds.
pub fn write(id: i64, bytes: Vec<u8>, user: u64) -> NetResult<usize> {
    with_driver(|driver| {
        NET.with(|net| write_queue::accept_write(driver, &mut net.borrow_mut(), id, bytes, user))
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Half-close: shut the write side down after every queued write has gone out
/// (`socket.end()`), leaving the read side open for the peer's reply.
pub fn shutdown(id: i64, user: u64) -> NetResult<()> {
    with_driver(|driver| {
        NET.with(|net| write_queue::accept_shutdown(driver, &mut net.borrow_mut(), id, user))
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Close the handle. Outstanding operations are cancelled and the entry is
/// dropped only when the final `Closed` completion arrives (DESIGN D4), so a
/// caller never has to guess when the descriptor is really gone.
pub fn close(id: i64) -> NetResult<()> {
    with_driver(|driver| {
        NET.with(|net| {
            let net = &mut *net.borrow_mut();
            // A failed attempt's `Closed` starts the next attempt, not a close.
            let attempt = net.plans.get(&id).is_some_and(|plan| plan.retrying);
            let Some(entry) = net.entries.get_mut(&id) else {
                // Closed already, its `NET_CLOSED` still owed to the close
                // phase: the binding has not seen it yet.
                if closing::owes(closing::Owner::Id(id)) {
                    return Ok(());
                }
                // Nothing to close (a connect still resolving, or a second
                // close): the connect and whatever was waiting to be written
                // go with it, so a later lookup answer finds no plan.
                net.plans.remove(&id);
                net.backlogs.remove(&id);
                return Err(not_found("close"));
            };
            if entry.closing {
                if attempt {
                    // The caller closes the socket a failed attempt is still
                    // closing: its `Closed` ends the connect instead.
                    let (handle, subsystem) = (entry.handle, entry.subsystem);
                    net.plans.remove(&id);
                    net.backlogs.remove(&id);
                    if !transport::tearing_down() {
                        closing::queue_id(id, subsystem, handle);
                    }
                }
                return Ok(());
            }
            entry.closing = true;
            if let Some(backlog) = net.backlogs.get(&id).filter(|_| !attempt) {
                write_queue::send_before_close(driver, entry, backlog);
            }
            #[cfg(windows)]
            {
                windows_pipe::cancel_eof(driver, Name::Id(id), entry);
                if let Some(op) = entry.pipe_drain.take() {
                    driver.cancel(op);
                }
            }
            census::note_submit(OP_CLOSE);
            if let Err(e) = driver.close(entry.handle, token(OP_CLOSE, id)) {
                // No `Closed` follows a refused close: a later close retries.
                entry.closing = false;
                return Err(map_error(e, "close"));
            }
            if !attempt && !transport::tearing_down() {
                closing::queue_id(id, entry.subsystem, entry.handle);
            }
            // The deadline of a listener waits to accept again.
            let retry = entry.listener.then(|| net.timers.remove(&id)).flatten();
            if let Some(retry) = retry {
                census::note_submit(OP_TIMER);
                let _ = driver.close(retry.handle, token(OP_TIMER, id));
            }
            Ok(())
        })
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Node's `ref()`/`unref()`: whether this handle keeps the loop alive.
pub fn set_ref(id: i64, referenced: bool) -> NetResult<()> {
    with_driver(|driver| {
        NET.with(|net| {
            let mut net = net.borrow_mut();
            let entry = net.entries.get_mut(&id).ok_or_else(|| not_found(""))?;
            if entry.referenced == referenced {
                return Ok(());
            }
            entry.referenced = referenced;
            driver
                .set_ref(entry.handle, referenced)
                .map_err(|e| map_error(e, ""))
        })
    })
    .unwrap_or_else(|| Err(no_loop()))
}

/// Whether the loop still has referenced work — the turnloop half of the
/// binding's keep-alive answer.
pub fn loop_alive() -> bool {
    with_driver(|driver| driver.alive()).unwrap_or(false)
}

/// The socket's local endpoint, as `server.address()` / `socket.localAddress`
/// report it.
pub fn local_addr(id: i64) -> Option<SocketAddr> {
    NET.with(|net| net.borrow().entries.get(&id).and_then(|e| e.local))
}

/// The socket's peer endpoint (`socket.remoteAddress`).
pub fn peer_addr(id: i64) -> Option<SocketAddr> {
    NET.with(|net| net.borrow().entries.get(&id).and_then(|e| e.peer))
}

/// Bytes accepted by [`write`] and not yet reported written — handed to the
/// driver or still waiting behind the one in flight.
pub fn queued_bytes(id: i64) -> usize {
    NET.with(|net| write_queue::total_queued(&net.borrow(), id))
}

/// Whether the peer sent something, or ended, that the loop has not read yet.
pub fn has_unread(id: i64) -> bool {
    with_driver(|driver| {
        NET.with(|net| {
            let net = net.borrow();
            let entry = net.entries.get(&id);
            entry.is_some_and(|entry| write_queue::unread(driver, entry.handle))
        })
    })
    .unwrap_or(false)
}

/// Whether `id` names a live turnloop-backed handle on this thread.
pub fn is_live(id: i64) -> bool {
    NET.with(|net| {
        let net = net.borrow();
        net.entries.contains_key(&id) || net.plans.contains_key(&id)
    })
}

// ── Completion dispatch ─────────────────────────────────────────────────────

/// Route one completion to the subsystem that submitted it.
///
/// Called by `agent_loop` *after* `turn` has returned (DESIGN D1: the driver
/// never calls host code), so a sink is free to run JS, allocate, collect, and
/// submit new operations on the same loop.
pub(crate) fn dispatch(completion: Completion) {
    // A link token names its payload cell, not an id: route it before the
    // id lookups below (the transitional fork; phase D deletes the id route).
    if transport::owns(completion.token) {
        transport::dispatch(completion);
        return;
    }
    let (op_class, id) = token_parts(completion.token);
    census::note_completion(op_class);
    let Completion {
        result,
        terminal,
        op,
        handle,
        ..
    } = completion;

    // A deadline has no `Entry`, so it is routed before the lookup below. Its
    // expiry retires the operation, and its `Closed` is the terminal the
    // cancel path produces — neither reaches the binding twice.
    if op_class == OP_TIMER {
        census::note_timer_result(&result);
        let fired = matches!(result, OpResult::Timer);
        let subsystem = NET.with(|net| {
            let mut net = net.borrow_mut();
            // An expiry the loop had taken when its deadline was cancelled is
            // not the one of the deadline that has the id now.
            let subsystem = net
                .timers
                .get(&id)
                .filter(|t| handle.is_none_or(|h| h == t.handle))
                .map(|t| t.subsystem);
            if fired && subsystem.is_some() {
                // A one-shot expiry is terminal: drop the record so a later
                // `timer_arm` for the same id creates a fresh handle.
                net.timers.remove(&id);
            }
            subsystem
        });
        if let (true, Some(subsystem)) = (fired, subsystem) {
            if transport::accept_retry::is_listener(id) {
                transport::accept_retry::resume_id(id, subsystem);
                return;
            }
            sink::emit(subsystem, NetCompletion::timer(id));
        }
        return;
    }

    // Everything below needs the subsystem, and most arms need to mutate the
    // entry. Take both under one short borrow and release it before calling
    // out: a sink re-enters this module (`write`, `read_start`, `close`).
    let Some((subsystem, failed)) = NET.with(|net| {
        let net = net.borrow();
        net.entries
            .get(&id)
            .map(|e| (e.subsystem, e.failed.is_some()))
            .or_else(|| net.plans.get(&id).map(|p| (p.subsystem, false)))
    }) else {
        // A completion for an entry that is already gone. `Cancelled` results
        // after a close race here routinely; they are not errors.
        census::note_no_entry();
        return;
    };

    #[cfg(windows)]
    if op_class == OP_PIPE_EOF {
        let live = NET.with(|net| {
            net.borrow()
                .entries
                .get(&id)
                .is_some_and(|entry| !entry.closing && entry.pipe_eof_timer == handle)
        });
        if live && matches!(result, OpResult::Timer) {
            sink::emit(subsystem, NetCompletion::eof(id));
            let _ = close(id);
        }
        return;
    }

    #[cfg(windows)]
    if op_class == OP_PIPE_DRAIN {
        let live = NET.with(|net| {
            net.borrow()
                .entries
                .get(&id)
                .is_some_and(|entry| !entry.closing && entry.pipe_drain == op)
        });
        if !live {
            return;
        }
        match result {
            OpResult::Blocking(_) => {
                let user = NET.with(|net| {
                    write_queue::retire(&mut net.borrow_mut(), id, OP_SHUTDOWN)
                        .first()
                        .map_or(0, |r| r.0)
                });
                sink::emit(subsystem, NetCompletion::shutdown(id, user));
                let armed = with_driver(|driver| {
                    NET.with(|net| {
                        let mut net = net.borrow_mut();
                        let entry = net
                            .entries
                            .get_mut(&id)
                            .ok_or_else(|| Error::new(ErrorKind::InvalidInput))?;
                        windows_pipe::arm_eof(driver, Name::Id(id), entry).map(|_| ())
                    })
                });
                if !matches!(armed, Some(Ok(()))) {
                    sink::emit(subsystem, NetCompletion::eof(id));
                    let _ = close(id);
                }
            }
            OpResult::Err(error) => {
                let users: Vec<_> = NET.with(|net| {
                    write_queue::retire(&mut net.borrow_mut(), id, OP_SHUTDOWN)
                        .into_iter()
                        .map(|r| r.0)
                        .collect()
                });
                write_queue::report_error(
                    subsystem,
                    id,
                    &users,
                    0,
                    map_error(error, "shutdown"),
                    true,
                );
                let _ = close(id);
            }
            _ => {}
        }
        return;
    }

    if op_class == OP_RESOLVE {
        resolve_completed(subsystem, id, result);
        return;
    }

    match result {
        OpResult::Connected => {
            // The peer address was recorded at submit; the local one only
            // exists now that the connection is established.
            let local = with_driver(|driver| {
                NET.with(|net| {
                    let handle = net.borrow().entries.get(&id)?.handle;
                    driver.local_addr(handle).ok()
                })
            })
            .flatten();
            NET.with(|net| {
                let mut net = net.borrow_mut();
                if let Some(entry) = net.entries.get_mut(&id) {
                    entry.local = local;
                    entry.connecting = false;
                }
                net.plans.remove(&id);
            });
            sink::emit(subsystem, NetCompletion::connect(id));
            // Writes (and an `end()`) issued while connecting go out now, in
            // the order they were made.
            write_queue::flush_after(subsystem, id, true);
        }
        OpResult::Accepted { conn, peer } => {
            accept_connection(subsystem, id, conn, Some(peer));
        }
        OpResult::PipeAccepted { conn } => {
            accept_connection(subsystem, id, conn, None);
        }
        OpResult::Read { n, lease } => {
            if terminal {
                clear_op(id, op_class, op);
            }
            #[cfg(windows)]
            with_driver(|driver| {
                NET.with(|net| {
                    if let Some(entry) = net.borrow_mut().entries.get_mut(&id)
                        && entry.pipe_eof_timer.is_some()
                    {
                        let _ = windows_pipe::arm_eof(driver, Name::Id(id), entry);
                    }
                })
            });
            let bytes = lease.as_ref().map(|l| l.as_slice()).unwrap_or(&[]);
            debug_assert!(bytes.len() == n || lease.is_none());
            if n != 0 {
                defer_eof::note_data(defer_eof::Key::Id(id));
            }
            sink::emit(subsystem, NetCompletion::data(id, bytes));
            // The lease returns to turnloop's pool here, after the sink has
            // copied what it needs. Holding it would throttle reads.
            drop(lease);
            if failed {
                report_failed_write(subsystem, id);
            }
        }
        OpResult::Eof => {
            #[cfg(windows)]
            with_driver(|driver| {
                NET.with(|net| {
                    if let Some(entry) = net.borrow_mut().entries.get_mut(&id) {
                        windows_pipe::cancel_eof(driver, Name::Id(id), entry);
                    }
                })
            });
            let handle = NET.with(|net| {
                let mut net = net.borrow_mut();
                let entry = net.entries.get_mut(&id)?;
                entry.read_op = None;
                Some(entry.handle)
            });
            if failed && report_failed_write(subsystem, id) {
                return;
            }
            if !defer_eof::park(defer_eof::Key::Id(id), subsystem, handle) {
                sink::emit(subsystem, NetCompletion::eof(id));
            }
        }
        OpResult::Wrote(n) => {
            // One driver write may cover many caller writes (a flushed
            // backlog); each still gets its own completion, in order.
            let retired = NET.with(|net| write_queue::retire(&mut net.borrow_mut(), id, OP_WRITE));
            debug_assert!(
                retired.is_empty() || retired.iter().map(|r| r.1).sum::<usize>() >= n,
                "a write completes no more than its whole buffer"
            );
            // Submit what queued up behind it before reporting, so a sink
            // that writes again appends behind the batch now in flight.
            write_queue::flush_after(subsystem, id, false);
            for (user, len, queued) in retired {
                sink::emit(subsystem, NetCompletion::wrote(id, user, len, queued));
            }
        }
        OpResult::Shutdown => {
            let user = NET.with(|net| {
                write_queue::retire(&mut net.borrow_mut(), id, OP_SHUTDOWN)
                    .first()
                    .map_or(0, |r| r.0)
            });
            sink::emit(subsystem, NetCompletion::shutdown(id, user));
        }
        OpResult::Closed => {
            NET.with(|net| net.borrow_mut().entries.remove(&id));
            defer_eof::purge(defer_eof::Key::Id(id), None);
            let retrying = NET.with(|net| {
                let mut net = net.borrow_mut();
                let retrying = match net.plans.get_mut(&id) {
                    Some(plan) if plan.retrying => {
                        plan.retrying = false;
                        true
                    }
                    _ => false,
                };
                // A failed attempt's backlog belongs to the next attempt;
                // the socket's own close takes it with the socket.
                if !retrying {
                    net.backlogs.remove(&id);
                }
                retrying
            });
            if retrying {
                // A failed connect attempt, not the socket the caller sees.
                attempt_next_address(id);
            } else if transport::tearing_down() {
                sink::emit(subsystem, NetCompletion::closed_in_teardown(id));
            } else if !handle
                .is_some_and(|h| closing::mark_closed(closing::Owner::Id(id), h, false))
            {
                // A `Closed` no close queued still belongs to the phase.
                closing::queue_closed(closing::Owner::Id(id), subsystem, handle, false);
            }
        }
        OpResult::Err(err) if op_class == OP_ACCEPT => {
            let err = map_error(err, "accept");
            transport::accept_retry::accept_failed_id(id, subsystem, err, terminal);
        }
        OpResult::Err(err) => {
            let users: Vec<u64> = if op_class == OP_WRITE || op_class == OP_SHUTDOWN {
                NET.with(|net| write_queue::retire(&mut net.borrow_mut(), id, op_class))
                    .into_iter()
                    .map(|r| r.0)
                    .collect()
            } else {
                Vec::new()
            };
            let queued = queued_bytes(id);
            if terminal {
                clear_op(id, op_class, op);
            }
            let mapped = map_error(err, syscall_for(op_class));
            if op_class == OP_CONNECT && connect_failed(id, mapped) {
                // Absorbed into the next address attempt.
                return;
            }
            if failed && op_class == OP_READ && report_failed_write(subsystem, id) {
                return;
            }
            let Some(users) = with_driver(|driver| {
                NET.with(|net| match net.borrow_mut().entries.get_mut(&id) {
                    Some(entry) if op_class == OP_WRITE || op_class == OP_SHUTDOWN => {
                        write_queue::hold_failure(driver, entry, op_class, users, mapped)
                    }
                    _ => Some(users),
                })
            })
            .flatten() else {
                return;
            };
            write_queue::report_error(subsystem, id, &users, queued, mapped, terminal);
        }
        OpResult::Cancelled | OpResult::Stopped => {
            clear_op(id, op_class, op);
            // A cancelled write's bytes never left; drop its accounting so a
            // socket that is closing does not report a permanently non-empty
            // write buffer to `writableLength`.
            if op_class == OP_WRITE || op_class == OP_SHUTDOWN {
                NET.with(|net| write_queue::retire(&mut net.borrow_mut(), id, op_class));
            }
            if failed && op_class == OP_READ {
                report_failed_write(subsystem, id);
            }
        }
        // P1 submits no timer, signal, process, datagram, blocking or posted
        // work on this token space; those belong to P2/P3/P4.
        _ => {}
    }
}

/// Report the failed write `id` holds back, when nothing is left to read.
fn report_failed_write(subsystem: u8, id: i64) -> bool {
    let due = with_driver(|driver| {
        NET.with(|net| {
            let mut net = net.borrow_mut();
            let entry = net.entries.get_mut(&id).filter(|entry| !entry.closing)?;
            write_queue::due_failure(driver, entry)
        })
    });
    let Some(failed) = due.flatten() else {
        return false;
    };
    let queued = queued_bytes(id);
    write_queue::report_error(subsystem, id, &failed.users, queued, failed.error, true);
    true
}

/// Promote a resolved hostname into a real connect, or report the lookup
/// failure the way Node does (`getaddrinfo ENOTFOUND <host>`).
fn resolve_completed(subsystem: u8, id: i64, result: OpResult) {
    match result {
        OpResult::Resolved(addresses) => {
            let has_plan = NET.with(|net| {
                let mut net = net.borrow_mut();
                match net.plans.get_mut(&id) {
                    Some(plan) => {
                        plan.remaining = addresses.into_iter().collect();
                        true
                    }
                    None => false,
                }
            });
            if has_plan {
                attempt_next_address(id);
            }
        }
        OpResult::Err(err) => {
            let had_plan = NET.with(|net| {
                let mut net = net.borrow_mut();
                net.backlogs.remove(&id);
                net.plans.remove(&id).is_some()
            });
            if !had_plan {
                return;
            }
            let mut mapped = map_error(err, "getaddrinfo");
            // libuv (and therefore Node) reports a failed name lookup as
            // ENOTFOUND whatever the resolver's own errno was, and Node's own
            // tests match on that string.
            mapped.code = "ENOTFOUND";
            sink::emit(subsystem, NetCompletion::error(id, 0, 0, mapped, true));
        }
        OpResult::Cancelled | OpResult::Stopped => {
            NET.with(|net| {
                let mut net = net.borrow_mut();
                net.plans.remove(&id);
                net.backlogs.remove(&id);
            });
        }
        _ => {}
    }
}

/// Start the next address in a connect plan, or report the final failure.
fn attempt_next_address(id: i64) {
    let Some((subsystem, nodelay, next, last_error)) = NET.with(|net| {
        let mut net = net.borrow_mut();
        let plan = net.plans.get_mut(&id)?;
        Some((
            plan.subsystem,
            plan.nodelay,
            plan.remaining.pop_front(),
            plan.last_error,
        ))
    }) else {
        return;
    };
    let Some(addr) = next else {
        NET.with(|net| {
            let mut net = net.borrow_mut();
            net.plans.remove(&id);
            net.backlogs.remove(&id);
        });
        let err = last_error.unwrap_or(NodeError {
            code: "ECONNREFUSED",
            errno: 0,
            syscall: "connect",
        });
        sink::emit(subsystem, NetCompletion::error(id, 0, 0, err, true));
        return;
    };
    if !sink::attempt_allowed(subsystem, id, addr, false) {
        return attempt_next_address(id);
    }
    // The sink can have closed the connect.
    let planned = NET.with(|net| {
        let mut net = net.borrow_mut();
        let plan = net.plans.get_mut(&id);
        plan.map(|plan| plan.attempt = Some(addr)).is_some()
    });
    if !planned {
        return;
    }
    if let Err(err) = tcp_connect(id, subsystem, addr, nodelay) {
        // Submission itself failed (descriptor exhaustion, a full operation
        // table): record it and move on, so one bad family cannot mask a
        // working one.
        NET.with(|net| {
            if let Some(plan) = net.borrow_mut().plans.get_mut(&id) {
                plan.last_error = Some(err);
            }
        });
        report_failed_attempt(subsystem, id, addr, err);
        attempt_next_address(id);
    }
}

fn report_failed_attempt(subsystem: u8, id: i64, addr: SocketAddr, err: NodeError) {
    let ip = addr.ip().to_string();
    let failed = NetCompletion::attempt(id, sink::NET_ATTEMPT_FAILED, &ip, addr.port(), Some(err));
    sink::emit(subsystem, failed);
}

/// A connect attempt failed. Returns true when the failure was absorbed into
/// a retry (the caller must not report it).
fn connect_failed(id: i64, err: NodeError) -> bool {
    let attempt = NET.with(|net| {
        let net = net.borrow();
        let plan = net.plans.get(&id)?;
        Some((plan.subsystem, plan.attempt?))
    });
    if let Some((subsystem, addr)) = attempt {
        report_failed_attempt(subsystem, id, addr, err);
    }
    let retry = NET.with(|net| {
        let mut net = net.borrow_mut();
        // A socket the caller already closed takes no next attempt: its
        // queued close is owed this handle's `Closed`.
        if net.entries.get(&id).is_some_and(|entry| entry.closing) {
            return false;
        }
        let Some(plan) = net.plans.get_mut(&id) else {
            return false;
        };
        plan.last_error = Some(err);
        if plan.remaining.is_empty() {
            return false;
        }
        plan.retrying = true;
        true
    });
    if !retry {
        // Either there was no plan (a direct-address connect) or the list is
        // exhausted; drop the plan so its `Closed` is reported normally.
        NET.with(|net| net.borrow_mut().plans.remove(&id));
        return false;
    }
    // Release this attempt's handle first: `Closed` is what starts the next.
    if close(id).is_err() {
        // Refused, so no `Closed` starts one: the connect fails here, and a
        // later caller close() is a close, not this attempt's.
        NET.with(|net| net.borrow_mut().plans.remove(&id));
        return false;
    }
    true
}

/// A restarted read's operation survives the stopped one's last completion.
fn clear_op(id: i64, op_class: u64, op: Option<OpId>) {
    NET.with(|net| {
        let mut net = net.borrow_mut();
        if let Some(entry) = net.entries.get_mut(&id) {
            match op_class {
                OP_ACCEPT => entry.accept_op = None,
                OP_READ if entry.read_op == op => entry.read_op = None,
                _ => {}
            }
        }
    });
}

/// Register a connection turnloop just accepted, under an id the *subsystem*
/// allocates (its id space is JS-visible; ours is not).
fn accept_connection(subsystem: u8, server: i64, conn: Handle, peer: Option<SocketAddr>) {
    let Some(conn_id) = sink::allocate_id(subsystem) else {
        // No allocator, or the binding refused an id: the connection would be
        // unreachable, so close it rather than leaking the descriptor.
        let _ = with_driver(|driver| driver.close(conn, Token(0)));
        return;
    };
    let local = with_driver(|driver| driver.local_addr(conn).ok()).flatten();
    let mut entry = Entry::new(conn, subsystem, false);
    entry.local = local;
    entry.peer = peer;
    NET.with(|net| net.borrow_mut().entries.insert(conn_id, entry));
    sink::emit(subsystem, NetCompletion::accept(server, conn_id, peer));
}

/// Test-only: forget this thread's entries without touching the driver, for a
/// test that is about to drop the loop itself.
#[cfg(test)]
pub(crate) fn reset_for_test() {
    defer_eof::take_all();
    closing::take_all();
    transport::reset_for_test();
    NET.with(|net| net.borrow_mut().timers.clear());
    NET.with(|net| {
        let mut net = net.borrow_mut();
        net.entries.clear();
        net.plans.clear();
        net.backlogs.clear();
    });
}

/// Close every handle this thread still owns, for agent teardown.
///
/// The loop is dropped right after, and `Loop::drop` quiesces native I/O, so
/// this exists to run the sink's `Closed` bookkeeping rather than to release
/// descriptors.
pub(crate) fn shutdown_current_thread() {
    // Link-routed completions are discarded from here on: their payload cells
    // are finalized by the heap teardown that follows, and no JS may run for
    // a thread that is going away (LIFECYCLE-DESIGN L8). `Loop::drop` releases
    // their descriptors.
    transport::begin_teardown();
    let (closing_cells, ready_ids) = closing::take_all();
    for cell in defer_eof::take_all().into_iter().chain(closing_cells) {
        // SAFETY: each parked link EOF and queued Closed holds the ref that
        // pins its cell.
        unsafe { transport::release_parked_eof(cell) };
    }
    for (subsystem, id) in ready_ids {
        sink::emit(subsystem, NetCompletion::closed_in_teardown(id));
    }
    let ids: Vec<i64> = NET.with(|net| net.borrow().entries.keys().copied().collect());
    for id in ids {
        let _ = close(id);
    }
    NET.with(|net| net.borrow_mut().plans.clear());
}
