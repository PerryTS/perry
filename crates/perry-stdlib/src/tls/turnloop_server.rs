//! The `node:tls` server's sockets on turnloop handles (turnloop P8 lane L).
//!
//! What this replaced, one for one:
//!
//! | tokio | turnloop |
//! |---|---|
//! | a spawned accept loop per `listen()`, `select!`ing on a shutdown `oneshot` | `tcp_listen` + one multishot `accept_start`; `close()` closes the listener |
//! | a `tokio::spawn` per connection running `TlsStream::accept` | a [`TlsSession`] per accepted handle, fed from its multishot read |
//! | `run_tls_socket_task`, `select!`ing on a read and a per-socket `mpsc` | the same session, driven from this module's completion sink; `write` / `end` / `destroy` submit where the JS call happens |
//! | a 1 ms `tokio::time::sleep` before `'close'` | an unreferenced `timer_arm` deadline |
//!
//! Everything above the transport is untouched: the same [`PendingTlsEvent`]s
//! in the same order, into the same queue, drained by the same
//! `js_tls_process_pending`, against the same registries. The handshake
//! outcomes keep the texts the tokio path produced (`"tls handshake: …"`,
//! rustls's own failure message, and rustls's unexpected-EOF message for TCP EOF
//! without `close_notify`), because they reach JS as `'tlsClientError'` /
//! `'error'` messages. A client that leaves or is too slow has Node's texts.
//!
//! # Threads
//!
//! Every function here that touches the loop runs on the thread that owns
//! this agent's loop — inline when that is the caller (every JS thread, since
//! turnloop P9), otherwise posted to the owner through
//! `perry_ffi::agent_post`, which serves the same JS heap (the P1 rule
//! perry-ext-net's `turnloop_io::on_loop` follows). Connection state is
//! therefore a thread-local of the owner, and the sink runs no JS: it only
//! pushes events, exactly as the tokio tasks did.
//!
//! # Ids
//!
//! turnloop names every socket, listener and deadline by one id per thread,
//! across every subsystem, so these cannot reuse the JS-visible TLS handle ids,
//! which other bindings use as turnloop ids of their own. A handle maps
//! into a band of its own instead ([`ID_BAND`], above the SMTP client's), and
//! back again by subtraction: no side table.

use std::cell::RefCell;
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use perry_ext_net::listen_args::{self, ListenTarget};
use perry_ext_net::{
    Accepted, Asked, Asking, OptionError, PeerIssuers, Question, Selected, ServerOptions, ServerTls,
};
use perry_ffi::agent_post::{self, AgentJob};
use perry_runtime::agent::current_agent;
use perry_runtime::turnloop_net as tl;
use perry_tls_session::{TlsSession, exporter::ExportError};

use super::{
    PendingTlsEvent, SocketFailure, TlsSocketState, failed_server_socket, flow::Flow,
    listeners::listens, liveness, push_tls_event, servers, sockets, tls_handle_ended,
    tls_server_connection_finished, tls_server_connection_started, tls_server_is_full,
    try_new_tls_handle,
};

/// This module's completion-sink slot. perry-ext-net owns 0, perry-ext-http
/// 1 and 6, this crate's HTTP client 2, SMTP client 3,
/// perry-ext-ws 7 and 8, the reserved band 9..=12, and perry-runtime's own
/// tests use 13.
pub(super) const SUBSYSTEM: u8 = 14;

/// Base of the turnloop id band for listeners and connections: `ID_BAND +
/// handle`. Above the SMTP client's `[1 << 45, 1 << 50)`.
const ID_BAND: i64 = 1 << 50;
/// Base of the band for the per-socket deadlines: that of the handshake, then
/// the one before `'close'`.
const TIMER_BAND: i64 = ID_BAND + (1 << 48);
/// End of both bands; `turnloop_net` tokens carry 56 bits of id.
const BAND_END: i64 = ID_BAND + (1 << 49);

/// rustls's message for TCP EOF without `close_notify` — what the tokio path's
/// `TlsStream` read reported, and so what `'error'` carried.
const UNEXPECTED_EOF_MESSAGE: &str = "peer closed connection without sending TLS close_notify: \
https://docs.rs/rustls/latest/rustls/manual/_03_howto/index.html#unexpected-eof";

pub(super) fn tl_id(handle: i64) -> i64 {
    ID_BAND + handle
}

fn timer_id(handle: i64) -> i64 {
    TIMER_BAND + handle
}

fn handle_of(id: i64) -> Option<i64> {
    (ID_BAND..TIMER_BAND).contains(&id).then(|| id - ID_BAND)
}

fn timer_handle_of(id: i64) -> Option<i64> {
    (TIMER_BAND..BAND_END)
        .contains(&id)
        .then(|| id - TIMER_BAND)
}

/// What an accepted connection is handshaken with.
pub(super) struct Acceptor {
    pub(super) tls: Arc<ServerTls>,
    pub(super) allow_half_open: bool,
}

#[derive(PartialEq, Eq)]
enum Phase {
    /// Accepted; the server handshake is still running.
    Handshaking,
    /// Handshake done: the socket is registered and delivers data.
    Open,
    /// Terminal events have been pushed; only the transport's own teardown
    /// (the shutdown, then the close) is left.
    Ended,
}

struct Conn {
    server_id: i64,
    session: TlsSession,
    phase: Phase,
    /// Holds what the client sends until `SNICallback` answered.
    asking: Option<Box<Asking>>,
    /// What a callback wrote to a client that is not secure yet.
    early: Vec<(u64, Vec<u8>)>,
    /// And whether it ended the socket after them.
    early_end: bool,
    accepted: Arc<Accepted>,
    allow_half_open: bool,
    /// The peer sent its `close_notify`: `'end'` is queued.
    read_ended: bool,
    /// The listeners of `'end'` ran.
    end_heard: bool,
    /// The newest write the session took, the newest it had bytes for, and the
    /// newest that was sent.
    taken: u64,
    submitted: u64,
    sent: u64,
    /// `close_notify` has been queued and the write side shut down.
    write_closed: bool,
    /// That shutdown completed, after everything written before it.
    write_done: bool,
    /// Close the handle once the write-side shutdown completes, so a queued
    /// `close_notify` or alert is not cancelled by the close.
    close_after_shutdown: bool,
}

thread_local! {
    /// Per loop-owning thread: the connections and the listeners' acceptors.
    static CONNS: RefCell<HashMap<i64, Conn>> = RefCell::new(HashMap::new());
    static ACCEPTORS: RefCell<HashMap<i64, Acceptor>> = RefCell::new(HashMap::new());
}

perry_runtime::perry_thread_local! {
    /// The socket whose `'secureConnection'` listeners run, and what they sent.
    static HELD: RefCell<Option<(i64, Vec<LoopJob>)>> = const { RefCell::new(None) };
}

// ── Which thread submits ────────────────────────────────────────────────────

static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Whether this thread owns its agent's loop and the sink is installed.
fn enabled() -> bool {
    if !REGISTERED.load(Ordering::Acquire) && tl::register_sink(SUBSYSTEM, sink, alloc_id) {
        REGISTERED.store(true, Ordering::Release);
    }
    REGISTERED.load(Ordering::Acquire) && tl::available()
}

/// How many times a transiently refused post is retried (perry-ext-net's
/// `POST_ATTEMPTS`: a refusal is transient only while the owner is publishing
/// its loop or draining a full postbox).
const POST_ATTEMPTS: usize = 64;

struct LoopJob(Box<dyn FnOnce() + Send>);

impl AgentJob for LoopJob {
    fn run(self: Box<Self>) {
        (self.0)();
    }
}

/// Run `op` on the thread that owns this agent's loop: inline when that is
/// this thread, otherwise posted to the owner. `false` — with `op` dropped
/// unrun — only when this agent has no loop anywhere.
fn on_loop(op: impl FnOnce() + Send + 'static) -> bool {
    if enabled() {
        op();
        return true;
    }
    let mut job = Box::new(LoopJob(Box::new(op)));
    for _ in 0..POST_ATTEMPTS {
        match agent_post::post_job(job) {
            Ok(()) => return true,
            Err(rejected) if rejected.is_permanent() => return false,
            Err(rejected) => {
                job = rejected.into_job();
                std::thread::yield_now();
            }
        }
    }
    false
}

/// Allocate the handle for a connection turnloop just accepted. `0`, for which
/// turnloop closes the connection, when there is none left.
extern "C" fn alloc_id() -> i64 {
    try_new_tls_handle().map_or(0, tl_id)
}

// ── Listener ────────────────────────────────────────────────────────────────

/// What Node's `'error'` of a failed `listen()` tells.
pub(super) struct ListenFailure {
    pub(super) code: &'static str,
    pub(super) errno: i32,
    pub(super) syscall: &'static str,
    pub(super) address: String,
    /// -1 for a path.
    pub(super) port: i32,
}

fn listen_failed(server_id: i64, target: ListenTarget, error: tl::NodeError) {
    let port = target.path.as_ref().map_or(i32::from(target.port), |_| -1);
    let address = target.path.or(target.host);
    let failure = ListenFailure {
        code: error.code,
        errno: match error.errno {
            0 => perry_ffi::turnloop_net::errno_for_code(error.code),
            errno => errno,
        },
        syscall: error.syscall,
        address: address.unwrap_or_else(|| "::".to_string()),
        port,
    };
    push_tls_event(PendingTlsEvent::ServerListenError(server_id, failure));
    if let Some(server) = servers().lock().unwrap().get_mut(&server_id) {
        liveness::update_server(server, |server| server.listening = false);
    }
}

fn refused(code: &'static str) -> tl::NodeError {
    tl::NodeError {
        code,
        errno: 0,
        syscall: "listen",
    }
}

/// The local address, or `None` for a path.
fn bind(id: i64, target: &ListenTarget) -> Result<Option<SocketAddr>, tl::NodeError> {
    let backlog = listen_args::backlog(target.backlog);
    if let Some(path) = &target.path {
        return tl::pipe_listen(id, SUBSYSTEM, Path::new(path), backlog).map(|()| None);
    }
    let addresses: Vec<SocketAddr> = match &target.host {
        Some(host) => (host.as_str(), target.port)
            .to_socket_addrs()
            .map_err(|_| refused("ENOTFOUND"))?
            .collect(),
        // Every address, or every IPv4 one where IPv6 is missing.
        None => vec![
            (Ipv6Addr::UNSPECIFIED, target.port).into(),
            (Ipv4Addr::UNSPECIFIED, target.port).into(),
        ],
    };
    let options = tl::BindOptions {
        reuse_port: target.flags & 2 != 0,
        ipv6_only: target.flags & 1 != 0,
    };
    let mut result = Err(refused("ENOTFOUND"));
    for address in addresses {
        result = tl::tcp_listen(id, SUBSYSTEM, address, backlog, options, false);
        // A port in use on `::` is not free on `0.0.0.0` for this server.
        if result.is_ok() || result.as_ref().is_err_and(|e| e.code == "EADDRINUSE") {
            break;
        }
    }
    result.map(Some)
}

/// `server.listen(...)`: bind, report `'listening'`, start accepting.
pub(super) fn listen(server_id: i64, target: ListenTarget, acceptor: Acceptor) {
    let unbound = target.clone();
    let posted = on_loop(move || {
        // A `close()` that overtook a posted listen: never open the listener.
        if servers()
            .lock()
            .unwrap()
            .get(&server_id)
            .is_none_or(|server| server.closing)
        {
            return;
        }
        let local = match bind(tl_id(server_id), &target) {
            Ok(local) => local,
            Err(error) => return listen_failed(server_id, target, error),
        };
        let file = target
            .path
            .as_deref()
            .and_then(listen_args::SocketFile::new);
        if let Err(error) = tl::accept_start(tl_id(server_id)) {
            if let Some(file) = file {
                file.remove();
            }
            let _ = tl::close(tl_id(server_id));
            return listen_failed(server_id, target, error);
        }
        if let Some(server) = servers().lock().unwrap().get_mut(&server_id) {
            if let Some(local) = local {
                server.bound_port = local.port();
                server.bound_host = local.ip().to_string();
            }
            server.socket_file = file;
            server.listener_open = true;
        }
        ACCEPTORS.with(|acceptors| acceptors.borrow_mut().insert(server_id, acceptor));
        push_tls_event(PendingTlsEvent::ServerListening(server_id));
    });
    if !posted {
        // This agent has no loop anywhere (a host where `Loop::new` failed).
        listen_failed(server_id, unbound, refused("ENOTSUP"));
    }
}

/// `server.close()`: stop accepting. Established connections stay open, as
/// in Node.
pub(super) fn close_listener(server_id: i64) {
    on_loop(move || {
        ACCEPTORS.with(|acceptors| acceptors.borrow_mut().remove(&server_id));
        let _ = tl::close(tl_id(server_id));
    });
}

fn on_accept(server_id: i64, socket_id: i64) {
    let conn_id = tl_id(socket_id);
    let mut full = false;
    // The property can be an accessor.
    super::listeners::caught(|| {
        full = tls_server_is_full(server_id);
        super::undefined()
    });
    if full {
        let addresses = tl::local_addr(conn_id).zip(tl::peer_addr(conn_id));
        let addresses = addresses.map(|(local, remote)| [local, remote]);
        push_tls_event(PendingTlsEvent::ServerDrop(server_id, addresses));
        let _ = tl::close(conn_id);
        return;
    }
    let holder = super::nanbox_handle(server_id);
    let is_tcp = || {
        let servers = super::servers().lock().unwrap();
        servers
            .get(&server_id)
            .is_none_or(|it| it.bound_path.is_none())
    };
    if perry_ext_net::block_list::is_set(holder)
        && is_tcp()
        && tl::peer_addr(conn_id)
            .is_none_or(|peer| perry_ext_net::block_list::refuses(holder, &peer.ip().to_string()))
    {
        let _ = tl::close(conn_id);
        return;
    }
    if !tls_server_connection_started(server_id) {
        let _ = tl::close(conn_id);
        return;
    }
    let acceptor = ACCEPTORS.with(|acceptors| {
        acceptors.borrow().get(&server_id).map(|acceptor| {
            (
                acceptor.tls.accepted(),
                Asking::of(&acceptor.tls),
                acceptor.allow_half_open,
                acceptor.tls.handshake_timeout(),
            )
        })
    });
    let Some((accepted, asking, allow_half_open, handshake_timeout)) = acceptor else {
        // The listener closed between the accept and its completion.
        let _ = tl::close(conn_id);
        tls_server_connection_finished(server_id);
        return;
    };
    let session = match asking {
        Some(_) => Ok(TlsSession::unstarted()),
        None => TlsSession::server(accepted.config()),
    };
    let session = match session {
        Ok(session) => session,
        Err(error) => {
            handshake_failed_record(
                server_id,
                socket_id,
                allow_half_open,
                Failure::handshake(error.to_string()),
            );
            let _ = tl::close(conn_id);
            return;
        }
    };
    CONNS.with(|conns| {
        conns.borrow_mut().insert(
            socket_id,
            Conn {
                server_id,
                session,
                phase: Phase::Handshaking,
                asking,
                early: Vec::new(),
                early_end: false,
                accepted,
                allow_half_open,
                read_ended: false,
                end_heard: false,
                taken: 0,
                submitted: 0,
                sent: 0,
                write_closed: false,
                write_done: false,
                close_after_shutdown: false,
            },
        )
    });
    if let Err(error) = tl::read_start(conn_id) {
        with_conn(socket_id, |conn| {
            fail(socket_id, conn, SocketFailure::Net("read", error.code));
        });
    } else if let Some(timeout) = handshake_timeout {
        let ms = timeout.as_millis() as u64;
        let _ = tl::timer_arm(timer_id(socket_id), SUBSYSTEM, ms);
    }
}

// ── Connection ──────────────────────────────────────────────────────────────

/// Whether the connection or listener of `handle` is not closed yet.
pub(super) fn is_open(handle: i64) -> bool {
    tl::is_live(tl_id(handle)) || CONNS.with(|conns| conns.borrow().contains_key(&handle))
}

/// The keying material of an accepted connection.
pub(super) fn export_keying_material(
    socket_id: i64,
    length: usize,
    label: &[u8],
    context: Option<&[u8]>,
) -> Result<Vec<u8>, ExportError> {
    with_conn(socket_id, |conn| {
        conn.session.export_keying_material(length, label, context)
    })
    .unwrap_or(Err(ExportError::NotSecure))
}

#[cfg(test)]
pub(super) fn connections() -> usize {
    CONNS.with(|conns| conns.borrow().len())
}

fn with_conn<R>(socket_id: i64, f: impl FnOnce(&mut Conn) -> R) -> Option<R> {
    CONNS.with(|conns| conns.borrow_mut().get_mut(&socket_id).map(f))
}

/// Run the session and write whatever it produced.
fn pump_and_flush(socket_id: i64, conn: &mut Conn) {
    conn.session.pump();
    let done = !conn.session.is_handshaking() && conn.session.failure().is_none();
    if conn.phase == Phase::Handshaking && done {
        // `established` sends the rest: a client that it refuses gets, as in
        // Node, no Finished and no session.
        return;
    }
    if conn.session.has_output() {
        let bytes = conn.session.take_output();
        // Node closes an initial plaintext peer without sending a TLS alert.
        // Otherwise an unread alert keeps a paused net.Socket from observing
        // EOF. Once a ClientHello selected a protocol, retain normal alerts.
        if conn.phase == Phase::Handshaking
            && conn.session.protocol_version().is_none()
            && conn.session.failed_with_invalid_content_type()
        {
            return;
        }
        // Nothing after bytes the peer never gets can be sent either.
        match tl::write(tl_id(socket_id), bytes, conn.taken) {
            Ok(_) => conn.submitted = conn.taken,
            Err(error) => fail(socket_id, conn, SocketFailure::Net("write", error.code)),
        }
    } else if conn.sent == conn.submitted && conn.sent < conn.taken {
        wrote(socket_id, conn, conn.taken);
    }
}

/// Everything up to the write `id` was sent, and so was an empty one after it.
fn wrote(socket_id: i64, conn: &mut Conn, id: u64) {
    let id = if id == conn.submitted { conn.taken } else { id };
    if id > conn.sent {
        conn.sent = id;
        conn.submitted = conn.submitted.max(id);
        push_tls_event(PendingTlsEvent::SocketWrote(socket_id, id));
    }
}

fn failure_of(conn: &Conn) -> Option<SocketFailure> {
    let failure = conn.session.failure()?;
    Some(SocketFailure::Tls(
        failure.message.clone(),
        Some(failure.code),
    ))
}

/// Why a client never became a `'secureConnection'`.
struct Failure {
    message: String,
    code: Option<String>,
    authorization_error: Option<&'static str>,
}

impl Failure {
    /// Node's `onSocketClose`: the connection ended before it became secure.
    fn hang_up(authorization_error: Option<&'static str>) -> Self {
        Self {
            message: "socket hang up".to_string(),
            code: Some("ECONNRESET".to_string()),
            authorization_error,
        }
    }

    fn handshake(message: String) -> Self {
        Self {
            message: format!("tls handshake: {message}"),
            code: None,
            authorization_error: None,
        }
    }
}

/// Reports a failed handshake, and records its socket for the listeners until
/// `'close'`. As in Node, the socket of a client that hung up is closed before
/// `'tlsClientError'`, so its `'close'` is not heard.
fn handshake_failed_record(
    server_id: i64,
    socket_id: i64,
    allow_half_open: bool,
    failure: Failure,
) {
    let hung_up = failure.message == "socket hang up";
    let mut registry = sockets().lock().unwrap();
    let authorization_error = failure.authorization_error.map(str::to_string);
    let owes = match registry.get_mut(&socket_id) {
        // One that a callback saw keeps what the callback did with it.
        Some(asked) => {
            asked.authorization_error = authorization_error;
            asked.flow.refused()
        }
        None => {
            registry.insert(
                socket_id,
                TlsSocketState {
                    owner: current_agent(),
                    live_transport: false,
                    authorized: false,
                    server_side: true,
                    max_send_fragment: 16 * 1024,
                    allow_half_open,
                    locally_constructed: false,
                    authorization_error,
                    protocol: None,
                    alpn_protocol: None,
                    servername: None,
                    peer_certificate: Vec::new(),
                    peer_issuers: PeerIssuers::default(),
                    own_certificate: Vec::new(),
                    cipher: None,
                    server_handle: Some(server_id),
                    flow: Flow::new(allow_half_open),
                    quiet: false,
                },
            );
            false
        }
    };
    drop(registry);
    let heard = owes
        || ["error", "close"]
            .iter()
            .any(|it| listens(socket_id, &(*it).into()));
    push_tls_event(PendingTlsEvent::ServerTlsClientError(
        server_id,
        socket_id,
        failure.message,
        failure.code,
    ));
    tls_server_connection_finished(server_id);
    if hung_up && !heard {
        let _ = tl::timer_cancel(timer_id(socket_id));
        push_tls_event(PendingTlsEvent::SocketGone(socket_id));
    } else {
        close_soon(socket_id);
    }
}

/// Shut the write side down (after anything queued, such as an alert or a
/// `close_notify`), then close the handle.
fn close_gracefully(socket_id: i64, conn: &mut Conn) {
    conn.close_after_shutdown = true;
    if conn.write_closed || tl::shutdown(tl_id(socket_id), 0).is_err() {
        let _ = tl::close(tl_id(socket_id));
    }
    conn.write_closed = true;
}

/// The socket's terminal pair after the readable side is done: `'close'` one
/// deadline later, so Node's `'end'`-then-`'close'` turn boundary holds and
/// `server.close()` can observe the count reaching zero in between.
fn finish(socket_id: i64, conn: &mut Conn) {
    conn.phase = Phase::Ended;
    liveness::set_quiet(socket_id, false);
    tls_server_connection_finished(conn.server_id);
    close_soon(socket_id);
}

fn close_soon(socket_id: i64) {
    if tl::timer_arm(timer_id(socket_id), SUBSYSTEM, 1).is_err() {
        push_tls_event(PendingTlsEvent::SocketClose(socket_id));
    }
}

/// Drops a client that never became secure. The caller closes the handle.
fn refuse(socket_id: i64, conn: &mut Conn, failure: Failure) {
    conn.phase = Phase::Ended;
    handshake_failed_record(conn.server_id, socket_id, conn.allow_half_open, failure);
}

/// A transport or TLS error: during the handshake it is `'tlsClientError'`,
/// afterwards the socket's `'error'` then `'close'`.
fn fail(socket_id: i64, conn: &mut Conn, failure: SocketFailure) {
    match conn.phase {
        Phase::Handshaking => {
            let (message, code) = match failure {
                SocketFailure::Net(syscall, code) => (format!("{syscall} {code}"), Some(code)),
                SocketFailure::Tls(message, code) => (message, code),
            };
            let mut failure = Failure::handshake(message);
            failure.code = code.map(str::to_owned);
            refuse(socket_id, conn, failure);
            close_gracefully(socket_id, conn);
        }
        Phase::Open => {
            push_tls_event(PendingTlsEvent::SocketError(socket_id, failure));
            finish(socket_id, conn);
            let _ = tl::close(tl_id(socket_id));
        }
        Phase::Ended => {}
    }
}

/// The peer's `close_notify`: `'end'`. The write side stays open for what the
/// listeners answer; [`after_end`] closes it once they ran.
fn clean_eof(socket_id: i64, conn: &mut Conn) {
    if !std::mem::replace(&mut conn.read_ended, true) {
        push_tls_event(PendingTlsEvent::SocketEnd(socket_id));
        close_when_done(socket_id, conn);
    }
}

/// `'close'` once the program heard the peer's end and everything written has
/// been sent.
fn close_when_done(socket_id: i64, conn: &mut Conn) {
    if conn.phase != Phase::Open || !conn.read_ended || !conn.write_done {
        return;
    }
    if conn.end_heard {
        finish(socket_id, conn);
        let _ = tl::close(tl_id(socket_id));
    } else {
        liveness::set_quiet(socket_id, true);
        let _ = tl::set_ref(tl_id(socket_id), false);
    }
}

/// `close_notify`, then the shutdown of the write side.
fn close_write_side(socket_id: i64, conn: &mut Conn) {
    conn.session.close_notify();
    pump_and_flush(socket_id, conn);
    conn.write_closed = true;
    if tl::shutdown(tl_id(socket_id), 0).is_err() {
        conn.write_done = true;
        close_when_done(socket_id, conn);
    }
}

/// The handshake just completed: register the socket and announce it, or
/// drop a client the server does not take.
fn established(socket_id: i64, conn: &mut Conn) {
    let session = &conn.session;
    let chain: Vec<_> = session
        .peer_certificates()
        .unwrap_or_default()
        .iter()
        .map(|der| der.to_vec())
        .collect();
    let client = conn.accepted.client(&chain);
    if client.refused {
        refuse(socket_id, conn, Failure::hang_up(client.error));
        return close_gracefully(socket_id, conn);
    }
    let protocol = match session.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_2) => Some("TLSv1.2".to_string()),
        Some(rustls::ProtocolVersion::TLSv1_3) => Some("TLSv1.3".to_string()),
        _ => None,
    };
    let cipher = session.cipher();
    let alpn_protocol = session
        .alpn_protocol()
        .map(|value| String::from_utf8_lossy(value).into_owned());
    let servername = session.server_name().map(str::to_string);
    let own_certificate = conn.accepted.certificate();
    let peer_issuers = conn.accepted.issuers(&chain);
    let peer_certificate = chain.into_iter().next().unwrap_or_default();
    {
        let mut registry = sockets().lock().unwrap();
        let asked = registry.remove(&socket_id);
        // A server-side socket with a live transport keeps the loop alive.
        let before = asked.as_ref().is_some_and(liveness::socket_keeps_alive);
        liveness::step(current_agent(), before, true);
        registry.insert(
            socket_id,
            TlsSocketState {
                owner: current_agent(),
                live_transport: true,
                authorized: client.authorized,
                server_side: true,
                max_send_fragment: 16 * 1024,
                allow_half_open: conn.allow_half_open,
                locally_constructed: false,
                authorization_error: client.error.map(str::to_string),
                protocol,
                alpn_protocol,
                servername,
                peer_certificate,
                peer_issuers,
                own_certificate,
                cipher,
                server_handle: Some(conn.server_id),
                flow: asked.map_or_else(|| Flow::new(conn.allow_half_open), |it| it.flow),
                quiet: false,
            },
        );
    }
    push_tls_event(PendingTlsEvent::ServerSecureConnection(
        conn.server_id,
        socket_id,
    ));
    conn.phase = Phase::Open;
    let _ = tl::timer_cancel(timer_id(socket_id));
    for (id, bytes) in conn.early.drain(..) {
        conn.session.write(&bytes);
        conn.taken = id;
    }
    pump_and_flush(socket_id, conn);
    if conn.early_end {
        close_write_side(socket_id, conn);
    }
}

/// Ciphertext of the client: the session takes it, unless the program has to
/// choose first.
fn receive(socket_id: i64, conn: &mut Conn, bytes: &[u8]) {
    if let Some(asking) = &mut conn.asking {
        let asked = asking.receive(bytes);
        if let Some(question) = follow(socket_id, conn, asked) {
            push_tls_event(PendingTlsEvent::ServerAsks(
                conn.server_id,
                socket_id,
                question,
            ));
        }
        return;
    }
    conn.session.receive(bytes);
    advance(socket_id, conn);
}

/// Starts the handshake, or gives what is left to ask.
fn follow(socket_id: i64, conn: &mut Conn, asked: Asked) -> Option<Question> {
    match asked {
        Asked::Wait => {}
        Asked::Ask(question) => {
            if let Question::Name(name) | Question::Protocol(Some(name), _) = &question
                && let Some(asking) = &conn.asking
            {
                conn.accepted.asked(Some(name), asking);
            }
            register_asked(socket_id, conn);
            return Some(question);
        }
        Asked::Start(bytes) => {
            if let Some(asking) = conn.asking.take() {
                conn.accepted.asked(None, &asking);
            }
            if let Err(error) = conn.session.start(conn.accepted.config()) {
                let failure = SocketFailure::Tls(error.to_string(), None);
                fail(socket_id, conn, failure);
                return None;
            }
            conn.session.receive(&bytes);
            advance(socket_id, conn);
        }
    }
    None
}

/// Registers what the callback has as `this`; the end of the handshake completes
/// it.
fn register_asked(socket_id: i64, conn: &Conn) {
    if sockets().lock().unwrap().contains_key(&socket_id) {
        return;
    }
    let name = conn.accepted.requested_name().map(str::to_owned);
    let socket = TlsSocketState {
        live_transport: true,
        allow_half_open: conn.allow_half_open,
        flow: Flow::new(conn.allow_half_open),
        ..failed_server_socket(conn.server_id, name)
    };
    let mut registry = sockets().lock().unwrap();
    liveness::step(socket.owner, false, liveness::socket_keeps_alive(&socket));
    registry.insert(socket_id, socket);
}

/// Advance the session after new ciphertext (or none): flush, finish the
/// handshake, deliver plaintext, and notice failure or the peer's close.
fn advance(socket_id: i64, conn: &mut Conn) {
    pump_and_flush(socket_id, conn);
    if conn.phase == Phase::Handshaking {
        if let Some(failure) = failure_of(conn) {
            return fail(socket_id, conn, failure);
        }
        if conn.session.is_handshaking() {
            return;
        }
        established(socket_id, conn);
    }
    if conn.phase != Phase::Open {
        return;
    }
    let plaintext = conn.session.take_plaintext();
    if !plaintext.is_empty() {
        push_tls_event(PendingTlsEvent::SocketData(socket_id, plaintext));
    }
    if let Some(failure) = failure_of(conn) {
        fail(socket_id, conn, failure);
    } else if conn.session.peer_closed() {
        clean_eof(socket_id, conn);
    }
}

fn on_eof(socket_id: i64, conn: &mut Conn) {
    match conn.phase {
        Phase::Handshaking => {
            refuse(socket_id, conn, Failure::hang_up(None));
            let _ = tl::close(tl_id(socket_id));
        }
        Phase::Open if conn.session.peer_closed() => clean_eof(socket_id, conn),
        Phase::Open => fail(
            socket_id,
            conn,
            SocketFailure::Tls(UNEXPECTED_EOF_MESSAGE.to_string(), None),
        ),
        Phase::Ended => {}
    }
}

// ── JS-side commands ────────────────────────────────────────────────────────

/// The server of a client that still waits for the answer of `SNICallback`.
pub(super) fn waits(socket_id: i64) -> Option<Arc<ServerTls>> {
    with_conn(socket_id, |conn| {
        let owes = conn.asking.as_ref().is_some_and(|it| it.owes_name());
        (owes && conn.phase == Phase::Handshaking).then(|| conn.accepted.server())
    })
    .flatten()
}

/// What a callback answered.
pub(super) enum Answer {
    /// The context that `SNICallback` chose.
    Context(Option<Selected>),
    /// The protocol that `ALPNCallback` chose, or none of them.
    Protocol(Option<Vec<u8>>),
}

/// Without an effect once the client was answered or is gone. The next question
/// is asked before this returns, as in Node: the callback that answered can
/// throw or destroy the socket right after.
pub(super) fn answer(socket_id: i64, answer: Answer) {
    let is_here = enabled();
    on_loop(move || {
        let question = with_conn(socket_id, |conn| {
            if conn.phase != Phase::Handshaking {
                return None;
            }
            let asking = conn.asking.as_mut()?;
            match answer {
                Answer::Context(_) if !asking.owes_name() => return None,
                Answer::Context(chosen) => conn.accepted.answer(chosen),
                Answer::Protocol(chosen) => {
                    if chosen.is_none() {
                        asking.refused();
                    }
                    conn.accepted.answer_protocol(chosen);
                }
            }
            let asked = asking.proceed();
            let question = follow(socket_id, conn, asked)?;
            Some((conn.server_id, question))
        });
        let Some((server_id, question)) = question.flatten() else {
            return;
        };
        if is_here {
            // SAFETY: this thread runs the program, and no connection is borrowed.
            unsafe { super::callbacks::ask(server_id, socket_id, question) };
        } else {
            push_tls_event(PendingTlsEvent::ServerAsks(server_id, socket_id, question));
        }
    });
}

/// `socket.setKeyCert(context)` before the handshake of a client starts;
/// afterwards the client keeps what it got.
pub(super) fn set_key_cert(socket_id: i64, options: ServerOptions) -> Result<(), OptionError> {
    with_conn(socket_id, |conn| conn.accepted.set_key_cert(options)).unwrap_or(Ok(()))
}

/// Run the `'secureConnection'` listeners of a socket. What they send leaves
/// after them, as in Node: a `destroy()` among them drops it. Sent at once, it
/// would be closed with data under way, a reset that macOS can lose (#18380).
pub(super) fn announce(socket_id: i64, listeners: impl FnOnce()) {
    HELD.with(|held| held.replace(Some((socket_id, Vec::new()))));
    listeners();
    for LoopJob(send) in HELD
        .with(RefCell::take)
        .map_or_else(Vec::new, |(_, sends)| sends)
    {
        send();
    }
}

/// [`on_loop`], after the listeners that [`announce`] runs.
fn send(socket_id: i64, op: impl FnOnce() + Send + 'static) {
    let op = HELD.with(|held| match &mut *held.borrow_mut() {
        Some((held, sends)) if *held == socket_id => {
            sends.push(LoopJob(Box::new(op)));
            None
        }
        _ => Some(op),
    });
    if let Some(op) = op {
        on_loop(op);
    }
}

/// `socket.write(data)`, the write `id` of this socket.
pub(super) fn write(socket_id: i64, bytes: Vec<u8>, id: u64) {
    send(socket_id, move || {
        with_conn(socket_id, |conn| {
            if conn.phase == Phase::Handshaking {
                return conn.early.push((id, bytes));
            }
            if conn.phase != Phase::Open || conn.write_closed {
                return;
            }
            conn.session.write(&bytes);
            conn.taken = id;
            pump_and_flush(socket_id, conn);
            if let Some(failure) = failure_of(conn) {
                fail(socket_id, conn, failure);
            }
        });
    });
}

/// `socket.end([data])`: flush, send `close_notify`, shut the write side;
/// the read side stays open for the peer's reply. It refuses a client that
/// waits for the answer of `SNICallback`.
pub(super) fn end(socket_id: i64, bytes: Option<Vec<u8>>) {
    send(socket_id, move || {
        with_conn(socket_id, |conn| {
            if conn.phase == Phase::Handshaking {
                if conn.asking.as_ref().is_some_and(|it| it.owes_name()) {
                    return hang_up(socket_id, conn);
                }
                conn.early.extend(bytes.map(|bytes| (conn.taken, bytes)));
                conn.early_end = true;
                return;
            }
            if conn.phase != Phase::Open || conn.write_closed {
                return;
            }
            if let Some(bytes) = bytes {
                conn.session.write(&bytes);
            }
            close_write_side(socket_id, conn);
        });
    });
}

/// Read from the connection, or leave what the peer sends in the kernel.
pub(super) fn read(socket_id: i64, on: bool) {
    on_loop(move || {
        if on {
            let _ = tl::read_start(tl_id(socket_id));
        } else {
            tl::read_stop(tl_id(socket_id));
        }
    });
}

/// The listeners of `'end'` ran: end the write side, unless `allowHalfOpen`.
pub(super) fn after_end(socket_id: i64) {
    on_loop(move || {
        with_conn(socket_id, |conn| {
            conn.end_heard = true;
            // `unshift(null)` ends the readable side before the peer does.
            conn.read_ended = true;
            if conn.phase == Phase::Open && !conn.write_closed && !conn.allow_half_open {
                close_write_side(socket_id, conn);
            }
            close_when_done(socket_id, conn);
        });
    });
}

/// `socket.destroy()`.
pub(super) fn destroy(socket_id: i64) {
    on_loop(move || {
        with_conn(socket_id, |conn| {
            match conn.phase {
                Phase::Handshaking => return hang_up(socket_id, conn),
                Phase::Open => finish(socket_id, conn),
                Phase::Ended => return,
            }
            let _ = tl::close(tl_id(socket_id));
        });
    });
}

/// A callback gave up a client that is not secure yet: no alert, as in Node.
fn hang_up(socket_id: i64, conn: &mut Conn) {
    refuse(socket_id, conn, Failure::hang_up(None));
    let _ = tl::close(tl_id(socket_id));
}

// ── Completion sink ─────────────────────────────────────────────────────────

extern "C" fn sink(completion: *const tl::NetCompletion) {
    // SAFETY: `turnloop_net::dispatch` borrows a live completion for the
    // duration of this call; nothing here retains it.
    let c = unsafe { &*completion };
    if c.kind == tl::NET_TIMER {
        if let Some(socket_id) = timer_handle_of(c.id) {
            let before_close = with_conn(socket_id, |conn| {
                if conn.phase == Phase::Handshaking {
                    let failure = Failure {
                        message: "TLS handshake timeout".to_string(),
                        code: Some("ERR_TLS_HANDSHAKE_TIMEOUT".to_owned()),
                        authorization_error: None,
                    };
                    refuse(socket_id, conn, failure);
                    let _ = tl::close(tl_id(socket_id));
                    return true;
                }
                // A handshake can end while its deadline is being delivered.
                conn.phase == Phase::Open
            });
            if !before_close.unwrap_or(false) {
                push_tls_event(PendingTlsEvent::SocketClose(socket_id));
            }
        }
        return;
    }
    let Some(handle) = handle_of(c.id) else {
        return;
    };
    match c.kind {
        tl::NET_ACCEPT => {
            if let Some(socket_id) = handle_of(c.conn) {
                on_accept(handle, socket_id);
            }
        }
        tl::NET_DATA => {
            // SAFETY: only read inside this call, which is the documented lease.
            let bytes = unsafe { c.bytes() };
            with_conn(handle, |conn| {
                if conn.phase == Phase::Ended {
                    return;
                }
                receive(handle, conn, bytes);
            });
        }
        tl::NET_EOF => {
            with_conn(handle, |conn| on_eof(handle, conn));
        }
        tl::NET_WROTE => {
            with_conn(handle, |conn| wrote(handle, conn, c.user));
        }
        tl::NET_SHUTDOWN => {
            with_conn(handle, |conn| {
                conn.write_done = true;
                if conn.phase == Phase::Open {
                    push_tls_event(PendingTlsEvent::SocketFinish(handle));
                }
                if conn.close_after_shutdown {
                    let _ = tl::close(c.id);
                }
                close_when_done(handle, conn);
            });
        }
        tl::NET_ERROR => {
            let message = if c.errno != 0 {
                std::io::Error::from_raw_os_error(c.errno.abs()).to_string()
            } else {
                // SAFETY: both point at static string data in the runtime.
                unsafe { c.code_str() }.unwrap_or("ECONNRESET").to_string()
            };
            let is_conn = with_conn(handle, |conn| {
                if conn.phase == Phase::Handshaking {
                    // SAFETY: both point at static string data in the runtime.
                    let code = unsafe { c.code_str() }.unwrap_or("ECONNRESET");
                    let failure = Failure {
                        message: format!("read {code}"),
                        code: Some(code.to_owned()),
                        authorization_error: None,
                    };
                    refuse(handle, conn, failure);
                    let _ = tl::close(c.id);
                    return;
                }
                // SAFETY: both point at static string data in the runtime.
                let code = unsafe { c.code_str() }.unwrap_or("ECONNRESET");
                let syscall = unsafe { c.syscall_str() }.unwrap_or("read");
                fail(handle, conn, SocketFailure::Net(syscall, code));
                // A terminal error ends the handle's operations; close it so
                // the entry is released.
                if c.terminal != 0 {
                    let _ = tl::close(c.id);
                }
            })
            .is_some();
            if !is_conn && servers().lock().unwrap().contains_key(&handle) {
                push_tls_event(PendingTlsEvent::ServerError(
                    handle,
                    format!("accept: {message}"),
                ));
            }
        }
        tl::NET_CLOSED => {
            CONNS.with(|conns| conns.borrow_mut().remove(&handle));
            tls_handle_ended(handle);
        }
        _ => {}
    }
}
