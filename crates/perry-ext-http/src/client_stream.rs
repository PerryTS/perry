//! The writing half of a client request: Node's `OutgoingMessage`.
//!
//! The first `write()`, `end()` or `flushHeaders()` renders the head, which
//! fixes how the body is framed. What the program writes waits in
//! [`Outgoing::queue`] until the request has a connected socket, and from then
//! on goes to that socket at the end of the tick, so that one tick's writes and
//! the head share a packet and one chunk. Nothing here keeps a sent byte.

use super::*;
use perry_ext_net::native_transport as net;
use perry_ffi::{js_function_info, JsThis, TransientRootScope, FN_BUILTIN};
use server::response_end::call_program;
use std::collections::VecDeque;
use std::io::Write as _;

/// Node's default `highWaterMark`: `write()` answers `false` from here on.
pub(crate) const HIGH_WATER_MARK: usize = 64 * 1024;

unsafe extern "C" {
    fn js_queue_next_tick(callback: i64);
    fn js_util_types_is_uint8_array(value: f64) -> f64;
    fn js_buffer_is_encoding(value: f64) -> i32;
}

/// Body bytes and the callbacks of the `write()` calls they came from.
#[derive(Default)]
struct Part {
    bytes: Vec<u8>,
    callbacks: Vec<i64>,
}

/// One write to the socket that has not completed.
struct Batch {
    callbacks: Vec<i64>,
    /// It ends the request.
    last: bool,
}

#[derive(Default)]
pub(crate) struct Outgoing {
    rendered: bool,
    /// The rendered head, until the socket takes it.
    head: Vec<u8>,
    /// `req._header`: the same bytes, which stay.
    head_text: Vec<u8>,
    /// The head goes out even if no body byte follows.
    due: bool,
    chunked: bool,
    /// `Connection: Upgrade`: a `101` hands the socket over.
    upgrade: bool,
    /// `Connection: close`.
    closes: bool,
    /// `options.headers` as a raw array: the lines of the head.
    raw: Option<Vec<(String, String)>>,
    /// The implicit fields `removeHeader()` took out.
    pub(crate) removed: Removed,
    trailer: String,
    /// Framed bytes the socket does not have.
    queue: Part,
    /// Body bytes written while corked, which go out as one chunk.
    chunk: Part,
    /// Node counts below zero too, and any count but zero corks.
    corked: i32,
    /// The corks of the socket, which hold `queue` back.
    socket_corked: u32,
    /// The program sees the socket.
    pub(crate) assigned: bool,
    /// The transport has the exchange.
    pub(crate) dialed: bool,
    /// The program saw the socket, so the request may write to it.
    pub(crate) dispatched: bool,
    batches: VecDeque<Batch>,
    end_callbacks: Vec<i64>,
    /// The next flush ends the request.
    last: bool,
    pub(crate) need_drain: bool,
    /// The socket took the whole request.
    finished: bool,
    /// The write that ends the request, when nothing waits for it to complete:
    /// [`finished`] and [`watch`] ask the socket.
    unwatched: Option<u64>,
    /// Why it never will (NaN-boxed; 0 = it may).
    failure: u64,
    /// The response ended first: the socket is released with `'finish'`.
    pub(crate) release_due: bool,
    /// `setNoDelay()` and `setSocketKeepAlive()` from before the socket.
    deferred: Vec<(&'static str, Vec<f64>)>,
}

#[derive(Default)]
pub(crate) struct Removed {
    pub(crate) connection: bool,
    pub(crate) length: bool,
    pub(crate) encoding: bool,
}

impl Outgoing {
    /// `raw` is `options.headers` as an array; `bare` leaves out Node's own
    /// fields (`setDefaultHeaders: false`).
    pub(crate) fn new(raw: Option<Vec<(String, String)>>, bare: bool) -> Self {
        Self {
            raw,
            removed: Removed {
                connection: bare,
                length: bare,
                encoding: bare,
            },
            ..Self::default()
        }
    }

    pub(crate) fn rendered(&self) -> bool {
        self.rendered
    }

    pub(crate) fn corked(&self) -> i32 {
        self.corked
    }

    /// Every closure address held here.
    pub(crate) fn callbacks_mut(&mut self) -> impl Iterator<Item = &mut i64> {
        self.queue
            .callbacks
            .iter_mut()
            .chain(&mut self.chunk.callbacks)
            .chain(&mut self.end_callbacks)
            .chain(
                self.batches
                    .iter_mut()
                    .flat_map(|batch| &mut batch.callbacks),
            )
    }

    pub(crate) fn callbacks(&self) -> impl Iterator<Item = &i64> {
        self.queue
            .callbacks
            .iter()
            .chain(&self.chunk.callbacks)
            .chain(&self.end_callbacks)
            .chain(self.batches.iter().flat_map(|batch| &batch.callbacks))
    }

    pub(crate) fn failure_mut(&mut self) -> &mut u64 {
        &mut self.failure
    }

    pub(crate) fn failure(&self) -> u64 {
        self.failure
    }

    /// The socket has the whole request, and no callback waits here.
    pub(crate) fn sent(&self) -> bool {
        (self.finished || self.unwatched.is_some()) && self.end_callbacks.is_empty()
    }

    /// The request leaves its socket, which has all of it.
    pub(crate) fn settle(&mut self) {
        self.finished |= self.unwatched.take().is_some();
    }

    /// Move the corked bytes to the queue, as one chunk.
    fn close_chunk(&mut self) {
        let part = std::mem::take(&mut self.chunk);
        self.queue.callbacks.extend(part.callbacks);
        frame(&mut self.queue.bytes, &part.bytes);
    }
}

fn frame(out: &mut Vec<u8>, bytes: &[u8]) {
    if !bytes.is_empty() {
        let _ = write!(out, "{:x}\r\n", bytes.len());
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    }
}

fn request_of(handle: Handle) -> Option<&'static mut ClientRequestHandle> {
    get_handle_mut::<ClientRequestHandle>(handle)
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn null() -> f64 {
    f64::from_bits(TAG_NULL)
}

fn stream_error(message: &str, code: &str) -> f64 {
    f64::from_bits(
        perry_ffi::error_value_with_code(message, code, perry_ffi::ErrorKind::Error).bits(),
    )
}

fn destroyed_error(call: &str) -> f64 {
    let message = format!("Cannot call {call} after a stream was destroyed");
    stream_error(&message, "ERR_STREAM_DESTROYED")
}

/// What a write that was under way hears of a destroyed request: the error the
/// program gave, if any.
fn lost_error(handle: Handle) -> f64 {
    match request_of(handle).map_or(0, |request| request.out.failure) {
        0 => destroyed_error("write"),
        error => f64::from_bits(error),
    }
}

/// `req.destroy(error)` takes the socket down with `error`.
pub(crate) fn fail_with(handle: Handle, error: f64) {
    if let Some(request) = request_of(handle).filter(|request| request.out.assigned) {
        request.out.failure = error.to_bits();
    }
}

fn socket_of(request: &ClientRequestHandle) -> Option<f64> {
    (request.socket_handle != 0)
        .then(|| f64::from_bits(JsValue::from_object_ptr(request.socket_handle as *mut u8).bits()))
}

/// `req.writableLength`.
pub(crate) fn writable_length(handle: Handle) -> usize {
    let Some(request) = request_of(handle) else {
        return 0;
    };
    let out = &request.out;
    let chunk = match out.chunk.bytes.len() {
        0 => 0,
        len => len + format!("{len:x}").len() + 4,
    };
    let head = match out.due || chunk != 0 || !out.queue.bytes.is_empty() {
        true => out.head.len(),
        false => 0,
    };
    let held = head + out.queue.bytes.len() + chunk;
    let sent = socket_of(request).filter(|_| out.dispatched);
    held + sent.map_or(0, net::pending_bytes)
}

// ------------------------------------------------------------------
// The head
// ------------------------------------------------------------------

/// Throw what Node throws for a header call that comes after the head.
pub(crate) fn check_open_head(handle: Handle, call: &str) {
    if request_of(handle).is_some_and(|request| request.out.rendered) {
        perry_ffi::throw_with_code(
            &format!("Cannot {call} headers after they are sent to the client"),
            "ERR_HTTP_HEADERS_SENT",
            perry_ffi::ErrorKind::Error,
        );
    }
}

/// `req._header`: the text of the head, once it is rendered.
pub(crate) fn head_text(handle: Handle) -> Option<String> {
    let request = request_of(handle).filter(|request| request.out.rendered)?;
    Some(
        request
            .out
            .head_text
            .iter()
            .map(|byte| *byte as char)
            .collect(),
    )
}

/// `req.useChunkedEncodingByDefault` where the program set it: whether a body is
/// announced. Otherwise the method says so.
fn announces_body(handle: Handle) -> Option<bool> {
    let own = perry_ffi::native_handle_props(handle).filter(|bag| *bag != 0)?;
    let name = b"useChunkedEncodingByDefault";
    let value = unsafe { perry_ffi::runtime_get(f64::from_bits(own), name) };
    (value.to_bits() != TAG_UNDEFINED).then(|| server::response_payload::truthy(value))
}

/// Node's `_storeHeader`. `length` is the size of a body that is known as a
/// whole. An `Expect` head leaves at once.
pub(crate) fn render_head(handle: Handle, length: Option<usize>) {
    let lines = head_lines(handle);
    let announces_body = announces_body(handle);
    let Some(request) = request_of(handle) else {
        return;
    };
    let agent = f64::from_bits(request.agent_bits);
    let has_agent = request.agent_bits != 0 && !is_nullish(agent);
    let keeps = has_agent && agent::connect::keeps_alive(agent);
    let head = client_turnloop::render(client_turnloop::HeadOf {
        method: &request.method,
        target: &request_target::path(request),
        lines: &lines,
        length,
        announces_body,
        keeps,
        removed: std::mem::take(&mut request.out.removed),
    });
    let Some(head) = head else {
        perry_ffi::throw_with_code(
            "Trailers are invalid with this transfer encoding",
            "ERR_HTTP_TRAILER_INVALID",
            perry_ffi::ErrorKind::Error,
        );
    };
    let out = &mut request.out;
    out.rendered = true;
    out.chunked = head.chunked;
    out.upgrade = head.upgrade;
    out.closes = head.closes;
    out.head_text = head.bytes.clone();
    out.head = head.bytes;
    if head.expects {
        out.due = true;
        flush(handle);
    }
}

/// The header lines the program set. Its values become text here, which can run
/// its code.
fn head_lines(handle: Handle) -> Vec<(String, String)> {
    let Some(request) = request_of(handle) else {
        return Vec::new();
    };
    if let Some(lines) = request.out.raw.take() {
        return lines;
    }
    // Text was checked when it was set.
    if let Some(lines) = request.headers.lines() {
        return lines;
    }
    let scope = TransientRootScope::enter();
    let names: Vec<_> = request.headers.names().map(String::from).collect();
    let values: Vec<_> = request
        .headers
        .values()
        .map(|value| scope.root_nanbox(f64::from_bits(value)))
        .collect();
    let mut lines = Vec::with_capacity(names.len());
    for (name, value) in names.iter().zip(values) {
        header_values::render_value(name, value.get(), &mut lines);
    }
    header_values::check_lines(&lines);
    lines
}

// ------------------------------------------------------------------
// write, end, cork
// ------------------------------------------------------------------

/// The body bytes of a chunk, checked as Node checks it.
fn chunk_bytes(handle: Handle, chunk: f64, encoding: f64) -> Vec<u8> {
    let value = JsValue::from_bits(chunk.to_bits());
    if value.is_null() {
        perry_ffi::throw_with_code(
            "May not write null values to stream",
            "ERR_STREAM_NULL_VALUES",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    let text = value.is_any_string();
    if !text
        && (unsafe { js_util_types_is_uint8_array(chunk) }.to_bits() != TAG_TRUE
            || client_incoming_emitter::is_key(chunk))
    {
        let expected = "of type string or an instance of Buffer or Uint8Array";
        server::http2_server::server_stream::throw_invalid_type("chunk", expected, chunk);
    }
    let mut encoding = encoding;
    if !text || !is_string_value(encoding) {
        encoding = undefined();
    } else if unsafe { js_buffer_is_encoding(encoding) } == 0 {
        let name = unsafe { extract_string_value(encoding) }.unwrap_or_default();
        if !name.is_empty() && request_of(handle).is_some_and(|request| request.out.chunked) {
            perry_ffi::throw_with_code(
                &format!("Unknown encoding: {name}"),
                "ERR_UNKNOWN_ENCODING",
                perry_ffi::ErrorKind::TypeError,
            );
        }
        encoding = undefined();
    }
    client_incoming_read::unshift_bytes(chunk, encoding).unwrap_or_default()
}

/// Whether nothing can be written any more: `callback` hears it, and the
/// request too when it only ended.
fn refuses(handle: Handle, callback: i64) -> bool {
    let ended = request_of(handle).is_none_or(|request| request.ended);
    let gone = client_events::request_gone(handle);
    if !gone && !ended {
        return false;
    }
    let scope = TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let error = match ended {
        true => stream_error("write after end", "ERR_STREAM_WRITE_AFTER_END"),
        false => destroyed_error("write"),
    };
    next_tick(handle, Tick::Fail { raise: !gone }, callback.get(), error);
    true
}

/// `req.write(chunk[, encoding][, callback])`.
pub(crate) fn write(handle: Handle, chunk: f64, encoding: f64, callback: i64) -> bool {
    let scope = TransientRootScope::enter();
    let chunk = scope.root_nanbox(chunk);
    let encoding = scope.root_nanbox(encoding);
    let callback = scope.root_addr(callback);
    // Node looks at the type of a chunk before anything else.
    let bytes = chunk_bytes(handle, chunk.get(), undefined());
    if refuses(handle, callback.get()) {
        return false;
    }
    if !request_of(handle).is_some_and(|request| request.out.rendered) {
        render_head(handle, None);
    }
    let bytes = match is_string_value(encoding.get()) {
        true => chunk_bytes(handle, chunk.get(), encoding.get()),
        false => bytes,
    };
    let Some(request) = request_of(handle) else {
        return false;
    };
    if request.out.assigned && request.out.socket_corked == 0 {
        cork(handle);
        next_tick(handle, Tick::Uncork, 0, undefined());
    }
    let out = &mut request.out;
    // An empty write joins an open chunk, so that its callback keeps its turn.
    let joins = !bytes.is_empty() || !out.chunk.bytes.is_empty();
    let part = if out.chunked && out.corked != 0 && joins {
        out.chunk.bytes.extend_from_slice(&bytes);
        &mut out.chunk
    } else {
        match out.chunked {
            true => frame(&mut out.queue.bytes, &bytes),
            false if out.queue.bytes.is_empty() => out.queue.bytes = bytes,
            false => out.queue.bytes.extend_from_slice(&bytes),
        }
        out.due = true;
        &mut out.queue
    };
    if callback.get() != 0 {
        part.callbacks.push(callback.get());
    }
    let below = writable_length(handle) < HIGH_WATER_MARK;
    request.out.need_drain |= !below;
    below
}

/// `req.end([chunk][, encoding][, callback])`.
pub(crate) fn end(handle: Handle, chunk: f64, encoding: f64, callback: i64) {
    let scope = TransientRootScope::enter();
    let chunk = scope.root_nanbox(chunk);
    let encoding = scope.root_nanbox(encoding);
    let callback = scope.root_addr(callback);
    let has_chunk = server::response_payload::truthy(chunk.get());
    let Some(request) = request_of(handle) else {
        return;
    };
    if has_chunk {
        if request.ended {
            // Node tells nobody once the request is destroyed.
            if !client_events::request_gone(handle) {
                refuses(handle, callback.get());
            }
            return;
        }
        let mut bytes = chunk_bytes(handle, chunk.get(), encoding.get());
        let gone = client_events::request_gone(handle);
        if !gone && !request.out.rendered {
            render_head(handle, Some(bytes.len()));
        }
        let out = &mut request.out;
        if gone {
            // Nothing takes it any more.
        } else if !out.chunked {
            match out.queue.bytes.is_empty() {
                true => out.queue.bytes = bytes,
                false => out.queue.bytes.append(&mut bytes),
            }
        } else if out.corked != 0 {
            out.chunk.bytes.append(&mut bytes);
        } else {
            frame(&mut out.queue.bytes, &bytes);
        }
    } else if request.ended {
        return end_callback(handle, callback.get());
    } else if !request.out.rendered {
        render_head(handle, Some(0));
    }
    if client_events::request_gone(handle) {
        // Node never calls it.
        request.ended = true;
        request.out.corked = 0;
        return;
    }
    end_callback(handle, callback.get());
    let out = &mut request.out;
    out.close_chunk();
    if out.chunked {
        let trailer = std::mem::take(&mut out.trailer);
        out.queue.bytes.extend_from_slice(b"0\r\n");
        // Like the head, it leaves as Latin-1.
        out.queue.bytes.extend(trailer.chars().map(|c| c as u8));
        out.queue.bytes.extend_from_slice(b"\r\n");
    }
    out.due = true;
    out.last = true;
    out.corked = 0;
    out.socket_corked = 0;
    let need_drain = out.need_drain;
    flush(handle);
    if need_drain {
        drained(handle);
    }
    if let Some(request) = request_of(handle) {
        request.ended = true;
    }
}

/// Queue the callback of an `end()`, or run it when the request is over.
fn end_callback(handle: Handle, callback: i64) {
    let Some(request) = request_of(handle).filter(|_| callback != 0) else {
        return;
    };
    let scope = TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    if finished(handle) {
        let error = scope.root_nanbox(stream_error(
            "Cannot call end after a stream was finished",
            "ERR_STREAM_ALREADY_FINISHED",
        ));
        let callback = f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut u8).bits());
        unsafe { perry_ffi::call_value(callback, JsThis::UNDEFINED, &[error.get()]) };
    } else if request.out.failure != 0 {
        let error = f64::from_bits(request.out.failure);
        next_tick(handle, Tick::Fail { raise: false }, callback.get(), error);
    } else {
        request.out.end_callbacks.push(callback.get());
        watch(handle);
    }
}

/// `req.flushHeaders()`.
pub(crate) fn flush_headers(handle: Handle) {
    if !request_of(handle).is_some_and(|request| request.out.rendered) {
        render_head(handle, None);
    }
    if client_events::request_gone(handle) {
        return;
    }
    if let Some(request) = request_of(handle) {
        request.out.due = true;
    }
    flush(handle);
}

pub(crate) fn cork(handle: Handle) {
    if let Some(request) = request_of(handle) {
        request.out.corked += 1;
        request.out.socket_corked += u32::from(request.out.assigned);
    }
}

pub(crate) fn uncork(handle: Handle) {
    let Some(request) = request_of(handle) else {
        return;
    };
    let gone = client_events::request_gone(handle);
    let out = &mut request.out;
    out.corked -= 1;
    let had_chunk =
        out.corked == 0 && (!out.chunk.bytes.is_empty() || !out.chunk.callbacks.is_empty());
    if had_chunk && gone {
        let scope = TransientRootScope::enter();
        let callbacks = scope.root_addrs(&std::mem::take(&mut out.chunk).callbacks);
        for callback in callbacks {
            let error = lost_error(handle);
            next_tick(handle, Tick::Fail { raise: false }, callback.get(), error);
        }
        return;
    }
    if had_chunk {
        out.close_chunk();
    }
    out.socket_corked = out.socket_corked.saturating_sub(1);
    flush(handle);
    drained(handle);
}

/// `'drain'` once nothing waits after a `write()` that answered `false`.
fn drained(handle: Handle) {
    let waits = |request: &mut ClientRequestHandle| {
        !request.ended && request.out.dispatched && request.out.need_drain
    };
    if request_of(handle).is_some_and(waits)
        && !client_events::request_gone(handle)
        && writable_length(handle) == 0
    {
        if let Some(request) = request_of(handle) {
            request.out.need_drain = false;
        }
        unsafe { client_events::fire_request_event_listeners(handle, "drain") };
    }
}

/// `req.addTrailers(headers)`: a chunked body carries them.
pub(crate) fn add_trailers(handle: Handle, headers: f64) {
    let text: String = header_values::trailers(headers, true)
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    if let Some(request) = request_of(handle) {
        request.out.trailer = text;
    }
}

/// Call `name` of the socket, now or when the request gets it.
pub(crate) fn on_socket(handle: Handle, name: &'static str, args: &[f64]) {
    let Some(request) = request_of(handle) else {
        return;
    };
    match socket_of(request).filter(|_| request.out.assigned) {
        Some(socket) => _ = unsafe { agent::connect::call_method(socket, name, args) },
        // A number, or whether the value is truthy: nothing the GC moves.
        None => {
            let plain = |arg: &f64| match JsValue::from_bits(arg.to_bits()).is_number() {
                true => *arg,
                false if arg.to_bits() == TAG_UNDEFINED => *arg,
                false => client_incoming_read::bool_value(server::response_payload::truthy(*arg)),
            };
            let args = args.iter().map(plain).collect();
            request.out.deferred.push((name, args));
        }
    }
}

/// The program is about to see the socket.
pub(crate) fn assign(handle: Handle) {
    let Some(request) = request_of(handle) else {
        return;
    };
    // A request that is over never gets it.
    if client_events::request_gone(handle) || std::mem::replace(&mut request.out.assigned, true) {
        return;
    }
    // It gets the corks of the request.
    request.out.socket_corked = request.out.corked.max(0) as u32;
    for (name, args) in std::mem::take(&mut request.out.deferred) {
        on_socket(handle, name, &args);
    }
}

// ------------------------------------------------------------------
// To the socket
// ------------------------------------------------------------------

/// The program saw the socket.
pub(crate) fn open(handle: Handle) {
    if let Some(request) = request_of(handle) {
        request.out.dispatched = request.out.dialed;
    }
    flush(handle);
}

/// The connection is ready for the request. The transport says so outside any
/// context, and the callbacks of what goes out now belong to the request.
pub(crate) fn ready(handle: Handle) {
    let async_id = request_of(handle).map_or(0, |request| request.async_id);
    unsafe {
        js_async_hooks_provider_enter(async_id);
        flush(handle);
        js_async_hooks_provider_leave(async_id);
    }
}

/// Write what waits to the socket of the request, once it is connected.
pub(crate) fn flush(handle: Handle) {
    if !client_turnloop::available() {
        return client_turnloop::on_loop_of(handle, flush);
    }
    let Some(request) = request_of(handle) else {
        return;
    };
    if !request.out.rendered || !request.out.dispatched || request.out.socket_corked != 0 {
        return;
    }
    let out = &mut request.out;
    let head = || {
        let head = match out.due || !out.queue.bytes.is_empty() {
            true => std::mem::take(&mut out.head),
            false => Vec::new(),
        };
        (head, out.upgrade, out.closes)
    };
    let Some((socket, mut bytes)) = client_turnloop::send_head(handle, head) else {
        return;
    };
    let scope = TransientRootScope::enter();
    match bytes.is_empty() {
        true => bytes = std::mem::take(&mut out.queue.bytes),
        false => bytes.append(&mut out.queue.bytes),
    }
    let batch = Batch {
        callbacks: std::mem::take(&mut out.queue.callbacks),
        last: std::mem::take(&mut out.last),
    };
    if !bytes.is_empty() {
        let unheard = batch.last
            && batch.callbacks.is_empty()
            && out.batches.is_empty()
            && out.end_callbacks.is_empty()
            && !out.release_due
            && request.listeners.get("finish").is_none_or(Vec::is_empty);
        if unheard {
            match client_turnloop::write_unwatched(&socket, handle, &bytes) {
                Some(Some(mark)) => {
                    request.out.unwatched = Some(mark);
                    if request.timeout_ms.is_some() {
                        client_turnloop::note_activity(handle);
                    }
                    return;
                }
                // An empty write completes after it.
                Some(None) => bytes.clear(),
                None => {}
            }
        }
        request.out.batches.push_back(batch);
        let sent = scope.root_nanbox(sent_closure(handle));
        client_turnloop::write(&socket, &bytes, sent.get());
        return;
    }
    if batch.callbacks.is_empty() && !batch.last {
        return;
    }
    // Nothing to write: it is done with what was written before.
    if let Some(back) = out.batches.back_mut() {
        back.callbacks.extend(batch.callbacks);
        back.last |= batch.last;
        return;
    }
    out.batches.push_back(batch);
    let sent = sent_closure(handle);
    unsafe { js_queue_next_tick((sent.to_bits() & PTR_MASK) as i64) };
}

/// `req.writableFinished`.
pub(crate) fn finished(handle: Handle) -> bool {
    let Some(request) = request_of(handle) else {
        return false;
    };
    if let Some(mark) = request.out.unwatched {
        if client_turnloop::completed(handle, mark) {
            request.out.settle();
        }
    }
    request.out.finished
}

/// Something wants to hear of the end of the request.
pub(crate) fn watch(handle: Handle) {
    let Some(request) = request_of(handle).filter(|request| request.out.unwatched.is_some()) else {
        return;
    };
    if !client_turnloop::available() {
        return client_turnloop::on_loop_of(handle, watch);
    }
    if finished(handle) {
        return;
    }
    let Some(socket) = current_request_socket(handle) else {
        return;
    };
    request.out.unwatched = None;
    request.out.batches.push_back(Batch {
        callbacks: Vec::new(),
        last: true,
    });
    let scope = TransientRootScope::enter();
    let sent = scope.root_nanbox(sent_closure(handle));
    client_turnloop::write(&socket, &[], sent.get());
}

fn sent_closure(handle: Handle) -> f64 {
    let info = js_function_info!(sent, 1; with_flags(FN_BUILTIN));
    let closure = perry_ffi::alloc_closure(info, 1);
    // SAFETY: the fresh closure has one capture slot.
    unsafe {
        perry_ffi::set_closure_capture_f64(closure, 0, client_payloads::handle_capture(handle))
    };
    f64::from_bits(JsValue::from_object_ptr(closure).bits())
}

/// The oldest write to the socket completed, or failed with `error`.
unsafe extern "C" fn sent(closure: *const RawClosureHeader, _: JsThis, error: f64) -> f64 {
    let handle = unsafe { client_payloads::capture_handle_at(closure, 0) };
    let Some(batch) = request_of(handle).and_then(|request| request.out.batches.pop_front()) else {
        return undefined();
    };
    let scope = TransientRootScope::enter();
    let _request = scope.root_nanbox(client_payloads::handle_capture(handle));
    let failed = JsValue::from_bits(error.to_bits()).is_pointer();
    let given = request_of(handle).map_or(0, |request| request.out.failure);
    let error = scope.root_nanbox(match failed {
        true if given != 0 => f64::from_bits(given),
        true => error,
        false => null(),
    });
    let callbacks = scope.root_addrs(&batch.callbacks);
    if !failed {
        client_turnloop::note_activity(handle);
        drained(handle);
    }
    if callbacks
        .iter()
        .all(|cb| call_program(undefined(), cb.get(), || [error.get()]))
        && batch.last
    {
        finish(handle, failed.then(|| error.get()));
    }
    undefined()
}

/// The socket took the whole request, or never will.
fn finish(handle: Handle, error: Option<f64>) {
    let Some(request) = request_of(handle) else {
        return;
    };
    let scope = TransientRootScope::enter();
    let callbacks = scope.root_addrs(&std::mem::take(&mut request.out.end_callbacks));
    match error {
        Some(error) => request.out.failure = error.to_bits(),
        None => {
            request.out.finished = true;
            if let Some(socket) = current_request_socket(handle) {
                client_turnloop::request_sent(&socket, handle);
            }
        }
    }
    let error = scope.root_nanbox(error.unwrap_or_else(null));
    if !callbacks
        .iter()
        .all(|cb| call_program(undefined(), cb.get(), || [error.get()]))
        || !JsValue::from_bits(error.get().to_bits()).is_null()
    {
        return;
    }
    unsafe {
        client_events::fire_request_event_listeners(handle, "finish");
        let due =
            request_of(handle).is_some_and(|request| std::mem::take(&mut request.out.release_due));
        if due {
            finish_exchange(handle);
            client_payloads::park_client_exchange(handle);
        }
    }
}

/// The request closed: what it did not send fails.
pub(crate) fn drop_unsent(handle: Handle) {
    let Some(request) = request_of(handle) else {
        return;
    };
    let out = &mut request.out;
    out.head = Vec::new();
    let (queue, chunk) = (
        std::mem::take(&mut out.queue),
        std::mem::take(&mut out.chunk),
    );
    let last = std::mem::take(&mut out.last);
    // Without a socket Node forgets them.
    if !out.assigned || !last && queue.callbacks.is_empty() && chunk.callbacks.is_empty() {
        return;
    }
    let scope = TransientRootScope::enter();
    let callbacks: Vec<_> = [queue.callbacks, chunk.callbacks].concat();
    let callbacks = scope.root_addrs(&callbacks);
    let error = scope.root_nanbox(lost_error(handle));
    let run = |callback: &perry_ffi::TransientRootedAddr| {
        call_program(undefined(), callback.get(), || [error.get()])
    };
    if callbacks.iter().all(run) && last {
        finish(handle, Some(error.get()));
    }
}

// ------------------------------------------------------------------
// The next tick
// ------------------------------------------------------------------

enum Tick {
    /// Send what one tick wrote.
    Uncork,
    /// Hand a refused call its error, and raise it on the request.
    Fail { raise: bool },
}

fn next_tick(handle: Handle, tick: Tick, callback: i64, error: f64) {
    let scope = TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let error = scope.root_nanbox(error);
    let closure = match tick {
        Tick::Uncork => {
            perry_ffi::alloc_closure(js_function_info!(uncork_tick, 0; with_flags(FN_BUILTIN)), 1)
        }
        Tick::Fail { .. } => {
            perry_ffi::alloc_closure(js_function_info!(fail_tick, 0; with_flags(FN_BUILTIN)), 4)
        }
    };
    // SAFETY: the fresh closure has the slots written here; nothing allocates.
    unsafe {
        perry_ffi::set_closure_capture_f64(closure, 0, client_payloads::handle_capture(handle));
        if let Tick::Fail { raise } = tick {
            let callback = match callback.get() {
                0 => undefined(),
                address => f64::from_bits(JsValue::from_object_ptr(address as *mut u8).bits()),
            };
            perry_ffi::set_closure_capture_f64(closure, 1, callback);
            perry_ffi::set_closure_capture_f64(closure, 2, error.get());
            perry_ffi::set_closure_capture_f64(closure, 3, client_incoming_read::bool_value(raise));
        }
        js_queue_next_tick(closure as i64);
    }
}

unsafe extern "C" fn uncork_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let handle = unsafe { client_payloads::capture_handle_at(closure, 0) };
    if request_of(handle).is_some_and(|request| request.out.corked != 0) {
        uncork(handle);
    }
    undefined()
}

unsafe extern "C" fn fail_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let capture = |index| unsafe { perry_ffi::closure_capture_f64(closure, index) };
    let handle = unsafe { client_payloads::capture_handle_at(closure, 0) };
    let raise = capture(3).to_bits() == TAG_TRUE;
    let callback = scope.root_nanbox(capture(1));
    let error = scope.root_nanbox(capture(2));
    let address = match JsValue::from_bits(callback.get().to_bits()).is_pointer() {
        true => (callback.get().to_bits() & PTR_MASK) as i64,
        false => 0,
    };
    if call_program(undefined(), address, || [error.get()])
        && raise
        && !client_events::request_gone(handle)
    {
        unsafe { client_events::raise_request_error(handle, error.get()) };
    }
    undefined()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client_payloads::tests::{on_mutator, request};

    fn text(text: &str) -> f64 {
        f64::from_bits(JsValue::from_string_ptr(alloc_string(text).as_raw()).bits())
    }

    fn post() -> Handle {
        let handle = request(false);
        let request = request_of(handle).unwrap();
        request.method = "POST".into();
        request.ended = false;
        handle
    }

    fn queued(handle: Handle) -> String {
        String::from_utf8(request_of(handle).unwrap().out.queue.bytes.clone()).unwrap()
    }

    #[test]
    fn a_write_is_one_chunk_and_so_is_what_a_cork_holds() {
        on_mutator(|| {
            let handle = post();
            assert!(write(handle, text("ab"), undefined(), 0));
            assert!(write(handle, text("c"), undefined(), 0));
            assert_eq!(queued(handle), "2\r\nab\r\n1\r\nc\r\n");
            cork(handle);
            write(handle, text("de"), undefined(), 0);
            write(handle, text("f"), undefined(), 0);
            let held = writable_length(handle);
            uncork(handle);
            assert!(queued(handle).ends_with("c\r\n3\r\ndef\r\n"));
            assert_eq!(writable_length(handle), held);
            end(handle, undefined(), undefined(), 0);
            assert!(queued(handle).ends_with("def\r\n0\r\n\r\n"));
            let request = request_of(handle).unwrap();
            assert!(request.ended && request.out.last && !request.out.finished);
        });
    }

    #[test]
    fn write_answers_false_from_the_high_water_mark_on() {
        on_mutator(|| {
            let handle = post();
            assert!(write(handle, text(&"x".repeat(1024)), undefined(), 0));
            let full = "x".repeat(HIGH_WATER_MARK);
            assert!(!write(handle, text(&full), undefined(), 0));
            assert!(request_of(handle).unwrap().out.need_drain);
        });
    }
}
