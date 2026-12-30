//! One turnloop-backed HTTP/1.1 server connection (P5).
//!
//! The whole exchange lives on the loop-owning thread: bytes arrive as a
//! `NET_DATA` completion, `turnloop_http::http1::Decoder` turns them into a
//! request, the request is queued for the existing main-thread pump, and
//! `res.end()` encodes the response and submits the write. There is no task,
//! no channel and no cross-thread notify anywhere on that path.
//!
//! What the sink may and may not do is the load-bearing rule: it runs inside
//! `dispatch_staged`, so it may allocate Rust state and register handles, but
//! it must **not** run JS. A decoded request is therefore pushed onto the
//! server's queue and dispatched by `js_node_http_server_process_pending` on
//! its own tick, exactly where hyper's `mpsc` delivered it.
//!
//! A request is dispatched once its head is decoded and the input holds no
//! more of its body, as node's parser calls `parserOnIncoming` at the end of
//! the head. The rest of the body waits in the connection's [`BodyFeed`]
//! until the pump pushes it to the request, and the socket stops reading
//! while the request's buffer is full, so a handler that never reads the
//! body never holds it in memory. A body that arrived with its head is
//! dispatched whole, on the same path as before.

#[path = "inactivity.rs"]
pub(crate) mod inactivity;

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::receive_timeout::Clock;

use perry_ext_net::native_transport::{self as net, RootedSocket};
use perry_ffi::native_payload::{self as np, PayloadFamily};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{JsValue, TransientRootScope};
use turnloop_http::http1;

use super::wire::{self, Framing};
use crate::latin1;
use crate::server::client_error::{self, ClientError, ClientErrorKind};
use crate::server::http_server::{
    HttpPendingRequest, limits, with_base_server, with_base_server_mut,
};
use crate::server::request::{IncomingMessage, alloc_incoming_message, incoming_socket_assign};
use crate::server::request_payload::ParsedRequest;
use crate::server::response::{
    ResponseShape, alloc_http1_server_response_for_turnloop, response_route,
};

#[path = "body_delivery.rs"]
mod body_delivery;
#[path = "writes.rs"]
mod writes;
use body_delivery::{INCOMING_KEY, release_input, set_reading, settle_input, settle_turn};
pub(crate) use body_delivery::{flush_bodies, flush_body_of, resume_body};
use writes::{write_raw, write_raw_notified, write_two, write_two_notified};

#[cfg(test)]
#[path = "body_feed_tests.rs"]
mod body_feed_tests;

/// The request being decoded, before it becomes an `IncomingMessage`.
struct Building {
    method: String,
    url: String,
    raw_headers: Vec<(String, String)>,
    body: Vec<u8>,
    trailers: Vec<(String, String)>,
    version: u8,
    expects_continue: bool,
    /// `100 Continue` already went out for this request, at head time.
    continue_sent: bool,
    /// The request's own `Connection` header value, needed to compute the
    /// response's default `Connection` / `Keep-Alive` pair.
    connection: Option<String>,
    /// `Connection: upgrade` with an `Upgrade` header — Node dispatches this
    /// to `'upgrade'` rather than `'request'`, *if* a listener exists.
    ///
    /// Recognized here, from the head, rather than taken from the decoder.
    /// The request-mode decoder raises `Event::Upgrade` too, but that event is
    /// routed into the same arm as
    /// `Event::End` and the routing still keys off this flag — the two do not
    /// agree on CONNECT, which sets the decoder's `upgrade_request` but is not
    /// an `Upgrade` header and so is not one of these: see [`tunnels`].
    upgrade: bool,
    /// `Connection: upgrade` naming `websocket`, with a `Sec-WebSocket-Key`.
    /// An attached `WebSocketServer` answers these itself.
    websocket: bool,
    /// `Bun.serve`: its handler takes a complete body of at most this many
    /// bytes. `None` hands the request over while its body still arrives.
    body_limit: Option<usize>,
}

/// The request currently being answered.
struct Active {
    seq: u64,
    /// The `IncomingMessage` this answers, so a connection that dies before the
    /// response completes can raise Node's `'aborted'` on it.
    request_handle: i64,
    method: String,
    version: u8,
    connection: Option<String>,
    encoder: Option<http1::Encoder>,
    framing: Framing,
    head_sent: bool,
    /// node's unsent `_header`: the encoded head of a response whose first
    /// `write()` corked the message. It goes out in front of the first body
    /// bytes or the terminator (node f9175a212c).
    pending_head: Vec<u8>,
    /// Keep the connection after this response, as decided at head time.
    keep_alive: bool,
    /// `100 Continue` was already sent at head time (see `decode`), so a
    /// later `res.writeContinue()` must not send a second one.
    continue_sent: bool,
    /// The client waits for a `100 Continue` that was not sent.
    awaits_continue: bool,
}

/// The body of the dispatched request that is still arriving.
struct BodyFeed {
    /// Decoded body bytes the pump has not pushed to the request yet.
    bytes: Vec<u8>,
    trailers: Vec<(String, String)>,
    /// The decoder reached the message's end; the pump ends the stream.
    ended: bool,
    /// This feed stopped the socket's read (its request's buffer is full).
    read_stopped: bool,
    /// The response finished first and keeps the connection: the decoder
    /// restarts once the body has been delivered. Since when the client sent
    /// nothing: the keep-alive limit runs, as from node's `resOnFinish`.
    reuse: Option<Instant>,
}

/// Feeds whose socket read is stopped, so `_read` on any other request
/// returns without looking up its connection.
static READS_STOPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl BodyFeed {
    fn set_read_stopped(&mut self, stopped: bool) {
        if self.read_stopped != stopped {
            self.read_stopped = stopped;
            if stopped {
                READS_STOPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            } else {
                READS_STOPPED.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
}

impl Drop for BodyFeed {
    fn drop(&mut self) {
        self.set_read_stopped(false);
    }
}

/// The body bytes a feed holds before the socket stops reading, so the feed
/// never holds more than this plus one read. A request is dispatched before
/// that: when the input it arrived in holds no more of its body.
const FEED_HIGH_WATER: usize = 64 * 1024;

#[derive(Clone, Copy)]
enum ServerOwner {
    Legacy(i64),
    Http(perry_ffi::native_payload::OwnerLink),
}

impl ServerOwner {
    fn address(self) -> i64 {
        match self {
            Self::Legacy(id) => id,
            Self::Http(link) => {
                // The socket's state holds the owner while its parser exists.
                let owner = unsafe { perry_ffi::native_payload::link_event_owner(link) }
                    .expect("live HTTP socket retains its server");
                crate::server::http_server::object_handle(owner)
            }
        }
    }
}

pub(crate) struct Conn {
    server: ServerOwner,
    peer_address: String,
    peer_port: u16,
    decoder: http1::Decoder,
    /// The server's `maxHeaderSize` as the connection started.
    max_header_size: usize,
    input: Vec<u8>,
    /// The socket's read is stopped because `input` is full. It restarts once
    /// the decoder has taken enough of it.
    input_stopped: bool,
    building: Option<Building>,
    /// Present from a streamed dispatch until its body has been pushed.
    feed: Option<BodyFeed>,
    clock: Clock,
    /// When the receipt limits are read from the server again.
    next_check: Instant,
    active: Option<Active>,
    seq: u64,
    /// Requests that arrived while `maxRequestsPerSocket` was set.
    requests: u64,
    /// The idle close the last finished response set, in ms; zero is never.
    idle_close_ms: u64,
    /// That limit ran out and a `'timeout'` listener kept the connection:
    /// nothing is due until the client sends again.
    idle_heard: bool,
    /// The program set the socket's timeout after that limit, which it replaces.
    idle_replaced: bool,
    /// `server.keepAliveTimeout` as the current request arrived, which its
    /// `Keep-Alive` response header advertises.
    keep_alive_timeout_ms: f64,
    /// The number `server.maxRequestsPerSocket` was as the current request
    /// arrived, which its `Keep-Alive` response header advertises.
    max_requests: f64,
    /// The current request reached that limit: its response says
    /// `Connection: close`.
    at_limit: bool,
    /// A callback of the current request threw into the parser: the rest of
    /// what the peer sends is refused, and a response still goes out.
    callback_threw: Option<ThrownCallback>,
    /// When the receipt of the current request began. After a throw the
    /// receipt never ends, so its deadline keeps running from here.
    receipt_start: Instant,
    /// Bytes still to decode are held while a response is in flight, so a
    /// pipelined request is not dispatched before the current one finishes.
    paused: bool,
    read_eof: bool,
    /// The peer's EOF arrived while this connection's request still waited in
    /// its server's queue; `settle_deferred_eofs` handles it once the pump has
    /// dispatched the request.
    eof_deferred: bool,
    closing: bool,
    /// The shutdown `finish_and_close` submitted has completed: our FIN is out.
    write_shut: bool,
    destroyed: bool,
    secure: bool,
    /// The handshake has not completed, so no HTTP byte has been seen yet.
    handshaking: bool,
    /// The connection has been upgraded to WebSocket. Bytes now go to
    /// `perry_ext_ws::turnloop_link` rather than the HTTP decoder, and the
    /// connection stays ours: P5's `turnloop_net::transfer` moves an
    /// `'upgrade'` socket to `net` because a `net.Socket` outlives it, but a
    /// WebSocket has no such JS object and the protocol runs *above* the
    /// handle, TLS layer and all.
    websocket: bool,
}

static PARSER_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<Conn>(None);
static PARSER: PayloadFamily = PayloadFamily::new::<Conn>(
    perry_ffi::native_class_ids::HTTP_PARSER,
    "HTTPParser",
    false,
    &PARSER_VTABLE,
)
.with_constructor_length(0);

/// Explicit cleanup runs outside SocketFields::Drop. The ordinary `parser`
/// edge remains valid and CLOSED, including for a late socket close listener.
unsafe fn close_parser(owner: f64) {
    let socket = RootedSocket::new(owner);
    note_aborted(&socket);
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(socket.value()));
    let parser = scope.root_nanbox(net::own_get(state.get(), "parser"));
    np::close(parser.get(), &PARSER);
}

/// `IncomingMessage` handles whose connection died before their response
/// completed. Node raises `'aborted'` on the request; the sink cannot run JS,
/// so the pump drains this and fires the listeners on its own tick.
///
/// Each entry is tagged with the agent whose loop queued it — the server's
/// owner, since the completion sink runs there — and only that agent's pump
/// takes it (#11433).
fn aborted() -> &'static Mutex<Vec<(u64, i64)>> {
    static ABORTED: OnceLock<Mutex<Vec<(u64, i64)>>> = OnceLock::new();
    ABORTED.get_or_init(|| Mutex::new(Vec::new()))
}

/// Queue an `IncomingMessage` handle for Node's `'aborted'`.
///
/// Shared with the HTTP/2 transport, which reaches the same queue for the same
/// reason: a stream reset or a dead connection leaves a request that will never
/// be answered, and the sink cannot run its listeners itself.
pub(crate) fn note_aborted_handle(handle: i64) {
    if handle == 0 {
        return;
    }
    aborted()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((perry_ffi::agent_post::current_agent(), handle));
}

/// Take the `IncomingMessage` handles whose connection died mid-request.
pub(crate) fn take_aborted() -> Vec<i64> {
    let mut queue = aborted().lock().unwrap_or_else(|e| e.into_inner());
    take_owned(&mut queue)
}

/// Remove and return the calling agent's entries, leaving every other agent's
/// in place for its own pump (#11433).
fn take_owned(queue: &mut Vec<(u64, i64)>) -> Vec<i64> {
    let agent = perry_ffi::agent_post::current_agent();
    let (mine, theirs): (Vec<_>, Vec<_>) = std::mem::take(queue)
        .into_iter()
        .partition(|(owner, _)| *owner == agent);
    *queue = theirs;
    mine.into_iter().map(|(_, handle)| handle).collect()
}

/// Note that this connection's in-flight request (if any) will never be
/// answered, exactly once per request.
fn note_aborted(id: &RootedSocket) {
    let handle = with_conn(id, |c| {
        c.active
            .as_mut()
            .map(|a| std::mem::replace(&mut a.request_handle, 0))
    })
    .flatten()
    .filter(|h| *h != 0);
    if let Some(handle) = handle {
        note_aborted_handle(handle);
    }
}

/// Take the next decoded request for `server_handle`, if any. Requests wait
/// on their server (`HttpServer::pending`).
pub(crate) fn take_pending(server_handle: i64) -> Option<HttpPendingRequest> {
    crate::server::http_server::take_server_pending(server_handle)
}

/// The parser's owner is an ordinary child of the rooted Socket. `f` may
/// allocate Rust state, but must not allocate JS, call JS, close/reopen the
/// Socket, or enter the driver. Its ordinary parser edge cannot move here.
fn with_conn<R>(socket: &RootedSocket, f: impl FnOnce(&mut Conn) -> R) -> Option<R> {
    unsafe {
        socket
            .with_current(|_, state| with_parser(state, f))
            .flatten()
    }
}

unsafe fn with_parser<R>(state: f64, f: impl FnOnce(&mut Conn) -> R) -> Option<R> {
    let parser = net::record_get(state, "parser");
    unsafe { np::payload_mut::<Conn>(parser, &PARSER).ok().map(f) }
}

/// Like `with_conn`, but sample the current incarnation and keep it for later effects.
fn with_projected_conn<R>(
    value: f64,
    f: impl FnOnce(&mut Conn) -> Option<R>,
) -> Option<(RootedSocket, R)> {
    // SAFETY: the sized-response checks only inspect or update parser state.
    unsafe { RootedSocket::new_with_state(value, |state| with_parser(state, f).flatten()) }
}

/// Visit children through the delegate's existing ordinary ownership graph.
/// Root the complete snapshot before any callback can allocate or close one.
pub(crate) fn with_connections(server_handle: i64, mut visit: impl FnMut(&RootedSocket)) {
    let Some(listener) = super::listener_for_server(server_handle) else {
        return;
    };
    net::for_each_server_child(listener, |socket| {
        // Upgraded sockets have released the HTTP parser and belong to the
        // upgraded protocol; Node excludes them from closeAllConnections.
        if with_conn(socket, |_| ()).is_some() {
            visit(socket);
        }
    });
}

/// Whether a connection has a request in flight (`closeIdleConnections`,
/// and `server.close()` since Node 19): a response under way, a request whose
/// head has been decoded, or bytes of a request whose head has not completed
/// yet. The decoder accepts a head only once it is whole (turnloop-http's
/// `is_mid_message` is false until then: "bytes of a head the host has
/// buffered but not yet completed are the host's to know"), so those bytes sit
/// in `input` with `building` still `None`. Node counts that connection as
/// active and leaves it open; treating it as idle destroyed a client mid-way
/// through sending its request (#11586, `node-suite/https/tls-connect-options`
/// — the tokio implementation tracked this as `read_active`, and the turnloop
/// port in b77aba634 dropped it).
pub(crate) fn is_busy(id: &RootedSocket) -> bool {
    with_conn(id, |c| {
        c.active.is_some() || c.building.is_some() || c.feed.is_some() || !c.input.is_empty()
    })
    .unwrap_or(false)
}

/// Close a connection without a request in flight once the response it still
/// holds has left. Returns whether there was one, or a close already waits for
/// it; otherwise nothing changed.
pub(crate) fn finish_response_then_close(id: &RootedSocket) -> bool {
    if with_conn(id, |c| c.closing) == Some(true) {
        return true;
    }
    let sending = net::queued_bytes(id.value()) != 0;
    if sending {
        finish_and_close(id);
    }
    sending
}

/// A stopped `Bun.serve` server keeps no connection open for a next request.
fn is_stopped_bun_server(server: ServerOwner) -> bool {
    matches!(server, ServerOwner::Legacy(id) if with_base_server(id, |server| {
        server.is_bun_server && !server.listening
    }) == Some(true))
}

// ── Completion sink ─────────────────────────────────────────────────────────

pub(crate) extern "C" fn sink(completion: *const tl::NetCompletion) {
    if completion.is_null() {
        return;
    }
    let event = unsafe { &*completion };
    let Some(link) = event.link() else { return };
    let Some(owner) = (unsafe { np::link_event_owner(link) }) else {
        return;
    };
    if event.kind == tl::NET_DATA {
        let bytes = unsafe { event.bytes() };
        let received = unsafe {
            RootedSocket::receive(
                owner,
                event.flags & tl::NET_FLAG_PLAINTEXT != 0,
                bytes.len(),
                true,
                |_, state| {
                    let parser = net::record_get(state, "parser");
                    np::payload_mut::<Conn>(parser, &PARSER)
                        .ok()
                        .map(|conn| feed_step(conn, bytes))
                },
            )
        };
        match received {
            Some((socket, Some(Some(turn)))) => deliver_feed(&socket, bytes, turn),
            Some((socket, None)) => net::receive_tls(socket.value(), bytes),
            _ => {}
        }
        return;
    }
    let socket = RootedSocket::new(owner);
    match event.kind {
        tl::NET_EOF => on_eof(&socket),
        tl::NET_SHUTDOWN => {
            on_shutdown(&socket);
            unsafe {
                net::dispatch_common(event);
            }
        }
        tl::NET_CLOSED => {
            if event.flags & tl::NET_FLAG_STALE == 0 {
                on_closed(&socket);
                crate::server::http_server::abort_disconnected_requests();
            }
            unsafe {
                net::dispatch_common(event);
            }
        }
        tl::NET_TIMER => on_timer(&socket),
        tl::NET_ERROR => on_error(
            &socket,
            unsafe { event.code() },
            unsafe { event.syscall() },
            event.terminal != 0,
        ),
        _ => unsafe {
            net::dispatch_common(event);
        },
    }
}

/// An accepted/adopted connection is already an ordinary Socket with its
/// handle installed. No id or fake IncomingMessage socket is allocated.
pub(crate) fn start_connection(owner: f64, server_handle: i64) {
    initialize_connection(owner, ServerOwner::Legacy(server_handle), true);
}

pub(crate) fn start_http_connection(socket: f64, server: f64) {
    super::register_sink();
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let server = scope.root_nanbox(server);
    let link = net::server_link(server.get()).expect("HTTP connection has a net.Server transport");
    let state = scope.root_nanbox(net::state(socket.get()));
    net::own_set(state.get(), "httpServer", server.get());
    initialize_connection(socket.get(), ServerOwner::Http(link), false);
}

fn initialize_connection(owner: f64, server: ServerOwner, announce: bool) {
    let socket = RootedSocket::new(owner);
    let peer_address = net::endpoint(socket.value(), true)
        .map(|endpoint| endpoint.address)
        .unwrap_or_default();
    let peer_port = net::endpoint(socket.value(), true)
        .map(|endpoint| endpoint.port)
        .unwrap_or(0);
    let next_check = Instant::now() + limits::refresh_receipt_limits(server.address());
    let max_header_size = limits::max_header_size(server.address());
    let secure = net::tls_installed(socket.value());
    let scope = TransientRootScope::enter();
    let parser = scope.root_nanbox(unsafe {
        np::alloc_in(
            &PARSER,
            "",
            Conn {
                server,
                peer_address,
                peer_port,
                decoder: request_decoder(max_header_size),
                max_header_size,
                input: Vec::with_capacity(8 * 1024),
                input_stopped: false,
                building: None,
                feed: None,
                clock: if secure && announce {
                    Clock::Off
                } else {
                    Clock::Receiving(Instant::now())
                },
                next_check,
                active: None,
                seq: 0,
                requests: 0,
                idle_close_ms: 0,
                idle_heard: false,
                idle_replaced: false,
                keep_alive_timeout_ms: 0.0,
                max_requests: 0.0,
                at_limit: false,
                callback_threw: None,
                receipt_start: Instant::now(),
                paused: false,
                read_eof: false,
                eof_deferred: false,
                closing: false,
                write_shut: false,
                destroyed: false,
                secure,
                handshaking: secure && announce,
                websocket: false,
            },
            std::mem::size_of::<Conn>() + 8 * 1024,
            &[],
        )
    });
    unsafe {
        net::set_codec(socket.value(), "parser", parser.get(), close_parser);
    }
    if net::set_route(socket.value(), super::SUBSYSTEM).is_err() {
        net::destroy(socket.value());
        return;
    }
    net::share_deadline(socket.value(), true);
    if let ServerOwner::Http(_) = server {
        inactivity::start(&socket, server.address());
    }
    if secure && announce {
        // HTTP receipt begins after TLS, including a peer that sends no HTTP
        // bytes. This ordinary once-listener is owned by the same Socket.
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(secure_ready, 0; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        net::once(
            socket.value(),
            "secure",
            f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut u8).bits()),
        );
    }
    if announce {
        crate::server::http_server::emit_to_listeners(
            server.address(),
            "connection",
            &[socket.value()],
        );
    }
    if socket.is_current() {
        refresh_deadline(&socket);
    }
}

/// The ALPN handoff replaces a separate codec on the same rooted Socket.
pub(crate) fn adopt_alpn_http1(socket: f64, server_handle: i64, leftover: Vec<u8>) -> bool {
    let socket = RootedSocket::new(socket);
    // `enabled()` registers the HTTP/1.1 link sink, which otherwise only an
    // HTTP/1.1 listen does: a program whose only server is this HTTP/2 one
    // needs it here, or the route store below fails.
    if !super::enabled() {
        net::destroy(socket.value());
        return false;
    }
    initialize_connection(socket.value(), ServerOwner::Legacy(server_handle), false);
    with_conn(&socket, |connection| {
        connection.handshaking = false;
        connection.clock = Clock::Receiving(Instant::now());
    });
    refresh_deadline(&socket);
    if !leftover.is_empty() {
        feed(&socket, &leftover);
    }
    with_conn(&socket, |_| ()).is_some()
}

/// Is this connection carrying a WebSocket rather than HTTP?
fn is_websocket(id: &RootedSocket) -> bool {
    with_conn(id, |c| c.websocket).unwrap_or(false)
}

fn feed_step(c: &mut Conn, bytes: &[u8]) -> Option<Turn> {
    if c.websocket {
        return None;
    }
    if c.closing || c.destroyed {
        return Some(turn_of(c, Step::Idle));
    }
    if c.handshaking {
        c.clock = Clock::Receiving(Instant::now());
        c.handshaking = false;
    }
    if c.active.is_none() && !c.paused && !bytes.is_empty() {
        c.clock.receiving(Instant::now);
    }
    c.renew_idle_in_body(bytes);
    c.input.extend_from_slice(bytes);
    if let Some((code, reason)) = c.callback_threw.filter(|_| !bytes.is_empty()) {
        let error = turnloop_http::Error::new(code, reason);
        return Some(turn_of(c, Step::Failed(error)));
    }
    Some(decode_turn(c))
}

fn deliver_feed(id: &RootedSocket, bytes: &[u8], turn: Option<Turn>) {
    match turn {
        Some(turn) => decode_after(id, Some(turn)),
        // End the HTTP borrow before WebSocket callbacks can close/reopen.
        None => perry_ext_ws::native_socket::on_data(id.value(), bytes),
    }
}

fn feed(id: &RootedSocket, bytes: &[u8]) {
    if let Some(turn) = with_conn(id, |c| feed_step(c, bytes)) {
        deliver_feed(id, bytes, turn);
    }
}

/// Drain as much of the buffered input as the connection is allowed to decode.
///
/// A connection decodes exactly one message ahead of its response: the decoder
/// is only `reset()` once the current response has been written, so a pipelined
/// request stays in `input` and is dispatched afterwards. That is Node's
/// per-connection serialization, and it is also what makes `res` unambiguous.
enum Step {
    Idle,
    Again,
    /// A decoded request, and whether the client is waiting for a
    /// `100 Continue` before it sends the body.
    /// The exchange, its request's native half (born as an object outside
    /// the connection borrow), and whether to send `100 Continue`.
    Dispatch(HttpPendingRequest, ParsedRequest, bool),
    /// A head with `Expect: 100-continue` was decoded: answer
    /// `100 Continue` now, then keep decoding (the body follows it).
    Continue,
    /// A streamed body reached its end: the request deadline stops.
    BodyEnded,
    Upgrade(Building),
    /// A WebSocket upgrade an attached `WebSocketServer` will answer.
    WebSocket(Building),
    /// The body is larger than `Bun.serve`'s `maxRequestBodySize`.
    TooLarge,
    Failed(turnloop_http::Error),
}

/// One decode step and what acting on it needs from the connection, taken in
/// the borrow that decoded: nothing between the two can change it.
struct Turn {
    step: Step,
    clock: Clock,
    remaining: Option<Duration>,
    gone: bool,
    server: ServerOwner,
    /// The request being answered, 0 for none.
    seq: u64,
    /// A streamed body's feed holds bytes or its end for the pump, and
    /// whether it is full while the socket still reads. `None` without one.
    feed: Option<(bool, bool)>,
    /// The socket's read must stop or restart for `input` ([`settle_input`]).
    input_due: bool,
}

fn turn_of(c: &Conn, step: Step) -> Turn {
    let (clock, remaining) = next_wake(c);
    Turn {
        step,
        clock,
        remaining,
        gone: c.closing || c.destroyed,
        server: c.server,
        seq: c.active.as_ref().map_or(0, |a| a.seq),
        feed: c.feed.as_ref().map(|feed| {
            (
                !feed.bytes.is_empty() || feed.ended,
                !feed.read_stopped && feed.bytes.len() >= FEED_HIGH_WATER,
            )
        }),
        input_due: c.input_full() != c.input_stopped,
    }
}

fn decode_turn(c: &mut Conn) -> Turn {
    let step = decode_step(c);
    turn_of(c, step)
}

fn decode_step(c: &mut Conn) -> Step {
    loop {
        // A streamed request's body keeps decoding while it is answered; the
        // next message waits, as any pipelined request does.
        let body_open = c.feed.as_ref().is_some_and(|feed| !feed.ended);
        if c.destroyed || (c.paused && !body_open) || c.handshaking {
            return Step::Idle;
        }
        if !c.input.is_empty() && c.active.is_none() {
            c.clock.receiving(Instant::now);
        }
        let mut hostless = false;
        let step = match c.decoder.receive(&c.input) {
            Ok(step) => step,
            Err(e) => {
                // Node asks a request for its `Host` once the parser gave it
                // out, and never one that takes the connection over.
                hostless = e.message == client_error::ONE_HOST && add_host(&mut c.input);
                if !hostless {
                    return Step::Failed(e);
                }
                c.decoder = request_decoder(c.max_header_size);
                match c.decoder.receive(&c.input) {
                    Ok(step) => step,
                    Err(_) => return Step::Failed(e),
                }
            }
        };
        let consumed = step.consumed;
        let mut outcome = Step::Idle;
        match step.event {
            Some(http1::Event::Head(mut head)) => {
                crate::response_headers::preserve_wire_header_names(
                    &mut head.headers,
                    &c.input[..consumed],
                );
                if hostless {
                    head.headers.remove(0);
                }
                if counted_bytes(&head) >= c.max_header_size {
                    return Step::Failed(turnloop_http::Error::new(
                        "HPE_HEADER_OVERFLOW",
                        "head size limit",
                    ));
                }
                let mut building = building_from(head);
                building.body_limit = body_limit(c.server);
                if building.body_limit.is_none() && !client_error::is_method(&building.method) {
                    return Step::Failed(turnloop_http::Error::new(
                        "HPE_INVALID_METHOD",
                        "Invalid method encountered",
                    ));
                }
                if hostless && !takes_over(c, &building) {
                    return Step::Failed(turnloop_http::Error::new(
                        "HPE_INVALID_HEADER_TOKEN",
                        client_error::ONE_HOST,
                    ));
                }
                let length = last_header(&building.raw_headers, "content-length")
                    .and_then(|v| v.trim().parse::<u64>().ok());
                if building
                    .body_limit
                    .zip(length)
                    .is_some_and(|(limit, length)| length > limit as u64)
                {
                    return Step::TooLarge;
                }
                // A client that sent `Expect: 100-continue` withholds the
                // body until it sees `100 Continue`. A registry server sends
                // it with the head; a server object decides at dispatch,
                // which does not wait for the body.
                if building.expects_continue
                    && building.version != 0
                    && matches!(c.server, ServerOwner::Legacy(_))
                {
                    building.continue_sent = true;
                    outcome = Step::Continue;
                } else {
                    outcome = Step::Again;
                }
                if tunnels(&building) {
                    // What follows the head is the tunnel's, whatever length
                    // the head claims for a body.
                    end_receipt(c);
                    c.paused = true;
                    outcome = Step::Upgrade(building);
                } else {
                    c.building = Some(building);
                }
            }
            Some(http1::Event::Body(chunk)) => {
                outcome = Step::Again;
                if let Some(feed) = c.feed.as_mut() {
                    feed.bytes.extend_from_slice(chunk);
                } else if let Some(b) = c.building.as_mut() {
                    b.body.extend_from_slice(chunk);
                    if let Some(limit) = b.body_limit {
                        if b.body.len() > limit {
                            return Step::TooLarge;
                        }
                        // An upload that still moves does not time out.
                        c.clock = Clock::Receiving(Instant::now());
                    }
                }
            }
            Some(http1::Event::Trailers(lines)) => {
                outcome = Step::Again;
                let line = |line: http1::Header| (line.name, crate::latin1::decode(line.value));
                let lines = lines.into_iter().map(line).collect();
                if let Some(feed) = c.feed.as_mut() {
                    feed.trailers = lines;
                } else if let Some(building) = c.building.as_mut() {
                    building.trailers = lines;
                }
            }
            // `Upgrade` joins `End` here rather than getting its own arm.
            // turnloop-http 0.1.0-alpha.7 made the REQUEST-mode decoder end
            // an upgrade message with `Event::Upgrade` INSTEAD of
            // `Event::End` (`upgrade_request` = CONNECT, or HTTP/1.1 with
            // `Upgrade` + `Connection: upgrade`). Both mean the same thing
            // on this side — the message is complete — and all the routing
            // policy lives below, so they must not diverge.
            //
            // This was a silent regression waiting to happen: the old
            // `Event::Upgrade` arm was written as unreachable and routed
            // straight to `Step::Upgrade`, so once alpha.7 started raising
            // it, every upgrade would have bypassed BOTH the attached
            // `WebSocketServer` precedence and the `has_listener`
            // test (#4973: an upgrade with no listener is served as an
            // ordinary request), and `Bun.serve`'s CONNECT — which sets
            // `upgrade_request` but never `Building::upgrade` — would have
            // stopped being dispatched as a request at all. None of that is
            // a compile error, because the arm already existed.
            Some(http1::Event::End | http1::Event::Upgrade) if c.feed.is_some() => {
                end_receipt(c);
                if let Some(feed) = c.feed.as_mut() {
                    feed.ended = true;
                }
                outcome = Step::BodyEnded;
            }
            Some(http1::Event::End | http1::Event::Upgrade) => {
                end_receipt(c);
                outcome = match c.building.take() {
                    Some(building) => take_upgrade(c, building, |c, building| {
                        c.seq += 1;
                        c.paused = true;
                        let (request, message, send_continue) = finish_request(c, building);
                        Step::Dispatch(request, message, send_continue)
                    }),
                    None => Step::Again,
                };
            }
            Some(http1::Event::Informational(_)) => outcome = Step::Again,
            None => {
                if consumed > 0 {
                    outcome = Step::Again;
                } else if c.building.as_ref().is_some_and(streams) {
                    // The input holds no more of the body: node's parser has
                    // already called the handler by now.
                    outcome = dispatch_streamed(c);
                } else if let Some(building) = c.building.take_if(|b| withholds_body(b)) {
                    outcome = take_upgrade(c, building, |c, building| {
                        c.building = Some(building);
                        dispatch_streamed(c)
                    });
                }
            }
        }
        c.input.drain(..consumed.min(c.input.len()));
        c.shrink_input();
        if matches!(outcome, Step::Again) {
            continue;
        }
        return outcome;
    }
}

/// Whether the request takes its connection over at its head: a CONNECT, which
/// Node gives to `'connect'` and never to `'request'`. `Bun.serve` answers it.
fn tunnels(building: &Building) -> bool {
    building.method == "CONNECT" && building.body_limit.is_none()
}

/// [`tunnels`], or an upgrade that somebody claims.
fn takes_over(c: &Conn, building: &Building) -> bool {
    let server = c.server.address();
    tunnels(building)
        || building.websocket && perry_ext_ws::has_attached_server(server)
        || building.upgrade && has_listener(server, "upgrade")
}

/// The decoder's own limits count every byte of a line or a head, so they
/// leave room for what [`counted_bytes`] does not count. They end a head that
/// grows past `max_header_size` before it is whole. A small `max_header_size`
/// lowers neither: the blanks ahead of a value do not count, and the line limit
/// also holds for the size line of a chunk.
fn request_decoder(max_header_size: usize) -> http1::Decoder {
    let counted = max_header_size.max(limits::MAX_HEADER_SIZE);
    let limits = http1::Limits {
        head_bytes: counted.saturating_add(16 * 1024),
        line_bytes: counted.saturating_add(64),
        ..Default::default()
    };
    http1::Decoder::new(http1::Mode::Request, limits)
}

/// The bytes node counts against `maxHeaderSize`: the target and every field's
/// name and value, without the method, the version and what separates them.
fn counted_bytes(head: &http1::Head) -> usize {
    let field = |h: &http1::Header| h.name.len() + h.value.len();
    head.target.len() + head.headers.iter().map(field).sum::<usize>()
}

/// Make up the `Host` the decoder insists on, as the first field, for a head
/// without one. False for a head that has it.
fn add_host(input: &mut Vec<u8>) -> bool {
    let is_host = |line: &[u8]| line.len() > 4 && line[..5].eq_ignore_ascii_case(b"host:");
    // The decoder skips one empty line ahead of the request line.
    let blank = if input.starts_with(b"\r\n") { 2 } else { 0 };
    let mut lines = input[blank..].split_inclusive(|b| *b == b'\n');
    let Some(first) = lines.next().map(|line| blank + line.len()) else {
        return false;
    };
    if lines.take_while(|line| line.len() > 2).any(is_host) {
        return false;
    }
    input.splice(first..first, *b"Host: -\r\n");
    true
}

/// Whether `building` is handed to its handler before its body is complete.
/// `Bun.serve` builds a finished `Request`, so it waits for the end too.
/// An upgrade or CONNECT waits for its end: what follows it is not a body,
/// and its routing is decided there.
fn streams(building: &Building) -> bool {
    !building.upgrade
        && !building.websocket
        && building.method != "CONNECT"
        && building.body_limit.is_none()
}

/// `Bun.serve`'s `maxRequestBodySize`; `None` for a `node:http` server.
fn body_limit(server: ServerOwner) -> Option<usize> {
    match server {
        ServerOwner::Http(_) => None,
        ServerOwner::Legacy(id) => with_base_server(id, |s| s.bun_body_limit).flatten(),
    }
}

/// Whether the client of an upgrade request waits for the `100 Continue` that
/// only its dispatch sends, so its end would never arrive.
fn withholds_body(building: &Building) -> bool {
    building.upgrade
        && building.expects_continue
        && building.version != 0
        && !building.continue_sent
        && building.body.is_empty()
}

/// Route an upgrade request away from `'request'`. `otherwise` takes any other
/// request.
fn take_upgrade(
    c: &mut Conn,
    building: Building,
    otherwise: impl FnOnce(&mut Conn, Building) -> Step,
) -> Step {
    // `ws`'s own precedence: an attached `WebSocketServer` answers before the
    // `'upgrade'` listeners.
    let step = if building.websocket && perry_ext_ws::has_attached_server(c.server.address()) {
        Step::WebSocket(building)
    } else if building.upgrade && has_listener(c.server.address(), "upgrade") {
        Step::Upgrade(building)
    } else {
        // Node serves an upgrade without a listener as an ordinary request.
        return otherwise(c, building);
    };
    c.paused = true;
    step
}

/// Stop the receipt deadline, keeping where it started ([`callback_threw`]).
fn end_receipt(c: &mut Conn) {
    if let Clock::Receiving(start) = c.clock {
        c.receipt_start = start;
    }
    c.clock = Clock::Off;
}

/// Dispatch the request being built before its body is complete. The body
/// decoded so far opens the connection's feed.
fn dispatch_streamed(c: &mut Conn) -> Step {
    let Some(mut building) = c.building.take() else {
        return Step::Again;
    };
    c.seq += 1;
    c.paused = true;
    c.feed = Some(BodyFeed {
        bytes: std::mem::take(&mut building.body),
        trailers: Vec::new(),
        ended: false,
        read_stopped: false,
        reuse: None,
    });
    let (request, mut message, send_continue) = finish_request(c, building);
    message.body_open = true;
    Step::Dispatch(request, message, send_continue)
}

fn decode_after(id: &RootedSocket, mut initial: Option<Turn>) {
    loop {
        // Head/body/trailer steps do not run JS or allocate GC objects.
        // Keep the same proven parser until an externally visible action.
        let Some(turn) = initial.take().or_else(|| with_conn(id, decode_turn)) else {
            return;
        };
        let fired = apply_deadline(id, turn.clock, turn.remaining);
        if turn.gone || fired && with_conn(id, |c| c.closing || c.destroyed).unwrap_or(true) {
            return;
        }
        let (server, seq) = (turn.server, turn.seq);
        match turn.step {
            Step::Idle => {
                settle_turn(id, server, turn.feed, turn.input_due);
                return;
            }
            Step::Again => continue,
            Step::BodyEnded => {
                // Parked, as between requests: `end_feed` re-arms it.
                park_deadline(id);
                continue;
            }
            Step::Continue => {
                write_raw(id, b"HTTP/1.1 100 Continue\r\n\r\n");
                continue;
            }
            Step::Dispatch(mut request, message, send_continue) => {
                // A streamed request's deadline keeps running for its body.
                let streamed = message.body_open;
                if !streamed {
                    park_deadline(id);
                }
                // The messages are born outside the connection borrow: a
                // birth allocates. Nothing allocates between the last one
                // and the queue, where the server's scanner reaches them.
                // node's `new server[kIncomingMessage](socket)`.
                let roots = perry_ffi::TransientRootScope::enter();
                let request_class = match server {
                    ServerOwner::Http(_) => {
                        let owner = roots.root_nanbox(crate::server::http_server::object::value(
                            server.address(),
                        ));
                        crate::server::http_server::object::message_class(&owner, false)
                    }
                    ServerOwner::Legacy(id) => {
                        with_base_server(id, |s| s.request_class).filter(|value| {
                            perry_ffi::JsValue::from_bits(value.to_bits()).is_pointer()
                        })
                    }
                };
                let req = roots.root_nanbox(unsafe {
                    crate::server::request_payload::alloc_parsed_request(
                        message,
                        id.value(),
                        request_class,
                        || {
                            with_conn(id, |c| (c.peer_address.clone(), c.peer_port))
                                .unwrap_or_default()
                        },
                    )
                });
                let response = match server {
                    // The dispatch constructs `server[kServerResponse]` once,
                    // from the socket and the route.
                    ServerOwner::Http(_) => {
                        request.route = response_route(id.value(), seq);
                        id.value()
                    }
                    ServerOwner::Legacy(server) => {
                        let limits = limits::registry_request_limits(server);
                        begin_exchange(id, &limits);
                        let max = limits.max_requests;
                        alloc_http1_server_response_for_turnloop(id.value(), seq, req.get(), max)
                    }
                };
                if streamed {
                    // The socket's traced edge to the request its feed pushes to.
                    let state = roots.root_nanbox(net::state(id.value()));
                    net::own_set(state.get(), INCOMING_KEY, req.get());
                }
                request.server_handle = server.address();
                request.request = req.get();
                request.response = response;
                crate::server::http_server::queue_server_pending(request);
                // Outside the connection borrow: `write_raw` takes the same
                // lock, and `std::sync::Mutex` is not reentrant.
                if send_continue {
                    write_raw(id, b"HTTP/1.1 100 Continue\r\n\r\n");
                }
                if !streamed {
                    settle_turn(id, server, turn.feed, turn.input_due);
                    return;
                }
                // A streamed request's body may already be in the input.
            }
            Step::Upgrade(building) => {
                cancel_deadline(id);
                release_input(id);
                on_upgrade(id, building);
                return;
            }
            Step::WebSocket(building) => {
                cancel_deadline(id);
                release_input(id);
                on_websocket(id, building);
                return;
            }
            Step::TooLarge => {
                write_raw(
                    id,
                    b"HTTP/1.1 413 Request Entity Too Large\r\nConnection: close\r\n\r\n",
                );
                finish_and_close(id);
                return;
            }
            Step::Failed(error) => {
                bad_request(id, error);
                // Closing, or the program's: either way its bytes are not kept.
                release_input(id);
                return;
            }
        }
    }
}

pub(crate) fn has_listener(server_handle: i64, name: &str) -> bool {
    // A server built on its JavaScript receiver keeps its listeners on that
    // receiver's EventEmitter, not in the native lists; `fire_upgrade_listeners`
    // emits there too.
    if crate::server::http_server::object::state(server_handle).is_some() {
        let scope = TransientRootScope::enter();
        let server = scope.root_nanbox(crate::server::http_server::object::value(server_handle));
        let event = perry_ffi::alloc_string(name);
        let event = f64::from_bits(JsValue::from_string_ptr(event.as_raw()).bits());
        let count = unsafe { perry_ffi::runtime_call(server.get(), b"listenerCount", &[event]) };
        unsafe extern "C" {
            fn js_is_truthy(v: f64) -> i32;
        }
        return unsafe { js_is_truthy(count) != 0 };
    }
    with_base_server(server_handle, |server| {
        server.listeners.get(name).is_some_and(|l| !l.is_empty())
    })
    .unwrap_or(false)
}

/// The value of the last header line named `name`.
fn last_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .rfind(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// The lowercase-keyed map of a request that stays a registry handle; an
/// object request builds node's `headers` from its raw list instead.
fn lowercase_headers(headers: &[(String, String)]) -> HashMap<String, String> {
    headers
        .iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
        .collect()
}

fn building_from(head: http1::Head) -> Building {
    let raw_headers: Vec<(String, String)> = head
        .headers
        .into_iter()
        .map(|header| (header.name, crate::latin1::decode(header.value)))
        .collect();
    let connection = last_header(&raw_headers, "connection").map(str::to_owned);
    let upgrade_to = last_header(&raw_headers, "upgrade");
    let websocket_upgrade = upgrade_to.is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
        && last_header(&raw_headers, "sec-websocket-key").is_some();
    let upgrade = upgrade_to.is_some()
        && connection.as_deref().is_some_and(|v| {
            v.to_ascii_lowercase()
                .split(',')
                .any(|t| t.trim() == "upgrade")
        });
    let expects_continue = last_header(&raw_headers, "expect")
        .is_some_and(|v| v.to_ascii_lowercase().contains("100-continue"));
    Building {
        method: head.method,
        url: head.target,
        raw_headers,
        body: Vec::new(),
        trailers: Vec::new(),
        version: head.version,
        expects_continue,
        continue_sent: false,
        connection,
        upgrade,
        websocket: upgrade && websocket_upgrade,
        body_limit: None,
    }
}

/// Turn a fully decoded request into the `(req, res)` handle pair the pump
/// dispatches.
fn finish_request(c: &mut Conn, building: Building) -> (HttpPendingRequest, ParsedRequest, bool) {
    let parsed = ParsedRequest {
        method: building.method.clone(),
        url: building.url,
        raw_headers: building.raw_headers,
        body: building.body,
        trailers: building.trailers,
        version: building.version,
        body_open: false,
    };

    // `'checkContinue'` listeners of a server object are counted at dispatch:
    // `listenerCount` is JavaScript, which must not run inside this borrow.
    let is_check_continue = building.expects_continue
        && building.version != 0
        && match c.server {
            ServerOwner::Http(_) => true,
            ServerOwner::Legacy(id) => with_base_server(id, |server| {
                server
                    .listeners
                    .get("checkContinue")
                    .is_some_and(|l| !l.is_empty())
            })
            .unwrap_or(false),
        };
    // Node's `100 Continue` is automatic unless a `'checkContinue'` listener
    // takes over. hyper sent it when the body was polled; here the caller
    // sends it as soon as the head says the client is waiting, once it has
    // released the connection borrow.
    let send_continue = building.expects_continue && !is_check_continue && !building.continue_sent;

    c.active = Some(Active {
        seq: c.seq,
        // A heap request's `'aborted'` comes from its parked response
        // (the reaper's dead-connection pass), never from this word.
        request_handle: 0,
        method: building.method,
        version: building.version,
        connection: building.connection,
        encoder: None,
        framing: Framing::Sized(0),
        head_sent: false,
        pending_head: Vec::new(),
        keep_alive: true,
        continue_sent: building.continue_sent,
        awaits_continue: is_check_continue && !building.continue_sent,
    });

    (
        HttpPendingRequest {
            exchange_slot: None,
            server_handle: c.server.address(),
            // Both born by the dispatch step, outside this connection borrow.
            request: f64::from_bits(JsValue::UNDEFINED.bits()),
            response: f64::from_bits(JsValue::UNDEFINED.bits()),
            route: None,
            h2_stream_handle: 0,
            h2_stream_headers: Vec::new(),
            is_check_continue,
        },
        parsed,
        send_continue,
    )
}

// ── Response side, called from `ServerResponse` on the main thread ──────────

/// Whether `seq` still names the request this connection is answering.
fn owns(c: &Conn, seq: u64) -> bool {
    c.active.as_ref().is_some_and(|a| a.seq == seq) && !c.destroyed
}

/// Decide the response's `Connection` / `Keep-Alive` headers and whether the
/// connection survives it.
fn prepare_headers(c: &mut Conn, shape: &mut ResponseShape) -> Prepared {
    let (version, connection, method) = {
        let active = c.active.as_ref().expect("an active request");
        let method = active.method.clone();
        (active.version, active.connection.clone(), method)
    };
    let server_closing = match c.server {
        ServerOwner::Http(link) => !net::is_listening(link),
        ServerOwner::Legacy(id) => {
            with_base_server(id, |server| !server.listening).unwrap_or(false)
        }
    };
    // The client may never send a body it was not told to continue.
    let body_unasked = c.active.as_ref().is_some_and(|a| a.awaits_continue);
    // node: a coding on a response without a body ends the connection, and
    // HTTP/1.0 is kept only for a length the handler set.
    let header = |name: &str| {
        let mut headers = shape.headers.iter();
        headers.find(|(k, _)| k.eq_ignore_ascii_case(name))
    };
    let unframed = matches!(shape.status, 204 | 304)
        && header("transfer-encoding").is_some_and(|(_, v)| wire::names_chunked(v))
        || version == 0 && (shape.auto_content_length || header("content-length").is_none());
    // With both framing headers removed the body has no end but the connection's.
    let framed = |name: &str| header(name).is_some();
    let endless = shape.removed.transfer_encoding
        && !framed("content-length")
        && !framed("transfer-encoding")
        && !wire::body_forbidden(shape.status, &method);
    let default_connection = if server_closing || body_unasked || unframed {
        Some("close".to_string())
    } else {
        connection
    };
    let is_connection = |(name, _): &(String, String)| name.eq_ignore_ascii_case("connection");
    let explicit = shape.headers.iter().any(is_connection);
    shape.apply_default_connection_headers_for(
        version,
        default_connection.as_deref(),
        c.keep_alive_timeout_ms,
        c.max_requests,
    );
    let keep_alive = shape
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("connection"))
        .is_some_and(|(_, v)| v.eq_ignore_ascii_case("keep-alive"));
    if keep_alive && c.at_limit && !explicit {
        // node asks the client to close and leaves the connection open.
        shape
            .headers
            .retain(|(name, _)| !name.eq_ignore_ascii_case("keep-alive"));
        if let Some((_, value)) = shape.headers.iter_mut().find(|h| is_connection(h)) {
            *value = "close".to_string();
        }
    }
    if shape.removed.connection && !explicit {
        shape
            .headers
            .retain(|h| !is_connection(h) && !h.0.eq_ignore_ascii_case("keep-alive"));
    }
    if let Some(active) = c.active.as_mut() {
        active.keep_alive = keep_alive && !endless;
    }
    Prepared {
        keep_alive,
        endless,
    }
}

struct Prepared {
    /// What the head tells the client.
    keep_alive: bool,
    /// The connection closes after this response, whatever the head says.
    endless: bool,
}

/// A body of so many bytes is sent from where it is; copying a smaller one
/// behind its head costs less than a second range for the kernel.
const BODY_OF_ITS_OWN: usize = 4096;

/// `res.end()` on a fully buffered response. `notify` builds a callback that
/// runs once the response bytes have been handed to the OS. Returns whether
/// that callback was armed; when it was not, `notify` was never called.
pub(crate) fn send_response_notified(
    conn_id: &RootedSocket,
    seq: u64,
    mut shape: ResponseShape,
    notify: Option<&mut dyn FnMut() -> f64>,
) -> bool {
    let bytes = with_conn(conn_id, |c| {
        if !owns(c, seq) {
            return None;
        }
        let Prepared {
            keep_alive,
            endless,
        } = prepare_headers(c, &mut shape);
        let (method, version) = {
            let a = c.active.as_ref().expect("an active request");
            (a.method.clone(), a.version)
        };
        let body = std::mem::take(&mut shape.body);
        // An HTTP/1.0 response that will close the connection is close-delimited
        // in Node, with no length header — but only when the length was Perry's
        // own synthesis; a handler that set `Content-Length` keeps it.
        let eof_framed = version == 0 && !keep_alive && shape.auto_content_length || endless;
        let framing = wire::framing_for(
            &shape.headers,
            shape.status,
            &method,
            version,
            // end() already synthesized a length if the headers were open.
            // A buffered body cannot change framing committed by writeHead().
            None,
            eof_framed,
        );
        if framing == Framing::UntilClose && !endless && !shape.removed.connection {
            shape.headers.retain(|(name, _)| {
                !name.eq_ignore_ascii_case("connection") && !name.eq_ignore_ascii_case("keep-alive")
            });
            shape.headers.push(("Connection".into(), "close".into()));
            if let Some(active) = c.active.as_mut() {
                active.keep_alive = false;
            }
        }
        wire::align_headers(&mut shape.headers, framing, shape.auto_content_length);
        let message = shape.status_message.as_deref();
        // A sized body that is whole follows its head as it is.
        if framing == Framing::Sized(body.len() as u64)
            && shape.trailers.is_empty()
            && let Some(mut out) = wire::plain_head(shape.status, message, &shape.headers, framing)
        {
            if !joins_body(&shape, framing) {
                out = latin1::encode_head(out);
            }
            if let Some(active) = c.active.as_mut() {
                active.head_sent = true;
                active.framing = framing;
            }
            if body.len() >= BODY_OF_ITS_OWN {
                return Some((out, body, framing));
            }
            out.extend_from_slice(&body);
            return Some((out, Vec::new(), framing));
        }
        let head = match wire::encode_head(shape.status, message, &shape.headers, framing) {
            Ok(head) => head,
            // A response the encoder refuses (a header the handler set that is
            // not a valid field, a declared length that contradicts the body)
            // must not silently vanish: answer 500 and close, which is what
            // Node does for an invalid outgoing header it catches late.
            Err(_message) => {
                return Some((
                    b"HTTP/1.1 500 Internal Server Error\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                        .to_vec(),
                    Vec::new(),
                    Framing::UntilClose,
                ))
            }
        };
        let mut out = match joins_body(&shape, framing) {
            true => head.bytes,
            false => latin1::encode_head(head.bytes),
        };
        if !matches!(framing, Framing::NoBody) {
            match head.encoder {
                Some(mut encoder) => {
                    if !body.is_empty() {
                        let _ = encoder.body(&body, &mut out);
                    }
                    let trailers: Vec<http1::Header> = shape
                        .trailers
                        .iter()
                        .map(|(name, value)| http1::Header {
                            name: name.clone(),
                            value: latin1::encode_field(value),
                        })
                        .collect();
                    let _ = encoder.finish(&trailers, &mut out);
                }
                None => out.extend_from_slice(&body),
            }
        }
        if let Some(active) = c.active.as_mut() {
            active.head_sent = true;
            active.framing = framing;
        }
        Some((out, Vec::new(), framing))
    });
    let Some(Some((head, body, framing))) = bytes else {
        return false;
    };
    let armed = write_two_notified(conn_id, &head, &body, notify);
    complete_response(conn_id, seq, framing);
    armed
}

/// Commit the head of request `seq`'s response as `len` sized bytes on a
/// connection that stays open, and answer the `keepAliveTimeout` it
/// advertises. `None`, having changed nothing, for any other exchange.
pub(crate) fn commit_sized_head(conn_id: f64, seq: u64, len: u64) -> Option<(RootedSocket, f64)> {
    with_projected_conn(conn_id, |c| {
        let listening = matches!(c.server, ServerOwner::Http(link) if net::is_listening(link));
        if !listening || c.max_requests > 0.0 || !owns(c, seq) {
            return None;
        }
        let timeout = c.keep_alive_timeout_ms;
        let active = c.active.as_mut()?;
        if active.version != 1
            || active.head_sent
            || active.method == "HEAD"
            || active
                .connection
                .as_deref()
                .is_some_and(|v| !v.eq_ignore_ascii_case("keep-alive"))
        {
            return None;
        }
        active.keep_alive = true;
        active.framing = Framing::Sized(len);
        Some(timeout)
    })
}

/// The sized length [`commit_sized_head`] committed for request `seq`, while
/// its response is still owed.
pub(crate) fn committed_length(conn_id: f64, seq: u64) -> Option<(RootedSocket, u64)> {
    with_projected_conn(conn_id, |c| match c.active.as_ref() {
        Some(a) if a.seq == seq && !a.head_sent && !c.destroyed => match a.framing {
            Framing::Sized(len) => Some(len),
            _ => None,
        },
        _ => None,
    })
}

/// Writes a head and its body.
type WriteMessage<'a> = dyn FnMut(&[u8], &[u8]) + 'a;

/// Send the whole message [`commit_sized_head`] committed: `message` gives its
/// head and its body once the callback of `notify` is registered.
pub(crate) fn send_committed(
    conn_id: &RootedSocket,
    seq: u64,
    len: u64,
    notify: &mut dyn FnMut() -> f64,
    message: &mut dyn FnMut(&mut WriteMessage<'_>),
) {
    if conn_id.is_current() {
        let user = net::write_callback(conn_id.value(), notify());
        message(&mut |head, body| write_two(conn_id, head, body, user));
    }
    complete_response(conn_id, seq, Framing::Sized(len));
}

/// Write an interim (1xx) response on the connection answering `seq`.
///
/// `res.writeContinue()` and `res.writeProcessing()` were no-ops on the hyper
/// path — hyper sent `100 Continue` itself when it first polled the body, and
/// 102 was never sent at all. On turnloop nothing is automatic once a
/// `'checkContinue'` listener has taken the request over, so the call has to
/// reach the wire.
/// The callback contract is that of [`send_response_notified`].
pub(crate) fn send_interim(
    conn_id: &RootedSocket,
    seq: u64,
    bytes: &[u8],
    notify: Option<&mut dyn FnMut() -> f64>,
) {
    let ours = with_conn(conn_id, |c| {
        let owned = owns(c, seq);
        let Some(active) = c.active.as_mut().filter(|_| owned) else {
            return false;
        };
        let is_continue = bytes.starts_with(b"HTTP/1.1 100 ");
        active.awaits_continue &= !is_continue;
        !(is_continue && active.continue_sent)
    })
    .unwrap_or(false);
    if ours {
        write_raw_notified(conn_id, bytes, notify);
    }
}

/// Whether the head goes out in one string with the first of the body.
fn joins_body(shape: &ResponseShape, framing: Framing) -> bool {
    use crate::server::response::FirstChunk;
    match shape.first {
        FirstChunk::Text => !matches!(framing, Framing::NoBody | Framing::Chunked),
        FirstChunk::EmptyText => framing != Framing::NoBody,
        FirstChunk::Other => false,
    }
}

/// `res.flushHeaders()` / the first `res.write(...)`: encode the head and
/// stream the body afterwards. `defer_head` keeps the head unsent until the
/// first body bytes or the terminator (a corked first write); otherwise it is
/// sent now.
pub(crate) fn begin_stream(
    conn_id: &RootedSocket,
    seq: u64,
    mut shape: ResponseShape,
    defer_head: bool,
) -> bool {
    let prepared = with_conn(conn_id, |c| {
        if !owns(c, seq) {
            return None;
        }
        let endless = prepare_headers(c, &mut shape).endless;
        let (method, version) = {
            let a = c.active.as_ref().expect("an active request");
            (a.method.clone(), a.version)
        };
        let framing = wire::framing_for(
            &shape.headers,
            shape.status,
            &method,
            version,
            None,
            endless,
        );
        wire::align_headers(&mut shape.headers, framing, shape.auto_content_length);
        let head = match wire::encode_head(
            shape.status,
            shape.status_message.as_deref(),
            &shape.headers,
            framing,
        ) {
            Ok(head) => head,
            Err(_message) => return None,
        };
        let active = c.active.as_mut().expect("an active request");
        active.head_sent = true;
        active.framing = framing;
        active.encoder = head.encoder;
        if defer_head {
            active.pending_head = match joins_body(&shape, framing) {
                true => head.bytes,
                false => latin1::encode_head(head.bytes),
            };
            return Some(Vec::new());
        }
        Some(head.bytes)
    });
    let Some(Some(head_bytes)) = prepared else {
        return false;
    };
    if !head_bytes.is_empty() {
        write_raw(conn_id, &head_bytes);
    }
    true
}

/// The length of the head `begin_stream` encoded but has not sent yet (node's
/// `_header.length` while `_headerSent` is false).
pub(crate) fn unsent_head_len(conn_id: &RootedSocket, seq: u64) -> usize {
    with_conn(conn_id, |c| {
        if owns(c, seq) {
            c.active
                .as_ref()
                .map_or(0, |active| active.pending_head.len())
        } else {
            0
        }
    })
    .unwrap_or(0)
}

/// Whether the response `seq` frames its body with `Transfer-Encoding:
/// chunked` (node's `msg.chunkedEncoding`). False once the connection no
/// longer owns the response.
pub(crate) fn body_is_chunked(conn_id: &RootedSocket, seq: u64) -> bool {
    with_conn(conn_id, |c| {
        owns(c, seq)
            && c.active
                .as_ref()
                .is_some_and(|active| matches!(active.framing, Framing::Chunked))
    })
    .unwrap_or(false)
}

/// Whether the response `seq` is one that has no body on the wire.
pub(crate) fn omits_body(conn_id: &RootedSocket, seq: u64) -> bool {
    with_conn(conn_id, |c| {
        owns(c, seq)
            && c.active
                .as_ref()
                .is_some_and(|active| matches!(active.framing, Framing::NoBody))
    })
    .unwrap_or(false)
}

/// A streaming `res.write(chunk)`. The callback contract is that of
/// [`send_response_notified`].
pub(crate) fn send_body_notified(
    conn_id: &RootedSocket,
    seq: u64,
    bytes: &[u8],
    notify: Option<&mut dyn FnMut() -> f64>,
) -> bool {
    let framed = with_conn(conn_id, |c| {
        if !owns(c, seq) {
            return None;
        }
        let active = c.active.as_mut().expect("an active request");
        // An unsent head goes out in front of the first body bytes.
        let mut out = std::mem::take(&mut active.pending_head);
        if matches!(active.framing, Framing::NoBody) {
            // A HEAD (or 204/304) response writes no body bytes, but the call
            // still succeeds — Node accepts the write and drops it.
            return Some(out);
        }
        out.reserve(bytes.len() + 16);
        match active.encoder.as_mut() {
            Some(encoder) => {
                let _ = encoder.body(bytes, &mut out);
            }
            None => out.extend_from_slice(bytes),
        }
        Some(out)
    });
    let Some(Some(out)) = framed else {
        return false;
    };
    write_raw_notified(conn_id, &out, notify);
    true
}

/// A streaming `res.end()`: close the body framing and finish the exchange.
/// The callback contract is that of [`send_response_notified`].
pub(crate) fn finish_body_notified(
    conn_id: &RootedSocket,
    seq: u64,
    trailers: &[(String, String)],
    notify: Option<&mut dyn FnMut() -> f64>,
) -> bool {
    let framed = with_conn(conn_id, |c| {
        if !owns(c, seq) {
            return None;
        }
        let active = c.active.as_mut().expect("an active request");
        // An unsent head goes out in front of the terminator.
        let mut out = std::mem::take(&mut active.pending_head);
        if let Some(encoder) = active.encoder.as_mut() {
            let headers: Vec<http1::Header> = trailers
                .iter()
                .map(|(name, value)| http1::Header {
                    name: name.clone(),
                    value: latin1::encode_field(value),
                })
                .collect();
            let _ = encoder.finish(&headers, &mut out);
        }
        Some((out, active.framing))
    });
    let Some(Some((out, framing))) = framed else {
        return false;
    };
    let armed = write_raw_notified(conn_id, &out, notify);
    complete_response(conn_id, seq, framing);
    armed
}

/// Retire the answered request and decide the connection's fate.
fn complete_response(conn_id: &RootedSocket, seq: u64, framing: Framing) {
    let mut body_open = false;
    let decision = with_conn(conn_id, |c| {
        if !owns(c, seq) {
            return None;
        }
        let keep_alive = c.active.as_ref().is_some_and(|a| a.keep_alive);
        c.active = None;
        // A close-delimited body ends *by* closing, so the connection cannot
        // be reused whatever the headers said.
        let reusable = keep_alive
            && framing != Framing::UntilClose
            && !c.closing
            && !c.read_eof
            && !is_stopped_bun_server(c.server);
        if let Some(feed) = c.feed.as_mut() {
            // The request's body is still arriving, or not yet pushed. Node
            // keeps the connection and dumps what nobody reads; the next
            // request is decoded once this body has ended (`end_feed`).
            feed.reuse = reusable.then(Instant::now);
            c.idle_close_ms = 0;
            body_open = reusable;
            return if reusable { None } else { Some(None) };
        }
        c.paused = false;
        // `reset` refuses a decoder the request itself made unreusable (a
        // `Connection: close` request, an unframed body). Trusting the
        // response headers alone would leave the next request parsed
        // against a decoder that never restarted.
        // One a throw stopped is never read again.
        let reuse = reusable && (c.callback_threw.is_some() || c.decoder.reset().is_ok());
        Some(reuse.then(|| {
            c.idle_close_ms = 0;
            c.clock = Clock::KeepAlive(Instant::now());
            // A pipelined request may already be buffered.
            decode_turn(c)
        }))
    });
    match decision {
        Some(Some(Some(turn))) => {
            decode_after(conn_id, Some(turn));
            inactivity::arm_idle_close(conn_id);
        }
        Some(Some(None)) => finish_and_close(conn_id),
        _ if body_open => inactivity::arm_idle_close(conn_id),
        _ => {}
    }
}

/// Give the request being answered its [`limits::RequestLimits`], and count it
/// against `maxRequestsPerSocket`. Returns whether it is past that limit.
pub(crate) fn begin_exchange(id: &RootedSocket, limits: &limits::RequestLimits) -> bool {
    with_conn(id, |c| {
        c.keep_alive_timeout_ms = limits.keep_alive_timeout;
        c.max_requests = limits.max_requests;
        // node counts only HTTP/1.1 requests, and only under a limit.
        let counted =
            limits.request_limit > 0.0 && c.active.as_ref().is_some_and(|a| a.version == 1);
        c.requests += u64::from(counted);
        c.at_limit = counted && limits.request_limit <= c.requests as f64;
        let past = counted && limits.request_limit < c.requests as f64;
        if let Some(active) = c.active.as_mut().filter(|_| past) {
            active.awaits_continue = false;
        }
        past
    })
    .unwrap_or(false)
}

/// What [`begin_exchange`] said of the request being answered.
pub(crate) fn past_limit(id: &RootedSocket) -> bool {
    with_conn(id, |c| c.at_limit && c.max_requests < c.requests as f64).unwrap_or(false)
}

/// The code and reason of the error a throwing parser callback leaves.
type ThrownCallback = (&'static str, &'static str);
pub(crate) const HEAD_THREW: ThrownCallback = ("HPE_CB_HEADERS_COMPLETE", "User callback error");
pub(crate) const BODY_THREW: ThrownCallback = ("HPE_JS_EXCEPTION", "JS Exception");

/// JavaScript threw inside a parser callback: node's parser drops the input it
/// was reading and refuses what follows it. The response is still the program's
/// to send. The message never completes, so its receipt deadline runs on and
/// closes the connection of a silent peer.
pub(crate) fn callback_threw(id: &RootedSocket, error: ThrownCallback) {
    let Some(feed) = with_conn(id, |c| {
        c.callback_threw = Some(error);
        end_receipt(c);
        c.input.clear();
        c.building = None;
        c.feed.take()
    }) else {
        return;
    };
    refresh_deadline(id);
    settle_input(id);
    let Some(feed) = feed else { return };
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(id.value()));
    net::own_set(
        state.get(),
        INCOMING_KEY,
        f64::from_bits(JsValue::UNDEFINED.bits()),
    );
    if feed.read_stopped {
        set_reading(id, true);
    }
    drop(feed);
    if with_conn(id, |c| c.active.is_none() && !c.closing) == Some(true) {
        await_next(id);
    }
}

/// Retire request `seq` unanswered if a throw stopped its connection's parser
/// after decoding it: node's parser never reached it.
pub(crate) fn discard_after_throw(id: &RootedSocket, seq: u64) -> bool {
    let discard = with_conn(id, |c| {
        let discard = c.callback_threw.is_some() && owns(c, seq);
        if discard {
            c.active = None;
        }
        discard
    })
    .unwrap_or(false);
    if discard {
        await_next(id);
    }
    discard
}

fn await_next(id: &RootedSocket) {
    with_conn(id, |c| {
        c.paused = false;
        c.clock = Clock::KeepAlive(Instant::now());
    });
    settle_input(id);
    inactivity::arm_idle_close(id);
}

/// `res.destroy()` / `socket.destroy()` on the turnloop connection.
pub(crate) fn destroy_connection(conn_id: &RootedSocket) {
    note_aborted(conn_id);
    hold_until_closed(conn_id);
    net::destroy(conn_id.value());
}

/// A teardown in progress keeps the loop alive even on an `unref()`ed socket,
/// as libuv's shutdown and closing handle do: `server.close()` waits for it.
fn hold_until_closed(conn_id: &RootedSocket) {
    if conn_id.is_current() && !net::has_ref(conn_id.value()) {
        net::set_ref(conn_id.value(), true);
    }
}

fn finish_and_close(conn_id: &RootedSocket) {
    cancel_deadline(conn_id);
    // A WebSocket's close also waits for its peer, which holds nothing.
    if !is_websocket(conn_id) {
        hold_until_closed(conn_id);
    }
    with_conn(conn_id, |c| c.closing = true);
    // What still arrives is dropped; left unread, it would turn the close
    // into a reset that can take the response with it.
    release_input(conn_id);
    if net::shutdown(conn_id.value(), 0).is_err() {
        net::destroy(conn_id.value());
    }
}

/// A request the decoder refused.
fn bad_request(conn_id: &RootedSocket, error: turnloop_http::Error) {
    let Some((in_body, input)) = with_conn(conn_id, |c| {
        let in_body = c.building.is_some() || c.feed.as_ref().is_some_and(|f| !f.ended);
        (in_body, std::mem::take(&mut c.input))
    }) else {
        return;
    };
    let (code, reason) = client_error::parse_failure(error, &input, in_body);
    if code == client_error::MISSING_HOST {
        // Node parses this request and refuses it itself: no `'clientError'`.
        answer_and_close(conn_id, code);
        return;
    }
    let kind = ClientErrorKind::Parse {
        reason,
        raw_packet: Some(input),
    };
    fail(conn_id, code, kind, false);
}

/// Node's `socketOnError`: a `'clientError'` listener takes the socket over;
/// without one the default answer goes out and the connection closes.
fn fail(conn_id: &RootedSocket, code: &str, kind: ClientErrorKind, read_ended: bool) {
    let Some(server) = with_conn(conn_id, |c| c.server) else {
        return;
    };
    let listening = match server {
        // The pump invokes the live receiver's emit and observes its result.
        ServerOwner::Http(_) => true,
        ServerOwner::Legacy(id) => with_base_server(id, |s| {
            crate::server::http_server::server_has_event_listener(s, "clientError")
        })
        .unwrap_or(false),
    };
    // node's `socketOnError` answers only while no response head is out.
    let head_sent =
        with_conn(conn_id, |c| c.active.as_ref().is_some_and(|a| a.head_sent)).unwrap_or(false);
    if !listening || net::set_route(conn_id.value(), net::ROUTE).is_err() {
        if head_sent {
            destroy_connection(conn_id);
        } else {
            answer_and_close(conn_id, code);
        }
        return;
    }
    crate::socket_handover::hold(conn_id.value());
    cancel_deadline(conn_id);
    let request = with_conn(conn_id, |c| c.active.as_ref().map(|a| a.request_handle))
        .flatten()
        .unwrap_or(0);
    drop_exchange(conn_id);
    let sent = Received {
        read_ended,
        head_sent,
        request,
    };
    queue_client_error(conn_id, server.address(), code, kind, sent);
}

/// How far the exchange of a connection got before its failure.
#[derive(Default)]
struct Received {
    read_ended: bool,
    head_sent: bool,
    /// The request without its whole body, or 0.
    request: i64,
}

fn queue_client_error(
    conn_id: &RootedSocket,
    server_handle: i64,
    code: &str,
    kind: ClientErrorKind,
    received: Received,
) {
    use crate::server::http_server::{exchanges, object, object_handle};
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(server_handle));
    let slot = object::state(server_handle).map(|_| {
        exchanges::save(
            owner,
            conn_id.value(),
            if received.request == 0 {
                f64::from_bits(JsValue::UNDEFINED.bits())
            } else {
                crate::server::request::handle_to_pointer_f64(received.request)
            },
        )
    });
    let error = ClientError {
        exchange_slot: slot,
        socket: if slot.is_some() {
            f64::from_bits(JsValue::UNDEFINED.bits())
        } else {
            conn_id.value()
        },
        code: code.to_string(),
        kind,
        read_ended: received.read_ended,
        head_sent: received.head_sent,
    };
    with_base_server_mut(object_handle(owner.get()), move |server| {
        server.with_client_errors(|errors| errors.push_back(error));
    });
}

fn answer_and_close(conn_id: &RootedSocket, code: &str) {
    write_raw(conn_id, client_error::default_response(code));
    drop_exchange(conn_id);
    finish_and_close(conn_id);
}

fn drop_exchange(conn_id: &RootedSocket) {
    with_conn(conn_id, |c| {
        c.closing = true;
        c.building = None;
        c.feed = None;
        c.active = None;
    });
}

// ── Terminal completions ────────────────────────────────────────────────────

fn on_eof(id: &RootedSocket) {
    if is_websocket(id) {
        // An upgraded connection has no request in flight and no response to
        // finish; `ws` reports a missing close frame as 1006. Our own side is
        // closed here rather than by the ws layer, which owns the protocol and
        // not the connection — but only if the close handshake had not already
        // finished. Shutting down twice answers `ENOTCONN`, and answering that
        // with a destroy resets a connection whose answering close frame is
        // still on the wire.
        let shut = with_conn(id, |c| {
            c.read_eof = true;
            c.write_shut
        })
        .unwrap_or(false);
        if perry_ext_ws::native_socket::on_eof(id.value()) {
            finish_and_close(id);
        } else if shut {
            // The close handshake finished and our FIN went out first; this
            // FIN is the last thing either side sends (see `on_shutdown`).
            net::destroy(id.value());
        }
        return;
    }
    let state = with_conn(id, |c| {
        // A TLS connection reaches EOF twice — the peer's `close_notify` and
        // then the TCP FIN — and the close must only be driven once.
        let already = std::mem::replace(&mut c.read_eof, true) || c.closing;
        let partial = c.building.is_some() || c.input.iter().any(|b| !b"\r\n".contains(b));
        (already, c.active.is_some(), partial)
    });
    let Some((already, answering, partial)) = state else {
        return;
    };
    if already {
        return;
    }
    if (answering || with_conn(id, |c| c.feed.is_some()) == Some(true)) && defer_eof(id) {
        return;
    }
    settle_eof(id, answering, partial);
}

/// Node parses a request and runs its `'request'` listeners as the bytes
/// arrive, before it reads the EOF behind them. Here a decoded request waits
/// in its server's queue for the pump, and TLS hands over the last record and
/// the peer's `close_notify` in one read, so the EOF can land first. It waits
/// for the queue to drain, and for the request's decoded body to be pushed:
/// answering it now would abort a request whose handler has not seen it all
/// yet and shut the write side before the response.
fn defer_eof(id: &RootedSocket) -> bool {
    let Some(server_handle) = with_conn(id, |c| c.server).map(ServerOwner::address) else {
        return false;
    };
    let body_waits = with_conn(id, |c| {
        c.feed
            .as_ref()
            .is_some_and(|feed| !feed.bytes.is_empty() || feed.ended)
    })
    .unwrap_or(false);
    let queued = crate::server::http_server::with_base_server_mut(server_handle, |s| {
        let queued = !s.pending.is_empty() || body_waits;
        s.deferred_eofs |= queued;
        queued
    })
    .unwrap_or(false);
    if queued {
        with_conn(id, |c| c.eof_deferred = true);
    }
    queued
}

/// The EOFs `defer_eof` held for `server_handle`, once its queue is empty:
/// each request has run its handler, so an answered one has already closed
/// its connection and an unanswered one is aborted now.
pub(crate) fn settle_deferred_eofs(server_handle: i64) {
    let due = crate::server::http_server::with_base_server_mut(server_handle, |s| {
        s.pending.is_empty() && std::mem::take(&mut s.deferred_eofs)
    })
    .unwrap_or(false);
    if !due {
        return;
    }
    with_connections(server_handle, |id| {
        let state = with_conn(id, |c| {
            if !std::mem::take(&mut c.eof_deferred) || c.closing || c.destroyed {
                return None;
            }
            let partial = c.building.is_some() || c.input.iter().any(|b| !b"\r\n".contains(b));
            Some((c.active.is_some(), partial))
        })
        .flatten();
        if let Some((answering, partial)) = state {
            settle_eof(id, answering, partial);
        }
    });
}

fn settle_eof(id: &RootedSocket, answering: bool, partial: bool) {
    // A dispatched request whose body the EOF cut short is a parse error, as
    // it is for one still being decoded.
    let cut = with_conn(id, |c| c.feed.as_ref().is_some_and(|feed| !feed.ended)).unwrap_or(false);
    if answering && !cut {
        // The peer stopped sending before its response was written. Node's
        // server is not `httpAllowHalfOpen`, so `socketOnEnd` raises
        // `'aborted'` on the request (`abortIncoming`) and ends the socket; the
        // unfinished response is closed with it.
        note_aborted(id);
    }
    if cut || (partial && !answering) {
        let kind = ClientErrorKind::Parse {
            reason: "Invalid EOF state",
            raw_packet: None,
        };
        fail(id, "HPE_INVALID_EOF_STATE", kind, true);
        return;
    }
    finish_and_close(id);
}

/// The write side is shut down: every queued byte has left. Release the
/// descriptor.
///
/// Node's server socket ends an HTTP connection with `destroySoon()` —
/// `end()`, and `destroy()` on `'finish'` — so the handle is closed as soon as
/// the FIN is out, whichever side finished first. Waiting for the peer's EOF
/// instead would leak the descriptor: `on_eof` returns early on a connection
/// that is already `closing`, and a peer that FINed *before* the shutdown has
/// already had its EOF (#11452).
///
/// A WebSocket is the exception, as it is in Node: `ws` ends its socket and
/// lets it go when the peer's FIN arrives too, so the close is whichever of
/// this and that EOF comes second. Only a shutdown this layer asked for
/// (`closing`) counts.
fn on_shutdown(id: &RootedSocket) {
    let close = with_conn(id, |c| {
        if !c.closing {
            return false;
        }
        c.write_shut = true;
        !c.websocket || c.read_eof
    })
    .unwrap_or(false);
    if close {
        net::destroy(id.value());
    }
}

fn on_closed(id: &RootedSocket) {
    note_aborted(id);
    unsafe { close_parser(id.value()) };
}

fn on_timer(id: &RootedSocket) {
    if inactivity::left(id).is_some() && net::take_inactivity(id.value()) {
        inactivity::ended(id);
        return;
    }
    // The program may have changed the limits since this deadline was armed.
    if let Some(Some(server)) = with_conn(id, |c| {
        matches!(conn_deadline(c).0, Clock::Receiving(_)).then(|| c.server.address())
    }) {
        let interval = limits::refresh_receipt_limits(server);
        with_conn(id, |c| c.next_check = Instant::now() + interval);
    }
    match with_conn(id, |c| conn_deadline(c)) {
        Some((Clock::Receiving(_), Some(left))) if left.is_zero() => {
            with_conn(id, |c| {
                c.paused = true;
                c.clock = Clock::Off;
                c.building = None;
                c.input.clear();
            });
            fail(
                id,
                "ERR_HTTP_REQUEST_TIMEOUT",
                ClientErrorKind::Timeout,
                false,
            );
        }
        Some((Clock::KeepAlive(_), Some(left))) if left.is_zero() => {
            if !inactivity::waits_for_finish(id) {
                inactivity::idle_ended(id);
            }
        }
        _ => refresh_deadline(id),
    }
}

fn on_error(id: &RootedSocket, code: Option<&str>, syscall: Option<&str>, terminal: bool) {
    if is_websocket(id) {
        let message = code.unwrap_or("WS_ERR_SOCKET");
        // Same rule, and the same reason P5 stopped reporting a rustls failure
        // raised after the application had asked to close: an error on a
        // connection this layer has already finished with is teardown noise,
        // and destroying the handle for it cancels writes that are still going
        // out.
        if perry_ext_ws::native_socket::on_error(id.value(), message) {
            destroy_connection(id);
        }
        return;
    }
    let _ = terminal;
    let server_handle = with_conn(id, |c| (!c.closing).then_some(c.server.address())).flatten();
    if let (Some(server_handle), Some(code)) = (server_handle, code) {
        let kind = ClientErrorKind::Transport {
            syscall: syscall.unwrap_or("read").to_string(),
        };
        queue_client_error(id, server_handle, code, kind, Received::default());
    }
    destroy_connection(id);
}

// ── HTTP receipt and keep-alive deadline ────────────────────────────────────

unsafe extern "C" fn secure_ready(
    _: *const perry_ffi::RawClosureHeader,
    this: perry_ffi::JsThis,
) -> f64 {
    let socket = RootedSocket::new(this.as_f64());
    with_conn(&socket, |c| {
        if c.handshaking {
            c.handshaking = false;
            c.clock = Clock::Receiving(Instant::now());
        }
    });
    refresh_deadline(&socket);
    f64::from_bits(JsValue::UNDEFINED.bits())
}

fn conn_deadline(c: &Conn) -> (Clock, Option<Duration>) {
    if c.handshaking || c.closing || c.websocket {
        return (Clock::Off, None);
    }
    let own = clock_deadline(c, c.clock);
    // node runs both timers of such a connection: the first one closes it.
    let (idle, receipt) = if let Some(since) = c.idle_in_body() {
        (clock_deadline(c, Clock::KeepAlive(since)), own)
    } else if c.callback_threw.is_some() {
        (own, clock_deadline(c, Clock::Receiving(c.receipt_start)))
    } else {
        return own;
    };
    match (idle.1, receipt.1) {
        (Some(idle), Some(left)) if left <= idle => receipt,
        (Some(_), _) => idle,
        (None, _) => receipt,
    }
}

fn clock_deadline(c: &Conn, clock: Clock) -> (Clock, Option<Duration>) {
    if matches!(clock, Clock::Off) {
        return (Clock::Off, None);
    }
    if (c.idle_heard || c.idle_replaced) && matches!(clock, Clock::KeepAlive(_)) {
        return (clock, None);
    }
    // The idle limit is the connection's own; only receipt asks the server.
    let (request, headers) = match clock {
        Clock::Receiving(_) => with_base_server(c.server.address(), |server| {
            (server.request_timeout, server.headers_timeout)
        })
        .unwrap_or((300_000.0, 60_000.0)),
        _ => (0.0, 0.0),
    };
    let remaining = clock.remaining(
        c.building.is_some() || c.feed.is_some() || c.callback_threw.is_some(),
        request,
        headers,
        c.idle_close_ms,
        Instant::now(),
    );
    (clock, remaining)
}

/// [`conn_deadline`], or the next check of the receipt limits if it comes
/// first. A check that is due is never zero, which means expired.
fn next_wake(c: &Conn) -> (Clock, Option<Duration>) {
    let (clock, remaining) = conn_deadline(c);
    if !matches!(clock, Clock::Receiving(_)) {
        return (clock, remaining);
    }
    let check = c
        .next_check
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1));
    (clock, Some(remaining.map_or(check, |left| left.min(check))))
}

fn refresh_deadline(id: &RootedSocket) {
    if let Some((clock, remaining)) = with_conn(id, |c| next_wake(c)) {
        apply_deadline(id, clock, remaining);
    }
}

/// Arm, park or run the deadline; whether it ran, and may have closed `id`.
fn apply_deadline(id: &RootedSocket, clock: Clock, remaining: Option<Duration>) -> bool {
    match remaining.into_iter().chain(inactivity::left(id)).min() {
        Some(left) if left.is_zero() => {
            on_timer(id);
            return true;
        }
        Some(left) => {
            let ms = u64::try_from(left.as_millis())
                .unwrap_or(u64::MAX)
                .saturating_add(u64::from(left.subsec_nanos() % 1_000_000 != 0));
            net::deadline_arm(id.value(), ms.max(1));
        }
        // Parked, not closed: the next request re-arms the same handle.
        None if !matches!(clock, Clock::Off) => net::deadline_park(id.value()),
        None => {}
    }
    false
}

/// Nothing of HTTP limits the connection now; the socket's own timeout may.
fn park_deadline(id: &RootedSocket) {
    net::deadline_park(id.value());
    if net::inactivity_used() {
        apply_deadline(id, Clock::Off, None);
    }
}

fn cancel_deadline(id: &RootedSocket) {
    net::deadline_cancel(id.value());
}

// ── WebSocket ───────────────────────────────────────────────────────────────

/// Answer a WebSocket upgrade for a server with a `WebSocketServer` attached,
/// on the connection we already have.
///
/// This is what P5 could not do, and the reason it could not is worth naming
/// precisely: `tokio_tungstenite::WebSocketStream<S>` needs an owned
/// `AsyncRead + AsyncWrite`, and a turnloop connection is an `i64` handle id
/// with a completion sink. The protocol never needed the stream —
/// `turnloop_websocket` is sans-I/O, so the handshake is a function of the
/// request head and the framing is a function of byte slices.
///
/// So nothing moves. No `turnloop_net::transfer`, no descriptor handoff, no
/// second owner: the connection, its id, its outstanding multishot read and its
/// TLS layer all stay exactly as they are, and only the decoder changes. That
/// is the shape P5 used for TLS (a session *above* the handle), applied one
/// layer up.
fn on_websocket(id: &RootedSocket, building: Building) {
    let Some((server_handle, leftover, secure)) = with_conn(id, |c| {
        (c.server.address(), std::mem::take(&mut c.input), c.secure)
    }) else {
        return;
    };
    let roots = TransientRootScope::enter();
    let server = roots.root_nanbox(crate::server::http_server::object::value(server_handle));
    let _ = secure;
    let head = perry_ext_ws::turnloop_link::request_head(
        &building.method,
        &building.url,
        building.version,
        &building.raw_headers,
    );
    let (response, _protocol) = match perry_ext_ws::turnloop_link::accept_response(&head, &[]) {
        Ok(accepted) => accepted,
        Err(e) => {
            // `ws` answers a malformed handshake with a 400 and closes rather
            // than dropping the connection.
            write_raw(
                id,
                &perry_ext_ws::turnloop_link::reject_response(400, &e.message),
            );
            finish_and_close(id);
            return;
        }
    };
    cancel_deadline(id);
    // The 101 goes out through the ordinary write path, so an HTTPS server's
    // attached WebSocket is encrypted exactly like its HTTP responses were.
    write_raw(id, &response);
    // Flip before adopting: `adopt` decodes the pipelined leftover, which can
    // deliver a frame, and `write_raw` from that path must not re-enter the
    // HTTP encoder.
    with_conn(id, |c| {
        c.websocket = true;
        c.paused = false;
    });
    unsafe { close_parser(id.value()) };
    let ws_id = perry_ext_ws::native_socket::adopt(id.value(), &leftover);

    let mut im = IncomingMessage::new(
        building.method,
        building.url,
        lowercase_headers(&building.raw_headers),
        building.raw_headers,
        Vec::new(),
        String::new(),
        0,
    );
    im.http_version = if building.version == 0 { "1.0" } else { "1.1" }.to_string();
    im.complete = true;
    let request_handle = alloc_incoming_message(im);
    // The same queue the hyper path uses, so the main-thread drain fires
    // `wss.on('connection')` and the server's `'upgrade'` listeners in the
    // order they already ran in.
    crate::server::http_server::queue_turnloop_upgrade(
        crate::server::http_server::HttpPendingUpgrade {
            server: server.get(),
            request_handle,
            ws_id,
            owner_agent: perry_ffi::agent_post::current_agent(),
            raw_socket_value: f64::from_bits(JsValue::UNDEFINED.bits()),
            head: Vec::new(),
        },
    );
}

// ── Upgrade ─────────────────────────────────────────────────────────────────

/// Node's `'upgrade'` and `'connect'`: hand the whole connection to `net` as a raw
/// `net.Socket`, with the bytes that followed the head as `upgradeHead`.
///
/// Nothing is written to the wire first — Node gives the listener an untouched
/// socket, and the 101 (or a rejection) is the listener's to send. The handoff
/// itself is `turnloop_net::transfer`: the id and the outstanding multishot
/// read stay exactly as they are and only the completion route changes, so no
/// byte can be lost between the two owners and no descriptor moves.
fn on_upgrade(id: &RootedSocket, building: Building) {
    let (server_handle, head) = match with_conn(id, |c| {
        c.closing = true;
        (c.server.address(), std::mem::take(&mut c.input))
    }) {
        Some(parts) => parts,
        None => return,
    };
    let roots = TransientRootScope::enter();
    let server = roots.root_nanbox(crate::server::http_server::object::value(server_handle));
    if !has_listener(
        server_handle,
        crate::server::upgrade::event_of(&building.method),
    ) {
        // Node destroys a connection whose upgrade or tunnel nobody claimed.
        destroy_connection(id);
        return;
    }
    cancel_deadline(id);
    #[cfg(test)]
    let sabotage_route = std::env::var("PERRY_NET_A_HTTP_SABOTAGE").as_deref() == Ok("route");
    #[cfg(not(test))]
    let sabotage_route = false;
    net::share_deadline(id.value(), false);
    if !sabotage_route && net::set_route(id.value(), net::ROUTE).is_err() {
        destroy_connection(id);
        return;
    }
    unsafe { close_parser(id.value()) };
    crate::socket_handover::hold(id.value());

    let mut im = IncomingMessage::new(
        building.method,
        building.url,
        lowercase_headers(&building.raw_headers),
        building.raw_headers,
        Vec::new(),
        String::new(),
        0,
    );
    im.http_version = if building.version == 0 { "1.0" } else { "1.1" }.to_string();
    im.complete = true;
    let request_handle = alloc_incoming_message(im);
    incoming_socket_assign(request_handle, id.value());
    #[cfg(test)]
    let head = if std::env::var("PERRY_NET_A_HTTP_SABOTAGE").as_deref() == Ok("head") {
        Vec::new()
    } else {
        head
    };
    crate::server::http_server::queue_turnloop_upgrade(
        crate::server::http_server::HttpPendingUpgrade {
            server: server.get(),
            request_handle,
            ws_id: 0,
            owner_agent: perry_ffi::agent_post::current_agent(),
            raw_socket_value: id.value(),
            head,
        },
    );
}

#[cfg(test)]
mod building_tests {
    use super::*;

    fn building(headers: &[(&str, &[u8])]) -> Building {
        building_from(http1::Head {
            method: "GET".into(),
            target: "/".into(),
            status: 0,
            version: 1,
            headers: headers
                .iter()
                .map(|(name, value)| http1::Header::new(name, value))
                .collect(),
            keep_alive: true,
        })
    }

    #[test]
    fn head_facts_read_the_last_line_of_a_name_in_any_case() {
        let b = building(&[
            ("CONNECTION", b"close"),
            ("Connection", b"keep-alive, Upgrade"),
            ("Upgrade", b"WebSocket"),
            ("sec-websocket-KEY", b"k"),
            ("Expect", b"100-Continue"),
            ("X-Bad", b"\xff"),
        ]);
        assert_eq!(b.connection.as_deref(), Some("keep-alive, Upgrade"));
        assert!(b.upgrade && b.websocket && b.expects_continue);
        assert_eq!(b.raw_headers.last().unwrap().1, "\u{ff}");
        assert_eq!(
            lowercase_headers(&b.raw_headers).get("connection").unwrap(),
            "keep-alive, Upgrade"
        );
        let b = building(&[("Upgrade", b"websocket"), ("Connection", b"keep-alive")]);
        assert!(!b.upgrade && !b.websocket && !b.expects_continue);
    }
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod native_tests;

#[cfg(test)]
#[path = "ws_upgrade_tests.rs"]
mod ws_upgrade_tests;
