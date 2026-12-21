//! Native bindings for Node's `http` / `https` modules.
//!
//! Provides the callback-style ClientRequest / IncomingMessage API
//! that npm packages like twitter-api-v2, rss-parser, web-push use.
//! Both `http` and `https` flow through the same wrapper; the transport is
//! `client_turnloop`, which runs TLS above the socket for `https:`.
//!
//! # Server-side surface (issue #577)
//!
//! The internal `server` module ships the server-side counterpart —
//! `http.createServer`, `https.createServer`, `http2.createSecureServer`.
//! Its `js_node_http_*` / `js_node_https_*` / `js_node_http2_*` symbols
//! are exported from `libperry_ext_http.a` alongside the client surface.
//!
//! # Architecture (mirrors perry-ext-cron + perry-stdlib's http.rs)
//!
//! - `js_http_request(opts, cb)` / `js_http_get(...)` synchronously
//!   register a `ClientRequestHandle` and return its handle id. For
//!   `.get()` the request is auto-`end()`'d, which hands the exchange to
//!   `client_turnloop` on the agent's event loop.
//! - As the response arrives (or fails), the loop's completion sink pushes
//!   `PendingHttpEvent`s onto `HTTP_PENDING_EVENTS` and calls
//!   `perry_ffi::notify_main_thread()` to wake the main loop.
//! - `js_http_process_pending()` runs on the main thread (called from
//!   codegen's event-loop tick); it drains the queue and invokes the
//!   user's `(response) => { ... }` / `error` / `data` / `end`
//!   callbacks via `JsClosure::call0` / `call1`.
//! - A mutable GC root scanner keeps every closure pointer stored in a
//!   `ClientRequestHandle` or `IncomingMessageHandle` live and rewrites
//!   moved pointers after copied-minor GC so a malloc-triggered sweep
//!   between scheduling and tick can't free them (issue #35 pattern).
#![feature(used_with_arg)]
#![deny(unsafe_op_in_unsafe_fn)]

mod agent;
pub use agent::*;

pub(crate) mod server;

// Client factory overload normalization (#3226 / #3227 / #3228) —
// extracted from this file to stay under the 2000-line lint cap.
mod client_overload;
use client_overload::{merge_url_and_options, method_for_overload, parse_client_args};

mod client_request_surface;

// Client-side TLS options (rejectUnauthorized / ca / checkServerIdentity)
// for `https.request` / `https.get` (#4906) — kept out of this file to
// stay under the 2000-line lint cap.
mod tls_client;

// `agent.createConnection` / `createSocket` exchanges over a JS-produced
// socket (#2154), the `Connection: Upgrade` predicate, and the raw response
// parser those socket paths share.
mod client_connect_override;
mod client_upgrade;

// `Expect: 100-continue` (#5080): arms the head-first exchange and hands the
// withheld body to it at `end()`.
mod continue_client;

// The client transport: every exchange runs here, on the agent's turnloop
// loop, with TLS above the socket for `https:`. See the module header for
// the shapes it carries.
//
// `pub` rather than private for one reason: a transport that silently did
// nothing would be indistinguishable from a working one at the JS surface —
// the "gate runs but its subject never did" shape. The liveness counters and
// Transport counters are reachable so `tests/turnloop_client_exchange.rs` can
// assert the subject was live. No C-ABI symbol is added.
pub mod client_turnloop;

// Client-request event drain helpers (#4905) — extracted from this file
// to stay under the 2000-line lint cap.
mod client_abort;
// #10428: erased-receiver dispatch for client handles without the stdlib pump.
mod client_dispatch_ext;
mod client_events;
mod client_incoming_emitter;
mod client_incoming_read;
mod client_surface;

// Client OutgoingMessage write/end callback + backpressure + setTimeout
// surface (#4909) — extracted to stay under the 2000-line lint cap.
mod client_outgoing;

// Node-compatible argument/header/URL validation for the client factories
// (#4907) — throws `ERR_*`-coded errors on bad input.
mod validation;
use validation::{validate_client_options, validate_client_url_string};

// Classifies transport-layer client failures (connect refused, DNS lookup
// failure, …) into the Node `Error` shape (`.code`/`.syscall`/`.errno`).
mod transport_error;

mod response_headers;
use response_headers::build_response_headers_object;

// Client request-header normalization (object and raw-pair forms), extracted
// so this file stays below the workspace's 2000-line source ceiling.
mod request_headers;
use request_headers::headers_from_options;

mod client_payloads;
mod pending_dispatch;
mod root_scanner;
pub use pending_dispatch::js_http_process_pending;
use root_scanner::scan_http_roots;

use bytes::Bytes;
use perry_ffi::{
    alloc_string, gc_register_mutable_root_scanner_named, get_handle, get_handle_mut,
    iter_handles_of_mut, json_stringify, notify_main_thread, register_agent_event_pump,
    register_handle, with_handle_mut, ArrayHeader, Handle, JsClosure, JsString, JsValue,
    ObjectHeader, RawClosureHeader, StringHeader,
};
use std::collections::HashMap;
use std::sync::{Mutex, Once};

const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;
const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
const PTR_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

// ------------------------------------------------------------------
// Pending event queue + GC scanner
// ------------------------------------------------------------------

/// Events queued by the client transport for the main thread.
pub(crate) enum PendingHttpEvent {
    /// A ClientRequest acquired its public socket identity. Queued so callers
    /// can attach `req.on('socket', ...)` after `http.get()` returns.
    Socket { request_handle: Handle },
    /// An `options.signal` listener fired for a ClientRequest.
    SignalAbort { request_handle: Handle },
    Response {
        request_handle: Handle,
        status: u16,
        status_message: String,
        headers: Vec<(String, String)>,
        trailers: Vec<(String, String)>,
        body: Vec<u8>,
        http_version: (u8, u8),
    },
    /// Streaming delivery: the response head arrived — fire
    /// the `http.request` callback / `'response'` listeners now; body
    /// chunks follow as [`PendingHttpEvent::ResponseChunk`]s. This is what
    /// lets client code observe headers (and start timers / destroy the
    /// request) while the server is still writing.
    ResponseHead {
        request_handle: Handle,
        status: u16,
        status_message: String,
        headers: Vec<(String, String)>,
        http_version: (u8, u8),
    },
    /// One streamed body chunk following a `ResponseHead`, carried as a
    /// refcounted `Bytes`; the drain handler only ever borrows it as `&[u8]`.
    ResponseChunk {
        request_handle: Handle,
        chunk: Bytes,
    },
    /// The streamed body finished — `'end'` on the message, `'close'` on
    /// the request.
    ResponseEnd { request_handle: Handle },
    /// Deferred Readable-state evaluation for a client `IncomingMessage`
    /// (late `'readable'`/`'data'` listener, `resume()`, a `read()` that drained
    /// the buffer): Node emits these edges on a later tick.
    IncomingDrain {
        request_handle: Handle,
        incoming: Handle,
    },
    /// #10468 — a `101` fires `'upgrade'` instead of `'response'`.
    Upgrade {
        request_handle: Handle,
        status: u16,
        status_message: String,
        headers: Vec<(String, String)>,
        socket_handle: Handle,
        head: Vec<u8>,
    },
    Error {
        request_handle: Handle,
        error_message: String,
    },
    /// `checkServerIdentity` refused the peer before dispatch: `'error'` with
    /// the request's `refused_identity_bits`, then `'close'`.
    RefusedIdentity { request_handle: Handle },
    /// An `Error` carrying only Node's `.code` — `socket hang up` /
    /// `ECONNRESET`, a TLS verification failure, a parser refusal. Unlike
    /// [`PendingHttpEvent::TransportError`] it has no `.syscall`/`.errno`,
    /// which Node does not put on these.
    CodedError {
        request_handle: Handle,
        message: String,
        code: String,
    },
    /// A classified transport failure (connect refused, DNS lookup failure,
    /// connection reset, …). Unlike [`PendingHttpEvent::Error`] — which hands
    /// listeners a bare string — this carries the Node error shape so the
    /// drain builds a real coded `Error` with `.code`/`.syscall`/`.errno`,
    /// matching what Node passes to `request.on('error')`.
    TransportError {
        request_handle: Handle,
        message: String,
        code: String,
        syscall: String,
        errno: i64,
        /// The host and port a connect or lookup was attempting.
        peer: Option<(String, u16)>,
    },
    /// #4905 — the transport deadline from `req.setTimeout(ms)` /
    /// `options.timeout` fired. Drains to the request's `'timeout'`
    /// listeners when any exist; falls back to the Error surface
    /// otherwise.
    Timeout { request_handle: Handle },
    /// The legacy `ClientRequest.abort()` edge. Node schedules `'abort'`
    /// after the caller returns instead of invoking listeners from inside
    /// `abort()`; `'close'` follows it in the same queued drain.
    Abort { request_handle: Handle },
    /// `req.destroy()` while its response was still streaming: the response
    /// is aborted (Node's `'aborted'`, the request's `'close'`, then the
    /// response's ECONNRESET `'error'` and `'close'`).
    ResponseDestroyed { request_handle: Handle },
    /// #4909 — the request body was handed to the transport at `end()`.
    /// Drains the queued `write(chunk, cb)` callbacks, then `'finish'`,
    /// then the `end(..., cb)` callback — Node's flush ordering.
    Flushed { request_handle: Handle },
    /// #5080 — the server answered an `Expect: 100-continue` request with
    /// an interim `100 Continue`. Drains to the request's `'continue'`
    /// listeners; the canonical handler then sends the withheld body.
    Continue { request_handle: Handle },
    /// #5080 — arm the `Expect: 100-continue` head flush on the next event-loop
    /// tick (Node's nextTick), so post-construction `setHeader(...)` — including
    /// a late `Expect` — reaches the wire. No-op for non-continue/sent requests.
    DeferredArmContinue { request_handle: Handle },
}

/// #5779 follow-up — count of in-flight HTTP/HTTPS CLIENT requests, from
/// dispatch until the response fully streams or errors. Registering this
/// counter as a keepalive contributor lets the runtime gate and fast
/// wait-driver honor the request's true lifetime.
static CLIENT_REQUESTS_INFLIGHT: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<(u64, Handle)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashSet::new()));

/// Registered with the runtime's extension keepalive gate (#5779 follow-up):
/// returns nonzero while this agent has an HTTP client fetch outstanding.
#[unsafe(no_mangle)]
pub extern "C" fn js_ext_http_client_inflight() -> i32 {
    let owner = perry_ffi::agent_post::current_agent();
    let requests: Vec<Handle> = CLIENT_REQUESTS_INFLIGHT
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(agent, request)| (*agent == owner).then_some(*request))
        .collect();
    requests
        .into_iter()
        .filter(|request_handle| {
            let socket = with_handle_mut::<ClientRequestHandle, _, _>(*request_handle, |request| {
                request.socket_handle
            })
            .unwrap_or(0);
            socket == 0
                || perry_ext_net::native_transport::has_ref(f64::from_bits(
                    JsValue::from_object_ptr(socket as *mut u8).bits(),
                ))
        })
        .count()
        .min(i32::MAX as usize) as i32
}

/// Pure predicate behind [`node_env_proxy_enabled`]. Node treats its
/// `NODE_*` boolean env vars as enabled only when the value is exactly `"1"`.
/// Split out so the policy is unit-testable without mutating process env.
fn proxy_enabled_from_env_value(value: Option<&str>) -> bool {
    value == Some("1")
}

/// Whether Node's `--use-env-proxy` / `NODE_USE_ENV_PROXY=1` is active.
///
/// Node's built-in `fetch` and `node:http`/`node:https` ignore the standard
/// `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` env vars unless this is set; the
/// client transport (`client_turnloop::proxy`) mirrors that opt-in.
pub(crate) fn node_env_proxy_enabled() -> bool {
    proxy_enabled_from_env_value(std::env::var("NODE_USE_ENV_PROXY").ok().as_deref())
}

#[cfg(test)]
mod proxy_policy_tests {
    use super::proxy_enabled_from_env_value;

    #[test]
    fn env_proxy_enabled_only_for_exactly_one() {
        // Matches Node's NODE_USE_ENV_PROXY parsing: enabled iff "1".
        assert!(proxy_enabled_from_env_value(Some("1")));
        assert!(!proxy_enabled_from_env_value(None));
        assert!(!proxy_enabled_from_env_value(Some("0")));
        assert!(!proxy_enabled_from_env_value(Some("")));
        assert!(!proxy_enabled_from_env_value(Some("true")));
        assert!(!proxy_enabled_from_env_value(Some("2")));
    }
}

static HTTP_PENDING_EVENTS: std::sync::LazyLock<Mutex<Vec<(u64, PendingHttpEvent)>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));

static HTTP_GC_REGISTERED: Once = Once::new();

extern "C" fn client_pump() -> i32 {
    unsafe { js_http_process_pending() }
}

extern "C" fn client_has_active() -> i32 {
    i32::from(client_has_pending() || js_ext_http_client_inflight() != 0)
}

pub(crate) fn ensure_gc_scanner_registered() {
    gc_register_mutable_root_scanner_named("perry-ext-http-client", scan_http_roots);
    HTTP_GC_REGISTERED.call_once(|| {
        perry_ffi::agent_post::register_retire_hook(root_scanner::retire_client_roots);
        // Register both halves directly with perry-runtime. The stdlib bridge
        // intentionally does not name extension symbols: a client contributes
        // only after this crate is linked and one of its entry points runs.
        register_agent_event_pump(client_pump, client_has_active);
        unsafe extern "C" {
            fn js_register_http_agent_handle_probe(f: unsafe extern "C" fn(i64) -> bool);
        }
        unsafe extern "C" fn http_agent_probe(handle: i64) -> bool {
            agent::js_ext_http_agent_is_handle(handle) != 0
        }
        unsafe {
            js_register_http_agent_handle_probe(http_agent_probe);
        }
        client_dispatch_ext::ensure_registered();
    });
}

fn client_has_pending() -> bool {
    let owner = perry_ffi::agent_post::current_agent();
    HTTP_PENDING_EVENTS
        .lock()
        .map(|queue| queue.iter().any(|(agent, _)| *agent == owner))
        .unwrap_or(false)
}

pub(crate) fn push_event(ev: PendingHttpEvent) {
    // The issuing request owns the callback, including transport completions
    // produced on another thread. Idle expiry belongs to the socket payload
    // and creates no PendingHttpEvent.
    let owner =
        with_handle_mut::<ClientRequestHandle, _, _>(pending_request_handle(&ev), |request| {
            request.owner_agent
        });
    let Some(owner) = owner else { return };
    if let Ok(mut q) = HTTP_PENDING_EVENTS.lock() {
        q.push((owner, ev));
    }
    notify_main_thread();
}

fn map_to_js_object(map: &HashMap<String, String>) -> f64 {
    let mut out = f64::from_bits(TAG_UNDEFINED);
    let keys: Vec<&str> = map.keys().map(|s| s.as_str()).collect();
    let (packed, shape_id) = perry_ffi::build_object_shape(&keys);
    let count = keys.len() as u32;
    let obj: *mut ObjectHeader = unsafe {
        perry_ffi::js_object_alloc_with_shape(shape_id, count, packed.as_ptr(), packed.len() as u32)
    };
    if !obj.is_null() {
        for (i, key) in keys.iter().enumerate() {
            if let Some(val) = map.get(*key) {
                let s = alloc_string(val);
                let v = JsValue::from_string_ptr(s.as_raw());
                unsafe {
                    perry_ffi::js_object_set_field(obj, i as u32, v);
                }
            }
        }
        let v = JsValue::from_object_ptr(obj as *mut u8);
        out = f64::from_bits(v.bits());
    }
    out
}

// ------------------------------------------------------------------
// Handle types
// ------------------------------------------------------------------

pub struct ClientRequestHandle {
    /// The JS heap that owns this request and every callback it registers.
    owner_agent: u64,
    surface: client_request_surface::ClientRequestSurfaceState,
    async_id: u64,
    method: String,
    url: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
    response_callback: i64,
    response_raw_wrapper: i64,
    /// EventEmitter listeners in their exact registration order. Persistent
    /// and one-shot entries share a vector so mixed `on` / `once` calls retain
    /// Node's dispatch, introspection, and removal ordering.
    listeners: HashMap<String, Vec<ClientEventListener>>,
    timeout_ms: Option<u64>,
    ended: bool,
    /// `flushHeaders()` dispatched the exchange before `end()` was called;
    /// the eventual `end()` still owes the write/finish/end callback
    /// ordering exactly once.
    flushed_early: bool,
    /// #4909 — `write(chunk, cb)` callbacks queued until the body is
    /// flushed at `end()` (Node fires them once the chunk hits the
    /// transport; our buffered MVP flushes everything at `end()`).
    pending_write_callbacks: Vec<i64>,
    /// #4909 — the `end(..., cb)` callback; fires after the queued write
    /// callbacks and the `'finish'` listeners.
    end_callback: i64,
    /// #4909 — set once the response/error was delivered (or the request
    /// destroyed); suppresses late `'timeout'` timers and stale events.
    completed: bool,
    /// #4909 — `'timeout'` fires at most once per request, no matter how
    /// many timers (`options.timeout` + `setTimeout()` reschedules) land.
    timeout_fired: bool,
    /// #4909 — `'close'` fires at most once per request.
    close_emitted: bool,
    /// `options.agent` handle id when the caller supplied an Agent
    /// (#2154). `0` = the implicit global agent. When set, the transport
    /// keeps connections alive per the Agent's stored `keepAlive` /
    /// `maxFreeSockets` / `keepAliveMsecs` (`client_turnloop::pool`).
    agent_handle: Handle,
    /// The normalized Agent `getName(options)` key captured from the original
    /// options object. HTTPS TLS identity fields are lost if this is
    /// reconstructed from the URL at release time.
    agent_key: String,
    /// `options.createConnection` (#10469, only when `agent_handle == 0`).
    request_create_connection: i64,
    /// Agent pool bookkeeping. Exactly one of these is true after `end()`
    /// admits the request; terminal events clear `agent_active`, while a
    /// maxSockets waiter stays queued until the active request releases it.
    agent_active: bool,
    agent_queued: bool,
    /// Whether this request consumed an idle Agent slot.
    reused_socket: bool,
    /// Actual ordinary Socket assigned by request/Agent ownership.
    socket_handle: Handle,
    /// The existing driver capability for this exchange, copied before JS.
    /// Delayed app cleanup must not operate on a later use of the same cell.
    socket_snapshot: Option<perry_ffi::turnloop_net::HandleSnapshot>,
    abort_signal_bits: u64,
    abort_listener_bits: u64,
    /// A copy of the request's resolution options (`lookup`, `family`,
    /// `hints`, `autoSelectFamily*`), which a fresh dial passes to
    /// `Socket#connect`.
    connect_options_bits: u64,
    /// Client-side TLS options (#4906): `rejectUnauthorized` / `ca` /
    /// `checkServerIdentity`. Default = no customization (pooled client).
    tls: tls_client::TlsOptions,
    /// The value with which `checkServerIdentity` refused the peer before
    /// dispatch (NaN-boxed; 0 = not refused, since a refusal is truthy). It is
    /// queued from `end()` so callers still have time to attach an `error`
    /// listener, which gets the value itself.
    refused_identity_bits: u64,
    /// `refused_identity_bits` is what the callback threw: it is raised
    /// uncaught, as from Node's handshake callback, and no `'error'` follows.
    refused_identity_threw: bool,
    /// The IncomingMessage handle created when a streamed `ResponseHead`
    /// arrived; later `ResponseChunk` / `ResponseEnd` events route to it.
    /// `0` until the head is delivered (and always for the full-buffer
    /// delivery paths).
    incoming_handle: Handle,
    /// #5080 — the request carries `Expect: 100-continue`, so its head was
    /// flushed up front by the continue exchange and the body is withheld
    /// until the server's interim `100 Continue` arrives. `end()` hands the
    /// (now-known) body to that exchange instead of dispatching a fresh one.
    expects_continue: bool,
    /// #5080 — set while the continue exchange is waiting for the deferred
    /// body; the first `end()` clears it and hands the body over (once).
    continue_body_pending: bool,
    /// `options.agent === false` (#11452): the request asks the server to
    /// close, as Node's throwaway `keepAlive: false` agent does.
    agent_false: bool,
}

#[derive(Clone, Copy)]
struct ClientEventListener {
    callback: i64,
    raw_wrapper: i64,
    once: bool,
}

impl ClientEventListener {
    fn persistent(callback: i64) -> Self {
        Self {
            callback,
            raw_wrapper: callback,
            once: false,
        }
    }
}

// SAFETY: closure pointers point into program-global code/data and
// stay live for the program's lifetime; the GC scanner pins them.
unsafe impl Send for ClientRequestHandle {}
unsafe impl Sync for ClientRequestHandle {}

pub struct IncomingMessageHandle {
    pub owner_agent: u64,
    pub status_code: u16,
    pub status_message: String,
    /// Raw `(name, value)` header pairs in arrival order, multiplicity
    /// preserved. The combined `res.headers` view (Node's
    /// `matchKnownFields` rules: `set-cookie` → array, single-value
    /// fields keep-first, everything else joined with `, `) is built
    /// lazily in [`build_response_headers_object`] (#5079).
    pub headers: Vec<(String, String)>,
    pub trailers: HashMap<String, String>,
    pub body: Vec<u8>,
    pub listeners: HashMap<String, Vec<i64>>,
    pub encoding: Option<String>,
    /// Bytes retained when a streamed transport chunk ends inside a base64
    /// quantum or UTF-16 code unit.
    pub decoder_pending: Vec<u8>,
    /// `.pipe(dest)` destinations as NaN-boxed value bits. Node's
    /// `readable.pipe(writable)` forwards every body chunk to `dest.write()`
    /// and ends it with `dest.end()`; node-fetch reads the response body this
    /// way (`res.pipe(new PassThrough())`), so without it the destination
    /// stream never receives data and `response.text()` never settles.
    pub pipes: Vec<u64>,
    pub socket_handle: Handle,
    /// ClientRequest that produced this response (`res.req`). Server-side
    /// IncomingMessages live in a separate registry and never populate this.
    pub request_handle: Handle,
    /// `res.httpVersion*` (#10467); `(major, minor)`, default `(1, 1)`.
    pub http_version: (u8, u8),
    /// `res.complete` (#10467) — set once the body is fully received.
    pub complete: bool,
    /// Paused-mode Readable state (`read()`, `'readable'`, `pause()`).
    pub read: client_incoming_read::ReadState,
}

unsafe impl Send for IncomingMessageHandle {}
unsafe impl Sync for IncomingMessageHandle {}

// ------------------------------------------------------------------
// String / value helpers
// ------------------------------------------------------------------

unsafe fn read_str(ptr: *const StringHeader) -> Option<String> {
    unsafe {
        let h = JsString::from_raw(ptr as *mut StringHeader);
        perry_ffi::read_string(h).map(String::from)
    }
}

/// Pull a string out of a NaN-boxed JS value, accepting STRING_TAG,
/// POINTER_TAG (some heap strings come in tagged this way) and bare
/// raw pointers (legacy codegen path).
unsafe fn extract_string_value(val_f64: f64) -> Option<String> {
    unsafe {
        let bits = val_f64.to_bits();
        let upper = bits >> 48;
        if upper == 0x7FF9 {
            // Inline SSO string (#11519).
            return JsValue::from_bits(bits).to_owned_string();
        }
        let ptr: *const StringHeader = if upper == 0x7FFF || upper == 0x7FFD {
            (bits & PTR_MASK) as *const StringHeader
        } else if upper == 0 && bits >= 0x10000 {
            bits as *const StringHeader
        } else {
            return None;
        };
        if ptr.is_null() {
            return None;
        }
        read_str(ptr)
    }
}

fn is_string_value(val: f64) -> bool {
    let upper = val.to_bits() >> 48;
    upper == 0x7FFF || upper == 0x7FF9 // STRING_TAG or SHORT_STRING_TAG
}

/// Parse a NaN-boxed JS object via `json_stringify` → `serde_json::Value`.
/// Returns `None` on null pointer or stringify failure.
pub(crate) unsafe fn parse_options_object(val_f64: f64) -> Option<serde_json::Value> {
    let v = JsValue::from_bits(val_f64.to_bits());
    if v.is_undefined() || v.is_null() {
        return None;
    }
    let json = json_stringify(v)?;
    if json.is_empty() || json == "null" || json == "undefined" {
        return None;
    }
    serde_json::from_str(&json).ok()
}

/// Build a URL from a Node http.request options object.
/// Recognized keys: protocol, hostname, host, port, path.
fn url_from_options(opts: &serde_json::Value, default_protocol: &str) -> String {
    let protocol = opts
        .get("protocol")
        .and_then(|v| v.as_str())
        .map(|s| s.trim_end_matches(':').to_string())
        .unwrap_or_else(|| default_protocol.to_string());

    let raw_host = opts
        .get("hostname")
        .and_then(|v| v.as_str())
        .or_else(|| opts.get("host").and_then(|v| v.as_str()))
        .unwrap_or("localhost");
    // host may carry "hostname:port" — strip the port suffix.
    let hostname = raw_host.split(':').next().unwrap_or("localhost");

    let port = opts.get("port").and_then(|v| {
        v.as_str()
            .map(String::from)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
            .or_else(|| v.as_u64().map(|n| n.to_string()))
            .or_else(|| v.as_f64().map(|n| (n as u64).to_string()))
    });

    let path = opts
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("/")
        .to_string();

    match port {
        Some(p) if !p.is_empty() => format!("{}://{}:{}{}", protocol, hostname, p, path),
        _ => format!("{}://{}{}", protocol, hostname, path),
    }
}

fn timeout_from_options(opts: &serde_json::Value) -> Option<u64> {
    opts.get("timeout").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_i64().map(|n| n.max(0) as u64))
            .or_else(|| v.as_f64().map(|n| n.max(0.0) as u64))
    })
}

fn method_from_options(opts: &serde_json::Value) -> String {
    // Node defaults any falsy `options.method` (absent, `''`, `null`,
    // `undefined`) to `'GET'` — only a truthy string is used (#4970).
    opts.get("method")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_uppercase())
        .unwrap_or_else(|| "GET".to_string())
}

// ------------------------------------------------------------------
// Common request building blocks
// ------------------------------------------------------------------

fn make_request_handle(
    method: String,
    url: String,
    headers: HashMap<String, String>,
    timeout_ms: Option<u64>,
    callback: i64,
    agent_handle: Handle,
    agent_key: String,
    request_create_connection: i64,
) -> Handle {
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let create_connection = scope.root_addr(request_create_connection);

    let async_id = unsafe {
        js_async_hooks_provider_init(b"HTTPCLIENTREQUEST".as_ptr(), b"HTTPCLIENTREQUEST".len())
    };
    let handle = register_handle(ClientRequestHandle {
        surface: client_request_surface::ClientRequestSurfaceState::default(),
        owner_agent: perry_ffi::agent_post::current_agent(),
        async_id,
        method,
        url,
        headers,
        body: Vec::new(),
        response_callback: callback.get(),
        response_raw_wrapper: 0,
        listeners: HashMap::new(),
        timeout_ms,
        ended: false,
        flushed_early: false,
        pending_write_callbacks: Vec::new(),
        end_callback: 0,
        completed: false,
        timeout_fired: false,
        close_emitted: false,
        agent_handle,
        agent_key,
        request_create_connection: create_connection.get(),
        agent_active: false,
        agent_queued: false,
        reused_socket: false,
        socket_handle: 0,
        socket_snapshot: None,
        abort_signal_bits: 0,
        abort_listener_bits: 0,
        connect_options_bits: 0,
        tls: tls_client::TlsOptions::default(),
        refused_identity_bits: 0,
        refused_identity_threw: false,
        incoming_handle: 0,
        expects_continue: false,
        continue_body_pending: false,
        agent_false: false,
    });
    if callback.get() != 0 {
        let wrapper = client_request_surface::create_client_once_wrapper(
            handle,
            "response",
            callback.get(),
            true,
        );
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
            request.response_raw_wrapper = wrapper;
        });
    }
    // Node assigns an Agent socket slot (or queues the request) during
    // ClientRequest construction, before `end()` is called. This makes the
    // public `agent.sockets` / `agent.requests` maps immediately observable.
    if agent_handle != 0 {
        let key = with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
            request.agent_key.clone()
        })
        .unwrap_or_else(|| "localhost::".to_string());
        let admission = agent::admit_request(agent_handle, &key, handle);
        let active =
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| match admission {
                agent::PoolAdmission::Active { reused, socket } => {
                    request.agent_active = true;
                    request.reused_socket = reused;
                    request.socket_handle = socket;
                    true
                }
                agent::PoolAdmission::Queued => {
                    request.agent_queued = true;
                    false
                }
            });
        // Queued once the borrow has ended: `push_event` reads the request's
        // owner from this same registry entry.
        if active == Some(true) {
            push_event(PendingHttpEvent::Socket {
                request_handle: handle,
            });
        }
    } else {
        let socket = agent::allocate_agent_socket();
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
            request.socket_handle = socket;
        });
        push_event(PendingHttpEvent::Socket {
            request_handle: handle,
        });
    }
    // #4909 — `options.timeout` arms the inactivity timer as soon as the
    // socket exists in Node, not at `end()`; a request that is never
    // dispatched (or whose server never answers) still gets `'timeout'`.
    if let Some(ms) = timeout_ms {
        if ms > 0 {
            client_outgoing::arm_client_timeout(handle, ms);
        }
    }
    handle
}

unsafe extern "C" {
    fn js_async_hooks_provider_init(type_ptr: *const u8, type_len: usize) -> u64;
    fn js_async_hooks_provider_begin(type_ptr: *const u8, type_len: usize) -> u64;
    fn js_async_hooks_provider_end(async_id: u64);
    fn js_async_hooks_provider_enter(async_id: u64);
    fn js_async_hooks_provider_leave(async_id: u64);
    fn js_async_hooks_provider_destroy(async_id: u64);
    fn js_async_hooks_provider_run_catching_with_this(
        async_id: u64,
        this_value: f64,
        destroy_after: i32,
        callback: unsafe extern "C" fn(*mut std::ffi::c_void) -> f64,
        data: *mut std::ffi::c_void,
    ) -> f64;
}

fn pending_request_handle(event: &PendingHttpEvent) -> Handle {
    match event {
        PendingHttpEvent::Socket { request_handle }
        | PendingHttpEvent::SignalAbort { request_handle }
        | PendingHttpEvent::Upgrade { request_handle, .. }
        | PendingHttpEvent::Response { request_handle, .. }
        | PendingHttpEvent::ResponseHead { request_handle, .. }
        | PendingHttpEvent::ResponseChunk { request_handle, .. }
        | PendingHttpEvent::ResponseEnd { request_handle }
        | PendingHttpEvent::IncomingDrain { request_handle, .. }
        | PendingHttpEvent::Error { request_handle, .. }
        | PendingHttpEvent::CodedError { request_handle, .. }
        | PendingHttpEvent::RefusedIdentity { request_handle }
        | PendingHttpEvent::TransportError { request_handle, .. }
        | PendingHttpEvent::Timeout { request_handle }
        | PendingHttpEvent::Abort { request_handle }
        | PendingHttpEvent::ResponseDestroyed { request_handle }
        | PendingHttpEvent::Flushed { request_handle }
        | PendingHttpEvent::Continue { request_handle }
        | PendingHttpEvent::DeferredArmContinue { request_handle } => *request_handle,
    }
}

fn terminal_http_event(event: &PendingHttpEvent) -> bool {
    matches!(
        event,
        PendingHttpEvent::SignalAbort { .. }
            | PendingHttpEvent::Upgrade { .. }
            | PendingHttpEvent::Response { .. }
            | PendingHttpEvent::ResponseEnd { .. }
            | PendingHttpEvent::Error { .. }
            | PendingHttpEvent::CodedError { .. }
            | PendingHttpEvent::RefusedIdentity { .. }
            | PendingHttpEvent::TransportError { .. }
            | PendingHttpEvent::Abort { .. }
            | PendingHttpEvent::ResponseDestroyed { .. }
    )
}

/// Parse the client-side TLS options (#4906) off a request options value
/// and store them on the freshly-built request handle. A no-op for
/// string-URL requests / plain http (parse yields the default).
/// Record `options.agent === false` on the request (#11452).
unsafe fn note_connect_options(handle: Handle, opts_f64: f64) {
    if is_string_value(opts_f64) || !JsValue::from_bits(opts_f64.to_bits()).is_pointer() {
        return;
    }
    // Node copies the request options; a later change to the caller's object
    // must not reach this request's dial.
    let snapshot = perry_ext_net::native_transport::resolution_options(opts_f64);
    with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
        request.connect_options_bits = snapshot.to_bits();
    });
}

unsafe fn note_agent_false(handle: Handle, opts_f64: f64) {
    unsafe {
        if is_string_value(opts_f64) || !agent::agent_is_false(opts_f64) {
            return;
        }
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
            request.agent_false = true;
        });
    }
}

unsafe fn attach_tls_options(handle: Handle, opts_f64: f64) {
    unsafe {
        let mut tls = tls_client::parse_tls_options(opts_f64);
        let agent_handle =
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.agent_handle)
                .unwrap_or(0);
        if agent_handle != 0 {
            agent::merge_tls_defaults(agent_handle, &mut tls);
        }
        if tls.servername.is_none() {
            tls.servername = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                req.headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("host"))
                    .and_then(|(_, value)| tls_servername_from_host_header(value))
            })
            .flatten();
        }
        let snapshot = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            req.tls = tls.clone();
            (
                req.url.clone(),
                req.socket_handle,
                req.agent_handle,
                req.agent_key.clone(),
            )
        });
        let Some((url, socket, agent_handle, agent_key)) = snapshot else {
            return;
        };
        if !url.starts_with("https://") || socket == 0 {
            return;
        }
        let parsed_url = url::Url::parse(&url).ok();
        let fallback_servername = parsed_url
            .as_ref()
            .and_then(|url| url.host_str().map(String::from));
        let server_port = parsed_url
            .as_ref()
            .and_then(url::Url::port_or_known_default)
            .unwrap_or(443);
        let callback_host = tls
            .servername
            .as_deref()
            .or(fallback_servername.as_deref())
            .unwrap_or("");
        let (session_id, reused) =
            agent::tls_session_for_request(agent_handle, &agent_key, server_port);
        if !(tls.check_server_identity_from_agent && reused) {
            let verdict = tls_client::check_server_identity_refusal(&tls, callback_host);
            if let Some(Err(thrown)) = verdict {
                with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                    req.refused_identity_bits = thrown.to_bits();
                    req.refused_identity_threw = true;
                });
            } else if let Some(Ok(refusal)) = verdict {
                if tls.accept_invalid_certs() {
                    // `rejectUnauthorized: false`: the socket only records it.
                    let socket = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                        req.socket_handle
                    })
                    .unwrap_or(0);
                    perry_ext_net::record_identity_refusal(socket, refusal);
                } else {
                    with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                        req.refused_identity_bits = refusal.to_bits();
                    });
                }
            }
        }
        // The callback can move the socket's cell.
        let socket = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.socket_handle)
            .unwrap_or(0);
        let authorized = tls.reject_unauthorized != Some(false)
            && !perry_ffi::node_tls_client_environment().accepts_invalid_certificates();
        let servername = tls.servername.as_ref().or(fallback_servername.as_ref());
        let (servername_ptr, servername_len) = servername
            .map(|value| (value.as_ptr(), value.len()))
            .unwrap_or((std::ptr::null(), 0));
        let peer_certificate_cn = tls_client::internal_https_peer_certificate_cn_for_url(&url);
        let (peer_certificate_cn_ptr, peer_certificate_cn_len) = peer_certificate_cn
            .as_ref()
            .map(|value| (value.as_ptr(), value.len()))
            .unwrap_or((std::ptr::null(), 0));
        perry_ext_net::js_ext_net_set_tls_metadata(
            socket,
            i32::from(authorized),
            servername_ptr,
            servername_len,
            peer_certificate_cn_ptr,
            peer_certificate_cn_len,
            session_id,
            i32::from(reused),
        );
        if !reused {
            agent::emit_client_keylog(agent_handle, socket);
        }
    }
}

/// Node derives TLS SNI/hostname verification from an explicit Host header
/// when `servername` is absent. IP literals deliberately produce no SNI.
fn tls_servername_from_host_header(value: &str) -> Option<String> {
    let value = value.trim();
    let host = if let Some(rest) = value.strip_prefix('[') {
        rest.split_once(']').map(|(host, _)| host).unwrap_or(rest)
    } else if let Some((host, port)) = value.rsplit_once(':') {
        if port.parse::<u16>().is_ok() {
            host
        } else {
            value
        }
    } else {
        value
    };
    if host.is_empty() || host.parse::<std::net::IpAddr>().is_ok() {
        None
    } else {
        Some(host.to_string())
    }
}

/// #2154 — invoke a user `createSocket(req, options, cb)` override on the
/// request path (Node's `Agent.prototype.addRequest` semantics). Builds the
/// three arguments Node passes:
///
/// - `req`  — the ClientRequest, NaN-boxed the same way every http handle
///   value is (`POINTER_TAG | handle`), so an override that reads `req.method`
///   etc. dispatches through the http native table.
/// - `options` — the `{ host, port, path }` object (shared with the
///   `createConnection` path).
/// - `cb` — a native closure backed by [`http_create_socket_cb`]. When the
///   override calls `cb(err, socket)`, the continuation surfaces the error or
///   drives the HTTP/1.1 exchange over the delivered socket.
///
/// Must run on the main thread — it calls a JS closure, and arena-bound
/// JSValues are invalid off-thread.
unsafe fn invoke_create_socket(
    request_handle: Handle,
    agent_handle: Handle,
    host: &str,
    port: u16,
) {
    unsafe {
        let cs = agent::create_socket_override(agent_handle);
        if cs == 0 {
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let cs = scope.root_addr(cs);
        // The continuation declares 2 parameters (its info), so a 1-arg
        // `cb(err)` pads the socket slot with `undefined` instead of reading an
        // uninitialized register for the second parameter.
        let cb = perry_ffi::alloc_closure(&HTTP_CREATE_SOCKET_CB_INFO, 1);
        if cb.is_null() {
            return;
        }
        // Capture the ClientRequest as a handle word: the continuation re-reads its
        // method/url/headers/body to resume dispatch, and the word keeps naming the
        // request to the trace, so its id is not reissued while it may call back.
        let cb_val = scope.root_nanbox(f64::from_bits(
            POINTER_TAG | (cb as usize as u64 & PTR_MASK),
        ));
        let cb = (cb_val.get().to_bits() & PTR_MASK) as *mut perry_ffi::ClosureHeader;
        perry_ffi::set_closure_capture_f64(cb, 0, client_payloads::handle_capture(request_handle));
        let req_val = f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(request_handle as usize as *mut u8).bits(),
        );
        let options =
            scope.root_nanbox(agent::build_connect_options(Some(agent_handle), host, port));

        let closure = JsClosure::from_raw(cs.get() as *const RawClosureHeader);
        closure.call3(
            perry_ffi::JsThis::UNDEFINED,
            req_val,
            options.get(),
            cb_val.get(),
        );
    }
}

/// Continuation for a `createSocket` override's `cb(err, socket)` callback.
/// Capture slot 0 holds the ClientRequest handle id (as f64).
///
/// Mirrors the socket-id extraction in `agent::try_create_connection_socket`:
/// the override hands back a `net.Socket` (POINTER_TAG-boxed handle, or a bare
/// small handle on some codegen paths).
unsafe extern "C" fn http_create_socket_cb(
    closure: *const RawClosureHeader,
    _this: perry_ffi::JsThis,
    err: f64,
    socket: f64,
) -> f64 {
    unsafe {
        let request_handle = client_payloads::capture_handle_at(closure, 0);

        // Node calls `cb(err)` on failure, `cb(null, socket)` on success.
        let err_bits = err.to_bits();
        if err_bits != TAG_UNDEFINED && err_bits != TAG_NULL {
            // Use the value only when it's genuinely a string (STRING_TAG); an
            // `Error` object is a POINTER_TAG value that `extract_string_value`
            // would misread as a `StringHeader`. Surfacing a full Error object on
            // the request's `'error'` event would need object introspection Perry
            // doesn't expose to this crate yet — a generic message keeps the event
            // firing without a bogus read.
            let error_message = if err_bits >> 48 == 0x7FFF {
                extract_string_value(err).unwrap_or_else(|| "socket creation failed".to_string())
            } else {
                "socket creation failed".to_string()
            };
            push_event(PendingHttpEvent::Error {
                request_handle,
                error_message,
            });
            return f64::from_bits(TAG_UNDEFINED);
        }

        let bits = socket.to_bits();
        let upper = bits >> 48;
        let socket_id = if upper == 0x7FFD {
            (bits & PTR_MASK) as i64
        } else if upper == 0 && bits >= 0x10000 {
            bits as i64
        } else {
            0
        };
        if perry_ext_net::native_transport::socket_link(f64::from_bits(
            JsValue::from_object_ptr(socket_id as *mut u8).bits(),
        ))
        .is_err()
        {
            push_event(PendingHttpEvent::Error {
                request_handle,
                error_message: "agent.createSocket callback did not provide a socket".to_string(),
            });
            return f64::from_bits(TAG_UNDEFINED);
        }

        // The request fields were cloned (not cleared) by `request_end`, so they're
        // still readable on the handle — re-snapshot and drive the exchange.
        let snap = with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
            (
                req.method.clone(),
                req.url.clone(),
                req.headers.clone(),
                req.body.clone(),
                req.timeout_ms,
            )
        });
        if let Some((method, url, headers, body, timeout_ms)) = snap {
            // Attach raw mode on the main thread before the async task runs, to
            // close the same data race the `createConnection` path guards against.
            client_connect_override::dispatch_request_over_socket(
                request_handle,
                method,
                url,
                headers,
                body,
                timeout_ms,
                socket_id,
            );
        }
        f64::from_bits(TAG_UNDEFINED)
    }
}

// ------------------------------------------------------------------
// FFI: http.request / https.request / http.get / https.get
// ------------------------------------------------------------------

unsafe fn request_common(arg_f64: f64, callback: i64, default_protocol: &str) -> Handle {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let arg = scope.root_nanbox(arg_f64);
        let callback = scope.root_addr(callback);
        ensure_gc_scanner_registered();
        // Issue #769 — accept either a URL string or an options object. Mirrors
        // the dispatch in `get_common` so `http.request("http://…", cb)` works
        // the same as `http.request({ host, port, path }, cb)`.
        let (method, url, headers, timeout, agent_handle) = if is_string_value(arg.get()) {
            let raw = extract_string_value(arg.get()).unwrap_or_default();
            validate_client_url_string(&raw); // #4907
            let url = if raw.starts_with("http://") || raw.starts_with("https://") {
                raw
            } else if !raw.is_empty() {
                format!("{}://{}", default_protocol, raw)
            } else {
                String::new()
            };
            ("GET".to_string(), url, HashMap::new(), None, 0)
        } else {
            let opts = parse_options_object(arg.get()).unwrap_or(serde_json::Value::Null);
            validate_client_options(&opts, default_protocol); // #4907
            let method = method_from_options(&opts);
            let url = url_from_options(&opts, default_protocol);
            let headers = headers_from_options(&opts);
            let timeout = timeout_from_options(&opts);
            // #2154: `options.agent` doesn't survive the JSON round-trip
            // (pointer-tagged values get dropped) — read the field straight
            // off the NaN-boxed object instead.
            let agent_handle = agent::agent_handle_from_options(arg.get()).unwrap_or(0);
            (method, url, headers, timeout, agent_handle)
        };
        let agent_handle = if default_protocol == "https" {
            agent::resolve_https_agent_handle(agent_handle)
        } else {
            agent_handle
        };
        let agent_key = agent::request_key_from_options(agent_handle, arg.get(), &url);
        let request_create_connection = agent::request_create_connection_from_options(arg.get()); // #10469
        let handle = make_request_handle(
            method,
            url,
            headers,
            timeout,
            callback.get(),
            agent_handle,
            agent_key,
            request_create_connection,
        );
        client_abort::attach_request_signal(handle, arg.get());
        note_connect_options(handle, arg.get());
        note_agent_false(handle, arg.get()); // #11452
        attach_tls_options(handle, arg.get()); // #4906
        continue_client::defer_arm(handle); // #5080 (next-tick head flush)
        handle
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_request(opts_f64: f64, callback_i64: i64) -> Handle {
    unsafe { request_common(opts_f64, callback_i64, "http") }
}

/// `new http.ClientRequest(options)` (#4904). Perry's client model defers
/// the actual send to `.end()`, so constructing is exactly `http.request`
/// without a response callback. Node coerces a falsy `options.method` /
/// `options.path` to the `GET` / `/` defaults — `method_from_options`
/// handles the method side (#4970) and the empty path already reads back
/// as `/` through the surface.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_standalone_new(opts_f64: f64) -> Handle {
    unsafe { request_common(opts_f64, 0, "http") }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_request(opts_f64: f64, callback_i64: i64) -> Handle {
    unsafe { request_common(opts_f64, callback_i64, "https") }
}

unsafe fn get_common(arg_f64: f64, callback: i64, default_protocol: &str) -> Handle {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let arg = scope.root_nanbox(arg_f64);
        let callback = scope.root_addr(callback);
        ensure_gc_scanner_registered();
        let (url, headers, timeout, agent_handle) = if is_string_value(arg.get()) {
            let raw = extract_string_value(arg.get()).unwrap_or_default();
            validate_client_url_string(&raw); // #4907
            let url = if raw.starts_with("http://") || raw.starts_with("https://") {
                raw
            } else if !raw.is_empty() {
                format!("{}://{}", default_protocol, raw)
            } else {
                String::new()
            };
            (url, HashMap::new(), None, 0)
        } else {
            let opts = parse_options_object(arg.get()).unwrap_or(serde_json::Value::Null);
            validate_client_options(&opts, default_protocol); // #4907
            let url = url_from_options(&opts, default_protocol);
            let headers = headers_from_options(&opts);
            let timeout = timeout_from_options(&opts);
            let agent_handle = agent::agent_handle_from_options(arg.get()).unwrap_or(0);
            (url, headers, timeout, agent_handle)
        };

        let agent_handle = if default_protocol == "https" {
            agent::resolve_https_agent_handle(agent_handle)
        } else {
            agent_handle
        };
        let agent_key = agent::request_key_from_options(agent_handle, arg.get(), &url);
        let request_create_connection = agent::request_create_connection_from_options(arg.get()); // #10469
        let handle = make_request_handle(
            "GET".to_string(),
            url,
            headers,
            timeout,
            callback.get(),
            agent_handle,
            agent_key,
            request_create_connection,
        );
        client_abort::attach_request_signal(handle, arg.get());
        note_connect_options(handle, arg.get());
        note_agent_false(handle, arg.get()); // #11452
        attach_tls_options(handle, arg.get()); // #4906
                                               // GET auto-`end()`s, kicking off the request.
        js_http_client_request_end(handle, f64::from_bits(TAG_UNDEFINED));
        handle
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_get(arg_f64: f64, callback_i64: i64) -> Handle {
    unsafe { get_common(arg_f64, callback_i64, "http") }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_get(arg_f64: f64, callback_i64: i64) -> Handle {
    unsafe { get_common(arg_f64, callback_i64, "https") }
}

// ------------------------------------------------------------------
// FFI: overload-normalizing client factories (#3226 / #3227 / #3228)
//
// Codegen routes `http.request` / `http.get` / `https.request` /
// `https.get` to these `*_overload` entry points with a single
// `NA_VARARGS` argument — a JS array holding every user argument.
// `parse_client_args` resolves `(url, options, callback)` by value
// type so all overloads work: `(url[, cb])`, `(options[, cb])`, and
// `(url, options[, cb])`. The URL supplies protocol/host/port/path;
// options override method/headers/timeout/agent (and any explicitly
// set protocol/host/port/path).
// ------------------------------------------------------------------

unsafe fn request_overload(args_array: i64, default_protocol: &str, force_get: bool) -> Handle {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let args = scope.root_addr(args_array);
        ensure_gc_scanner_registered();
        let parsed = parse_client_args(args.get());
        let url_arg = scope.root_nanbox(parsed.url);
        let options = scope.root_nanbox(parsed.opts);
        let callback = scope.root_addr(parsed.callback);
        // #4907 — validate before building the request handle. A string URL
        // argument is validated as a WHATWG URL; the options bag is validated for
        // method / path / headers / protocol / option types.
        if is_string_value(url_arg.get()) {
            let raw = extract_string_value(url_arg.get()).unwrap_or_default();
            validate_client_url_string(&raw);
        }
        if let Some(opts) = parse_options_object(options.get()) {
            validate_client_options(&opts, default_protocol);
        }
        let method = method_for_overload(options.get());
        let (url, headers, timeout, agent_handle) =
            merge_url_and_options(url_arg.get(), options.get(), default_protocol);
        let agent_handle = if default_protocol == "https" {
            agent::resolve_https_agent_handle(agent_handle)
        } else {
            agent_handle
        };
        let agent_key = agent::request_key_from_options(agent_handle, options.get(), &url);
        let request_create_connection =
            agent::request_create_connection_from_options(options.get()); // #10469
        let handle = make_request_handle(
            method,
            url,
            headers,
            timeout,
            callback.get(),
            agent_handle,
            agent_key,
            request_create_connection,
        );
        client_abort::attach_request_signal(handle, options.get());
        note_connect_options(handle, options.get());
        attach_tls_options(handle, options.get()); // #4906 — TLS options ride on the options bag
        note_agent_false(handle, options.get()); // #11452
        if force_get {
            // `get()` auto-`end()`s, kicking off the request.
            js_http_client_request_end(handle, f64::from_bits(TAG_UNDEFINED));
        } else {
            continue_client::defer_arm(handle); // #5080 (next-tick head flush)
        }
        handle
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_request_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "http", false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_request_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "https", false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_get_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "http", true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_get_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "https", true) }
}

// http.Agent / https.Agent (#2129 / #2154) lives in `agent.rs`.

// ------------------------------------------------------------------
// FFI: ClientRequest accessors
// ------------------------------------------------------------------

/// `req.write(chunk)` — append data to the request body.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_write(handle: Handle, body_f64: f64) -> Handle {
    unsafe { client_request_write_impl(handle, body_f64) }
}

unsafe fn client_request_write_impl(handle: Handle, body_f64: f64) -> Handle {
    unsafe {
        // #4909 — a Buffer is not a StringHeader: route through the
        // buffer-aware chunk reader.
        if let Some(body) = client_outgoing::chunk_to_bytes(body_f64) {
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                req.body.extend_from_slice(&body);
            });
        }
        handle
    }
}

/// `req.end(body?)` — finalize and dispatch the request. Optional
/// trailing body chunk is appended before sending. Idempotent: a
/// second call after `ended=true` is a no-op.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_end(handle: Handle, body_f64: f64) -> Handle {
    unsafe { client_request_end_impl(handle, body_f64) }
}

pub(crate) unsafe fn client_request_end_impl(handle: Handle, body_f64: f64) -> Handle {
    unsafe {
        // An aborted/destroyed request never dispatches — Node's `abort()`
        // before `end()` means the server must not see the request and no
        // `'error'` fires (test-http-abort-before-end).
        if client_request_surface::request_destroyed(handle) {
            return handle;
        }
        if let Some(body) = client_outgoing::chunk_to_bytes(body_f64) {
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                req.body.extend_from_slice(&body);
            });
        }

        if refuse_identity_before_dispatch(handle) {
            return handle;
        }

        // #5080 — `end()` is a send boundary: arm the continue path now if it
        // carries `Expect: 100-continue` and the next-tick arm hasn't run yet.
        continue_client::arm_expect_continue(handle);

        // #5080 — an `Expect: 100-continue` request flushed its head up front;
        // this `end()` just hands the (now-known) body to the in-flight continue
        // exchange. The first call fires the flush ordering (write/finish/end
        // callbacks); a later one is an idempotent no-op.
        let (is_continue, handed_body) =
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                if !req.expects_continue {
                    return (false, None);
                }
                if std::mem::take(&mut req.continue_body_pending) {
                    req.ended = true;
                    (true, Some(std::mem::take(&mut req.body)))
                } else {
                    (true, None)
                }
            })
            .unwrap_or((false, None));
        if is_continue {
            if let Some(body) = handed_body {
                client_turnloop::continue_body(handle, body);
                push_event(PendingHttpEvent::Flushed {
                    request_handle: handle,
                });
            }
            return handle;
        }

        let snapshot = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            if req.ended {
                // Already dispatched by `flushHeaders()` — the exchange is in
                // flight, but this `end()` still owes its write/finish/end
                // callback ordering (once).
                if req.flushed_early {
                    req.flushed_early = false;
                    return Err(true);
                }
                return Err(false);
            }
            req.ended = true;
            Ok((
                req.method.clone(),
                req.url.clone(),
                req.headers.clone(),
                req.body.clone(),
                req.timeout_ms,
                req.agent_handle,
                req.tls.clone(),
            ))
        });

        let snapshot = match snapshot {
            Some(Ok(s)) => s,
            Some(Err(owes_flush)) => {
                if owes_flush {
                    push_event(PendingHttpEvent::Flushed {
                        request_handle: handle,
                    });
                }
                return handle;
            }
            None => return handle,
        };

        // #4909 — queue the flush notification before dispatching so the
        // write/end callbacks and `'finish'` drain ahead of any `'response'`.
        push_event(PendingHttpEvent::Flushed {
            request_handle: handle,
        });

        dispatch_request_snapshot(handle, snapshot);
        handle
    }
}

/// `req.flushHeaders()` — Node opens the connection and puts the request
/// head on the wire immediately. Our transport sends a complete request in
/// one shot, so for a request with no buffered body (and a method that
/// doesn't usually carry one) this dispatches the exchange now; a later
/// `end()` only drains the callback ordering. Requests that already
/// buffered body bytes (or use body-carrying methods) keep the
/// dispatch-at-`end()` behavior, since the head can't go out alone.
/// A request whose peer `checkServerIdentity` refused is not sent: its first
/// send boundary queues the refusal instead. False when there is none.
fn refuse_identity_before_dispatch(handle: Handle) -> bool {
    let refused = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
        let refused = !req.ended && req.refused_identity_bits != 0;
        req.ended |= refused;
        refused
    })
    .unwrap_or(false);
    if refused {
        push_event(PendingHttpEvent::Flushed {
            request_handle: handle,
        });
        push_event(PendingHttpEvent::RefusedIdentity {
            request_handle: handle,
        });
    }
    refused
}

pub(crate) unsafe fn client_request_flush_headers(handle: Handle) {
    unsafe {
        if client_request_surface::request_destroyed(handle) {
            return;
        }
        if refuse_identity_before_dispatch(handle) {
            return;
        }
        // #5080 — `flushHeaders()` is a send boundary; when it arms the continue
        // path, that exchange owns the head, so don't also dispatch a second one.
        continue_client::arm_expect_continue(handle);
        if with_handle_mut::<ClientRequestHandle, _, _>(handle, |r| r.expects_continue)
            .unwrap_or(false)
        {
            return;
        }
        let snapshot = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            if req.ended || !req.body.is_empty() {
                return None;
            }
            let method = req.method.to_ascii_uppercase();
            if !matches!(method.as_str(), "GET" | "HEAD" | "DELETE" | "OPTIONS") {
                return None;
            }
            req.ended = true;
            req.flushed_early = true;
            Some((
                req.method.clone(),
                req.url.clone(),
                req.headers.clone(),
                Vec::new(),
                req.timeout_ms,
                req.agent_handle,
                req.tls.clone(),
            ))
        })
        .flatten();
        if let Some(snapshot) = snapshot {
            dispatch_request_snapshot(handle, snapshot);
        }
    }
}

type RequestSnapshot = (
    String,
    String,
    HashMap<String, String>,
    Vec<u8>,
    Option<u64>,
    Handle,
    tls_client::TlsOptions,
);

/// The shared dispatch tail of `end()` / `flushHeaders()`: route through the
/// agent's `createConnection` / `createSocket` override when present, else
/// the turnloop transport.
unsafe fn dispatch_request_snapshot(handle: Handle, snapshot: RequestSnapshot) {
    unsafe {
        let (method, url, headers, body, timeout_ms, agent_handle, tls) = snapshot;

        if agent_handle != 0 {
            let (already_active, already_queued) =
                with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
                    (request.agent_active, request.agent_queued)
                })
                .unwrap_or((false, false));
            if already_queued {
                return;
            }
            if !already_active {
                let key = with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
                    request.agent_key.clone()
                })
                .unwrap_or_else(|| agent::request_key(&url));
                match agent::admit_request(agent_handle, &key, handle) {
                    agent::PoolAdmission::Active { reused, socket } => {
                        with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
                            request.agent_active = true;
                            request.agent_queued = false;
                            request.reused_socket = reused;
                            request.socket_handle = socket;
                        });
                        push_event(PendingHttpEvent::Socket {
                            request_handle: handle,
                        });
                    }
                    agent::PoolAdmission::Queued => {
                        with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
                            request.agent_queued = true;
                        });
                        return;
                    }
                }
            }
        }

        // #2154 — if the agent supplied a `createConnection` / `createSocket`
        // override, invoke it here on the main thread (JS closure calls must run
        // where the heap lives) and run the HTTP exchange over the socket it
        // produces. Falls through to the transport when there's no override or it
        // didn't yield a usable socket.
        if agent_handle != 0 {
            if let Some((host, port, _path)) = socket_connect_target(&url) {
                // Node's `Agent.prototype.addRequest` calls
                // `createSocket(req, options, cb)`; a user override is expected to
                // deliver the socket via `cb(err, socket)`. Prefer it over
                // `createConnection` — the cb continuation
                // (`http_create_socket_cb`) resumes the exchange — so we don't
                // fall through to the transport after dispatching it.
                if agent::create_socket_override(agent_handle) != 0 {
                    invoke_create_socket(handle, agent_handle, &host, port);
                    return;
                }
                if let Some(socket_id) =
                    agent::try_create_connection_socket(agent_handle, &host, port)
                {
                    // Attach raw mode now (main thread) so no inbound byte can be
                    // dispatched as a JS 'data' event before the task takes over.
                    client_connect_override::dispatch_request_over_socket(
                        handle, method, url, headers, body, timeout_ms, socket_id,
                    );
                    return;
                }
            }
        }

        // #10469 — request-level `createConnection` (no explicit Agent).
        if agent_handle == 0 {
            if let Some(socket_id) = client_connect_override::dispatch_for_handle(handle, &url) {
                client_connect_override::dispatch_request_over_socket(
                    handle, method, url, headers, body, timeout_ms, socket_id,
                );
                return;
            }
        }

        // #11452 — `agent: false` is Node's throwaway `keepAlive: false` agent:
        // the head says `Connection: close` (a caller's own `Connection` wins, as
        // in Node), so the server ends the connection with the response and the
        // transport never parks it. Added to the dispatched copy only:
        // `req.getHeader('connection')` stays `undefined`, as it is in Node.
        let mut headers = headers;
        let agent_false =
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| request.agent_false)
                .unwrap_or(false);
        if agent_false && !headers.keys().any(|k| k.eq_ignore_ascii_case("connection")) {
            headers.insert("Connection".to_string(), "close".to_string());
        }

        // The transport. It runs here, on the agent thread, so the submission
        // reaches the loop this thread owns (or is posted to the thread that owns
        // it); either way it delivers exactly one terminal event.
        client_turnloop::dispatch(client_turnloop::Request {
            request_handle: handle,
            method: &method,
            url: &url,
            headers,
            body,
            timeout_ms,
            agent_handle,
            tls: &tls,
            continue_mode: false,
        });
    }
}

/// Return a rooted receiver only while the request's original driver capability
/// still belongs to it. Completed callbacks may have reopened the same object.
pub(crate) fn current_request_socket(
    request: Handle,
) -> Option<perry_ext_net::native_transport::RootedSocket> {
    let (owner, incarnation) = get_handle::<ClientRequestHandle>(request)
        .map(|req| (req.socket_handle, req.socket_snapshot))?;
    if owner == 0 {
        return None;
    }
    let owner = f64::from_bits(JsValue::from_object_ptr(owner as *mut u8).bits());
    let socket = if let Some(incarnation) = incarnation {
        perry_ext_net::native_transport::RootedSocket::with_snapshot(owner, incarnation)
    } else {
        // An unstarted request must still refuse a subsequently opened cell.
        let socket = perry_ext_net::native_transport::RootedSocket::new(owner);
        if perry_ext_net::native_transport::snapshot(socket.value()).is_some() {
            return None;
        }
        socket
    };
    socket.is_current().then_some(socket)
}

/// Move a completed request out of its Agent's active pool and resume the
/// oldest per-origin waiter, skipping requests that were aborted while queued.
/// Successful responses may leave one observable idle slot when keepAlive is
/// enabled; error/abort/destroy paths always release without retaining it.
pub(crate) unsafe fn finish_agent_request(request_handle: Handle, keep_alive: bool) {
    unsafe {
        let Some((agent_handle, key, was_active, socket, incarnation)) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |request| {
                let active = request.agent_active;
                request.agent_active = false;
                (
                    request.agent_handle,
                    request.agent_key.clone(),
                    active,
                    request.socket_handle,
                    request.socket_snapshot,
                )
            })
        else {
            return;
        };
        if agent_handle == 0 || !was_active {
            return;
        }

        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_addr(socket);
        let owner = f64::from_bits(JsValue::from_object_ptr(socket.get() as *mut u8).bits());
        let current = incarnation.as_ref().map_or_else(
            || perry_ext_net::native_transport::snapshot(owner).is_none(),
            |snapshot| perry_ext_net::native_transport::matches(owner, snapshot),
        );
        #[cfg(test)]
        let current = current
            || std::env::var("PERRY_NET_A_CLIENT_SABOTAGE").as_deref() == Ok("cleanup_handle");
        let transport = if current {
            socket.get()
        } else {
            if let Some(agent) = get_handle_mut::<agent::AgentHandle>(agent_handle) {
                if let Some(owners) = agent.active_socket_handles.get_mut(&key) {
                    owners.retain(|candidate| *candidate != socket.get());
                }
            }
            0 // Only the old logical admission is owed; preserve the new driver.
        };
        resume_agent_waiters(
            agent_handle,
            &key,
            agent::release_request(agent_handle, &key, transport, keep_alive && current),
        );
    }
}

/// Both normal completion and upgrade release the same logical admission.
/// An unended waiter owns its slot until end(); an aborted waiter is skipped.
unsafe fn resume_agent_waiters(
    agent_handle: Handle,
    key: &str,
    mut next: Option<(Handle, bool, Handle)>,
) {
    unsafe {
        while let Some((next_handle, reused, next_socket)) = next {
            let admitted = with_handle_mut::<ClientRequestHandle, _, _>(next_handle, |request| {
                if request.completed {
                    request.agent_queued = false;
                    return None;
                }
                request.agent_active = true;
                request.agent_queued = false;
                request.reused_socket = reused;
                request.socket_handle = next_socket;
                request.socket_snapshot = None;
                Some(request.ended.then(|| {
                    (
                        request.method.clone(),
                        request.url.clone(),
                        request.headers.clone(),
                        request.body.clone(),
                        request.timeout_ms,
                        request.agent_handle,
                        request.tls.clone(),
                    )
                }))
            })
            .flatten();
            if let Some(snapshot) = admitted {
                push_event(PendingHttpEvent::Socket {
                    request_handle: next_handle,
                });
                if let Some(snapshot) = snapshot {
                    dispatch_request_snapshot(next_handle, snapshot);
                }
                return;
            }
            next = agent::release_request(agent_handle, key, next_socket, false);
        }
    }
}

/// An upgraded Socket leaves the HTTP Agent, while the request and upgrade
/// callback retain the actual ordinary Socket. It must never enter the idle
/// HTTP pool or be destroyed when the ClientRequest completes.
unsafe fn finish_upgraded_agent_request(request_handle: Handle) {
    unsafe {
        let Some((agent, key, socket)) = get_handle_mut::<ClientRequestHandle>(request_handle)
            .filter(|request| request.agent_active)
            .map(|request| {
                request.agent_active = false;
                (
                    request.agent_handle,
                    request.agent_key.clone(),
                    request.socket_handle,
                )
            })
        else {
            return;
        };
        if let Some(agent) = get_handle_mut::<agent::AgentHandle>(agent) {
            if let Some(sockets) = agent.active_socket_handles.get_mut(&key) {
                sockets.retain(|candidate| *candidate != socket);
            }
        }
        // The normal release path admits waiters with a fresh Socket. A null
        // transport argument releases only the logical slot, preserving upgrade.
        resume_agent_waiters(agent, &key, agent::release_request(agent, &key, 0, false));
    }
}

/// Parse a request URL into the `(host, port, path)` an
/// `agent.createConnection` override expects in its options object. Returns
/// `None` if the URL doesn't parse or has no host.
fn socket_connect_target(url: &str) -> Option<(String, u16, String)> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default().unwrap_or(80);
    let mut path = parsed.path().to_string();
    if path.is_empty() {
        path.push('/');
    }
    if let Some(q) = parsed.query() {
        path.push('?');
        path.push_str(q);
    }
    Some((host, port, path))
}

/// `req.on(event, cb)` / `res.on(event, cb)` — register an event
/// listener. Works on both ClientRequest and IncomingMessage handles
/// (we try ClientRequest first, then IncomingMessage).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_on(
    handle: Handle,
    event_ptr: *const StringHeader,
    callback: i64,
) -> Handle {
    unsafe { http_on_impl(handle, event_ptr, callback) }
}

/// `req.once(event, cb)` / client `res.once(event, cb)` — register a wrapper
/// that removes itself before invoking the original callback.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_once(
    handle: Handle,
    event_ptr: *const StringHeader,
    callback: i64,
) -> Handle {
    unsafe {
        ensure_gc_scanner_registered();
        let Some(event) = read_str(event_ptr) else {
            return handle;
        };
        if callback == 0 {
            return handle;
        }
        let roots = perry_ffi::TransientRootScope::enter();
        let callback = roots.root_addr(callback);
        let wrapper = client_request_surface::create_client_once_wrapper(
            handle,
            &event,
            callback.get(),
            false,
        );
        let mut matched = false;
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
            request
                .listeners
                .entry(event.clone())
                .or_default()
                .push(ClientEventListener {
                    callback: callback.get(),
                    raw_wrapper: wrapper,
                    once: true,
                });
            matched = true;
        });
        if !matched {
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |response| {
                response
                    .listeners
                    .entry(event.clone())
                    .or_default()
                    .push(wrapper);
                response.read.once_targets.push((wrapper, callback.get()));
            });
            client_incoming_read::on_listener_added(handle, &event);
        }
        handle
    }
}

unsafe fn http_on_impl(handle: Handle, event_ptr: *const StringHeader, callback: i64) -> Handle {
    unsafe {
        ensure_gc_scanner_registered();
        let event = match read_str(event_ptr) {
            Some(e) => e,
            None => return handle,
        };
        if callback == 0 {
            return handle;
        }

        let mut matched = false;
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            req.listeners
                .entry(event.clone())
                .or_default()
                .push(ClientEventListener::persistent(callback));
            matched = true;
        });
        if matched {
            return handle;
        }
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
            res.listeners
                .entry(event.clone())
                .or_default()
                .push(callback);
        });
        client_incoming_read::on_listener_added(handle, &event);
        handle
    }
}

/// `req.setHeader(name, value)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_set_header(
    handle: Handle,
    name_ptr: *const StringHeader,
    value_ptr: *const StringHeader,
) -> Handle {
    unsafe {
        let name = match read_str(name_ptr) {
            Some(n) => n,
            None => return handle,
        };
        let value = match read_str(value_ptr) {
            Some(v) => v,
            None => return handle,
        };
        client_request_surface::set_header(handle, &name, value);
        handle
    }
}

/// `req.setTimeout(ms)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_set_timeout(handle: Handle, ms: f64) -> Handle {
    unsafe { client_request_set_timeout_impl(handle, ms) }
}

pub(crate) unsafe fn client_request_set_timeout_impl(handle: Handle, ms: f64) -> Handle {
    unsafe {
        // Node's `socket.setTimeout` (which backs `ClientRequest.setTimeout`)
        // routes the delay through validateTimerDuration → enroll: an out-of-range
        // (> 2**31-1) delay is clamped to TIMEOUT_MAX and a `TimeoutOverflowWarning`
        // is emitted. Mirror that so `req.setTimeout(0xffffffff)` parity-matches
        // Node instead of silently storing the raw value. (#4910)
        const TIMEOUT_MAX: f64 = 2_147_483_647.0;
        let effective = if ms > TIMEOUT_MAX {
            client_outgoing::emit_socket_timeout_overflow_warning(ms);
            TIMEOUT_MAX
        } else {
            ms
        };
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            // Node: `setTimeout(0)` clears the inactivity timer.
            req.timeout_ms = if effective > 0.0 {
                Some(effective as u64)
            } else {
                None
            };
        });
        handle
    }
}

// ------------------------------------------------------------------
// Event-loop pump
// ------------------------------------------------------------------

/// Number of pending events the main loop should drain.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_has_pending() -> i32 {
    if client_has_pending() {
        unsafe {
            js_http_process_pending();
        }
    }
    i32::from(client_has_pending())
}

// ------------------------------------------------------------------
// Tests
// ------------------------------------------------------------------

#[cfg(test)]
mod tests;
// Test-only `perry_ffi_*` async-bridge shims so the lib test links without the
// host stdlib archive (mirrors perry-ext-net / the HTTP server module).
#[cfg(test)]
mod test_async_shims;
#[cfg(test)]
mod test_runtime;

// Suppress unused-import warnings for FFI-only types.
#[allow(dead_code)]
fn _force_link() -> Option<*mut ArrayHeader> {
    None
}

// Retain server exports through release LTO/staticlib emission.
mod force_link;

static HTTP_CREATE_SOCKET_CB_INFO: perry_ffi::JsFunctionInfo =
    perry_ffi::JsFunctionInfo::of(http_create_socket_cb as perry_ffi::JsBody2).with_declared(2);

#[cfg(test)]
mod static_record_layout_tests {
    #[test]
    fn static_layout_binding_records_keep_all_declared_properties() {
        crate::test_runtime::initialize();
        let roots = perry_ffi::TransientRootScope::enter();
        let record =
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F6_0::alloc_record() as i64);
        for slot in 0..1 {
            assert_eq!(
                unsafe {
                    perry_ffi::js_object_get_field(
                        record.get() as *const perry_ffi::ObjectHeader,
                        slot,
                    )
                }
                .bits(),
                perry_ffi::JsValue::UNDEFINED.bits()
            );
        }
        let record =
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F7_0::alloc_record() as i64);
        for slot in 0..5 {
            assert_eq!(
                unsafe {
                    perry_ffi::js_object_get_field(
                        record.get() as *const perry_ffi::ObjectHeader,
                        slot,
                    )
                }
                .bits(),
                perry_ffi::JsValue::UNDEFINED.bits()
            );
        }
        let record =
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F13_0::alloc_record() as i64);
        for slot in 0..1 {
            assert_eq!(
                unsafe {
                    perry_ffi::js_object_get_field(
                        record.get() as *const perry_ffi::ObjectHeader,
                        slot,
                    )
                }
                .bits(),
                perry_ffi::JsValue::UNDEFINED.bits()
            );
        }
        let record =
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F17_0::alloc_record() as i64);
        for slot in 0..7 {
            assert_eq!(
                unsafe {
                    perry_ffi::js_object_get_field(
                        record.get() as *const perry_ffi::ObjectHeader,
                        slot,
                    )
                }
                .bits(),
                perry_ffi::JsValue::UNDEFINED.bits()
            );
        }
    }
}
