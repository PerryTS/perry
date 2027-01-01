//! `IncomingMessage` — the Node.js Readable stream returned to a
//! `(req, res) => …` server handler. What came of the body before the handler
//! ran is one chunk: [`arrive_body`] and [`arrive_end`] hand it over once the
//! listeners of the request have run. The rest of an open HTTP/2 body follows
//! through [`arrive_data`]. From there an HTTP/2 request is node's `Readable`,
//! function by function (`lib/internal/streams/readable.js`).

use std::collections::{BTreeMap, HashMap};

use perry_ffi::{
    JsClosure, JsValue, RawClosureHeader, StringHeader, alloc_string, register_handle,
};

use crate::response_headers::is_single_value_header;
use crate::server::http2_server::client_stream::READ_AHEAD;
use crate::server::http2_server::stream_state::Transport;
use crate::server::types::{PTR_MASK, STRING_TAG, jsvalue_to_owned_string, read_string_header};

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
    /// `setMaxListeners()` of an `http2` request.
    pub(crate) max_listeners: f64,
    /// The body that came and was not dropped as read yet.
    pub body_bytes: Vec<u8>,
    /// The body was still arriving when the handler was dispatched: its
    /// connection pushes the rest as it is decoded.
    pub(crate) body_open: bool,
    /// How the stream of an open body ended before the program had the request.
    pub(crate) cut: Option<Transport>,
    /// True once `'end'` has been emitted (or would have been —
    /// on a 0-listener request, body is implicitly complete).
    pub complete: bool,
    /// True once `.destroy()` has been called.
    pub destroyed: bool,
    /// What an HTTP/2 request was destroyed with, or `undefined`.
    pub(crate) error: f64,
    /// True if the underlying connection was aborted by the client.
    pub aborted: bool,
    /// Socket-info accessors (`req.socket.remoteAddress`, etc.).
    pub remote_address: String,
    pub remote_port: u16,
    /// Event-name → list of registered listener closure pointers.
    pub listeners: HashMap<String, Vec<i64>>,
    /// The rest of the body is discarded, or a heap request's reader took it.
    pub data_emitted: bool,
    /// The body reached the stream ([`arrive_body`]). Until then `read()` finds
    /// nothing, as in Node, where it comes after the request's own event.
    pub(crate) arrived: bool,
    /// The end of the body reached the stream ([`arrive_end`]).
    pub(crate) ended: bool,
    /// An HTTP/2 request that ended with its head. Its stream has ended before
    /// the program hears of it.
    pub(crate) bodyless: bool,
    /// The body decoded by `setEncoding()`, as UTF-16LE: `read(size)` counts
    /// its characters.
    text: Option<Vec<u8>>,
    undecoded: Vec<u8>,
    /// How many bytes of `text`, or else of `body_bytes`, were read.
    read_at: usize,
    /// The most that a `read(size)` waits for.
    wanted: usize,
    /// `read()` ran. Node's compat request takes nothing from its stream
    /// before that; `waiting` is what came until then.
    pub(crate) pulled: bool,
    waiting: Vec<fn(i64)>,
    /// Node's `readableFlowing`: `None` until something chooses.
    pub(crate) flowing: Option<bool>,
    /// `pause()` was the last word.
    paused: bool,
    readable_listening: bool,
    need_readable: bool,
    emitted_readable: bool,
    /// Nobody listened when the body ended: a later `'readable'` listener still
    /// gets that event.
    pub(crate) end_unseen: bool,
    resume_scheduled: bool,
    end_scheduled: bool,
    /// The server `Http2Stream` that reads this request, or zero.
    pub(crate) h2_stream: i64,
    /// The compat request that reads this one, the copy of a stream, or zero.
    pub(crate) feeds: i64,
    /// The response of an HTTP/2 request, which has the timer of
    /// `setTimeout()`, or zero.
    pub(crate) h2_response: i64,
    /// True once `'end'` has fired.
    pub end_emitted: bool,
    /// Encoding requested through `req.setEncoding(enc)`. `None`
    /// preserves Node's default Buffer chunks.
    pub encoding: Option<String>,
    /// Trailers placeholder — Node populates after `'end'`. We hand
    /// back an empty object until trailing-headers support lands.
    pub trailers: HashMap<String, String>,
    /// The trailers of an HTTP/1 request that waits for its delivery.
    pub(crate) raw_trailers: Vec<(String, String)>,
    /// Lazily-created AbortController/AbortSignal pair backing
    /// `req.signal`.
    pub signal_controller: f64,
    pub signal: f64,
    /// True once `'close'` has fired.
    pub close_emitted: bool,
    /// `closed` of a compat request, which its own `destroy()` alone sets.
    pub(crate) closed: bool,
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
            max_listeners: 10.0,
            body_bytes: body,
            body_open: false,
            cut: None,
            complete: false,
            destroyed: false,
            error: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            aborted: false,
            remote_address,
            remote_port,
            listeners: HashMap::new(),
            data_emitted: false,
            arrived: true,
            ended: true,
            bodyless: false,
            text: None,
            undecoded: Vec::new(),
            read_at: 0,
            wanted: 0,
            pulled: false,
            waiting: Vec::new(),
            flowing: None,
            paused: false,
            readable_listening: false,
            need_readable: false,
            emitted_readable: false,
            end_unseen: false,
            resume_scheduled: false,
            end_scheduled: false,
            h2_stream: 0,
            feeds: 0,
            h2_response: 0,
            end_emitted: false,
            encoding: None,
            trailers: HashMap::new(),
            raw_trailers: Vec::new(),
            signal_controller: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            signal: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            close_emitted: false,
            closed: false,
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
        copy.ended = self.ended;
        copy.bodyless = self.bodyless;
        copy
    }

    fn has_listeners(&self, event: &str) -> bool {
        self.listeners.get(event).is_some_and(|ls| !ls.is_empty())
    }

    /// What `read()` takes from, and the bytes of one unit of its size.
    fn buffer(&self) -> (&[u8], usize) {
        match &self.text {
            Some(text) => (text, 2),
            None => (&self.body_bytes, 1),
        }
    }

    /// Node's `readableLength`.
    fn unread(&self) -> usize {
        if !self.arrived || self.data_emitted {
            return 0;
        }
        let (bytes, unit) = self.buffer();
        bytes.len().saturating_sub(self.read_at) / unit
    }

    /// Take the next `units` as a Buffer, or a string after `setEncoding()`.
    fn take(&mut self, units: usize) -> f64 {
        const UTF16LE: Option<&str> = Some("utf16le");
        let (bytes, unit) = self.buffer();
        let end = self.read_at + units * unit;
        let encoding = self.text.as_ref().and(UTF16LE);
        let chunk = crate::client_surface::body_chunk_value(&bytes[self.read_at..end], encoding);
        self.read_at = end;
        chunk
    }

    /// Decode what is not read yet. Text stays as it was first decoded, and an
    /// unfinished character waits for [`Self::decode_end`].
    fn decode(&mut self) {
        let Some(encoding) = self.encoding.as_deref().filter(|_| self.unread() > 0) else {
            return;
        };
        if self.text.is_some() {
            self.undecoded.clear();
            return;
        }
        let rest = &self.body_bytes[self.read_at..];
        let ready =
            crate::client_surface::take_decodable(&mut self.undecoded, rest, encoding, false);
        self.text = Some(utf16le(&ready, encoding));
        self.read_at = 0;
    }

    /// Nothing more comes: decode what waited.
    fn decode_end(&mut self) {
        if let (Some(text), Some(encoding)) = (&mut self.text, self.encoding.as_deref()) {
            let rest =
                crate::client_surface::take_decodable(&mut self.undecoded, &[], encoding, true);
            if !rest.is_empty() {
                text.extend(utf16le(&rest, encoding));
            }
        }
    }

    /// Whether a stream with a window goes on receiving: its reader has less
    /// than `ahead` bytes, or less than a `read(size)` asked for.
    pub(crate) fn wants_more(&self, ahead: usize) -> bool {
        self.unread_bytes() < ahead || self.unread() < self.wanted
    }

    fn unread_bytes(&self) -> usize {
        self.buffer().0.len() - self.read_at
    }

    /// Append what came of a body that arrives in pieces.
    fn push_data(&mut self, bytes: &[u8]) {
        const COMPACT: usize = 64 * 1024;
        let read = self.read_at;
        if read > 0 && (self.unread_bytes() == 0 || read >= COMPACT) {
            self.text
                .as_mut()
                .unwrap_or(&mut self.body_bytes)
                .drain(..read);
            self.read_at = 0;
        }
        match (&mut self.text, self.encoding.as_deref()) {
            (Some(text), Some(encoding)) => {
                let ready = crate::client_surface::take_decodable(
                    &mut self.undecoded,
                    bytes,
                    encoding,
                    false,
                );
                if !ready.is_empty() {
                    text.extend(utf16le(&ready, encoding));
                }
            }
            _ => {
                self.body_bytes.extend_from_slice(bytes);
                self.decode();
                if self.text.is_some() {
                    self.body_bytes = Vec::new();
                }
            }
        }
    }

    /// Whether nothing asked for the body yet.
    pub(crate) fn is_untouched(&self) -> bool {
        !self.pulled && self.flowing.is_none()
    }

    /// Whether another reader, its stream, holds the body until this one asks.
    fn pulls(&self) -> bool {
        self.http2_compat && self.h2_stream == 0 && !self.pulled
    }
}

unsafe extern "C" {
    fn js_abort_controller_new() -> *mut perry_ffi::ObjectHeader;
    fn js_abort_controller_signal(
        controller: *mut perry_ffi::ObjectHeader,
    ) -> *mut perry_ffi::ObjectHeader;
    fn js_abort_controller_abort(controller: *mut perry_ffi::ObjectHeader);
}

/// `bytes` of whole characters in `encoding`, as UTF-16LE.
fn utf16le(bytes: &[u8], encoding: &str) -> Vec<u8> {
    let scope = perry_ffi::TransientRootScope::enter();
    let text = crate::client_surface::body_chunk_value(bytes, Some(encoding));
    let text = scope.root_nanbox(text);
    let name = JsValue::from_string_ptr(alloc_string("utf16le").as_raw());
    let name = f64::from_bits(name.bits());
    crate::client_incoming_read::unshift_bytes(text.get(), name).unwrap_or_default()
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
    if minor { minor_v } else { major }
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

/// `req.rawTrailers` — flat trailer list.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_raw_trailers_json(handle: i64) -> *mut StringHeader {
    let flat: Vec<&str> = message(handle)
        .into_iter()
        .flat_map(|im| &im.raw_trailers)
        .flat_map(|(name, value)| [name.as_str(), value.as_str()])
        .collect();
    let s = serde_json::to_string(&flat).unwrap_or_else(|_| "[]".to_string());
    alloc_string(&s).as_raw()
}

/// The trailers of an HTTP/2 request, for `reader` or the compat request that
/// it feeds.
pub(crate) fn set_trailers(reader: i64, block: &[(String, String)]) {
    let feeds = message(reader).map_or(0, |im| im.feeds);
    let Some(im) = message_mut(if feeds != 0 { feeds } else { reader }) else {
        return;
    };
    im.raw_trailers = block.to_vec();
    for (name, value) in block {
        let known = im.trailers.entry(name.clone()).or_default();
        if !known.is_empty() {
            known.push_str(", ");
        }
        known.push_str(value);
    }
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
        let paused = im.flowing.replace(false) == Some(false);
        im.paused = true;
        if let Some(source) = source_of(im).filter(|_| !paused) {
            js_node_http_im_pause(source);
        }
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
    let Some(im) = message_mut(handle) else {
        return;
    };
    im.paused = false;
    if im.flowing == Some(true) {
        return;
    }
    im.flowing = Some(!im.readable_listening);
    if !std::mem::replace(&mut im.resume_scheduled, true) {
        next_tick(handle, resume_turn);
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

/// `message.destroy([error[, callback]])`: destroy a request handle, or the
/// transport behind an accepted socket. Returns the message.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_destroy(handle: i64, error: f64, callback: f64) -> f64 {
    let args = [error, callback];
    if let Some(message) = crate::server::request_payload::call(handle, b"destroy", &args) {
        return message;
    }
    if crate::client_surface::js_http_is_incoming_message(handle) != 0 {
        let error = perry_ffi::JsValue::from_bits(error.to_bits());
        let error = (!error.is_undefined() && !error.is_null()).then(|| error.to_abi());
        // SAFETY: `handle` is a live client IncomingMessage (checked above).
        return unsafe { crate::client_incoming_read::destroy(handle, error, callback) };
    }
    if message(handle).is_some_and(|im| im.http2_compat) {
        let error = Some(error).filter(|error| super::http2_server::server_stream::truthy(*error));
        destroy_compat(handle, error, callback);
        return handle_to_pointer_f64(handle);
    }
    let message = handle_to_pointer_f64(handle);
    let socket = if let Some(im) = message_mut(handle) {
        im.destroyed = true;
        im.socket_value
    } else {
        return message;
    };
    let socket = perry_ext_net::native_transport::RootedSocket::new(socket);
    if perry_ext_net::native_transport::socket_link(socket.value()).is_ok() {
        perry_ext_net::native_transport::destroy(socket.value());
    }
    close_incoming_message(handle);
    message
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
        let closure = perry_ffi::alloc_closure(info, 3);
        unsafe {
            perry_ffi::set_closure_capture_f64(closure, 0, dest.get());
            perry_ffi::set_closure_capture_f64(closure, 1, handle_to_pointer_f64(handle));
            perry_ffi::set_closure_capture_f64(closure, PIPE_WAITS, 0.0);
        }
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
    js_node_http_im_resume(handle);
    dest.get()
}

/// The capture of [`pipe_write`] that says its `'drain'` is awaited.
const PIPE_WAITS: u32 = 2;

unsafe extern "C" fn pipe_write(
    closure: *const RawClosureHeader,
    _: perry_ffi::JsThis,
    chunk: f64,
) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let write = scope.root_addr(closure as i64);
    let write = || write.get() as *mut RawClosureHeader;
    unsafe {
        let dest = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let below = crate::client_events::forward_pipe_write_value(dest.get(), chunk);
        if below.to_bits() == crate::server::types::TAG_FALSE {
            let source = perry_ffi::closure_capture_f64(write(), 1);
            js_node_http_im_pause((source.to_bits() & PTR_MASK) as i64);
            if perry_ffi::closure_capture_f64(write(), PIPE_WAITS) == 0.0 {
                perry_ffi::set_closure_capture_f64(write(), PIPE_WAITS, 1.0);
                let info =
                    perry_ffi::js_function_info!(pipe_drain, 0; with_flags(perry_ffi::FN_BUILTIN));
                let drain = scope.root_addr(perry_ffi::alloc_closure(info, 1) as i64);
                perry_ffi::set_closure_capture_f64(
                    drain.get() as *mut RawClosureHeader,
                    0,
                    handle_to_pointer_f64(write() as i64),
                );
                crate::client_events::once_pipe_drain(
                    dest.get(),
                    handle_to_pointer_f64(drain.get()),
                );
            }
        }
    }
    f64::from_bits(crate::server::types::TAG_UNDEFINED)
}

unsafe extern "C" fn pipe_drain(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    unsafe {
        let write = perry_ffi::closure_capture_f64(closure, 0).to_bits() & PTR_MASK;
        let write = write as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(write, PIPE_WAITS, 0.0);
        let source = perry_ffi::closure_capture_f64(write, 1);
        js_node_http_im_resume((source.to_bits() & PTR_MASK) as i64);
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
            "data" if im.flowing != Some(false) => js_node_http_im_resume(handle),
            "readable" if !im.end_emitted && !im.readable_listening => {
                im.readable_listening = true;
                im.need_readable = true;
                im.flowing = Some(false);
                im.emitted_readable = false;
                if im.unread() > 0 {
                    emit_readable(handle);
                } else {
                    if std::mem::take(&mut im.end_unseen) {
                        emit_readable(handle);
                    }
                    next_tick(handle, |handle| {
                        read(handle, 0.0);
                    });
                }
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
    if event == "readable" {
        next_tick(handle, |handle| {
            let Some(im) = message_mut(handle) else {
                return;
            };
            im.readable_listening = im.has_listeners("readable");
            if im.resume_scheduled && !im.paused {
                im.flowing = Some(true);
            } else if im.has_listeners("data") {
                js_node_http_im_resume(handle);
            } else if !im.readable_listening {
                im.flowing = None;
            }
        });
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

/// The listeners of a stream are in its object. Its message has one entry, 0,
/// for all of an event, which [`emit_event`] replaces with them.
pub(crate) fn follow_stream(handle: i64, event: &str, added: bool, listens: bool) {
    if added {
        if let Some(im) = message_mut(handle) {
            remove_from(&mut im.listeners, event, 0);
        }
        let name = perry_ffi::alloc_string(event);
        // SAFETY: a live name; 0 calls nothing.
        unsafe { js_node_http_im_on(handle, name.as_raw(), 0) };
    } else if !listens {
        remove_listener(handle, event, 0);
    }
}

/// `req.prependOnceListener(event, cb)`, after `once` appended it.
pub(crate) fn move_last_listener_first(handle: i64, event: &str) {
    let listeners = message_mut(handle).and_then(|im| im.listeners.get_mut(event));
    if let Some(listeners) = listeners.filter(|listeners| !listeners.is_empty()) {
        listeners.rotate_right(1);
    }
}

/// The callback a [`create_im_once_wrapper`] closure stands for.
pub(crate) fn once_target(listener: i64) -> Option<i64> {
    let closure = listener as *const RawClosureHeader;
    // SAFETY: A listener is a live closure: the scanner of the request's
    // listeners keeps it.
    unsafe {
        (!closure.is_null() && std::ptr::eq((*closure).info, &IM_ONCE_WRAPPER_INFO))
            .then(|| (perry_ffi::closure_capture_f64(closure, 2).to_bits() & PTR_MASK) as i64)
    }
}

/// `listener` as `rawListeners()` shows it: a [`create_im_once_wrapper`] has the
/// callback of the program as its `listener`.
pub(crate) fn raw_listener(listener: i64) -> f64 {
    let Some(target) = once_target(listener) else {
        return handle_to_pointer_f64(listener);
    };
    let scope = perry_ffi::TransientRootScope::enter();
    let listener = scope.root_nanbox(handle_to_pointer_f64(listener));
    // SAFETY: both are live closures.
    unsafe { perry_ffi::runtime_set(listener.get(), b"listener", handle_to_pointer_f64(target)) };
    listener.get()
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

/// A `once` listener of a server request or an HTTP/2 object: a closure that
/// removes itself from the listener list, then calls the user callback with
/// the event's own arguments.
pub(crate) fn create_im_once_wrapper(handle: i64, event: &str, callback: i64) -> i64 {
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

/// Where a request keeps the `setTimeout()` callbacks of a server that made no
/// `Http2Stream`, whose own `'timeout'` listeners they are in Node.
pub(crate) const STREAM_TIMEOUT: &str = "stream timeout";

static IM_ONCE_WRAPPER_INFO: perry_ffi::JsFunctionInfo =
    perry_ffi::JsFunctionInfo::of(im_once_wrapper as perry_ffi::JsBody1).with_rest(0);

extern "C" fn im_once_wrapper(
    closure: *const RawClosureHeader,
    this: perry_ffi::JsThis,
    rest: f64,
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
        let rest = scope.root_nanbox(rest);
        // The emitter of `http2` also tells the program.
        let removed = crate::server::http2_server::emitter::remove(handle, &event, wrapper)
            || remove_listener(handle, &event, wrapper)
            || crate::server::server_emitter::remove_raw(handle, &event, wrapper);
        let callback = callback.get();
        let this = perry_ffi::JsThis::from_f64(this.get());
        if !removed || callback == 0 {
            return undefined;
        }
        let callback = JsClosure::from_raw(callback as *const RawClosureHeader);
        if callback.is_null() {
            return undefined;
        }
        let array = JsValue::from_bits(rest.get().to_bits()).as_pointer::<perry_ffi::ArrayHeader>();
        let count = if array.is_null() { 0 } else { (*array).length };
        let args: Vec<f64> = (0..count)
            .map(|index| f64::from_bits(perry_ffi::js_array_get(array, index).bits()))
            .collect();
        callback.call_slice(this, &args)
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
        im.decode();
    }
    handle
}

/// `req.setTimeout(msecs[, callback])` of an HTTP/1 request. An HTTP/2 one sets
/// its response's timer (`server_stream::set_timeout`).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_set_timeout(handle: i64, msecs: f64, callback: i64) -> i64 {
    if let Some(v) = crate::server::request_payload::call(
        handle,
        b"setTimeout",
        &[msecs, crate::server::request_payload::closure_arg(callback)],
    ) {
        return (v.to_bits() & crate::server::request_payload::PTR_MASK) as i64;
    }
    if let Some(response) = timer_response(handle) {
        let callback = match callback {
            0 => f64::from_bits(crate::server::types::TAG_UNDEFINED),
            callback => object_value(callback as usize as *mut u8),
        };
        crate::server::http2_server::server_stream::set_timeout(response, &[msecs, callback]);
    }
    handle
}

/// The response whose timer `setTimeout()` of an HTTP/2 request sets.
pub(crate) fn timer_response(request: i64) -> Option<i64> {
    let response = perry_ffi::get_handle::<IncomingMessage>(request)?.h2_response;
    (response != 0).then_some(response)
}

/// `req.read([size])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_im_read(handle: i64, size: f64) -> f64 {
    unsafe extern "C" {
        fn js_parse_int_value(value: f64, radix: f64) -> f64;
    }
    if let Some(v) = crate::server::request_payload::call(handle, b"read", &[size]) {
        return v;
    }
    if crate::client_surface::js_http_is_incoming_message(handle) != 0 {
        return crate::client_incoming_read::read(handle, size);
    }
    let value = JsValue::from_bits(size.to_bits());
    let size = if value.is_undefined() {
        f64::NAN
    } else if value.is_number() && value.to_number().fract() == 0.0 {
        value.to_number()
    } else {
        JsValue::from_bits(unsafe { js_parse_int_value(size, 10.0) }.to_bits()).to_number()
    };
    if size > (1u32 << 30) as f64 {
        perry_ffi::throw_with_code(
            &format!(
                "The value of \"size\" is out of range. It must be <= 1GiB. Received {}",
                crate::agent::format_received_number(size)
            ),
            "ERR_OUT_OF_RANGE",
            perry_ffi::ErrorKind::RangeError,
        );
    }
    read(handle, size)
}

/// Node's `Readable.prototype.read`, where `NaN` asks for everything.
fn read(handle: i64, size: f64) -> f64 {
    let null = f64::from_bits(crate::server::types::TAG_NULL);
    let Some(im) = message_mut(handle).filter(|im| !im.retired) else {
        return null;
    };
    if !im.ended && !std::mem::replace(&mut im.pulled, true) {
        for arrive in std::mem::take(&mut im.waiting) {
            next_tick(handle, arrive);
        }
        // Its `'data'` listener starts the stream.
        if let Some(source) = source_of(im)
            && message(source).is_some_and(|im| im.flowing != Some(false))
        {
            js_node_http_im_resume(source);
        }
    }
    if size != 0.0 {
        im.emitted_readable = false;
        im.end_unseen = false;
    }
    let length = im.unread();
    if size == 0.0 && im.need_readable && im.ended && length > 0 {
        emit_readable(handle);
        return null;
    }
    let units = if size <= 0.0 {
        0
    } else if size.is_nan() || (im.ended && size > length as f64) {
        length
    } else if size <= length as f64 {
        size as usize
    } else {
        0
    };
    if units == 0 {
        if !im.ended {
            im.need_readable = true;
            im.wanted = im.wanted.max(size.max(0.0) as usize);
            if im.h2_stream != 0 {
                crate::server::http2_server::client_stream::grant(im.h2_stream);
            }
            draw(handle);
        } else if length == 0 {
            schedule_end(handle);
        }
        return null;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let chunk = scope.root_nanbox(im.take(units));
    im.wanted = 0;
    let stream = im.h2_stream;
    if units == length {
        if !im.ended {
            im.need_readable = true;
        } else if size != units as f64 {
            schedule_end(handle);
        }
    }
    if stream != 0 {
        crate::server::http2_server::client_stream::grant(stream);
    }
    draw(handle);
    if let Some(im) = message(handle).filter(|im| im.h2_stream == 0 || !is_silent(im)) {
        match message(im.feeds).filter(|reader| reader.pulled) {
            Some(reader) if reader.body_open => {
                let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
                let piece = crate::client_incoming_read::unshift_bytes(chunk.get(), undefined);
                feed(handle, im.feeds, &piece.unwrap_or_default());
            }
            Some(_) => arrive_body(im.feeds),
            None => {}
        }
        emit_event(handle, "data", || [chunk.get()]);
    }
    chunk.get()
}

/// `source`, the reader of a stream, gives a piece to its compat request, which
/// stops it when it has enough.
fn feed(source: i64, compat: i64, piece: &[u8]) {
    arrive_data(compat, piece);
    if message(compat).is_some_and(|reader| !reader.wants_more(READ_AHEAD)) {
        js_node_http_im_pause(source);
    }
}

/// Node's `_read` of a compat request: the stream that [`feed`] stopped goes on.
fn draw(handle: i64) {
    let short =
        |im: &&IncomingMessage| im.body_open && im.pulled && !im.ended && im.wants_more(READ_AHEAD);
    let source = message(handle).filter(short).and_then(source_of);
    let stopped = |source: &i64| message(*source).is_some_and(|im| im.flowing == Some(false));
    if let Some(source) = source.filter(stopped) {
        next_tick(source, resume_source);
    }
}

fn resume_source(source: i64) {
    js_node_http_im_resume(source);
}

/// What an iterator reads next. The body is here as a whole, so this cuts it
/// into the frames it came in at most, as Node gets them, and leaves a
/// surrogate pair together.
pub(crate) fn read_chunk(handle: i64) -> f64 {
    const FRAME: usize = 16384;
    let Some(im) = message_mut(handle).filter(|im| im.unread() > FRAME) else {
        return read(handle, f64::NAN);
    };
    let last = im.read_at + FRAME * 2 - 1;
    let splits = im
        .text
        .as_ref()
        .is_some_and(|text| (0xD8..0xDC).contains(&text[last]));
    read(handle, (FRAME - usize::from(splits)) as f64)
}

/// Node's `isReadableFinished` of a request without an error.
pub(crate) fn read_to_end(handle: i64) -> bool {
    message_mut(handle).is_some_and(|im| im.end_emitted || (im.ended && im.unread() == 0))
}

/// Node's `Readable.destroy()` of a compat request. Its stream goes on.
pub(crate) fn destroy_compat(handle: i64, error: Option<f64>, callback: f64) {
    let given = error.unwrap_or(f64::from_bits(crate::server::types::TAG_UNDEFINED));
    let Some(im) = message_mut(handle).filter(|im| !im.destroyed) else {
        return perry_ffi::call_destroy_callback(callback, true, given);
    };
    im.destroyed = true;
    im.error = error.unwrap_or(im.error);
    perry_ffi::call_destroy_callback(callback, false, given);
    next_tick(handle, |handle| {
        let Some(im) = message_mut(handle) else {
            return;
        };
        let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
        im.closed = true;
        let (error, this) = (im.error, handle_to_pointer_f64(handle));
        let listeners = im.listeners.get("error").cloned().unwrap_or_default();
        let uncaught = if error.to_bits() == undefined.to_bits() {
            None
        } else if listeners.is_empty() {
            Some(error)
        } else {
            crate::server::http2_server::emit_catching(this, &listeners, || [error])
        };
        if let Some(error) = uncaught {
            return perry_ext_net::native_transport::uncaught(error);
        }
        emit_event(handle, "close", || []);
    });
}

/// Node's `push(null)`: nothing more comes. What arrived can still be read, and
/// a body that did not arrive before is lost.
pub(crate) fn push_end(handle: i64) {
    let Some(im) = message_mut(handle).filter(|im| !im.ended && !im.retired) else {
        return;
    };
    im.ended = true;
    im.waiting.clear();
    im.decode_end();
    if im.pulled {
        im.need_readable = false;
        im.emitted_readable = true;
        readable_turn(handle);
    } else if im.flowing == Some(true) || im.need_readable {
        emit_readable(handle);
    } else {
        im.end_unseen = true;
    }
}

/// Emit `'aborted'` of a request, once, and return whether it has listeners.
pub(crate) fn abort(handle: i64) -> bool {
    let first = perry_ffi::get_handle_mut::<IncomingMessage>(handle)
        .is_some_and(|im| !im.close_emitted && !std::mem::replace(&mut im.aborted, true));
    first && emit_event(handle, "aborted", || [])
}

/// The transport closed the stream of `handle` without an error. Node lets the
/// program read what arrived, and discards it when nobody asked for it.
pub(crate) fn end_closed(handle: i64) {
    push_end(handle);
    let Some(im) = message_mut(handle) else {
        return;
    };
    // From here on its end closes the stream.
    im.bodyless = false;
    if !im.pulled && im.flowing.is_none() {
        js_node_http_im_resume(handle);
    } else {
        read(handle, 0.0);
    }
}

/// The reader of the stream that a compat request gets its body from.
fn source_of(im: &IncomingMessage) -> Option<i64> {
    let response = perry_ffi::get_handle::<super::response::ServerResponse>(im.h2_response)?;
    crate::server::http2_server::server_stream::own_request(response.h2_stream)
}

/// Node's `errored || closeEmitted`: no `'data'` and no `'end'` come any more.
fn is_silent(im: &IncomingMessage) -> bool {
    match im.h2_stream {
        0 => im.destroyed,
        stream => crate::server::http2_server::server_stream::is_silent(stream),
    }
}

// ============================================================================
// Internal helpers — listener invocation
// ============================================================================

/// The body of an HTTP/2 request reaches its stream, ahead of its end
/// ([`arrive_end`]).
pub(crate) fn arrive_body(handle: i64) {
    let Some(im) = arriving(handle, arrive_body).filter(|im| !im.arrived && !im.ended) else {
        return;
    };
    im.arrived = true;
    im.decode();
    if im.unread() == 0 {
        return;
    }
    let feeds = message(im.feeds).is_some_and(|reader| reader.pulled);
    if im.flowing == Some(true) && (feeds || im.has_listeners("data")) {
        read(handle, f64::NAN);
    } else if im.need_readable {
        emit_readable(handle);
    }
}

/// A piece of the body reaches the stream that reads it.
pub(crate) fn arrive_data(handle: i64, bytes: &[u8]) {
    let Some(im) = live(handle).filter(|im| !im.ended) else {
        return;
    };
    if crate::server::http2_server::server_stream::is_closed(im.h2_stream) {
        return;
    }
    let feeds = message(im.feeds).is_some_and(|reader| reader.pulled);
    let listens = im.has_listeners("data");
    if feeds && im.flowing == Some(true) && !listens && im.encoding.is_none() && im.unread() == 0 {
        // Nobody else reads it.
        return feed(handle, im.feeds, bytes);
    }
    im.push_data(bytes);
    if im.unread() == 0 {
        return;
    }
    if im.flowing == Some(true) && (feeds || listens) {
        read(handle, f64::NAN);
    } else if im.need_readable {
        emit_readable(handle);
    }
}

/// `copy` belongs to a stream made after the body of `request` came: it has
/// what nobody asked for yet.
pub(crate) fn catch_up(copy: i64, request: i64) {
    let Some(im) = message(request).filter(|im| !im.body_open) else {
        return;
    };
    let (came, taken, ended) = (im.waiting.clone(), im.arrived, im.ended);
    if came.is_empty()
        && taken
        && let Some(copy) = message_mut(copy)
    {
        copy.body_bytes = Vec::new();
        copy.arrived = true;
        (copy.ended, copy.end_emitted, copy.complete) = (ended, ended, ended);
    }
    for arrive in came {
        next_tick(copy, arrive);
    }
}

/// The end of the body reaches the stream.
pub(crate) fn arrive_end(handle: i64) {
    let Some(im) = arriving(handle, arrive_end).filter(|im| !im.ended) else {
        return;
    };
    im.ended = true;
    im.decode_end();
    im.need_readable = false;
    im.emitted_readable = true;
    let is_stream = im.h2_stream != 0;
    readable_turn(handle);
    if is_stream {
        read(handle, 0.0);
    }
}

/// The request `arrive` applies to now: not a heap one, which has its own
/// reader, nor one that emits nothing more or has not asked yet.
fn arriving(handle: i64, arrive: fn(i64)) -> Option<&'static mut IncomingMessage> {
    if super::request_payload::is_request(handle) {
        return None;
    }
    let im = live(handle)?;
    // Node's transport delivers nothing more to a closed stream: neither its
    // body nor, when it closed at its `'data'`, the end.
    if crate::server::http2_server::server_stream::is_closed(im.h2_stream) {
        return None;
    }
    if im.pulls() {
        im.waiting.push(arrive);
        return None;
    }
    Some(im)
}

/// A destroyed or retired request emits nothing.
fn live(handle: i64) -> Option<&'static mut IncomingMessage> {
    message_mut(handle).filter(|im| !im.destroyed && !im.retired)
}

/// Run `turn` on the request as a next-tick job.
pub(crate) fn next_tick(handle: i64, turn: fn(i64)) {
    unsafe extern "C" {
        fn js_queue_next_tick(callback: i64);
    }
    let closure = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(run_turn, 0; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    );
    // The boxed handle keeps a request retired meanwhile, and so its id, from
    // being reused before the turn.
    unsafe {
        perry_ffi::set_closure_capture_f64(closure, 0, handle_to_pointer_f64(handle));
        perry_ffi::set_closure_capture_f64(closure, 1, turn as usize as f64);
        js_queue_next_tick(closure as i64);
    }
}

unsafe extern "C" fn run_turn(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    let capture = |index| unsafe { perry_ffi::closure_capture_f64(closure, index) };
    // SAFETY: `next_tick` stored a `fn(i64)`; its address fits a double.
    let turn = unsafe { std::mem::transmute::<usize, fn(i64)>(capture(1) as usize) };
    turn((capture(0).to_bits() & PTR_MASK) as i64);
    f64::from_bits(crate::server::types::TAG_UNDEFINED)
}

/// Node's `emitReadable`.
fn emit_readable(handle: i64) {
    let Some(im) = message_mut(handle) else {
        return;
    };
    im.need_readable = false;
    if !std::mem::replace(&mut im.emitted_readable, true) {
        next_tick(handle, readable_turn);
    }
}

/// Node's `emitReadable_`.
fn readable_turn(handle: i64) {
    if let Some(im) = live(handle).filter(|im| im.unread() > 0 || im.ended) {
        emit_event(handle, "readable", || []);
        im.emitted_readable = false;
    }
    if let Some(im) = message_mut(handle) {
        im.need_readable |= im.flowing != Some(true) && !im.ended;
    }
    flow(handle);
}

/// Node's `resume_`.
fn resume_turn(handle: i64) {
    read(handle, 0.0);
    if let Some(im) = message_mut(handle) {
        im.resume_scheduled = false;
        if let Some(source) = source_of(im) {
            js_node_http_im_resume(source);
        }
    }
    flow(handle);
}

/// Node's `flow`.
fn flow(handle: i64) {
    while message(handle).is_some_and(|im| {
        im.flowing == Some(true) && !im.retired && (im.h2_stream != 0 || !im.destroyed)
    }) && read(handle, f64::NAN).to_bits() != crate::server::types::TAG_NULL
    {}
}

/// Node's `endReadable`.
fn schedule_end(handle: i64) {
    let Some(im) = message_mut(handle).filter(|im| !im.end_emitted) else {
        return;
    };
    if !std::mem::replace(&mut im.end_scheduled, true) {
        next_tick(handle, |handle| {
            let Some(im) = message_mut(handle).filter(|im| !im.retired) else {
                return;
            };
            im.end_scheduled = false;
            if !im.end_emitted && im.unread() == 0 && !is_silent(im) {
                emit_end(handle);
            }
        });
    }
}

fn emit_end(handle: i64) {
    let Some(im) = message_mut(handle) else {
        return;
    };
    im.end_emitted = true;
    im.complete = true;
    let (stream, bodyless) = (im.h2_stream, im.bodyless);
    push_end(im.feeds);
    emit_event(handle, "end", || []);
    if stream != 0 {
        crate::server::http2_server::server_stream::read_ended(stream, bodyless);
    }
}

/// The request was answered. Node discards a body nobody asked for, which ends
/// the stream; a paused one keeps it, and so does a compat request that was
/// read from and left.
pub(crate) fn end_unread(handle: i64) {
    if super::request_payload::is_request(handle) {
        return;
    }
    let unread = message_mut(handle).is_some_and(|im| {
        let left = im.http2_compat && im.h2_stream == 0 && im.pulled && im.flowing.is_none();
        !im.end_emitted && !im.destroyed && im.flowing != Some(false) && !left
    });
    if unread {
        emit_end(handle);
    }
}

/// Emit `event` of a request, and return whether it has listeners. Those of a
/// request that an `Http2Stream` reads were given to the stream.
pub(crate) fn emit_event<const N: usize>(
    handle: i64,
    event: &str,
    args: impl FnOnce() -> [f64; N],
) -> bool {
    let Some(im) = message_mut(handle) else {
        return false;
    };
    use crate::server::http2_server::{emit, object};
    let stored = im.listeners.get(event).map_or(&[][..], Vec::as_slice);
    let stream = im.h2_stream;
    let listeners = match stored.iter().position(|listener| *listener == 0) {
        Some(at) if stream != 0 => {
            let mut listeners = object::listeners(stream, event);
            if stored.len() > 1 {
                listeners.splice(0..0, stored[..at].iter().copied());
                listeners.extend_from_slice(&stored[at + 1..]);
            }
            listeners
        }
        _ => stored.to_vec(),
    };
    if listeners.is_empty() {
        return false;
    }
    let emitter = match stream {
        0 => handle_to_pointer_f64(handle),
        stream => object::value(stream),
    };
    emit(emitter, &listeners, args);
    true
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
    if let Some(im) = message_mut(handle) {
        if im.close_emitted {
            return;
        }
        im.close_emitted = true;
        crate::server::http2_server::server_stream::clear_timer(im.h2_response);
        abort_signal(im);
        if im.http2_compat && im.h2_stream == 0 && !im.end_emitted && !im.destroyed {
            push_end(handle);
            if !im.pulled && !im.resume_scheduled {
                js_node_http_im_resume(handle);
            }
        }
    } else {
        return;
    }
    emit_event(handle, "close", || []);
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
        // Only this field names the response's id, which is about to be reused.
        im.h2_response = 0;
        if !im.aborted {
            im.complete = true;
            im.end_emitted = true;
        }
        im.listeners = HashMap::new();
        im.body_bytes = Vec::new();
        im.text = None;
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
            // The record of a thread that ended is another thread's to decide, and its cells
            // went with their heap.
            if im.owner_agent != perry_ffi::agent_post::current_agent() {
                return;
            }
            out.extend(
                [im.signal_controller, im.signal, im.error, im.socket_value].map(f64::to_bits),
            );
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

/// The socket `req.socket` / `req.connection` read. `None` means a
/// server-attached request without one, and dispatch falls back to the
/// request itself.
pub(crate) fn incoming_socket_override(handle: i64) -> Option<f64> {
    message(handle).and_then(|im| {
        let attached = !perry_ffi::JsValue::from_bits(im.socket_value.to_bits()).is_undefined();
        if im.standalone || im.socket_overridden || attached {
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
        let undefined = f64::from_bits(crate::server::types::TAG_UNDEFINED);
        let handle = js_node_http_incoming_message_standalone_new(undefined);
        js_node_http_im_destroy(handle, undefined, undefined);
        assert_eq!(js_node_http_im_destroyed(handle), 1);
        js_node_http_im_destroy(handle, undefined, undefined);
        assert_eq!(js_node_http_im_destroyed(handle), 1);
    }
}

#[cfg(test)]
#[path = "request_edges_tests.rs"]
mod edges_tests;
