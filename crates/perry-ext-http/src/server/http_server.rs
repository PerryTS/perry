//! `HttpServer` — backing `http.createServer(handler)`. Binds on the
//! agent's turnloop loop (`turnloop_serve`), which decodes each request on
//! that thread and queues `(req, res)` for the main-thread pump; the pump
//! runs the user handler, and `res.end()` encodes and writes the response.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use perry_ext_net::native_transport::RootedSocket;
use perry_ffi::{
    JsClosure, JsValue, RawClosureHeader, StringHeader, alloc_string, get_handle, get_handle_mut,
};

use crate::server::ensure_gc_scanner_registered;
use crate::server::request::handle_to_pointer_f64;
use crate::server::response::{FirstChunk, ResponseShape};
use crate::server::types::{
    PTR_MASK, TAG_NULL, TAG_UNDEFINED, js_handle_clear_side_tables,
    js_promise_run_microtasks_await_loop, jsvalue_to_owned_string, read_string_header,
};

// #4728 — in-flight (async-handler) request tracking + the reaper that
// finalizes parked requests. Extracted to keep this file under the 2000-line
// file-size limit; the dispatch paths here (`process_pending`,
// `js_node_http_server_close_all_connections`, the pump) call into it.
pub(crate) mod activity;
mod constructor;
pub(crate) mod exchanges;
mod in_flight;
pub(crate) mod object;
#[cfg(test)]
pub(crate) use in_flight::InFlightRequest;
pub(crate) use in_flight::{
    abort_disconnected_requests, finalize_or_park_request, finalize_request_handles,
    has_in_flight_requests, reap_in_flight_requests, response_writable_ended,
};
pub(crate) mod deferred_events;
pub use deferred_events::ListenError;
pub(crate) use deferred_events::{
    close_server, keep_listen_callbacks, queue_deferred_close_emit, queue_deferred_listening_emit,
    queue_listen_error_parts, register_listen_callback, withdraw_listen_callbacks,
};
use deferred_events::{drain_deferred_close_for, drain_deferred_listen_for};
pub(crate) mod limits;
mod turnloop_listen;
use turnloop_listen::try_listen_on_turnloop;
pub(crate) use turnloop_listen::{
    emit_to_listeners, idle_close, idle_close_ms, note_turnloop_request_aborted,
    queue_turnloop_upgrade, turnloop_connection_closed,
};

/// Node's default `connectionsCheckingInterval`.
const CONNECTIONS_CHECKING_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

/// Backing struct for an `http.Server` JS-side handle.
pub struct HttpServer {
    pub(super) tls: Option<Box<super::https_server::HttpsTls>>,
    next_exchange_slot: usize,
    free_exchange_slots: Vec<usize>,
    pub async_id: u64,
    /// Traced ordinary net.Server delegate; application ids remain logical.
    pub transport_listener: f64,
    /// User's `(req, res) => ...` handler. Stored as raw `i64`; the
    /// GC root scanner pins it across malloc-triggered sweeps.
    pub handler: i64,
    /// Server-level event listeners (`'request'`, `'connection'`,
    /// `'close'`, `'listening'`, `'error'`, `'upgrade'`).
    pub listeners: HashMap<String, Vec<Listener>>,
    /// The object of a `node:http2` server, which has the listeners instead.
    pub(crate) object: f64,
    /// Bound port — populated after `.listen()` resolves.
    pub bound_port: u16,
    /// Bound host (e.g. `"0.0.0.0"`).
    pub bound_host: String,
    /// `bound_host` is the path of a local socket.
    pub on_path: bool,
    /// True between `.listen()` and `.close()`.
    pub listening: bool,
    /// #4903 — `'listening'` emit pending: set by `.listen()` after the
    /// synchronous bind, consumed by the main-thread pump which fires the
    /// `'listening'` listeners on the next tick. Node never emits
    /// `'listening'` synchronously from inside `listen()`, so
    /// `const server = createServer().listen(0, cb)` must see `server`
    /// assigned (and late `.on('listening', ...)` registrations) before
    /// any callback runs.
    pub pending_listening_emit: bool,
    /// #4903 — `listen(port, cb)` callbacks for the pending deferred emit.
    /// Node registers the listen callback as a *once* `'listening'`
    /// listener, so `listen()` also appends it to `listeners["listening"]`
    /// (preserving Node's emit order vs. listeners added before/after
    /// `listen()`); this list is what the pump removes from the live
    /// listener list after the emit fires. Raw closure pointers; rooted
    /// by the GC scanner in lib.rs.
    pub deferred_listen_cbs: Vec<i64>,
    /// Those are of a `listen()` that did not listen; the next one runs them.
    pub listen_failed: bool,
    /// How many times `close()` ran, for a bind that was posted before it.
    pub closes: u32,
    /// `close()` is asynchronous in Node. Keep the event pending until the
    /// next pump tick so `await once(server, 'close')` registered immediately
    /// after `close()` observes it.
    /// How many `'close'` events are owed: each `close()` of a server without a
    /// listener brings its own.
    pub pending_close_emit: u32,
    pub deferred_close_cbs: Vec<i64>,
    /// A failed `listen()` waiting for its `'error'` emit on the pump's tick.
    pub pending_error_emit: Option<ListenError>,
    /// Issue #2210 — Node 18.4+ timeout knobs surfaced as both
    /// `createServer(handler, options)` and `server.<name>` property
    /// setters.
    ///
    /// Defaults mirror Node's `lib/_http_server.js`:
    ///   - `headersTimeout`: 60_000 ms
    ///   - `keepAliveTimeout`: 5_000 ms
    ///   - `keepAliveTimeoutBuffer`: 1_000 ms
    ///   - `requestTimeout`: 300_000 ms
    ///   - `timeout` (idle): 0 (disabled)
    ///   - `maxHeadersCount`: null
    ///   - `maxRequestsPerSocket`: 0 (no limit)
    ///   - `noDelay`: true (Node toggled the default in 21.0)
    ///   - `keepAlive`: false
    ///   - `keepAliveInitialDelay`: 0 ms
    pub headers_timeout: f64,
    pub keep_alive_timeout: f64,
    pub keep_alive_timeout_buffer: f64,
    pub request_timeout: f64,
    pub idle_timeout: f64,
    pub max_headers_count: f64,
    pub max_requests_per_socket: f64,
    /// `setMaxListeners()` of an `http2` server.
    pub(crate) max_listeners: f64,
    pub no_delay: bool,
    pub keep_alive: bool,
    pub keep_alive_initial_delay: f64,
    /// #4974 — mirrors Node's `server[kConnectionsCheckingInterval]`
    /// timer state: Node creates the interval in the `Server`
    /// constructor and `clearInterval`s it in `close()`, so the timer's
    /// `_destroyed` flips to `true` once the server closes. Perry has
    /// no such timer (the connection layer owns connection lifecycle),
    /// so we track just the flag the `_http_server` introspection key
    /// exposes.
    pub connections_checking_interval_destroyed: bool,
    /// The longest a receiving connection waits before its limits are read
    /// again: an assignment has no other way to reach it.
    pub connections_checking_interval: std::time::Duration,
    /// #5011 — mirrors Node's `server.unref()` / `server.ref()`. When
    /// `unref()`ed, a listening server no longer keeps the event loop
    /// alive, so the process can exit even while it's still bound. Starts
    /// `true` (refed), matching Node where a fresh server holds the loop
    /// open once it's listening.
    pub refed: bool,
    /// `Bun.serve` marks its backing `HttpServer` so pending requests use the
    /// Fetch Request/Response adapter instead of Node's `(req, res)` callback.
    pub is_bun_server: bool,
    /// Optional `Bun.serve({ error })` callback. `handler` stores the required
    /// `fetch` callback; both raw closure addresses are pinned by the scanner.
    pub bun_error_handler: i64,
    /// `Bun.serve({ maxRequestBodySize })`, `None` for a `node:http` server.
    pub(crate) bun_body_limit: Option<usize>,
    /// Observable `Server.development` option.
    pub bun_development: bool,
    /// The JS agent that created this server (#11433). Its handler and
    /// listeners are closures in that agent's heap, and its connections live on
    /// that agent's loop, so only that agent's pump may drain it. Every agent's
    /// event loop runs this extension's pump — a `node:worker_threads` Worker's
    /// included — and before this tag a Worker's pump would take a request
    /// addressed to the primary agent's server and run the primary's handler on
    /// the Worker's thread.
    pub owner_agent: u64,
    /// Exchanges decoded and waiting for this server's pump. Each keeps its
    /// response object word; `scan_base_server_roots` visits it, so a moving
    /// collection between arrival and dispatch rewrites it.
    pub(crate) pending: std::collections::VecDeque<HttpPendingRequest>,
    /// A connection's EOF waits for `pending` to drain
    /// (`turnloop_serve::settle_deferred_eofs`).
    pub(crate) deferred_eofs: bool,
    /// HTTP/2 sessions whose peer ended the connection while `pending` still
    /// held requests (`turnloop_h2::settle_ended_sessions`).
    pub(crate) ended_sessions: Vec<i64>,
    /// A connection decoded request body bytes for the pump to push
    /// (`turnloop_serve::flush_bodies`).
    pub(crate) body_ready: bool,
    /// Exchanges whose handler returned before finishing the response, until
    /// `res.end()` or transport teardown. Visited like `pending`.
    pub(crate) in_flight: Vec<in_flight::InFlightRequest>,
    /// `Bun.serve` fetch/error promises still settling, with their exchange.
    pub(crate) bun_promises: Vec<crate::server::bun_server::PendingPromise>,
    /// `Bun.serve` responses whose stream body is still being sent.
    pub(crate) bun_streams: std::collections::VecDeque<crate::server::bun_server::BodyStream>,
    /// `createServer({ ServerResponse })`, or `undefined`.
    pub(crate) response_class: f64,
    /// node's `server.rejectNonStandardBodyWrites` (the option, default
    /// false), handed to a `ServerResponse` option class's constructor.
    pub(crate) reject_non_standard_body_writes: bool,
    /// `createServer({ IncomingMessage })`, or `undefined`.
    pub(crate) request_class: f64,
    /// Failures waiting for the pump to emit `'clientError'`.
    pub(crate) pending_client_errors:
        std::collections::VecDeque<crate::server::client_error::ClientError>,
    activity_count: Arc<std::sync::atomic::AtomicUsize>,
}

impl HttpServer {
    /// Whether the calling agent owns this server and may run its JS.
    pub(crate) fn owned_here(&self) -> bool {
        self.owner_agent == perry_ffi::agent_post::current_agent()
    }
}

impl HttpServer {
    /// Build a new `HttpServer` with all Node 18.4+ timeout defaults.
    /// Keeps the field list off the `register_handle` call sites so a
    /// future field addition doesn't require updating every constructor
    /// (https / http2 / test fixtures).
    pub fn with_handler(handler: i64) -> Self {
        Self {
            tls: None,
            next_exchange_slot: 0,
            free_exchange_slots: Vec::new(),
            async_id: 0,
            transport_listener: f64::from_bits(TAG_UNDEFINED),
            handler,
            listeners: HashMap::new(),
            object: f64::from_bits(TAG_UNDEFINED),
            bound_port: 0,
            bound_host: String::new(),
            on_path: false,
            listening: false,
            pending_listening_emit: false,
            deferred_listen_cbs: Vec::new(),
            listen_failed: false,
            closes: 0,
            pending_close_emit: 0,
            deferred_close_cbs: Vec::new(),
            pending_error_emit: None,
            headers_timeout: 60_000.0,
            keep_alive_timeout: 5_000.0,
            keep_alive_timeout_buffer: 1_000.0,
            request_timeout: 300_000.0,
            idle_timeout: 0.0,
            max_headers_count: f64::from_bits(TAG_NULL),
            max_requests_per_socket: 0.0,
            max_listeners: 10.0,
            no_delay: true,
            keep_alive: false,
            keep_alive_initial_delay: 0.0,
            connections_checking_interval_destroyed: false,
            connections_checking_interval: CONNECTIONS_CHECKING_INTERVAL,
            refed: true,
            is_bun_server: false,
            bun_error_handler: 0,
            bun_body_limit: None,
            bun_development: false,
            owner_agent: perry_ffi::agent_post::current_agent(),
            pending: std::collections::VecDeque::new(),
            deferred_eofs: false,
            ended_sessions: Vec::new(),
            body_ready: false,
            in_flight: Vec::new(),
            bun_promises: Vec::new(),
            bun_streams: std::collections::VecDeque::new(),
            response_class: f64::from_bits(TAG_UNDEFINED),
            reject_non_standard_body_writes: false,
            request_class: f64::from_bits(TAG_UNDEFINED),
            pending_client_errors: std::collections::VecDeque::new(),
            activity_count: activity::current_count(),
        }
    }
}

/// One registration of a callback for an event of a server.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub callback: i64,
    /// Detached before the emit that runs it, so that a re-entrant one cannot
    /// run it twice.
    pub once: bool,
    /// What `rawListeners()` gave for a `once` one, or 0.
    pub raw: i64,
}

impl HttpServer {
    pub(crate) fn add_listener(&mut self, event: &str, callback: i64, once: bool, first: bool) {
        let listeners = self.listeners.entry(event.to_string()).or_default();
        let at = if first { 0 } else { listeners.len() };
        listeners.insert(
            at,
            Listener {
                callback,
                once,
                raw: 0,
            },
        );
    }

    /// Remove the last registration of `callback`, if there is one.
    pub(crate) fn remove_listener(&mut self, event: &str, callback: i64) -> Option<Listener> {
        let listeners = self.listeners.get_mut(event)?;
        let is_it = |it: &Listener| it.callback == callback || it.raw == callback;
        let position = listeners.iter().rposition(is_it);
        position.map(|at| listeners.remove(at))
    }

    /// The callbacks of `event`, in the order in which they run.
    pub(crate) fn callbacks(&self, event: &str) -> Vec<i64> {
        if self.object.to_bits() != TAG_UNDEFINED {
            return crate::server::http2_server::object::listeners_of(self.object, event);
        }
        let listeners = self.listeners.get(event).into_iter().flatten();
        listeners.map(|it| it.callback).collect()
    }
}

pub(crate) fn server_has_event_listener(server: &HttpServer, event: &str) -> bool {
    if server.object.to_bits() != TAG_UNDEFINED {
        return crate::server::http2_server::object::has_listener(server.object, event);
    }
    server.listeners.get(event).is_some_and(|it| !it.is_empty())
}

/// Snapshot persistent listeners and detach one-shot listeners before JS runs.
/// This follows EventEmitter's re-entrancy rule: a once listener is already
/// absent if its callback emits the same event recursively.
pub(crate) fn take_server_event_listeners(server: &mut HttpServer, event: &str) -> Vec<i64> {
    let callbacks = server.callbacks(event);
    if let Some(listeners) = server.listeners.get_mut(event) {
        listeners.retain(|it| !it.once);
    }
    callbacks
}

/// A decoded request queued for the main-thread pump.
pub struct HttpPendingRequest {
    pub(crate) exchange_slot: Option<usize>,
    pub server_handle: i64,
    /// The request object word (a registry id boxes as a handle), visited
    /// with `response` while queued.
    pub request: f64,
    /// The response object word (a legacy registry id boxes as a handle).
    /// Parked on the server, which visits it; a dispatcher roots its copy
    /// before running JS and writes the fresh word back before parking.
    pub response: f64,
    /// A `node:http` server object's exchange is queued with the connection's
    /// socket in `response` and the route here: its dispatch constructs the
    /// response.
    pub(crate) route: Option<crate::server::response::ResponseRoute>,
    pub h2_stream_handle: i64,
    pub h2_stream_headers: Vec<(String, String)>,
    /// Which event takes the request instead of `'request'`. The listener
    /// ADDRESSES are deliberately not carried here: a snapshot parked in the
    /// channel goes stale across a moving collection, so the dispatcher
    /// re-reads them from the server handle (#8082).
    pub(crate) expect: Expect,
    /// An HTTP/1.1 request without a `Host` field, which `requireHostHeader`
    /// refuses.
    pub(crate) hostless: bool,
}

/// What a request's `Expect` header asks of node's `parserOnIncoming`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Expect {
    /// No such header, or HTTP/1.0, where it has no meaning.
    Nothing,
    /// `'checkContinue'`, or `100 Continue` and `'request'` without a listener.
    Continue,
    /// `'checkExpectation'`, or the answer 417 without a listener.
    Other,
}

impl Expect {
    pub(crate) fn of(version: u8, headers: &[(String, String)]) -> Self {
        let mut found = Self::Nothing;
        if version == 0 {
            return found;
        }
        for (_, value) in headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("expect"))
        {
            if names_continue(value.as_bytes()) {
                return Self::Continue;
            }
            found = Self::Other;
        }
        found
    }
}

/// node's `/(?:^|\W)100-continue(?:$|\W)/i`.
fn names_continue(value: &[u8]) -> bool {
    const TOKEN: &[u8] = b"100-continue";
    let ends_word = |b: Option<&u8>| b.is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_');
    value.windows(TOKEN.len()).enumerate().any(|(at, part)| {
        part.eq_ignore_ascii_case(TOKEN)
            && ends_word(value[..at].last())
            && ends_word(value.get(at + TOKEN.len()))
    })
}

impl HttpPendingRequest {
    /// The request's handle: the heap object's address, or a registry id.
    pub(crate) fn request_handle(&self) -> i64 {
        object_handle(self.request)
    }
    /// The response's handle: the heap object's address, or a legacy id.
    pub(crate) fn response_handle(&self) -> i64 {
        object_handle(self.response)
    }

    fn in_slot(mut self, slot: usize) -> Self {
        self.exchange_slot = Some(slot);
        self.request = f64::from_bits(TAG_UNDEFINED);
        self.response = f64::from_bits(TAG_UNDEFINED);
        self.server_handle = 0;
        self
    }
}

/// The address (or legacy id) a boxed object word names.
pub(crate) fn object_handle(value: f64) -> i64 {
    (value.to_bits() & PTR_MASK) as i64
}

/// Queue a decoded exchange on its server for the pump. A server that is
/// already gone has no pump to answer it.
pub(crate) fn queue_server_pending(request: HttpPendingRequest) {
    let Some((server, child)) = object::state_and_child(request.server_handle) else {
        with_base_server_mut(request.server_handle, |s| s.pending.push_back(request));
        return;
    };
    let owner = object::value(request.server_handle);
    // SAFETY: Reusing a pair cannot collect or enter JS. Growth ends this
    // borrow and reprojects the server from its rooted owner below.
    let server = unsafe { &mut *server };
    if let Some(slot) = exchanges::try_reuse(server, child, request.request, request.response) {
        exchanges::schedule(owner);
        server.pending.push_back(request.in_slot(slot));
        return;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let slot = exchanges::save(owner, request.request, request.response);
    with_base_server_mut(object_handle(owner.get()), |s| {
        s.pending.push_back(request.in_slot(slot))
    });
}

pub(crate) fn take_server_pending(server_handle: i64) -> Option<HttpPendingRequest> {
    let Some((server, child)) = object::state_and_child(server_handle) else {
        return with_base_server_mut(server_handle, |s| s.pending.pop_front())?;
    };
    // SAFETY: Pop, clear both traced words and recycle the slot before
    // dispatch can allocate or re-enter the server.
    let server = unsafe { &mut *server };
    let mut request = server.pending.pop_front()?;
    if let Some(slot) = request.exchange_slot.take() {
        (request.request, request.response) = exchanges::take_from(server, child, slot);
        request.server_handle = server_handle;
    }
    Some(request)
}

/// Whether any server this agent owns satisfies `f`.
pub(crate) fn any_owned_server(mut f: impl FnMut(&HttpServer) -> bool) -> bool {
    let mut found = false;
    let mut check = |s: &HttpServer| found |= s.owned_here() && f(s);
    perry_ffi::iter_handles_of::<HttpServer, _>(|s| check(s));
    perry_ffi::iter_handles_of::<crate::server::http2_server::Http2SecureServer, _>(|s| {
        check(&s.base)
    });
    found
}

/// Handles of the servers (any flavour) this agent owns.
pub(crate) fn owned_server_handles() -> Vec<i64> {
    let mut ids = Vec::new();
    perry_ffi::iter_handle_ids_of::<HttpServer, _>(|id| ids.push(id));
    perry_ffi::iter_handle_ids_of::<crate::server::http2_server::Http2SecureServer, _>(|id| {
        ids.push(id)
    });
    ids.retain(|id| with_base_server(*id, HttpServer::owned_here).unwrap_or(false));
    ids
}

/// Phase 4 — pending upgrade ready to fire `'upgrade'` listeners, queued by
/// the turnloop connection layer once the connection has been handed to
/// perry-ext-ws (a WebSocket handshake) or perry-ext-net (a raw upgrade).
pub struct HttpPendingUpgrade {
    pub server: f64,
    pub request_handle: i64,
    /// WebSocket path (real handshakes with a `Sec-WebSocket-Key`): the
    /// perry-ext-ws connection id. 0 on the raw path.
    pub ws_id: i64,
    /// Raw upgrade path: the connection's original ordinary Socket value.
    /// Zero on the WebSocket path, which retains its own protocol id.
    pub raw_socket_value: f64,
    pub owner_agent: u64,
    /// #4973 raw path: unconsumed bytes that followed the request head —
    /// Node's `upgradeHead` argument.
    pub head: Vec<u8>,
}

/// Read the `HttpServer` behind a JS server handle, whichever flavour it is.
///
/// HTTP and HTTPS share the ordinary payload. HTTP/2 embeds the same base.
pub(crate) fn with_base_server<R>(handle: i64, f: impl FnOnce(&HttpServer) -> R) -> Option<R> {
    if let Some(server) = object::state(handle) {
        return Some(f(unsafe { &*server }));
    }
    if let Some(server) = get_handle::<HttpServer>(handle) {
        return Some(f(server));
    }
    get_handle::<crate::server::http2_server::Http2SecureServer>(handle)
        .map(|server| f(&server.base))
}

/// `getConnections(callback)` of an `http2` server.
pub(crate) fn connections(handle: i64, callback: f64) {
    use perry_ext_net::native_transport as net;
    let listener = with_base_server(handle, |server| server.transport_listener);
    match listener.filter(|it| net::server_link(*it).is_ok()) {
        Some(listener) => drop(net::get_connections(listener, callback)),
        None => net::report_connections(f64::from_bits(TAG_UNDEFINED), callback, 0.0),
    }
}

/// Mutate the same base server used by connection admission. The callback must
/// finish before invoking JS, which can re-enter or close the server.
pub(crate) fn with_base_server_mut<R>(
    handle: i64,
    f: impl FnOnce(&mut HttpServer) -> R,
) -> Option<R> {
    if let Some(server) = object::state(handle) {
        return Some(f(unsafe { &mut *server }));
    }
    if let Some(server) = get_handle_mut::<HttpServer>(handle) {
        return Some(f(server));
    }
    get_handle_mut::<crate::server::http2_server::Http2SecureServer>(handle)
        .map(|server| f(&mut server.base))
}

pub(crate) static TURNLOOP_UPGRADES: Mutex<std::collections::VecDeque<HttpPendingUpgrade>> =
    Mutex::new(std::collections::VecDeque::new());

/// Signal tracked connections of `server_handle` to close. With
/// `only_idle`, connections currently processing a request — or mid-way
/// through sending one (#4971) — are left alone (Node's
/// `closeIdleConnections` semantics; `server.close()` also closes idle
/// keep-alive sockets since Node 19).
///
/// A finished response whose bytes have not all left does not make its
/// connection busy: node destroys it and the client gets a cut body. Bun
/// sends the rest first.
pub(crate) fn signal_connections_close(server_handle: i64, only_idle: bool) {
    use crate::server::turnloop_serve as serve;
    let bun = crate::server::bun_server::is_bun_server(server_handle);
    serve::with_connections(server_handle, |id| {
        if only_idle && (serve::is_busy(id) || (bun && serve::finish_response_then_close(id))) {
            return;
        }
        serve::destroy_connection(id);
    });
}

// ============================================================================
// FFI: createServer / listen / close / address
// ============================================================================

/// Single-listener ABI for older direct callers; the result is the server address.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_create_server(handler: i64) -> i64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let cb = if handler == 0 {
        undefined
    } else {
        handle_to_pointer_f64(handler)
    };
    object_handle(object::new_server(cb, undefined, false))
}

perry_ffi::realm_decl! {
    "node:http.createServer", effects = {
        // `new Server(options, requestListener)` (object.rs `init`): the
        // listener (argument 0 when callable, node's swap, else argument 1)
        // is registered through the server's own `on`.
        calls(field(result, on), this = result, args = [str("request"), arg(0)], if_callable = 1);
        calls(field(result, on), this = result, args = [str("request"), arg(1)], if_callable = 1);
        // Per request (turnloop_serve/conn.rs, request_payload.rs
        // alloc_parsed_request): `new server[kIncomingMessage](socket)`,
        // then the parser's [[Set]]s.
        constructs(field(result, symbol(NP_SYMBOL_HTTP_INCOMING_MESSAGE)),
            args = [fresh(node:net.Socket.prototype)], throws = host);
        stores(prim(num) -> field(returned(2), httpVersionMajor));
        stores(prim(num) -> field(returned(2), httpVersionMinor));
        stores(prim(str) -> field(returned(2), httpVersion));
        stores(prim(str) -> field(returned(2), url));
        stores(prim(str) -> field(returned(2), method));
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawHeaders));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_HEADERS_COUNT)));
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawTrailers));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_TRAILERS_COUNT)));
        // response_turnloop.rs: `new server[kServerResponse](req,
        // { highWaterMark, rejectNonStandardBodyWrites })`.
        constructs(field(result, symbol(NP_SYMBOL_HTTP_SERVER_RESPONSE)), args = [returned(2),
            fresh(Object.prototype, fields = {highWaterMark: prim(num | undefined),
                rejectNonStandardBodyWrites: field(result, rejectNonStandardBodyWrites)})], throws = host);
        // server.rs process_pending, upgrade.rs, client_error.rs: the
        // runtime emits through the server's own `emit`.
        calls(field(result, emit), this = result, args = [str("request"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkContinue"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkExpectation"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("dropRequest"), returned(2), field(returned(2), socket)], throws = host);
        calls(field(returned(3), writeContinue), this = returned(3), args = [], throws = host);
        calls(field(returned(3), writeHead), this = returned(3), args = [prim(num)], throws = host);
        calls(field(returned(3), end), this = returned(3), args = [], throws = host);
        calls(field(result, emit), this = result,
            args = [str("upgrade"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("connect"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("clientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype));
        returns(born(HTTP_SERVER, proto = "node:http.Server.prototype"))
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_create_server_with_options(first: f64, second: f64) -> f64 {
    js_node_http_server_new(first, second)
}

perry_ffi::realm_decl! {
    "node:http.Server", effects = {
        // `new Server(options, requestListener)` (object.rs `init`): the
        // listener (argument 0 when callable, node's swap, else argument 1)
        // is registered through the server's own `on`.
        calls(field(result, on), this = result, args = [str("request"), arg(0)], if_callable = 1);
        calls(field(result, on), this = result, args = [str("request"), arg(1)], if_callable = 1);
        // Per request (turnloop_serve/conn.rs, request_payload.rs
        // alloc_parsed_request): `new server[kIncomingMessage](socket)`,
        // then the parser's [[Set]]s.
        constructs(field(result, symbol(NP_SYMBOL_HTTP_INCOMING_MESSAGE)),
            args = [fresh(node:net.Socket.prototype)], throws = host);
        stores(prim(num) -> field(returned(2), httpVersionMajor));
        stores(prim(num) -> field(returned(2), httpVersionMinor));
        stores(prim(str) -> field(returned(2), httpVersion));
        stores(prim(str) -> field(returned(2), url));
        stores(prim(str) -> field(returned(2), method));
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawHeaders));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_HEADERS_COUNT)));
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawTrailers));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_TRAILERS_COUNT)));
        // response_turnloop.rs: `new server[kServerResponse](req,
        // { highWaterMark, rejectNonStandardBodyWrites })`.
        constructs(field(result, symbol(NP_SYMBOL_HTTP_SERVER_RESPONSE)), args = [returned(2),
            fresh(Object.prototype, fields = {highWaterMark: prim(num | undefined),
                rejectNonStandardBodyWrites: field(result, rejectNonStandardBodyWrites)})], throws = host);
        // server.rs process_pending, upgrade.rs, client_error.rs: the
        // runtime emits through the server's own `emit`.
        calls(field(result, emit), this = result, args = [str("request"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkContinue"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkExpectation"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("dropRequest"), returned(2), field(returned(2), socket)], throws = host);
        calls(field(returned(3), writeContinue), this = returned(3), args = [], throws = host);
        calls(field(returned(3), writeHead), this = returned(3), args = [prim(num)], throws = host);
        calls(field(returned(3), end), this = returned(3), args = [], throws = host);
        calls(field(result, emit), this = result,
            args = [str("upgrade"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("connect"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("clientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype));
        returns(born(HTTP_SERVER, proto = "node:http.Server.prototype"))
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_new(first: f64, second: f64) -> f64 {
    object::new_server(first, second, false)
}

/// Largest `requestTimeout` Node accepts, mirroring its
/// `kMaxRequestTimeout = MAX_SAFE_INTEGER` (`2**53 - 1`) ceiling in
/// `lib/_http_server.js`.
const MAX_REQUEST_TIMEOUT_MS: f64 = 9_007_199_254_740_991.0;

/// Coerce a `requestTimeout` (ms) into the same finite, non-negative,
/// integer, `MAX_SAFE_INTEGER`-bounded domain Node enforces via
/// `validateInteger(value, 'requestTimeout', 0, kMaxRequestTimeout)`,
/// so the value the in-flight reaper later casts to `u64` to build a
/// `Duration` deadline can never overflow.
///
/// The bug this guards (CodeRabbit, #5663): an un-sanitized `f64`
/// reaching `grace_ms as u64` produces a garbage deadline — Rust's
/// saturating float→int cast turns `Infinity` into `u64::MAX` (a
/// deadline that never fires) and an oversized finite value into a
/// nonsensical one. Node rejects those at construction with
/// `ERR_OUT_OF_RANGE`; lacking a throw path here, we coerce to the
/// nearest in-range value instead — non-finite falls back to Node's
/// 300s default, out-of-range clamps to `[0, MAX_SAFE_INTEGER]`, and
/// the fractional part is truncated to an integer ms count. `0` is
/// preserved (Node's "disabled" receiving-timeout sentinel).
pub(crate) fn sanitize_request_timeout(ms: f64) -> f64 {
    if !ms.is_finite() {
        return 300_000.0;
    }
    ms.trunc().clamp(0.0, MAX_REQUEST_TIMEOUT_MS)
}

/// Read each Node-documented timeout/socket knob off the options
/// object and overwrite the server's default. Missing keys leave the
/// default in place; non-numeric values silently no-op (matches
/// Node, which coerces or ignores most invalid types).
///
/// Uses the same JSON-round-trip pattern as `extract_port`/`ListenArgs::settle`
/// in `types.rs` so we don't introduce a second runtime-object-read API
/// surface — keeps the crate independent of perry-runtime's internal
/// ObjectHeader layout.
#[cfg(test)]
pub(crate) fn apply_server_options(server: &mut HttpServer, options_f64: f64) {
    use perry_ffi::JsValue;
    let v = JsValue::from_bits(options_f64.to_bits());
    if !v.is_pointer() {
        return;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options_f64);
    let json = perry_ffi::json_stringify(v);
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
    }
    let class = perry_ffi::object_field_by_name(
        JsValue::from_bits(options.get().to_bits()),
        "ServerResponse",
    );
    let class = f64::from_bits(class.bits());
    if unsafe { js_is_truthy(class) } != 0 {
        server.response_class = class;
    }
    let class = perry_ffi::object_field_by_name(
        JsValue::from_bits(options.get().to_bits()),
        "IncomingMessage",
    );
    let class = f64::from_bits(class.bits());
    if unsafe { js_is_truthy(class) } != 0 {
        server.request_class = class;
    }
    let Some(json) = json else {
        return;
    };
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&json) else {
        return;
    };
    let as_num = |key: &str| -> Option<f64> {
        parsed
            .get(key)
            .and_then(|v| v.as_f64())
            .filter(|n| !n.is_nan())
    };
    let as_bool = |key: &str| -> Option<bool> { parsed.get(key).and_then(|v| v.as_bool()) };
    if let Some(v) = as_bool("rejectNonStandardBodyWrites") {
        server.reject_non_standard_body_writes = v;
    }

    if let Some(v) = as_num("headersTimeout") {
        server.headers_timeout = v;
    }
    if let Some(v) = as_num("keepAliveTimeout") {
        server.keep_alive_timeout = v;
    }
    if let Some(v) = as_num("keepAliveTimeoutBuffer") {
        server.keep_alive_timeout_buffer = v;
    }
    if let Some(v) = as_num("requestTimeout") {
        server.request_timeout = sanitize_request_timeout(v);
        if as_num("headersTimeout").is_none() {
            server.headers_timeout = server.request_timeout.min(60_000.0);
        }
    }
    if let Some(v) = as_num("timeout") {
        server.idle_timeout = v;
    }
    if let Some(v) = as_num("maxHeadersCount") {
        server.max_headers_count = v;
    }
    if let Some(v) = as_num("maxRequestsPerSocket") {
        server.max_requests_per_socket = v;
    }
    if let Some(v) = as_num("keepAliveInitialDelay") {
        server.keep_alive_initial_delay = v;
    }
    if let Some(v) = as_bool("noDelay") {
        server.no_delay = v;
    }
    if let Some(v) = as_bool("keepAlive") {
        server.keep_alive = v;
    }
}

// ============================================================================
// Issue #2210 — server.<timeout> property accessors
// ============================================================================
//
// Seven numeric knobs (`headersTimeout`, `keepAliveTimeout`,
// `keepAliveTimeoutBuffer`, `requestTimeout`, `timeout`,
// `maxHeadersCount`, `maxRequestsPerSocket`)
// plus the `setTimeout(ms, cb?)` instance method. Phase 1 stores +
// reads back; Phase 2 (hyper connection-builder + per-request deadline)
// is the follow-up tracked in #2210. The getter/setter naming follows
// the existing `__get_<prop>` / `__set_<prop>` convention from the
// Agent and ServerResponse rows in `native_table/http.rs`.

macro_rules! server_getter {
    ($name:ident, $field:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(handle: i64) -> f64 {
            get_handle::<HttpServer>(handle)
                .map(|s| s.$field)
                .unwrap_or(0.0)
        }
    };
}

macro_rules! server_setter {
    ($name:ident, $field:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(handle: i64, value: f64) -> f64 {
            if let Some(s) = get_handle_mut::<HttpServer>(handle) {
                s.$field = value;
            }
            value
        }
    };
}

server_getter!(js_node_http_server_headers_timeout, headers_timeout);
server_setter!(js_node_http_server_set_headers_timeout, headers_timeout);
server_getter!(js_node_http_server_keep_alive_timeout, keep_alive_timeout);
server_setter!(
    js_node_http_server_set_keep_alive_timeout,
    keep_alive_timeout
);
server_getter!(
    js_node_http_server_keep_alive_timeout_buffer,
    keep_alive_timeout_buffer
);
server_setter!(
    js_node_http_server_set_keep_alive_timeout_buffer,
    keep_alive_timeout_buffer
);
server_getter!(js_node_http_server_request_timeout, request_timeout);
/// `server.requestTimeout = ms` — sanitized rather than macro-generated
/// so the stored value is always a finite, non-negative, integer,
/// `MAX_SAFE_INTEGER`-bounded ms count (see `sanitize_request_timeout`).
/// This keeps the in-flight reaper's `grace_ms as u64` cast from
/// overflowing on `Infinity`/oversized values regardless of which
/// setter path (constructor option or this property) wrote the field.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_set_request_timeout(handle: i64, value: f64) -> f64 {
    let sanitized = sanitize_request_timeout(value);
    if let Some(s) = get_handle_mut::<HttpServer>(handle) {
        s.request_timeout = sanitized;
    }
    value
}
server_getter!(js_node_http_server_idle_timeout, idle_timeout);
server_setter!(js_node_http_server_set_idle_timeout, idle_timeout);
server_getter!(js_node_http_server_max_headers_count, max_headers_count);
server_setter!(js_node_http_server_set_max_headers_count, max_headers_count);
server_getter!(
    js_node_http_server_max_requests_per_socket,
    max_requests_per_socket
);
server_setter!(
    js_node_http_server_set_max_requests_per_socket,
    max_requests_per_socket
);

/// `server.setTimeout(msecs, [callback])` — the canonical EventEmitter-
/// style setter. The callback (if provided) is registered as a
/// `'timeout'` listener; we store the raw closure handle and let the
/// existing listener-firing path emit it once Phase 2 wires up the
/// idle-detector. Returns the server handle for chaining.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_set_timeout_method(
    handle: i64,
    msecs: f64,
    callback: i64,
) -> i64 {
    if let Some(s) = get_handle_mut::<HttpServer>(handle) {
        s.idle_timeout = msecs;
        if callback != 0 {
            s.add_listener("timeout", callback, false, false);
        }
    }
    handle
}

/// `server.ref()` — mark the server as keeping the event loop alive
/// (the default) and return the receiver handle so chains like
/// `server.ref().listen(...)` work. #5011 — without this row the call
/// fell through to a generic handler that returned the handle as a raw
/// number, so `s.ref() === s` was false and chaining broke.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_ref(handle: i64) -> i64 {
    if let Some(s) = get_handle_mut::<HttpServer>(handle) {
        s.set_refed(true);
    }
    handle
}

/// `server.unref()` — stop the server from keeping the process alive and
/// return the receiver handle (Node returns `this`). Clearing `refed`
/// drops the server out of `server_is_active`, so the event loop can
/// exit even while the server is still bound. #5011.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_unref(handle: i64) -> i64 {
    if let Some(s) = get_handle_mut::<HttpServer>(handle) {
        s.set_refed(false);
    }
    handle
}

/// `server.listen(port?, host?, backlog?, cb?)` — bind + start accepting.
/// Returns immediately; requests are decoded by the turnloop connection layer
/// and dispatched from the main-thread pump
/// (`js_node_http_server_process_pending`).
///
/// `args_array` is a raw `*const ArrayHeader` carrying every user-supplied
/// `listen()` argument (codegen packs them via the `NA_VARARGS` arg kind).
/// `parse_listen_args` resolves Node's variadic overloads by value type — a
/// bare numeric/options/path first arg, an optional standalone host string,
/// and the (single) function callback wherever it lands. Issue #2041.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_server_listen(server_handle: i64, args_array: i64) -> i64 {
    unsafe {
        listen_http_server(
            server_handle,
            crate::server::types::parse_listen_args(args_array),
        )
    }
}

pub(super) unsafe fn listen_http_server(
    server_handle: i64,
    parsed: crate::server::types::ListenArgs,
) -> i64 {
    unsafe {
        // Returns `server_handle` so `createServer(...).listen(...).on(...)` chains
        // as in Node.
        let crate::server::types::ListenTarget {
            port,
            host,
            ipv6_only,
        } = parsed.settle(
            |callback| {
                if let Some(s) = get_handle_mut::<HttpServer>(server_handle) {
                    register_listen_callback(s, callback);
                }
            },
            3000,
        );

        // #4962 — cluster workers coordinate the bind with the primary. Under
        // SCHED_RR the primary owns the socket and passes accepted fds to this
        // worker (no local bind); otherwise (SCHED_NONE, or off-cluster) the
        // worker binds the primary-resolved port itself with SO_REUSEPORT so
        // `listen(0)` still shares one ephemeral port (#4914).
        let address_type: i32 = if host.contains(':') { 6 } else { 4 };
        let is_worker = crate::server::cluster_bind::is_cluster_worker();
        let rr = is_worker && crate::server::cluster_bind::worker_sched_is_rr();
        let resolved = if is_worker {
            crate::server::cluster_bind::worker_query_listen(
                &host,
                port as i32,
                address_type,
                rr,
                ipv6_only,
            )
        } else {
            None
        };
        let plan = ListenPlan {
            server_handle,
            host,
            port,
            resolved,
            ipv6_only,
            rr_inject: cfg!(unix) && rr && resolved.is_some(),
            #[cfg(unix)]
            address_type,
        };

        // The bind happens on the thread that owns this agent's turnloop loop.
        // That is this thread in every ordinary program. A thread acting for an
        // agent another thread owns (an embedder's pump thread) posts the bind to
        // the owner — which serves the same JS heap — instead of running a second
        // transport of its own; see `turnloop_serve::post_to_owner`.
        if crate::server::turnloop_serve::enabled() {
            if plan.bind() {
                finish_listen(server_handle);
            } else if let Some(s) = get_handle_mut::<HttpServer>(server_handle) {
                withdraw_listen_callbacks(s);
            }
            return server_handle;
        }

        // Posted: the `listen(cb)` callback is already on the server, rooted by
        // this crate's scanner; only the `'listening'` emit waits for the bind to
        // land on the owner's turn.
        let (host, port) = (plan.host.clone(), plan.port);
        let posted = crate::server::turnloop_serve::post_to_owner(Box::new(move || {
            let server_handle = plan.server_handle;
            if crate::server::turnloop_serve::enabled() && plan.bind() {
                finish_listen(server_handle);
            } else {
                if !crate::server::turnloop_serve::enabled() {
                    queue_listen_error_parts(
                        server_handle,
                        &plan.host,
                        plan.port,
                        crate::server::turnloop_serve::NO_LOOP_CODE,
                        0,
                        "listen",
                    );
                }
                if let Some(s) = get_handle_mut::<HttpServer>(server_handle) {
                    withdraw_listen_callbacks(s);
                }
            }
        }));
        if let Some(code) = posted.error_code() {
            // No loop exists for this agent anywhere (a host where `Loop::new`
            // failed), or the owner's postbox refused every retry: report it
            // where Node reports a failed listen.
            queue_listen_error_parts(server_handle, &host, port, code, 0, "listen");
            if let Some(s) = get_handle_mut::<HttpServer>(server_handle) {
                withdraw_listen_callbacks(s);
            }
        }
        server_handle
    }
}

/// Everything `listen()` needs on the loop's owner thread, owned so it can be
/// posted there.
struct ListenPlan {
    server_handle: i64,
    host: String,
    port: u16,
    /// The port the cluster primary handed back, if any.
    resolved: Option<u16>,
    ipv6_only: bool,
    /// A SCHED_RR worker whose primary answered: the primary owns the socket
    /// and passes accepted descriptors instead of this worker binding.
    rr_inject: bool,
    /// 4 or 6; keys the primary's descriptor channel.
    #[cfg(unix)]
    address_type: i32,
}

impl ListenPlan {
    /// Bind (or, for a SCHED_RR worker, start adopting the primary's
    /// descriptors) on this thread's loop. Returns whether the server is now
    /// listening; a failure has already been reported (queued as `'error'`).
    fn bind(&self) -> bool {
        if self.rr_inject {
            return self.start_rr_inject();
        }
        match try_listen_on_turnloop(
            self.server_handle,
            &self.host,
            self.port,
            self.resolved,
            self.ipv6_only,
        ) {
            // The bind failed and `try_listen_on_turnloop` queued the error.
            Some(false) => false,
            Some(_) => true,
            // Only reachable if the loop vanished between the caller's check
            // and the bind: report it rather than leave the listen hanging.
            None => {
                queue_listen_error_parts(
                    self.server_handle,
                    &self.host,
                    self.port,
                    crate::server::turnloop_serve::NO_LOOP_CODE,
                    0,
                    "listen",
                );
                false
            }
        }
    }

    /// SCHED_RR worker (#4962): the primary accepts and passes each
    /// connection's descriptor over the cluster IPC channel. A bridge thread
    /// parks on `recv_fd` and hands every descriptor to this agent's loop
    /// (`turnloop_serve::adopt_connection`), where it is served exactly like a
    /// connection turnloop accepted itself.
    #[cfg(unix)]
    fn start_rr_inject(&self) -> bool {
        let actual_port = self.resolved.expect("rr_inject implies a resolved port");
        crate::server::cluster_bind::notify_listening(&self.host, actual_port);
        let no_delay = match get_handle_mut::<HttpServer>(self.server_handle) {
            Some(s) => {
                s.bound_port = actual_port;
                s.bound_host = self.host.clone();
                s.set_listening(true);
                s.no_delay
            }
            None => return false,
        };
        let key_id =
            crate::server::cluster_bind::compute_key_id(&self.host, actual_port, self.address_type);
        let closed = Arc::new(AtomicBool::new(false));
        RR_INJECT_CLOSED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(self.server_handle, closed.clone());
        let server_handle = self.server_handle;
        // `recv_fd` blocks until the primary passes an fd (or the channel
        // closes → fd < 0), so it runs on its own thread for the server's
        // lifetime. It never touches the loop: each descriptor is posted to
        // the owner, which adopts it.
        std::thread::spawn(move || {
            loop {
                let fd = crate::server::cluster_bind::recv_fd(key_id);
                if fd < 0 {
                    break;
                }
                // SAFETY: `recv_fd` returns a descriptor received over SCM_RIGHTS
                // that nothing else in this process owns.
                let stream = unsafe {
                    <std::net::TcpStream as std::os::unix::io::FromRawFd>::from_raw_fd(fd)
                };
                if closed.load(Ordering::Acquire) {
                    // `server.close()` ran: stop accepting. Dropping the stream
                    // closes the connection the primary handed over.
                    drop(stream);
                    break;
                }
                // Match Node's per-connection `noDelay` (default on).
                let _ = stream.set_nodelay(no_delay);
                crate::server::turnloop_serve::adopt_connection(server_handle, stream.into());
            }
        });
        true
    }

    #[cfg(not(unix))]
    fn start_rr_inject(&self) -> bool {
        false
    }
}

/// SCHED_RR workers' "stop accepting" flag, set by `server.close()`.
static RR_INJECT_CLOSED: std::sync::LazyLock<Mutex<HashMap<i64, Arc<AtomicBool>>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// A listen that succeeded: create the server's async resource and queue the
/// deferred `'listening'` emit.
///
/// #4903 — queue the `'listening'` emit (the optional `cb` argument is already
/// one of its listeners) for the main-thread pump instead of firing it
/// synchronously. Node emits
/// `'listening'` on a later event-loop tick, after the current synchronous
/// script segment finishes; firing inline ran the callback before
/// `const server = http.createServer().listen(0, cb)` had assigned `server`,
/// so `server.address()` inside the callback threw "Cannot read properties of
/// undefined". The pump fires both with `this` bound to the server (#2132), via
/// `drain_deferred_listen_for`. The provider is initialized only after the
/// bind succeeded, so a failed listen cannot leak a resource with no matching
/// destroy edge.
fn finish_listen(server_handle: i64) {
    let server_async_id = unsafe {
        crate::js_async_hooks_provider_init(b"TCPSERVERWRAP".as_ptr(), b"TCPSERVERWRAP".len())
    };
    if let Some(s) = get_handle_mut::<HttpServer>(server_handle) {
        s.async_id = server_async_id;
        queue_deferred_listening_emit(s);
    } else {
        unsafe { crate::js_async_hooks_provider_destroy(server_async_id) };
    }
}

/// `server.close(cb?)` — stop accepting; `'close'` fires once every connection
/// has closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_server_close(server_handle: i64, callback: i64) {
    // P5: stop accepting. In-flight connections finish, which is Node's
    // contract; the idle ones are destroyed by `signal_connections_close`
    // below.
    close_server(server_handle, callback);
    // A SCHED_RR worker has no listener of its own: tell its descriptor
    // bridge to stop handing connections over.
    if let Some(closed) = RR_INJECT_CLOSED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&server_handle)
    {
        closed.store(true, Ordering::Release);
    }
    // Node 19+: `server.close()` destroys idle keep-alive connections
    // (active requests are allowed to finish) (#4905).
    signal_connections_close(server_handle, true);
}

/// `server.closeAllConnections()` — destroy every tracked connection
/// of this server, including ones with an in-flight request (#4905).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_close_all_connections(handle: i64) {
    signal_connections_close(handle, false);
    // Parked async requests on the destroyed connections can never flush
    // a response (their connection is gone) — drop them now so `has_in_flight_requests()`
    // doesn't pin the event loop.
    let roots = perry_ffi::TransientRootScope::enter();
    // Rooted as soon as they leave the server: no allocation in between.
    let parked: Vec<_> = with_base_server_mut(handle, |s| std::mem::take(&mut s.in_flight))
        .unwrap_or_default()
        .into_iter()
        .map(|e| {
            let owner = object::value(handle);
            let (request, response) = e.values(owner);
            e.release(owner);
            (roots.root_nanbox(request), roots.root_nanbox(response))
        })
        .collect();
    for (req, res) in parked {
        let answered = response_writable_ended(object_handle(res.get()));
        finalize_request_handles(req.get(), res.get(), answered);
    }
}

/// `server.closeIdleConnections()` — destroy connections with no
/// in-flight request (idle keep-alive sockets) (#4905).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_close_idle_connections(handle: i64) {
    signal_connections_close(handle, true);
}

/// `server.address()` — returns `{ port, address, family }` as a
/// JSON-stringified object. TS-side wrapper parses with `JSON.parse`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_address_json(handle: i64) -> *mut StringHeader {
    let s = get_handle::<HttpServer>(handle)
        .map(|s| {
            if !s.listening {
                "null".to_string()
            } else {
                let family = if s.bound_host.contains(':') {
                    "IPv6"
                } else {
                    "IPv4"
                };
                serde_json::json!({
                    "port": s.bound_port,
                    "address": s.bound_host,
                    "family": family,
                })
                .to_string()
            }
        })
        .unwrap_or_else(|| "null".to_string());
    alloc_string(&s).as_raw()
}

/// `server.listening` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_listening(handle: i64) -> i32 {
    get_handle::<HttpServer>(handle)
        .map(|s| if s.listening { 1 } else { 0 })
        .unwrap_or(0)
}

/// `server.listening` getter as a JS boolean value.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_listening_value(handle: i64) -> f64 {
    f64::from_bits(
        JsValue::from_bool(
            get_handle::<HttpServer>(handle)
                .map(|s| s.listening)
                .unwrap_or(false),
        )
        .bits(),
    )
}

/// `server.on(event, cb)` — register a listener. Standard event names:
/// `'request'`, `'connection'`, `'close'`, `'listening'`, `'error'`,
/// `'upgrade'`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_server_on(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
    if let Some(s) = get_handle_mut::<HttpServer>(handle) {
        s.add_listener(&event, callback, false, false);
    }
    handle_to_pointer_f64(handle)
}

/// `server.removeAllListeners([event])` — drop every listener for `event`,
/// or every listener for every event when `event_name_ptr` is null (#4973:
/// test-http-upgrade-server clears its `'upgrade'` listeners between
/// phases so the next Upgrade request falls through to `'request'`).
///
/// # Safety
/// FFI entry; `event_name_ptr` is either null or a valid StringHeader.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_server_remove_all_listeners(
    handle: i64,
    event_name_ptr: *const StringHeader,
) -> f64 {
    if let Some(s) = get_handle_mut::<HttpServer>(handle) {
        if event_name_ptr.is_null() {
            s.listeners.clear();
            s.handler = 0;
        } else if let Some(event) = read_string_header(event_name_ptr as *mut _) {
            s.listeners.remove(&event);
            if event == "request" {
                s.handler = 0;
            }
        }
    }
    handle_to_pointer_f64(handle)
}

/// `server.removeListener(event, cb)` / `server.off(event, cb)` — remove one
/// registration of `cb` for `event` (last-registered first, matching Node).
///
/// # Safety
/// FFI entry; pointers must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_server_remove_listener(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
    if let Some(s) = get_handle_mut::<HttpServer>(handle)
        && s.remove_listener(&event, callback).is_none()
        && event == "request"
        && s.handler == callback
    {
        s.handler = 0;
    }
    handle_to_pointer_f64(handle)
}

// ============================================================================
// Request dispatch — main-thread event loop
// ============================================================================

// ============================================================================
// Issue #604/#9696 — main-thread pump registered with perry-runtime.
//
// `listen()` returns immediately after starting to accept on the agent's
// turnloop loop, so code after it (`await new Promise(r =>
// server.listen(port, r))`, `server.close()`) runs. The
// `js_node_http_server_has_active` and `js_node_http_server_process_pending`
// callbacks are registered with the runtime when this extension initializes.
// The codegen-emitted main loop invokes the registry each tick, so requests +
// upgrades are dispatched on the main thread from the outer event loop.
//
// The request pump walks the handle registry via `iter_handles_of`
// (covers HTTP/1, HTTPS, and HTTP/2 — HTTPS / HTTP/2 wrap an
// `HttpServer` inside their own struct, so checking the standalone
// HttpServers + the `.base` of the wrappers covers all three).
// ============================================================================

/// Returns 1 if any registered HTTP/HTTPS/HTTP/2 server is currently
/// listening, has pending requests, or has pending upgrade events.
/// Registered as a runtime keepalive contributor so the codegen-emitted main
/// loop cannot exit before the accept loop has a chance to push the first
/// request through the channel.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_has_active() -> i32 {
    let mut active = i32::from(activity::has_active_servers());
    if active == 0 && crate::server::http2_server::has_active_h2_clients() {
        active = 1;
    }
    // #4728 — a request parked awaiting an async handler keeps the loop
    // alive so the deferred `res.end()` can still flush before exit.
    if active == 0 && has_in_flight_requests() {
        active = 1;
    }
    active
}

/// Drain pending requests + upgrades from every registered server,
/// dispatching to the user handler / `'upgrade'` listener on the
/// main thread. Called each tick by perry-stdlib's pump (gated on
/// `external-http-server-pump`). Returns the total count drained.
///
/// Async handlers return to the event loop without blocking other requests.
/// Their request/response handles remain in the in-flight owner until the
/// response ends or its transport is destroyed.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_server_process_pending() -> i32 {
    let mut count = 0i32;

    // The runtime's outer-pump tick-begin hook promotes prior-tick handle
    // quarantine before any extension callback runs. Do not drain it again
    // here: nested pumps and later extensions still belong to the same tick.
    // Settle `Bun.serve` fetch/error promises before the ordinary in-flight
    // reaper observes their ServerResponse handles.
    count += crate::server::bun_server::process_pending_promises();

    // P5: a connection that died before its response completed raises Node's
    // `'aborted'` on the request; the sink queued it because it may not run JS.
    // It runs before the reaper, which closes that exchange's response and
    // retires its request: `'aborted'` comes first in Node.
    count += turnloop_listen::drain_aborted_requests();

    // #4728 — finalize any async-handler requests that have flushed their
    // response since the last tick (or timed out) before draining new ones.
    reap_in_flight_requests();

    // Snapshot handle ids first so we can mutate handle state
    // (drain channels, free per-request handles) without the
    // DashMap iterator dangling.
    // #11433: each loop below visits only the servers this agent created.
    let mut http_handles: Vec<i64> = Vec::new();
    perry_ffi::iter_handle_ids_of::<HttpServer, _>(|id| http_handles.push(id));
    http_handles.retain(|h| get_handle::<HttpServer>(*h).is_some_and(HttpServer::owned_here));
    for h in http_handles {
        // #4903 — fire the deferred `'listening'` emit + listen callbacks
        // before draining requests: the listen callback is usually what
        // kicks off the client request in the first place.
        count += drain_deferred_listen_for::<HttpServer, _>(h, |s| s);
        count += drain_deferred_close_for::<HttpServer, _>(h, |s| s);
        // Drain upgrades first so they don't get starved by a busy
        // request stream.
        count += drain_upgrades(h);
        count += crate::server::client_error::drain_client_errors(h);
        // The end of a body can dispatch the request behind it, which nothing
        // else would wake this pump for.
        loop {
            while let Some(p) = try_recv_pending_nonblocking(h) {
                process_pending(p);
                count += 1;
            }
            let pushed = crate::server::turnloop_serve::flush_bodies(h);
            if pushed == 0 {
                break;
            }
            count += pushed + drain_upgrades(h);
            count += crate::server::client_error::drain_client_errors(h);
        }
        crate::server::turnloop_serve::settle_deferred_eofs(h);
    }

    let roots = perry_ffi::TransientRootScope::enter();
    for owner in exchanges::owners(&roots) {
        count += drain_upgrades(object_handle(owner.get()));
        count += crate::server::client_error::drain_client_errors(object_handle(owner.get()));
        loop {
            while let Some(request) = take_server_pending(object_handle(owner.get())) {
                process_pending(request);
                count += 1;
            }
            let pushed = crate::server::turnloop_serve::flush_bodies(object_handle(owner.get()));
            if pushed == 0 {
                break;
            }
            count += pushed + drain_upgrades(object_handle(owner.get()));
            count += crate::server::client_error::drain_client_errors(object_handle(owner.get()));
        }
        crate::server::turnloop_serve::settle_deferred_eofs(object_handle(owner.get()));
        exchanges::finish(owner.get());
    }

    let mut h2_handles: Vec<i64> = Vec::new();
    perry_ffi::iter_handle_ids_of::<crate::server::http2_server::Http2SecureServer, _>(|id| {
        h2_handles.push(id)
    });
    h2_handles.retain(|h| {
        get_handle::<crate::server::http2_server::Http2SecureServer>(*h)
            .is_some_and(|s| s.base.owned_here())
    });
    for h in h2_handles {
        count += drain_deferred_listen_for::<crate::server::http2_server::Http2SecureServer, _>(
            h,
            |s| &mut s.base,
        );
        count +=
            drain_deferred_close_for::<crate::server::http2_server::Http2SecureServer, _>(h, |s| {
                &mut s.base
            });
        // The HTTP/1.1 connections of `allowHTTP1` queue theirs like any other.
        count += drain_upgrades(h);
        count += crate::server::client_error::drain_client_errors(h);
        count += crate::server::http2_server::process_pending_h2_events();
        loop {
            while let Some(p) = crate::server::http2_server::try_recv_pending_h2_nonblocking(h) {
                crate::server::http2_server::process_pending_h2(p);
                count += 1;
                count += crate::server::http2_server::process_pending_h2_events();
            }
            let pushed = crate::server::turnloop_serve::flush_bodies(h);
            if pushed == 0 {
                break;
            }
            count += pushed + drain_upgrades(h);
            count += crate::server::client_error::drain_client_errors(h);
        }
        crate::server::turnloop_serve::settle_deferred_eofs(h);
        crate::server::turnloop_h2::settle_ended_sessions(h);
    }
    count += crate::server::http2_server::process_pending_h2_events();

    count
}

/// Deliver every pending `'upgrade'` for one server handle.
///
/// Shared by the HTTP and HTTPS drains: `TURNLOOP_UPGRADES` is keyed by server
/// handle and knows nothing about which of the two queued the record.
fn drain_upgrades(server_handle: i64) -> i32 {
    let mut count = 0;
    let roots = perry_ffi::TransientRootScope::enter();
    let owner = roots.root_nanbox(object::value(server_handle));
    while let Some(up) = try_recv_upgrade(object_handle(owner.get())) {
        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_nanbox(up.raw_socket_value);
        // The logical request and WebSocket protocol handles still use the
        // phase C freelist. Socket identity is its ordinary JS value above.
        unsafe {
            js_handle_clear_side_tables(up.request_handle);
            js_handle_clear_side_tables(up.ws_id);
        }
        if perry_ext_net::native_transport::socket_link(socket.get()).is_ok() {
            if !crate::server::upgrade::fire_upgrade_listeners(
                object_handle(owner.get()),
                up.request_handle,
                socket.get(),
                up.head,
            ) {
                // Listeners may disappear between connection admission and
                // delivery. Nobody owns this raw upgrade in that case.
                perry_ext_net::native_transport::destroy(socket.get());
                perry_ffi::drop_handle(up.request_handle);
            }
            crate::socket_handover::release(socket.get());
        } else if up.ws_id == 0 {
            // The raw socket is gone, and there is nothing to hand over.
            perry_ffi::drop_handle(up.request_handle);
        } else {
            perry_ext_ws::accept_attached_connection(
                object_handle(owner.get()),
                handle_to_pointer_f64(up.request_handle),
                up.ws_id,
            );
            crate::server::upgrade::fire_upgrade_listeners(
                object_handle(owner.get()),
                up.request_handle,
                handle_to_pointer_f64(up.ws_id),
                Vec::new(),
            );
        }
        count += 1;
    }
    count
}

fn try_recv_upgrade(server_handle: i64) -> Option<HttpPendingUpgrade> {
    let mut q = TURNLOOP_UPGRADES.lock().ok()?;
    let index = q
        .iter()
        .position(|p| object_handle(p.server) == server_handle)?;
    q.remove(index)
}

/// Non-blocking try_recv: returns immediately so the pump can move on to
/// the next server / next tick.
/// The codegen-emitted main loop's `js_wait_for_event` provides the
/// blocking wait at the outer level via condvar, so we don't need to
/// spin here.
pub(crate) fn try_recv_pending_nonblocking(server_handle: i64) -> Option<HttpPendingRequest> {
    // P5: a turnloop server decodes on this thread, so its requests are in a
    // plain queue — no channel, no cross-thread notify.
    crate::server::turnloop_serve::take_pending(server_handle)
}

/// A heap request's body reaches its stream once the `'request'` listeners
/// have run, as node's parser pushes it after `parserOnIncoming` returns.
pub(crate) fn deliver_heap_body(req: f64, connection: Option<&RootedSocket>) {
    crate::server::request_payload::deliver_body(object_handle(req), connection);
}

/// The connection of an HTTP/1 request, read before the program can assign
/// `req.socket`.
pub(crate) fn connection_of(req: f64) -> Option<RootedSocket> {
    if !crate::server::request_payload::is_request(object_handle(req)) {
        return None;
    }
    let socket = unsafe { perry_ffi::runtime_get(req, b"socket") };
    JsValue::from_bits(socket.to_bits())
        .is_pointer()
        .then(|| RootedSocket::new(socket))
}

/// Node's answer to an HTTP/1.1 request without a `Host`, if the server's
/// `requireHostHeader` asks for one.
///
/// # Safety
/// Both arguments are live values on this agent.
unsafe fn refuse_hostless(owner: f64, response: f64) -> bool {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let response = scope.root_nanbox(response);
    // SAFETY: every value is read from its root after each allocation.
    unsafe {
        let required = perry_ffi::runtime_get(owner.get(), b"requireHostHeader");
        if !crate::server::response_payload::truthy(required) {
            return false;
        }
        let name = scope.root_nanbox(constructor::key("Connection"));
        let close = scope.root_nanbox(constructor::key("close"));
        let headers = perry_ffi::js_array_alloc(2);
        let headers = perry_ffi::js_array_push(headers, JsValue::from_bits(name.get().to_bits()));
        let headers = perry_ffi::js_array_push(headers, JsValue::from_bits(close.get().to_bits()));
        let headers = f64::from_bits(JsValue::from_object_ptr(headers.cast::<u8>()).bits());
        perry_ffi::runtime_call(response.get(), b"writeHead", &[400.0, headers]);
        perry_ffi::runtime_call(response.get(), b"end", &[]);
    }
    true
}

/// Construct the response of an exchange on a server object and deliver both
/// messages, as node's `parserOnIncoming`. A throw anywhere in it is an
/// uncaught exception that stops the connection's parser. The response, unless
/// there is none left to answer.
fn dispatch_exchange(
    owner: &perry_ffi::TransientRootedNanbox,
    req: &perry_ffi::TransientRootedNanbox,
    socket: &perry_ffi::TransientRootedNanbox,
    pending: &mut HttpPendingRequest,
) -> Option<f64> {
    use crate::server::bun_server::call_catching;
    use crate::server::turnloop_serve as serve;
    use perry_ext_net::native_transport as net;

    let undefined = f64::from_bits(TAG_UNDEFINED);
    let scope = perry_ffi::TransientRootScope::enter();
    let connection = JsValue::from_bits(socket.get().to_bits())
        .is_pointer()
        .then(|| net::RootedSocket::new(socket.get()));
    let route = pending.route.take();
    if let (Some(id), Some((_, seq))) = (&connection, &route)
        && serve::discard_after_throw(id, *seq)
    {
        return None;
    }
    let threw = |error: f64| {
        let error = scope.root_nanbox(error);
        if let Some(id) = &connection {
            serve::callback_threw(id, serve::HEAD_THREW);
        }
        net::uncaught(error.get());
    };

    let born = unsafe {
        call_catching(|| {
            crate::server::response::exchange_response(
                object_handle(owner.get()),
                req.get(),
                socket.get(),
                route,
            )
        })
    };
    if let Some(error) = born.thrown {
        threw(error);
        return None;
    }
    let response = scope.root_nanbox(born.value);

    let delivered = unsafe {
        call_catching(|| {
            if pending.hostless && refuse_hostless(owner.get(), response.get()) {
                return undefined;
            }
            if crate::server::response::limit_exchange(owner.get(), socket.get(), response.get()) {
                let event = constructor::key("dropRequest");
                perry_ffi::runtime_call(owner.get(), b"emit", &[event, req.get(), socket.get()]);
                perry_ffi::runtime_call(response.get(), b"writeHead", &[503.0]);
                perry_ffi::runtime_call(response.get(), b"end", &[]);
                return undefined;
            }
            let listens = |event| serve::has_listener(object_handle(owner.get()), event);
            let event = match pending.expect {
                Expect::Nothing => "request",
                Expect::Continue if listens("checkContinue") => "checkContinue",
                Expect::Continue => {
                    perry_ffi::runtime_call(response.get(), b"writeContinue", &[]);
                    "request"
                }
                Expect::Other if listens("checkExpectation") => "checkExpectation",
                Expect::Other => {
                    perry_ffi::runtime_call(response.get(), b"writeHead", &[417.0]);
                    perry_ffi::runtime_call(response.get(), b"end", &[]);
                    return undefined;
                }
            };
            let event = constructor::key(event);
            perry_ffi::runtime_call(owner.get(), b"emit", &[event, req.get(), response.get()]);
            undefined
        })
    };
    match delivered.thrown {
        Some(error) => threw(error),
        None => deliver_heap_body(req.get(), connection.as_ref()),
    }
    Some(response.get())
}

/// Dispatch one pending request — fire `'request'` listeners, then
/// the main handler, then await any returned Promise. The handler is
/// expected to call `res.end(...)` itself; the response oneshot
/// fires from inside `js_node_http_res_end`.
fn process_pending(mut pending: HttpPendingRequest) {
    if crate::server::bun_server::is_bun_server(pending.server_handle) {
        crate::server::bun_server::process_request(pending);
        return;
    }
    let exchange_roots = perry_ffi::TransientRootScope::enter();
    let owner = exchange_roots.root_nanbox(handle_to_pointer_f64(pending.server_handle));
    let typed = object::state(pending.server_handle).is_some();
    let req_root = exchange_roots.root_nanbox(pending.request);
    let res_root = exchange_roots.root_nanbox(pending.response);
    let incoming_async_id = unsafe {
        crate::js_async_hooks_provider_begin(
            b"HTTPINCOMINGMESSAGE".as_ptr(),
            b"HTTPINCOMINGMESSAGE".len(),
        )
    };

    // #6710: this handler is about to run on a possibly-RECYCLED handle id —
    // perry-ffi's bounded freelist hands a freed `IncomingMessage` /
    // `ServerResponse` id back out to a later `register_handle`. The per-handle
    // JS-property side tables (`HANDLE_EXPANDO_PROPS` string props +
    // `SYMBOL_PROPERTIES`/attrs/accessors symbol props) are keyed by that id and
    // are NOT cleared on recycle, so without this a fresh request would inherit
    // the previous request's arbitrary own props — e.g. Next.js stores
    // `isRSCRequest` / `NextInternalRequestMeta` on `req` — crossing per-request
    // state across concurrent requests and wedging the App Router render
    // pipeline. Clear them here, on the MAIN thread that owns the thread-local
    // expando table, before any `'request'` listener or the handler observes
    // `req`/`res`. (The Rust `IncomingMessage`/`ServerResponse` structs are
    // already fresh per request via `IncomingMessage::new`; only these
    // id-keyed JS side tables leak.)
    unsafe {
        // A heap request is never a recycled id: no side tables to clear.
        if !crate::server::request_payload::is_request(object_handle(req_root.get())) {
            js_handle_clear_side_tables(object_handle(req_root.get()));
        }
        // A heap response is never a recycled id: no side tables to clear.
        if crate::server::response::is_legacy_response_handle(object_handle(res_root.get())) {
            js_handle_clear_side_tables(object_handle(res_root.get()));
        }
    }

    if typed {
        let answered = dispatch_exchange(&owner, &req_root, &res_root, &mut pending)
            .map(|response| exchange_roots.root_nanbox(response));
        unsafe { js_promise_run_microtasks_await_loop() };
        if let Some(response) = answered {
            pending.server_handle = object_handle(owner.get());
            pending.request = req_root.get();
            pending.response = response.get();
            finalize_or_park_request(&pending);
        }
        if incoming_async_id != 0 {
            unsafe { crate::js_async_hooks_provider_end(incoming_async_id) };
        }
        return;
    }

    let connection = connection_of(req_root.get());
    let res_root = exchange_roots.root_nanbox(crate::server::response::exchange_response(
        object_handle(owner.get()),
        req_root.get(),
        res_root.get(),
        pending.route.take(),
    ));

    // Fire `'request'` listeners (Node's `server.on('request', ...)`).
    // Node's emitter invokes them with `this` bound to the server, so the
    // `function (req, res) { this.address().port }` handler idiom works
    // (#4903). Bind for the synchronous call only — microtasks run outside.
    let server_this = handle_to_pointer_f64(pending.server_handle);

    // #5080 — an `Expect: 100-continue` request with a `'checkContinue'`
    // listener fires that listener *instead of* `'request'` + the handler
    // (Node's dispatch). The listener calls `res.writeContinue()` and then
    // drives the exchange itself.
    // #8082: `pending` is a snapshot built at REQUEST time by the connection
    // layer and parked in the pending queue until this tick — the handler and
    // listener addresses inside it are copies no scanner rewrites, so any
    // moving collection between arrival and dispatch leaves them stale (the
    // forced gate faulted on them at the microtask-pump safepoint minors).
    // Re-read them from the server handle, whose side tables the registered
    // scanner DOES rewrite; the routing decision (`expect`) keeps
    // the arrival-time snapshot semantics. Then root the refreshed values,
    // because each callback below can itself run a moving collection.
    // (`req_root.get()`/`server_this` are small handle ids; the response is rooted above.)
    let (fresh_request_listeners, fresh_check_continue_listeners, fresh_handler) =
        match get_handle_mut::<HttpServer>(pending.server_handle) {
            Some(server) if pending.expect == Expect::Continue => (
                Vec::new(),
                take_server_event_listeners(server, "checkContinue"),
                server.handler,
            ),
            Some(server) => (
                take_server_event_listeners(server, "request"),
                Vec::new(),
                server.handler,
            ),
            // Server gone: nothing safe to dispatch to.
            None => (Vec::new(), Vec::new(), 0),
        };
    let scope = perry_ffi::TransientRootScope::enter();
    let check_continue_rooted = scope.root_addrs(&fresh_check_continue_listeners);
    let request_rooted = scope.root_addrs(&fresh_request_listeners);
    let handler_rooted = scope.root_addr(fresh_handler);

    if pending.expect == Expect::Continue {
        for cb in &check_continue_rooted {
            let addr = cb.get();
            if addr == 0 {
                continue;
            }
            unsafe {
                let raw = addr as *const RawClosureHeader;
                let closure = JsClosure::from_raw(raw);
                if !closure.is_null() {
                    let _ = closure.call2(
                        perry_ffi::JsThis::from_f64(server_this),
                        req_root.get(),
                        res_root.get(),
                    );
                }
                js_promise_run_microtasks_await_loop();
            }
        }
        deliver_heap_body(req_root.get(), connection.as_ref());
        pending.response = res_root.get();
        pending.request = req_root.get();
        finalize_or_park_request(&pending);
        if incoming_async_id != 0 {
            unsafe { crate::js_async_hooks_provider_end(incoming_async_id) };
        }
        return;
    }

    // The createServer handler is the first registered request listener.
    // As documented on `js_node_http_server_process_pending`, this does not
    // block on the handler's returned Promise: that would block the main
    // thread for each request. The handler is expected to call
    // `res.end(...)` itself; subsequent microtasks fire via the next
    // tick of the codegen-emitted main loop. The response remains parked until it is explicitly ended or its
    // transport is destroyed, even when that asynchronous work is long-lived.
    if handler_rooted.get() != 0 {
        unsafe {
            let raw = handler_rooted.get() as *const RawClosureHeader;
            let closure = JsClosure::from_raw(raw);
            if !closure.is_null() {
                // `createServer(handler)` registers `handler` as a
                // `'request'` listener — same `this` = server binding.
                let _ = closure.call2(
                    perry_ffi::JsThis::from_f64(server_this),
                    req_root.get(),
                    res_root.get(),
                );
            }
            if request_rooted.is_empty() {
                deliver_heap_body(req_root.get(), connection.as_ref());
            }
            js_promise_run_microtasks_await_loop();
        }
    }
    let last_listener = request_rooted.len();
    for (index, cb) in request_rooted.iter().enumerate() {
        let addr = cb.get();
        if addr == 0 {
            continue;
        }
        unsafe {
            let raw = addr as *const RawClosureHeader;
            let closure = JsClosure::from_raw(raw);
            if !closure.is_null() {
                let _ = closure.call2(
                    perry_ffi::JsThis::from_f64(server_this),
                    req_root.get(),
                    res_root.get(),
                );
            }
            if index + 1 == last_listener {
                deliver_heap_body(req_root.get(), connection.as_ref());
            }
            js_promise_run_microtasks_await_loop();
        }
    }
    deliver_heap_body(req_root.get(), connection.as_ref());

    // #4728 — if the handler already finished the response (the common
    // synchronous `res.end(...)` shape, or an async handler whose
    // microtasks all settled within this tick), finalize now. Otherwise
    // it launched async work — an outbound `fetch()`, a `setTimeout`, an
    // `await` chain — that will call `res.end()` on a later event-loop
    // tick. Synthesizing a default response and freeing the handles here
    // would race that work: the real response is dropped and the client
    // sees an empty (or no) reply. Park the request for the reaper, which
    // finalizes it once `res.end()` flushes the real response or the
    // peer/connection is explicitly destroyed.
    pending.response = res_root.get();
    pending.request = req_root.get();
    finalize_or_park_request(&pending);
    if incoming_async_id != 0 {
        unsafe { crate::js_async_hooks_provider_end(incoming_async_id) };
    }
}

/// Finish a fully supplied Bun Response (or its explicit error response).
/// Node handlers are parked separately until they actually call res.end().
pub(crate) fn synthesize_default_response_if_needed(response_handle: i64) {
    let roots = perry_ffi::TransientRootScope::enter();
    let response = roots.root_addr(response_handle);
    if let Some(sr) = crate::server::response::response_state_mut(response_handle)
        && !sr.writable_ended
    {
        sr.writable_ended = true;
        sr.headers_sent = true;
        sr.writable_finished = true;
        // P5 streaming: the head is on the wire; close the body framing.
        if sr.turnloop_streaming {
            let (conn, seq) = sr.turnloop.expect("streaming implies a turnloop target");
            let conn = conn.root(crate::server::response::response_socket(response_handle));
            let trailers = sr.snapshot_trailers();
            sr.needs_drain = false;
            let buffered = std::mem::take(&mut sr.chunked_buffer);
            sr.corked = 0;
            if !buffered.is_empty() {
                let _ = crate::server::turnloop_route::send_body(&conn, seq, &buffered);
            }
            crate::server::turnloop_route::finish_body(&conn, seq, &trailers);
            return;
        }
        let auto_content_length = sr.ensure_content_length();
        let body = std::mem::take(&mut sr.buffered_body);
        // `snapshot_headers` expands array-valued headers (e.g.
        // Set-Cookie) into one entry per element so they emit a separate
        // wire line each (#4826).
        let headers = sr.snapshot_headers();
        let shape = ResponseShape {
            status: sr.status_code,
            status_message: sr.status_message.clone(),
            headers,
            trailers: Vec::new(),
            body,
            auto_content_length,
            removed: sr.removed,
            should_keep_alive: None,
            first: FirstChunk::Other,
        };
        if let Some((conn, seq)) = sr.turnloop {
            let conn = conn.root(crate::server::response::response_socket(response_handle));
            crate::server::turnloop_route::send_response(&conn, seq, shape);
        }
        // The exchange is over: with `'close'` latched it leaves the
        // server's in-flight list now, not when its connection closes.
        // The program never sees this response, so nothing listens.
        crate::server::response_payload::mark_closed(response.get());
    }
}

fn _force_link_helpers(v: f64) -> Option<String> {
    jsvalue_to_owned_string(v)
}

#[cfg(test)]
#[path = "http_server/upgrade_tests.rs"]
mod upgrade_tests;
