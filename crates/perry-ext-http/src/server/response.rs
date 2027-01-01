//! `ServerResponse` — the Node.js Writable stream returned to a
//! `(req, res) => …` handler. The response buffers chunks until `.end()`
//! (or streams them once the head has been flushed), and the turnloop
//! connection that decoded the request encodes and writes it
//! (`turnloop_route`).

use super::response_payload::{self as heap, Key as ResponseKey};
use perry_ext_net::native_transport as net;
use std::collections::HashMap;

use perry_ffi::{JsValue, StringHeader, alloc_string, get_handle, get_handle_mut, register_handle};

use crate::client_outgoing::pick_trailing_callback;
use crate::server::http2_server::server_stream;
use crate::server::request::handle_to_pointer_f64;
use crate::server::response_cork::{
    self, queue_connection_cork_tick, throw_unknown_chunked_encoding, writable_length,
};
use crate::server::response_end::call_program;
use crate::server::types::{
    PTR_MASK, STRING_TAG, TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED, js_json_stringify,
    js_node_setheaders_entries, js_value_is_closure, jsvalue_to_body_bytes, read_string_header,
};

/// Node's default `highWaterMark` for an HTTP `OutgoingMessage` (16 KiB).
/// `res.write()` returns `false` once the buffered body grows past this,
/// signalling backpressure so producer loops (`while (res.write(buf))`)
/// terminate instead of spinning forever (#4909).
const DEFAULT_HIGH_WATER_MARK: usize = 16 * 1024;
/// node's `OutgoingMessage` `writableHighWaterMark` (`getDefaultHighWaterMark()`).
pub(crate) const WRITABLE_HIGH_WATER_MARK: usize = perry_ffi::STREAM_HIGH_WATER_MARK;

// ------------------------------------------------------------------
// #4907 — Node-compatible header / argument validation.
//
// `res.setHeader` / `res.removeHeader` throw after headers are sent, and
// `setHeader` rejects non-token field names. `res.writeEarlyHints` validates
// its `hints` argument. Each throws an `ERR_*`-coded error that unwinds back
// to the JS handler frame.
// ------------------------------------------------------------------

/// Returns whether the response's headers have already been flushed. A throw
/// must fire even when the handle has gone away, so callers check this before
/// touching state.
fn response_headers_sent(handle: i64) -> bool {
    // An open typed payload is authoritative; only a released payload needs
    // the object's retained _header field.
    if let Some(sr) = response_state(handle) {
        return sr.headers_sent || sr.header_committed;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    heap::closed_field(owner.get(), b"_header").is_some_and(heap::truthy)
}

/// The error of a head that already left, worded as the response's API does.
fn throw_headers_sent(handle: i64, verb: &str) -> ! {
    let http2 = response_state(handle).is_some_and(|sr| sr.http2_compat);
    let (message, code) = match http2 {
        true => (
            "Response has already been initiated.".to_string(),
            "ERR_HTTP2_HEADERS_SENT",
        ),
        false => (
            format!("Cannot {verb} headers after they are sent to the client"),
            "ERR_HTTP_HEADERS_SENT",
        ),
    };
    perry_ffi::throw_with_code(&message, code, perry_ffi::ErrorKind::Error)
}

/// `lib/internal/http.js` link-header format: a `<uri>` followed by at least
/// one `;`-separated parameter. Faithful enough for the invalid cases the
/// corpus exercises (`'</>; '`, `'rel=preload; </scripts.js>'`,
/// `'invalid string'`).
fn is_valid_link_header(value: &str) -> bool {
    let s = value.trim();
    if !s.starts_with('<') || !header_values::header_value_bytes_valid(s.as_bytes()) {
        return false;
    }
    let close = match s.find('>') {
        Some(i) => i,
        None => return false,
    };
    let rest = s[close + 1..].trim_start();
    if !rest.starts_with(';') {
        return false;
    }
    let params = rest[1..].trim();
    if params.is_empty() {
        return false;
    }
    params.split(';').all(|p| !p.trim().is_empty())
}

/// Legacy transport/OutgoingMessage handle. Standalone ServerResponse objects
/// own a ResponseState payload and keep their JS edges on the object.
pub struct ServerResponse {
    pub(crate) owner_agent: u64,
    pub state: ResponseState,
    /// Traced original headers for registry-backed transport/OutgoingMessage owners.
    pub header_values: f64,
    pub listeners: HashMap<String, Vec<i64>>,
    pub once_listeners: HashMap<String, Vec<i64>>,
    pub standalone_socket: f64,
    pub pending_write_callbacks: Vec<i64>,
    /// `end()` leaves its callback in `held_end` instead of running the tail
    /// (`response_end::hold_tail`). The response of an `Http2Stream` always
    /// does, and keeps it `Some` until the stream's `'close'`.
    pub(crate) hold_tail: bool,
    pub(crate) held_end: Option<Vec<(EndOf, i64)>>,
    /// That `end()` had something to send.
    pub(crate) held_data: bool,
}

/// The `end()` a held callback was given to, which decides how it is called.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum EndOf {
    Stream,
    Response,
    /// Of a response that had ended.
    Again,
}

impl std::ops::Deref for ServerResponse {
    type Target = ResponseState;
    fn deref(&self) -> &ResponseState {
        &self.state
    }
}
impl std::ops::DerefMut for ServerResponse {
    fn deref_mut(&mut self) -> &mut ResponseState {
        &mut self.state
    }
}
pub struct ResponseState {
    /// Node distinguishes an absent outgoing map from a created, empty one.
    pub(crate) header_fields: Option<header_values::HeaderFields>,
    /// The committed wire representation, frozen by writeHead.
    pub committed_headers: Option<Vec<(String, String)>>,
    pub status_code: u16,
    pub status_message: Option<String>,
    /// Native wire fields synthesized by framing or the Bun Response adapter.
    /// Application headers live exclusively in the owner's traced JS record.
    pub native_headers: HashMap<String, String>,
    /// Lowercase-keyed multi-value header map. Populated when a header is
    /// assigned an array value (e.g. `Set-Cookie`): Node emits one header
    /// line per element rather than a single comma-joined line, so the wire
    /// serializer expands these into repeated `name: value` lines (#4826).
    pub native_header_value_lists: HashMap<String, Vec<String>>,
    /// What the last `addTrailers()` gave, in its order.
    pub trailers: Vec<(String, String)>,
    /// Lowercase → original spelling for the wire. The original JS values
    /// are kept in the owner's traced record, not in this Rust metadata.
    pub raw_header_names: HashMap<String, String>,
    /// Lowercase header names in first-insertion order. The lookup maps above
    /// intentionally stay hash-based; this side list preserves Node's wire
    /// ordering for `writeHead({...})` and sequential `setHeader` calls.
    pub header_order: Vec<String>,
    pub headers_sent: bool,
    /// True once `writeHead()` has committed the status line + headers (Node's
    /// `_header`). Distinct from `headers_sent` (the wire flush, set at
    /// `write`/`end`) so the normal deferred-send path is unaffected, but a
    /// post-`writeHead` `setHeaders()` still throws `ERR_HTTP_HEADERS_SENT`
    /// like Node (#4965).
    pub header_committed: bool,
    /// The length of the whole body, when `end()` had it before the program's
    /// own `writeHead` ran: node's `_contentLength`.
    pub(crate) known_length: Option<u64>,
    pub writable_ended: bool,
    pub writable_finished: bool,
    pub send_date: bool,
    /// What `removeHeader()` keeps the head from getting by itself.
    pub removed: RemovedHeaders,
    /// `res.shouldKeepAlive` as the head read it; `None` for a response that
    /// has no such field, which goes by its request.
    pub(crate) should_keep_alive: Option<bool>,
    pub strict_content_length: bool,
    /// The body bytes that `strict_content_length` has let through.
    pub strict_written: u64,
    pub req_handle: i64,
    /// The public connection Socket is a traced edge, retained after close.
    pub socket_value: f64,
    /// True for direct `new http.OutgoingMessage()` handles. They share the
    /// outgoing header/writable surface but are not a live ServerResponse.
    pub outgoing_message_only: bool,
    /// Body chunks accumulated by `.write(chunk)` calls. Assembled
    /// + flushed when `.end()` is called.
    pub buffered_body: Vec<u8>,
    /// True after a streaming `res.write()` returned `false`; the pump
    /// fires `'drain'` (once) when the socket's queued bytes drop below the
    /// HWM.
    pub needs_drain: bool,
    /// #4904: true for `new http.ServerResponse(req)` instances (and any
    /// response wired through `assignSocket`) — `.end()` flushes through
    /// `standalone_socket` instead of a connection.
    pub standalone: bool,
    /// #4904: `req.method` captured from the standalone constructor's
    /// request argument — `HEAD` suppresses the body on flush.
    pub standalone_req_method: Option<String>,
    /// #4975: `outgoingMessage.destroy()` state. Node's `OutgoingMessage`
    /// (and its `ServerResponse` subclass) exposes a `destroyed` getter that
    /// flips `true` after `destroy()`, and a post-destroy `write(chunk, cb)`
    /// invokes `cb` with an `ERR_STREAM_DESTROYED` error instead of buffering.
    pub destroyed: bool,
    /// P5: the turnloop connection this response writes to, and the request
    /// ordinal it answers (the HTTP/2 stream id on an HTTP/2 connection). The
    /// handler, the codec and the socket are all on the same thread, so
    /// `res.end()` encodes and submits the response itself. `seq` is what
    /// keeps a late `res.end()` from writing onto the connection's *next*
    /// request after the first one was destroyed. `None` for a standalone
    /// `new http.ServerResponse(req)` and a bare `OutgoingMessage`.
    pub(crate) turnloop: Option<(crate::server::turnloop_route::ResponseConnection, u64)>,
    /// The last chunk that the program gave.
    pub(crate) first: FirstChunk,
    /// The `Http2StreamHandle` that answers through this response, or zero.
    pub(crate) h2_stream: i64,
    /// The transport dropped the stream this answers.
    pub(crate) h2_retired: bool,
    /// The compat pair emitted its `'close'`, or is about to.
    pub(crate) pair_closed: bool,
    /// The milliseconds of an HTTP/2 stream's `setTimeout()`, and the timer
    /// that counts them or zero. A server without a `'stream'` listener makes
    /// no `Http2Stream`, so the response keeps them.
    pub(crate) timeout: f64,
    pub(crate) timer: i64,
    /// The `http2` compat API's response: its prototype is
    /// `Http2ServerResponse.prototype`, not `ServerResponse.prototype`
    /// (#13802).
    pub(crate) http2_compat: bool,
    /// `setMaxListeners()` of an `http2` response.
    pub(crate) max_listeners: f64,
    /// P5: the head has gone out and further writes stream straight to the
    /// socket.
    pub turnloop_streaming: bool,
    /// node's `OutgoingMessage[kCorked]`: `cork()` adds one, `uncork()`
    /// subtracts one, and a streaming HTTP/1 `write()` on an uncorked message
    /// corks it until the next tick (node f9175a212c).
    pub corked: i32,
    /// node's `kChunkedBuffer`: the body bytes of chunked writes made while the
    /// message is corked. `uncork()` sends them as ONE chunk (node f9175a212c).
    pub chunked_buffer: Vec<u8>,
}

/// What the body starts with. Node joins a string for UTF-8 to the head, and
/// sends both as UTF-8, unless the size of a chunk goes between them. Any other
/// head goes out as latin1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstChunk {
    Text,
    /// It has no size.
    EmptyText,
    Other,
}

/// node's `_removedContLen`, `_removedTE` and `_removedConnection`.
#[derive(Clone, Copy, Debug, Default)]
pub struct RemovedHeaders {
    pub content_length: bool,
    pub transfer_encoding: bool,
    pub connection: bool,
}

/// Owned shape produced by `.end()` (or by `begin_streaming` for the head
/// alone) and handed to the connection's encoder.
pub struct ResponseShape {
    pub status: u16,
    pub status_message: Option<String>,
    pub headers: Vec<(String, String)>,
    pub trailers: Vec<(String, String)>,
    /// The fully buffered body; empty for a head sent ahead of a streamed
    /// body.
    pub body: Vec<u8>,
    /// True when Perry synthesized Content-Length for a fully buffered body,
    /// rather than the application setting it explicitly.
    pub auto_content_length: bool,
    pub removed: RemovedHeaders,
    pub should_keep_alive: Option<bool>,
    pub first: FirstChunk,
}

impl ServerResponse {
    pub fn new() -> Self {
        Self {
            owner_agent: perry_ffi::agent_post::current_agent(),
            state: ResponseState::new(),
            header_values: f64::from_bits(TAG_UNDEFINED),
            listeners: HashMap::new(),
            once_listeners: HashMap::new(),
            standalone_socket: f64::from_bits(TAG_UNDEFINED),
            pending_write_callbacks: Vec::new(),
            hold_tail: false,
            held_end: None,
            held_data: false,
        }
    }
    pub fn outgoing_message() -> Self {
        let mut response = Self::new();
        response.send_date = false;
        response.outgoing_message_only = true;
        response
    }
    pub fn with_request_handle(mut self, req_handle: i64) -> Self {
        self.req_handle = req_handle;
        self
    }
}
/// The code `writeHead(status)` sends: node's `status |= 0`, from 100 to 999.
pub(crate) fn status_code(status: f64) -> Option<u16> {
    unsafe extern "C" {
        fn js_dynamic_bitor(a: f64, b: f64) -> f64;
    }
    // Throws for a BigInt or a symbol, as the operator does.
    let code = unsafe { js_dynamic_bitor(status, 0.0) };
    (100.0..=999.0).contains(&code).then_some(code as u16)
}

#[cold]
fn throw_invalid_status(status: f64) -> ! {
    unsafe extern "C" {
        fn js_util_format(args: *const perry_ffi::ArrayHeader) -> f64;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let status = scope.root_nanbox(status);
    let format = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(alloc_string("Invalid status code: %s").as_raw()).bits(),
    ));
    // SAFETY: both values are read from their roots after each allocation.
    let message = unsafe {
        let args = perry_ffi::js_array_alloc(2);
        let args = perry_ffi::js_array_push(args, JsValue::from_bits(format.get().to_bits()));
        let args = perry_ffi::js_array_push(args, JsValue::from_bits(status.get().to_bits()));
        js_util_format(args)
    };
    let message = JsValue::from_bits(message.to_bits()).to_owned_string();
    perry_ffi::throw_with_code(
        &message.unwrap_or_default(),
        "ERR_HTTP_INVALID_STATUS_CODE",
        perry_ffi::ErrorKind::RangeError,
    )
}

/// node's `STATUS_CODES[statusCode] || 'unknown'`.
pub(crate) fn status_text(code: u16) -> &'static str {
    http::StatusCode::from_u16(code)
        .ok()
        .and_then(|s| s.canonical_reason())
        .unwrap_or("unknown")
}

impl ResponseState {
    /// The message the head carries, fixed when the head is committed (node's
    /// `writeHead`): a string `reason` is the message, even an empty one;
    /// otherwise `statusMessage ||= STATUS_CODES[statusCode] || 'unknown'`.
    pub(crate) fn commit_status_message(&mut self, reason: Option<String>) {
        let message = match reason {
            Some(reason) => reason,
            None => match self.status_message.take() {
                Some(current) if !current.is_empty() => current,
                _ => status_text(self.status_code).to_string(),
            },
        };
        self.status_message = Some(message);
    }

    pub fn new() -> Self {
        Self {
            header_fields: None,
            committed_headers: None,
            status_code: 200,
            status_message: None,
            native_headers: HashMap::new(),
            native_header_value_lists: HashMap::new(),
            trailers: Vec::new(),
            raw_header_names: HashMap::new(),
            header_order: Vec::new(),
            header_committed: false,
            known_length: None,
            headers_sent: false,
            writable_ended: false,
            writable_finished: false,
            send_date: true,
            removed: RemovedHeaders::default(),
            should_keep_alive: None,
            strict_content_length: false,
            strict_written: 0,
            req_handle: 0,
            socket_value: f64::from_bits(TAG_UNDEFINED),
            outgoing_message_only: false,
            buffered_body: Vec::new(),
            needs_drain: false,
            standalone: false,
            standalone_req_method: None,
            destroyed: false,
            turnloop: None,
            first: FirstChunk::Other,
            h2_stream: 0,
            h2_retired: false,
            pair_closed: false,
            timeout: 0.0,
            timer: 0,
            http2_compat: false,
            max_listeners: 10.0,
            turnloop_streaming: false,
            corked: 0,
            chunked_buffer: Vec::new(),
        }
    }

    /// Snapshot the current header map as `Vec<(orig_name, value)>`
    /// preserving original case. Array-valued headers (tracked in
    /// `native_header_value_lists`) expand to one entry per element so the wire
    /// layer emits a separate header line each (#4826).
    pub fn snapshot_headers(&self) -> Vec<(String, String)> {
        let mut out = Vec::with_capacity(self.native_headers.len());
        let mut ordered = self.header_order.clone();
        for lower in self.native_headers.keys() {
            if !ordered.contains(lower) {
                ordered.push(lower.clone());
            }
        }
        for lower_k in &ordered {
            let Some(v) = self.native_headers.get(lower_k) else {
                continue;
            };
            let orig = self
                .raw_header_names
                .get(lower_k)
                .cloned()
                .unwrap_or_else(|| lower_k.clone());
            if let Some(values) = self.native_header_value_lists.get(lower_k) {
                for elem in values {
                    out.push((orig.clone(), elem.clone()));
                }
            } else {
                out.push((orig, v.clone()));
            }
        }
        if self.send_date && !self.native_headers.contains_key("date") {
            out.push((
                "Date".to_string(),
                crate::server::http_date::with_now(str::to_string),
            ));
        }
        out
    }

    fn remember_header(&mut self, lower: &str) {
        if !self.header_order.iter().any(|name| name == lower) {
            self.header_order.push(lower.to_string());
        }
    }

    pub(crate) fn snapshot_trailers(&self) -> Vec<(String, String)> {
        self.trailers.clone()
    }

    /// HTTP/2 frames the body, and Node says no length there.
    fn h1_route(&self) -> bool {
        !matches!(
            self.turnloop,
            Some((
                crate::server::turnloop_route::ResponseConnection::H2Session(_),
                _
            ))
        )
    }

    /// The length that a head gets which the program's own `writeHead`
    /// committed inside `end()`.
    pub(crate) fn late_length(&self) -> Option<u64> {
        let length = self.known_length.filter(|_| self.header_committed)?;
        let framing = ["content-length", "transfer-encoding", "trailer"];
        let framed = self
            .committed_headers
            .iter()
            .flatten()
            .any(|(name, _)| framing.iter().any(|field| name.eq_ignore_ascii_case(field)));
        (!framed && !self.removed.content_length && self.trailers.is_empty()).then_some(length)
    }

    /// Auto-fill `Content-Length` only while the header block is still open.
    /// Return whether this call synthesized the header.
    pub(crate) fn ensure_content_length(&mut self) -> bool {
        // A response with trailers must not declare a fixed Content-Length:
        // the body length alone doesn't bound the response (trailing headers
        // still follow), and some clients/proxies treat a present
        // Content-Length as "body complete, no trailers expected".
        if self.header_committed {
            return self.late_length().is_some();
        }
        if !self.trailers.is_empty() {
            return false;
        }
        if !self.h1_route() {
            return false;
        }
        if !self.removed.content_length
            && !self.native_headers.contains_key("content-length")
            && !self.native_headers.contains_key("transfer-encoding")
        {
            self.remember_header("content-length");
            let len = self.buffered_body.len();
            self.native_headers
                .insert("content-length".to_string(), len.to_string());
            self.raw_header_names
                .insert("content-length".to_string(), "Content-Length".to_string());
            return true;
        }
        false
    }
}

// ============================================================================
// FFI surface
// ============================================================================

/// `res.statusCode = N` setter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_set_status(handle: i64, code: f64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if heap::program_set(response_root.get(), b"statusCode", code) {
        return;
    }
    if crate::server::http2_server::compat_response::set_status(response_root.get(), code) {
        return;
    }
    if let Some(sr) = response_state_mut(response_root.get())
        && !sr.headers_sent
        && code.is_finite()
        && code > 0.0
    {
        sr.status_code = code as u16;
    }
}

/// `res.statusCode` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_get_status(handle: i64) -> f64 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if let Some(v) = heap::field(response_root.get(), b"statusCode") {
        return v;
    }
    response_state(response_root.get())
        .map(|sr| {
            if sr.outgoing_message_only {
                f64::from_bits(TAG_UNDEFINED)
            } else {
                sr.status_code as f64
            }
        })
        .unwrap_or(200.0)
}

/// `res.statusMessage = "..."` setter.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_set_status_message(
    handle: i64,
    msg_ptr: *const StringHeader,
) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if heap::program_set(
        response_root.get(),
        b"statusMessage",
        f64::from_bits(STRING_TAG | (msg_ptr as u64 & PTR_MASK)),
    ) {
        return;
    }
    let msg = read_string_header(msg_ptr as *mut _);
    if let Some(sr) = response_state_mut(response_root.get())
        && !sr.headers_sent
    {
        sr.status_message = msg;
    }
    if super::response_payload::is_response(response_root.get()) {
        super::response_payload::restate(response_root.get());
    }
}

/// `res.setHeader(name, value)`: retain the original value in the owner's
/// traced header record. Coercion is for validation and wire rendering only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_set_header(
    handle: i64,
    name_ptr: *const StringHeader,
    value: f64,
) {
    let name = JsValue::from_string_ptr(name_ptr.cast_mut());
    if super::response_lean::set_header(handle, name, value) {
        return;
    }
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let value_root = response_scope.root_nanbox(value);
    let name = read_string_header(name_ptr as *mut _).unwrap_or_default();
    // #4907 — Node's `OutgoingMessage.setHeader` throws if headers are already
    // sent, then validates the field name, before touching any state.
    if response_headers_sent(response_root.get()) {
        throw_headers_sent(response_root.get(), "set");
    }
    // `validate` checks the name first (node's order), then the value.
    header_values::validate(response_root.get(), &name, value_root.get());
    header_values::set(response_root.get(), &name, value_root.get());
}

/// `res.setHeader(name, value)` chainable wrapper for static dispatch.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_set_header_self(
    handle: i64,
    name_ptr: *const StringHeader,
    value: f64,
) -> i64 {
    unsafe {
        let response_scope = perry_ffi::TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);
        js_node_http_res_set_header(response_root.get(), name_ptr, value);
        response_root.get()
    }
}

/// Case-insensitive lookup of the original JS value, or undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_get_header(
    handle: i64,
    name_ptr: *const StringHeader,
) -> f64 {
    let name = match read_string_header(name_ptr as *mut _) {
        Some(s) => s.to_lowercase(),
        None => return f64::from_bits(TAG_UNDEFINED),
    };
    header_values::lookup(handle, &name)
}

/// `res.removeHeader(name)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_remove_header(
    handle: i64,
    name_ptr: *const StringHeader,
) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    // #4907 — Node's `OutgoingMessage.removeHeader` throws once headers are
    // sent (distinct "remove" wording from `setHeader`).
    if response_headers_sent(response_root.get()) {
        throw_headers_sent(response_root.get(), "remove");
    }
    let name = match read_string_header(name_ptr as *mut _) {
        Some(s) => s.to_lowercase(),
        None => return,
    };
    if name == "date" {
        // Node's removeHeader('Date') also suppresses the synthesized date.
        heap::clear_send_date(response_root.get());
        if let Some(sr) = response_state_mut(response_root.get()) {
            sr.send_date = false;
        }
    }
    header_values::remove(response_root.get(), &name);
    if let Some(sr) = response_state_mut(response_root.get()) {
        match name.as_str() {
            "content-length" => sr.removed.content_length = true,
            "transfer-encoding" => sr.removed.transfer_encoding = true,
            "connection" => sr.removed.connection = true,
            _ => {}
        }
        if !sr.headers_sent {
            sr.native_headers.remove(&name);
            sr.native_header_value_lists.remove(&name);
            sr.raw_header_names.remove(&name);
            sr.header_order.retain(|header| header != &name);
        }
    }
}

/// `res.hasHeader(name)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_has_header(
    handle: i64,
    name_ptr: *const StringHeader,
) -> i32 {
    let name = match read_string_header(name_ptr as *mut _) {
        Some(s) => s.to_lowercase(),
        None => return 0,
    };
    header_values::has(handle, &name) as i32
}

/// `res.hasHeader(name)` boolean wrapper for static dispatch.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_has_header_value(
    handle: i64,
    name_ptr: *const StringHeader,
) -> f64 {
    unsafe {
        let response_scope = perry_ffi::TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);
        f64::from_bits(
            JsValue::from_bool(js_node_http_res_has_header(response_root.get(), name_ptr) != 0)
                .bits(),
        )
    }
}

/// Append originals, mutating an existing header array in place.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_append_header(
    handle: i64,
    name_ptr: *const StringHeader,
    value: f64,
) -> i64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let value = scope.root_nanbox(value);
    let name = read_string_header(name_ptr as *mut _).unwrap_or_default();
    if response_headers_sent(owner.get()) {
        throw_headers_sent(owner.get(), "append");
    }
    header_values::validate(owner.get(), &name, value.get());
    header_values::append(owner.get(), &name, value.get());
    owner.get()
}

/// A fresh null-prototype map containing the original values (a shallow copy).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_get_headers(handle: i64) -> f64 {
    header_values::get_headers(handle)
}

/// Lowercase names in Node's own-property order.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_get_header_names(handle: i64) -> f64 {
    header_values::get_names(handle)
}

/// `res.setHeaders(headers)` — Node accepts only a `Headers` or a `Map`
/// (anything else is `ERR_INVALID_ARG_TYPE`), and throws
/// `ERR_HTTP_HEADERS_SENT` if the head was already committed. The runtime's
/// `js_node_setheaders_entries` returns original Map entries or converted
/// Headers entries (undefined for an invalid type) without ever
/// dereferencing a registry handle (#4965).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_set_headers(handle: i64, headers_value: f64) -> i64 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    // Node order: the headers-sent check fires before the argument is
    // validated. `header_committed` covers a prior `writeHead`; `headers_sent`
    // covers an already-flushed body.
    let committed = response_state(response_root.get())
        .map(|sr| sr.headers_sent || sr.header_committed)
        .unwrap_or(false);
    if committed {
        throw_headers_sent(response_root.get(), "set");
    }
    let headers_value = response_scope.root_nanbox(headers_value);
    let entries =
        response_scope.root_nanbox(unsafe { js_node_setheaders_entries(headers_value.get()) });
    if JsValue::from_bits(entries.get().to_bits()).is_undefined() {
        server_stream::throw_invalid_type(
            "headers",
            "an instance of Headers or Map",
            headers_value.get(),
        );
    }
    for i in 0..header_values::array_len(entries.get()) {
        let pair = response_scope.root_nanbox(header_values::array_get(entries.get(), i));
        let name = header_values::string(header_values::array_get(pair.get(), 0));
        let value = response_scope.root_nanbox(header_values::array_get(pair.get(), 1));
        let name_value = alloc_string(&name);
        unsafe {
            js_node_http_res_set_header(response_root.get(), name_value.as_raw(), value.get());
        }
    }
    response_root.get()
}

/// `res.statusMessage` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_get_status_message(handle: i64) -> f64 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if let Some(v) = heap::field(response_root.get(), b"statusMessage") {
        return v;
    }
    if let Some(sr) = response_state(response_root.get())
        && let Some(message) = &sr.status_message
    {
        let header = alloc_string(message);
        return f64::from_bits(STRING_TAG | (header.as_raw() as u64 & PTR_MASK));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `res.finished` getter. Node aliases this to the ended state.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_finished(handle: i64) -> i32 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if let Some(v) = heap::field(response_root.get(), b"finished") {
        return i32::from(heap::truthy(v));
    }
    response_state(response_root.get())
        .map(|sr| if sr.writable_ended { 1 } else { 0 })
        .unwrap_or(0)
}

/// `res.sendDate` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_send_date(handle: i64) -> i32 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if let Some(v) = heap::field(response_root.get(), b"sendDate") {
        return i32::from(heap::truthy(v));
    }
    response_state(response_root.get())
        .map(|sr| if sr.send_date { 1 } else { 0 })
        .unwrap_or(1)
}

/// `res.sendDate = bool` setter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_set_send_date(handle: i64, value: f64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if heap::program_set(response_root.get(), b"sendDate", value) {
        return;
    }
    if let Some(sr) = response_state_mut(response_root.get()) {
        sr.send_date = jsvalue_truthy(value);
    }
}

/// `res.strictContentLength` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_strict_content_length(handle: i64) -> i32 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if let Some(v) = heap::field(response_root.get(), b"strictContentLength") {
        return i32::from(heap::truthy(v));
    }
    response_state(response_root.get())
        .map(|sr| if sr.strict_content_length { 1 } else { 0 })
        .unwrap_or(0)
}

/// `res.strictContentLength = bool` setter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_set_strict_content_length(handle: i64, value: f64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if heap::program_set(response_root.get(), b"strictContentLength", value) {
        return;
    }
    if let Some(sr) = response_state_mut(response_root.get()) {
        sr.strict_content_length = jsvalue_truthy(value);
    }
}

/// Paired request handle for `res.req`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_req_handle(handle: i64) -> i64 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    req_handle_of(response_root.get())
}

/// `res.headersSent` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_headers_sent(handle: i64) -> i32 {
    i32::from(response_headers_sent(handle))
}

/// `res.writableEnded` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_writable_ended(handle: i64) -> i32 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if let Some(v) = heap::field(response_root.get(), b"finished") {
        return i32::from(heap::truthy(v));
    }
    response_state(response_root.get())
        .map(|sr| if sr.writable_ended { 1 } else { 0 })
        .unwrap_or(0)
}

/// `res.writableFinished` getter.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_writable_finished(handle: i64) -> i32 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    // A heap response records node's `kWritableFinished` when it finishes.
    if heap::is_response(response_root.get()) {
        let finished = heap::get_existing(response_root.get(), ResponseKey::WritableFinished);
        return i32::from(heap::truthy(finished));
    }
    response_state(response_root.get())
        .map(|sr| if sr.writable_finished { 1 } else { 0 })
        .unwrap_or(0)
}

/// `res.writeHead(statusCode[, statusMessage][, headers])` — set status +
/// optional status message + bulk headers.
///
/// #2132: `arg2`/`arg3` arrive as raw NaN-boxed JSValues (`NA_JSV`) so the
/// runtime can resolve Node's overloads — a string in slot 2 is the
/// `statusMessage`, an object in slot 2 or 3 is the bulk `headers`. Headers
/// objects are read directly so their original values and identities survive.
/// A previously created header map is merged; otherwise Node renders the
/// supplied headers directly without making them visible through getHeader.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_write_head(
    handle: i64,
    status: f64,
    arg2: i64,
    arg3: i64,
) -> i64 {
    if let Some(response) = super::response_lean::write_head(handle, status, arg2, arg3) {
        return response;
    }
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let arg2 = response_scope.root_nanbox(f64::from_bits(arg2 as u64));
    let arg3 = response_scope.root_nanbox(f64::from_bits(arg3 as u64));
    let status = response_scope.root_nanbox(status);
    if response_headers_sent(response_root.get()) {
        throw_headers_sent(response_root.get(), "write");
    }
    let code = if response_state(response_root.get()).is_some_and(|sr| sr.http2_compat) {
        let code = JsValue::from_bits(status.get().to_bits()).to_number();
        (code.is_finite() && code > 0.0).then_some(code as u16)
    } else {
        let code = status_code(status.get());
        if code.is_none() {
            throw_invalid_status(status.get());
        }
        code
    };
    heap::sync_head_options(response_root.get());
    let arg2 = arg2.get().to_bits() as i64;
    let arg3 = arg3.get().to_bits() as i64;
    let v2 = JsValue::from_bits(arg2 as u64);
    let v3 = JsValue::from_bits(arg3 as u64);

    // Resolve the (statusMessage?, headers?) overload. `is_pointer()` is the
    // POINTER_TAG heap-object test — exactly the shape of a headers object
    // literal; strings (STRING_TAG) and primitives are excluded.
    let mut status_message: Option<String> = None;
    let mut headers_value: Option<f64> = None;
    if v3.is_pointer() {
        headers_value = Some(f64::from_bits(arg3 as u64));
        // `to_owned_string` also reads an inline SSO message (#11519).
        status_message = v2.to_owned_string();
    } else if v2.is_pointer() {
        headers_value = Some(f64::from_bits(arg2 as u64));
    } else {
        status_message = v2.to_owned_string();
    }

    let headers_value = headers_value.map(|v| response_scope.root_nanbox(v));
    let direct_headers = headers_value
        .as_ref()
        .and_then(|v| header_values::apply_write_head(response_root.get(), v.get()));

    let status_message_arg = status_message.clone();
    if let Some(sr) = response_state_mut(response_root.get()) {
        if sr.headers_sent {
            return response_root.get();
        }
        sr.status_code = code.unwrap_or(sr.status_code);
        sr.commit_status_message(status_message);
        if let Some(headers) = direct_headers {
            sr.committed_headers = Some(headers);
        }
        // Mark the head committed (Node's `_header`) so a later
        // `res.setHeaders(...)` throws `ERR_HTTP_HEADERS_SENT`. The actual wire
        // flush still happens lazily at `write`/`end` (`headers_sent`), so the
        // deferred-send path is unchanged (#4965).
        sr.header_committed = true;
    }
    if heap::is_response(response_root.get()) {
        // The public writeHead already read the program's head fields above.
        finish_heap_head(response_root.get(), status_message_arg);
    } else if response_state(response_root.get()).is_some_and(|s| s.committed_headers.is_none()) {
        let headers = header_values::snapshot(response_root.get());
        if let Some(sr) = response_state_mut(response_root.get()) {
            sr.committed_headers = Some(headers);
        }
    }
    response_root.get()
}

/// node's `_implicitHeader` on a heap response's first write:
/// `writeHead(this.statusCode)`. Only the status fields are written here;
/// the head itself (`_header`) is stored where its bytes are encoded
/// ([`store_encoded_head`]), once the body framing is known: `end()` without
/// a head still picks `Content-Length` (node sets `_contentLength` first).
pub(crate) fn heap_implicit_head(handle: i64, last: Option<f64>) {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    implicit_header(owner.get(), last);
    if !heap::is_response(owner.get())
        || response_state(owner.get()).is_none_or(|sr| sr.header_committed || sr.writable_ended)
    {
        return;
    }
    heap::sync_head_fields(owner.get());
    let code = response_state(owner.get()).map_or(200, |sr| sr.status_code);
    heap::write_head_fields(owner.get(), code, None);
    heap::restate(owner.get());
}

/// `this._header = head` for a heap response whose implicit head is encoded
/// now: the one place an implicit head becomes the object's `_header`. A head
/// `writeHead` committed is already there ([`finish_heap_head`]).
fn store_encoded_head(handle: i64) {
    if !heap::is_response(handle) || response_state(handle).is_some_and(|sr| sr.header_committed) {
        return;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    if let Some(head) = super::response_end::render_head(owner.get()) {
        heap::set_header_text(owner.get(), &head);
    }
}

/// [`store_encoded_head`] with the text the caller already rendered.
fn store_rendered_head(handle: i64, text: Option<Vec<u8>>) {
    match text {
        Some(head) => heap::set_header_text(handle, &head),
        None => store_encoded_head(handle),
    }
}

unsafe extern "C" {
    fn js_get_property(object: f64, name_ptr: i64, name_len: i64) -> f64;
}

/// node's `_implicitHeader`, which `write()`, `end()` and `flushHeaders()` run
/// while no head exists: `this.writeHead(this.statusCode)`, a property call.
/// A program that replaced the response's `writeHead` (on-headers, which
/// `compression` uses to add `Vary: Accept-Encoding`) observes it; the
/// replacement normally ends in the intrinsic, which commits the head. While
/// `writeHead` is the intrinsic, only its message rule runs here
/// (`statusMessage ||= STATUS_CODES[statusCode]`): the caller's native commit
/// is that call. `last` is the chunk of an `end()`, which makes the length of
/// the body known to the head.
fn implicit_header(handle: i64, last: Option<f64>) {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let headless =
        |sr: &&ResponseState| !(sr.headers_sent || sr.header_committed || sr.writable_ended);
    if response_state(owner.get()).filter(headless).is_none() {
        return;
    }
    let last = last.map(|chunk| scope.root_nanbox(chunk));
    let read = |name: &'static [u8]| {
        // SAFETY: a property read on the live response value; `owner` keeps the
        // response current across any collection the read runs.
        unsafe {
            js_get_property(
                handle_to_pointer_f64(owner.get()),
                name.as_ptr() as i64,
                name.len() as i64,
            )
        }
    };
    let method = scope.root_nanbox(read(b"writeHead"));
    // SAFETY: `method` is the value just read; only a closure is inspected.
    if unsafe { js_value_is_closure(method.get().to_bits() as i64) } == 0
        || unsafe { super::response_methods::is_intrinsic_write_head(method.get()) }
    {
        if let Some(status) = heap::sync_head_fields(owner.get()) {
            throw_invalid_status(status);
        }
        // The intrinsic `writeHead(this.statusCode)` the caller commits
        // natively: it carries no reason.
        if let Some(sr) = response_state_mut(owner.get()) {
            sr.commit_status_message(None);
        }
        return;
    }
    if let Some(chunk) = &last {
        let length = jsvalue_to_body_bytes(chunk.get()).map_or(0, |bytes| bytes.len() as u64);
        if let Some(sr) = response_state_mut(owner.get()).filter(|sr| sr.h1_route()) {
            sr.known_length = Some(length);
            heap::set_content_length(owner.get(), length as f64);
        }
    }
    // The replacement gets the program's value as it is, and may mend it.
    let status = if heap::is_response(owner.get()) {
        read(b"statusCode")
    } else {
        response_state(owner.get()).map_or(200.0, |sr| f64::from(sr.status_code))
    };
    let this = perry_ffi::JsThis::from_f64(handle_to_pointer_f64(owner.get()));
    // SAFETY: `method` is a live closure in its root.
    unsafe { perry_ffi::call_value(method.get(), this, &[status]) };
}

/// `ServerResponse.prototype._implicitHeader`, called by a program
/// (`compression` runs it before it looks at the headers):
/// `this.writeHead(this.statusCode)`, two property reads.
pub(super) fn call_write_head(handle: i64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let read = |name: &'static [u8]| {
        // SAFETY: a property read on the live response `owner` keeps current.
        unsafe {
            js_get_property(
                handle_to_pointer_f64(owner.get()),
                name.as_ptr() as i64,
                name.len() as i64,
            )
        }
    };
    let method = scope.root_nanbox(read(b"writeHead"));
    let status = read(b"statusCode");
    let this = perry_ffi::JsThis::from_f64(handle_to_pointer_f64(owner.get()));
    // SAFETY: `method` is rooted, and a non-function throws as in node.
    unsafe { perry_ffi::call_value(method.get(), this, &[status]) };
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `writeHead` on a heap response: `statusMessage`, `statusCode`, then
/// `_header` (`_storeHeader`).
fn finish_heap_head(handle: i64, reason: Option<String>) {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let code = response_state(owner.get()).map_or(200, |sr| sr.status_code);
    heap::write_head_fields(owner.get(), code, reason);
    if response_state(owner.get()).is_some_and(|s| s.committed_headers.is_none()) {
        let headers = header_values::snapshot(owner.get());
        if let Some(sr) = response_state_mut(owner.get()) {
            sr.committed_headers = Some(headers);
        }
    }
    heap::restate(owner.get());
    if let Some(head) = super::response_end::render_head(owner.get()) {
        heap::set_header_text(owner.get(), &head);
    }
}

/// Stream `bytes` to the connection. Returns `Some(below_hwm)` when the response is streaming
/// (`begin_streaming` succeeded now or earlier), `None` when it isn't —
/// the caller falls back to the legacy buffered path.
fn stream_write(handle: i64, bytes: &[u8]) -> Option<bool> {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    stream_write_with_cb(response_root.get(), bytes, 0)
}

/// `stream_write`, but also enqueues `callback` (if non-zero) into
/// `pending_write_callbacks` for the chunk it belongs to.
fn stream_write_with_cb(handle: i64, bytes: &[u8], callback: i64) -> Option<bool> {
    let callback_scope = perry_ffi::TransientRootScope::enter();
    let callback_root = callback_scope.root_addr(callback);
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if !begin_streaming_head(response_root.get(), true) {
        return None;
    }
    server_stream::restart_timer(handle);
    let (conn, seq) = response_state(response_root.get()).and_then(|sr| sr.turnloop)?;
    let conn = conn.root(response_socket(response_root.get()));
    // node f9175a212c (`write_`): a write on an uncorked HTTP/1 message corks
    // it and uncorks on the next tick; while it is corked, chunked writes
    // collect in `chunked_buffer` and go out as one chunk.
    if let Some(chunked) = crate::server::turnloop_route::http1_chunked(&conn, seq) {
        let sr = response_state_mut(response_root.get())?;
        if sr.corked <= 0 {
            sr.corked += 1;
            queue_connection_cork_tick(response_root.get());
        }
        let sr = response_state_mut(response_root.get())?;
        // node: a non-empty chunk joins the buffer; an empty one joins it only
        // behind buffered chunks, else it is sent (and carries the head).
        if chunked && sr.corked != 0 && !(bytes.is_empty() && sr.chunked_buffer.is_empty()) {
            sr.chunked_buffer.extend_from_slice(bytes);
            // node: `msg.writableLength < msg.writableHighWaterMark`.
            let below_hwm = writable_length(response_root.get()) < WRITABLE_HIGH_WATER_MARK
                && crate::server::turnloop_route::writable_below_watermark(&conn, seq);
            if !below_hwm {
                response_state_mut(response_root.get())?.needs_drain = true;
            }
            if callback != 0 {
                push_write_callback(response_root.get(), callback_root.get());
            }
            return Some(below_hwm);
        }
    }
    let below_hwm = if conn.is_h2() {
        // A backpressured HTTP/2 write has already accepted these bytes. Preserve
        // its answer instead of falling back to buffering a duplicate chunk.
        let below_hwm = crate::server::turnloop_route::send_body(&conn, seq, bytes)?;
        if callback != 0 {
            crate::server::turnloop_route::mark_h2_write(&conn, seq);
            push_write_callback(response_root.get(), callback_root.get());
        }
        below_hwm
    } else {
        if callback != 0 {
            push_write_callback(response_root.get(), callback_root.get());
        }
        // Node's `_writeRaw` answers `false` when the socket is gone.
        response_cork::send_with_callbacks(response_root.get(), &conn, seq, bytes).unwrap_or(false)
    };
    if !below_hwm {
        response_state_mut(response_root.get())?.needs_drain = true;
    }
    Some(below_hwm)
}

/// `res.write(chunk)` — flush the head on first write (Node's behavior)
/// and stream the chunk to the wire; falls back to buffering for handle
/// flavors that can't stream. Returns 0 (backpressure: "wait for drain")
/// once the queued-but-unsent bytes pass the HWM, else 1.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_write(handle: i64, chunk: f64) -> i32 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let bytes = match jsvalue_to_body_bytes(chunk) {
        Some(b) => b,
        None => return 1,
    };
    if response_destroyed(response_root.get()) {
        return 0;
    }
    let ended = response_state(response_root.get())
        .map(|sr| sr.writable_ended)
        .unwrap_or(true);
    if ended {
        return i32::from(!refuse_ended_write(response_root.get(), 0));
    }
    if let Some(below_hwm) = stream_write(response_root.get(), &bytes) {
        return below_hwm as i32;
    }
    heap_implicit_head(response_root.get(), None);
    if let Some(sr) = response_state_mut(response_root.get())
        && !sr.writable_ended
    {
        sr.headers_sent = true;
        sr.buffered_body.extend_from_slice(&bytes);
    }
    if heap::is_response(response_root.get()) {
        heap::restate(response_root.get());
        heap::mark_header_sent(response_root.get());
    }
    1
}

/// The chunk of `res.write()` or `res.end()`, checked as Node checks it. It is
/// the Buffer of `encoding` on HTTP/2 and for any encoding but UTF-8, which
/// allocates. A chunk after the end has no type to check in `end()`, and is
/// dropped unless it is data.
pub(crate) fn checked_chunk(handle: i64, chunk: f64, encoding: f64, ends: bool) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let chunk = scope.root_nanbox(encoded_chunk(handle, chunk, encoding, ends));
    if js_node_http_res_strict_content_length(owner.get()) != 0 {
        check_declared_length(owner.get(), chunk.get(), ends);
    }
    chunk.get()
}

/// Node's `strictContentLength`: the body may not pass the declared length,
/// nor end before it.
#[cold]
fn check_declared_length(handle: i64, chunk: f64, ends: bool) {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let len = jsvalue_to_body_bytes(chunk).map_or(0, |bytes| bytes.len() as u64);
    let headers = header_values::snapshot(owner.get());
    let field = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name));
    let Some(declared) = field("content-length").and_then(|(_, v)| v.trim().parse::<u64>().ok())
    else {
        return;
    };
    let head_request = match req_handle_of(owner.get()) {
        0 => false,
        req => {
            let method = unsafe { perry_ffi::runtime_get(handle_to_pointer_f64(req), b"method") };
            crate::extract_string_value(method).is_some_and(|m| m == "HEAD")
        }
    };
    let Some(sr) = response_state_mut(owner.get()) else {
        return;
    };
    if sr.http2_compat
        || sr.writable_ended
        || sr.destroyed
        || field("transfer-encoding").is_some()
        || super::turnloop_serve::wire::body_forbidden(sr.status_code, "GET")
        || head_request
    {
        return;
    }
    let total = sr.strict_written + len;
    if total > declared || ends && total != declared {
        perry_ffi::throw_with_code(
            &format!(
                "Response body's content-length of {total} byte(s) does not match the \
                 content-length of {declared} byte(s) set in header"
            ),
            "ERR_HTTP_CONTENT_LENGTH_MISMATCH",
            perry_ffi::ErrorKind::Error,
        );
    }
    sr.strict_written = total;
}

fn encoded_chunk(handle: i64, chunk: f64, encoding: f64, ends: bool) -> f64 {
    unsafe extern "C" {
        fn js_util_types_is_uint8_array(value: f64) -> f64;
        fn js_buffer_is_encoding(value: f64) -> i32;
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let value = JsValue::from_bits(chunk.to_bits());
    let state = response_state(handle);
    let open = state.is_some_and(|sr| !sr.writable_ended && !sr.destroyed);
    if state.is_some_and(|sr| sr.http2_compat) {
        if ends && (value.is_undefined() || value.is_null()) || !open {
            return if ends { undefined } else { chunk };
        }
        return server_stream::chunk_buffer(chunk, Some(encoding));
    }
    let is_bytes = value.is_any_string()
        || unsafe { js_util_types_is_uint8_array(chunk) }.to_bits() == TAG_TRUE;
    if is_bytes && !crate::client_incoming_emitter::is_key(chunk) {
        let first = match value.is_any_string() && is_utf8(encoding) {
            true if heap::truthy(chunk) => FirstChunk::Text,
            // Node's `end("")` writes nothing.
            true if !ends => FirstChunk::EmptyText,
            _ => FirstChunk::Other,
        };
        if let Some(sr) = response_state_mut(handle) {
            sr.first = first;
        }
        let text = value.is_any_string();
        // An unknown name is refused later, and only on a chunked message.
        if text
            && !is_utf8(encoding)
            && unsafe { js_buffer_is_encoding(encoding) } != 0
            && let Some(bytes) = crate::client_incoming_read::unshift_bytes(chunk, encoding)
        {
            return crate::server::http2_server::buffer_value_from_bytes(&bytes);
        }
        return chunk;
    }
    if ends && (!open || !heap::truthy(chunk)) {
        return undefined;
    }
    if value.is_null() {
        perry_ffi::throw_with_code(
            "May not write null values to stream",
            "ERR_STREAM_NULL_VALUES",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    let expected = "of type string or an instance of Buffer or Uint8Array";
    server_stream::throw_invalid_type("chunk", expected, chunk)
}

/// Whether a string written with `encoding` joins its head: Node compares the
/// name, so `'utf-8'` does not.
pub(crate) fn is_utf8(encoding: f64) -> bool {
    !crate::is_string_value(encoding)
        || crate::extract_string_value(encoding)
            .is_none_or(|name| name.is_empty() || name == "utf8")
}

/// `res.write(chunk[, encoding][, callback])` — the full Node surface routed
/// from the static native dispatch table. The trailing `(encoding?,
/// callback?)` args arrive as raw NaN-boxed JSValues (`NA_JSV`); the callback
/// runs once the socket took the chunk. Returns a NaN-boxed boolean: `false` once
/// the buffered body passes the 16 KiB high-water mark (Node's backpressure
/// signal, which terminates `while (res.write(buf))` producer loops), else
/// `true` (#4909).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_write_full(
    handle: i64,
    chunk: f64,
    arg2: i64,
    arg3: i64,
) -> f64 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let callback_scope = perry_ffi::TransientRootScope::enter();
    let callback_root = callback_scope.root_addr(pick_trailing_callback(arg2, arg3));
    let encoding = response_scope.root_nanbox(f64::from_bits(arg2 as u64));
    let chunk = checked_chunk(handle, chunk, encoding.get(), false);
    let chunk = response_scope.root_nanbox(chunk);
    if refuse_destroyed_write(response_root.get(), callback_root.get()) {
        return f64::from_bits(TAG_FALSE);
    }
    let bytes = jsvalue_to_body_bytes(chunk.get());
    let ended = response_state(response_root.get())
        .map(|sr| sr.writable_ended)
        .unwrap_or(true);
    if ended {
        let refused = refuse_ended_write(response_root.get(), callback_root.get());
        return f64::from_bits(if refused { TAG_FALSE } else { TAG_TRUE });
    }
    let encoding = encoding.get().to_bits() as i64;
    throw_unknown_chunked_encoding(response_root.get(), chunk.get(), encoding);
    if let Some(b) = &bytes
        && let Some(below_hwm) = stream_write_with_cb(response_root.get(), b, callback_root.get())
    {
        queue_compat_callbacks(response_root.get());
        return f64::from_bits(if below_hwm { TAG_TRUE } else { TAG_FALSE });
    }
    let mut below_hwm = true;
    let mut accepted = false;
    heap_implicit_head(response_root.get(), None);
    if let Some(sr) = response_state_mut(response_root.get())
        && !sr.writable_ended
    {
        accepted = true;
        sr.headers_sent = true;
        if let Some(b) = &bytes {
            sr.buffered_body.extend_from_slice(b);
        }
        below_hwm = sr.buffered_body.len() <= DEFAULT_HIGH_WATER_MARK;
    }
    // Object-owned JS state may allocate or invoke a property accessor. End
    // the native borrow before touching it; reentrant JS may close the payload.
    if accepted && callback_root.get() != 0 {
        push_write_callback(response_root.get(), callback_root.get());
    }
    if super::response_payload::is_response(response_root.get()) {
        super::response_payload::restate(response_root.get());
    }
    f64::from_bits(if below_hwm { TAG_TRUE } else { TAG_FALSE })
}

/// `res.addTrailers(headers)` — store HTTP trailers emitted after the
/// response body, per Node's `ServerResponse.addTrailers`. Trailers carry
/// metadata that isn't known until the body has been produced.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_add_trailers(handle: i64, headers_value: f64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let v = JsValue::from_bits(headers_value.to_bits());
    if !v.is_pointer() {
        return;
    }
    let trailers = header_values::trailers(headers_value, false);
    if let Some(sr) = response_state_mut(response_root.get()) {
        if sr.writable_ended {
            return;
        }
        sr.trailers = trailers;
    }
    if super::response_payload::is_response(response_root.get()) {
        super::response_payload::restate(response_root.get());
    }
}

/// What `finalize_buffered_end` leaves for the caller to emit.
pub(crate) enum EndOutcome {
    /// Nothing is still on its way to the socket: the caller runs the tail
    /// with these `'finish'` / `'close'` listener lists.
    Immediate { finish: Vec<i64>, close: Vec<i64> },
    /// The socket write callback runs the whole tail once the response bytes
    /// have reached the OS.
    Deferred,
}

/// Finalize a buffered response: append the final chunk and hand it to the
/// connection's encoder. On an HTTP/1.1 connection the write callback owns the
/// tail (queued write callbacks, `'finish'`, the end callback, `'close'`) and
/// the result is `Deferred`; otherwise the `(finish, close)` listener lists
/// come back **without** being fired — the caller controls ordering so that
/// `res.end(cb)` runs write/end callbacks before `'finish'` (Node's contract,
/// where `'finish'` never precedes the end callback). Returns `None` if the
/// response was already ended or the handle is gone.
pub(crate) fn finalize_buffered_end(
    handle: i64,
    chunk: f64,
    end_callback: i64,
) -> Option<EndOutcome> {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    // The end callback is invoked after the flush, so it has to survive the
    // allocations in between; `implicit_header` below can also run a program's
    // `writeHead` (compression's on-headers).
    let end_callback = response_scope.root_addr(end_callback);
    // That same `implicit_header` call can trigger a moving collection, which
    // relocates a young chunk; re-read it from the root afterwards.
    let chunk_root = response_scope.root_nanbox(chunk);
    // A heap response commits its head on the object (node's `_implicitHeader`
    // writes `statusCode`, `statusMessage`, `_header`) before the wire reads it.
    heap_implicit_head(response_root.get(), Some(chunk_root.get()));
    let chunk = chunk_root.get();
    let v = JsValue::from_bits(chunk.to_bits());
    let final_chunk = if v.is_undefined() || v.is_null() {
        None
    } else {
        jsvalue_to_body_bytes(chunk)
    };

    // A streamed response has its head already: its values are not read again.
    let streamed = response_state(response_root.get()).is_some_and(|sr| sr.turnloop_streaming);
    let mut fields = if streamed {
        header_values::Snapshot::default()
    } else {
        header_values::dated_snapshot(response_root.get())
    };
    let has_explicit_length = fields.headers.iter().any(|(n, _)| {
        n.eq_ignore_ascii_case("content-length") || n.eq_ignore_ascii_case("transfer-encoding")
    });
    let socket = response_socket(response_root.get());
    let socket_destroyed = JsValue::from_bits(socket.to_bits()).is_pointer()
        && heap::truthy(if net::socket_link(socket).is_ok() {
            net::record_get(net::state(socket), "destroyed")
        } else {
            unsafe { perry_ffi::runtime_get(socket, b"destroyed") }
        });
    let sr = response_state_mut(response_root.get())?;
    if sr.writable_ended {
        return None;
    }
    if socket_destroyed {
        // node's `_writeRaw`: a destroyed socket takes nothing, and the write's
        // callback (`onFinish`: the end callbacks, then `'finish'`) never runs.
        // The response's `'close'` comes from its socket's.
        sr.writable_ended = true;
        heap::mark_ended(response_root.get());
        return Some(EndOutcome::Deferred);
    }

    // P5 streaming: the head already went to the wire on this thread, so the
    // final chunk and the trailer block are encoded and submitted directly.
    if sr.turnloop_streaming {
        let (conn, seq) = sr.turnloop.expect("streaming implies a turnloop target");
        let conn = conn.root(response_socket(response_root.get()));
        let trailers = sr.snapshot_trailers();
        sr.writable_ended = true;
        sr.writable_finished = true;
        sr.needs_drain = false;
        // node f9175a212c (`end`): a final chunk written while the message is
        // corked joins the buffered chunked writes, and the buffer goes out as
        // one chunk before the terminator. `end()` leaves the message uncorked.
        let mut chunk = final_chunk;
        if sr.corked != 0
            && !sr.chunked_buffer.is_empty()
            && let Some(c) = chunk.take()
        {
            sr.chunked_buffer.extend_from_slice(&c);
        }
        let buffered = std::mem::take(&mut sr.chunked_buffer);
        sr.corked = 0;
        // The last chunk of a chunked body goes out with the end marker, in one
        // write. Both are here only after a surplus `uncork()`: two chunks.
        let chunked = crate::server::turnloop_route::http1_chunked(&conn, seq) == Some(true);
        let mut last = buffered;
        if !last.is_empty() && (chunk.is_some() || !chunked) {
            let held = std::mem::take(&mut last);
            let _ = crate::server::turnloop_route::send_body(&conn, seq, &held);
        }
        match chunk {
            Some(c) if chunked => last = c,
            Some(c) => crate::server::turnloop_route::send_last(&conn, seq, c),
            None => {}
        }
        let deferred = crate::server::turnloop_route::finish_body_notified(
            &conn,
            seq,
            &last,
            &trailers,
            Some(&mut || {
                crate::server::response_end::flush_callback(response_root.get(), end_callback.get())
            }),
        );
        heap::mark_ended(response_root.get());
        crate::server::request::mark_connection_written(req_handle_of(response_root.get()));
        return Some(end_outcome(
            response_root.get(),
            deferred,
            end_callback.get(),
            true,
        ));
    }

    match final_chunk {
        Some(c) if sr.buffered_body.is_empty() => sr.buffered_body = c,
        Some(c) => sr.buffered_body.extend_from_slice(&c),
        None => {}
    }
    sr.headers_sent = true;
    sr.writable_ended = true;
    let auto_content_length = !has_explicit_length && sr.ensure_content_length();
    let body = std::mem::take(&mut sr.buffered_body);
    let has_data = !body.is_empty();
    let length = auto_content_length.then(|| body.len().to_string());
    let head_text = if heap::is_response(response_root.get()) {
        header_values::header_text(sr, &mut fields, length.as_deref())
    } else {
        None
    };
    let mut headers = fields.headers;
    if let Some(length) = length {
        headers.push(("Content-Length".into(), length));
    }
    let trailers = sr.snapshot_trailers();
    let shape = ResponseShape {
        status: sr.status_code,
        status_message: sr.status_message.clone(),
        headers,
        trailers,
        body,
        auto_content_length,
        removed: sr.removed,
        should_keep_alive: sr.should_keep_alive,
        first: sr.first,
    };
    let turnloop = sr.turnloop;
    store_rendered_head(response_root.get(), head_text);
    // P5: the handler, the codec and the socket are on the same thread, so
    // the response is encoded and submitted here. A response with no
    // connection (the connection's request was never delivered) has nowhere
    // to go, and is simply finished.
    let mut deferred = false;
    if let Some((conn, seq)) = turnloop {
        let conn = conn.root(response_socket(response_root.get()));
        deferred = crate::server::turnloop_route::send_response_notified(
            &conn,
            seq,
            shape,
            Some(&mut || {
                crate::server::response_end::flush_callback(response_root.get(), end_callback.get())
            }),
        );
    }
    if let Some(sr) = response_state_mut(response_root.get()) {
        sr.writable_finished = true;
    }
    heap::mark_ended(response_root.get());
    crate::server::request::mark_connection_written(req_handle_of(response_root.get()));
    Some(end_outcome(
        response_root.get(),
        deferred,
        end_callback.get(),
        has_data,
    ))
}

fn end_outcome(handle: i64, deferred: bool, end_callback: i64, has_data: bool) -> EndOutcome {
    if deferred {
        return EndOutcome::Deferred;
    }
    if response_state(handle).is_some_and(|sr| sr.http2_compat && sr.h2_stream == 0) {
        server_stream::follows_stream(handle);
    }
    let held = |sr: &&mut ServerResponse| sr.hold_tail || sr.h2_stream != 0;
    if let Some(sr) = get_handle_mut::<ServerResponse>(handle).filter(held) {
        if sr.destroyed && server_stream::writable_ended(sr.h2_stream) {
            // Its stream closed first, and runs no other tail.
            if sr.http2_compat && end_callback != 0 {
                server_stream::late_end(handle, sr.h2_stream, end_callback);
            }
            return EndOutcome::Deferred;
        }
        sr.held_end = Some(vec![(EndOf::Response, end_callback)]);
        sr.held_data = has_data;
        let stream = sr.h2_stream;
        server_stream::end_writable(stream, has_data);
        return EndOutcome::Deferred;
    }
    EndOutcome::Immediate {
        finish: response_event_listeners(handle, "finish"),
        close: response_event_listeners(handle, "close"),
    }
}

/// Flush the response head to the wire now and switch the response into
/// streaming mode: the status line + headers are written immediately, and
/// subsequent `res.write(...)` chunks flow
/// straight to the client (chunked transfer-encoding unless the handler set
/// Content-Length). This is what makes Node shapes like "send headers, keep
/// the response open, write later" (SSE, long-poll, `res.flushHeaders()`,
/// `res.write()` before an async gap) observable client-side before
/// `.end()`.
///
/// Returns `true` when the response is in streaming mode after the call.
/// Standalone (`assignSocket`) and bare `OutgoingMessage` handles keep the
/// buffered path, as does a response whose connection already died.
pub(crate) fn begin_streaming(handle: i64) -> bool {
    begin_streaming_head(handle, false)
}

/// [`begin_streaming`]; `defer_head` holds an HTTP/1 head back until the first
/// body bytes or the terminator, as node's corked first `write()` does.
pub(crate) fn begin_streaming_head(handle: i64, defer_head: bool) -> bool {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if response_state(response_root.get())
        .is_some_and(|sr| sr.turnloop_streaming && !sr.writable_ended)
    {
        return true;
    }
    let heap_head = heap::is_response(response_root.get())
        && response_state(response_root.get()).is_some_and(|sr| {
            sr.turnloop.is_some() && !(sr.turnloop_streaming || sr.standalone || sr.writable_ended)
        });
    if heap_head {
        // The streamed head is the object's committed head, as in `end`.
        heap_implicit_head(response_root.get(), None);
    }
    let mut fields = header_values::dated_snapshot(response_root.get());
    let Some(sr) = response_state_mut(response_root.get()) else {
        return false;
    };
    if sr.writable_ended {
        return false;
    }
    if sr.turnloop_streaming {
        return true;
    }
    if sr.standalone || sr.outgoing_message_only {
        return false;
    }
    let Some((conn, seq)) = sr.turnloop else {
        return false;
    };
    let head_text = if heap_head {
        header_values::header_text(sr, &mut fields, None)
    } else {
        None
    };
    let shape = ResponseShape {
        status: sr.status_code,
        status_message: sr.status_message.clone(),
        headers: fields.headers,
        trailers: Vec::new(),
        body: Vec::new(),
        auto_content_length: false,
        removed: sr.removed,
        should_keep_alive: sr.should_keep_alive,
        first: sr.first,
    };
    let conn = conn.root(response_socket(response_root.get()));
    let first = std::mem::take(&mut sr.buffered_body);
    sr.headers_sent = true;
    sr.turnloop_streaming = true;
    if !crate::server::turnloop_route::begin_stream(&conn, seq, shape, defer_head) {
        if let Some(sr) = response_state_mut(response_root.get()) {
            sr.turnloop_streaming = false;
        }
        return false;
    }
    if !first.is_empty() {
        let _ = crate::server::turnloop_route::send_body(&conn, seq, &first);
    }
    if heap_head {
        store_rendered_head(response_root.get(), head_text);
        heap::mark_header_sent(response_root.get());
    }
    true
}

/// If a streaming response previously hit backpressure (`res.write()`
/// returned `false`) and its queued bytes have since drained below the
/// HWM, clear the flag and return its `'drain'` listeners for the caller
/// (the pump) to fire. Empty otherwise.
#[cfg(test)]
pub(crate) fn take_drain_listeners_if_ready(handle: i64) -> Vec<i64> {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if !drain_ready(response_root.get()) {
        return Vec::new();
    }
    response_event_listeners(response_root.get(), "drain")
}

/// `'drain'` of a response that is a handle, then of its stream.
pub(crate) fn emit_drain(handle: i64) {
    let listeners = response_event_listeners(handle, "drain");
    crate::server::http2_server::emit(handle_to_pointer_f64(handle), &listeners, || []);
    if let Some(stream) = response_state(handle).map(|sr| sr.h2_stream) {
        server_stream::emit_own(stream, "drain");
    }
}

/// Streaming backpressure has cleared: consume the pending `'drain'`. A heap
/// response then emits it through its own `emit`; a legacy one fires its
/// listener table.
pub(crate) fn drain_ready(handle: i64) -> bool {
    if super::response_lean::is_lean(handle) {
        // It has streamed nothing.
        return false;
    }
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let socket = response_socket(response_root.get());
    let Some(sr) = response_state_mut(response_root.get()) else {
        return false;
    };
    if !sr.needs_drain || sr.writable_ended {
        return false;
    }
    let below = match sr.turnloop {
        Some((conn, seq)) if sr.turnloop_streaming => {
            crate::server::turnloop_route::writable_below_watermark(&conn.root(socket), seq)
        }
        _ => false,
    };
    if below {
        sr.needs_drain = false;
    }
    below
}

/// `res.flushHeaders()` — Node sends headers immediately even before
/// any body. Flushes the head to the wire and switches to the streaming
/// body path; falls back to marking headers-sent for handle flavors that
/// can't stream (standalone / bare OutgoingMessage).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_flush_headers(handle: i64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    heap_implicit_head(response_root.get(), None);
    if !begin_streaming(response_root.get()) {
        if let Some(sr) = response_state_mut(response_root.get()) {
            sr.headers_sent = true;
        }
        // node's flushHeaders stores the head (`_header`) even with no socket.
        store_encoded_head(response_root.get());
    }
}

/// `res.setTimeout(msecs[, callback])`: the timeout of the connection's socket,
/// which the response hears as `'timeout'`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_set_timeout(handle: i64, msecs: f64, callback: i64) -> i64 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    // An HTTP/2 response shares the timer of its request.
    if is_legacy_response_handle(handle) {
        crate::server::request::js_node_http_im_set_timeout(req_handle_of(handle), msecs, callback);
        return response_root.get();
    }
    let object = |address: i64| f64::from_bits(JsValue::from_object_ptr(address as *mut u8).bits());
    let root = |value: f64| response_scope.root_nanbox(value);
    if callback != 0 {
        let callback = root(object(callback));
        let event = root(f64::from_bits(
            JsValue::from_string_ptr(perry_ffi::alloc_string("timeout").as_raw()).bits(),
        ));
        let args = [event.get(), callback.get()];
        unsafe { perry_ffi::runtime_call(object(response_root.get()), b"on", &args) };
    }
    let socket = root(response_socket(response_root.get()));
    if JsValue::from_bits(socket.get().to_bits()).is_pointer() {
        crate::server::turnloop_serve::inactivity::watch(socket.get(), object(response_root.get()));
        unsafe { perry_ffi::runtime_call(socket.get(), b"setTimeout", &[msecs]) };
    }
    response_root.get()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_write_early_hints(
    handle: i64,
    hints: f64,
    callback: i64,
) {
    write_early_hints(handle, hints, callback);
}

/// `res.writeEarlyHints(hints[, callback])`: send a 103 ahead of the head.
/// Whether it was sent, which HTTP/2 answers with.
pub(crate) fn write_early_hints(handle: i64, hints: f64, callback: i64) -> bool {
    let scope = perry_ffi::TransientRootScope::enter();
    let response = scope.root_addr(handle);
    let hints = scope.root_nanbox(hints);
    let callback = scope.root_addr(callback);
    let map = match unsafe { read_string_header(js_json_stringify(hints.get(), 0)) }
        .and_then(|json| serde_json::from_str(&json).ok())
    {
        Some(serde_json::Value::Object(map)) => map,
        _ => server_stream::throw_invalid_type("hints", "of type object", hints.get()),
    };
    let http2 = response_state(response.get()).is_some_and(|sr| sr.http2_compat);
    let link = map.get("link").unwrap_or(&serde_json::Value::Null);
    if link.is_null() && !http2 {
        return false;
    }
    let is_valid = |link: &serde_json::Value| link.as_str().is_some_and(is_valid_link_header);
    let valid = match link {
        serde_json::Value::Array(links) => links.iter().all(is_valid),
        link => is_valid(link),
    };
    if !valid {
        header_values::throw_invalid_argument(
            "The argument 'hints' must be an array or string of format \"</styles.css>; rel=preload; as=style\".",
            unsafe { js_get_property(hints.get(), b"link".as_ptr() as i64, 4) },
        );
    }
    if link.as_array().is_some_and(Vec::is_empty) {
        return false;
    }
    let mut fields = vec![("Link".to_string(), header_text(link, ", "))];
    let names = scope.root_nanbox(header_values::names(hints.get()));
    for index in 0..header_values::array_len(names.get()) {
        let name = header_values::array_get(names.get(), index);
        let name = JsValue::from_bits(name.to_bits()).to_owned_string();
        let Some((name, value)) = name.as_ref().and_then(|name| map.get_key_value(name)) else {
            continue;
        };
        if name == "link" {
            continue;
        }
        header_values::check_name("Header name", name);
        if !header_values::json_is_valid(value) {
            header_values::throw_invalid_char("header content", name);
        }
        fields.push((
            name.clone(),
            header_text(value, if http2 { ", " } else { "," }),
        ));
    }
    if http2 {
        fields.rotate_left(1);
    }
    let Some(sr) = response_state(response.get()) else {
        return false;
    };
    let (sent, route) = (sr.headers_sent || sr.header_committed, sr.turnloop);
    if sent && !http2 {
        throw_headers_sent(response.get(), "write");
    }
    let Some((conn, seq)) = route else {
        return false;
    };
    let conn = conn.root(response_socket(response.get()));
    if http2 {
        return crate::server::turnloop_route::send_informational(&conn, seq, 103, &fields);
    }
    let mut head = String::from("HTTP/1.1 103 Early Hints\r\n");
    for (name, value) in &fields {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let head = crate::latin1::encode(head);
    let mut notify = || handle_to_pointer_f64(callback.get());
    let notify = (callback.get() != 0).then_some(&mut notify as &mut dyn FnMut() -> f64);
    crate::server::turnloop_route::send_interim(&conn, seq, &head, notify);
    true
}

/// A field value as JavaScript makes a string of it, its list joined.
fn header_text(value: &serde_json::Value, separator: &str) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Array(items) => {
            let items: Vec<String> = items.iter().map(|item| header_text(item, ",")).collect();
            items.join(separator)
        }
        other => other.to_string(),
    }
}

/// `res.on(event, cb)` — register a listener.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_on(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    let callback_scope = perry_ffi::TransientRootScope::enter();
    let callback_root = callback_scope.root_addr(callback);
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
    if heap::is_response(response_root.get()) {
        // A heap response is node's emitter: its listeners live in its
        // `_events`, through `EventEmitter.prototype.on`.
        return heap::add_listener(response_root.get(), b"on", &event, callback_root.get());
    }
    let mut should_fire_now = false;
    if let Some(sr) = get_handle_mut::<ServerResponse>(response_root.get()) {
        sr.listeners
            .entry(event.clone())
            .or_default()
            .push(callback_root.get());
        // If `.end()` already fired, late listeners for `'finish'` /
        // `'close'` should still see them (Node fires them
        // asynchronously, so a late `on` registration is racy but
        // observed; our synchronous emit means we fire on
        // registration if already done).
        if sr.writable_finished && sr.held_end.is_none() && (event == "finish" || event == "close")
        {
            should_fire_now = true;
        }
    } else {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if should_fire_now {
        let this = handle_to_pointer_f64(response_root.get());
        call_program(this, callback_root.get(), || []);
    }
    handle_to_pointer_f64(response_root.get())
}

/// `res.once(event, cb)` — register a one-shot listener. Mirrors
/// `js_node_http_res_on` but stores into `once_listeners`, which every
/// event-consumption site drains via [`take_event_listeners`] after firing so
/// the listener runs exactly once (Node's `EventEmitter.once` contract).
///
/// Without this the `once` dispatch arm did not exist at all: `res.once(...)`
/// fell through to a no-op, so Perry's `createReadStream().pipe(res)` pump —
/// which re-arms `res.once('drain')` after each backpressure pause — never got
/// its drain callback and stalled after the first 64 KB chunk, truncating every
/// static file larger than the high-water mark.
///
/// # Safety
/// FFI entry; `event_name_ptr` must be a valid `StringHeader` for its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_once(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    let callback_scope = perry_ffi::TransientRootScope::enter();
    let callback_root = callback_scope.root_addr(callback);
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
    if heap::is_response(response_root.get()) {
        // A heap response is node's emitter: its listeners live in its
        // `_events`, through `EventEmitter.prototype.once`.
        return heap::add_listener(response_root.get(), b"once", &event, callback_root.get());
    }
    let compat =
        get_handle::<ServerResponse>(response_root.get()).is_some_and(|sr| sr.http2_compat);
    if compat {
        crate::server::http2_server::emitter::add(
            response_root.get(),
            &event,
            callback_root.get(),
            true,
            false,
        );
        return handle_to_pointer_f64(response_root.get());
    }
    let mut should_fire_now = false;
    if let Some(sr) = get_handle_mut::<ServerResponse>(response_root.get()) {
        // `finish`/`close` already fired: run immediately without storing,
        // matching the late-registration behavior of `js_node_http_res_on`.
        if sr.writable_finished && sr.held_end.is_none() && (event == "finish" || event == "close")
        {
            should_fire_now = true;
        } else {
            sr.once_listeners
                .entry(event)
                .or_default()
                .push(callback_root.get());
        }
    } else {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if should_fire_now {
        let this = handle_to_pointer_f64(response_root.get());
        call_program(this, callback_root.get(), || []);
    }
    handle_to_pointer_f64(response_root.get())
}

/// Listeners to fire for `event`: persistent `on` listeners (cloned, retained)
/// followed by one-shot `once` listeners (removed, so they fire exactly once).
pub(crate) fn take_event_listeners(sr: &mut ServerResponse, event: &str) -> Vec<i64> {
    let mut out = sr.listeners.get(event).cloned().unwrap_or_default();
    if let Some(once) = sr.once_listeners.remove(event) {
        out.extend(once);
    }
    out
}

// ============================================================================
// Allocation helper used by server.rs
// ============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_outgoing_message_new() -> i64 {
    super::ensure_gc_scanner_registered();
    register_handle(ServerResponse::outgoing_message())
}

// ============================================================================
// #4904: standalone `new http.ServerResponse(req)` + `assignSocket` support
// ============================================================================

// `new http.ServerResponse(req)` — a response not bound to a live
// connection. `req` contributes only the method (Node skips the body on
// flush when it was a HEAD request); writes buffer until `.end()`, which
// flushes through the socket assigned via `res.assignSocket(socket)`.
// Born on the response layout (`SERVER_RESPONSE`); node's constructor reads
// the request's `method`, its HTTP version and, below 1.1, `headers.te`.
perry_ffi::realm_decl! { "node:http.ServerResponse", effects = { reads(field(arg(0), method), field(arg(0), httpVersionMajor), field(arg(0), httpVersionMinor), field(field(arg(0), headers), te)); returns(born(SERVER_RESPONSE, proto = "node:http.ServerResponse.prototype")) } }
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_server_response_standalone_new(req: f64) -> i64 {
    unsafe {
        // Dispatch registration is independent of transport roots and pumps.
        // A response can be the program's first HTTP object.
        super::dispatch_ext::ensure_dispatch_extensions_registered();
        let scope = perry_ffi::TransientRootScope::enter();
        let req = scope.root_nanbox(req);
        heap::alloc(standalone_state(req.get()), req.get())
    }
}

/// `ServerResponse.call(this, req)` / `super(req)`: the response is `this`
/// (node's constructor initializes it), so the native state attaches to it.
/// Returns `this`, or 0 when it cannot carry a response.
///
/// # Safety
/// FFI entry; `this` and `req` are live JS values.
pub(crate) unsafe fn server_response_construct_this(this: f64, req: f64) -> i64 {
    unsafe {
        super::dispatch_ext::ensure_dispatch_extensions_registered();
        let scope = perry_ffi::TransientRootScope::enter();
        let this = scope.root_nanbox(this);
        let req = scope.root_nanbox(req);
        if !heap::attach_to(this.get(), standalone_state(req.get()), req.get()) {
            return 0;
        }
        (this.get().to_bits() & PTR_MASK) as i64
    }
}

/// `OutgoingMessage.call(this)` / `super()`: node's constructor fields on
/// `this` (perry-runtime's `js_node_http_outgoing_message_init`). Returns
/// `this`.
///
/// # Safety
/// FFI entry; `this` is a live JS value.
pub(crate) unsafe fn outgoing_message_construct_this(this: f64) -> i64 {
    unsafe {
        unsafe extern "C" {
            fn js_node_http_outgoing_message_init(this: f64);
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let this = scope.root_nanbox(this);
        js_node_http_outgoing_message_init(this.get());
        (this.get().to_bits() & PTR_MASK) as i64
    }
}

/// The native state of a response not bound to a live connection. `req`
/// contributes only the method (a HEAD response has no body on flush).
unsafe fn standalone_state(req: f64) -> ResponseState {
    unsafe {
        let mut sr = ResponseState::new();
        sr.standalone = true;
        sr.send_date = false;
        if JsValue::from_bits(req.to_bits()).is_pointer() {
            let m = perry_ffi::runtime_get(req, b"method");
            // Heap or inline SSO (`"GET"`, `"POST"` built at runtime, #11519).
            if let Some(method) = JsValue::from_bits(m.to_bits()).to_owned_string() {
                sr.standalone_req_method = Some(method);
            }
        }
        sr
    }
}

/// `res.assignSocket(socket)` — wire a (possibly userland) Writable as the
/// flush target. Node throws `ERR_HTTP_SOCKET_ASSIGNED` on a second call.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_assign_socket(handle: i64, socket: f64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let socket = response_scope.root_nanbox(socket);
    let already = response_state(response_root.get())
        .map(|_| !JsValue::from_bits(response_socket(response_root.get()).to_bits()).is_undefined())
        .unwrap_or(false);
    if already {
        perry_ffi::throw_with_code(
            "Socket already assigned",
            "ERR_HTTP_SOCKET_ASSIGNED",
            perry_ffi::ErrorKind::Error,
        );
    }
    if let Some(sr) = response_state_mut(response_root.get()) {
        sr.standalone = true;
    }
    set_response_socket(response_root.get(), socket.get());
    heap::relay_socket_close(response_root.get(), socket.get());
}

/// `res.detachSocket(socket)` — counterpart of `assignSocket`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_detach_socket(handle: i64, _socket: f64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    set_response_socket(response_root.get(), f64::from_bits(TAG_UNDEFINED));
}

/// `res.write(chunk[, encoding][, callback])` — callback-aware variant of
/// `js_node_http_res_write`. The callback runs once the socket took the chunk;
/// that of a buffered body waits for `.end()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_write_with_cb(handle: i64, chunk: f64, callback: i64) -> i32 {
    let callback_scope = perry_ffi::TransientRootScope::enter();
    let callback_root = callback_scope.root_addr(callback);
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    // Both calls below can run JS that moves a young chunk (see
    // `finalize_buffered_end`).
    let chunk_root = response_scope.root_nanbox(chunk);
    if refuse_destroyed_write(response_root.get(), callback_root.get()) {
        return 0;
    }
    if refuse_ended_write(response_root.get(), callback_root.get()) {
        return 0;
    }
    implicit_header(response_root.get(), None);
    let bytes = jsvalue_to_body_bytes(chunk_root.get());
    // Honor streaming mode (after `res.flushHeaders()` / a prior streamed
    // `res.write`) exactly like `js_node_http_res_write`: the chunk must go down
    // the stream channel, NOT into `buffered_body`. Without this, a streamed
    // response whose chunks arrive via the callback-aware dispatch arm
    // (`res.write(chunk)` from Next's `pipeToNodeResponse` WritableStream)
    // buffered every chunk while `.end()` took the stream-finalize path — which
    // only sends the final `.end(chunk)` arg and drops `buffered_body` entirely,
    // so the JSON API-route body never reached the wire (HTTP 200, 0 bytes).
    // #5437 (Next.js app-route response pipe).
    if let Some(b) = &bytes {
        let ended = response_state(response_root.get())
            .map(|sr| sr.writable_ended)
            .unwrap_or(true);
        if !ended
            && let Some(below_hwm) =
                stream_write_with_cb(response_root.get(), b, callback_root.get())
        {
            return below_hwm as i32;
        }
    }
    // #4909 — real backpressure boolean (mirrors `js_node_http_res_write_full`
    // on the static path): `false` past the 16 KiB high-water mark, so dynamic
    // `while (res.write(buf, cb))` producer loops terminate.
    let mut below_hwm = true;
    let mut accepted = false;
    if let Some(sr) = response_state_mut(response_root.get())
        && !sr.writable_ended
    {
        accepted = true;
        sr.headers_sent = true;
        if let Some(b) = &bytes {
            sr.buffered_body.extend_from_slice(b);
        }
        below_hwm = sr.buffered_body.len() <= DEFAULT_HIGH_WATER_MARK;
    }
    // Object-owned JS state may allocate or invoke a property accessor. End
    // the native borrow before touching it; reentrant JS may close the payload.
    if accepted && callback_root.get() != 0 {
        push_write_callback(response_root.get(), callback_root.get());
    }
    if accepted && heap::is_response(response_root.get()) {
        heap::restate(response_root.get());
        heap::mark_header_sent(response_root.get());
    }
    if below_hwm { 1 } else { 0 }
}

/// Invoke `socket.write(chunk)` on an arbitrary JS value through the
/// runtime's dynamic method-call path.
pub(crate) unsafe fn socket_write(socket: f64, chunk: &[u8]) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_nanbox(socket);
        let chunk_val = match std::str::from_utf8(chunk) {
            Ok(text) => {
                f64::from_bits(JsValue::from_string_ptr(alloc_string(text).as_raw()).bits())
            }
            Err(_) => super::http2_server::buffer_value_from_bytes(chunk),
        };
        let args = [chunk_val];
        let _ = perry_ffi::runtime_call(socket.get(), b"write", &args);
    }
}

fn jsvalue_truthy(value: f64) -> bool {
    let v = JsValue::from_bits(value.to_bits());
    if v.is_bool() {
        v.to_bool()
    } else if v.is_undefined() || v.is_null() {
        false
    } else if v.is_number() {
        v.to_number() != 0.0
    } else {
        true
    }
}

pub(crate) fn _force_link_helpers(v: f64) -> bool {
    f64::from_bits(TAG_NULL) == v
}

#[path = "response_turnloop.rs"]
pub(crate) mod turnloop_shape;
pub(crate) use turnloop_shape::{
    ResponseRoute, alloc_h2_writer, alloc_http1_server_response_for_turnloop,
    alloc_server_response_for_turnloop, exchange_response, limit_exchange, req_handle_of,
    request_keeps_alive, response_route, stream_receiver_gone,
};
pub(crate) use turnloop_shape::{retire_h2, write_interim};

#[cfg(test)]
#[path = "response_tests.rs"]
mod tests;

// State is owned either by an in-flight transport handle or by an ordinary
// standalone response's traced payload. The latter is never registered.
#[inline]
pub(crate) fn is_legacy_response_handle(handle: i64) -> bool {
    (handle as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR
}
pub(crate) fn response_state(handle: i64) -> Option<&'static ResponseState> {
    if is_legacy_response_handle(handle) {
        get_handle::<ServerResponse>(handle).map(|r| &r.state)
    } else {
        unsafe { super::response_payload::state(handle) }.map(|r| &*r)
    }
}
pub(crate) fn response_state_mut(handle: i64) -> Option<&'static mut ResponseState> {
    if is_legacy_response_handle(handle) {
        get_handle_mut::<ServerResponse>(handle).map(|r| &mut r.state)
    } else {
        unsafe { super::response_payload::state(handle) }
    }
}

/// node's `onServerResponseClose` for a response whose connection died before
/// it ended: it is destroyed, and `'close'` fires once.
pub(crate) fn close_abandoned_response(handle: i64) {
    if heap::is_response(handle) {
        let roots = perry_ffi::TransientRootScope::enter();
        let owner = roots.root_addr(handle);
        if heap::close_emitted(owner.get()) {
            return;
        }
        heap::mark_destroyed(owner.get());
        heap::emit_close(owner.get());
        return;
    }
    // An `Http2Stream` closes its own pair.
    let Some(state) = response_state_mut(handle).filter(|state| state.h2_stream == 0) else {
        return;
    };
    if std::mem::replace(&mut state.destroyed, true) {
        return;
    }
    crate::server::response_end::close_pair(handle);
}

/// Whether the response's `'close'` has fired. A numeric response has no
/// close latch: an ended or destroyed one counts as closed, unless its tail is
/// still held.
pub(crate) fn response_close_emitted(handle: i64) -> bool {
    if heap::is_response(handle) {
        return heap::close_emitted(handle);
    }
    get_handle::<ServerResponse>(handle)
        .is_none_or(|s| s.held_end.is_none() && (s.writable_ended || s.destroyed))
}

pub(crate) fn response_destroyed(handle: i64) -> bool {
    if let Some(v) = heap::field(handle, b"destroyed") {
        return heap::truthy(v);
    }
    response_state(handle).is_some_and(|s| s.destroyed)
}

pub(crate) fn response_socket(handle: i64) -> f64 {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if super::response_payload::is_response(response_root.get()) {
        super::response_payload::get(response_root.get(), ResponseKey::Socket)
    } else {
        get_handle::<ServerResponse>(response_root.get())
            .map_or(f64::from_bits(TAG_UNDEFINED), |r| r.standalone_socket)
    }
}
pub(crate) fn set_response_socket(handle: i64, socket: f64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if super::response_payload::is_response(response_root.get()) {
        super::response_payload::set(response_root.get(), ResponseKey::Socket, socket);
    } else if let Some(r) = get_handle_mut::<ServerResponse>(response_root.get()) {
        r.standalone_socket = socket;
    }
}
pub(crate) fn push_write_callback(handle: i64, cb: i64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if super::response_payload::is_response(response_root.get()) {
        super::response_payload::push(response_root.get(), ResponseKey::WriteCallbacks, cb);
    } else if let Some(r) = get_handle_mut::<ServerResponse>(response_root.get()) {
        r.pending_write_callbacks.push(cb);
    }
}
pub(crate) fn has_write_callbacks(handle: i64) -> bool {
    if heap::is_response(handle) {
        return heap::get_existing(handle, ResponseKey::WriteCallbacks).to_bits() != TAG_UNDEFINED;
    }
    get_handle::<ServerResponse>(handle).is_some_and(|r| !r.pending_write_callbacks.is_empty())
}
/// Node's `write()` after `destroy()` sends nothing: its callback gets the error
/// and no `'error'` is emitted.
fn refuse_destroyed_write(handle: i64, callback: i64) -> bool {
    // A `destroyed` accessor of the program runs here and can collect.
    let scope = perry_ffi::TransientRootScope::enter();
    let response = scope.root_addr(handle);
    let callback = scope.root_addr(callback);
    if !response_destroyed(response.get()) {
        return false;
    }
    if callback.get() != 0 {
        push_write_callback(response.get(), callback.get());
        response_cork::queue_write_callbacks(response.get(), true);
    }
    true
}
/// Node's `write()` after `end()` sends nothing: a tick gives the error to its
/// callback and then to the listeners of `'error'`.
#[cold]
fn refuse_ended_write(handle: i64, callback: i64) -> bool {
    let compat = match response_state(handle) {
        Some(sr) if sr.writable_ended => sr.http2_compat,
        _ => return false,
    };
    response_cork::queue_write_after_end(handle, callback, compat);
    true
}
/// The callback of a `write()` of an HTTP/2 compat response, which has no
/// socket write of its own to wait for.
pub(crate) fn queue_compat_callbacks(handle: i64) {
    if response_state(handle).is_some_and(|sr| sr.http2_compat) {
        response_cork::queue_write_callbacks(handle, false);
    }
}
pub(crate) fn take_write_callbacks(handle: i64) -> Vec<i64> {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if super::response_payload::is_response(response_root.get()) {
        super::response_payload::callbacks(response_root.get(), ResponseKey::WriteCallbacks, true)
    } else {
        get_handle_mut::<ServerResponse>(response_root.get())
            .map(|r| std::mem::take(&mut r.pending_write_callbacks))
            .unwrap_or_default()
    }
}
/// The write callbacks of an HTTP/2 response, except the newest `waiting`.
pub(crate) fn take_sent_callbacks(handle: i64, waiting: usize) -> Vec<i64> {
    let Some(sr) = get_handle_mut::<ServerResponse>(handle) else {
        return Vec::new();
    };
    let callbacks = &mut sr.pending_write_callbacks;
    let due = callbacks.len().saturating_sub(waiting);
    callbacks.drain(..due).collect()
}
pub(crate) fn response_event_listeners(handle: i64, event: &str) -> Vec<i64> {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if heap::is_response(response_root.get()) {
        // Fired through the object's own `emit` (`response_payload::emit`).
        Vec::new()
    } else {
        get_handle_mut::<ServerResponse>(response_root.get())
            .map(|r| take_event_listeners(r, event))
            .unwrap_or_default()
    }
}

#[path = "response_header_values.rs"]
pub(crate) mod header_values;
#[cfg(test)]
#[path = "response_header_values_tests.rs"]
mod header_values_tests;
