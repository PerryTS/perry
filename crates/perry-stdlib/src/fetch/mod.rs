//! HTTP Fetch module (node-fetch compatible)
//!
//! Native implementation of the 'node-fetch' npm package on the turnloop
//! client engine (`crate::turnloop_client`).
//! Provides fetch() function for making HTTP requests.

use perry_runtime::{js_string_from_bytes, JSValue, StringHeader};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;

use crate::common::async_bridge::queue_promise_resolution;

unsafe extern "C" {
    fn js_fetch_take_pending_redirect() -> i32;
}

/// `RequestInit.redirect`, as the fetch surface sees it.
/// `turnloop_bridge::engine_redirect` translates it for the transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FetchRedirectMode {
    Follow,
    Error,
    Manual,
}

// Web Fetch `Headers` FFI — split out to keep this file under the 2,000-line
// lint gate (#1649). The child module sees mod.rs's private items via its
// `use super::*`.
mod abort_bridge;
pub(crate) mod blob;
pub use abort_bridge::*;

// turnloop P6: the outbound transport. Every transport-bearing entry point
// below hands its request to it; a request it cannot build rejects (see the
// bridge's module note).
mod headers;
pub(crate) mod inspect;
mod request_handle;
mod scheme_fetch;
mod transport_error;
#[path = "turnloop_bridge.rs"]
mod turnloop_bridge;
pub use headers::*;

// Cached bound-method values for Fetch `Headers` handles — split out to keep
// this file under the 2,000-line lint gate. Same child-module/`use super::*`
// contract as `headers`.

// Untyped handle dispatch helpers (`dispatch_request_method`,
// `dispatch_response_property`, …) — split out to keep this file under the
// 2,000-line lint gate (#1698). Same child-module/`use super::*` contract as
// `headers`.
mod dispatch;
pub use dispatch::*;

mod body_metadata;
use body_metadata::form_data_for_each_with;
pub use body_metadata::*;

// Bridge used by perry-ext-http's Bun.serve adapter. The ext crate owns the
// listener, while this module owns the Fetch Request/Response registries; the
// small JSON ABI keeps those ownership boundaries intact.
mod bun_server_bridge;
pub use bun_server_bridge::*;

// GC root scanner for the heap values the Fetch registries hold (#8163):
// the two bound-method caches and `RequestRecord::signal`. Same
// child-module/`use super::*` contract as `headers`.
mod gc;
mod native_properties;
pub(crate) mod prototypes;
pub(crate) use native_properties::{native_property_bag, set_native_property_bag};
mod lifecycle;

// Web Fetch `Request` constructors (`js_request_new` /
// `js_request_new_from_init`) — split out to keep this file under the
// 2,000-line lint gate (#5458). Same child-module/`use super::*` contract as
// `headers`.
mod request_copy;
pub use request_copy::js_request_new_from_input;
mod request_ctor;
pub use request_ctor::*;

// Web Fetch `Response` constructor/accessors — split out to keep this file
// under the 2,000-line lint gate.
mod response_ctor;
use response_ctor::alloc_response;
pub use response_ctor::{js_response_clone, js_response_get_headers, js_response_new};

// Web Fetch constructor validation helpers (#2640 / #2643) — split out to
// keep this file under the 2,000-line lint gate.
mod validation;
use validation::{
    is_forbidden_method, is_null_body_status, is_redirect_status, is_valid_status_text,
    normalize_method, parse_redirect_location, redirect_status_from_value,
};

// Web Fetch handles must stay below the small-handle cutoff while avoiding
// the low native-id range exposed by `node:http` (#3973/#3974 via #4004). The
// band boundaries are owned by `perry_runtime::value::addr_class` (the
// runtime's magnitude checks classify against them).
pub(crate) const FETCH_HANDLE_ID_START: usize =
    perry_runtime::value::addr_class::FETCH_HANDLE_BAND_START;
pub(crate) const FETCH_HANDLE_ID_END: usize =
    perry_runtime::value::addr_class::FETCH_HANDLE_BAND_END;

// Response handle storage

static FETCH_RESPONSES: std::sync::LazyLock<Mutex<HashMap<usize, FetchResponse>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
/// One shared allocator for the whole Web Fetch handle family —
/// Response, Request, Headers, and Blob. Their registries stay separate
/// HashMaps, but a unified allocator guarantees an id belongs to exactly one
/// of them (no more "Request id 1 == Response id 1"). This is what lets the
/// runtime handle-dispatch arms (`dispatch_request_method` /
/// `dispatch_response_method` / …) distinguish handle types by
/// registry-membership alone for any-typed / computed-key calls, where the
/// static type was lost. The counter starts in a high subrange to avoid
/// colliding with perry-ffi handles exposed by `node:http`.
static FREE_FETCH_HANDLE_IDS: std::sync::LazyLock<Mutex<Vec<usize>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));
static NEXT_FETCH_HANDLE_ID: std::sync::LazyLock<Mutex<usize>> =
    std::sync::LazyLock::new(|| Mutex::new(FETCH_HANDLE_ID_START));
static STREAM_HANDLES: std::sync::LazyLock<Mutex<HashMap<usize, StreamState>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_STREAM_ID: std::sync::LazyLock<Mutex<usize>> =
    std::sync::LazyLock::new(|| Mutex::new(1));

/// Global proxy override installed through `js_fetch_set_global_proxy`, as
/// `(uri, token)`. (perry-ext-undici's `setGlobalDispatcher(new
/// ProxyAgent(...))` was the caller; npm `undici` now compiles from source and
/// its dispatcher does not reach Perry's global `fetch`.) `None` = direct connections. The turnloop engine
/// reads it per request (`turnloop_client::proxy_for`) and runs the
/// CONNECT tunnel itself.
static GLOBAL_PROXY_URI: std::sync::LazyLock<std::sync::RwLock<Option<(String, Option<String>)>>> =
    std::sync::LazyLock::new(|| std::sync::RwLock::new(None));

/// Normalize and validate an undici `ProxyAgent` URI and token, with the
/// acceptance rules the reqwest client this replaced applied at install time
/// (`reqwest::Proxy::all` + `HeaderValue::from_str`), so
/// `js_fetch_set_global_proxy`'s 0.0/1.0 answer is unchanged:
///
/// * a URI without a scheme (or without a host) is read as `http://<uri>`;
/// * the scheme must be `http` or `https`, and there must be a host;
/// * the token must be a valid header value (it is the literal
///   `Proxy-Authorization` value).
///
/// The normalized URI is what is stored, so a bare `host:port` reaches the
/// engine as the `http://` proxy it always meant. An `https://` proxy is
/// accepted here, as before, and refused per request by the engine — see
/// `turnloop_client::Declined::Proxy`.
fn normalize_proxy(uri: &str, token: Option<&str>) -> Result<String, String> {
    // reqwest's `IntoProxyScheme`: a parse that failed for want of a base, or
    // that produced no host (`localhost:8080` reads as scheme `localhost`), is
    // retried as `http://<uri>`; any other parse failure is final.
    let parsed = match url::Url::parse(uri) {
        Ok(parsed) if parsed.has_host() => parsed,
        Ok(_) | Err(url::ParseError::RelativeUrlWithoutBase) => {
            url::Url::parse(&format!("http://{uri}"))
                .map_err(|e| format!("Invalid proxy URI \"{uri}\": {e}"))?
        }
        Err(e) => return Err(format!("Invalid proxy URI \"{uri}\": {e}")),
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(format!("Invalid proxy URI \"{uri}\": unsupported proxy"));
    }
    if let Some(token) = token {
        http::HeaderValue::from_str(token).map_err(|e| format!("Invalid proxy token: {e}"))?;
    }
    Ok(parsed.to_string())
}

/// Install (or clear) the process-wide fetch proxy. Exported for native
/// bindings. A null `uri_ptr` clears the proxy
/// (an undici `Agent` dispatcher = direct connections). Returns 1.0 on
/// success, 0.0 when the proxy URI/token is invalid (the current proxy
/// state is left unchanged in that case).
///
/// # Safety
/// Both pointers must be null or Perry-runtime `StringHeader`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_set_global_proxy(
    uri_ptr: *const StringHeader,
    token_ptr: *const StringHeader,
) -> f64 {
    if uri_ptr.is_null() {
        if let Ok(mut uri) = GLOBAL_PROXY_URI.write() {
            *uri = None;
            return 1.0;
        }
        return 0.0;
    }
    let Some(uri) = string_from_header(uri_ptr).filter(|uri| !uri.is_empty()) else {
        return 0.0;
    };
    let token = string_from_header(token_ptr).filter(|t| !t.is_empty());
    match normalize_proxy(&uri, token.as_deref()) {
        Ok(uri) => {
            if let Ok(mut stored) = GLOBAL_PROXY_URI.write() {
                *stored = Some((uri, token));
                1.0
            } else {
                0.0
            }
        }
        Err(_) => 0.0,
    }
}

/// The installed dispatcher proxy as `(uri, token)`, for the turnloop engine.
pub(crate) fn global_dispatcher_proxy() -> Option<(String, Option<String>)> {
    GLOBAL_PROXY_URI.read().ok()?.clone()
}

/// Request headers `fetch` refuses outright, and the failure to reject with.
///
/// The Fetch standard's forbidden-header list is mostly *ignored* — a value is
/// dropped and the request goes out — but `Expect` is different in undici: it
/// throws, so `fetch()` rejects. Perry did neither thing consistently. On the
/// reqwest path the header went on the wire and the request SUCCEEDED, which is
/// a silent divergence from Node. On the turnloop path it reached
/// `Http1Connection::start`, which read `expect: 100-continue` on a non-empty
/// body as "park the upload until the server says 100" — `can_send_body()` went
/// false and the very next `send_body` failed `UND_ERR_INVALID_ARG "request
/// body is not writable"`, so the POST never left the process and the promise
/// rejected with a message naming the body rather than the header.
///
/// So the same program gave three different answers depending on transport, and
/// none of them was Node's. Deciding it before the request is built is what makes the
/// answer transport-independent.
///
/// It is the HTTP dispatcher that refuses it, so a `blob:` or `data:` fetch,
/// which never reaches one, carries the header without complaint.
fn forbidden_header_failure(headers: &[(String, String)]) -> Option<transport_error::FetchFailure> {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("expect"))
        .map(|_| transport_error::FetchFailure::forbidden_header("expect"))
}

fn alloc_fetch_handle_id() -> usize {
    let recycled = FREE_FETCH_HANDLE_IDS.lock().unwrap().pop();
    let id = match recycled {
        Some(id) => id,
        None => {
            let mut id_guard = NEXT_FETCH_HANDLE_ID.lock().unwrap();
            let id = *id_guard;
            if id >= FETCH_HANDLE_ID_END {
                panic!("Web Fetch handle id range exhausted");
            }
            *id_guard += 1;
            drop(id_guard);
            lifecycle::note_fresh_band_id(id);
            id
        }
    };
    lifecycle::register(id);
    if perry_runtime::hot_diag::receiver_repr_on() {
        perry_runtime::hot_diag::receiver_repr_note_constructed(
            perry_runtime::hot_diag::ReceiverReprFamily::Fetch,
        );
    }
    id
}

/// Serializes the unit tests that allocate or release Fetch handle ids
/// (#11417).
///
/// The registries and `FREE_FETCH_HANDLE_IDS` are process-global and the free
/// list is LIFO, so an id one test releases is handed straight to whichever
/// concurrent test allocates next. A test asserting "the full trace released
/// my id" (`!BLOB_REGISTRY.contains_key(&id)`) then sees ANOTHER test's
/// record under the same number and fails although reclamation worked. The
/// id band is shared by design; the tests take turns on it.
#[cfg(test)]
static HANDLE_BAND_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn handle_band_test_lock() -> std::sync::MutexGuard<'static, ()> {
    HANDLE_BAND_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests;

struct StreamState {
    status: u8, // 0=connecting, 1=streaming, 2=done, 3=error
    pending_lines: Vec<String>,
    partial: String,
    http_status: u16,
    error: String,
}

impl StreamState {
    /// The line splitter, shared by both transports so the poll surface cannot
    /// observe which one carried the stream. Bytes accumulate in `partial`
    /// until a `\n`; empty lines are dropped, which is what the poll contract
    /// has always done (an empty return from `js_fetch_stream_poll` means
    /// "nothing pending", so an empty line could not be represented).
    fn push_text(&mut self, text: &str) {
        self.partial.push_str(text);
        while let Some(pos) = self.partial.find('\n') {
            let line = self.partial[..pos].to_string();
            self.partial = self.partial[pos + 1..].to_string();
            if !line.is_empty() {
                self.pending_lines.push(line);
            }
        }
    }

    /// End of body: flush a trailing unterminated line and mark the stream
    /// complete.
    fn finish(&mut self) {
        if !self.partial.is_empty() {
            let rest = std::mem::take(&mut self.partial);
            self.pending_lines.push(rest);
        }
        self.status = 2;
    }
}

/// Run `f` against one live stream's state. A miss is a no-op: the JS side may
/// have called `js_fetch_stream_close` while bytes were still arriving.
fn with_stream(id: usize, f: impl FnOnce(&mut StreamState)) {
    if let Ok(mut guard) = STREAM_HANDLES.lock() {
        if let Some(state) = guard.get_mut(&id) {
            f(state);
        }
    }
}

struct FetchResponse {
    pub(super) props: u64,
    status: u16,
    status_text: String,
    headers: HeadersStore,
    body: Vec<u8>,
    body_present: bool,
    body_used: bool,
    type_name: String,
    url: String,
    redirected: bool,
    /// The `response.headers` Headers object (NaN-boxed bits, 0 = not yet
    /// read), born on the first read so repeat reads return the same object
    /// (`res.headers === res.headers`). Once born it is the authority for
    /// the list. A GC edge: visited by the Fetch scanner and, during a full
    /// mark, through the record's live id (`lifecycle::observe`).
    cached_headers: u64,
    /// Cached ReadableStream handle id for `response.body`, allocated on
    /// first read so repeat `.body` reads return the same stream (the spec
    /// requires a stable `ReadableStream`; getting a fresh unlocked stream
    /// each time would silently un-lock a reader). None for an empty body —
    /// `Response.body` is `ReadableStream | null` (#1650).
    /// The stream's value bits (traced by the fetch GC scanner).
    cached_body_stream: Option<u64>,
    /// Original ReadableStream body passed to `new Response(stream, init)`.
    /// Unlike buffered bodies, this must stay lazy: constructing a Response
    /// must not synchronously drain a producer whose chunks appear only after
    /// downstream pulls (TanStack Start / React SSR relies on that).
    /// The stream's value bits (traced by the fetch GC scanner).
    body_stream: Option<u64>,
    /// A `Bun.file(path)` body whose read failed: the path and OS error
    /// number, raised when the body is sent (`js_bun_http_response_body_error`).
    file_error: Option<BodyFileError>,
}

/// The path and OS error number of a `Bun.file` body that could not be read.
type BodyFileError = (String, i32);

/// Return the one `Headers` registry handle that backs `response.headers`.
///
/// Both typed property lowering (`js_response_get_headers`) and untyped handle
/// dispatch must come through this helper.  Allocating a fresh snapshot in the
/// typed path made repeated reads disagree and, more importantly, discarded
/// mutations made through an earlier view.  `NextResponse.cookies` mutates the
/// response through that Headers view, so losing the handle also lost its
/// `Set-Cookie` header when the response crossed a module boundary.
fn response_headers_handle(resp_id: usize) -> f64 {
    let (store, immutable) = {
        let responses = FETCH_RESPONSES.lock().unwrap();
        let Some(response) = responses.get(&resp_id) else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        if response.cached_headers != 0 {
            return f64::from_bits(response.cached_headers);
        }
        (response.headers.clone(), response.type_name == "error")
    };
    // Allocate with the registry unlocked (a collection locks it).
    let headers = headers::headers_object(store, immutable);
    if let Some(response) = FETCH_RESPONSES.lock().unwrap().get_mut(&resp_id) {
        response.cached_headers = headers.to_bits();
    }
    headers
}

/// Snapshot the observable Headers backing, including mutations made through
/// `response.headers`, for operations such as `Response.clone()`.
fn response_headers_snapshot(response: &FetchResponse) -> HeadersStore {
    (response.cached_headers != 0)
        .then(|| headers::headers_store_of(f64::from_bits(response.cached_headers)))
        .flatten()
        .unwrap_or_else(|| response.headers.clone())
}

/// Snapshot the observable Request headers, including mutations made through
/// the lazily born `request.headers` object.
fn request_headers_snapshot(request: &RequestRecord) -> HeadersStore {
    (request.cached_headers != 0)
        .then(|| headers::headers_store_of(f64::from_bits(request.cached_headers)))
        .flatten()
        .unwrap_or_else(|| request.headers.clone())
}

thread_local! {
    // A ReadableStream BodyInit's value bits (0 = none); visited by the fetch
    // GC scanner with the iterable below.
    static PENDING_FETCH_BODY_STREAM: Cell<u64> = const { Cell::new(0) };
    // An async-iterable BodyInit (NaN-boxed bits, 0 = none). The classifier
    // only stashes it: converting it runs the iterator's JS, so that happens
    // in `take_pending_fetch_body_stream`, whose callers must not hold
    // unrooted heap pointers across the call. Visited by the fetch GC scanner.
    static PENDING_FETCH_BODY_ITERABLE: Cell<u64> = const { Cell::new(0) };
    // Codegen coerces BodyInit to a StringHeader before js_response_new, so
    // preserve whether the original value was a string long enough for the
    // Response constructor to install Fetch's default Content-Type.
    static PENDING_FETCH_BODY_CONTENT_TYPE: Cell<Option<&'static str>> =
        const { Cell::new(None) };
    // A binary BodyInit (Buffer / typed array / ArrayBuffer / Blob /
    // IncomingMessage) copied to its raw bytes. Carried here, like a stream
    // body, instead of as a StringHeader: a body may be longer than the
    // maximum string length, which only `text()` / `json()` refuse. `Err` is a
    // `Bun.file` body whose read failed.
    static PENDING_FETCH_BODY_BYTES: std::cell::RefCell<Option<Result<Vec<u8>, BodyFileError>>> =
        const { std::cell::RefCell::new(None) };
}

pub(super) const BODY_CONTENT_TYPE_TEXT_PLAIN: &str = "text/plain;charset=UTF-8";

pub(super) fn set_pending_fetch_body_content_type(content_type: Option<&'static str>) {
    PENDING_FETCH_BODY_CONTENT_TYPE.with(|pending| pending.set(content_type));
}

pub(super) fn reset_pending_fetch_body_init() {
    PENDING_FETCH_BODY_STREAM.with(|pending| pending.set(0));
    PENDING_FETCH_BODY_ITERABLE.with(|pending| pending.set(0));
    PENDING_FETCH_BODY_CONTENT_TYPE.with(|pending| pending.set(None));
    PENDING_FETCH_BODY_BYTES.with(|pending| pending.replace(None));
}

pub(super) fn set_pending_fetch_body_file_error(error: BodyFileError) {
    PENDING_FETCH_BODY_BYTES.with(|pending| pending.replace(Some(Err(error))));
}

/// Consume a response whose `Bun.file` body could not be read and return the
/// error reading it raises (node's fs error for `open`, as Bun reports it), or
/// `None` for any other response, which is left untouched.
pub(super) fn take_response_file_error(id: usize) -> Option<f64> {
    let error = take_file_error(id, true)?;
    Some(file_error_value(error))
}

pub(super) fn take_file_error(id: usize, consume_body: bool) -> Option<BodyFileError> {
    let mut guard = FETCH_RESPONSES.lock().unwrap();
    let resp = guard.get_mut(&id)?;
    let error = resp.file_error.take()?;
    resp.body_used |= consume_body;
    Some(error)
}

/// Allocates, so no caller holds the registry's lock (the collector takes it).
pub(super) fn file_error_value((path, errno): BodyFileError) -> f64 {
    perry_runtime::bun_compat::bun_file_read_error(&path, errno)
}

pub(super) fn set_pending_fetch_body_bytes(bytes: Option<Vec<u8>>) {
    PENDING_FETCH_BODY_BYTES.with(|pending| pending.replace(bytes.map(Ok)));
}

/// The bytes of a binary body classified by `js_response_body_init_ptr`
/// (which then returned a null body pointer), if any: none of them for a file
/// that could not be read.
fn take_pending_fetch_body_bytes() -> Option<Vec<u8>> {
    take_pending_fetch_body().map(Result::unwrap_or_default)
}

fn take_pending_fetch_body() -> Option<Result<Vec<u8>, BodyFileError>> {
    PENDING_FETCH_BODY_BYTES.with(|pending| pending.replace(None))
}

fn set_pending_fetch_body_iterable(value: f64) {
    PENDING_FETCH_BODY_ITERABLE.with(|pending| pending.set(value.to_bits()));
}

fn visit_pending_fetch_body_iterable<V: gc::FetchRootVisitor>(visitor: &mut V) {
    PENDING_FETCH_BODY_STREAM.with(|pending| {
        let mut bits = pending.get();
        if bits != 0 {
            visitor.visit_nanbox_u64_slot(&mut bits);
            pending.set(bits);
        }
    });
    PENDING_FETCH_BODY_ITERABLE.with(|pending| {
        let mut bits = pending.get();
        if bits != 0 {
            visitor.visit_nanbox_u64_slot(&mut bits);
            pending.set(bits);
        }
    });
}

fn take_pending_fetch_body_content_type() -> Option<&'static str> {
    PENDING_FETCH_BODY_CONTENT_TYPE.with(|pending| pending.replace(None))
}

fn take_pending_fetch_body_stream() -> Option<crate::streams::RsRef> {
    let stream = PENDING_FETCH_BODY_STREAM.with(|pending| {
        let bits = pending.replace(0);
        let stream = crate::streams::RsRef::from_value(f64::from_bits(bits));
        (bits != 0 && crate::streams::is_readable_stream(stream)).then_some(stream)
    });
    let iterable = PENDING_FETCH_BODY_ITERABLE.with(|pending| pending.replace(0));
    stream.or_else(|| {
        (iterable != 0).then(|| unsafe {
            crate::streams::RsRef::from_value(crate::streams::js_readable_stream_from_iterable(
                f64::from_bits(iterable),
            ))
        })
    })
}

/// Drain a body stream, returning the error it ended with (if any) alongside
/// the bytes it produced before that.
fn drain_body_stream(stream: crate::streams::RsRef) -> (Vec<u8>, Option<f64>) {
    let bytes = crate::streams::drain_readable_into_bytes(stream);
    (bytes, crate::streams::readable_stream_error(stream))
}

/// Strict decode of a Web Fetch HANDLE_TAG value; numbers and heap addresses
/// are never registry ids.
#[inline]
pub(crate) fn handle_id(value: f64) -> usize {
    perry_runtime::value::js_nanbox_get_handle(value) as usize
}

#[inline]
pub(crate) fn handle_to_f64(id: usize) -> f64 {
    perry_runtime::value::js_nanbox_handle(id as i64)
}

pub(crate) use crate::common::string_from_header;

/// Diagnostic: return the number of FETCH_RESPONSES entries.
/// Useful for detecting response handle leaks in long-running services.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_response_count() -> i64 {
    FETCH_RESPONSES.lock().map(|g| g.len() as i64).unwrap_or(-1)
}

/// Build a NaN-boxed JSValue holding a real `Error` object for promise
/// rejection. A bare `*StringHeader` boxed with `POINTER_TAG` is not an error
/// object: the uncaught-exception printer would render it as
/// `[object Object]` instead of `Error: <message>` with a stack frame (#236).
unsafe fn fetch_error_bits<S: AsRef<str>>(msg: S) -> u64 {
    let s = msg.as_ref();
    let msg_str = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    let err = perry_runtime::error::js_error_new_with_message(msg_str);
    JSValue::pointer(err as *const u8).bits()
}

const BODY_ALREADY_USED_MESSAGE: &str = "Body is unusable: Body has already been read";

unsafe fn fetch_type_error_bits<S: AsRef<str>>(msg: S) -> u64 {
    fetch_type_error(msg).value().to_bits()
}

unsafe fn fetch_type_error<S: AsRef<str>>(msg: S) -> perry_runtime::error::CoreError {
    let s = msg.as_ref();
    let msg_str = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    let err = perry_runtime::error::CoreError::type_error(msg_str);
    err
}

unsafe fn reject_fetch_type_error(promise: *mut perry_runtime::Promise, msg: &str) {
    perry_runtime::js_promise_reject(promise, f64::from_bits(fetch_type_error_bits(msg)));
}

unsafe fn throw_fetch_type_error(msg: &str) -> ! {
    perry_runtime::exception::throw_core(fetch_type_error(msg))
}

unsafe fn throw_fetch_range_error(msg: &str) -> ! {
    let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let err = perry_runtime::error::CoreError::range_error(msg_str);
    perry_runtime::exception::throw_core(err)
}

fn tagged_bool(value: bool) -> f64 {
    f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE })
}

/// Perform a GET request
/// fetch(url) -> Promise<Response>
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_get(url_ptr: *const StringHeader) -> *mut perry_runtime::Promise {
    let promise = perry_runtime::js_promise_new_cross_thread();
    let promise_ptr = promise as usize;

    let url = match string_from_header(url_ptr) {
        Some(u) => u,
        None => {
            let err_msg = "Invalid URL";
            let err_bits = fetch_error_bits(err_msg);
            queue_promise_resolution(promise_ptr, false, err_bits);
            return promise;
        }
    };

    turnloop_bridge::dispatch(
        turnloop_bridge::FetchDispatch {
            url,
            method: "GET".to_string(),
            headers: Vec::new(),
            body: None,
            abort_key: None,
            redirect: FetchRedirectMode::Follow,
        },
        promise_ptr,
    );

    promise
}

/// Perform a GET request with Authorization header
/// Used when fetch(url, { headers: { Authorization: "Bearer ..." } }) is needed
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_get_with_auth(
    url_ptr: *const StringHeader,
    auth_header_ptr: *const StringHeader,
) -> *mut perry_runtime::Promise {
    let promise = perry_runtime::js_promise_new_cross_thread();
    let promise_ptr = promise as usize;

    let url = match string_from_header(url_ptr) {
        Some(u) => u,
        None => {
            let err_msg = "Invalid URL";
            let err_bits = fetch_error_bits(err_msg);
            queue_promise_resolution(promise_ptr, false, err_bits);
            return promise;
        }
    };

    let auth_header = string_from_header(auth_header_ptr).unwrap_or_default();

    turnloop_bridge::dispatch(
        turnloop_bridge::FetchDispatch {
            url,
            method: "GET".to_string(),
            headers: auth_header
                .is_empty()
                .then(Vec::new)
                .unwrap_or_else(|| vec![("authorization".to_string(), auth_header)]),
            body: None,
            abort_key: None,
            redirect: FetchRedirectMode::Follow,
        },
        promise_ptr,
    );

    promise
}

/// Perform a POST request with Authorization header and JSON body
/// fetchPostWithAuth(url, authHeader, body) -> Promise<Response>
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_post_with_auth(
    url_ptr: *const StringHeader,
    auth_header_ptr: *const StringHeader,
    body_ptr: *const StringHeader,
) -> *mut perry_runtime::Promise {
    let promise = perry_runtime::js_promise_new_cross_thread();
    let promise_ptr = promise as usize;

    let url = match string_from_header(url_ptr) {
        Some(u) => u,
        None => {
            let err_msg = "Invalid URL";
            let err_bits = fetch_error_bits(err_msg);
            queue_promise_resolution(promise_ptr, false, err_bits);
            return promise;
        }
    };

    let auth_header = string_from_header(auth_header_ptr).unwrap_or_default();
    let body = string_from_header(body_ptr).unwrap_or_default();

    let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
    if !auth_header.is_empty() {
        headers.push(("authorization".to_string(), auth_header));
    }
    turnloop_bridge::dispatch(
        turnloop_bridge::FetchDispatch {
            url,
            method: "POST".to_string(),
            headers,
            body: Some(body.into_bytes()),
            abort_key: None,
            redirect: FetchRedirectMode::Follow,
        },
        promise_ptr,
    );

    promise
}

/// Perform a POST request with body
/// fetch(url, { method: 'POST', body: '...' }) -> Promise<Response>
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_post(
    url_ptr: *const StringHeader,
    body_ptr: *const StringHeader,
    content_type_ptr: *const StringHeader,
) -> *mut perry_runtime::Promise {
    let promise = perry_runtime::js_promise_new_cross_thread();
    let promise_ptr = promise as usize;

    let url = match string_from_header(url_ptr) {
        Some(u) => u,
        None => {
            let err_msg = "Invalid URL";
            let err_bits = fetch_error_bits(err_msg);
            queue_promise_resolution(promise_ptr, false, err_bits);
            return promise;
        }
    };

    // Probe the buffer/typed-array registry before falling back to a string read
    // so a binary body (Buffer / Uint8Array / typed array / ArrayBuffer) is sent
    // byte-for-byte instead of being shifted left 12 bytes by the StringHeader
    // data offset (#5757).
    let form_data_body = body_metadata::serialize_form_data(body_ptr as usize);
    let form_data_content_type = form_data_body
        .as_ref()
        .map(|(_, content_type)| content_type.clone());
    let body = form_data_body
        .map(|(body, _)| body)
        .or_else(|| fetch_request_body_bytes(body_ptr))
        .unwrap_or_default();
    let content_type = string_from_header(content_type_ptr)
        .or(form_data_content_type)
        .unwrap_or_else(|| "application/json".to_string());

    turnloop_bridge::dispatch(
        turnloop_bridge::FetchDispatch {
            url,
            method: "POST".to_string(),
            headers: vec![("content-type".to_string(), content_type)],
            body: Some(body),
            abort_key: None,
            redirect: FetchRedirectMode::Follow,
        },
        promise_ptr,
    );

    promise
}

/// Perform a fetch request with full options. `url_ptr` is a URL string or a
/// `Request` handle; the request headers are the list of that `Request`, whose
/// constructor converted `init.headers`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_with_options(
    url_ptr: *const StringHeader,
    method_ptr: *const StringHeader,
    body_ptr: *const StringHeader,
) -> *mut perry_runtime::Promise {
    // Consume the pending `AbortSignal` (stashed by the fetch thunk / codegen)
    // on the main thread BEFORE allocating the promise, so a GC during the
    // allocation can't move the still-TLS-stashed signal before we read it.
    let abort_state = abort_bridge::take_pending_signal_watch();
    let pending_redirect = js_fetch_take_pending_redirect();

    let promise = perry_runtime::js_promise_new_cross_thread();
    let promise_ptr = promise as usize;

    // An already-aborted signal rejects the request up front; otherwise keep the
    // optional watch to race the request against.
    let abort_watch = match abort_bridge::watch_or_reject(abort_state, promise_ptr) {
        Some(watch) => watch,
        None => return promise,
    };

    // `fetch(Request)` form: callers (axios/gaxios / any WHATWG-fetch) build a
    // `Request` object and call `fetch(request, init)`; its handle id lands in
    // the `url_ptr` slot. Recover url/method/body/headers from the Request
    // registry so the request is dispatched (`init` members override).
    let url = string_from_header(url_ptr);
    let method = string_from_header(method_ptr);
    let form_data_body = body_metadata::serialize_form_data(body_ptr as usize);
    let form_data_content_type = form_data_body
        .as_ref()
        .map(|(_, content_type)| content_type.clone());
    let pending_bytes = take_pending_fetch_body_bytes();
    let body_bytes = form_data_body
        .map(|(body, _)| body)
        .or_else(|| fetch_request_body_bytes(body_ptr))
        .or(pending_bytes);
    // Last: may run an async-iterable body's JS (the strings above are owned).
    let body_bytes = take_pending_fetch_body_stream()
        .map(crate::streams::drain_readable_into_bytes)
        .or(body_bytes);
    let mut inputs = match request_handle::resolve_fetch_inputs(
        url,
        method,
        // Read the body as raw bytes (binary bodies probe the buffer/typed-array
        // registry first) so a Buffer/Uint8Array body isn't corrupted by a lossy
        // StringHeader read (#5757).
        body_bytes,
        url_ptr as usize,
        pending_redirect,
    ) {
        Ok(inputs) => inputs,
        Err(err_bits) => {
            queue_promise_resolution(promise_ptr, false, err_bits);
            return promise;
        }
    };
    if let Some(content_type) = form_data_content_type {
        inputs.default_header("content-type", &content_type);
    }

    // The watch's only job from here on is its key: the engine owns
    // cancellation, and `js_fetch_notify_signal_aborted` reaches it directly.
    let abort_key = abort_watch
        .as_ref()
        .map(abort_bridge::FetchAbortWatch::signal_ptr);
    turnloop_bridge::dispatch_inputs(inputs, abort_key, promise_ptr);

    promise
}

/// Get response status code
/// response.status -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_response_status(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let response_id = handle_id(handle);
    let guard = FETCH_RESPONSES.lock().unwrap();
    match guard.get(&response_id) {
        Some(resp) => resp.status as f64,
        None => 0.0,
    }
}

/// Get response status text
/// response.statusText -> string
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_response_status_text(handle: f64) -> *mut StringHeader {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let response_id = handle_id(handle);
    // Copy out and drop the guard before allocating (see `lifecycle`).
    let status_text = FETCH_RESPONSES
        .lock()
        .unwrap()
        .get(&response_id)
        .map(|resp| resp.status_text.clone());
    match status_text {
        Some(text) => js_string_from_bytes(text.as_ptr(), text.len() as u32),
        None => std::ptr::null_mut(),
    }
}

/// Check if response was successful (status 200-299)
/// response.ok -> boolean
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_response_ok(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let response_id = handle_id(handle);
    let guard = FETCH_RESPONSES.lock().unwrap();
    match guard.get(&response_id) {
        Some(resp) => {
            if resp.status >= 200 && resp.status < 300 {
                1.0
            } else {
                0.0
            }
        }
        None => 0.0,
    }
}

/// response.bodyUsed -> boolean
#[unsafe(no_mangle)]
pub extern "C" fn js_response_body_used(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    tagged_bool(response_body_is_used(handle_id(handle)))
}

fn consume_response_body(handle: f64) -> Result<Vec<u8>, &'static str> {
    let response_id = handle_id(handle);
    let stream_id = FETCH_RESPONSES
        .lock()
        .unwrap()
        .get(&response_id)
        .and_then(|r| r.body_stream)
        .map(crate::streams::RsRef::from_bits);
    let stream_unusable = stream_id.is_some_and(|id| {
        let (locked, disturbed) = crate::streams::readable_body_state(id);
        locked || disturbed
    });
    let (body, stream_id) = {
        let mut guard = FETCH_RESPONSES.lock().unwrap();
        let resp = guard
            .get_mut(&response_id)
            .ok_or("Invalid response handle")?;
        if !resp.body_present {
            return Ok(Vec::new());
        }
        if resp.body_used || stream_unusable {
            return Err(BODY_ALREADY_USED_MESSAGE);
        }
        resp.body_used = true;
        (
            std::mem::take(&mut resp.body),
            resp.body_stream.map(crate::streams::RsRef::from_bits),
        )
    };
    if let Some(stream_id) = stream_id {
        return Ok(crate::streams::drain_readable_into_bytes(stream_id));
    }
    Ok(body)
}

/// Get response body as text
/// response.text() -> Promise<string>
///
/// The body is already in-memory at the point of the call, so resolve
/// the promise synchronously via `js_promise_resolve` rather than
/// routing through the deferred `PENDING_RESOLUTIONS` queue. This
/// avoids a hang in the LLVM backend's await loop (which does not
/// drain the pump — see `crates/perry-codegen/src/expr.rs`
/// `Expr::Await` for the rationale).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_response_text(handle: f64) -> *mut perry_runtime::Promise {
    body_read::read(handle, body_read::Kind::Text)
}

/// Parse a Fetch body with the runtime's `JSON.parse` implementation. Besides
/// matching JavaScript number and error semantics, this preserves document
/// order for non-index object keys; `serde_json::Value` uses a sorted map in
/// this build and silently reordered them (#10392).
unsafe fn parse_json_body(body: &[u8]) -> Result<JSValue, f64> {
    let text_ptr = perry_runtime::buffer::utf8_string_or_too_long_error(body)?;
    perry_runtime::json::js_json_parse_result(text_ptr)
}

/// Get response body as JSON (parses and returns proper JS object)
/// response.json() -> Promise<object>
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_response_json(handle: f64) -> *mut perry_runtime::Promise {
    body_read::read(handle, body_read::Kind::Json)
}

// ========================================================================
// SSE Streaming Functions
// ========================================================================

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fetch_stream_start(
    url_ptr: *const StringHeader,
    method_ptr: *const StringHeader,
    body_ptr: *const StringHeader,
    headers_json_ptr: *const StringHeader,
) -> f64 {
    let url = string_from_header(url_ptr).unwrap_or_default();
    let method = string_from_header(method_ptr).unwrap_or_else(|| "POST".to_string());
    let body = string_from_header(body_ptr);
    let headers_json = string_from_header(headers_json_ptr).unwrap_or_else(|| "{}".to_string());
    let custom_headers: HashMap<String, String> =
        serde_json::from_str(&headers_json).unwrap_or_default();
    let mut id_guard = NEXT_STREAM_ID.lock().unwrap();
    let stream_id = *id_guard;
    *id_guard += 1;
    drop(id_guard);
    STREAM_HANDLES.lock().unwrap().insert(
        stream_id,
        StreamState {
            status: 0,
            pending_lines: Vec::new(),
            partial: String::new(),
            http_status: 0,
            error: String::new(),
        },
    );
    let sid = stream_id;
    // turnloop P6's streaming sink. Until this lane the engine's
    // `Sink::on_head` / `Sink::on_chunk` hooks existed and NOTHING called them
    // — an unexercised mode, which CLAUDE.md's GC-knob kill policy calls a
    // decision nobody has made. This is the caller.
    turnloop_bridge::dispatch_stream(
        sid,
        url,
        method,
        custom_headers.into_iter().collect(),
        body.map(String::into_bytes),
    );
    stream_id as f64
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_stream_poll(handle: f64) -> *mut StringHeader {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle as usize;
    let mut g = STREAM_HANDLES.lock().unwrap();
    if let Some(s) = g.get_mut(&id) {
        if !s.pending_lines.is_empty() {
            let line = s.pending_lines.remove(0);
            return js_string_from_bytes(line.as_ptr(), line.len() as u32);
        }
    }
    js_string_from_bytes("".as_ptr(), 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_stream_status(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle as usize;
    let g = STREAM_HANDLES.lock().unwrap();
    if let Some(s) = g.get(&id) {
        s.status as f64
    } else {
        3.0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_stream_close(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle as usize;
    let mut g = STREAM_HANDLES.lock().unwrap();
    if g.remove(&id).is_some() {
        1.0
    } else {
        0.0
    }
}

// ========================================================================
// Web Fetch API: Headers, Request, Response constructors and methods
// ========================================================================

pub(crate) const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

mod headers_store;
use headers_store::{HeadersPayload, HeadersStore};
#[derive(Clone)]
struct RequestRecord {
    pub(super) props: u64,
    url: String,
    method: String,
    /// Raw body bytes, stored verbatim so a binary (Buffer/Uint8Array) body
    /// survives byte-for-byte through `arrayBuffer()`/`text()` (#5483). `text()`
    /// / `json()` still decode lossily via `from_utf8_lossy`, matching Node.
    body: Option<Vec<u8>>,
    body_used: bool,
    headers: HeadersStore,
    destination: String,
    referrer: String,
    referrer_policy: String,
    mode: String,
    credentials: String,
    cache: String,
    redirect: String,
    integrity: String,
    keepalive: bool,
    duplex: String,
    signal: f64,
    /// The `request.headers` Headers object (NaN-boxed bits, 0 = not yet
    /// read), born on the first read so repeat reads return the same object
    /// (`req.headers === req.headers`). Mirrors
    /// `FetchResponse::cached_headers` (#1649).
    cached_headers: u64,
    /// The error the body's stream ended with; consuming the body rejects
    /// with it. A GC root, visited with `signal`.
    body_error: Option<f64>,
    /// `request.body` once the body was read: the stream that read it,
    /// closed, disturbed and still locked to its reader (Node's
    /// `fullyReadBody`), allocated on the first `.body` read after use so
    /// repeat reads return the same stream.
    read_body_stream_id: Option<crate::streams::RsRef>,
}

static REQUEST_REGISTRY: std::sync::LazyLock<Mutex<HashMap<usize, RequestRecord>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
pub(crate) static BLOB_REGISTRY: std::sync::LazyLock<Mutex<HashMap<usize, BlobData>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone)]
pub(crate) struct BlobData {
    pub(super) props: u64,
    pub(crate) body: Vec<u8>,
    pub(crate) content_type: String,
    // Issue #1211: when the handle was created via `new File(parts, name, opts)`
    // these mirror the spec File interface — Blobs leave both at None.
    pub(crate) file_name: Option<String>,
    pub(crate) last_modified_ms: Option<f64>,
}

impl BlobData {
    pub(crate) fn blob(body: Vec<u8>, content_type: String) -> Self {
        BlobData {
            props: 0,
            body,
            content_type,
            file_name: None,
            last_modified_ms: None,
        }
    }
}

pub(crate) fn alloc_blob(mut data: BlobData) -> usize {
    data.props = 0;
    let id = alloc_fetch_handle_id();
    BLOB_REGISTRY.lock().unwrap().insert(id, data);
    id
}

// ----------------- Headers FFI -----------------
// Moved to the `headers` sub-module (#1649 pushed fetch.rs past the 2,000-line
// lint gate; mirrors the earlier fetch_blob.rs extraction). Re-exported below.

// ----------------- Response FFI (constructor + extra methods) -----------------

/// response.arrayBuffer() — returns a real BufferHeader holding the body bytes,
/// NaN-boxed as POINTER_TAG so that `new Uint8Array(buf)` and `Buffer.from(buf)`
/// see the actual byte contents. `.byteLength` / `.length` access routes through
/// the BufferHeader property dispatch in `value.rs`. Resolved synchronously so
/// the LLVM backend's await loop (which doesn't pump deferred resolutions)
/// doesn't hang. See `js_fetch_response_text` for rationale.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_response_array_buffer(handle: f64) -> *mut perry_runtime::Promise {
    body_read::read(handle, body_read::Kind::ArrayBuffer)
}

/// response.blob() — registers a real Blob in BLOB_REGISTRY (cloning body
/// bytes + content-type) and resolves with the numeric blob handle as f64.
/// Resolved synchronously; see `js_fetch_response_text`.
///
/// Closes #234 (followup of #232 / #227): pre-fix this returned a
/// metadata-only stub `{size, type}` and silently dropped `resp.body`. The
/// codegen-side dispatch arm at `crates/perry-codegen/src/lower_call.rs`
/// (module=="blob") routes `.arrayBuffer()` / `.text()` / `.bytes()` /
/// `.slice()` / `.size` / `.type` to the FFIs below.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_response_blob(handle: f64) -> *mut perry_runtime::Promise {
    body_read::read(handle, body_read::Kind::Blob)
}

// ----------------- Blob FFI -----------------
//
// Blob handles flow as NaN-boxed POINTER_TAG f64 values (registry IDs into
// BLOB_REGISTRY), matching the migrated Response/Request/Headers handle ABI
// (Phase 1 of the handle-NaN-boxing unification). Constructors wrap return
// values via `handle_to_f64`; accessors unbox via `handle_id` (tolerant of
// the legacy raw-float form during the cross-subsystem transition).
// Codegen passes them through as DOUBLE arg kinds — no `fptosi` needed.
// See `lower_call.rs::module=="blob"` arm.

/// blob.size — body byte length as f64.
#[unsafe(no_mangle)]
pub extern "C" fn js_blob_size(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    BLOB_REGISTRY
        .lock()
        .unwrap()
        .get(&id)
        .map(|b| b.body.len() as f64)
        .unwrap_or(0.0)
}

/// blob.type — content_type as `*mut StringHeader` (codegen NaN-boxes with STRING_TAG).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_blob_type(handle: f64) -> *mut StringHeader {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    let ct = BLOB_REGISTRY
        .lock()
        .unwrap()
        .get(&id)
        .map(|b| b.content_type.clone())
        .unwrap_or_default();
    js_string_from_bytes(ct.as_ptr(), ct.len() as u32)
}

/// blob.arrayBuffer() — allocates a `BufferHeader` holding the body bytes,
/// resolves the promise with it NaN-boxed as POINTER_TAG. Mirrors
/// `js_response_array_buffer` (closes #227 path). `new Uint8Array(buf)` and
/// `Buffer.from(buf)` see the actual byte contents via the BufferHeader
/// property dispatch in `value.rs`. Resolved synchronously.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_blob_array_buffer(handle: f64) -> *mut perry_runtime::Promise {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let result = perry_runtime::async_hook_slots::run_provider_completion("BLOBREADER", || {
        perry_runtime::value::js_nanbox_pointer(blob_array_buffer_impl(
            handle,
            perry_runtime::buffer::bytes::Brand::ArrayBuffer,
        ) as i64)
    });
    perry_runtime::value::js_nanbox_get_pointer(result) as *mut perry_runtime::Promise
}

unsafe fn blob_array_buffer_impl(
    handle: f64,
    brand: perry_runtime::buffer::bytes::Brand,
) -> *mut perry_runtime::Promise {
    let promise = perry_runtime::js_promise_new_cross_thread();
    let id = handle_id(handle);
    let body: Vec<u8> = BLOB_REGISTRY
        .lock()
        .unwrap()
        .get(&id)
        .map(|b| b.body.clone())
        .unwrap_or_default();
    let val = body_read::body_bytes(body, brand);
    perry_runtime::js_promise_resolve(promise, val);
    promise
}

/// blob.bytes() returns an owning Uint8Array with its final brand at birth.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_blob_bytes(handle: f64) -> *mut perry_runtime::Promise {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let result = perry_runtime::async_hook_slots::run_provider_completion("BLOBREADER", || {
        perry_runtime::value::js_nanbox_pointer(blob_array_buffer_impl(
            handle,
            perry_runtime::buffer::bytes::Brand::Uint8Array,
        ) as i64)
    });
    perry_runtime::value::js_nanbox_get_pointer(result) as *mut perry_runtime::Promise
}

/// blob.text() — UTF-8-decodes the body bytes into a `StringHeader` and
/// resolves the promise with it NaN-boxed as STRING_TAG. Lossy decode for
/// invalid sequences (matches WHATWG Blob.text() spec which uses replacement
/// characters; lossy_utf8 produces U+FFFD identically).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_blob_text(handle: f64) -> *mut perry_runtime::Promise {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let result = perry_runtime::async_hook_slots::run_provider_completion("BLOBREADER", || {
        perry_runtime::value::js_nanbox_pointer(blob_text_impl(handle) as i64)
    });
    perry_runtime::value::js_nanbox_get_pointer(result) as *mut perry_runtime::Promise
}

unsafe fn blob_text_impl(handle: f64) -> *mut perry_runtime::Promise {
    let promise = perry_runtime::js_promise_new_cross_thread();
    let id = handle_id(handle);
    let body: Vec<u8> = BLOB_REGISTRY
        .lock()
        .unwrap()
        .get(&id)
        .map(|b| b.body.clone())
        .unwrap_or_default();
    match perry_runtime::buffer::utf8_string_or_too_long_error(&body) {
        Ok(str_ptr) => {
            let val = JSValue::string_ptr(str_ptr);
            perry_runtime::js_promise_resolve(promise, f64::from_bits(val.bits()));
        }
        Err(error) => perry_runtime::js_promise_reject(promise, error),
    }
    promise
}

/// blob.slice(start?, end?, type?) — returns a NEW blob handle covering
/// [start, end) of the body. `f64::NAN` sentinel for missing numeric args.
/// `type_ptr` may be null to inherit the original content-type. Negative
/// indices count from the end; out-of-range values clamp to [0, len] per
/// WHATWG Blob spec.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_blob_slice(
    handle: f64,
    start: f64,
    end: f64,
    type_ptr: *const StringHeader,
) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle, start, end]);
    let id = handle_id(handle);
    let body: Vec<u8> = {
        let guard = BLOB_REGISTRY.lock().unwrap();
        guard.get(&id).map(|b| b.body.clone()).unwrap_or_default()
    };
    let len = body.len() as i64;
    let normalize = |v: f64, default: i64| -> i64 {
        if v.is_nan() {
            return default;
        }
        let n = v as i64;
        if n < 0 {
            (len + n).max(0)
        } else {
            n.min(len)
        }
    };
    let s = normalize(start, 0);
    let e = normalize(end, len);
    let (lo, hi) = if e < s { (s, s) } else { (s, e) };
    let slice = body[lo as usize..hi as usize].to_vec();
    // Per WHATWG Blob spec: when `contentType` is absent, the new blob's
    // type is the empty string — NOT inherited from the original. Same
    // applies when the caller's type string fails to decode.
    let new_type = if type_ptr.is_null() {
        String::new()
    } else {
        string_from_header(type_ptr).unwrap_or_default()
    };
    handle_to_f64(alloc_blob(BlobData::blob(slice, new_type)))
}

// Issue #1211: Blob / File constructors + object-URL registry now
// live in sibling `fetch_blob.rs` to keep this file under the
// 2,000-line size gate.  See that module for the FFI entry points.

// ----------------- Web Streams bridge helpers (issue #237) -----------------
//
// `streams.rs` reaches in here for the bytes backing `blob.stream()` and
// `response.body`. Going through these `pub(crate)` shims (rather than
// re-implementing the `BLOB_REGISTRY` / `FETCH_RESPONSES` lookups in
// `streams.rs`) keeps the registry types private to fetch.rs.

mod body_clone;
mod body_read;
pub use body_clone::*;

/// Shared `request.headers` resolver used by both the typed codegen path
/// (`js_request_get_headers`) and the untyped property dispatcher. Lazily
/// allocates a Headers registry entry from the request's stored header map
/// and caches the id so `req.headers === req.headers`. Caller must have
/// already verified `req_id` is a live Request. (#1649)
fn request_headers_handle(req_id: usize) -> f64 {
    let store = {
        let requests = REQUEST_REGISTRY.lock().unwrap();
        let Some(request) = requests.get(&req_id) else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        if request.cached_headers != 0 {
            return f64::from_bits(request.cached_headers);
        }
        request.headers.clone()
    };
    let headers = headers::headers_object(store, false);
    if let Some(request) = REQUEST_REGISTRY.lock().unwrap().get_mut(&req_id) {
        request.cached_headers = headers.to_bits();
    }
    headers
}

/// `request.headers` — returns a NaN-boxed `Headers` handle (Web Fetch spec).
/// Without this the typed codegen path fell through to a raw numeric handle
/// and `req.headers.get(...)` threw "(number).get is not a function", which
/// broke every Hono adapter on the first request (#1649).
#[unsafe(no_mangle)]
pub extern "C" fn js_request_get_headers(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    if REQUEST_REGISTRY.lock().unwrap().get(&id).is_none() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    request_headers_handle(id)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_request_get_url(handle: f64) -> *mut StringHeader {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    // #8163: snapshot under the guard, allocate after it is dropped. The Fetch
    // root scanner takes this same lock during a collection on this thread, so
    // a `js_string_from_bytes` inside the guard's scope self-deadlocks the
    // moment that allocation triggers one. See `fetch::gc`.
    let url = match REQUEST_REGISTRY.lock().unwrap().get(&id) {
        Some(req) => req.url.clone(),
        None => return std::ptr::null_mut(),
    };
    js_string_from_bytes(url.as_ptr(), url.len() as u32)
}

/// Coerce the first argument of `new Request(input, init)` to its URL string.
/// The spec runs `ToString(input)` unless `input` is already a `Request`, in
/// which case the constructor clones it and keeps its url. A `Request` handle
/// has no custom `toString` (`String(request)` is `"[object Request]"`), so
/// running ToString on it would store that literal as the url — this returns the
/// cloned request's real url instead. Any other value (a URL object, a string)
/// falls through to `js_jsvalue_to_string`, which invokes `toString` (URL → href)
/// or passes a string straight through.
#[unsafe(no_mangle)]
pub extern "C" fn js_request_input_to_url(value: f64) -> *mut StringHeader {
    let _fetch_roots = lifecycle::pin_handles(&[value]);
    let id = handle_id(value);
    // #8163: snapshot under the guard, allocate after (see `js_request_get_url`).
    let url = REQUEST_REGISTRY
        .lock()
        .unwrap()
        .get(&id)
        .map(|req| req.url.clone());
    if let Some(url) = url {
        return js_string_from_bytes(url.as_ptr(), url.len() as u32);
    }
    perry_runtime::value::js_jsvalue_to_string(value) as *mut StringHeader
}

#[unsafe(no_mangle)]
pub extern "C" fn js_request_get_method(handle: f64) -> *mut StringHeader {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    // #8163: snapshot under the guard, allocate after (see `js_request_get_url`).
    let method = match REQUEST_REGISTRY.lock().unwrap().get(&id) {
        Some(req) => req.method.clone(),
        None => return std::ptr::null_mut(),
    };
    js_string_from_bytes(method.as_ptr(), method.len() as u32)
}

/// req.body — the unread body as a string, the read body's stream, or null.
/// NaN-boxed return.
#[unsafe(no_mangle)]
pub extern "C" fn js_request_get_body(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    request_body_value(handle_id(handle))
}

/// `request.body` of the Request record `id` (both the typed getter and the
/// dynamic property read). A read body is a `ReadableStream` that is closed,
/// disturbed and locked, as Node leaves it after `text()` and friends, so
/// `getReader()` on it throws and `bodyUsed` agrees with it.
pub(super) fn request_body_value(id: usize) -> f64 {
    enum Body {
        Bytes(Vec<u8>),
        Stream(crate::streams::RsRef),
        ReadNoStream,
    }
    // #8163: snapshot under the guard, allocate after (see `js_request_get_url`).
    let body = match REQUEST_REGISTRY.lock().unwrap().get(&id) {
        Some(req) => match (&req.body, req.body_used, req.read_body_stream_id) {
            (None, _, _) => return f64::from_bits(TAG_NULL),
            (Some(_), true, Some(stream)) => Body::Stream(stream),
            (Some(_), true, None) => Body::ReadNoStream,
            (Some(b), false, _) => Body::Bytes(b.clone()),
        },
        None => return f64::from_bits(TAG_NULL),
    };
    match body {
        Body::Bytes(body) => {
            let s = js_string_from_bytes(body.as_ptr(), body.len() as u32);
            f64::from_bits(JSValue::string_ptr(s).bits())
        }
        Body::Stream(stream) => crate::streams::stream_value(stream.0),
        Body::ReadNoStream => {
            let stream = crate::streams::alloc_read_body_stream();
            if let Some(req) = REQUEST_REGISTRY.lock().unwrap().get_mut(&id) {
                req.read_body_stream_id = Some(stream);
            }
            crate::streams::stream_value(stream.0)
        }
    }
}

/// request.bodyUsed -> boolean
#[unsafe(no_mangle)]
pub extern "C" fn js_request_body_used(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    let guard = REQUEST_REGISTRY.lock().unwrap();
    tagged_bool(guard.get(&id).map(|req| req.body_used).unwrap_or(false))
}

/// request.clone() — duplicates the request unless its body was consumed.
#[unsafe(no_mangle)]
pub extern "C" fn js_request_clone(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    // #8163: the `unusable` throw MUST NOT happen under the guard. It allocates
    // an Error (a collection point, and the scanner takes this same lock) and
    // then unwinds through this frame without running `Drop`, so the registry
    // mutex would stay locked for the life of the process. Decide under the
    // guard, throw after it is dropped. `Err(())` is "unusable".
    #[allow(clippy::result_unit_err)]
    let cloned: Option<Result<RequestRecord, ()>> = {
        let guard = REQUEST_REGISTRY.lock().unwrap();
        guard.get(&id).map(|req| {
            if req.body.is_some() && req.body_used {
                return Err(());
            }
            Ok(RequestRecord {
                props: 0,
                url: req.url.clone(),
                method: req.method.clone(),
                body: req.body.clone(),
                body_used: false,
                headers: req.headers.clone(),
                destination: req.destination.clone(),
                referrer: req.referrer.clone(),
                referrer_policy: req.referrer_policy.clone(),
                mode: req.mode.clone(),
                credentials: req.credentials.clone(),
                cache: req.cache.clone(),
                redirect: req.redirect.clone(),
                integrity: req.integrity.clone(),
                keepalive: req.keepalive,
                duplex: req.duplex.clone(),
                signal: req.signal,
                cached_headers: 0,
                body_error: req.body_error,
                read_body_stream_id: None,
            })
        })
    };
    match cloned {
        Some(Err(())) => unsafe { throw_fetch_type_error("unusable") },
        Some(Ok(new_req)) => {
            let new_id = alloc_fetch_handle_id();
            gc::ensure_gc_registered();
            REQUEST_REGISTRY.lock().unwrap().insert(new_id, new_req);
            handle_to_f64(new_id)
        }
        None => f64::from_bits(TAG_UNDEFINED),
    }
}

/// Read and consume a request's stored body. Bodiless requests are reusable and
/// resolve to an empty body, matching Node's Fetch Body behavior.
fn consume_request_body(handle: f64) -> Result<Vec<u8>, RequestBodyError> {
    let id = handle_id(handle);
    let mut guard = REQUEST_REGISTRY.lock().unwrap();
    let req = guard
        .get_mut(&id)
        .ok_or(RequestBodyError::Message("Invalid request handle"))?;
    if req.body.is_none() {
        return Ok(Vec::new());
    }
    if req.body_used {
        return Err(RequestBodyError::Message(BODY_ALREADY_USED_MESSAGE));
    }
    req.body_used = true;
    // Reading consumes the body: the reader owns the bytes and the record
    // keeps only the fact that a (now used) body was present.
    let body = req.body.as_mut().map(std::mem::take).unwrap_or_default();
    match req.body_error {
        Some(error) => Err(RequestBodyError::Thrown(error)),
        None => Ok(body),
    }
}

enum RequestBodyError {
    Message(&'static str),
    /// The body's stream ended with this error; reject with it unchanged.
    Thrown(f64),
}

unsafe fn reject_request_body(promise: *mut perry_runtime::Promise, err: RequestBodyError) {
    match err {
        RequestBodyError::Message(msg) if msg == BODY_ALREADY_USED_MESSAGE => {
            reject_fetch_type_error(promise, BODY_ALREADY_USED_MESSAGE);
        }
        RequestBodyError::Message(msg) => {
            perry_runtime::js_promise_reject(promise, f64::from_bits(fetch_error_bits(msg)));
        }
        RequestBodyError::Thrown(error) => perry_runtime::js_promise_reject(promise, error),
    }
}

/// request.text() -> Promise<string>. Mirrors `js_fetch_response_text`: the
/// body is in-memory, so resolve the promise synchronously (the LLVM await
/// loop doesn't drain the deferred pump). A bodiless request resolves to "".
/// (#1688)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_request_text(handle: f64) -> *mut perry_runtime::Promise {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let promise = perry_runtime::js_promise_new_cross_thread();
    match consume_request_body(handle) {
        Ok(body) => match perry_runtime::buffer::utf8_string_or_too_long_error(&body) {
            Ok(result_str) => {
                let result_nan = f64::from_bits(JSValue::string_ptr(result_str).bits());
                perry_runtime::js_promise_resolve(promise, result_nan);
            }
            Err(error) => perry_runtime::js_promise_reject(promise, error),
        },
        Err(err) => reject_request_body(promise, err),
    }
    promise
}

/// request.json() -> Promise<object>. Parses the stored body as JSON, mirroring
/// `js_fetch_response_json`. (#1688)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_request_json(handle: f64) -> *mut perry_runtime::Promise {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let promise = perry_runtime::js_promise_new_cross_thread();
    let body = match consume_request_body(handle) {
        Ok(b) => b,
        Err(err) => {
            reject_request_body(promise, err);
            return promise;
        }
    };
    match parse_json_body(&body) {
        Ok(js_value) => {
            perry_runtime::js_promise_resolve(promise, f64::from_bits(js_value.bits()));
        }
        Err(error) => {
            perry_runtime::js_promise_reject(promise, error);
        }
    }
    promise
}

/// request.arrayBuffer() -> Promise<ArrayBuffer>. Resolves with a real
/// BufferHeader over the body bytes, mirroring `js_response_array_buffer`. (#1688)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_request_array_buffer(handle: f64) -> *mut perry_runtime::Promise {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let promise = perry_runtime::js_promise_new_cross_thread();
    let body = match consume_request_body(handle) {
        Ok(b) => b,
        Err(err) => {
            reject_request_body(promise, err);
            return promise;
        }
    };
    let val = body_read::body_bytes(body, perry_runtime::buffer::bytes::Brand::ArrayBuffer);
    perry_runtime::js_promise_resolve(promise, val);
    promise
}
