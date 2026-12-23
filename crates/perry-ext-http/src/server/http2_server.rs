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
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use perry_ffi::{
    alloc_buffer, alloc_string, get_handle_mut, register_handle, JsClosure, JsValue, ObjectHeader,
    RawClosureHeader, StringHeader,
};

use crate::server::ensure_gc_scanner_registered;
use crate::server::http2_session_settings::Http2SettingsState;
use crate::server::request::handle_to_pointer_f64;
use crate::server::server::HttpServer;
use crate::server::tls::{
    build_server_config, has_pem_material, json_value_to_pem_bytes, parse_cert_chain,
    parse_private_key,
};
use crate::server::types::{
    js_value_is_closure, jsvalue_to_owned_string, PTR_MASK, STRING_TAG, TAG_NULL, TAG_UNDEFINED,
};

unsafe extern "C" {
    fn js_json_parse(text_ptr: *const StringHeader) -> u64;
    fn js_class_method_bind(
        instance: f64,
        method_name_ptr: *const u8,
        method_name_len: usize,
    ) -> f64;
}

pub(crate) mod async_iterator;
mod controls;
pub(crate) mod dispatch;
mod pump;
pub(crate) mod server_stream;
mod session;
pub(crate) mod stream_state;
mod turnloop_glue;
mod turnloop_listen;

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
    client_request_ends_stream, local_client_connect_ready, local_server_handle_for_client,
    local_server_session_event_ready, mark_server_sessions_closed, parse_headers_object,
    start_client_request,
};
pub(crate) use turnloop_glue::{
    bind_turnloop_client_port, bind_turnloop_session, bind_turnloop_stream_id,
    complete_turnloop_ping, complete_turnloop_settings, detach_turnloop_session,
    mark_turnloop_client_connected, mark_turnloop_session_closed, mark_turnloop_session_ended,
    mark_turnloop_settings_acked, mark_turnloop_stream_closed, queue_turnloop_client_body,
    queue_turnloop_client_response, queue_turnloop_goaway, queue_turnloop_remote_settings,
    queue_turnloop_session_error, queue_turnloop_session_tls_error, queue_turnloop_stream_cancel,
    queue_turnloop_stream_error, queue_turnloop_stream_reset, register_turnloop_server_session,
    register_turnloop_stream_handle, release_turnloop_session_socket, server_has_stream_listener,
    socket_of_session, turnloop_conn_of_session, turnloop_target_of_stream,
};

pub(crate) static H2_PENDING_EVENTS: std::sync::LazyLock<Mutex<Vec<Http2PendingEvent>>> =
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
                _ => {}
            }
        }
    }
    if let Ok(mut queue) = H2_PENDING_EVENTS.lock() {
        visit_event_callbacks(&mut queue.iter_mut(), visitor);
    }
    H2_DRAINED_EVENTS.with(|drained| {
        visit_event_callbacks(&mut drained.borrow_mut().iter_mut(), visitor);
    });
}

static NEXT_H2_STREAM_ID: AtomicI64 = AtomicI64::new(1);

pub(crate) fn next_stream_id() -> i64 {
    NEXT_H2_STREAM_ID.fetch_add(2, Ordering::SeqCst)
}

/// Decode `{ key, cert }` from a NaN-boxed JsValue object. Mirrors
/// the helper in `https_server.rs` (including Buffer-typed PEM
/// support, #2132) but omits the alpnProtocols flag since http2
/// server always advertises `[h2, http/1.1]`.
unsafe fn parse_h2_opts(opts_f64: f64) -> (Vec<u8>, Vec<u8>) {
    use perry_ffi::JsValue;
    let v = JsValue::from_bits(opts_f64.to_bits());
    if !v.is_pointer() {
        return (Vec::new(), Vec::new());
    }
    let json = match perry_ffi::json_stringify(v) {
        Some(j) => j,
        None => return (Vec::new(), Vec::new()),
    };
    let parsed: serde_json::Value = match serde_json::from_str(&json) {
        Ok(p) => p,
        Err(_) => return (Vec::new(), Vec::new()),
    };
    let key_pem = json_value_to_pem_bytes(parsed.get("key"));
    let cert_pem = json_value_to_pem_bytes(parsed.get("cert"));
    (key_pem, cert_pem)
}
/// Backing struct for `http2.Http2SecureServer` JS-side handle.
pub struct Http2SecureServer {
    pub handler: i64,
    pub tls_config: Option<Arc<rustls::ServerConfig>>,
    pub plaintext: bool,
    pub base: HttpServer,
    /// `options.settings`, merged over the defaults at construction because the
    /// options object is not kept until `listen()`.
    pub settings: Http2SettingsState,
    /// Node's `allowHTTP1`: what an ALPN negotiation of `http/1.1` means.
    pub allow_http1: bool,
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
    pub local_window_size: i64,
    pub listeners: HashMap<String, Vec<i64>>,
    pub close_callbacks: Vec<i64>,
    /// `'close'` has been emitted; a session emits it once.
    pub close_emitted: bool,
    /// The PINGs still awaiting acknowledgement, oldest first: when each was
    /// sent, which the ack measures the round trip from, and its callback.
    pub ping_sent: std::collections::VecDeque<(std::time::Instant, i64)>,
    /// The SETTINGS frames still awaiting acknowledgement, oldest first: when
    /// each was sent, what it asks for and its callback, or zero.
    /// `local_settings` takes the values only when the peer acknowledges them.
    pub settings_sent: std::collections::VecDeque<(std::time::Instant, Http2SettingsState, i64)>,
    pub timeout_callback: i64,
    /// The turnloop connection carrying this session, or zero when the
    /// session has no transport at all. Every control surface routes on this:
    /// non-zero means the frame reaches a wire.
    pub turnloop_conn: i64,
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
}

pub struct Http2StreamHandle {
    pub session_handle: i64,
    pub id: i64,
    pub pending: bool,
    pub closed: bool,
    pub destroyed: bool,
    pub aborted: bool,
    pub rst_code: i32,
    pub headers_sent: bool,
    pub sent_headers: Vec<(String, String)>,
    pub request_headers: HashMap<String, String>,
    pub listeners: HashMap<String, Vec<i64>>,
    pub encoding: Option<String>,
    pub response_status: u16,
    /// A server stream's request and response.
    pub(crate) exchange: Option<StreamExchange>,
    /// A server stream's life. `closed` and `destroyed` follow from it.
    pub(crate) state: Option<stream_state::StreamState>,
    /// The turnloop connection this server stream belongs to; zero for a
    /// stream with no connection behind it. When set, `id` carries the real
    /// RFC 9113 stream id rather than the process-global odd counter.
    pub turnloop_conn: i64,
    /// The client request went to the transport; a later `end()` must not open
    /// a second stream.
    pub request_started: bool,
    /// The stream's `'close'` is queued; it fires once, after whichever
    /// terminal event (`'end'`, `'error'`, a reset) retired the stream.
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
    ClientResponse {
        stream_handle: i64,
        headers: HashMap<String, String>,
    },
    ClientData {
        stream_handle: i64,
        body: Vec<u8>,
    },
    ClientEnd {
        stream_handle: i64,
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
    SessionPingCallback {
        session_handle: i64,
        callback: i64,
        payload: Vec<u8>,
        duration: f64,
    },
    SessionGoaway {
        session_handle: i64,
        code: f64,
        last_stream_id: f64,
        opaque_data: Vec<u8>,
    },
    ClientError {
        handle: i64,
        message: String,
        /// Node's `err.code`. With one, `'error'` gets an `Error` carrying it;
        /// without one, the bare message string.
        code: Option<String>,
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
}

pub(crate) fn push_h2_event(event: Http2PendingEvent) {
    if let Ok(mut q) = H2_PENDING_EVENTS.lock() {
        q.push(event);
    }
    perry_ffi::notify_main_thread();
}

pub(crate) fn pairs_to_js_object(pairs: &[(String, String)]) -> f64 {
    let mut map = HashMap::new();
    for (key, value) in pairs {
        map.insert(key.clone(), value.clone());
    }
    map_to_js_object(&map)
}

pub(crate) fn map_to_js_object(map: &HashMap<String, String>) -> f64 {
    let keys: Vec<&str> = map.keys().map(|s| s.as_str()).collect();
    let (packed, shape_id) = perry_ffi::build_object_shape(&keys);
    let obj: *mut ObjectHeader = unsafe {
        perry_ffi::js_object_alloc_with_shape(
            shape_id,
            keys.len() as u32,
            packed.as_ptr(),
            packed.len() as u32,
        )
    };
    if obj.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    for (i, key) in keys.iter().enumerate() {
        if let Some(value) = map.get(*key) {
            let str_value = alloc_string(value);
            let js_value = JsValue::from_string_ptr(str_value.as_raw());
            unsafe {
                perry_ffi::js_object_set_field(obj, i as u32, js_value);
            }
        }
    }
    f64::from_bits(JsValue::from_object_ptr(obj as *mut u8).bits())
}

pub(crate) fn empty_object_value() -> f64 {
    let text = alloc_string("{}");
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

pub(crate) fn session_state_value(session: &Http2SessionHandle) -> f64 {
    let json = format!(
        "{{\"localWindowSize\":{},\"effectiveLocalWindowSize\":{},\"nextStreamID\":{},\"lastProcStreamID\":0,\"remoteWindowSize\":65535,\"outboundQueueSize\":0,\"deflateDynamicTableSize\":0,\"inflateDynamicTableSize\":0}}",
        session.local_window_size,
        session.local_window_size,
        if session.session_type == 1 { 1 } else { 2 }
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
                    _ => unreachable!("no event carries more than three arguments"),
                };
            }
            f64::from_bits(TAG_UNDEFINED)
        })
    };
    outcome.thrown
}

/// `http2.createSecureServer(opts, handler)` — opts carries `{ key, cert }`
/// PEM strings + the usual handler closure. ALPN advertises both
/// `h2` and `http/1.1` so non-HTTP/2 clients are still served (matches
/// Node's behavior with `allowHTTP1: true`, default in Node 14+).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_create_secure_server(opts_f64: f64, handler: i64) -> i64 {
    unsafe {
        ensure_gc_scanner_registered();

        let (key_pem, cert_pem) = parse_h2_opts(opts_f64);
        let cert_chain = parse_cert_chain(&cert_pem);
        let has_tls_material = has_pem_material(&key_pem, &cert_pem);
        let private_key = parse_private_key(&key_pem);

        let tls_config = match private_key {
            Some(k) => match build_server_config(cert_chain, k, true) {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("[node:http2] {}", e);
                    None
                }
            },
            None => {
                if has_tls_material {
                    eprintln!("[node:http2] no recognized PEM private key");
                }
                None
            }
        };

        let (settings, allow_http1) = turnloop_listen::server_options(opts_f64);
        register_handle(Http2SecureServer {
            handler,
            tls_config,
            plaintext: false,
            base: HttpServer::with_handler(handler),
            settings,
            allow_http1,
        })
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
        let (settings, allow_http1) = turnloop_listen::server_options(options);
        register_handle(Http2SecureServer {
            handler,
            tls_config: None,
            plaintext: true,
            base: HttpServer::with_handler(handler),
            settings,
            allow_http1,
        })
    }
}

/// `http2SecureServer.listen(port?, host?, backlog?, cb?)`. `args_array`
/// carries the variadic `listen()` arguments; see `js_node_http_server_listen`
/// / `parse_listen_args` for the overload resolution. Issue #2041.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_server_listen(server_handle: i64, args_array: i64) -> i64 {
    unsafe {
        listen_http2_server(
            server_handle,
            crate::server::types::parse_listen_args(args_array),
        )
    }
}

pub(super) unsafe fn listen_http2_server(
    server_handle: i64,
    parsed: crate::server::types::ListenArgs,
) -> i64 {
    unsafe {
        // Returns `server_handle` for chainability (#2129).
        let crate::server::types::ListenTarget { port, host } = parsed.settle(
            |callback| {
                if let Some(s) = get_handle_mut::<Http2SecureServer>(server_handle) {
                    crate::server::server::register_listen_callback(&mut s.base, callback);
                }
            },
            443,
        );

        // The bind runs on the agent's turnloop loop, synchronously, so
        // `server.address().port` is correct inside the `listen(0, cb)` callback.
        // A thread acting for an agent another thread owns posts the bind to the
        // owner, exactly as `http.Server.listen` does.
        if crate::server::turnloop_h2::enabled() {
            let outcome = turnloop_listen::try_listen_on_turnloop(server_handle, &host, port);
            if let Some(s) = get_handle_mut::<Http2SecureServer>(server_handle) {
                if outcome.is_bound() {
                    crate::server::server::queue_deferred_listening_emit(&mut s.base);
                } else {
                    crate::server::server::withdraw_listen_callbacks(&mut s.base);
                }
            }
            match outcome {
                // A failed bind already queued its `'error'`: no `'listening'`,
                // and the `listen(cb)` callback never runs (Node).
                turnloop_listen::H2Listen::Bound | turnloop_listen::H2Listen::Failed => {}
                // A `createSecureServer` whose TLS material did not load: the
                // create call already said why, and the listen refuses.
                turnloop_listen::H2Listen::NoTls => {
                    eprintln!("[node:http2] tls config unavailable; refusing to listen");
                }
                // Only reachable if the loop vanished since `enabled()` said yes.
                turnloop_listen::H2Listen::NoLoop => {
                    crate::server::server::queue_listen_error_parts(
                        server_handle,
                        &host,
                        port,
                        crate::server::turnloop_serve::NO_LOOP_CODE,
                        0,
                        "listen",
                    )
                }
            }
            return server_handle;
        }
        let job_host = host.clone();
        let posted = crate::server::turnloop_serve::post_to_owner(Box::new(move || {
            let listening = crate::server::turnloop_h2::enabled()
                && turnloop_listen::try_listen_on_turnloop(server_handle, &job_host, port)
                    .is_bound();
            if let Some(s) = get_handle_mut::<Http2SecureServer>(server_handle) {
                if listening {
                    crate::server::server::queue_deferred_listening_emit(&mut s.base);
                } else {
                    crate::server::server::withdraw_listen_callbacks(&mut s.base);
                }
            }
        }));
        if let Some(code) = posted.error_code() {
            crate::server::server::queue_listen_error_parts(
                server_handle,
                &host,
                port,
                code,
                0,
                "listen",
            );
            if let Some(s) = get_handle_mut::<Http2SecureServer>(server_handle) {
                crate::server::server::withdraw_listen_callbacks(&mut s.base);
            }
        }

        // Closes #604 — `listen()` is now non-blocking; the unified
        // `js_node_http_server_process_pending` pump in server.rs drains
        // HTTP/2 pending requests alongside HTTP/1 + HTTPS each tick.
        server_handle
    }
}
