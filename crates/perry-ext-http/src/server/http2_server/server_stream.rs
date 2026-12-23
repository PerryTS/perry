//! The members of a server `Http2Stream` that read its request and answer it.
//!
//! In Node the compat request and response wrap the stream. Here the stream
//! wraps that pair: they own the body and the response machinery, and every
//! request has one.

use super::controls::is_nullish;
use super::*;

use perry_ffi::{get_handle, get_handle_mut, throw_with_code, ErrorKind, JsValue};

use crate::server::handle_dispatch::{
    js_ext_http_incoming_message_dispatch_method as request_method,
    js_ext_http_server_response_dispatch_method as response_method,
};
use crate::server::request::{handle_to_pointer_f64, IncomingMessage};
use crate::server::response::{
    js_node_http_res_flush_headers, js_node_http_res_write_with_cb, response_state,
    response_state_mut, take_write_callbacks,
};
use crate::server::response_end::js_node_http_res_end_with_cb;

/// Give `stream_handle` the pair of its exchange. `shared` says a `'request'`
/// listener has the pair too: node's stream flows to both readers, so the
/// stream then reads a copy of the body.
pub(crate) fn attach_exchange(stream_handle: i64, request: i64, response: i64, shared: bool) {
    let copy = get_handle::<IncomingMessage>(request)
        .filter(|_| shared)
        .map(|im| im.unread_copy());
    let copy = copy.map_or(0, crate::server::request::alloc_incoming_message);
    let reads = if copy != 0 { copy } else { request };
    if let Some(im) = get_handle_mut::<IncomingMessage>(reads) {
        im.read_to_end = true;
    }
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(stream_handle) {
        stream.exchange = Some(StreamExchange {
            request: reads,
            response,
            owns_request: copy != 0,
            shared,
            closing: false,
            close_error: 0,
            destroying: false,
            errored: false,
            gone: false,
        });
    }
    if let Some(state) = response_state_mut(response) {
        state.h2_stream = stream_handle;
    }
}

/// The copy of the request that only `stream_handle` reads.
pub(super) fn own_request(stream_handle: i64) -> Option<i64> {
    let exchange = get_handle::<Http2StreamHandle>(stream_handle)?.exchange?;
    exchange.owns_request.then_some(exchange.request)
}

/// The pair of `response` is about to be retired and its ids reused: neither
/// the transport's abort nor the stream may name them afterwards.
pub(crate) fn detach_exchange(response: i64) {
    let Some((route, stream)) = response_state(response).map(|s| (s.turnloop, s.h2_stream)) else {
        return;
    };
    if let Some((connection, h2_id)) = route {
        crate::server::turnloop_route::forget_h2_request(connection, h2_id);
    }
    release_exchange(stream);
}

/// Make the stream stop naming its pair. An answered stream whose body was not
/// read still ends, as in node, which discards the body.
pub(super) fn release_exchange(stream_handle: i64) {
    let exchange = get_handle_mut::<Http2StreamHandle>(stream_handle)
        .and_then(|stream| stream.exchange.as_mut())
        .map(|exchange| {
            let gone = StreamExchange {
                request: 0,
                response: 0,
                owns_request: false,
                ..*exchange
            };
            std::mem::replace(exchange, gone)
        });
    let Some(exchange) = exchange.filter(|exchange| exchange.request != 0) else {
        return;
    };
    let answered = response_state(exchange.response).is_some_and(|state| state.writable_ended);
    if answered {
        crate::server::request::end_unread(exchange.request);
    }
    // The copy is no one else's to release.
    if exchange.owns_request {
        crate::server::request::retire_incoming_message(exchange.request);
    }
}

fn exchange_mut(handle: i64) -> Option<&'static mut StreamExchange> {
    get_handle_mut::<Http2StreamHandle>(handle)?
        .exchange
        .as_mut()
}

/// Which object keeps the listeners of an event and emits it.
enum Owner {
    Request,
    Response,
    Stream,
}

fn owner_of(event: &str) -> Owner {
    match event {
        "data" | "end" | "readable" => Owner::Request,
        "drain" | "finish" => Owner::Response,
        // `'close'` and `'error'`, which a stream emits once.
        _ => Owner::Stream,
    }
}

/// Run `method` on a server stream, or `None` for one that every stream has.
pub(super) unsafe fn dispatch(handle: i64, method: &str, args: &[f64]) -> Option<f64> {
    let exchange = get_handle::<Http2StreamHandle>(handle)?.exchange?;
    let this = handle_to_pointer_f64(handle);
    let on_request = || unsafe {
        request_method(
            exchange.request,
            method.as_ptr(),
            method.len(),
            args.as_ptr(),
            args.len(),
        )
    };
    let on_response = || unsafe {
        response_method(
            exchange.response,
            method.as_ptr(),
            method.len(),
            args.as_ptr(),
            args.len(),
        )
    };
    Some(match method {
        "on" | "addListener" | "once" | "prependOnceListener" if args.len() >= 2 => {
            let event = raw_event_name(args[0]).unwrap_or_default();
            match owner_of(&event) {
                Owner::Request => {
                    on_request();
                }
                Owner::Response => {
                    on_response();
                }
                Owner::Stream => {
                    let stream = get_handle_mut::<Http2StreamHandle>(handle)?;
                    let listeners = stream.listeners.entry(event).or_default();
                    let at = match method {
                        "prependOnceListener" => 0,
                        _ => listeners.len(),
                    };
                    listeners.insert(at, closure_arg(Some(args[1])));
                }
            }
            this
        }
        "removeListener" | "off" if args.len() >= 2 => {
            let event = raw_event_name(args[0]).unwrap_or_default();
            let callback = closure_arg(Some(args[1]));
            match owner_of(&event) {
                Owner::Request => {
                    on_request();
                }
                Owner::Response => {
                    crate::server::response::remove_listener(exchange.response, &event, callback);
                }
                Owner::Stream => {
                    let stream = get_handle_mut::<Http2StreamHandle>(handle)?;
                    crate::server::request::remove_from(&mut stream.listeners, &event, callback);
                }
            }
            this
        }
        "setEncoding" | "pause" | "resume" => {
            on_request();
            this
        }
        "read" | "pipe" | "@@asyncIterator" => on_request(),
        "respond" => {
            respond(handle, exchange.response, args);
            this
        }
        "write" => write(handle, exchange.response, args),
        "end" => {
            end(handle, exchange.response, args);
            this
        }
        "cork" | "uncork" => on_response(),
        "destroy" => {
            destroy(handle, args.first().copied());
            this
        }
        "pushStream" => throw_with_code(
            "HTTP/2 client has disabled push streams",
            "ERR_HTTP2_PUSH_DISABLED",
            ErrorKind::Error,
        ),
        "respondWithFile" | "respondWithFD" => {
            // The peer must not take an unsent file for an empty one.
            close(handle, INTERNAL_ERROR);
            throw_with_code(
                &format!("The {method}() method is not implemented"),
                "ERR_METHOD_NOT_IMPLEMENTED",
                ErrorKind::Error,
            )
        }
        _ => return None,
    })
}

const INTERNAL_ERROR: u32 = 2;
const CANCEL: u32 = 8;

/// Node's names of the RFC 9113 error codes, by code.
const ERROR_NAMES: [&str; 14] = [
    "NGHTTP2_NO_ERROR",
    "NGHTTP2_PROTOCOL_ERROR",
    "NGHTTP2_INTERNAL_ERROR",
    "NGHTTP2_FLOW_CONTROL_ERROR",
    "NGHTTP2_SETTINGS_TIMEOUT",
    "NGHTTP2_STREAM_CLOSED",
    "NGHTTP2_FRAME_SIZE_ERROR",
    "NGHTTP2_REFUSED_STREAM",
    "NGHTTP2_CANCEL",
    "NGHTTP2_COMPRESSION_ERROR",
    "NGHTTP2_CONNECT_ERROR",
    "NGHTTP2_ENHANCE_YOUR_CALM",
    "NGHTTP2_INADEQUATE_SECURITY",
    "NGHTTP2_HTTP_1_1_REQUIRED",
];

unsafe extern "C" {
    fn js_buffer_is_encoding(value: f64) -> i32;
    fn js_queue_next_tick_args(callback: i64, args: *const f64, count: i32);
}

/// `chunk` as a Buffer, by node's `Writable.write` rules.
fn chunk_buffer(chunk: f64, encoding: Option<f64>) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    if JsValue::from_bits(chunk.to_bits()).is_null() {
        throw_with_code(
            "May not write null values to stream",
            "ERR_STREAM_NULL_VALUES",
            ErrorKind::TypeError,
        );
    }
    let encoding = encoding.filter(|encoding| crate::is_string_value(*encoding));
    if let Some(encoding) = encoding.filter(|_| crate::is_string_value(chunk)) {
        if unsafe { js_buffer_is_encoding(encoding) } == 0 {
            let name = unsafe { crate::extract_string_value(encoding) }.unwrap_or_default();
            throw_with_code(
                &format!("Unknown encoding: {name}"),
                "ERR_UNKNOWN_ENCODING",
                ErrorKind::TypeError,
            );
        }
    }
    let encoding = encoding.unwrap_or(undefined);
    match crate::client_incoming_read::unshift_bytes(chunk, encoding) {
        Some(bytes) => buffer_value_from_bytes(&bytes),
        None => throw_with_code(
            &format!(
                "The \"chunk\" argument must be of type string or an instance of Buffer, \
                 TypedArray, or DataView. Received {}",
                crate::client_incoming_emitter::describe_received(chunk)
            ),
            "ERR_INVALID_ARG_TYPE",
            ErrorKind::TypeError,
        ),
    }
}

/// The last function among `args`, or zero.
fn trailing_callback(args: &[f64]) -> i64 {
    let callbacks = args.iter().rev().map(|arg| closure_arg(Some(*arg)));
    callbacks.into_iter().find(|cb| *cb != 0).unwrap_or(0)
}

/// `stream.write(chunk[, encoding][, callback])`. Node answers with the
/// default head when the program sent none.
fn write(handle: i64, response: i64, args: &[f64]) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(trailing_callback(args.get(1..).unwrap_or(&[])));
    let chunk = args
        .first()
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    let chunk = scope.root_nanbox(chunk_buffer(chunk, args.get(1).copied()));
    // The pair is detached once it answered.
    let ended = response_state(response).is_none_or(|state| state.writable_ended);
    if ended || get_handle::<Http2StreamHandle>(handle).is_none_or(|s| s.destroyed) {
        // Node ends a stream that it destroys, so the code is this one too.
        let error = perry_ffi::error_value_with_code(
            "write after end",
            "ERR_STREAM_WRITE_AFTER_END",
            ErrorKind::Error,
        );
        let error = scope.root_nanbox(f64::from_bits(error.bits()));
        if callback.get() != 0 {
            unsafe { js_queue_next_tick_args(callback.get(), &error.get(), 1) };
        }
        if ended && exchange_mut(handle).is_some_and(|e| !e.destroying && !e.gone) {
            schedule_turn(handle, error.get());
        }
        return bool_value(false);
    }
    if !headers_sent(handle, response) {
        respond(handle, response, &[]);
    }
    let below_hwm = js_node_http_res_write_with_cb(response, chunk.get(), callback.get()) != 0;
    if callback.get() != 0 {
        schedule_turn(handle, f64::from_bits(TAG_UNDEFINED));
    }
    bool_value(below_hwm)
}

/// `stream.end([chunk[, encoding]][, callback])`.
fn end(handle: i64, response: i64, args: &[f64]) {
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(trailing_callback(args));
    let chunk = args
        .first()
        .copied()
        .filter(|chunk| !is_nullish(*chunk) && closure_arg(Some(*chunk)) == 0);
    let chunk = chunk.map(|chunk| chunk_buffer(chunk, args.get(1).copied()));
    let chunk = scope.root_nanbox(chunk.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    let open = get_handle::<Http2StreamHandle>(handle).is_some_and(|s| !s.closed);
    if open && !headers_sent(handle, response) {
        respond(handle, response, &[]);
    }
    unsafe { js_node_http_res_end_with_cb(response, chunk.get(), callback.get()) };
}

/// On the next tick emit `error`, or without one run the write callbacks. The
/// response holds those until it ends, but the program may end the stream from
/// one.
fn schedule_turn(handle: i64, error: f64) {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = scope.root_nanbox(error);
    let turn = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(stream_turn, 0; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    ) as i64);
    unsafe {
        let closure = turn.get() as *mut perry_ffi::RawClosureHeader;
        perry_ffi::set_closure_capture_f64(closure, 0, handle as f64);
        perry_ffi::set_closure_capture_f64(closure, 1, error.get());
        js_queue_next_tick_args(turn.get(), std::ptr::null(), 0);
    }
}

unsafe extern "C" fn stream_turn(
    closure: *const perry_ffi::RawClosureHeader,
    _: perry_ffi::JsThis,
) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let handle = unsafe { perry_ffi::closure_capture_f64(closure, 0) } as i64;
    let error = unsafe { perry_ffi::closure_capture_f64(closure, 1) };
    if !is_nullish(error) {
        emit_error(handle, error);
        return undefined;
    }
    let exchange = get_handle::<Http2StreamHandle>(handle).and_then(|stream| stream.exchange);
    if let Some(exchange) = exchange {
        let scope = perry_ffi::TransientRootScope::enter();
        for callback in scope.root_addrs(&take_write_callbacks(exchange.response)) {
            emit(undefined, &[callback.get()], || [null_value()]);
        }
    }
    undefined
}

fn headers_sent(handle: i64, response: i64) -> bool {
    get_handle::<Http2StreamHandle>(handle).is_some_and(|stream| stream.headers_sent)
        || response_state_mut(response).is_some_and(|response| response.headers_sent)
}

/// `stream.respond([headers[, options]])`: send the head now. Node ends the
/// stream itself when the response has no body.
fn respond(handle: i64, response: i64, args: &[f64]) {
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
    }
    if get_handle::<Http2StreamHandle>(handle).is_none_or(|stream| stream.closed) {
        throw_with_code(
            "The stream has been destroyed",
            "ERR_HTTP2_INVALID_STREAM",
            ErrorKind::Error,
        );
    }
    if headers_sent(handle, response) {
        throw_with_code(
            "Response has already been initiated.",
            "ERR_HTTP2_HEADERS_SENT",
            ErrorKind::Error,
        );
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    // Reading the option allocates, which can move the headers.
    let scope = perry_ffi::TransientRootScope::enter();
    let headers = scope.root_nanbox(args.first().copied().unwrap_or(undefined));
    let options = JsValue::from_bits(args.get(1).copied().unwrap_or(undefined).to_bits());
    let end_stream = perry_ffi::object_field_by_name(options, "endStream");
    let end_stream = unsafe { js_is_truthy(f64::from_bits(end_stream.bits())) != 0 };
    let headers = parse_headers_object(headers.get());
    let status = headers
        .get(":status")
        .and_then(|status| status.parse::<u16>().ok())
        .unwrap_or(200);

    let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) else {
        return;
    };
    stream.headers_sent = true;
    let bodyless = end_stream
        || matches!(status, 204 | 205 | 304)
        || stream.request_headers.get(":method").map(String::as_str) == Some("HEAD");
    stream.sent_headers = headers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if let Some(state) = response_state_mut(response) {
        state.status_code = status;
    }
    for (name, value) in headers {
        if !name.starts_with(':') {
            crate::server::response::header_values::set(response, &name, string_value(&value));
        }
    }
    js_node_http_res_flush_headers(response);
    if bodyless {
        let end = b"end";
        unsafe { response_method(response, end.as_ptr(), end.len(), std::ptr::null(), 0) };
    }
}

/// `stream.close([code])`. After `end()` node resets the stream without an
/// error only once the response is out, and the transport then finishes it.
pub(super) fn close_when_finished(handle: i64, code: u32) {
    let aborted = get_handle::<Http2StreamHandle>(handle).is_some_and(|stream| stream.aborted);
    let mut response = None;
    if let Some(exchange) = exchange_mut(handle) {
        if exchange.closing || exchange.destroying || exchange.gone || aborted {
            return;
        }
        exchange.closing = true;
        exchange.close_error = if code == CANCEL { 0 } else { code };
        response = response_state(exchange.response);
    }
    if code != 0 || response.is_none_or(|state| !state.writable_ended) {
        close(handle, code);
    } else if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
        stream.closed = true;
        discard_body(stream);
    }
}

/// A closed stream emits no more of its request body, only its end.
fn discard_body(stream: &mut Http2StreamHandle) {
    let request = stream.exchange.map_or(0, |exchange| exchange.request);
    if let Some(im) = get_handle_mut::<IncomingMessage>(request) {
        im.data_emitted = true;
    }
}

/// Reset the stream.
pub(super) fn close(handle: i64, code: u32) {
    let turnloop = turnloop_target_of_stream(handle);
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
        stream.closed = true;
        stream.destroyed = true;
        stream.rst_code = code as i32;
        discard_body(stream);
    }
    if let Some((conn, h2_id)) = turnloop {
        crate::server::turnloop_h2::destroy_stream(conn, h2_id, code);
    }
}

/// `stream.destroy([error])`: reset the stream, with the code of an earlier
/// `close()`, and emit `'error'` on the next tick.
fn destroy(handle: i64, error: Option<f64>) {
    let error = error.filter(|error| !is_nullish(*error));
    let Some(exchange) = exchange_mut(handle).filter(|e| !e.destroying && !e.gone) else {
        return;
    };
    exchange.destroying = true;
    if error.is_some() {
        exchange.close_error = 0;
    }
    let (closing, request) = (exchange.closing, exchange.request);
    if let Some(im) = get_handle_mut::<IncomingMessage>(request) {
        im.destroyed = true;
    }
    let code = match get_handle::<Http2StreamHandle>(handle) {
        Some(stream) if closing || stream.aborted => stream.rst_code as u32,
        _ => error.map_or(0, |_| INTERNAL_ERROR),
    };
    let scope = perry_ffi::TransientRootScope::enter();
    let error = error.map(|error| scope.root_nanbox(error));
    close(handle, code);
    if let Some(error) = error {
        schedule_turn(handle, error.get());
    }
}

/// The stream is over: let go of its pair and emit the `'error'` that a
/// `close(code)` owes, ahead of `'close'`.
pub(super) fn before_close(handle: i64) {
    release_exchange(handle);
    let Some(exchange) = exchange_mut(handle) else {
        return;
    };
    exchange.gone = true;
    let code = std::mem::take(&mut exchange.close_error);
    if code == 0 {
        return;
    }
    let name = ERROR_NAMES.get(code as usize).map(|name| name.to_string());
    let name = name.unwrap_or_else(|| code.to_string());
    let error = perry_ffi::error_value_with_code(
        &format!("Stream closed with error code {name}"),
        "ERR_HTTP2_STREAM_ERROR",
        ErrorKind::Error,
    );
    emit_error(handle, f64::from_bits(error.bits()));
}

/// Emit `'error'`, once. Without a listener, or when one throws, it is an
/// uncaught exception, and as in node no `'close'` follows.
fn emit_error(handle: i64, error: f64) {
    let Some(exchange) = exchange_mut(handle) else {
        return;
    };
    if std::mem::replace(&mut exchange.errored, true) {
        return;
    }
    let shared = exchange.shared;
    let listeners = get_handle::<Http2StreamHandle>(handle)
        .and_then(|stream| stream.listeners.get("error").cloned())
        .unwrap_or_default();
    let uncaught = if listeners.is_empty() {
        (!shared).then_some(error)
    } else {
        emit_catching(handle_to_pointer_f64(handle), &listeners, || [error])
    };
    if let Some(error) = uncaught {
        if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
            stream.listeners.remove("close");
        }
        perry_ext_net::native_transport::uncaught(error);
    }
}
