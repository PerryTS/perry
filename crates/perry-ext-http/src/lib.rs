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
// The one `#[used(compiler)]` table (`force_link`) is gated on `not(test)`.
#![cfg_attr(not(test), feature(used_with_arg))]
#![deny(unsafe_op_in_unsafe_fn)]

mod agent;
pub use agent::*;

pub(crate) mod server;

// Client factory overload normalization (#3226 / #3227 / #3228) —
// extracted from this file to stay under the 2000-line lint cap.
mod client_overload;
use client_overload::parse_client_args;
use request_target::Target;

mod client_request_surface;

// Client-side TLS options (rejectUnauthorized / ca / checkServerIdentity)
// for `https.request` / `https.get` (#4906) — kept out of this file to
// stay under the 2000-line lint cap.
mod tls_client;

mod client_stream;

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

mod latin1;
mod response_headers;
use response_headers::build_response_headers_object;

// Client request-header normalization (object and raw-pair forms), extracted
// so this file stays below the workspace's 2000-line source ceiling.
mod request_agent;
mod request_headers;
mod request_target;
use server::response::header_values;

mod client_payloads;
mod pending_dispatch;
mod root_scanner;
mod socket_handover;
pub use pending_dispatch::js_http_process_pending;
use root_scanner::scan_http_roots;

use bytes::Bytes;
use perry_ffi::{
    ArrayHeader, Handle, JsClosure, JsString, JsValue, ObjectHeader, RawClosureHeader,
    StringHeader, alloc_string, gc_register_mutable_root_scanner_named, get_handle, get_handle_mut,
    iter_handles_of_mut, json_stringify, notify_main_thread, register_agent_event_pump,
    register_handle, with_handle_mut,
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
    ResponseEnd {
        request_handle: Handle,
        trailers: Vec<(String, String)>,
    },
    /// Deferred Readable-state evaluation for a client `IncomingMessage`
    /// (late `'readable'`/`'data'` listener, `resume()`, a `read()` that drained
    /// the buffer): Node emits these edges on a later tick.
    IncomingDrain {
        request_handle: Handle,
        incoming: Handle,
    },
    /// #10468 — a `101` fires `'upgrade'` instead of `'response'`, and any
    /// answer to a CONNECT `'connect'` (#17792).
    Upgrade {
        request_handle: Handle,
        status: u16,
        status_message: String,
        headers: Vec<(String, String)>,
        socket_handle: Handle,
        head: Vec<u8>,
        http_version: (u8, u8),
    },
    Error {
        request_handle: Handle,
        error_message: String,
    },
    /// The program failed the request: `'error'` with the request's
    /// `program_error_bits`, then `'close'`.
    ProgramError { request_handle: Handle },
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
    /// The socket of a request with a timeout was quiet for that long. It only
    /// emits `'timeout'`: the request goes on.
    Timeout { request_handle: Handle },
    /// The legacy `ClientRequest.abort()` edge. Node schedules `'abort'`
    /// after the caller returns instead of invoking listeners from inside
    /// `abort()`; `'close'` follows it in the same queued drain.
    Abort { request_handle: Handle },
    /// `req.destroy()` while its response was still streaming: the response
    /// is aborted (Node's `'aborted'`, the request's `'close'`, then the
    /// response's ECONNRESET `'error'` and `'close'`).
    ResponseDestroyed { request_handle: Handle },
    /// An interim answer: `'continue'` for a 100, and `'information'`.
    Informational {
        request_handle: Handle,
        status: u16,
        status_message: String,
        headers: Vec<(String, String)>,
        http_version: (u8, u8),
    },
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
    js_http_process_pending()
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
            fn js_register_http_client_handle_kind_probe(f: unsafe extern "C" fn(i64) -> u8);
        }
        // The kinds of perry-runtime's `HttpClientHandleKindProbeFn`.
        unsafe extern "C" fn kind_probe(handle: i64) -> u8 {
            if perry_ffi::get_handle::<agent::AgentHandle>(handle).is_some() {
                1 + u8::from(agent::is_https(handle))
            } else if perry_ffi::get_handle::<ClientRequestHandle>(handle).is_some() {
                3
            } else if perry_ffi::get_handle::<IncomingMessageHandle>(handle).is_some() {
                4
            } else {
                0
            }
        }
        unsafe {
            js_register_http_client_handle_kind_probe(kind_probe);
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
    headers: request_headers::Headers,
    /// What the program writes, on its way to the socket.
    out: client_stream::Outgoing,
    /// EventEmitter listeners in their exact registration order, the
    /// constructor's `'response'` callback among them. Persistent and one-shot
    /// entries share a vector so mixed `on` / `once` calls retain Node's
    /// dispatch, introspection, and removal ordering.
    listeners: HashMap<String, Vec<ClientEventListener>>,
    timeout_ms: Option<u64>,
    /// When the socket of a request with a timeout was busy last.
    active_at: Option<std::time::Instant>,
    ended: bool,
    /// #4909 — set once the response/error was delivered (or the request
    /// destroyed); suppresses late `'timeout'` timers and stale events.
    completed: bool,
    /// #4909 — `'timeout'` fires at most once per request, no matter how
    /// many timers (`options.timeout` + `setTimeout()` reschedules) land.
    timeout_fired: bool,
    /// #4909 — `'close'` fires at most once per request.
    close_emitted: bool,
    /// `options.agent` handle id when the caller supplied an Agent
    /// (#2154). `0` = `http.globalAgent`, an ordinary object, or no Agent.
    agent_handle: Handle,
    /// The Agent's `getName(options)` for the request, which also names its TLS
    /// session.
    agent_key: String,
    /// Who opens the connection (`agent::connect`).
    connection: agent::Connection,
    /// The Agent the request runs on; `req.agent` may have passed it on.
    pool_agent_bits: u64,
    /// The socket is an Agent's, which gets it back when the request is over.
    agent_active: bool,
    /// The `'socket'` event of a request on an Agent is still to come. What
    /// ends the request before then waits for it, as in Node.
    socket_due: bool,
    /// The transport delivered the whole response, whose `'end'` closes the
    /// Agent's socket when it serves no other request.
    answered: bool,
    /// The request's `'close'` comes with that of its Agent's socket, after an
    /// `'error'` with `program_error_bits`, if any.
    close_due: bool,
    /// `req.reusedSocket`: the socket served another request before.
    reused_socket: bool,
    /// Actual ordinary Socket assigned by request/Agent ownership.
    socket_handle: Handle,
    /// The existing driver capability for this exchange, copied before JS.
    /// Delayed app cleanup must not operate on a later use of the same cell.
    socket_snapshot: Option<perry_ffi::turnloop_net::HandleSnapshot>,
    abort_signal_bits: u64,
    abort_listener_bits: u64,
    /// The request was made with a `signal` that was not aborted yet. Node's
    /// abort support listens for `'error'` on such a request, so its error is
    /// never unhandled.
    has_signal: bool,
    /// A copy of the request's resolution options (`lookup`, `family`,
    /// `hints`, `autoSelectFamily*`), which a fresh dial passes to
    /// `Socket#connect`.
    connect_options_bits: u64,
    /// What an Agent's `createSocket` gets for a request that waits in its
    /// queue (NaN-boxed; 0 = never queued, or already asked for).
    queued_options_bits: u64,
    /// Whether they already have what `agent.options` says.
    queued_options_merged: bool,
    /// Client-side TLS options (#4906): `rejectUnauthorized` / `ca` /
    /// `checkServerIdentity`. Default = no customization (pooled client).
    tls: tls_client::TlsOptions,
    /// The value with which the program failed the request, for the `'error'`
    /// listeners: from `checkServerIdentity` or from the Agent's method
    /// (NaN-boxed; 0 = none).
    program_error_bits: u64,
    /// The IncomingMessage handle created when a streamed `ResponseHead`
    /// arrived; later `ResponseChunk` / `ResponseEnd` events route to it.
    /// `0` until the head is delivered (and always for the full-buffer
    /// delivery paths).
    incoming_handle: Handle,
    /// `options.agent === false` made an Agent that keeps no socket (#11452):
    /// the request asks the server to close.
    agent_false: bool,
    /// `req.agent` as a NaN-boxed value (`request_agent`).
    agent_bits: u64,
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
    /// With the names as they came.
    pub trailers: Vec<(String, String)>,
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

/// The text of a string value, `None` for any other.
fn extract_string_value(value: f64) -> Option<String> {
    JsValue::from_bits(value.to_bits()).to_owned_string()
}

/// The header of a string argument, null for a value of any other type.
fn string_header_arg(value: f64) -> *const StringHeader {
    if JsValue::from_bits(value.to_bits()).is_any_string() {
        perry_ffi::string_arg_ptr(value)
    } else {
        std::ptr::null()
    }
}

fn is_nullish(value: f64) -> bool {
    let value = JsValue::from_bits(value.to_bits());
    value.is_undefined() || value.is_null()
}

/// The URL of a request whose argument is a string, checked as Node checks it.
unsafe fn string_url(arg: f64) -> Option<String> {
    if !is_string_value(arg) {
        return None;
    }
    let raw = extract_string_value(arg).unwrap_or_default();
    validate_client_url_string(&raw); // #4907
    Some(raw)
}

/// The options that say where a request goes and how, checked; `null` for a
/// string or absent argument. Anything but a string, a number or a boolean
/// reads as an empty object.
unsafe fn options_of(arg: f64) -> serde_json::Value {
    use serde_json::Value;
    const READ: [&str; 11] = [
        "protocol",
        "hostname",
        "host",
        "port",
        "path",
        "method",
        "timeout",
        "maxHeaderSize",
        "insecureHTTPParser",
        "joinDuplicateHeaders",
        "auth",
    ];
    if is_string_value(arg) || is_nullish(arg) {
        return Value::Null;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let arg = scope.root_nanbox(arg);
    let mut opts = serde_json::Map::new();
    for name in READ {
        let option = request_agent::option(arg.get(), name);
        let value = JsValue::from_bits(option.to_bits());
        let value = if value.is_undefined() {
            continue;
        } else if name == "path" && !value.is_any_string() {
            // As in Node, `String(path)` of any but a falsy one.
            match server::response_payload::truthy(option) {
                true => Value::String(header_values::string(option)),
                false => continue,
            }
        } else if let Some(text) = value.to_owned_string() {
            Value::String(text)
        } else if value.is_number() {
            let number = value.to_number();
            match number as i64 as f64 == number {
                true => Value::from(number as i64),
                false => Value::from(number),
            }
        } else if value.is_bool() {
            Value::Bool(value.to_bool())
        } else if value.is_null() {
            Value::Null
        } else {
            Value::Object(Default::default())
        };
        opts.insert(name.to_string(), value);
    }
    let opts = Value::Object(opts);
    validate_client_options(&opts, |name| request_agent::option(arg.get(), name));
    opts
}

fn is_string_value(val: f64) -> bool {
    JsValue::from_bits(val.to_bits()).is_any_string()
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

impl ClientRequestHandle {
    /// A request without a connection, headers or listeners.
    fn new(method: String, url: String) -> Self {
        Self {
            surface: client_request_surface::ClientRequestSurfaceState::default(),
            owner_agent: perry_ffi::agent_post::current_agent(),
            async_id: 0,
            method,
            url,
            headers: request_headers::Headers::default(),
            out: client_stream::Outgoing::default(),
            listeners: HashMap::new(),
            timeout_ms: None,
            active_at: None,
            ended: false,
            completed: false,
            timeout_fired: false,
            close_emitted: false,
            agent_handle: 0,
            agent_key: String::new(),
            connection: agent::Connection::Waiting,
            pool_agent_bits: 0,
            agent_active: false,
            socket_due: false,
            answered: false,
            close_due: false,
            reused_socket: false,
            socket_handle: 0,
            socket_snapshot: None,
            abort_signal_bits: 0,
            abort_listener_bits: 0,
            has_signal: false,
            connect_options_bits: 0,
            queued_options_bits: 0,
            queued_options_merged: false,
            tls: tls_client::TlsOptions::default(),
            program_error_bits: 0,
            incoming_handle: 0,
            agent_false: false,
            agent_bits: 0,
        }
    }
}

/// Emit the destroy hook of the request's provider and forget its id. The id
/// is the address of the provider's state cell, which lives until this call:
/// kept longer, it could name the state of another resource made there.
pub(crate) fn destroy_request_provider(request: Handle, async_id: u64) {
    with_handle_mut::<ClientRequestHandle, _, _>(request, |request| request.async_id = 0);
    unsafe { js_async_hooks_provider_destroy(async_id) };
}

fn make_request_handle(
    method: String,
    url: String,
    given: &mut request_headers::Given,
    timeout_ms: Option<u64>,
    callback: i64,
    agent_handle: Handle,
    agent_key: String,
) -> Handle {
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);

    let async_id = unsafe {
        js_async_hooks_provider_init(b"HTTPCLIENTREQUEST".as_ptr(), b"HTTPCLIENTREQUEST".len())
    };
    let handle = register_handle(ClientRequestHandle {
        async_id,
        headers: given.headers(),
        timeout_ms,
        agent_handle,
        agent_key,
        ..ClientRequestHandle::new(method, url)
    });
    if callback.get() != 0 {
        let wrapper = client_request_surface::create_client_once_wrapper(
            handle,
            "response",
            callback.get(),
            false,
        );
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
            let listener = ClientEventListener {
                callback: callback.get(),
                raw_wrapper: wrapper,
                once: true,
            };
            request
                .listeners
                .insert("response".to_string(), vec![listener]);
        });
    }
    // #4909 — `options.timeout` arms the inactivity timer as soon as the
    // socket exists in Node, not at `end()`; a request that is never
    // dispatched (or whose server never answers) still gets `'timeout'`.
    if let Some(ms) = timeout_ms
        && ms > 0
    {
        client_outgoing::arm_client_timeout(handle, ms);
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
        | PendingHttpEvent::ResponseHead { request_handle, .. }
        | PendingHttpEvent::ResponseChunk { request_handle, .. }
        | PendingHttpEvent::ResponseEnd { request_handle, .. }
        | PendingHttpEvent::IncomingDrain { request_handle, .. }
        | PendingHttpEvent::Error { request_handle, .. }
        | PendingHttpEvent::CodedError { request_handle, .. }
        | PendingHttpEvent::ProgramError { request_handle }
        | PendingHttpEvent::TransportError { request_handle, .. }
        | PendingHttpEvent::Timeout { request_handle }
        | PendingHttpEvent::Abort { request_handle }
        | PendingHttpEvent::ResponseDestroyed { request_handle }
        | PendingHttpEvent::Informational { request_handle, .. } => *request_handle,
    }
}

fn terminal_http_event(event: &PendingHttpEvent) -> bool {
    matches!(
        event,
        PendingHttpEvent::SignalAbort { .. }
            | PendingHttpEvent::Upgrade { .. }
            | PendingHttpEvent::ResponseEnd { .. }
            | PendingHttpEvent::Error { .. }
            | PendingHttpEvent::CodedError { .. }
            | PendingHttpEvent::ProgramError { .. }
            | PendingHttpEvent::TransportError { .. }
            | PendingHttpEvent::Abort { .. }
            | PendingHttpEvent::ResponseDestroyed { .. }
    )
}

unsafe fn note_connect_options(handle: Handle, opts_f64: f64) {
    if is_string_value(opts_f64) || !JsValue::from_bits(opts_f64.to_bits()).is_pointer() {
        return;
    }
    // Node copies the request options; a later change to the caller's object
    // must not reach this request's dial.
    let Some(snapshot) = perry_ext_net::native_transport::resolution_options(opts_f64) else {
        return;
    };
    with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
        request.connect_options_bits = snapshot.to_bits();
    });
}

/// Parse the client-side TLS options (#4906) off a request options value
/// and store them on the freshly-built request handle. A no-op for
/// string-URL requests / plain http (parse yields the default). `own_host` is
/// the program's `Host` header.
unsafe fn attach_tls_options(handle: Handle, opts_f64: f64, agent: f64, own_host: Option<&str>) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(opts_f64);
        let agent = scope.root_nanbox(agent);
        let agent_handle =
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.agent_handle)
                .unwrap_or(0);
        let https = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            req.url.starts_with("https://")
        });
        let agent_ca = agent::has_ca(agent_handle);
        let context = match https {
            Some(true) => perry_ext_net::ClientContext::of_request(options.get(), agent_ca),
            _ => perry_ext_net::ClientContext::default(),
        };
        if https == Some(true) && agent_handle != 0 {
            agent::refresh_tls_defaults(agent.get(), agent_handle);
        }
        // Last: it holds the raw address of `checkServerIdentity`.
        let mut tls = tls_client::parse_tls_options(options.get());
        tls.context = context;
        if agent_handle != 0 {
            agent::merge_tls_defaults(agent_handle, &mut tls);
        }
        if tls.servername.is_none() {
            tls.servername = own_host.and_then(tls_servername_from_host_header);
        }
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.tls = tls);
    }
}

/// Show on `socket`, which the transport dials for `request`, what the TLS
/// connection will be.
pub(crate) fn note_tls_metadata(request: Handle, socket: &perry_ffi::TransientRootedNanbox) {
    unsafe {
        let Some((url, tls, agent_handle, agent_key)) = get_handle::<ClientRequestHandle>(request)
            .filter(|req| req.url.starts_with("https://"))
            .map(|req| {
                (
                    req.url.clone(),
                    req.tls.clone(),
                    req.agent_handle,
                    req.agent_key.clone(),
                )
            })
        else {
            return;
        };
        let parsed_url = url::Url::parse(&url).ok();
        let fallback_servername = parsed_url
            .as_ref()
            .and_then(|url| url.host_str().map(String::from));
        let server_port = parsed_url
            .as_ref()
            .and_then(url::Url::port_or_known_default)
            .unwrap_or(443);
        let reused = agent::tls_session_for_request(agent_handle, &agent_key, server_port);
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
            JsValue::from_bits(socket.get().to_bits()).as_pointer::<u8>() as Handle,
            servername_ptr,
            servername_len,
            peer_certificate_cn_ptr,
            peer_certificate_cn_len,
        );
        if !reused {
            agent::emit_client_keylog(request, socket);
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

// ------------------------------------------------------------------
// FFI: http.request / https.request / http.get / https.get
// ------------------------------------------------------------------

/// The one `ClientRequest` constructor behind every factory. `get` is
/// `http.get`, which ends the request.
unsafe fn open_request(
    url: f64,
    options: f64,
    callback: i64,
    refusal: Option<String>,
    module: &'static str,
    get: bool,
) -> Handle {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let url = scope.root_nanbox(url);
        let callback = scope.root_addr(callback);
        let options = scope.root_nanbox(agent::connect::own_options(options));
        ensure_gc_scanner_registered();
        let url_auth = request_headers::url_auth(url.get(), options.get());
        let url = string_url(url.get());
        let opts = options_of(options.get());
        let method = method_from_options(&opts);
        let mut given = request_headers::Given::read(&scope, options.get());
        let scheme = request_agent::default_scheme(module);
        let mut target = Target::new(url.as_deref(), &opts, scheme);
        if !header_values::header_value_bytes_valid(target.host.as_bytes()) {
            header_values::throw_invalid_char("header content", "Host");
        }
        let from_url = url.is_some();
        let settled = request_agent::settle(options.get(), &target, module, scheme);
        if let Some(refusal) = refusal {
            let kind = perry_ffi::ErrorKind::TypeError;
            perry_ffi::throw_with_code(&refusal, "ERR_INVALID_ARG_TYPE", kind);
        }
        let agent = scope.root_nanbox(settled.agent);
        let option = |name| request_agent::option(options.get(), name);
        let defaults = option("setDefaultHeaders").to_bits() != TAG_FALSE;
        let own_host = given.text("host");
        let mut host = settled.host;
        // As in Node, a CONNECT's Host is its `path`, whatever that names. From
        // a URL it has no leading slash.
        let path = opts.get("path").and_then(|path| path.as_str());
        if let (true, Some(path)) = (method == "CONNECT", path.filter(|path| !path.is_empty())) {
            host = path.to_string();
        } else if method == "CONNECT" && from_url {
            let path = target
                .path
                .strip_prefix('/')
                .filter(|path| !path.is_empty());
            host = path.unwrap_or("/").to_string();
            target.written = Some(host.clone());
        }
        let set_host = option("setHost");
        if match JsValue::from_bits(set_host.to_bits()).is_undefined() {
            true => defaults,
            false => server::response_payload::truthy(set_host),
        } {
            given.add(&scope, "Host", &host);
        }
        // The certificate answers for the authority of a CONNECT.
        let own_host = match method == "CONNECT" {
            true => given.text("host"),
            false => own_host,
        };
        let auth = match opts.get("auth") {
            Some(auth) => auth.as_str(),
            None => url_auth.as_deref(),
        };
        if let Some(auth) = auth.filter(|auth| !auth.is_empty()) {
            given.add(&scope, "Authorization", &request_headers::basic(auth));
        }
        let url = settled.url;
        let timeout = timeout_from_options(&opts).or_else(|| agent::connect::timeout(agent.get()));
        let agent_handle = request_agent::pool(agent.get(), &target.scheme);
        let parsed = url::Url::parse(&url).ok();
        let agent_key = agent::request_key(parsed.as_ref());
        let handle = make_request_handle(
            method,
            url,
            &mut given,
            timeout,
            callback.get(),
            agent_handle,
            agent_key,
        );
        client_abort::attach_request_signal(handle, options.get());
        request_agent::note(handle, agent.get(), settled.single);
        // Plain HTTP has no use for them, and reading them all is slow.
        if target.scheme == "https" {
            attach_tls_options(handle, options.get(), agent.get(), own_host.as_deref());
        }
        note_connect_options(handle, options.get());
        if let Some(req) = get_handle_mut::<ClientRequestHandle>(handle) {
            req.surface.written_target = target.written;
            req.surface.parser = client_request_surface::ParserOptions::new(&opts);
            // A raw array, or an `Expect`, fixes the head here.
            let expects = req.headers.get("expect");
            let fixed =
                given.raw.is_some() || expects.is_some_and(server::response_payload::truthy);
            req.out = client_stream::Outgoing::new(given.raw.take(), !defaults);
            if fixed {
                client_stream::render_head(handle, None);
            }
        }
        agent::connect::begin(
            handle,
            parsed.as_ref(),
            agent.get(),
            options.get(),
            from_url,
        );
        if let Some(req) = get_handle_mut::<ClientRequestHandle>(handle) {
            req.surface.parsed_url = parsed;
        }
        if get {
            js_http_client_request_end(handle, f64::from_bits(TAG_UNDEFINED));
        }
        handle
    }
}

/// Issue #769 — one argument that is a URL, as text or as a `URL`, or an
/// options object.
unsafe fn request_common(arg: f64, callback: i64, module: &'static str, get: bool) -> Handle {
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let arg = client_overload::href_or_self(arg);
    unsafe { open_request(arg, arg, callback.get(), None, module, get) }
}

/// `http.request(target, callback)` with a URL or an options object.
///
/// # Safety
/// `opts_f64` is the NaN-boxed bits of a live value of the calling agent, and
/// `callback_i64` is 0 or the address of a live closure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_request(opts_f64: f64, callback_i64: i64) -> Handle {
    unsafe { request_common(opts_f64, callback_i64, "http", false) }
}

/// `https.request(target, callback)` with a URL or an options object.
///
/// # Safety
/// `opts_f64` is the NaN-boxed bits of a live value of the calling agent, and
/// `callback_i64` is 0 or the address of a live closure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_request(opts_f64: f64, callback_i64: i64) -> Handle {
    unsafe { request_common(opts_f64, callback_i64, "https", false) }
}

/// `http.get(target, callback)` with a URL or an options object.
///
/// # Safety
/// `arg_f64` is the NaN-boxed bits of a live value of the calling agent, and
/// `callback_i64` is 0 or the address of a live closure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_get(arg_f64: f64, callback_i64: i64) -> Handle {
    unsafe { request_common(arg_f64, callback_i64, "http", true) }
}

/// `https.get(target, callback)` with a URL or an options object.
///
/// # Safety
/// `arg_f64` is the NaN-boxed bits of a live value of the calling agent, and
/// `callback_i64` is 0 or the address of a live closure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_get(arg_f64: f64, callback_i64: i64) -> Handle {
    unsafe { request_common(arg_f64, callback_i64, "https", true) }
}

// ------------------------------------------------------------------
// FFI: overload-normalizing client factories (#3226 / #3227 / #3228)
//
// Codegen routes `http.request` / `http.get` / `https.request` /
// `https.get` to these `*_overload` entry points with a single
// `NA_VARARGS` argument — a JS array holding every user argument.
// `parse_client_args` sorts them. The URL supplies protocol/host/port/path;
// options override method/headers/timeout/agent (and any explicitly
// set protocol/host/port/path).
// ------------------------------------------------------------------

unsafe fn request_overload(args_array: i64, module: &'static str, get: bool) -> Handle {
    unsafe {
        let parsed = parse_client_args(args_array);
        open_request(
            parsed.url,
            parsed.opts,
            parsed.callback,
            parsed.refusal,
            module,
            get,
        )
    }
}

/// `http.request(...args)`, with every argument in one array.
///
/// # Safety
/// `args_array` is the address of a live array of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_request_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "http", false) }
}

/// `https.request(...args)`, with every argument in one array.
///
/// # Safety
/// `args_array` is the address of a live array of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_request_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "https", false) }
}

/// `http.get(...args)`, with every argument in one array.
///
/// # Safety
/// `args_array` is the address of a live array of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_get_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "http", true) }
}

/// `https.get(...args)`, with every argument in one array.
///
/// # Safety
/// `args_array` is the address of a live array of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_get_overload(args_array: i64) -> Handle {
    unsafe { request_overload(args_array, "https", true) }
}

// http.Agent / https.Agent (#2129 / #2154) lives in `agent.rs`.

// ------------------------------------------------------------------
// FFI: ClientRequest accessors
// ------------------------------------------------------------------

/// `req.write(chunk)`.
///
/// # Safety
/// `body_f64` is the NaN-boxed bits of a live value of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_write(handle: Handle, body_f64: f64) -> Handle {
    client_stream::write(handle, body_f64, f64::from_bits(TAG_UNDEFINED), 0);
    handle
}

/// `req.end(body?)`.
///
/// # Safety
/// `body_f64` is the NaN-boxed bits of a live value of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_end(handle: Handle, body_f64: f64) -> Handle {
    client_stream::end(handle, body_f64, f64::from_bits(TAG_UNDEFINED), 0);
    handle
}

/// Dial for a request that got its socket. One that is over, or whose socket was
/// refused, never starts. Its bytes wait for [`client_stream::open`].
pub(crate) fn dispatch_request(handle: Handle) {
    let Some(req) = get_handle_mut::<ClientRequestHandle>(handle).filter(|req| {
        let has_socket = matches!(
            req.connection,
            agent::Connection::Native | agent::Connection::Ready
        );
        has_socket && !req.completed && !req.out.dialed
    }) else {
        return;
    };
    req.out.dialed = true;
    let (method, url, tls) = (req.method.clone(), req.url.clone(), req.tls.clone());
    client_turnloop::dispatch(client_turnloop::Request {
        request_handle: handle,
        method: &method,
        url: &url,
        timeout_ms: req.timeout_ms,
        agent_handle: req.agent_handle,
        tls: &tls,
    });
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

/// The request is over: its Agent gets the socket back, to `keep` for another
/// request or closed. Nothing is owed for a socket the program connected again.
/// Answers whether that socket closes now and its `'close'` is still to come.
pub(crate) unsafe fn finish_agent_request(request_handle: Handle, keep: bool) -> bool {
    let Some((socket, incarnation)) = get_handle_mut::<ClientRequestHandle>(request_handle)
        .filter(|request| request.agent_active)
        .map(|request| {
            request.agent_active = false;
            request.out.settle();
            (request.socket_handle, request.socket_snapshot)
        })
    else {
        return false;
    };
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_nanbox(f64::from_bits(
        JsValue::from_object_ptr(socket as *mut u8).bits(),
    ));
    // A socket without one may have connected since.
    let current = incarnation
        .as_ref()
        .is_none_or(|snapshot| perry_ext_net::native_transport::matches(socket.get(), snapshot));
    #[cfg(test)]
    let current =
        current || std::env::var("PERRY_NET_A_CLIENT_SABOTAGE").as_deref() == Ok("cleanup_handle");
    let mut closing = false;
    let result = unsafe {
        server::call_catching(|| {
            closing = agent::pool::release(socket.get(), current, keep);
            f64::from_bits(TAG_UNDEFINED)
        })
    };
    if let Some(error) = result.thrown {
        perry_ext_net::native_transport::uncaught(error);
    }
    closing
}

/// The request is over and so is its connection. As in Node, its `'close'`
/// comes with the socket's, after the Agent dropped the socket.
pub(crate) unsafe fn end_request(request_handle: Handle) {
    unsafe {
        if finish_agent_request(request_handle, false) {
            if let Some(request) = get_handle_mut::<ClientRequestHandle>(request_handle) {
                request.close_due = true;
            }
        } else {
            close_request(request_handle);
        }
    }
}

/// The `'error'` a request still has to emit, and its `'close'`.
pub(crate) unsafe fn close_request(request_handle: Handle) {
    unsafe {
        let error = get_handle_mut::<ClientRequestHandle>(request_handle).map_or(0, |request| {
            request.close_due = false;
            std::mem::take(&mut request.program_error_bits)
        });
        if error != 0 {
            client_events::fire_request_error_listeners(request_handle, f64::from_bits(error));
        }
        client_events::fire_request_close_once(request_handle);
    }
}

/// Whether the connection of a request that is over can serve another one.
pub(crate) fn keeps_socket(request_handle: Handle) -> bool {
    get_handle::<ClientRequestHandle>(request_handle).is_some_and(|request| {
        let socket = JsValue::from_object_ptr(request.socket_handle as *mut u8).bits();
        request.agent_active
            && (client_turnloop::idle(f64::from_bits(socket))
                || client_turnloop::waits_for(request_handle))
    })
}

/// The response ended. As in Node, a socket that serves another request is
/// free after the request's `'close'`, and one that does not closes first.
pub(crate) unsafe fn finish_exchange(request_handle: Handle) {
    unsafe {
        // The socket goes back once it has the whole request.
        let unsent = get_handle_mut::<ClientRequestHandle>(request_handle)
            .filter(|request| !request.out.sent());
        if let Some(request) = unsent.filter(|_| client_turnloop::waits_for(request_handle)) {
            request.out.release_due = true;
            return;
        }
        if keeps_socket(request_handle) {
            client_events::fire_request_close_once(request_handle);
            finish_agent_request(request_handle, true);
        } else {
            end_request(request_handle);
        }
    }
}

/// An upgraded Socket leaves the HTTP Agent, while the request and upgrade
/// callback retain the actual ordinary Socket. It must never enter the idle
/// HTTP pool or be destroyed when the ClientRequest completes.
unsafe fn detach_upgraded_socket(request_handle: Handle) {
    let Some(socket) = get_handle_mut::<ClientRequestHandle>(request_handle)
        .filter(|request| request.agent_active)
        .map(|request| {
            request.agent_active = false;
            request.socket_handle
        })
    else {
        return;
    };
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_nanbox(f64::from_bits(
        JsValue::from_object_ptr(socket as *mut u8).bits(),
    ));
    perry_ext_net::native_transport::emit(socket.get(), "agentRemove", &[]);
    agent::pool::set_message(socket.get(), f64::from_bits(JsValue::NULL.bits()));
}

/// Node's `validateFunction` for a listener that arrives as an address, zero
/// for a value that has none.
fn listener_address(callback: i64) -> i64 {
    let value = match callback {
        0 => JsValue::UNDEFINED,
        address => JsValue::from_object_ptr(address as *mut u8),
    };
    let value = f64::from_bits(value.bits());
    server::http2_server::server_stream::function_arg("listener", Some(value))
}

/// `req.on(event, cb)` / `res.on(event, cb)` — register an event
/// listener. Works on both ClientRequest and IncomingMessage handles
/// (we try ClientRequest first, then IncomingMessage).
///
/// # Safety
/// `event_ptr` is null or a live runtime string, and `callback` is 0 or the
/// address of a live closure.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_on(
    handle: Handle,
    event_ptr: *const StringHeader,
    callback: i64,
) -> Handle {
    unsafe { http_on_impl(handle, event_ptr, listener_address(callback)) }
}

/// `req.once(event, cb)` / client `res.once(event, cb)` — register a wrapper
/// that removes itself before invoking the original callback.
///
/// # Safety
/// `event_ptr` is null or a live runtime string, and `callback` is 0 or the
/// address of a live closure.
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
        let callback = listener_address(callback);
        let roots = perry_ffi::TransientRootScope::enter();
        let callback = roots.root_addr(callback);
        let wrapper = client_request_surface::create_client_once_wrapper(
            handle,
            &event,
            callback.get(),
            true,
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
        if matched {
            client_request_surface::note_listener(handle, &event);
        } else {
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

        let mut matched = false;
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            req.listeners
                .entry(event.clone())
                .or_default()
                .push(ClientEventListener::persistent(callback));
            matched = true;
        });
        if matched {
            client_request_surface::note_listener(handle, &event);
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

/// `req.setHeader(name, value)`; the value is the program's, as raw bits.
///
/// # Safety
/// `name_ptr` is null or a live runtime string, and `value_bits` are the
/// NaN-boxed bits of a live value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_set_header(
    handle: Handle,
    name_ptr: *const StringHeader,
    value_bits: i64,
) -> Handle {
    unsafe {
        let name = match read_str(name_ptr) {
            Some(n) => n,
            None => return handle,
        };
        client_request_surface::set_header(handle, &name, f64::from_bits(value_bits as u64));
        handle
    }
}

/// `req.setTimeout(ms)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_set_timeout(handle: Handle, ms: f64) -> Handle {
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
        js_http_process_pending();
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

// Retain server exports through release LTO/staticlib emission.
mod force_link;

#[cfg(test)]
mod static_record_layout_tests {
    #[test]
    fn static_layout_binding_records_keep_all_declared_properties() {
        crate::test_runtime::initialize();
        let roots = perry_ffi::TransientRootScope::enter();
        let record = roots.root_addr(perry_ffi::runtime_layouts::RECORD_F6_0.alloc_record() as i64);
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
        let record = roots.root_addr(perry_ffi::runtime_layouts::RECORD_F7_0.alloc_record() as i64);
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
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F13_0.alloc_record() as i64);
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
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F17_0.alloc_record() as i64);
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
