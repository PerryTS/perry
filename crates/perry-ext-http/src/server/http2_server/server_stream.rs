//! The members of an `Http2Stream` that read one side and write the other. The
//! stream of a client's request is made in [`super::client_stream`].
//!
//! In Node the compat request and response wrap the stream. Here the stream
//! wraps that pair: they own the body and the response machinery, and every
//! request has one.

use super::controls::is_nullish;
use super::stream_state::{Life, StreamState, Transport, Writable};
use super::*;

use crate::server::types::PTR_MASK;
use perry_ffi::{ErrorKind, JsValue, get_handle, get_handle_mut, throw_with_code};

use crate::server::handle_dispatch::{
    js_ext_http_incoming_message_dispatch_method as request_method,
    js_ext_http_server_response_dispatch_method as response_method,
};
use crate::server::request::{
    IncomingMessage, STREAM_TIMEOUT, create_im_once_wrapper, handle_to_pointer_f64,
};
use crate::server::response::{
    EndOf, ServerResponse, js_node_http_res_flush_headers, js_node_http_res_write_with_cb,
    response_state, response_state_mut, take_sent_callbacks,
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
        im.h2_stream = stream_handle;
        im.arrived = im.bodyless;
        im.ended = im.bodyless;
        im.end_unseen = im.bodyless;
        im.feeds = if copy != 0 { request } else { 0 };
    }
    // The pieces of an open body reach the compat request through its stream.
    let compat = get_handle_mut::<IncomingMessage>(request).filter(|im| copy != 0 && im.body_open);
    if let Some(im) = compat {
        im.body_bytes = Vec::new();
        im.arrived = true;
    }
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(stream_handle) {
        stream.exchange = Some(StreamExchange {
            request: reads,
            response,
            owns_request: copy != 0,
            shared,
            error: f64::from_bits(TAG_UNDEFINED),
            read_to_end: false,
            end_emitted: false,
        });
    }
    let mut ended = None;
    if let Some(state) = get_handle_mut::<ServerResponse>(response) {
        state.h2_stream = stream_handle;
        ended = state.held_end.as_ref().map(|_| state.held_data);
    }
    if let Some(has_data) = ended {
        // By the `'request'` listener, before the stream had its pair.
        end_writable(stream_handle, has_data);
    }
}

/// The copy of the request that only `stream_handle` reads.
pub(crate) fn own_request(stream_handle: i64) -> Option<i64> {
    let exchange = get_handle::<Http2StreamHandle>(stream_handle)?.exchange?;
    exchange.owns_request.then_some(exchange.request)
}

/// The pair of `response` is about to be retired and its ids reused: neither
/// the transport's abort nor the stream may name them afterwards.
pub(crate) fn detach_exchange(response: i64) {
    clear_timer(response);
    // It answers an HTTP/1 request and has no native state to detach.
    if crate::server::response_lean::is_lean(response) {
        return;
    }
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
    // Node never took in the body that a server's program did not ask for, so
    // its reader has nothing left.
    let server = state_of(stream_handle).is_some_and(|state| !state.client);
    let read_to_end = is_read_to_end(stream_handle) || (server && is_untouched(stream_handle));
    let end_emitted = end_emitted(stream_handle);
    let exchange = get_handle_mut::<Http2StreamHandle>(stream_handle)
        .and_then(|stream| stream.exchange.as_mut())
        .map(|exchange| {
            let gone = StreamExchange {
                request: 0,
                response: 0,
                owns_request: false,
                read_to_end,
                end_emitted,
                ..*exchange
            };
            std::mem::replace(exchange, gone)
        });
    let Some(exchange) = exchange.filter(|exchange| exchange.request != 0) else {
        return;
    };
    let answered = response_state(exchange.response).is_some_and(|state| state.writable_ended)
        && !is_destroyed(stream_handle);
    if answered {
        crate::server::request::end_unread(exchange.request);
        let ended =
            get_handle::<IncomingMessage>(exchange.request).is_some_and(|im| im.end_emitted);
        let stream = get_handle_mut::<Http2StreamHandle>(stream_handle);
        if let Some(own) = stream.and_then(|stream| stream.exchange.as_mut()) {
            own.end_emitted = ended;
        }
    }
    // The program never sees the reader of a client.
    if state_of(stream_handle).is_some_and(|state| state.client) {
        perry_ffi::drop_handle(exchange.request);
    } else if exchange.owns_request {
        // The copy is no one else's to release.
        crate::server::request::retire_incoming_message(exchange.request);
    }
}

/// Apply a transition of `handle`'s state, and give the program the flags that
/// follow from it.
pub(super) fn transition<R>(handle: i64, apply: impl FnOnce(&mut StreamState) -> R) -> Option<R> {
    let stream = get_handle_mut::<Http2StreamHandle>(handle)?;
    let state = stream.state.as_mut()?;
    let result = apply(state);
    stream.closed = state.life() >= Life::Closed;
    stream.destroyed = state.life() >= Life::Destroyed;
    Some(result)
}

pub(super) fn state_of(handle: i64) -> Option<StreamState> {
    get_handle::<Http2StreamHandle>(handle)?.state
}

fn exchange_of(handle: i64) -> Option<StreamExchange> {
    get_handle::<Http2StreamHandle>(handle)?.exchange
}

/// The response that a stream writes through.
pub(super) fn writer(handle: i64) -> i64 {
    exchange_of(handle).map_or(0, |exchange| exchange.response)
}

/// The request `handle` reads: a stream's, or itself.
pub(super) fn reader(handle: i64) -> i64 {
    exchange_of(handle).map_or(handle, |exchange| exchange.request)
}

/// `destroyed` of a stream or a request.
pub(crate) fn is_destroyed(handle: i64) -> bool {
    match get_handle::<Http2StreamHandle>(handle) {
        Some(stream) => stream.destroyed,
        None => get_handle::<IncomingMessage>(handle).is_none_or(|im| im.destroyed),
    }
}

/// `closed` of a stream.
pub(crate) fn is_closed(handle: i64) -> bool {
    get_handle::<Http2StreamHandle>(handle).is_some_and(|stream| stream.closed)
}

/// Whether a stream has an error or emitted `'close'`.
pub(crate) fn is_silent(handle: i64) -> bool {
    state_of(handle).is_none_or(|state| state.life() == Life::Gone)
        || !is_undefined(errored(handle))
}

/// Node's `errored` of a stream or a request, or `undefined`.
pub(crate) fn errored(handle: i64) -> f64 {
    let request = || get_handle::<IncomingMessage>(handle).map(|im| im.error);
    let error = exchange_of(handle).map(|exchange| exchange.error);
    error
        .or_else(request)
        .unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

pub(crate) fn is_read_to_end(handle: i64) -> bool {
    match exchange_of(handle) {
        Some(exchange) if exchange.request == 0 => exchange.read_to_end,
        _ => crate::server::request::read_to_end(reader(handle)),
    }
}

/// `readableEnded`: `'end'` was emitted.
pub(crate) fn end_emitted(handle: i64) -> bool {
    match exchange_of(handle) {
        Some(exchange) if exchange.request == 0 => exchange.end_emitted,
        _ => get_handle::<IncomingMessage>(reader(handle)).is_some_and(|im| im.end_emitted),
    }
}

/// Whether node's `eos()` settles at once for a stream or a request.
pub(super) fn is_over(handle: i64) -> bool {
    is_closed(handle)
        || is_destroyed(handle)
        || !is_undefined(errored(handle))
        || is_read_to_end(handle)
}

/// How a stream or a request that is over ended, as node's `eos()` tells it:
/// `null`, or an error, also for one closed before its end.
pub(super) fn outcome(handle: i64) -> f64 {
    let error = errored(handle);
    if !is_undefined(error) {
        error
    } else if is_read_to_end(handle) {
        null_value()
    } else {
        stream_error("Premature close", "ERR_STREAM_PREMATURE_CLOSE")
    }
}

/// Run `method` of a stream or a request.
pub(super) unsafe fn call(handle: i64, method: &str, args: &[f64]) {
    unsafe {
        let emitter = emitter::dispatch(handle, method, args);
        if emitter.or_else(|| dispatch(handle, method, args)).is_none() {
            request_method(
                handle,
                method.as_ptr(),
                method.len(),
                args.as_ptr(),
                args.len(),
            );
        }
    }
}

/// Destroy a stream or a request with an `AbortError`.
pub(super) fn destroy_aborted(handle: i64, error: f64) {
    if exchange_of(handle).is_some() {
        destroy(handle, Some(error), Some(CANCEL));
    } else {
        let none = f64::from_bits(TAG_UNDEFINED);
        crate::server::request::destroy_compat(handle, Some(error), none);
    }
}

/// Run `method` on a stream, or `None` for one that does nothing here.
pub(super) unsafe fn dispatch(handle: i64, method: &str, args: &[f64]) -> Option<f64> {
    let stream = get_handle::<Http2StreamHandle>(handle)?;
    let exchange = stream.exchange?;
    let client = stream.state.is_some_and(|state| state.client);
    if client
        && matches!(
            method,
            "respond" | "pushStream" | "respondWithFile" | "respondWithFD"
        )
    {
        return None;
    }
    let this = handle_to_pointer_f64(handle);
    let undefined = f64::from_bits(TAG_UNDEFINED);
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
        "setEncoding" | "pause" | "resume" => {
            on_request();
            this
        }
        "read" | "pipe" => on_request(),
        "@@asyncIterator" => async_iterator::create(handle, true),
        "iterator" => {
            let destroys = async_iterator::destroy_on_return(args.first().copied());
            async_iterator::create(handle, destroys)
        }
        "respond" => {
            respond(handle, exchange.response, args);
            undefined
        }
        "write" => write(handle, exchange.response, args),
        "end" => {
            end(handle, exchange.response, args);
            this
        }
        "cork" | "uncork" => on_response(),
        "destroy" => {
            let error = args.first().copied().filter(|error| truthy(*error));
            let callback = args.get(1).copied().unwrap_or(undefined);
            let scope = perry_ffi::TransientRootScope::enter();
            let [callback, given] =
                [callback, error.unwrap_or(undefined)].map(|value| scope.root_nanbox(value));
            let over = state_of(handle).is_some_and(|state| state.life() >= Life::Destroyed);
            destroy(handle, error, None);
            perry_ffi::call_destroy_callback(callback.get(), over, given.get());
            this
        }
        "close" => {
            let code = close_code(args.first().copied().unwrap_or(undefined));
            let callback = args.get(1).copied().filter(|cb| !is_undefined(*cb));
            let callback = callback.map_or(0, |cb| function_arg("callback", Some(cb)));
            let open = state_of(handle).is_some_and(|state| state.life() == Life::Open);
            if open && callback != 0 {
                let stream = get_handle_mut::<Http2StreamHandle>(handle)?;
                let listeners = stream.listeners.entry("close".into()).or_default();
                listeners.push(callback);
            }
            close(handle, code);
            undefined
        }
        "setTimeout" => {
            set_timeout(exchange.response, args);
            this
        }
        "sendTrailers" => {
            trailers::send(handle, exchange.response, args.first().copied());
            undefined
        }
        "additionalHeaders" => {
            inform(handle, exchange.response, args.first().copied());
            undefined
        }
        "pushStream" => throw_with_code(
            "HTTP/2 client has disabled push streams",
            "ERR_HTTP2_PUSH_DISABLED",
            ErrorKind::Error,
        ),
        "respondWithFile" | "respondWithFD" => {
            let from_path = method == "respondWithFile";
            file_response::respond(handle, exchange.response, from_path, args);
            undefined
        }
        _ => return None,
    })
}

const INTERNAL_ERROR: u32 = 2;
pub(super) const CANCEL: u32 = 8;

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
    fn js_queue_microtask(callback: i64);
    fn js_queue_next_tick_args(callback: i64, args: *const f64, count: i32);
    fn js_is_truthy(value: f64) -> i32;
    fn js_array_is_array(value: f64) -> f64;
    fn js_util_inspect(value: f64, options: f64) -> f64;
    fn js_net_validate_socket_timeout(value: f64);
    fn js_perry_schedule_native_timeout(callback: i64, delay: f64) -> i64;
    fn js_timer_unref(timer: i64);
    fn js_clear_timeout_value(timer: f64);
    fn js_util_types_is_any_array_buffer(value: f64) -> f64;
}

pub(crate) fn truthy(value: f64) -> bool {
    unsafe { js_is_truthy(value) != 0 }
}

fn is_undefined(value: f64) -> bool {
    value.to_bits() == TAG_UNDEFINED
}

pub(crate) fn throw_invalid_type(name: &str, expected: &str, value: f64) -> ! {
    let received = crate::client_incoming_emitter::describe_received(value);
    let kind = match name.contains('.') {
        true => "property",
        false => "argument",
    };
    throw_with_code(
        &format!("The \"{name}\" {kind} must be {expected}. Received {received}"),
        "ERR_INVALID_ARG_TYPE",
        ErrorKind::TypeError,
    )
}

/// Node's `validateFunction`.
pub(crate) fn function_arg(name: &str, value: Option<f64>) -> i64 {
    match closure_arg(value) {
        0 => {
            let value = value.unwrap_or(f64::from_bits(TAG_UNDEFINED));
            throw_invalid_type(name, "of type function", value)
        }
        callback => callback,
    }
}

/// Node's `assertIsObject`: no other value than an object or `undefined`.
pub(crate) fn assert_object(name: &str, value: f64) {
    unsafe extern "C" {
        fn js_is_symbol(value: f64) -> i32;
    }
    // SAFETY: the value is live, and only its kind is read.
    let symbol = unsafe { js_is_symbol(value) } != 0;
    if !is_undefined(value) && (symbol || !is_plain_object(value)) {
        throw_invalid_type(name, "of type object", value);
    }
}

/// The code of `close()`, a 32-bit unsigned integer.
fn close_code(value: f64) -> u32 {
    if is_undefined(value) {
        return 0;
    }
    let Some(code) = numeric_value(value) else {
        throw_invalid_type("code", "of type number", value)
    };
    let expected = if code.fract() != 0.0 {
        "an integer"
    } else if !(0.0..=f64::from(u32::MAX)).contains(&code) {
        ">= 0 && <= 4294967295"
    } else {
        return code as u32;
    };
    let received = crate::agent::format_received_number(code);
    throw_with_code(
        &format!(
            "The value of \"code\" is out of range. It must be {expected}. Received {received}"
        ),
        "ERR_OUT_OF_RANGE",
        ErrorKind::RangeError,
    )
}

/// `encoding`, or `None` for one that asks for the default.
pub(crate) fn encoding_arg(encoding: Option<f64>) -> Option<f64> {
    let encoding = encoding.filter(|encoding| truthy(*encoding))?;
    if unsafe { js_buffer_is_encoding(encoding) } == 0 {
        let name = match crate::is_string_value(encoding) {
            true => encoding,
            false => unsafe { js_util_inspect(encoding, f64::from_bits(TAG_UNDEFINED)) },
        };
        let name = crate::extract_string_value(name).unwrap_or_default();
        throw_with_code(
            &format!("Unknown encoding: {name}"),
            "ERR_UNKNOWN_ENCODING",
            ErrorKind::TypeError,
        );
    }
    Some(encoding)
}

/// `chunk` as a Buffer, by node's `Writable.write` rules.
pub(crate) fn chunk_buffer(chunk: f64, encoding: Option<f64>) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    if JsValue::from_bits(chunk.to_bits()).is_null() {
        throw_with_code(
            "May not write null values to stream",
            "ERR_STREAM_NULL_VALUES",
            ErrorKind::TypeError,
        );
    }
    let encoding = encoding.filter(|encoding| closure_arg(Some(*encoding)) == 0);
    let encoding = encoding_arg(encoding.filter(|_| crate::is_string_value(chunk)));
    let encoding = encoding.unwrap_or(undefined);
    let expected = "of type string or an instance of Buffer, TypedArray, or DataView";
    if truthy(unsafe { js_util_types_is_any_array_buffer(chunk) })
        || crate::client_incoming_emitter::is_key(chunk)
    {
        throw_invalid_type("chunk", expected, chunk);
    }
    match crate::client_incoming_read::unshift_bytes(chunk, encoding) {
        Some(bytes) => buffer_value_from_bytes(&bytes),
        None => throw_invalid_type("chunk", expected, chunk),
    }
}

/// The last function among `args`, or zero.
fn trailing_callback(args: &[f64]) -> i64 {
    let callbacks = args.iter().rev().map(|arg| closure_arg(Some(*arg)));
    callbacks.into_iter().find(|cb| *cb != 0).unwrap_or(0)
}

pub(super) fn stream_error(message: &str, code: &str) -> f64 {
    f64::from_bits(perry_ffi::error_value_with_code(message, code, ErrorKind::Error).bits())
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
    let state = state_of(handle);
    if state.is_none_or(|state| state.writable() != Writable::Open) {
        write_after_end(handle, callback.get(), true);
        return bool_value(false);
    }
    if state_of(handle).is_some_and(|s| s.life() == Life::Open) && !headers_sent(handle, response) {
        respond(handle, response, &[]);
    }
    transition(handle, |state| state.writing = true);
    let below_hwm = js_node_http_res_write_with_cb(response, chunk.get(), callback.get()) != 0;
    tick(handle, Step::Written, None);
    bool_value(below_hwm)
}

/// Data after the end fails its callback, and the stream unless it is already
/// destroyed. Node's `write()` tells the callback first and `end()` the stream.
fn write_after_end(handle: i64, callback: i64, callback_first: bool) {
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let error = scope.root_nanbox(stream_error(
        "write after end",
        "ERR_STREAM_WRITE_AFTER_END",
    ));
    let fails = state_of(handle).is_some_and(|state| state.life() < Life::Destroyed);
    if fails {
        set_error(handle, Some(error.get()));
    }
    for to_callback in [callback_first, !callback_first] {
        if to_callback && callback.get() != 0 {
            unsafe { js_queue_next_tick_args(callback.get(), &error.get(), 1) };
        } else if !to_callback && fails {
            tick(handle, Step::Error, Some(error.get()));
        }
    }
}

/// `stream.end([chunk[, encoding]][, callback])`.
fn end(handle: i64, response: i64, args: &[f64]) {
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(trailing_callback(args));
    let chunk = args
        .first()
        .copied()
        .filter(|chunk| !is_nullish(*chunk) && closure_arg(Some(*chunk)) == 0);
    let has_data = chunk.is_some();
    let chunk = chunk.map(|chunk| chunk_buffer(chunk, args.get(1).copied()));
    let chunk = scope.root_nanbox(chunk.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    let writable = state_of(handle).map_or(Writable::Failed, |state| state.writable());
    let (message, code) = match writable {
        Writable::Open => {
            if state_of(handle).is_some_and(|s| s.life() == Life::Open)
                && !headers_sent(handle, response)
            {
                respond(handle, response, &[]);
            }
            end_writable(handle, has_data);
            unsafe { js_node_http_res_end_with_cb(response, chunk.get(), 0) };
            return hold_callback(response, callback.get());
        }
        _ if has_data => return write_after_end(handle, callback.get(), false),
        // It runs after the callback of the first `end()`.
        Writable::Ending | Writable::Flushing => return hold_callback(response, callback.get()),
        Writable::Finished => (
            "Cannot call end after a stream was finished",
            "ERR_STREAM_ALREADY_FINISHED",
        ),
        Writable::Failed => (
            "Cannot call end after a stream was destroyed",
            "ERR_STREAM_DESTROYED",
        ),
    };
    if callback.get() != 0 {
        let error = scope.root_nanbox(stream_error(message, code));
        unsafe { js_queue_next_tick_args(callback.get(), &error.get(), 1) };
    }
}

/// Keep the callback of an `end()` of the stream for the tail.
fn hold_callback(response: i64, callback: i64) {
    let held = get_handle_mut::<ServerResponse>(response).and_then(|sr| sr.held_end.as_mut());
    if let Some(callbacks) = held.filter(|_| callback != 0) {
        callbacks.push((EndOf::Stream, callback));
    }
}

pub(crate) fn writable_ended(handle: i64) -> bool {
    state_of(handle).is_some_and(|state| state.writable() != Writable::Open)
}

/// `writableEnded`: a `destroy(error)` ends no side, a plain one does.
pub(crate) fn writable_was_ended(handle: i64) -> bool {
    writable_ended(handle)
        && (state_of(handle).is_some_and(|state| state.ended) || is_undefined(errored(handle)))
}

/// `writableFinished`: `'finish'` was emitted.
pub(crate) fn writable_finished(handle: i64) -> bool {
    state_of(handle).is_some_and(|state| state.writable() == Writable::Finished)
}

/// The writable side ends: its tail runs on the next tick, or once the
/// transport has the data. The response keeps the callbacks until then.
pub(crate) fn end_writable(handle: i64, has_data: bool) {
    match transition(handle, |state| state.end(has_data)).flatten() {
        Some(Writable::Ending) => tick(handle, Step::Finish, None),
        // The transport of a client says when the data left.
        Some(_) if state_of(handle).is_some_and(|state| state.client) => {}
        Some(_) => tick(handle, Step::Later, None),
        None => {}
    }
}

/// The request's body ended. Node destroys a closed stream then, except one
/// that ended with its head, which its transport closes.
pub(crate) fn read_ended(handle: i64, bodyless: bool) {
    if bodyless {
        tick(handle, Step::Later, None);
    } else {
        settle(handle);
    }
}

/// What a stream does on a later tick. Each step asks the state again.
#[derive(Clone, Copy)]
enum Step {
    /// Run the write callbacks. The response holds those until it ends, but
    /// the program may end the stream from one.
    Written,
    /// Emit `'error'` alone.
    Error,
    /// Run the tail of an `end()` that had nothing to send.
    Finish,
    /// [`settle`] once the program's ticks and microtasks have run, when Node's
    /// transport acts.
    Later,
    Drained,
    Settle,
    /// Emit the `'error'` the stream owes and `'close'`.
    Close,
    Timeout,
    Destroy,
    /// Send the head that waited for what follows it.
    Flush,
    /// Close the stream of an answered request that nobody read.
    CloseUnread,
    /// End the body with the trailers that the program sent.
    Trailers,
}

const STEPS: [Step; 12] = [
    Step::Written,
    Step::Error,
    Step::Finish,
    Step::Later,
    Step::Drained,
    Step::Settle,
    Step::Close,
    Step::Timeout,
    Step::Destroy,
    Step::Flush,
    Step::CloseUnread,
    Step::Trailers,
];

fn tick(handle: i64, step: Step, error: Option<f64>) {
    unsafe { js_queue_next_tick_args(step_closure(handle, step, error), std::ptr::null(), 0) };
}

fn step_closure(handle: i64, step: Step, error: Option<f64>) -> i64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = scope.root_nanbox(error.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    let turn = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(stream_turn, 0; with_flags(perry_ffi::FN_BUILTIN)),
        3,
    ) as i64);
    unsafe {
        let closure = turn.get() as *mut perry_ffi::RawClosureHeader;
        // The boxed handle keeps the id from being reused before the turn.
        perry_ffi::set_closure_capture_f64(closure, 0, handle_to_pointer_f64(handle));
        perry_ffi::set_closure_capture_f64(closure, 1, error.get());
        perry_ffi::set_closure_capture_f64(closure, 2, step as u32 as f64);
    }
    turn.get()
}

/// `setTimeout(msecs[, callback])` of the stream of `response`, which the
/// compat pair shares: `'timeout'` once nothing was written for that long.
pub(crate) fn set_timeout(response: i64, args: &[f64]) {
    let request = crate::server::response::req_handle_of(response);
    let Some(state) = response_state(response) else {
        return;
    };
    let life = state_of(state.h2_stream).map_or(Life::Open, |state| state.life());
    let over = get_handle::<IncomingMessage>(request).is_none_or(|im| im.close_emitted);
    if over || life >= Life::Destroyed {
        return;
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let msecs = args.first().copied().unwrap_or(undefined);
    unsafe { js_net_validate_socket_timeout(msecs) };
    let msecs = numeric_value(msecs).unwrap_or(0.0).min(f64::from(i32::MAX));
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_nanbox(args.get(1).copied().unwrap_or(undefined));
    clear_timer(response);
    if let Some(state) = response_state_mut(response) {
        state.timeout = msecs;
    }
    restart_timer(response);
    if is_undefined(callback.get()) {
        return;
    }
    let callback = function_arg("callback", Some(callback.get()));
    let stream = response_state(response).map_or(0, |state| state.h2_stream);
    let (owner, event) = match stream {
        0 => (request, STREAM_TIMEOUT),
        stream => (stream, "timeout"),
    };
    let listener = match msecs {
        0.0 => callback,
        _ => create_im_once_wrapper(owner, event, callback),
    };
    let listeners = match stream {
        0 => get_handle_mut::<IncomingMessage>(owner).map(|im| &mut im.listeners),
        _ => get_handle_mut::<Http2StreamHandle>(owner).map(|stream| &mut stream.listeners),
    };
    let Some(listeners) = listeners else { return };
    if msecs == 0.0 {
        crate::server::request::remove_from(listeners, event, listener);
    } else {
        listeners.entry(event.into()).or_default().push(listener);
    }
}

/// Count the time of `set_timeout` from now.
pub(crate) fn restart_timer(response: i64) {
    let msecs = get_handle::<ServerResponse>(response).map_or(0.0, |state| state.timeout);
    if msecs == 0.0 {
        return;
    }
    clear_timer(response);
    let timer = unsafe {
        js_perry_schedule_native_timeout(step_closure(response, Step::Timeout, None), msecs)
    };
    unsafe { js_timer_unref(timer) };
    if let Some(state) = get_handle_mut::<ServerResponse>(response) {
        (state.timeout, state.timer) = (msecs, timer);
    }
}

/// The stream of `response` is closed or gone, and times nothing more.
pub(crate) fn clear_timer(response: i64) {
    let Some(state) = get_handle_mut::<ServerResponse>(response) else {
        return;
    };
    state.timeout = 0.0;
    let timer = std::mem::take(&mut state.timer);
    if timer != 0 {
        unsafe { js_clear_timeout_value(timer as f64) };
    }
}

/// Emit `'timeout'` on the compat pair and on the stream.
fn emit_timeout(response: i64) {
    let Some(state) = get_handle_mut::<ServerResponse>(response) else {
        return;
    };
    state.timer = 0;
    let request = state.req_handle;
    let of_request = |event| {
        get_handle::<IncomingMessage>(request)
            .and_then(|im| im.listeners.get(event).cloned())
            .unwrap_or_default()
    };
    emit(
        handle_to_pointer_f64(request),
        &of_request("timeout"),
        || [],
    );
    let of_response = crate::server::response::response_event_listeners(response, "timeout");
    emit(handle_to_pointer_f64(response), &of_response, || []);
    emit(
        handle_to_pointer_f64(request),
        &of_request(STREAM_TIMEOUT),
        || [],
    );
    if let Some(state) = response_state(response).filter(|state| state.h2_stream != 0) {
        emit_own(state.h2_stream, "timeout");
    }
}

unsafe extern "C" fn stream_turn(
    closure: *const perry_ffi::RawClosureHeader,
    _: perry_ffi::JsThis,
) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let capture = |index| unsafe { perry_ffi::closure_capture_f64(closure, index) };
    let handle = (capture(0).to_bits() & PTR_MASK) as i64;
    let error = Some(capture(1)).filter(|error| !is_nullish(*error));
    let response = || exchange_of(handle).map_or(0, |exchange| exchange.response);
    match STEPS[capture(2) as usize] {
        Step::Written => written(handle, response()),
        Step::Error => {
            emit_error(handle, error.unwrap_or(undefined));
        }
        // A request that is not open yet finishes when it is.
        Step::Finish if is_pending(handle) => {}
        Step::Finish => {
            finish(handle, response());
            // Node's `kMaybeDestroy`.
            let read =
                get_handle::<IncomingMessage>(reader(handle)).is_some_and(|im| im.end_emitted);
            let state = state_of(handle);
            if read
                && state.is_some_and(|state| {
                    state.life() == Life::Closed && state.writable() == Writable::Finished
                })
            {
                destroy(handle, None, None);
            } else {
                tick(handle, Step::Later, None);
            }
        }
        // A tick queued by a microtask runs once there are none left.
        Step::Later => unsafe { js_queue_microtask(step_closure(handle, Step::Drained, None)) },
        Step::Drained => tick(handle, Step::Settle, None),
        Step::Settle => settle(handle),
        Step::Close => emit_close(handle, error),
        // Of a response, which a server without streams has too.
        Step::Timeout => emit_timeout(handle),
        Step::Destroy => destroy(handle, error, None),
        // The program can ask for the body in the ticks before this one.
        Step::CloseUnread if !is_untouched(handle) => {}
        Step::CloseUnread => close(handle, 0),
        Step::Trailers => {
            trailers::release(handle);
            if state_of(handle).is_some_and(|state| state.writable() == Writable::Finished) {
                close_unread(handle);
            }
        }
        Step::Flush => {
            transition(handle, |state| state.head_waits = false);
            if let Some((target, _)) = turnloop_target_of_stream(handle) {
                crate::server::turnloop_h2::conn::flush_id(target);
            }
        }
    }
    undefined
}

/// Run the callbacks of the writes. Each waits until the transport took its
/// data, so that a producer goes no faster than the peer.
fn written(handle: i64, response: i64) {
    let client = state_of(handle).is_some_and(|state| state.client);
    if client && (is_pending(handle) || response_state(response).is_some_and(|r| r.needs_drain)) {
        return;
    }
    let target = turnloop_target_of_stream(handle);
    let waiting =
        target.and_then(|(conn, id)| crate::server::turnloop_h2::stream::await_sent(conn, id));
    if waiting.is_none() {
        transition(handle, |state| state.writing = false);
    }
    let due = take_sent_callbacks(response, waiting.unwrap_or(0));
    let scope = perry_ffi::TransientRootScope::enter();
    for callback in scope.root_addrs(&due) {
        emit(f64::from_bits(TAG_UNDEFINED), &[callback.get()], || {
            [null_value()]
        });
    }
}

/// The transport took data that a write callback waits for.
pub(super) fn all_written(handle: i64) {
    let response = exchange_of(handle).map_or(0, |exchange| exchange.response);
    written(handle, response);
}

/// Whether the peer still has to make room for what `response`, of the compat
/// API, sent. Its stream then has its callbacks, and is made here for one that
/// has none.
pub(crate) fn follows_stream(response: i64) -> bool {
    use crate::server::turnloop_route::ResponseConnection::H2Session;
    let state = get_handle::<ServerResponse>(response).filter(|state| state.http2_compat);
    let Some((H2Session(session), id)) = state.and_then(|state| state.turnloop) else {
        return false;
    };
    let unsent = turnloop_conn_of_session(session)
        .is_some_and(|target| crate::server::turnloop_h2::stream::has_unsent(target, id as u32));
    unsent && of_compat(response).is_some()
}

/// The write callbacks of a compat response are due: whether they wait.
pub(crate) fn hold_write_callbacks(response: i64) -> bool {
    if !follows_stream(response) {
        return false;
    }
    let stream = response_state(response).map_or(0, |state| state.h2_stream);
    transition(stream, |state| state.writing = true);
    written(stream, response);
    true
}

/// A client stream that waits for the transport, or for the peer to take one
/// more.
fn is_pending(handle: i64) -> bool {
    get_handle::<Http2StreamHandle>(handle).is_some_and(|stream| {
        let live = |state: StreamState| state.transport() == Transport::Live;
        stream.pending && stream.state.is_some_and(live)
    })
}

/// A client stream that waited is open now.
pub(super) fn ready(handle: i64) {
    emit_own(handle, "ready");
    if state_of(handle).is_some_and(|state| state.reset_due) {
        transition(handle, |state| state.report(Transport::Done));
        tick(handle, Step::Later, None);
    }
    match state_of(handle) {
        Some(state) if state.writable() == Writable::Ending => tick(handle, Step::Finish, None),
        Some(state) if state.writing => tick(handle, Step::Written, None),
        _ => {}
    }
}

/// The transport took what a client wrote: `'drain'`, then the callbacks.
pub(crate) fn drained(handle: i64) {
    let response = exchange_of(handle).map_or(0, |exchange| exchange.response);
    if crate::server::response::drain_ready(response) {
        emit_own(handle, "drain");
    } else if response_state(response).is_some_and(|response| response.needs_drain)
        && let Some((target, id)) = turnloop_target_of_stream(handle)
    {
        crate::server::turnloop_h2::stream::await_drain(target, id);
    }
    written(handle, response);
}

/// The transport has all that `end()` left to send, and the peer's side is open.
pub(super) fn sent(handle: i64) {
    let response = exchange_of(handle).map_or(0, |exchange| exchange.response);
    let sending = transition(handle, |state| std::mem::take(&mut state.sending));
    if state_of(handle).is_some_and(|state| state.writable() == Writable::Flushing) {
        finish(handle, response);
    } else if sending == Some(true) {
        close_unread(handle);
    }
}

/// End the writable side of a request that ends with its head, or of a response
/// whose body the transport has.
pub(super) fn end_request(handle: i64) {
    let response = exchange_of(handle).map_or(0, |exchange| exchange.response);
    if let Some(response) = get_handle_mut::<ServerResponse>(response) {
        response.writable_ended = true;
        response.held_end = Some(Vec::new());
    }
    end_writable(handle, false);
}

pub(super) fn destroy_later(handle: i64, error: f64) {
    tick(handle, Step::Destroy, Some(error));
}

/// Run the tail of the writable side: the callbacks, then `'finish'`.
fn finish(handle: i64, response: i64) {
    if transition(handle, StreamState::finish) != Some(true) {
        return;
    }
    // As in Node, a callback that throws takes the place of `'finish'`.
    if crate::server::response_end::run_held_callbacks(response) {
        emit_own(handle, "finish");
    }
    // The `close()` of a client, or of a stream that nothing else ends, let the
    // body go out first.
    if state_of(handle).is_some_and(|state| {
        (state.client || state.awaits_trailers() || state.sending) && state.life() == Life::Closed
    }) {
        let code = get_handle::<Http2StreamHandle>(handle).map_or(0, |stream| stream.rst_code);
        reset(handle, code as u32);
        tick(handle, Step::Later, None);
    }
    close_unread(handle);
}

/// Node's `kMaybeDestroy`: an answered request that nobody reads is over.
fn close_unread(handle: i64) {
    if is_unread(handle) {
        immediate(handle, Step::CloseUnread);
    }
}

fn immediate(handle: i64, step: Step) {
    let scope = perry_ffi::TransientRootScope::enter();
    let turn = scope.root_addr(step_closure(handle, step, None));
    perry_ffi::native_stream::queue_immediate(handle_to_pointer_f64(turn.get()));
}

/// The trailers go out once the program's current code has run.
pub(super) fn trailers_later(handle: i64) {
    immediate(handle, Step::Trailers);
}

/// Whether the peer still sends a body that the program never asked for.
fn is_unread(handle: i64) -> bool {
    let waits = |state: StreamState| {
        !state.client
            && !state.awaits_trailers()
            && !state.sending
            && state.life() == Life::Open
            && state.transport() == Transport::Live
    };
    state_of(handle).is_some_and(waits) && is_untouched(handle)
}

fn is_untouched(handle: i64) -> bool {
    get_handle::<IncomingMessage>(reader(handle)).is_some_and(|im| im.is_untouched())
}

/// Take the stream as far as its transport allows. Node does this from the
/// transport's own callbacks, so it runs after the program's current code and
/// ticks.
pub(crate) fn settle(handle: i64) {
    let Some((state, exchange, code)) = get_handle::<Http2StreamHandle>(handle)
        .and_then(|stream| Some((stream.state?, stream.exchange?, stream.rst_code)))
    else {
        return;
    };
    if state.life() >= Life::Destroyed {
        return;
    }
    match state.transport() {
        Transport::Live => return,
        Transport::Lost if !state.client => return lose(handle),
        // GOAWAY(NO_ERROR) ends the session without completing this stream.
        Transport::Lost => return destroy(handle, None, Some(CANCEL)),
        Transport::Reset(code) if state.life() == Life::Open => {
            close(handle, code);
            // A write under way can no longer reach the peer.
            if code != 0 || state.writing {
                destroy(handle, None, None);
            }
            return;
        }
        // It comes back here once closed.
        Transport::Done if state.client && state.life() == Life::Open => return close(handle, 0),
        Transport::Reset(_) | Transport::Done => {}
    }
    // The request's body and its end come first.
    if crate::server::response_end::tail_is_held(exchange.response) {
        return;
    }
    match state.writable() {
        Writable::Ending => return,
        // `res.destroy()` of a shared pair.
        Writable::Open if state.life() == Life::Open => return destroy(handle, None, None),
        Writable::Open => return,
        // The write that failed took the place of the tail.
        Writable::Flushing if state.errored() || state.cut => {}
        // The read side starts to end first, so that `'end'` can follow
        // `'finish'` at once.
        Writable::Flushing if code == 0 => {
            crate::server::request::end_closed(exchange.request);
            return tick(handle, Step::Finish, None);
        }
        Writable::Flushing => finish(handle, exchange.response),
        Writable::Finished | Writable::Failed => {}
    }
    if code == 0 && !is_silent(handle) {
        crate::server::request::end_closed(exchange.request);
        let unread = get_handle::<IncomingMessage>(exchange.request)
            .is_some_and(|im| !im.end_emitted && !im.destroyed);
        if unread {
            // The end of the body settles the stream again.
            return;
        }
    }
    destroy(handle, None, None);
}

/// The connection of a server's stream is gone: Node closes the stream with
/// CANCEL.
pub(super) fn lose(handle: i64) {
    close(handle, CANCEL);
    destroy(handle, None, None);
}

/// Send what waits for the transport once the program's current code has run.
pub(super) fn flush_later(handle: i64) {
    tick(handle, Step::Flush, None);
}

/// `stream.headersSent`.
pub(crate) fn head_is_sent(handle: i64) -> bool {
    headers_sent(
        handle,
        exchange_of(handle).map_or(0, |exchange| exchange.response),
    )
}

pub(super) fn set_sent_headers(handle: i64, sent: super::headers::Sent) {
    let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) else {
        return;
    };
    match sent {
        super::headers::Sent::Object(object) => stream.sent_headers = object.get(),
        super::headers::Sent::Entries(entries) => stream.sent_entries = Some(entries),
    }
}

/// `stream.sentHeaders`. The head of a compat response, and the one a first
/// `write()` sends, is in the response.
pub(crate) fn sent_headers(handle: i64) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let known = get_handle::<Http2StreamHandle>(handle).map_or(undefined, |s| s.sent_headers);
    if !is_undefined(known) || !head_is_sent(handle) {
        return known;
    }
    let entries =
        get_handle_mut::<Http2StreamHandle>(handle).and_then(|stream| stream.sent_entries.take());
    if let Some(entries) = entries {
        let headers = entries.object();
        if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
            stream.sent_headers = headers;
        }
        return headers;
    }
    let response = exchange_of(handle).map_or(0, |exchange| exchange.response);
    let Some(head) = response_state(response).map(|response| {
        let mut head = vec![(":status".to_string(), response.status_code.to_string())];
        let fields = response.snapshot_headers().into_iter();
        head.extend(fields.map(|(name, value)| (name.to_ascii_lowercase(), value)));
        head
    }) else {
        return known;
    };
    let headers = super::headers::headers_object(&head);
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
        stream.sent_headers = headers;
    }
    headers
}

/// `stream` of a compat request or response, or `None` for another object. A
/// server without a `'stream'` listener makes it when the program asks.
pub(crate) fn of_compat(handle: i64) -> Option<f64> {
    let response = match get_handle::<IncomingMessage>(handle) {
        Some(im) if im.http2_compat => im.h2_response,
        Some(_) => return None,
        None => handle,
    };
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let Some(state) = get_handle::<ServerResponse>(response) else {
        return (response != handle).then_some(undefined);
    };
    if !state.http2_compat {
        return None;
    }
    if state.h2_stream != 0 {
        return Some(handle_to_pointer_f64(state.h2_stream));
    }
    let Some((crate::server::turnloop_route::ResponseConnection::H2Session(session), id)) =
        state.turnloop
    else {
        return Some(undefined);
    };
    let request = state.req_handle;
    let make = || {
        let stream = register_turnloop_stream_handle(session, 0, id as i64);
        // The id may be a recycled one.
        unsafe { crate::server::types::js_handle_clear_side_tables(stream) };
        stream
    };
    let live = turnloop_conn_of_session(session).and_then(|target| {
        crate::server::turnloop_h2::stream::stream_handle(target, id as u32, make)
    });
    let stream = live.unwrap_or_else(make);
    attach_exchange(stream, request, response, true);
    if live.is_none() {
        let cut = get_handle::<IncomingMessage>(request).and_then(|im| im.cut);
        let how = cut.unwrap_or(Transport::Done);
        transition(stream, |state| state.report(how));
        tick(stream, Step::Later, None);
    }
    crate::server::request::catch_up(reader(stream), request);
    Some(handle_to_pointer_f64(stream))
}

fn headers_sent(handle: i64, response: i64) -> bool {
    get_handle::<Http2StreamHandle>(handle).is_some_and(|stream| stream.headers_sent)
        || response_state_mut(response).is_some_and(|response| response.headers_sent)
}

pub(super) fn is_array(value: f64) -> bool {
    truthy(unsafe { js_array_is_array(value) })
}

fn is_object(value: f64) -> bool {
    JsValue::from_bits(value.to_bits()).is_pointer() && closure_arg(Some(value)) == 0
}

/// Node's `validateObject`: neither a function nor an array.
pub(super) fn is_plain_object(value: f64) -> bool {
    is_object(value) && !is_array(value)
}

/// `stream.respond([headers[, options]])`: send the head now. Node ends the
/// stream itself when the response has no body.
fn respond(handle: i64, response: i64, args: &[f64]) {
    check_unanswered(handle, response);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let options = args.get(1).copied().unwrap_or(undefined);
    if !is_undefined(options) && !is_plain_object(options) {
        throw_invalid_type("options", "of type object", options);
    }
    let headers = args.first().copied().unwrap_or(undefined);
    if !is_undefined(headers) && !is_object(headers) {
        throw_invalid_type("headers", "an instance of Array or Object", headers);
    }
    // Reading the option allocates, which can move the headers.
    let scope = perry_ffi::TransientRootScope::enter();
    let headers = scope.root_nanbox(headers);
    let options = scope.root_nanbox(options);
    let option = |name| {
        let options = JsValue::from_bits(options.get().to_bits());
        truthy(f64::from_bits(
            perry_ffi::object_field_by_name(options, name).bits(),
        ))
    };
    let end_stream = option("endStream");
    let waits = option("waitForTrailers");
    let send_date = super::headers::sends_date(options.get());
    let head = super::headers::prepare_head(&scope, headers.get(), send_date).validated();
    let status = head.status;

    let bodyless = end_stream || matches!(status, 204 | 205 | 304) || is_head_request(handle);
    take_head(handle, response, head);
    if bodyless {
        return end_with_head(handle, response);
    }
    send_head(handle, response, waits);
}

/// One frame is the head and the end of the stream.
pub(super) fn end_with_head(handle: i64, response: i64) {
    end_writable(handle, false);
    let end = b"end";
    unsafe { response_method(response, end.as_ptr(), end.len(), std::ptr::null(), 0) };
}

pub(super) fn is_head_request(handle: i64) -> bool {
    get_handle::<IncomingMessage>(reader(handle)).is_some_and(|im| im.method == "HEAD")
}

/// The response has this head now.
pub(super) fn take_head(handle: i64, response: i64, head: super::headers::ResponseHead) {
    let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) else {
        return;
    };
    stream.headers_sent = true;
    set_sent_headers(handle, head.sent);
    if let Some(state) = response_state_mut(response) {
        state.status_code = head.status;
        // The transport adds no date that this head goes without.
        state.send_date &= head.fields.iter().any(|(name, _)| name == "date");
    }
    for (name, values) in head.fields {
        for value in values {
            crate::server::response::header_values::append(response, &name, string_value(&value));
        }
    }
    restart_timer(response);
}

/// Send the head of a response with a body.
pub(super) fn send_head(handle: i64, response: i64, waits: bool) {
    if waits {
        trailers::wait(handle);
    }
    if crate::server::response::begin_streaming_head(response, true) {
        // What the program sends in this turn leaves with the head.
        transition(handle, |state| state.head_waits = true);
        tick(handle, Step::Flush, None);
    } else {
        js_node_http_res_flush_headers(response);
    }
}

/// A stream has one response, while it is open.
pub(super) fn check_unanswered(handle: i64, response: i64) {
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
}

/// `stream.additionalHeaders(headers)`: a 1xx head, before that of the response.
fn inform(handle: i64, response: i64, headers: Option<f64>) {
    if state_of(handle).is_none_or(|state| state.life() >= Life::Closed) {
        throw_with_code(
            "The stream has been destroyed",
            "ERR_HTTP2_INVALID_STREAM",
            ErrorKind::Error,
        );
    }
    if headers_sent(handle, response) {
        throw_with_code(
            "Cannot specify additional headers after response initiated",
            "ERR_HTTP2_HEADERS_AFTER_RESPOND",
            ErrorKind::Error,
        );
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let headers = headers.unwrap_or(undefined);
    if !is_undefined(headers) && !is_plain_object(headers) {
        throw_invalid_type("headers", "of type object", headers);
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let (mut sent, mut fields) = super::headers::read(&scope, headers);
    if let Some((_, values)) = fields.iter_mut().find(|(name, _)| name == ":status") {
        let status = super::headers::int32(values);
        if status == 101 {
            throw_with_code(
                "HTTP status code 101 (Switching Protocols) is forbidden in HTTP/2",
                "ERR_HTTP2_STATUS_101",
                ErrorKind::Error,
            );
        }
        if !(100..200).contains(&status) {
            throw_with_code(
                &format!("Invalid informational status code: {status}"),
                "ERR_HTTP2_INVALID_INFO_STATUS",
                ErrorKind::RangeError,
            );
        }
        *values = vec![status.to_string()];
        sent.set(":status", super::headers::Value::Number(f64::from(status)));
    }
    super::headers::validate(&fields, &[":status"]);
    restart_timer(response);
    let sent = scope.root_nanbox(sent.into_object());
    let known = get_handle::<Http2StreamHandle>(handle).map_or(undefined, |s| s.sent_info_headers);
    if is_undefined(known) {
        let list = super::headers::array(&[sent]);
        if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
            stream.sent_info_headers = list;
        }
    } else {
        unsafe { perry_ffi::runtime_call(known, b"push", &[sent.get()]) };
    }
    if let Some((target, id)) = turnloop_target_of_stream(handle) {
        crate::server::turnloop_h2::stream::send_info(target, id, super::headers::block(&fields));
    }
}

/// `stream.close([code])`, and what the peer's reset does.
pub(super) fn close(handle: i64, code: u32) {
    let writing = state_of(handle).is_some_and(|state| state.writing);
    let Some(close) = transition(handle, |state| state.close(code)).flatten() else {
        return;
    };
    let exchange = exchange_of(handle);
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
        stream.rst_code = code as i32;
        stream.aborted |= close.aborts;
    }
    if let Some(exchange) = exchange {
        clear_timer(exchange.response);
    }
    if close.aborts {
        emit_aborted(handle);
        if let Some(exchange) = exchange {
            crate::server::response_end::abandon(exchange.response);
        }
        end_writable(handle, false);
        // Node ends the writable side first. When no write is under way that
        // completes a response, and the reset has nothing left to stop.
        let started = exchange.is_some_and(|e| headers_sent(handle, e.response));
        if let Some((conn, h2_id)) =
            turnloop_target_of_stream(handle).filter(|_| started && !writing)
        {
            crate::server::turnloop_h2::h2_finish_body(conn, h2_id, &[]);
        }
    }
    if close.resets && is_pending(handle) {
        transition(handle, |state| state.reset_due = true);
    } else if close.resets {
        let target = turnloop_target_of_stream(handle).filter(|_| code != 0);
        let unsent = target
            .is_some_and(|(conn, id)| crate::server::turnloop_h2::stream::has_unsent(conn, id));
        transition(handle, |state| state.cut = unsent);
        reset(handle, code);
    }
    tick(handle, Step::Later, None);
}

/// Send RST_STREAM, unless the transport let go of the stream already.
fn reset(handle: i64, code: u32) {
    if state_of(handle).is_some_and(|state| state.transport() != Transport::Live) {
        return;
    }
    if let Some((conn, h2_id)) = turnloop_target_of_stream(handle) {
        crate::server::turnloop_h2::destroy_stream(conn, h2_id, code);
    }
    let pending = is_pending(handle);
    transition(handle, |state| state.report(Transport::Done));
    // The tick that finishes a request that waits did nothing, and now the
    // request never opens.
    if pending && state_of(handle).is_some_and(|state| state.writable() == Writable::Ending) {
        tick(handle, Step::Finish, None);
    }
}

/// `stream.destroy([error])`, and the last step of every other end. `code` is
/// the session's, for a stream that has none; zero is not that of an error.
pub(super) fn destroy(handle: i64, error: Option<f64>, code: Option<u32>) {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = error.filter(|error| !is_nullish(*error));
    let mut error = error.map(|error| scope.root_nanbox(error));
    let of_error = match &error {
        Some(error) if is_abort_error(error.get()) => CANCEL,
        Some(_) => INTERNAL_ERROR,
        None => 0,
    };
    let Some(destroy) = transition(handle, StreamState::destroy).flatten() else {
        return;
    };
    let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) else {
        return;
    };
    if destroy.sets_code {
        stream.rst_code = code.filter(|code| *code != 0).unwrap_or(of_error) as i32;
    }
    stream.aborted |= destroy.aborts;
    let code = stream.rst_code as u32;
    let exchange = stream.exchange;
    if let Some(exchange) = exchange {
        clear_timer(exchange.response);
    }
    set_error(handle, error.as_ref().map(|error| error.get()));
    if let Some(im) = exchange.and_then(|e| get_handle_mut::<IncomingMessage>(e.request)) {
        im.destroyed = true;
    }
    if destroy.aborts {
        emit_aborted(handle);
    }
    if error.is_none() && code != 0 && code != CANCEL {
        let name = ERROR_NAMES.get(code as usize).map(|name| name.to_string());
        let name = name.unwrap_or_else(|| code.to_string());
        error = Some(scope.root_nanbox(stream_error(
            &format!("Stream closed with error code {name}"),
            "ERR_HTTP2_STREAM_ERROR",
        )));
        set_error(handle, error.as_ref().map(|error| error.get()));
    }
    if let Some(exchange) = exchange {
        crate::server::request::push_end(exchange.request);
    }
    if let Some(exchange) = exchange.filter(|_| destroy.fails) {
        crate::server::response_end::fail(exchange.response, error.as_ref().map(|e| e.get()));
    }
    reset(handle, code);
    tick(handle, Step::Close, error.map(|error| error.get()));
}

/// Whether `error` is what an `AbortSignal` destroys a stream with. Node knows
/// its own class, which a program can only imitate by these two fields.
fn is_abort_error(error: f64) -> bool {
    let error = JsValue::from_bits(error.to_bits());
    let is = |field: &str, text: &str| {
        let value = perry_ffi::object_field_by_name(error, field);
        value.to_owned_string().as_deref() == Some(text)
    };
    error.is_pointer() && is("code", "ABORT_ERR") && is("name", "AbortError")
}

/// `destroy([error])` of an HTTP/2 response is that of its stream. False for a
/// response without one.
pub(crate) fn destroy_response(response: i64, args: &[f64]) -> bool {
    let compat = response_state(response).is_some_and(|state| state.http2_compat);
    if !compat || of_compat(response).is_none_or(is_undefined) {
        return false;
    }
    let stream = response_state(response).map_or(0, |state| state.h2_stream);
    destroy(stream, args.first().copied(), None);
    if let Some(state) = response_state_mut(response) {
        state.destroyed = true;
    }
    true
}

/// The callback of an `end()` after the writable side of `stream` ended, which
/// an error of the stream drops.
pub(crate) fn late_end(response: i64, stream: i64, callback: i64) {
    if exchange_of(stream).is_some_and(|exchange| !is_undefined(exchange.error)) {
        return;
    }
    if state_of(stream).is_some_and(|state| state.life() >= Life::Destroyed) {
        return emit(handle_to_pointer_f64(response), &[callback], || []);
    }
    unsafe { js_queue_next_tick_args(callback, std::ptr::null(), 0) };
}

/// Keep the first error of the stream.
pub(crate) fn set_error(handle: i64, error: Option<f64>) {
    let stream = get_handle_mut::<Http2StreamHandle>(handle);
    let exchange = stream.and_then(|stream| stream.exchange.as_mut());
    if let (Some(exchange), Some(error)) = (exchange, error)
        && is_undefined(exchange.error)
    {
        exchange.error = error;
    }
}

/// The last step: the `'error'` the stream owes, the end of its pair and
/// `'close'`, which an uncaught error prevents.
fn emit_close(handle: i64, error: Option<f64>) {
    if transition(handle, StreamState::gone) != Some(true) {
        return;
    }
    let uncaught = error.is_some_and(|error| emit_error(handle, error));
    if let Some(exchange) = exchange_of(handle) {
        crate::server::response_end::run_held_close(exchange.response);
    }
    let writer = exchange_of(handle).map_or(0, |exchange| exchange.response);
    release_exchange(handle);
    if state_of(handle).is_some_and(|state| state.client) && writer != 0 {
        perry_ffi::drop_handle(writer);
    }
    if !uncaught {
        emit_own(handle, "close");
    }
    parked::park(handle);
}

pub(crate) fn emit_own(handle: i64, event: &str) {
    let listeners = get_handle::<Http2StreamHandle>(handle)
        .and_then(|stream| stream.listeners.get(event).cloned())
        .unwrap_or_default();
    emit(handle_to_pointer_f64(handle), &listeners, || []);
}

/// The compat request hears of it first.
fn emit_aborted(handle: i64) {
    if let Some(im) = own_request(handle).and_then(get_handle::<IncomingMessage>) {
        crate::server::request::abort(im.feeds);
    }
    emit_own(handle, "aborted");
}

/// Emit `'error'`, once, and return whether it was an uncaught exception:
/// nobody listens, or a listener threw.
fn emit_error(handle: i64, error: f64) -> bool {
    if transition(handle, StreamState::error) != Some(true) {
        return false;
    }
    let listeners = get_handle::<Http2StreamHandle>(handle)
        .and_then(|stream| stream.listeners.get("error").cloned())
        .unwrap_or_default();
    let uncaught = if listeners.is_empty() {
        let shared = exchange_of(handle).is_some_and(|exchange| exchange.shared);
        (!shared).then_some(error)
    } else {
        emit_catching(handle_to_pointer_f64(handle), &listeners, || [error])
    };
    if let Some(error) = uncaught {
        perry_ext_net::native_transport::uncaught(error);
    }
    uncaught.is_some()
}
