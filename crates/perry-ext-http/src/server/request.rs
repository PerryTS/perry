//! `IncomingMessage` — the Node.js Readable stream returned to a
//! `(req, res) => …` server handler. The whole body is buffered before the
//! handler is dispatched, and is read as one chunk: [`arrive_body`] hands it over
//! once the listeners of the request have run, and [`read_turn`] emits it.

use std::collections::{BTreeMap, HashMap};

use perry_ffi::{
    alloc_buffer, alloc_string, register_handle, JsClosure, JsValue, RawClosureHeader, StringHeader,
};

use crate::response_headers::is_single_value_header;
use crate::server::types::{jsvalue_to_owned_string, read_string_header, PTR_MASK, STRING_TAG};

/// Per-request handle backing `IncomingMessage` JS-side. Stored in
/// the perry-ffi handle registry; both Rust (request dispatch path)
/// and TS (handler accessing `req.method`, `req.headers`, etc.) read
/// through this.
pub struct IncomingMessage {
    pub(crate) owner_agent: u64,
    pub method: String,
    /// Path + optional `?query`, matching Node's `req.url`.
    pub url: String,
    /// Lowercase-keyed headers — Node's `req.headers` shape.
    pub headers: HashMap<String, String>,
    /// Original-case header pairs preserving duplicates — `req.rawHeaders`.
    pub raw_headers: Vec<(String, String)>,
    /// HTTP protocol version string, e.g. `"1.1"`.
    pub http_version: String,
    /// The `http2` compat API's request: its prototype is
    /// `Http2ServerRequest.prototype` (#13802).
    pub(crate) http2_compat: bool,
    /// Fully-buffered request body. Phase 1 collects the entire body
    /// before invoking the user handler, so Readable-stream consumers
    /// can drain it on a single tick.
    pub body_bytes: Vec<u8>,
    /// The body was still arriving when the handler was dispatched: its
    /// connection pushes the rest as it is decoded, and `body_bytes` stays
    /// empty.
    pub(crate) body_open: bool,
    /// True once `'end'` has been emitted (or would have been —
    /// on a 0-listener request, body is implicitly complete).
    pub complete: bool,
    /// True once `.destroy()` has been called.
    pub destroyed: bool,
    /// True if the underlying connection was aborted by the client.
    pub aborted: bool,
    /// Socket-info accessors (`req.socket.remoteAddress`, etc.).
    pub remote_address: String,
    pub remote_port: u16,
    /// Event-name → list of registered listener closure pointers.
    pub listeners: HashMap<String, Vec<i64>>,
    /// The buffered body was read: emitted, returned by `read()`, or discarded
    /// by a flowing request without listeners.
    pub data_emitted: bool,
    /// The body reached the stream ([`arrive_body`]). Until then `read()` finds
    /// nothing, as in Node, where it comes after the request's own event.
    pub(crate) arrived: bool,
    /// Node's `readableFlowing`: `None` until something chooses.
    pub(crate) flowing: Option<bool>,
    /// A [`read_turn`] is already queued.
    pub(crate) turn_queued: bool,
    /// The next turn emits `'readable'`.
    pub(crate) readable_pending: bool,
    /// `'end'` follows the body even while the stream is not flowing: a
    /// `read()` found its end, or it is an `Http2Stream`'s.
    pub(crate) read_to_end: bool,
    /// The server `Http2Stream` that reads this request, or zero.
    pub(crate) h2_stream: i64,
    /// True once `'end'` has fired.
    pub end_emitted: bool,
    /// Encoding requested through `req.setEncoding(enc)`. `None`
    /// preserves Node's default Buffer chunks.
    pub encoding: Option<String>,
    /// Trailers placeholder — Node populates after `'end'`. We hand
    /// back an empty object until trailing-headers support lands.
    pub trailers: HashMap<String, String>,
    /// Lazily-created AbortController/AbortSignal pair backing
    /// `req.signal`.
    pub signal_controller: f64,
    pub signal: f64,
    /// True once `'close'` has fired.
    pub close_emitted: bool,
    /// The exchange is over and the collector owns the payload: it stores no
    /// new JS edge, since a listener naming `req` would keep it reachable.
    pub(crate) retired: bool,
    /// #4904: true for `new http.IncomingMessage(socket)` instances —
    /// standalone messages not attached to any live connection.
    pub standalone: bool,
    /// #4904: the socket value Node mirrors through `req.socket` /
    /// `req.connection`. For standalone instances this holds the
    /// constructor argument verbatim; assigning either alias
    /// (`req.connection = v`) overwrites it (Node's `connection`
    /// accessor writes `this.socket`).
    pub socket_value: f64,
    /// #4904: true once `socket`/`connection` has been assigned, so
    /// server-attached requests also honor the override on reads.
    pub socket_overridden: bool,
    pub is_tls: bool,
    pub tls_servername: Option<String>,
    pub connection_bytes_written: u64,
    pub peer_certificate_cn: Option<String>,
}

impl IncomingMessage {
    pub fn new(
        method: String,
        url: String,
        headers: HashMap<String, String>,
        raw_headers: Vec<(String, String)>,
        body: Vec<u8>,
        remote_address: String,
        remote_port: u16,
    ) -> Self {
        Self {
            owner_agent: perry_ffi::agent_post::current_agent(),
            method,
            url,
            headers,
            raw_headers,
            http_version: "1.1".to_string(),
            http2_compat: false,
            body_bytes: body,
            body_open: false,
            complete: false,
            destroyed: false,
            aborted: false,
            remote_address,
            remote_port,
            listeners: HashMap::new(),
            data_emitted: false,
            arrived: true,
            flowing: None,
            turn_queued: false,
            readable_pending: false,
            read_to_end: false,
            h2_stream: 0,
            end_emitted: false,
            encoding: None,
            trailers: HashMap::new(),
            signal_controller: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            signal: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            close_emitted: false,
            retired: false,
            standalone: false,
            socket_value: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            socket_overridden: false,
            is_tls: false,
            tls_servername: None,
            connection_bytes_written: 0,
            peer_certificate_cn: None,
        }
    }

    /// The same message with nothing read from it yet.
    pub(crate) fn unread_copy(&self) -> Self {
        let mut copy = Self::new(
            self.method.clone(),
            self.url.clone(),
            self.headers.clone(),
            self.raw_headers.clone(),
            self.body_bytes.clone(),
            self.remote_address.clone(),
            self.remote_port,
        );
        copy.arrived = self.arrived;
        copy
    }

    fn has_listeners(&self, event: &str) -> bool {
        self.listeners.get(event).is_some_and(|ls| !ls.is_empty())
    }

    /// Nothing is left to read before `'end'`.
    fn at_end(&self) -> bool {
        self.data_emitted || self.body_bytes.is_empty()
    }

    /// Node's `resume()`: a `'readable'` listener keeps the stream from flowing.
    fn flow(&mut self) {
        self.flowing = Some(!self.has_listeners("readable"));
    }
}

unsafe extern "C" {
    fn js_abort_controller_new() -> *mut perry_ffi::ObjectHeader;
    fn js_abort_controller_signal(
        controller: *mut perry_ffi::ObjectHeader,
    ) -> *mut perry_ffi::ObjectHeader;
    fn js_abort_controller_abort(controller: *mut perry_ffi::ObjectHeader);
}

/// The request `handle` names: a registry message (HTTP/2 compat, upgrade,
/// standalone) or a heap request's payload.
pub(crate) fn message(handle: i64) -> Option<&'static IncomingMessage> {
    perry_ffi::get_handle::<IncomingMessage>(handle)
        .or_else(|| unsafe { super::request_payload::state(handle) }.map(|im| &*im))
}
pub(crate) fn message_mut(handle: i64) -> Option<&'static mut IncomingMessage> {
    perry_ffi::get_handle_mut::<IncomingMessage>(handle)
        .or_else(|| unsafe { super::request_payload::state(handle) })
}

fn is_undefined(value: f64) -> bool {
    JsValue::from_bits(value.to_bits()).is_undefined()
}

fn object_value<T>(ptr: *mut T) -> f64 {
    if ptr.is_null() {
        f64::from_bits(crate::server::types::TAG_UNDEFINED)
    } else {
        f64::from_bits(JsValue::from_object_ptr(ptr).bits())
    }
}

fn ensure_signal(im: &mut IncomingMessage) -> f64 {
    if !is_undefined(im.signal) {
        return im.signal;
    }

    unsafe {
        let controller = js_abort_controller_new();
        let signal = js_abort_controller_signal(controller);
        im.signal_controller = object_value(controller);
        im.signal = object_value(signal);
    }
    // Created after the close that would have aborted it.
    if im.close_emitted {
        abort_signal(im);
    }
    im.signal
}

fn abort_signal(im: &mut IncomingMessage) {
    let controller =
        JsValue::from_bits(im.signal_controller.to_bits()).as_pointer::<perry_ffi::ObjectHeader>();
    if !controller.is_null() {
        unsafe {
            js_abort_controller_abort(controller);
        }
    }
}

// ============================================================================
// FFI surface
// ============================================================================

/// `req.method` — returns the uppercase HTTP method string.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_method(handle: i64) -> *mut StringHeader {
    if let Some(s) = crate::server::request_payload::get_str(handle, b"method") {
        return s;
    }
    let s = message(handle)
        .map(|im| im.method.clone())
        .unwrap_or_default();
    alloc_string(&s).as_raw()
}

/// `req.url` — path + optional query string.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_url(handle: i64) -> *mut StringHeader {
    if let Some(s) = crate::server::request_payload::get_str(handle, b"url") {
        return s;
    }
    let s = message(handle).map(|im| im.url.clone()).unwrap_or_default();
    alloc_string(&s).as_raw()
}

/// `req.httpVersion` — `"1.0"` / `"1.1"` / `"2.0"`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_http_version(handle: i64) -> *mut StringHeader {
    if let Some(s) = crate::server::request_payload::get_str(handle, b"httpVersion") {
        return s;
    }
    let s = message(handle)
        .map(|im| im.http_version.clone())
        .unwrap_or_else(|| "1.1".to_string());
    alloc_string(&s).as_raw()
}

/// `req.httpVersionMajor` — numeric major half of `httpVersion`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_http_version_major(handle: i64) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"httpVersionMajor") {
        return v;
    }
    incoming_http_version_part(handle, false)
}

/// `req.httpVersionMinor` — numeric minor half of `httpVersion`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_http_version_minor(handle: i64) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"httpVersionMinor") {
        return v;
    }
    incoming_http_version_part(handle, true)
}

/// `req.httpVersionMajor` / `req.httpVersionMinor` — numeric halves of
/// `httpVersion` ("1.0" → 1 / 0).
pub(crate) fn incoming_http_version_part(handle: i64, minor: bool) -> f64 {
    let version = message(handle)
        .map(|im| im.http_version.clone())
        .unwrap_or_else(|| "1.1".to_string());
    let mut parts = version.split('.');
    let major = parts
        .next()
        .and_then(|p| p.parse::<f64>().ok())
        .unwrap_or(1.0);
    let minor_v = parts
        .next()
        .and_then(|p| p.parse::<f64>().ok())
        .unwrap_or(1.0);
    if minor {
        minor_v
    } else {
        major
    }
}

/// `req.headers` — JSON-stringify the lowercase-keyed header map.
/// Returned as a NaN-boxed STRING — TS-side parses with `JSON.parse`
/// at the binding wrapper. (Returning a runtime ObjectHeader directly
/// would require building shape metadata for an arbitrary key set;
/// JSON round-trip is simpler and same approach perry-ext-axios uses.)
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_headers_json(handle: i64) -> *mut StringHeader {
    let s = message(handle)
        .map(|im| combined_headers_json(&im.raw_headers, Some(&im.headers)))
        .unwrap_or_else(|| "{}".to_string());
    alloc_string(&s).as_raw()
}

/// Build the combined `req.headers` JSON object from the raw `(name, value)`
/// pairs, applying Node's `matchKnownFields` rules (#5079): `set-cookie` →
/// string array (even for one cookie), single-value fields keep-first,
/// everything else joined with `, `. Keys are lower-cased to match Node's
/// `headers` view.
///
/// HTTP/2 pseudo-headers are synthesized into `IncomingMessage::headers` but
/// intentionally omitted from `rawHeaders`. Add entries missing from the raw
/// view after combining so `req.headers[":path"]` and its peers remain visible
/// without leaking them into `rawHeaders`.
fn combined_headers_json(
    raw: &[(String, String)],
    supplemental: Option<&HashMap<String, String>>,
) -> String {
    use serde_json::Value;
    // Key order in the serialized object is not significant here (the
    // previous `HashMap` serialization was already unordered); what
    // matters is that `set-cookie` surfaces as an array and other
    // duplicates combine per Node's rules.
    let mut map = serde_json::Map::new();
    for (name, value) in raw {
        let key = name.to_ascii_lowercase();
        if key == "set-cookie" {
            match map.get_mut(&key) {
                Some(Value::Array(arr)) => arr.push(Value::String(value.clone())),
                _ => {
                    map.insert(key, Value::Array(vec![Value::String(value.clone())]));
                }
            }
            continue;
        }
        match map.get_mut(&key) {
            Some(Value::String(existing)) => {
                if !is_single_value_header(&key) {
                    // Node's `matchKnownFields`: duplicate `cookie` headers are
                    // joined with "; ", everything else with ", ".
                    existing.push_str(if key == "cookie" { "; " } else { ", " });
                    existing.push_str(value);
                }
            }
            _ => {
                map.insert(key, Value::String(value.clone()));
            }
        }
    }
    if let Some(supplemental) = supplemental {
        for (name, value) in supplemental {
            map.entry(name.to_ascii_lowercase())
                .or_insert_with(|| Value::String(value.clone()));
        }
    }
    serde_json::to_string(&Value::Object(map)).unwrap_or_else(|_| "{}".to_string())
}

/// `req.rawHeaders` — JSON-stringify the original-case `[name, value, ...]`
/// flat list (alternating). TS-side reconstructs an array of strings.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_raw_headers_json(handle: i64) -> *mut StringHeader {
    let s = message(handle)
        .map(|im| {
            let flat: Vec<&str> = im
                .raw_headers
                .iter()
                .flat_map(|(k, v)| [k.as_str(), v.as_str()])
                .collect();
            serde_json::to_string(&flat).unwrap_or_else(|_| "[]".to_string())
        })
        .unwrap_or_else(|| "[]".to_string());
    alloc_string(&s).as_raw()
}

/// `req.headersDistinct` — lowercase keys mapped to arrays of values,
/// preserving duplicates from `rawHeaders`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_headers_distinct_json(handle: i64) -> *mut StringHeader {
    let s = message(handle)
        .map(|im| {
            let mut distinct: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (name, value) in &im.raw_headers {
                distinct
                    .entry(name.to_lowercase())
                    .or_default()
                    .push(value.clone());
            }
            serde_json::to_string(&distinct).unwrap_or_else(|_| "{}".to_string())
        })
        .unwrap_or_else(|| "{}".to_string());
    alloc_string(&s).as_raw()
}

/// `req.trailers` — JSON-stringify the lowercase-keyed trailer map.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_trailers_json(handle: i64) -> *mut StringHeader {
    let s = message(handle)
        .map(|im| {
            let trailers: BTreeMap<&String, &String> = im.trailers.iter().collect();
            serde_json::to_string(&trailers).unwrap_or_else(|_| "{}".to_string())
        })
        .unwrap_or_else(|| "{}".to_string());
    alloc_string(&s).as_raw()
}

/// `req.rawTrailers` — flat original-case trailer list. Trailers are not
/// collected yet, so this is currently the Node-compatible empty array.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_raw_trailers_json(_handle: i64) -> *mut StringHeader {
    alloc_string("[]").as_raw()
}

/// `req.trailersDistinct` — lowercase trailer keys mapped to arrays.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_trailers_distinct_json(handle: i64) -> *mut StringHeader {
    let s = message(handle)
        .map(|im| {
            let mut distinct: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (name, value) in &im.trailers {
                distinct
                    .entry(name.to_lowercase())
                    .or_default()
                    .push(value.clone());
            }
            serde_json::to_string(&distinct).unwrap_or_else(|_| "{}".to_string())
        })
        .unwrap_or_else(|| "{}".to_string());
    alloc_string(&s).as_raw()
}

/// `req.complete` — `true` once body has been fully received +
/// emitted to listeners.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_complete(handle: i64) -> i32 {
    if let Some(v) = crate::server::request_payload::get_flag(handle, b"complete") {
        return v;
    }
    message(handle)
        .map(|im| if im.complete { 1 } else { 0 })
        .unwrap_or(0)
}

/// `req.aborted` — `true` if the underlying connection was reset.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_aborted(handle: i64) -> i32 {
    if let Some(v) = crate::server::request_payload::get_flag(handle, b"aborted") {
        return v;
    }
    message(handle)
        .map(|im| if im.aborted { 1 } else { 0 })
        .unwrap_or(0)
}

/// `req.destroyed` — `true` after `.destroy()` was called.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_destroyed(handle: i64) -> i32 {
    if let Some(v) = crate::server::request_payload::get_flag(handle, b"destroyed") {
        return v;
    }
    message(handle)
        .map(|im| if im.destroyed { 1 } else { 0 })
        .unwrap_or(0)
}

/// `req.readable` — `true` while the request body stream can still be consumed:
/// not yet fully received (`complete`), not destroyed, not aborted. Node's
/// `Readable.readable` flips to `false` once the stream ends. `req.socket`
/// aliases the request handle, so `on-finished`'s `isFinished()` consults
/// `socket.readable` through this; returning `true` up front keeps express
/// body-parser from treating an unread POST body as already finished.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_readable(handle: i64) -> i32 {
    message(handle)
        .map(|im| {
            if !im.complete && !im.destroyed && !im.aborted {
                1
            } else {
                0
            }
        })
        .unwrap_or(0)
}

/// `req.rawBody` — the fully-collected request body as a `Buffer`.
///
/// Perry's HTTP server buffers the entire request body before invoking the
/// handler (`req.collect().await`), so the bytes are available synchronously
/// here. `@hono/node-server` checks `"rawBody" in incoming && incoming.rawBody
/// instanceof Buffer` and, when present, builds the `Request` body from it via a
/// synchronous single-chunk `ReadableStream` — avoiding the data-less
/// `Readable.toWeb(incoming)` stub path (the #1540 Node↔WHATWG stream gap).
/// Exposing it makes `await c.req.text()` / `.json()` / `.formData()` on a POST
/// resolve to the real body instead of an empty/garbage value. Returns an empty
/// Buffer when there is no body (harmless: node-server only consults it for
/// non-GET/HEAD methods).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_raw_body(handle: i64) -> f64 {
    let bytes = message(handle)
        .map(|im| im.body_bytes.clone())
        .unwrap_or_default();
    let buf = alloc_buffer(&bytes);
    if buf.is_null() {
        f64::from_bits(crate::server::types::TAG_UNDEFINED)
    } else {
        f64::from_bits(perry_ffi::JsValue::from_object_ptr(buf as usize as *mut u8).bits())
    }
}

/// The body reader perry-ext-http registers with the runtime
/// (`js_register_http_incoming_body_reader`) for fetch's `new Request(url,
/// { body: req })`: a server request's buffered body as a Buffer, or
/// `undefined` for any other value. The body stays buffered for the request's
/// own readers.
pub(crate) unsafe extern "C" fn incoming_body_reader(value: f64) -> f64 {
    let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
    if !JsValue::from_bits(value.to_bits()).is_pointer() {
        return undefined;
    }
    let handle = (value.to_bits() & crate::server::types::PTR_MASK) as i64;
    let Some(im) = message(handle) else {
        return undefined;
    };
    let buf = alloc_buffer(&im.body_bytes);
    if buf.is_null() {
        undefined
    } else {
        f64::from_bits(perry_ffi::JsValue::from_object_ptr(buf as usize as *mut u8).bits())
    }
}

/// `req.signal` — lazily-created AbortSignal for the request lifetime.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_signal(handle: i64) -> f64 {
    message_mut(handle)
        .map(ensure_signal)
        .unwrap_or_else(|| f64::from_bits(crate::server::types::TAG_UNDEFINED))
}

/// `req.socket.remoteAddress` — peer IP as a dotted string.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_remote_address(handle: i64) -> *mut StringHeader {
    let s = message(handle)
        .map(|im| im.remote_address.clone())
        .unwrap_or_default();
    alloc_string(&s).as_raw()
}

/// `req.socket.remotePort` — peer ephemeral port.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_remote_port(handle: i64) -> f64 {
    message(handle)
        .map(|im| im.remote_port as f64)
        .unwrap_or(0.0)
}

/// `req.pause()` — hold the body until `resume()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_pause(handle: i64) {
    if crate::client_surface::js_http_is_incoming_message(handle) != 0 {
        crate::client_incoming_read::pause(handle);
        return;
    }
    if let Some(im) = message_mut(handle) {
        im.flowing = Some(false);
    }
}

/// Chainable `req.pause()` — Node's `Readable.pause()` returns `this`, so
/// `res.pause().on(...)` keeps flowing. Returns the receiver handle (boxed
/// as a pointer via the `NR_PTR` row) instead of `undefined`/a raw number.
/// Mirrors `js_node_http_res_set_header_self` (#5011/#2129 self-return).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_pause_self(handle: i64) -> i64 {
    if let Some(v) = crate::server::request_payload::call(handle, b"pause", &[]) {
        return (v.to_bits() & crate::server::request_payload::PTR_MASK) as i64;
    }
    js_node_http_im_pause(handle);
    handle
}

/// `req.resume()` — let the body flow from the next turn on.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_resume(handle: i64) {
    if crate::client_surface::js_http_is_incoming_message(handle) != 0 {
        crate::client_incoming_read::resume(handle);
        return;
    }
    if let Some(im) = message_mut(handle) {
        im.flow();
        queue_read_turn(handle);
    }
}

/// Chainable `req.resume()` — Node's `Readable.resume()` returns `this`, so
/// the canonical `res.resume().on('end', …)` body-drain chain keeps flowing.
/// Returns the receiver handle (boxed as a pointer via the `NR_PTR` row)
/// instead of `undefined`/a raw number. Mirrors
/// `js_node_http_res_set_header_self` (#5011/#2129 self-return).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_resume_self(handle: i64) -> i64 {
    if let Some(v) = crate::server::request_payload::call(handle, b"resume", &[]) {
        return (v.to_bits() & crate::server::request_payload::PTR_MASK) as i64;
    }
    js_node_http_im_resume(handle);
    handle
}

/// Destroy a request handle, or the transport behind an accepted socket.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_destroy(handle: i64) {
    if crate::server::request_payload::call(handle, b"destroy", &[]).is_some() {
        return;
    }
    if crate::client_surface::js_http_is_incoming_message(handle) != 0 {
        // SAFETY: `handle` is a live client IncomingMessage (checked above).
        unsafe { crate::client_incoming_read::destroy(handle, None) };
        return;
    }
    let socket = if let Some(im) = message_mut(handle) {
        im.destroyed = true;
        im.socket_value
    } else {
        return;
    };
    let socket = perry_ext_net::native_transport::RootedSocket::new(socket);
    if perry_ext_net::native_transport::socket_link(socket.value()).is_ok() {
        perry_ext_net::native_transport::destroy(socket.value());
    }
    close_incoming_message(handle);
}

/// `req.pipe(dest, options)` — write the body to `dest` and end it (unless
/// `options.end === false`), through a `'data'` and an `'end'` listener as in
/// Node, so every other listener and destination gets the body too
/// (`@fastify/multipart` registers `once('data')` and then pipes the request
/// into busboy). Returns `dest`.
///
/// # Safety
/// `dest` and `options` are NaN-boxed JS values; `handle` names a live
/// `IncomingMessage`.
pub unsafe fn js_node_http_im_pipe(handle: i64, dest: f64, options: f64) -> f64 {
    unsafe extern "C" {
        fn js_queue_next_tick(callback: i64);
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let dest = scope.root_nanbox(dest);
    let options = JsValue::from_bits(options.to_bits());
    let end_dest = !options.is_pointer()
        || perry_ffi::object_field_by_name(options, "end").bits()
            != crate::server::types::TAG_FALSE;
    let listener = |info: &'static perry_ffi::JsFunctionInfo| {
        let closure = perry_ffi::alloc_closure(info, 1);
        unsafe { perry_ffi::set_closure_capture_f64(closure, 0, dest.get()) };
        scope.root_addr(closure as i64)
    };
    let write =
        listener(perry_ffi::js_function_info!(pipe_write, 1; with_flags(perry_ffi::FN_BUILTIN)));
    let end =
        listener(perry_ffi::js_function_info!(pipe_end, 0; with_flags(perry_ffi::FN_BUILTIN)));
    let Some(im) = message_mut(handle).filter(|im| !im.retired) else {
        return dest.get();
    };
    if im.end_emitted {
        if end_dest {
            unsafe { js_queue_next_tick(end.get()) };
        }
        return dest.get();
    }
    let mut add = |event: &str, callback: i64| {
        let listeners = im.listeners.entry(event.to_string()).or_default();
        listeners.push(callback);
    };
    add("data", write.get());
    if end_dest {
        add("end", end.get());
    }
    im.flow();
    queue_read_turn(handle);
    dest.get()
}

unsafe extern "C" fn pipe_write(
    closure: *const RawClosureHeader,
    _: perry_ffi::JsThis,
    chunk: f64,
) -> f64 {
    unsafe {
        let dest = perry_ffi::closure_capture_f64(closure, 0);
        crate::client_events::forward_pipe_write_value(dest, chunk);
    }
    f64::from_bits(crate::server::types::TAG_UNDEFINED)
}

unsafe extern "C" fn pipe_end(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    unsafe {
        let dest = perry_ffi::closure_capture_f64(closure, 0);
        crate::client_events::forward_pipe_end(dest.to_bits());
    }
    f64::from_bits(crate::server::types::TAG_UNDEFINED)
}

/// `req.on(event, cb)` — register a listener. `'data'` starts the flow, and
/// nothing is emitted from here: whatever the program does in the same turn
/// (`pause()`, another listener, `setEncoding()`) counts first.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_im_on(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    unsafe {
        if let Some(v) = crate::server::request_payload::call(
            handle,
            b"on",
            &[
                crate::server::request_payload::string_arg(event_name_ptr),
                crate::server::request_payload::closure_arg(callback),
            ],
        ) {
            return v;
        }
        let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
        let im = match message_mut(handle) {
            Some(im) => im,
            None => {
                // Issue #1124 followup — the same `("http",
                // "IncomingMessage", "on")` dispatch row services
                // BOTH the server-side IncomingMessage (registered
                // here in perry-ext-http) and the client-side
                // IncomingMessage that `http.get(url, (res) => …)`'s
                // callback receives from perry-ext-http. The
                // codegen can't distinguish them at compile time
                // (the HIR pre-scan tags the param as
                // `("http", "IncomingMessage")` regardless of
                // factory), so we cross-route here on a miss:
                // forward to perry-ext-http's `js_http_on` which
                // checks its own registry and registers the
                // listener under the client-side `IncomingMessageHandle`.
                // Without this, client `res.on('end', cb)` was a
                // silent no-op and the `'end'` event never fired,
                // even with the new Buffer-shaped data dispatch.
                unsafe extern "C" {
                    fn js_http_on(
                        handle: i64,
                        event_ptr: *const StringHeader,
                        callback: i64,
                    ) -> i64;
                }
                let _ = js_http_on(handle, event_name_ptr, callback);
                // Node's `.on()` returns the receiver — re-NaN-box
                // the handle so chained calls still work.
                return f64::from_bits(
                    perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits(),
                );
            }
        };
        if im.retired {
            return f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits(),
            );
        }
        im.listeners
            .entry(event.clone())
            .or_default()
            .push(callback);
        match event.as_str() {
            "data" if im.flowing != Some(false) => {
                im.flow();
                queue_read_turn(handle);
            }
            "readable" => {
                im.flowing = Some(false);
                im.readable_pending = true;
                queue_read_turn(handle);
            }
            _ => {}
        }
        // Node's `req.on` returns the IncomingMessage itself for chaining.
        // Return the same handle re-NaN-boxed so `req.on().on()` works.
        f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
    }
}

/// `req.removeListener(event, cb)` / `req.off(event, cb)`; whether it was
/// there. Without a `'data'` listener the body keeps flowing, and without a
/// `'readable'` one it flows to the `'data'` listeners, as in Node.
pub(crate) fn remove_listener(handle: i64, event: &str, callback: i64) -> bool {
    let Some(im) = message_mut(handle) else {
        return false;
    };
    if !remove_from(&mut im.listeners, event, callback) {
        return false;
    }
    if event == "readable" && !im.has_listeners("readable") {
        im.flowing = None;
        if im.has_listeners("data") {
            im.flow();
            queue_read_turn(handle);
        }
    }
    true
}

/// Remove the last listener of `event` that is `callback` or its `once`.
pub(crate) fn remove_from(
    listeners: &mut HashMap<String, Vec<i64>>,
    event: &str,
    callback: i64,
) -> bool {
    let Some(listeners) = listeners.get_mut(event) else {
        return false;
    };
    let at = listeners
        .iter()
        .rposition(|entry| *entry == callback || once_target(*entry) == Some(callback));
    at.map(|at| listeners.remove(at)).is_some()
}

/// `req.prependOnceListener(event, cb)`, after `once` appended it.
pub(crate) fn move_last_listener_first(handle: i64, event: &str) {
    let listeners = message_mut(handle).and_then(|im| im.listeners.get_mut(event));
    if let Some(listeners) = listeners.filter(|listeners| !listeners.is_empty()) {
        listeners.rotate_right(1);
    }
}

/// The callback a [`create_im_once_wrapper`] closure stands for.
fn once_target(listener: i64) -> Option<i64> {
    let closure = listener as *const RawClosureHeader;
    // SAFETY: A listener is a live closure: the scanner of the request's
    // listeners keeps it.
    unsafe {
        (!closure.is_null() && std::ptr::eq((*closure).info, &IM_ONCE_WRAPPER_INFO))
            .then(|| (perry_ffi::closure_capture_f64(closure, 2).to_bits() & PTR_MASK) as i64)
    }
}

/// `IncomingMessage#once` for both server requests and client responses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_im_once(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    unsafe {
        if let Some(v) = crate::server::request_payload::call(
            handle,
            b"once",
            &[
                crate::server::request_payload::string_arg(event_name_ptr),
                crate::server::request_payload::closure_arg(callback),
            ],
        ) {
            return v;
        }
        if message_mut(handle).is_none() {
            unsafe extern "C" {
                fn js_http_once(handle: i64, event_ptr: *const StringHeader, callback: i64) -> i64;
            }
            let _ = js_http_once(handle, event_name_ptr, callback);
            return f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits(),
            );
        }
        let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
        if event.is_empty() || callback == 0 {
            return f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits(),
            );
        }
        let wrapper = create_im_once_wrapper(handle, &event, callback);
        js_node_http_im_on(handle, event_name_ptr, wrapper)
    }
}

/// A server request's `once` listener: a one-argument closure that removes
/// itself from the request's listener list, then calls the user callback.
/// The listener emitters call it with the event's own arguments (`'data'`
/// passes the chunk, `'end'` none) through the fixed-arity entry.
fn create_im_once_wrapper(handle: i64, event: &str, callback: i64) -> i64 {
    if callback == 0 {
        return 0;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let event = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(alloc_string(event).as_raw()).bits(),
    ));
    let wrapper = perry_ffi::alloc_closure(&IM_ONCE_WRAPPER_INFO, 4);
    let wrapper = scope.root_addr(wrapper as i64);
    let wrapper_ptr = wrapper.get() as *mut RawClosureHeader;
    unsafe {
        perry_ffi::set_closure_capture_f64(wrapper_ptr, 0, handle as f64);
        perry_ffi::set_closure_capture_f64(wrapper_ptr, 1, event.get());
        perry_ffi::set_closure_capture_f64(
            wrapper_ptr,
            2,
            f64::from_bits(JsValue::from_object_ptr(callback.get() as usize as *mut u8).bits()),
        );
        perry_ffi::set_closure_capture_f64(
            wrapper_ptr,
            3,
            f64::from_bits(JsValue::from_object_ptr(wrapper.get() as usize as *mut u8).bits()),
        );
    }
    wrapper.get()
}

static IM_ONCE_WRAPPER_INFO: perry_ffi::JsFunctionInfo =
    perry_ffi::JsFunctionInfo::of(im_once_wrapper as perry_ffi::JsBody1);

extern "C" fn im_once_wrapper(
    closure: *const RawClosureHeader,
    this: perry_ffi::JsThis,
    arg0: f64,
) -> f64 {
    let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
    unsafe {
        let handle = perry_ffi::closure_capture_f64(closure, 0) as i64;
        let event = JsValue::from_bits(perry_ffi::closure_capture_f64(closure, 1).to_bits())
            .to_owned_string()
            .unwrap_or_default();
        let callback = (perry_ffi::closure_capture_f64(closure, 2).to_bits() & PTR_MASK) as i64;
        let wrapper = (perry_ffi::closure_capture_f64(closure, 3).to_bits() & PTR_MASK) as i64;
        // Removing it can queue a turn, which allocates.
        let scope = perry_ffi::TransientRootScope::enter();
        let callback = scope.root_addr(callback);
        let this = scope.root_nanbox(this.as_f64());
        let arg0 = scope.root_nanbox(arg0);
        let removed = remove_listener(handle, &event, wrapper);
        let callback = callback.get();
        let (this, arg0) = (perry_ffi::JsThis::from_f64(this.get()), arg0.get());
        if !removed || callback == 0 {
            return undefined;
        }
        let callback = JsClosure::from_raw(callback as *const RawClosureHeader);
        if callback.is_null() {
            return undefined;
        }
        match event.as_str() {
            "end" | "close" => callback.call0(this),
            _ => callback.call1(this, arg0),
        }
    }
}

/// `req.setEncoding(encoding)` — switch future `'data'` events from Buffer
/// chunks to decoded string chunks. Returns the receiver for chaining.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_im_set_encoding(
    handle: i64,
    encoding_ptr: *const StringHeader,
) -> i64 {
    let encoding = read_string_header(encoding_ptr as *mut _).unwrap_or_else(|| "utf8".to_string());
    if let Some(im) = message_mut(handle) {
        im.encoding = Some(encoding);
    }
    handle
}

/// `req.setTimeout(msecs[, callback])` — timeout scheduling is
/// transport-owned; this exposes Node's chainable shape.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_set_timeout(handle: i64, _msecs: f64, _callback: i64) -> i64 {
    if let Some(v) = crate::server::request_payload::call(
        handle,
        b"setTimeout",
        &[
            _msecs,
            crate::server::request_payload::closure_arg(_callback),
        ],
    ) {
        return (v.to_bits() & crate::server::request_payload::PTR_MASK) as i64;
    }
    handle
}

/// `req.read()` — the whole buffered body the first time, then `null`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_read(handle: i64, size: f64) -> f64 {
    if let Some(v) = crate::server::request_payload::call(handle, b"read", &[size]) {
        return v;
    }
    if crate::client_surface::js_http_is_incoming_message(handle) != 0 {
        return crate::client_incoming_read::read(handle, size);
    }
    let null = f64::from_bits(crate::server::types::TAG_NULL);
    let Some(im) = message_mut(handle).filter(|im| im.arrived && !im.destroyed) else {
        return null;
    };
    im.read_to_end = true;
    queue_read_turn(handle);
    if im.at_end() {
        return null;
    }
    im.data_emitted = true;
    // Node emits `'readable'` once more when the stream reaches its end.
    im.readable_pending = im.has_listeners("readable");
    let listeners = im.listeners.get("data").cloned().unwrap_or_default();
    let scope = perry_ffi::TransientRootScope::enter();
    let listeners = scope.root_addrs(&listeners);
    let chunk = crate::client_surface::body_chunk_value(&im.body_bytes, im.encoding.as_deref());
    let chunk = scope.root_nanbox(chunk);
    let listeners: Vec<i64> = listeners.iter().map(|listener| listener.get()).collect();
    emit_to_listeners(&listeners, || [chunk.get()]);
    chunk.get()
}

/// `req[Symbol.asyncIterator]()` — the body as one chunk, none when it is
/// empty or was already read.
pub(crate) fn async_iterator(handle: i64) -> f64 {
    unsafe extern "C" {
        fn js_make_single_value_async_iterator(value: f64) -> f64;
    }
    let chunk = match message_mut(handle).filter(|im| !im.destroyed) {
        Some(im) => {
            im.read_to_end = true;
            queue_read_turn(handle);
            let unread = !im.at_end();
            im.data_emitted = true;
            unread.then(|| {
                crate::client_surface::body_chunk_value(&im.body_bytes, im.encoding.as_deref())
            })
        }
        None => None,
    };
    let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
    unsafe { js_make_single_value_async_iterator(chunk.unwrap_or(undefined)) }
}

// ============================================================================
// Internal helpers — listener invocation
// ============================================================================

/// The body of an HTTP/2 request reaches its stream, ahead of its end
/// ([`arrive_end`]).
pub(crate) fn arrive_body(handle: i64) {
    if super::request_payload::is_request(handle) {
        return;
    }
    if let Some(im) = message_mut(handle) {
        im.arrived = true;
        read_now(handle, false);
    }
}

/// The end of the body reaches the stream.
pub(crate) fn arrive_end(handle: i64) {
    if !super::request_payload::is_request(handle) {
        read_now(handle, true);
    }
}

/// Queue a [`read_turn`] as a next-tick job, as Node's `resume()` and
/// `emitReadable()` do.
fn queue_read_turn(handle: i64) {
    unsafe extern "C" {
        fn js_queue_next_tick(callback: i64);
    }
    let Some(im) = message_mut(handle) else {
        return;
    };
    // The arrival reads what was asked for before it.
    if !im.arrived || std::mem::replace(&mut im.turn_queued, true) {
        return;
    }
    let turn = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(read_turn, 0; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    );
    // The boxed handle keeps a request retired meanwhile, and so its id, from
    // being reused before the turn.
    unsafe {
        perry_ffi::set_closure_capture_f64(turn, 0, handle_to_pointer_f64(handle));
        js_queue_next_tick(turn as i64);
    }
}

unsafe extern "C" fn read_turn(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    let request = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    read_now((request.to_bits() & PTR_MASK) as i64, true);
    f64::from_bits(crate::server::types::TAG_UNDEFINED)
}

/// One step of the stream: `'readable'`, then `'end'` or the body. `'end'`
/// waits for the turn after the body, which `queue_end` queues. A destroyed or
/// retired request emits nothing.
fn read_now(handle: i64, queue_end: bool) {
    let live = |handle: i64| message_mut(handle).filter(|im| !im.destroyed && !im.retired);
    let Some(im) = live(handle) else { return };
    im.turn_queued = false;
    if std::mem::take(&mut im.readable_pending) && !im.end_emitted {
        let listeners = im.listeners.get("readable").cloned().unwrap_or_default();
        emit_no_arg_to_listeners(&listeners);
    }
    let Some(im) = live(handle).filter(|im| !im.turn_queued && !im.end_emitted) else {
        return;
    };
    let flowing = im.flowing == Some(true);
    if im.at_end() {
        if flowing || im.read_to_end {
            emit_end(handle);
        }
    } else if flowing {
        im.data_emitted = true;
        if queue_end {
            queue_read_turn(handle);
        }
        let listeners = im.listeners.get("data").cloned().unwrap_or_default();
        emit_to_listeners(&listeners, || {
            let encoding = im.encoding.as_deref();
            [crate::client_surface::body_chunk_value(
                &im.body_bytes,
                encoding,
            )]
        });
    }
}

fn emit_end(handle: i64) {
    let Some(im) = message_mut(handle) else {
        return;
    };
    im.end_emitted = true;
    im.complete = true;
    let stream = im.h2_stream;
    let listeners = im.listeners.get("end").cloned().unwrap_or_default();
    emit_no_arg_to_listeners(&listeners);
    crate::server::http2_server::server_stream::settle(stream);
}

/// The request was answered. Node discards a body nobody asked for, which ends
/// the stream; a paused one keeps it.
pub(crate) fn end_unread(handle: i64) {
    if super::request_payload::is_request(handle) {
        return;
    }
    let unread = message_mut(handle)
        .is_some_and(|im| !im.end_emitted && !im.destroyed && im.flowing != Some(false));
    if unread {
        emit_end(handle);
    }
}

fn emit_to_listeners<const N: usize>(listeners: &[i64], args: impl FnOnce() -> [f64; N]) {
    let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
    crate::server::http2_server::emit(undefined, listeners, args);
}

/// Fire a no-arg event (`'end'`, `'close'`).
pub(crate) fn emit_no_arg_to_listeners(listeners: &[i64]) {
    emit_to_listeners(listeners, || []);
}

/// Mark the request as closed, abort `req.signal`, and fire `'close'` once.
pub(crate) fn close_incoming_message(handle: i64) {
    if let Some(first) = super::request_payload::latch_closed(handle) {
        if first {
            super::request_payload::close(handle);
        }
        return;
    }
    if super::request_payload::is_request(handle) {
        match message_mut(handle) {
            Some(im) if !im.close_emitted => im.close_emitted = true,
            _ => return,
        }
        super::request_payload::close(handle);
        return;
    }
    let close_listeners;
    if let Some(im) = message_mut(handle) {
        if im.close_emitted {
            return;
        }
        im.close_emitted = true;
        close_listeners = im.listeners.get("close").cloned().unwrap_or_default();
        abort_signal(im);
    } else {
        return;
    }
    emit_no_arg_to_listeners(&close_listeners);
}

/// The server-attached request `req` names, closed and retired. A standalone
/// `new IncomingMessage()` belongs to no exchange and is left alone.
pub(crate) fn end_server_request(req: f64) {
    let handle = (req.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64;
    if !super::request_payload::is_lean(handle) && !message(handle).is_some_and(|im| !im.standalone)
    {
        return;
    }
    close_incoming_message(handle);
    retire_incoming_message(handle);
}

/// End the request's exchange: it reads as ended and destroyed, drops its
/// listeners and buffered body, and is parked: a full trace marks its edges
/// only through a word naming it and drops it once none does (Node keeps
/// `req` usable for as long as it is held).
pub(crate) fn retire_incoming_message(handle: i64) {
    if super::request_payload::is_lean(handle) {
        return;
    }
    if super::request_payload::is_request(handle) {
        // node's fields live on the object; only the native buffers go.
        if let Some(im) = message_mut(handle) {
            im.retired = true;
            im.body_bytes = Vec::new();
        }
        return;
    }
    if let Some(im) = message_mut(handle) {
        if std::mem::replace(&mut im.retired, true) {
            return;
        }
        im.destroyed = true;
        if !im.aborted {
            im.complete = true;
            im.end_emitted = true;
        }
        im.listeners = HashMap::new();
        im.body_bytes = Vec::new();
    } else {
        perry_ffi::drop_handle(handle);
        return;
    }
    perry_ffi::park_reclaimable_ffi(handle, &SERVER_REQUEST_PAYLOADS);
}

/// The ffi payload map as the owner of retired server requests.
struct ServerRequestPayloads;

static SERVER_REQUEST_PAYLOADS: ServerRequestPayloads = ServerRequestPayloads;

impl perry_ffi::handle_lifecycle::ParkedPayloadOwner for ServerRequestPayloads {
    fn release(&self, identity: perry_ffi::NativeRegistrationIdentity) {
        // Strings, vectors and closure addresses: dropping runs no JS.
        drop(perry_ffi::release_reclaimed_payload(identity));
    }

    /// The slots `scan_http_server_roots` visits for a live request.
    fn edges(&self, id: perry_ffi::Handle, out: &mut Vec<u64>) {
        out.extend(perry_ffi::native_handle_props(id));
        let _ = perry_ffi::with_handle::<IncomingMessage, _, _>(id, |im| {
            out.extend([im.signal_controller.to_bits(), im.signal.to_bits()]);
            if im.owner_agent == perry_ffi::agent_post::current_agent() {
                out.push(im.socket_value.to_bits());
            }
            for &cb in im.listeners.values().flatten() {
                if cb > 0 {
                    out.push(JsValue::from_object_ptr(cb as usize as *mut u8).bits());
                }
            }
        });
    }
}

// ============================================================================
// Allocation helper used by server.rs
// ============================================================================

/// Allocate a fresh `IncomingMessage` and return its handle id.
pub(crate) fn alloc_incoming_message(im: IncomingMessage) -> i64 {
    register_handle(im)
}

/// Record only that the response wrote at least one byte. The req/res facade
/// does not currently share the transport's exact byte counter, so this is a
/// deliberate nonzero approximation rather than Node's precise total.
pub(crate) fn mark_connection_written(handle: i64) {
    if super::request_payload::is_lean(handle) {
        return;
    }
    if let Some(message) = message_mut(handle) {
        message.connection_bytes_written = message.connection_bytes_written.max(1);
    }
}

pub(crate) fn incoming_peer_certificate_json(handle: i64) -> *mut StringHeader {
    let value = message(handle)
        .and_then(|message| message.peer_certificate_cn.clone())
        .map(|cn| serde_json::json!({"subject": {"CN": cn}}))
        .unwrap_or_else(|| serde_json::json!({}));
    alloc_string(&value.to_string()).as_raw()
}

/// Re-NaN-box a handle through the canonical pointer constructor: a heap
/// payload object keeps `POINTER_TAG`, a registry id takes `HANDLE_TAG`.
pub(crate) fn handle_to_pointer_f64(handle: i64) -> f64 {
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}

// ============================================================================
// #4904: standalone `new http.IncomingMessage(socket)` support
// ============================================================================

// `new http.IncomingMessage(socket)`: a message attached to no connection,
// born on the request layout under `IncomingMessage.prototype`; node's
// constructor fills its slots (`socket` / `connection` = the argument
// verbatim, the parse-state fields empty). After Readable initialization it
// compares the socket's highWaterMark with the one on the new stream state.
perry_ffi::realm_decl! {
    "node:http.IncomingMessage", effects = {
        reads(field(arg(0), readableHighWaterMark));
        identity(field(arg(0), readableHighWaterMark));
        identity(field(field(result, _readableState), highWaterMark));
        returns(born(INCOMING_MESSAGE, proto = "node:http.IncomingMessage.prototype"))
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_incoming_message_standalone_new(socket: f64) -> i64 {
    let im = standalone_message();
    let message = unsafe { super::request_payload::standalone(im, socket) };
    (message.to_bits() & super::types::PTR_MASK) as i64
}

/// The message state of a request no connection made
/// (`new IncomingMessage(socket)`, `super(socket)`).
pub(crate) fn standalone_message() -> IncomingMessage {
    crate::server::ensure_gc_scanner_registered();
    let mut im = IncomingMessage::new(
        String::new(),
        String::new(),
        HashMap::new(),
        Vec::new(),
        Vec::new(),
        String::new(),
        0,
    );
    im.standalone = true;
    im
}

/// `req.socket` / `req.connection` read override. `None` means the request
/// is server-attached and untouched — dispatch falls back to the legacy
/// self-pointer placeholder.
pub(crate) fn incoming_socket_override(handle: i64) -> Option<f64> {
    message(handle).and_then(|im| {
        if im.standalone || im.socket_overridden {
            Some(im.socket_value)
        } else {
            None
        }
    })
}

/// `req.socket = v` / `req.connection = v`. Node's `connection` accessor
/// writes `this.socket`, so both aliases land on the same slot.
pub(crate) fn incoming_socket_assign(handle: i64, value: f64) -> bool {
    if let Some(im) = message_mut(handle) {
        im.socket_value = value;
        im.socket_overridden = true;
        true
    } else {
        false
    }
}

/// Header-field classification mirroring Node's `matchKnownFields`
/// (lib/_http_incoming.js): the flag drives `_addHeaderLine` dedupe/merge.
enum HeaderFieldKind {
    /// Known single-value field — duplicate lines are dropped (first wins).
    Single,
    /// `', '`-joined list (known list fields and every unknown field).
    List,
    /// `Cookie` — joined with `'; '`.
    Cookie,
    /// `Set-Cookie` — accumulates an array.
    SetCookie,
}

fn match_known_fields(field: &str) -> (HeaderFieldKind, String) {
    // Node first tries an exact match against the canonical and all-lowercase
    // spellings, then retries fully lowercased — observably identical to
    // lowercasing up front and matching the lowercase table.
    let lower = field.to_lowercase();
    let kind = match lower.as_str() {
        "age"
        | "host"
        | "from"
        | "etag"
        | "server"
        | "referer"
        | "expires"
        | "location"
        | "user-agent"
        | "retry-after"
        | "content-type"
        | "max-forwards"
        | "authorization"
        | "last-modified"
        | "content-length"
        | "if-modified-since"
        | "proxy-authorization"
        | "if-unmodified-since" => HeaderFieldKind::Single,
        "set-cookie" => HeaderFieldKind::SetCookie,
        "cookie" => HeaderFieldKind::Cookie,
        // Known list fields ("date", "vary", "origin", "expect", "accept",
        // "upgrade", "if-match", "connection", "cache-control",
        // "if-none-match", "accept-encoding", "accept-language",
        // "x-forwarded-for", "content-encoding", "x-forwarded-host",
        // "transfer-encoding", "x-forwarded-proto") and every unknown field
        // share the same ', '-join behavior.
        _ => HeaderFieldKind::List,
    };
    (kind, lower)
}

/// Stringify a JS value the way `'' + value` would inside Node's
/// `dest[field] += ', ' + value` merge.
fn header_value_to_string(value: f64) -> String {
    let v = JsValue::from_bits(value.to_bits());
    if v.is_undefined() {
        return "undefined".to_string();
    }
    if v.is_null() {
        return "null".to_string();
    }
    jsvalue_to_owned_string(value).unwrap_or_default()
}

/// Node's `IncomingMessage.prototype._addHeaderLine(field, value, dest)` —
/// internal-by-convention API exercised directly by Node's own tests and by
/// userland HTTP shims (#4904). Mutates `dest` in place per the
/// `matchKnownFields` flag.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_im_add_header_line(
    _handle: i64,
    field: f64,
    value: f64,
    dest: f64,
) {
    unsafe {
        unsafe extern "C" {
            fn js_object_get_field_by_name(
                obj: *const perry_ffi::ObjectHeader,
                key: *const StringHeader,
            ) -> JsValue;
            fn js_object_set_field_by_name(
                obj: *mut perry_ffi::ObjectHeader,
                key: *const StringHeader,
                value: f64,
            );
        }
        if !JsValue::from_bits(dest.to_bits()).is_pointer() {
            return;
        }
        let dest_ptr = (dest.to_bits() & PTR_MASK) as *mut perry_ffi::ObjectHeader;
        let field_name = jsvalue_to_owned_string(field).unwrap_or_default();
        let (kind, name) = match_known_fields(&field_name);
        let key = alloc_string(&name);
        let existing = js_object_get_field_by_name(dest_ptr as *const _, key.as_raw());
        let existing_f64 = f64::from_bits(existing.bits());
        match kind {
            HeaderFieldKind::List | HeaderFieldKind::Cookie => {
                let existing_js = JsValue::from_bits(existing.bits());
                if existing_js.is_string() || existing_js.is_short_string() {
                    let sep = if matches!(kind, HeaderFieldKind::Cookie) {
                        "; "
                    } else {
                        ", "
                    };
                    let merged = format!(
                        "{}{}{}",
                        jsvalue_to_owned_string(existing_f64).unwrap_or_default(),
                        sep,
                        header_value_to_string(value),
                    );
                    let merged_str = alloc_string(&merged);
                    js_object_set_field_by_name(
                        dest_ptr,
                        key.as_raw(),
                        f64::from_bits(STRING_TAG | (merged_str.as_raw() as u64 & PTR_MASK)),
                    );
                } else {
                    js_object_set_field_by_name(dest_ptr, key.as_raw(), value);
                }
            }
            HeaderFieldKind::SetCookie => {
                if JsValue::from_bits(existing.bits()).is_undefined() {
                    let mut arr = perry_ffi::js_array_alloc(1);
                    arr = perry_ffi::js_array_push(arr, JsValue::from_bits(value.to_bits()));
                    js_object_set_field_by_name(
                        dest_ptr,
                        key.as_raw(),
                        f64::from_bits(JsValue::from_object_ptr(arr as *mut _).bits()),
                    );
                } else if JsValue::from_bits(existing.bits()).is_pointer() {
                    let arr = (existing.bits() & PTR_MASK) as *mut perry_ffi::ArrayHeader;
                    let new_arr =
                        perry_ffi::js_array_push(arr, JsValue::from_bits(value.to_bits()));
                    if new_arr != arr {
                        js_object_set_field_by_name(
                            dest_ptr,
                            key.as_raw(),
                            f64::from_bits(JsValue::from_object_ptr(new_arr as *mut _).bits()),
                        );
                    }
                }
            }
            HeaderFieldKind::Single => {
                if JsValue::from_bits(existing.bits()).is_undefined() {
                    js_object_set_field_by_name(dest_ptr, key.as_raw(), value);
                }
            }
        }
    }
}

pub(crate) fn _force_jsvalue_link(v: f64) -> Option<String> {
    jsvalue_to_owned_string(v)
}

pub(crate) fn _force_jsvalue_extract(v: f64) -> bool {
    JsValue::from_bits(v.to_bits()).is_pointer()
}

#[cfg(test)]
mod add_header_line_tests {
    use super::*;

    fn kind(field: &str) -> (u8, String) {
        let (k, name) = match_known_fields(field);
        let tag = match k {
            HeaderFieldKind::Single => 0,
            HeaderFieldKind::List => 1,
            HeaderFieldKind::Cookie => 2,
            HeaderFieldKind::SetCookie => 3,
        };
        (tag, name)
    }

    #[test]
    fn known_single_value_fields_classify_and_lowercase() {
        // First-wins fields from Node's matchKnownFields — including the
        // odd-cased spellings the lowercase retry handles ('Etag' is neither
        // the canonical 'ETag' nor all-lowercase).
        for f in [
            "Content-Type",
            "content-type",
            "Etag",
            "User-Agent",
            "If-Modified-Since",
            "Proxy-Authorization",
            "Max-Forwards",
            "Retry-After",
            "Last-Modified",
            "Host",
            "Age",
            "Expires",
            "Server",
            "Location",
            "Referer",
            "Authorization",
            "If-Unmodified-Since",
        ] {
            let (tag, name) = kind(f);
            assert_eq!(tag, 0, "{f} should be single-valued");
            assert_eq!(name, f.to_lowercase());
        }
    }

    #[test]
    fn list_fields_and_unknown_fields_join() {
        for f in [
            "Date",
            "Connection",
            "Transfer-Encoding",
            "Cache-Control",
            "Form",
            "X-Totally-Custom",
            "",
        ] {
            let (tag, name) = kind(f);
            assert_eq!(tag, 1, "{f} should be ', '-joined");
            assert_eq!(name, f.to_lowercase());
        }
    }

    #[test]
    fn cookie_kinds() {
        assert_eq!(kind("Cookie"), (2, "cookie".to_string()));
        assert_eq!(kind("Set-Cookie"), (3, "set-cookie".to_string()));
        assert_eq!(kind("set-cookie"), (3, "set-cookie".to_string()));
    }

    #[test]
    fn combined_headers_adds_http2_pseudo_headers_without_overwriting_raw_values() {
        let raw = vec![("X-Test".to_string(), "raw".to_string())];
        let supplemental = HashMap::from([
            (":method".to_string(), "GET".to_string()),
            (":path".to_string(), "/probe?x=1".to_string()),
            ("x-test".to_string(), "supplemental".to_string()),
        ]);
        let parsed: serde_json::Value =
            serde_json::from_str(&combined_headers_json(&raw, Some(&supplemental))).unwrap();
        assert_eq!(parsed["x-test"], "raw");
        assert_eq!(parsed[":method"], "GET");
        assert_eq!(parsed[":path"], "/probe?x=1");
    }

    /// The runtime and the http module as a program that imports it has
    /// them: the constructor bag the birth reads is installed.
    fn standalone_fixture() {
        crate::test_runtime::initialize();
        unsafe { crate::server::native_dispatch::js_ext_http_nm_install() };
    }

    #[test]
    fn standalone_socket_assignment_aliases() {
        // `new http.IncomingMessage(s)` is born with the argument verbatim
        // on `socket`; `req.connection = v` then reads back through both
        // `socket` and `connection` (#4904).
        standalone_fixture();
        let handle = js_node_http_incoming_message_standalone_new(1.5);
        let req = super::super::request_payload::value(handle);
        unsafe {
            assert_eq!(perry_ffi::runtime_get(req, b"socket"), 1.5);
            perry_ffi::runtime_set(req, b"connection", 1234.5);
            assert_eq!(perry_ffi::runtime_get(req, b"socket"), 1234.5);
            assert_eq!(perry_ffi::runtime_get(req, b"connection"), 1234.5);
        }
    }

    #[test]
    fn standalone_destroy_is_the_streams_destroy() {
        // The standalone request is a Readable on its layout: `destroy()`
        // is the stream's (its `close` comes on the next tick, as in node)
        // and a second call changes nothing.
        standalone_fixture();
        let handle = js_node_http_incoming_message_standalone_new(f64::from_bits(
            crate::server::types::TAG_UNDEFINED,
        ));
        js_node_http_im_destroy(handle);
        assert_eq!(js_node_http_im_destroyed(handle), 1);
        js_node_http_im_destroy(handle);
        assert_eq!(js_node_http_im_destroyed(handle), 1);
    }
}
