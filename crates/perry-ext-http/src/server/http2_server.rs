//! `http2.createSecureServer({ key, cert }, handler)` — Phase 3.
//!
//! Implementation strategy: the same `IncomingMessage` /
//! `ServerResponse` types that Phase 1 introduced are reused as
//! `Http2ServerRequest` / `Http2ServerResponse`. The connections are
//! served by `turnloop_h2` (turnloop-http's sans-I/O HTTP/2 core over a
//! turnloop socket, with perry-ext-net's rustls session for
//! `createSecureServer`), which negotiates ALPN so HTTP/1.1 (`allowHTTP1`)
//! and HTTP/2 coexist on the same port. Phase 1's request-buffering model
//! works unchanged for HTTP/2 streams (each `:path` request becomes
//! a single buffered IncomingMessage).
//!
//! Server push (`response.createPushResponse`) is **not** implemented —
//! the Node.js docs deprecate it and modern frameworks have moved
//! away from it. RFC 8441 (WebSockets over HTTP/2) is also out of
//! scope; the upgrade path stays HTTP/1.1-only.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use perry_ext_net::listen_args;
use perry_ffi::{
    JsClosure, JsValue, ObjectHeader, RawClosureHeader, StringHeader, alloc_buffer, alloc_string,
    get_handle_mut, register_handle,
};

use crate::server::ensure_gc_scanner_registered;
use crate::server::http_server::HttpServer;
use crate::server::http2_session_settings::Http2SettingsState;
use crate::server::request::handle_to_pointer_f64;
use crate::server::types::{
    PTR_MASK, STRING_TAG, TAG_NULL, TAG_UNDEFINED, js_value_is_closure, jsvalue_to_owned_string,
};

unsafe extern "C" {
    fn js_json_parse(text_ptr: *const StringHeader) -> u64;
    fn js_class_method_bind(
        instance: f64,
        method_name_ptr: *const u8,
        method_name_len: usize,
    ) -> f64;
}

#[cfg(test)]
mod agent_tests;
pub(crate) mod async_iterator;
pub(crate) mod client_stream;
pub(crate) mod compat_response;
mod controls;
pub(crate) mod dispatch;
pub(crate) mod emitter;
mod file_response;
pub(crate) mod headers;
pub(crate) mod origin_frames;
pub(crate) mod parked;
mod pump;
pub(crate) mod server_stream;
mod session;
pub(crate) mod stream_state;
pub(crate) mod timeout;
pub(crate) mod trailers;
mod turnloop_glue;
pub(crate) mod turnloop_listen;

pub(crate) use client_stream::bind_turnloop_stream_id;
pub(crate) use controls::{
    numeric_value, queue_session_goaway, queue_session_ping, queue_session_settings,
};
pub(crate) use pump::{
    emit_session_close, has_active_h2_clients, process_pending_h2, process_pending_h2_events,
    try_recv_pending_h2_nonblocking,
};
#[cfg(test)]
pub(crate) use session::tests::client_session as test_client_session;
pub(crate) use session::{
    js_node_http2_connect, local_client_connect_ready, local_server_handle_for_client,
    local_server_session_event_ready, mark_server_sessions_closed, message_of, settings_error,
};
pub(crate) use turnloop_glue::{
    announce_session, bind_turnloop_client_port, bind_turnloop_session, codec_error,
    complete_turnloop_ping, complete_turnloop_settings, detach_turnloop_session, error_of_session,
    fail_server_session, fail_socket_session, mark_turnloop_client_connected,
    mark_turnloop_session_closed, mark_turnloop_session_ended, mark_turnloop_settings_acked,
    mark_turnloop_stream_closed, nghttp_error, queue_turnloop_goaway, queue_turnloop_identity,
    queue_turnloop_ping, queue_turnloop_protocol_error, queue_turnloop_remote_settings,
    queue_turnloop_session_blocked, queue_turnloop_session_error, queue_turnloop_session_tls_error,
    queue_turnloop_session_unreachable, queue_turnloop_stream_error, queue_turnloop_stream_reset,
    refuse_turnloop_session, register_turnloop_server_session, register_turnloop_stream_handle,
    release_turnloop_session_socket, server_has_stream_listener, socket_of_session,
    turnloop_conn_of_session, turnloop_target_of_stream,
};

/// Shared by every agent of the process, so each event names the agent that
/// queued it and owns its callbacks and handlers. Only that agent
/// delivers it, scans it and is kept alive by it.
pub(crate) static H2_PENDING_EVENTS: std::sync::LazyLock<Mutex<Vec<(u64, Http2PendingEvent)>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));

thread_local! {
    /// Events drained out of [`H2_PENDING_EVENTS`] but not yet dispatched.
    /// Parked here, not in a local `Vec`, and popped one at a time: earlier
    /// events run arbitrary JS (`emit` + microtasks), and the scanner below must
    /// keep every not-yet-fired callback rooted until dispatch.
    pub(crate) static H2_DRAINED_EVENTS: std::cell::RefCell<std::collections::VecDeque<Http2PendingEvent>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// GC root scanner hook — visit every user closure parked in
/// [`H2_PENDING_EVENTS`] and the drained-but-undelivered events in
/// [`H2_DRAINED_EVENTS`].
///
/// `session.close(cb)` / `session.settings(obj, cb)` / `session.ping(cb)`
/// queue their callback as raw NaN-box bits in an event that crosses at
/// least one pump tick before [`emit`] fires it. A collection
/// in that window moves (copying minor) or frees (full sweep — the settings
/// and ping callbacks have NO other holder) the closure, and the drain then
/// calls through a stale pointer. Wired into
/// `super::scan_http_server_roots`, the scanner this crate registers.
pub(crate) fn scan_h2_pending_event_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    fn visit_event_callbacks(
        events: &mut dyn Iterator<Item = &mut Http2PendingEvent>,
        visitor: &mut perry_ffi::GcRootVisitor<'_>,
    ) {
        for event in events {
            match event {
                Http2PendingEvent::SessionSettingsCallback { callback, .. }
                | Http2PendingEvent::SessionPingCallback { callback, .. } => {
                    if *callback != 0 {
                        visitor.visit_i64_slot(callback);
                    }
                }
                Http2PendingEvent::ClientRefused { reason, .. } => {
                    visitor.visit_nanbox_f64_slot(reason);
                }
                _ => {}
            }
            // Its handles are not reissued before it is dispatched.
            let (session, stream) = pump::event_handles(event);
            for handle in [session, stream].into_iter().flatten() {
                visitor.visit_nanbox_f64_slot(&mut handle_to_pointer_f64(handle));
            }
        }
    }
    if let Ok(mut queue) = H2_PENDING_EVENTS.lock() {
        let agent = perry_ffi::agent_post::current_agent();
        let mut own = queue.iter_mut().filter(|(owner, _)| *owner == agent);
        visit_event_callbacks(&mut own.by_ref().map(|(_, event)| event), visitor);
    }
    H2_DRAINED_EVENTS.with(|drained| {
        visit_event_callbacks(&mut drained.borrow_mut().iter_mut(), visitor);
    });
}

/// Retire hook: no other agent may deliver what this one had queued.
pub(crate) fn retire_events(agent: u64) {
    H2_PENDING_EVENTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(owner, _)| *owner != agent);
    if agent == perry_ffi::agent_post::current_agent() {
        H2_DRAINED_EVENTS.with(|drained| drained.borrow_mut().clear());
    }
}

/// Backing struct for `http2.Http2SecureServer` JS-side handle.
pub struct Http2SecureServer {
    pub handler: i64,
    pub tls_config: Option<Arc<perry_ext_net::ServerTls>>,
    /// `options.SNICallback` and `options.ALPNCallback`, undefined for none.
    pub tls_callbacks: [f64; 2],
    pub plaintext: bool,
    pub base: HttpServer,
    /// `options.settings`, merged over the defaults at construction because the
    /// options object is not kept until `listen()`.
    pub settings: Http2SettingsState,
    /// Node's `allowHTTP1`: what an ALPN negotiation of `http/1.1` means.
    pub allow_http1: bool,
    /// What one peer may do and hold.
    pub(crate) budget: crate::server::turnloop_h2::budget::PeerBudget,
    /// The ORIGIN frame of `options.origins`, empty for none.
    pub(crate) origins: Vec<u8>,
}

pub struct Http2SessionHandle {
    pub(crate) activity_count: Arc<std::sync::atomic::AtomicUsize>,
    /// Server connections are ordinary Sockets, owned by the logical session.
    pub socket_value: f64,
    pub socket_incarnation: Option<perry_ffi::turnloop_net::HandleSnapshot>,
    pub owner_agent: u64,
    pub server_handle: i64,
    /// Client-side local TCP port / server-side peer TCP port. A loopback
    /// client reserves and records its local port before connecting, so the
    /// two independently-created session handles can be paired without
    /// relying on global event order.
    pub connection_port: u16,
    pub session_event_emitted: bool,
    pub connect_event_emitted: bool,
    pub session_type: i32,
    pub connected: bool,
    pub encrypted: bool,
    pub alpn_protocol: String,
    pub connecting: bool,
    pub closed: bool,
    pub destroyed: bool,
    pub pending_settings_ack: bool,
    pub authority: String,
    pub local_settings: Http2SettingsState,
    pub remote_settings: Http2SettingsState,
    pub listeners: HashMap<String, Vec<i64>>,
    pub(crate) max_listeners: f64,
    /// `'close'` has been emitted; a session emits it once.
    pub close_emitted: bool,
    /// The PINGs still awaiting acknowledgement, oldest first: when each was
    /// sent, which the ack measures the round trip from, and its callback.
    pub ping_sent: std::collections::VecDeque<(std::time::Instant, i64)>,
    /// The SETTINGS frames still awaiting acknowledgement, oldest first: when
    /// each was sent, what it asks for and its callback, or zero.
    /// `local_settings` takes the values only when the peer acknowledges them.
    pub settings_sent: std::collections::VecDeque<(std::time::Instant, Http2SettingsState, i64)>,
    /// The timeout is the one of the server, whose listeners decide then.
    pub(crate) server_timeout: bool,
    /// The `'close'` of the session waits for all listeners of its socket's.
    pub(crate) closes_last: bool,
    /// `options.checkServerIdentity`, until the handshake asked it.
    pub identity_callback: i64,
    /// The turnloop connection carrying this session, or zero when the
    /// session has no transport at all. Every control surface routes on this:
    /// non-zero means the frame reaches a wire.
    pub turnloop_conn: i64,
    /// What `destroy()` was given, due with `'close'`, or `undefined`.
    pub(crate) destroy_error: f64,
    /// `options.blockList` of a cleartext client, or `undefined`.
    pub(crate) block_list: f64,
    /// What the `settings` of a client threw, its error once it is connected, or `undefined`.
    pub(crate) settings_error: f64,
    pub(crate) origins: origin_frames::OriginSet,
}

/// The compat pair a server stream reads its body from and answers through.
#[derive(Clone, Copy)]
pub(crate) struct StreamExchange {
    pub(crate) request: i64,
    pub(crate) response: i64,
    /// `request` is this stream's own copy.
    pub(crate) owns_request: bool,
    /// A `'request'` listener has the pair too. Node's compat layer then
    /// handles the stream's `'error'`.
    pub(crate) shared: bool,
    /// Why the stream was destroyed, or `undefined`.
    pub(crate) error: f64,
    /// Whether all of `request` was read, once the stream let go of it.
    pub(crate) read_to_end: bool,
    /// Whether it emitted `'end'` by then.
    pub(crate) end_emitted: bool,
}

pub struct Http2StreamHandle {
    pub owner_agent: u64,
    pub session_handle: i64,
    pub id: i64,
    pub pending: bool,
    pub closed: bool,
    pub destroyed: bool,
    pub aborted: bool,
    pub rst_code: i32,
    pub headers_sent: bool,
    /// What the program sent as headers, or `undefined`.
    pub sent_headers: f64,
    /// What makes `sent_headers` when the program asks for it.
    pub(crate) sent_entries: Option<headers::SentEntries>,
    /// What `sendTrailers()` sent, or `undefined`.
    pub(crate) sent_trailers: f64,
    /// The array of what `additionalHeaders()` sent, or `undefined`.
    pub(crate) sent_info_headers: f64,
    pub listeners: HashMap<String, Vec<i64>>,
    pub(crate) max_listeners: f64,
    /// The messages the stream reads from and writes to.
    pub(crate) exchange: Option<StreamExchange>,
    /// `closed` and `destroyed` follow from it.
    pub(crate) state: Option<stream_state::StreamState>,
    /// The turnloop connection of the stream; zero without one.
    pub turnloop_conn: i64,
    /// The transport's last word on the stream is queued.
    pub close_queued: bool,
}

pub(crate) enum Http2PendingEvent {
    Session {
        server_handle: i64,
        session_handle: i64,
    },
    ClientConnect {
        session_handle: i64,
    },
    /// A server session failed; its error waits in `destroy_error`.
    SessionFailed {
        session_handle: i64,
    },
    /// A header block, by the name of its event.
    StreamHeaders {
        stream_handle: i64,
        event: &'static str,
        headers: Vec<(String, String)>,
        flags: u32,
    },
    StreamData {
        stream_handle: i64,
        body: Vec<u8>,
    },
    StreamEnd {
        stream_handle: i64,
        /// It ended with a header block.
        bodyless: bool,
    },
    /// A stream that had to wait is open.
    ClientReady {
        stream_handle: i64,
    },
    /// The transport took what filled its buffer.
    ClientDrain {
        stream_handle: i64,
    },
    /// The transport took a write whose callback waits.
    StreamWritten {
        stream_handle: i64,
    },
    /// The transport took all that `end()` left, before the peer's side ended.
    StreamSent {
        stream_handle: i64,
    },
    /// The body left, and the stream waits for its trailers.
    StreamWantsTrailers {
        stream_handle: i64,
        /// The peer had to make room for the last of the body.
        stalled: bool,
    },
    /// The peer reset the stream, or its session ended.
    ClientStreamOver {
        stream_handle: i64,
        how: stream_state::Transport,
    },
    /// The stream will not open.
    ClientStreamCancel {
        stream_handle: i64,
        cause: Option<String>,
    },
    ClientStreamClose {
        stream_handle: i64,
    },
    /// The `'close'` of a session whose transport never reports its close.
    ClientClose {
        session_handle: i64,
    },
    SessionSettingsEvent {
        session_handle: i64,
        event: &'static str,
        settings: Http2SettingsState,
    },
    SessionSettingsCallback {
        session_handle: i64,
        callback: i64,
        settings: Http2SettingsState,
        duration: f64,
    },
    /// The peer sent a PING, which the core answered.
    SessionPing {
        session_handle: i64,
        payload: [u8; 8],
    },
    SessionPingCallback {
        session_handle: i64,
        callback: i64,
        payload: Vec<u8>,
        duration: f64,
    },
    /// The peer of a client sent an ORIGIN or an ALTSVC frame.
    SessionExtension {
        session_handle: i64,
        received: origin_frames::Received,
    },
    SessionGoaway {
        session_handle: i64,
        code: f64,
        last_stream_id: f64,
        opaque_data: Vec<u8>,
    },
    ClientError {
        session_handle: i64,
        message: String,
        /// Node's `err.code`. With one, `'error'` gets an `Error` carrying it;
        /// without one, the bare message string.
        code: Option<String>,
        /// The server is another host: `'error'` gets Node's error for it.
        other_host: Option<perry_ext_net::turnloop_tls::OtherHost>,
    },
    /// The TLS handshake is done: the program's `checkServerIdentity` decides
    /// whether the connection is used.
    ClientIdentity {
        session_handle: i64,
        peer: perry_ext_net::turnloop_tls::PeerToJudge,
    },
    /// `checkServerIdentity` refused the server with this value.
    ClientRefused {
        session_handle: i64,
        reason: f64,
    },
    /// A socket failure on a session, as `net` reports it: an `Error` reading
    /// `connect ECONNREFUSED 127.0.0.1:1`, with `.code`, `.errno`, `.syscall`
    /// and, for a failed connect, `.address` and `.port`.
    SessionSocketError {
        session_handle: i64,
        syscall: String,
        code: String,
        target: Option<perry_ffi::turnloop_net::Endpoint>,
    },
    /// No address of the peer's name took the connection of a session: the
    /// `AggregateError` of `net`.
    SessionUnreachable {
        session_handle: i64,
        attempts: Vec<(String, perry_ffi::turnloop_net::Endpoint)>,
    },
}

pub(crate) fn push_h2_event(event: Http2PendingEvent) {
    if let Ok(mut q) = H2_PENDING_EVENTS.lock() {
        q.push((perry_ffi::agent_post::current_agent(), event));
    }
    // It latches for this thread's own next wait.
    perry_ffi::notify_main_thread();
}

/// A piece of the body of `stream_handle`. One that `joins` goes with the piece
/// before it when nothing came in between.
pub(crate) fn push_stream_data(stream_handle: i64, body: Vec<u8>, joins: bool) {
    let agent = perry_ffi::agent_post::current_agent();
    if let Some((
        owner,
        Http2PendingEvent::StreamData {
            stream_handle: last,
            body: held,
        },
    )) = H2_PENDING_EVENTS
        .lock()
        .ok()
        .filter(|_| joins)
        .as_mut()
        .and_then(|q| q.last_mut())
        && *owner == agent
        && *last == stream_handle
    {
        held.extend_from_slice(&body);
        return;
    }
    push_h2_event(Http2PendingEvent::StreamData {
        stream_handle,
        body,
    });
}

pub(crate) fn empty_object_value() -> f64 {
    json_value(&serde_json::json!({}))
}

pub(crate) fn json_value(value: &serde_json::Value) -> f64 {
    json_text(&value.to_string())
}

pub(crate) fn json_text(text: &str) -> f64 {
    let text = alloc_string(text);
    unsafe { f64::from_bits(js_json_parse(text.as_raw())) }
}

pub(crate) fn bool_value(value: bool) -> f64 {
    f64::from_bits(JsValue::from_bool(value).bits())
}

pub(crate) fn null_value() -> f64 {
    f64::from_bits(TAG_NULL)
}

pub(crate) fn string_value(value: &str) -> f64 {
    let header = alloc_string(value);
    f64::from_bits(STRING_TAG | (header.as_raw() as u64 & PTR_MASK))
}

pub(crate) fn settings_value(settings: &Http2SettingsState) -> f64 {
    let text = alloc_string(&settings.to_json());
    unsafe { f64::from_bits(js_json_parse(text.as_raw())) }
}

pub(crate) fn session_state_value(handle: i64, session: &Http2SessionHandle) -> f64 {
    use super::turnloop_h2::{conn, window};
    let (last_own, last_peer, window) = turnloop_conn_of_session(handle)
        .and_then(|conn| {
            conn::peek(conn, |conn| {
                (conn.last_own, conn.last_peer, window::state(conn))
            })
        })
        .unwrap_or_default();
    let first = if session.session_type == 1 { 1 } else { 2 };
    let next = if last_own == 0 { first } else { last_own + 2 };
    let json = format!(
        "{{\"effectiveLocalWindowSize\":{},\"effectiveRecvDataLength\":{},\"nextStreamID\":{},\"localWindowSize\":{},\"lastProcStreamID\":{},\"remoteWindowSize\":65535,\"outboundQueueSize\":0,\"deflateDynamicTableSize\":0,\"inflateDynamicTableSize\":0}}",
        window.size, window.received, next, window.left, last_peer
    );
    let text = alloc_string(&json);
    unsafe { f64::from_bits(js_json_parse(text.as_raw())) }
}

pub(crate) fn buffer_value_from_bytes(bytes: &[u8]) -> f64 {
    let buf = alloc_buffer(bytes);
    if buf.is_null() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        f64::from_bits(perry_ffi::JsValue::from_object_ptr(buf as usize as *mut u8).bits())
    }
}

pub(crate) fn bind_handle_method(handle: i64, name: &'static [u8]) -> f64 {
    unsafe { js_class_method_bind(handle_to_pointer_f64(handle), name.as_ptr(), name.len()) }
}

pub(crate) fn closure_arg(value: Option<f64>) -> i64 {
    let Some(value) = value else { return 0 };
    let bits = value.to_bits();
    if unsafe { js_value_is_closure(bits as i64) } == 0 {
        return 0;
    }
    (bits & PTR_MASK) as i64
}

pub(crate) fn raw_event_name(value: f64) -> Option<String> {
    jsvalue_to_owned_string(value)
}

/// Assign `timeout`, or one of the limits an `allowHTTP1` server puts on its
/// HTTP/1 connections. False for another object, another name or no number.
pub(crate) fn set_http1_limit(server: i64, name: &str, value: f64) -> bool {
    use crate::server::http_server as setters;
    let field: fn(&mut HttpServer) -> &mut f64 = match name {
        "maxRequestsPerSocket" => |s| &mut s.max_requests_per_socket,
        "keepAliveTimeout" => |s| &mut s.keep_alive_timeout,
        "keepAliveTimeoutBuffer" => |s| &mut s.keep_alive_timeout_buffer,
        "headersTimeout" => |s| &mut s.headers_timeout,
        "requestTimeout" => |s| &mut s.request_timeout,
        "timeout" => |s| &mut s.idle_timeout,
        _ => return false,
    };
    let Some(number) = numeric_value(value) else {
        return false;
    };
    let Some(server) = perry_ffi::get_handle_mut::<Http2SecureServer>(server) else {
        return false;
    };
    *field(&mut server.base) = match name {
        "requestTimeout" => setters::sanitize_request_timeout(number),
        _ => number,
    };
    true
}

/// Node's `emit`: call `listeners` in turn with `args`. A throw skips the rest
/// and is an uncaught exception. `args` may allocate one heap value: it runs
/// with the listeners rooted and is rooted after it.
pub(crate) fn emit<const N: usize>(this: f64, listeners: &[i64], args: impl FnOnce() -> [f64; N]) {
    if let Some(error) = emit_catching(this, listeners, args) {
        perry_ext_net::native_transport::uncaught(error);
    }
}

/// [`emit`], returning the error a listener threw, which the caller reports.
pub(crate) fn emit_catching<const N: usize>(
    this: f64,
    listeners: &[i64],
    args: impl FnOnce() -> [f64; N],
) -> Option<f64> {
    if listeners.is_empty() {
        return None;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let this = scope.root_nanbox(this);
    let listeners = scope.root_addrs(listeners);
    let args = args().map(|arg| scope.root_nanbox(arg));
    // SAFETY: Every value the calls use is rooted above, outside the trap.
    let outcome = unsafe {
        super::bun_server::call_catching(|| {
            for listener in &listeners {
                let closure = JsClosure::from_raw(listener.get() as *const RawClosureHeader);
                if closure.is_null() {
                    continue;
                }
                let this = perry_ffi::JsThis::from_f64(this.get());
                match &args[..] {
                    [] => closure.call0(this),
                    [a] => closure.call1(this, a.get()),
                    [a, b] => closure.call2(this, a.get(), b.get()),
                    [a, b, c] => closure.call3(this, a.get(), b.get(), c.get()),
                    [a, b, c, d] => closure.call4(this, a.get(), b.get(), c.get(), d.get()),
                    _ => unreachable!("no event carries more than four arguments"),
                };
            }
            f64::from_bits(TAG_UNDEFINED)
        })
    };
    outcome.thrown
}

/// `http2.createSecureServer(opts, handler)` — opts carries `{ key, cert }`
/// PEM strings + the usual handler closure. As in Node, ALPN offers `http/1.1`
/// beside `h2` only with `allowHTTP1: true`; another client is refused in the
/// handshake.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_create_secure_server(opts_f64: f64, handler: i64) -> i64 {
    unsafe {
        ensure_gc_scanner_registered();

        // A program that imports neither `tls` nor `https` has them from here.
        perry_ext_net::enable_socket_tls_members();
        let scope = perry_ffi::TransientRootScope::enter();
        let handler = scope.root_addr(handler);
        server_stream::assert_object("options", opts_f64);
        let opts = scope.root_nanbox(perry_ext_net::own_options(opts_f64));
        let (settings, allow_http1, budget, origins) = turnloop_listen::server_options(opts.get());
        let mut alpn = vec![b"h2".to_vec()];
        if allow_http1 {
            alpn.push(b"http/1.1".to_vec());
        }
        let tls_config = perry_ext_net::ServerTls::new(perry_ext_net::ServerOptions {
            alpn,
            ..perry_ext_net::ServerOptions::read(opts.get())
        })
        .unwrap_or_else(|error| perry_ext_net::throw_option_error(error));
        let tls_callbacks = [&b"SNICallback"[..], b"ALPNCallback"]
            .map(|name| scope.root_nanbox(perry_ffi::runtime_get(opts.get(), name)));
        if tls_config.asks_protocol()
            && super::https_server::is_truthy(perry_ffi::runtime_get(opts.get(), b"ALPNProtocols"))
        {
            perry_ffi::throw_with_code(
                "The ALPNCallback and ALPNProtocols TLS options are mutually exclusive",
                "ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS",
                perry_ffi::ErrorKind::TypeError,
            );
        }
        let list =
            perry_ext_net::block_list::option(opts.get()).map(|list| scope.root_nanbox(list));
        let handler = handler.get();
        let server = register_handle(Http2SecureServer {
            handler,
            tls_config: Some(tls_config),
            tls_callbacks: tls_callbacks.map(|it| it.get()),
            plaintext: false,
            base: HttpServer::with_handler(handler),
            settings,
            allow_http1,
            budget,
            origins,
        });
        perry_ext_net::block_list::install(
            handle_to_pointer_f64(server),
            list.map(|list| list.get()),
        );
        server
    }
}

/// `http2.createServer([options][, handler])` — plaintext h2c server.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_create_server(first_arg: f64, second_arg: f64) -> i64 {
    unsafe {
        ensure_gc_scanner_registered();
        let first_bits = first_arg.to_bits();
        let second_bits = second_arg.to_bits();
        let handler = if js_value_is_closure(first_bits as i64) != 0 {
            (first_bits & PTR_MASK) as i64
        } else if js_value_is_closure(second_bits as i64) != 0 {
            (second_bits & PTR_MASK) as i64
        } else {
            0
        };

        let options = if js_value_is_closure(first_bits as i64) != 0 {
            f64::from_bits(TAG_UNDEFINED)
        } else {
            first_arg
        };
        let scope = perry_ffi::TransientRootScope::enter();
        let handler = scope.root_addr(handler);
        server_stream::assert_object("options", options);
        let options = scope.root_nanbox(options);
        let list =
            perry_ext_net::block_list::option(options.get()).map(|list| scope.root_nanbox(list));
        let (settings, allow_http1, budget, origins) =
            turnloop_listen::server_options(options.get());
        let handler = handler.get();
        let server = register_handle(Http2SecureServer {
            handler,
            tls_config: None,
            tls_callbacks: [f64::from_bits(TAG_UNDEFINED); 2],
            plaintext: true,
            base: HttpServer::with_handler(handler),
            settings,
            allow_http1,
            budget,
            origins,
        });
        perry_ext_net::block_list::install(
            handle_to_pointer_f64(server),
            list.map(|list| list.get()),
        );
        server
    }
}

/// `http2SecureServer.listen(port?, host?, backlog?, cb?)`. `args_array`
/// carries the variadic `listen()` arguments; see `js_node_http_server_listen`
/// / `parse_listen_args` for the overload resolution. Issue #2041.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_server_listen(server_handle: i64, args_array: i64) -> i64 {
    unsafe {
        let args = args_array as *const perry_ffi::ArrayHeader;
        let count = if args.is_null() { 0 } else { (*args).length };
        let args: Vec<f64> = (0..count)
            .map(|i| f64::from_bits(perry_ffi::js_array_get(args, i).bits()))
            .collect();
        listen_http2_server(server_handle, &args)
    }
}

pub(super) unsafe fn listen_http2_server(server_handle: i64, args: &[f64]) -> i64 {
    unsafe {
        // Returns `server_handle` for chainability (#2129).
        let scope = perry_ffi::TransientRootScope::enter();
        let args: Vec<_> = args.iter().map(|&arg| scope.root_nanbox(arg)).collect();
        let args = || args.iter().map(|arg| arg.get()).collect::<Vec<_>>();
        let listening = || {
            perry_ffi::get_handle::<Http2SecureServer>(server_handle)
                .is_some_and(|s| s.base.listening)
        };
        if listening() {
            listen_args::refuse_second_listen();
        }
        // A parked callback keeps the loop alive, so refused arguments park none.
        let mut target = listen_args::listen_target(&args());
        if target.path.is_none() && target.host.is_none() {
            target.host = listen_args::ignored_host(&args());
        }
        listen_args::close_on_abort(handle_to_pointer_f64(server_handle), &args());
        let callback = listen_args::listen_callback(&args())
            .filter(|cb| crate::server::types::js_value_is_closure(cb.to_bits() as i64) != 0);
        if let Some(callback) = callback
            && let Some(s) = get_handle_mut::<Http2SecureServer>(server_handle)
        {
            let callback = perry_ffi::JsValue::from_bits(callback.to_bits());
            let callback = callback.as_pointer::<u8>() as i64;
            crate::server::http_server::register_listen_callback(&mut s.base, callback);
        }
        if listening() {
            return server_handle;
        }
        let target = turnloop_listen::H2Target::new(target);

        // The bind runs on the agent's turnloop loop, synchronously, so
        // `server.address().port` is correct inside the `listen(0, cb)` callback.
        // A thread acting for an agent another thread owns posts the bind to the
        // owner, exactly as `http.Server.listen` does.
        if crate::server::turnloop_h2::enabled() {
            let outcome = turnloop_listen::try_listen_on_turnloop(server_handle, &target);
            if let Some(s) = get_handle_mut::<Http2SecureServer>(server_handle) {
                if outcome.is_bound() {
                    crate::server::http_server::queue_deferred_listening_emit(&mut s.base);
                } else {
                    crate::server::http_server::keep_listen_callbacks(&mut s.base);
                }
            }
            match outcome {
                // A failed bind already queued its `'error'`: no `'listening'`.
                turnloop_listen::H2Listen::Bound | turnloop_listen::H2Listen::Failed => {}
                // A `createSecureServer` whose TLS material did not load: the
                // create call already said why, and the listen refuses.
                turnloop_listen::H2Listen::NoTls => {
                    eprintln!("[node:http2] tls config unavailable; refusing to listen");
                }
                // Only reachable if the loop vanished since `enabled()` said yes.
                turnloop_listen::H2Listen::NoLoop => {
                    crate::server::http_server::queue_listen_error_parts(
                        server_handle,
                        target.address(),
                        target.error_port(),
                        crate::server::turnloop_serve::NO_LOOP_CODE,
                        0,
                        "listen",
                    )
                }
            }
            return server_handle;
        }
        let job_target = target.clone();
        let closes = turnloop_listen::closes(server_handle);
        let posted = crate::server::turnloop_serve::post_to_owner(Box::new(move || {
            turnloop_listen::listen_posted(server_handle, &job_target, closes)
        }));
        if let Some(code) = posted.error_code() {
            crate::server::http_server::queue_listen_error_parts(
                server_handle,
                target.address(),
                target.error_port(),
                code,
                0,
                "listen",
            );
            if let Some(s) = get_handle_mut::<Http2SecureServer>(server_handle) {
                crate::server::http_server::keep_listen_callbacks(&mut s.base);
            }
        }

        // Closes #604 — `listen()` is now non-blocking; the unified
        // `js_node_http_server_process_pending` pump in server.rs drains
        // HTTP/2 pending requests alongside HTTP/1 + HTTPS each tick.
        server_handle
    }
}
