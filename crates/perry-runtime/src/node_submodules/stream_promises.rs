//! `node:stream/promises` (`pipeline`, `finished`) — concrete thunks plus the
//! AbortSignal / object-property plumbing they need (#1588).
//!
//! Extracted from `mod.rs` so the parent module stays under the file-size
//! gate. Pure code movement — no logic changes.

use super::consumers::{gc_type_for_ptr, raw_ptr_from_value};
use super::fs_promises::{promise_rejected, promise_undefined};
use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};
use crate::object::{ObjectHeader, js_object_get_field_by_name_f64};
use crate::string::js_string_from_bytes;
use crate::value::JSValue;

#[cfg(test)]
#[path = "stream_promises_gc_tests.rs"]
mod gc_tests;

#[inline]
pub(crate) fn undefined_value() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[inline]
pub(crate) fn value_from_ptr(ptr: *const u8) -> f64 {
    f64::from_bits(JSValue::pointer(ptr).bits())
}

pub(crate) fn object_ptr_from_value(value: f64) -> Option<*mut ObjectHeader> {
    unsafe { crate::object::native_call_method::object_ptr_from_value(value) }
}

fn array_ptr_from_value(value: f64) -> Option<*const crate::array::ArrayHeader> {
    let raw = raw_ptr_from_value(value);
    if raw < 0x10000 || crate::buffer::is_registered_buffer(raw) {
        return None;
    }
    unsafe {
        if gc_type_for_ptr(raw) != Some(crate::gc_array_type_pat!()) {
            return None;
        }
    }
    Some(raw as *const crate::array::ArrayHeader)
}

pub(crate) fn get_object_property(value: f64, name: &[u8]) -> Option<f64> {
    let obj = object_ptr_from_value(value)?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_const_ptr(obj);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = obj.with_const_ptr(|obj| js_object_get_field_by_name_f64(obj, key));
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        None
    } else {
        Some(value)
    }
}

pub(crate) fn options_signal(options: f64) -> Option<f64> {
    let jsval = JSValue::from_bits(options.to_bits());
    if jsval.is_undefined() || jsval.is_null() {
        return None;
    }
    get_object_property(options, b"signal")
}

pub(crate) fn signal_aborted(signal: f64) -> bool {
    get_object_property(signal, b"aborted").is_some_and(|v| crate::value::js_is_truthy(v) != 0)
}

pub(crate) fn abort_error_value() -> f64 {
    crate::event_target::abort::js_abort_error_value()
}

fn type_error_value_with_code(message: &str, code: &'static str) -> f64 {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, code);
    value_from_ptr(crate::error::js_typeerror_new(msg) as *const u8)
}

fn missing_streams_error_value() -> f64 {
    type_error_value_with_code(
        "The \"streams\" argument must be specified",
        "ERR_MISSING_ARGS",
    )
}

fn invalid_finished_stream_error_value(stream: f64) -> f64 {
    let message = format!(
        "The \"stream\" argument must be an instance of ReadableStream, WritableStream, or Stream. Received {}",
        crate::fs::validate::describe_received(stream)
    );
    type_error_value_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn invalid_pipeline_body_error_value(body: f64) -> f64 {
    let message = format!(
        "The \"body\" argument must be of type function or an instance of Blob, ReadableStream, WritableStream, Stream, Iterable, AsyncIterable, or Promise or {{ readable, writable }} pair. Received {}",
        crate::fs::validate::describe_received(body)
    );
    type_error_value_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// The error used to reject a pending `timers/promises` or `stream/promises`
/// operation when its `AbortSignal` fires.
///
/// #3870-adjacent (abort-error-shape): Node ALWAYS rejects these with a fresh
/// `AbortError` (`name: "AbortError"`, `message: "The operation was aborted"`,
/// `code: "ABORT_ERR"`) and ignores `signal.reason` entirely — even a custom
/// reason passed to `controller.abort(reason)` or the `TimeoutError` from
/// `AbortSignal.timeout()`. Returning `signal.reason` would give, for a default
/// `controller.abort()`, a DOMException whose `.code` is the numeric `20`, not Node's
/// string `"ABORT_ERR"`.
pub(crate) fn signal_reason(_signal: f64) -> f64 {
    abort_error_value()
}

extern "C" fn stream_promises_abort_listener(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let promise_value = js_closure_get_capture_f64(closure, 0);
    let signal = js_closure_get_capture_f64(closure, 1);
    // The birth of the error can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise_value);
    let reason = signal_reason(signal);
    let promise = crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64());
    crate::promise::js_promise_reject(promise as *mut crate::promise::Promise, reason);
    undefined_value()
}

fn promise_value_from_ptr(promise: *mut crate::promise::Promise) -> f64 {
    value_from_ptr(promise as *const u8)
}

pub(crate) fn register_abort_listener(signal: f64, promise: *mut crate::promise::Promise) {
    let Some(signal_obj) = object_ptr_from_value(signal) else {
        return;
    };
    let closure = js_closure_alloc(crate::fn_info!(stream_promises_abort_listener, 0), 2);
    js_closure_set_capture_f64(closure, 0, promise_value_from_ptr(promise));
    js_closure_set_capture_f64(closure, 1, signal);
    let event = b"abort";
    let event_str = js_string_from_bytes(event.as_ptr(), event.len() as u32);
    let event_value = f64::from_bits(JSValue::string_ptr(event_str).bits());
    let listener_value = value_from_ptr(closure as *const u8);
    crate::event_target_hook_slots::js_abort_signal_add_listener(
        signal_obj,
        event_value,
        listener_value,
    );
}

fn pending_abortable_promise(signal: f64) -> f64 {
    let promise = crate::promise::js_promise_new();
    register_abort_listener(signal, promise);
    promise_value_from_ptr(promise)
}

/// Look up `destination[method]` and call it with `args()`.
///
/// `args` runs after the method lookup (which can run a getter and collect)
/// and before the call, while `func` is held raw. It must therefore neither
/// allocate nor run user code: read rooted handles and build the array only.
fn invoke_destination_method<const N: usize>(
    destination: &crate::gc::RuntimeHandle<'_>,
    method: &[u8],
    args: impl FnOnce() -> [f64; N],
) -> f64 {
    let Some(func) = get_object_property(destination.get_nanbox_f64(), method) else {
        return undefined_value();
    };
    // A method getter can collect too. Materialize arguments only after it
    // returns, from handles that the collector can rewrite.
    let args = args();
    unsafe {
        crate::closure::native_call_value_this(
            func,
            crate::closure::JsThis::from_f64(destination.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        )
    }
}

/// Write every element of the GC array `chunks` to `destination`, then end it.
/// Each `write` runs user code that can collect, so both stay in handles and
/// each chunk is read from the rooted array just before its call.
fn write_chunks_to_destination(
    destination: &crate::gc::RuntimeHandle<'_>,
    chunks: &crate::gc::RuntimeHandle<'_>,
) {
    let undef = undefined_value();
    let len = chunks.with_const_ptr(crate::array::js_array_length);
    for i in 0..len {
        let _ = invoke_destination_method(destination, b"write", || {
            let chunk = chunks.with_const_ptr(|array| crate::array::js_array_get_f64(array, i));
            [chunk, undef]
        });
    }
    let _ = invoke_destination_method(destination, b"end", || [undef]);
}

fn is_missing_pipeline_arg(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

fn is_invalid_pipeline_body(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    jsval.is_undefined()
        || jsval.is_null()
        || jsval.is_bool()
        || jsval.is_number()
        || jsval.is_bigint()
        || unsafe { crate::symbol::js_is_symbol(value) != 0 }
}

fn validate_stream_promises_pipeline_args(
    source: f64,
    destination: f64,
    rest: &[f64],
) -> Result<(), f64> {
    if is_missing_pipeline_arg(source) || is_missing_pipeline_arg(destination) {
        return Err(missing_streams_error_value());
    }
    for body in std::iter::once(source)
        .chain(std::iter::once(destination))
        .chain(rest.iter().copied())
    {
        if is_invalid_pipeline_body(body) {
            return Err(invalid_pipeline_body_error_value(body));
        }
    }
    Ok(())
}

fn direct_stream_promises_pipeline(source: f64, destination: f64, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let destination = scope.root_nanbox_f64(destination);
    let options = scope.root_nanbox_f64(options);
    if let Err(err) = validate_stream_promises_pipeline_args(
        source.get_nanbox_f64(),
        destination.get_nanbox_f64(),
        &[],
    ) {
        return promise_rejected(err);
    }
    let signal = options_signal(options.get_nanbox_f64()).map(|value| scope.root_nanbox_f64(value));
    if let Some(signal) = &signal
        && signal_aborted(signal.get_nanbox_f64())
    {
        return promise_rejected(signal_reason(signal.get_nanbox_f64()));
    }

    match crate::node_stream::js_node_stream_readable_chunks_result(&scope, &source) {
        Err(err) => promise_rejected(err),
        Ok(Some(chunks)) => {
            write_chunks_to_destination(&destination, &chunks);
            if let Some(signal) = &signal
                && signal_aborted(signal.get_nanbox_f64())
            {
                return promise_rejected(signal_reason(signal.get_nanbox_f64()));
            }
            promise_undefined()
        }
        Ok(None) => {
            if let Some(signal) = &signal {
                pending_abortable_promise(signal.get_nanbox_f64())
            } else if let Some(err) =
                crate::node_stream::js_node_stream_hidden_error_after_read(source.get_nanbox_f64())
            {
                promise_rejected(err)
            } else {
                promise_undefined()
            }
        }
    }
}

fn validate_pipeline_promise_args(source: f64, destination: f64) -> Option<f64> {
    validate_stream_promises_pipeline_args(source, destination, &[])
        .err()
        .map(promise_rejected)
}

extern "C" fn stream_promises_pipeline_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
    value: f64,
) -> f64 {
    if closure.is_null() {
        return undefined_value();
    }
    let promise_value = js_closure_get_capture_f64(closure, 0);
    let promise =
        crate::value::js_nanbox_get_pointer(promise_value) as *mut crate::promise::Promise;
    let err_value = JSValue::from_bits(err.to_bits());
    if err_value.is_undefined() || err_value.is_null() {
        crate::promise::js_promise_resolve(promise, value);
    } else {
        crate::promise::js_promise_reject(promise, err);
    }
    undefined_value()
}

fn catch_stream_promises_throw(call: impl FnOnce()) -> Result<(), f64> {
    crate::exception::catch_js_throw(call)
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_streamP_pipeline(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    source: f64,
    destination: f64,
    options_or_rest: f64,
) -> f64 {
    if let Some(rejection) = validate_pipeline_promise_args(source, destination) {
        return rejection;
    }

    let Some(rest) = array_ptr_from_value(options_or_rest) else {
        // An `fs.WriteStream` opens its file after this call returns, so its
        // open error (`flags: "wx"` on an existing file) arrives later as an
        // `error` event: only the classic pipeline waits for it.
        if crate::fs_hook_slots::is_fs_stream_instance_value(destination, "WriteStream")
            && !is_pipeline_options(options_or_rest)
        {
            let scope = crate::gc::RuntimeHandleScope::new();
            let source = scope.root_nanbox_f64(source);
            let destination = scope.root_nanbox_f64(destination);
            let rest = crate::array::js_array_alloc(0);
            return stream_list_pipeline(
                source.get_nanbox_f64(),
                destination.get_nanbox_f64(),
                rest,
                None,
            );
        }
        return direct_stream_promises_pipeline(source, destination, options_or_rest);
    };
    // Node's `pipeline(...streams, options)`: a trailing plain object that is
    // no stream, iterable or function is the options bag (`{ signal, end }`),
    // not a third stream.
    let len = crate::array::js_array_length(rest);
    if len >= 1 {
        let last = crate::array::js_array_get_f64(rest, len - 1);
        if is_pipeline_options(last) {
            let scope = crate::gc::RuntimeHandleScope::new();
            let source = scope.root_nanbox_f64(source);
            let destination = scope.root_nanbox_f64(destination);
            let rest_value = scope.root_nanbox_f64(options_or_rest);
            let options = scope.root_nanbox_f64(last);
            let streams = scope.root_raw_mut_ptr(crate::array::js_array_alloc(len - 1));
            for i in 0..len - 1 {
                let array = crate::value::js_nanbox_get_pointer(rest_value.get_nanbox_f64())
                    as *const crate::array::ArrayHeader;
                let stage = crate::array::js_array_get_f64(array, i);
                streams.set_raw_mut_ptr(
                    streams.with_mut_ptr(|list| crate::array::js_array_push_f64(list, stage)),
                );
            }
            return stream_list_pipeline(
                source.get_nanbox_f64(),
                destination.get_nanbox_f64(),
                streams.with_mut_ptr(|list| list as *const crate::array::ArrayHeader),
                Some(options.get_nanbox_f64()),
            );
        }
    }
    stream_list_pipeline(source, destination, rest, None)
}

/// A plain options object (`{ signal, end }`) rather than a pipeline stage: an
/// object without the stream / web-stream / iterator surface and not callable.
fn is_pipeline_options(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    if object_ptr_from_value(value).is_none() || array_ptr_from_value(value).is_some() {
        return false;
    }
    if crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(value) as usize) {
        return false;
    }
    let _ = jsval;
    let callable = |name: &[u8]| {
        get_object_property(value, name).is_some_and(|v| {
            JSValue::from_bits(v.to_bits()).is_pointer()
                && crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(v) as usize)
        })
    };
    !(callable(b"pipe")
        || callable(b"on")
        || callable(b"write")
        || callable(b"next")
        || callable(b"getReader")
        || callable(b"getWriter")
        || callable(b"then"))
}

/// `pipeline(source, destination, [...more])`: hand every stream and a
/// settling callback to the classic `stream.pipeline`. Creating the promise
/// runs `promiseHooks` init hooks, and every allocation below can collect, so
/// the inputs stay in handles and `args` is built element by element from the
/// rooted `rest` array; no value is held raw across an allocation.
fn stream_list_pipeline(
    source: f64,
    destination: f64,
    rest: *const crate::array::ArrayHeader,
    options: Option<f64>,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = options.map(|options| scope.root_nanbox_f64(options));
    let source = scope.root_nanbox_f64(source);
    let destination = scope.root_nanbox_f64(destination);
    let rest = scope.root_raw_const_ptr(rest);
    let rest_len = || {
        rest.with_const_ptr(|array: *const crate::array::ArrayHeader| {
            crate::array::js_array_length(array)
        })
    };
    let rest_at = |i: u32| {
        rest.with_const_ptr(|array: *const crate::array::ArrayHeader| {
            crate::array::js_array_get_f64(array, i)
        })
    };
    for i in 0..rest_len() {
        let body = rest_at(i);
        if is_invalid_pipeline_body(body) {
            return promise_rejected(invalid_pipeline_body_error_value(body));
        }
    }

    let promise = scope.root_raw_mut_ptr(crate::promise::js_promise_new());
    let callback = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(stream_promises_pipeline_callback, 2; with_declared(2)),
        1,
    ));
    callback.with_mut_ptr(|callback| {
        promise.with_mut_ptr(|promise| {
            js_closure_set_capture_f64(callback, 0, promise_value_from_ptr(promise))
        })
    });

    let args = scope.root_raw_mut_ptr(crate::array::js_array_alloc(4));
    // `js_array_push_f64` roots its receiver and the value before it can grow.
    let push = |value: f64| {
        args.set_raw_mut_ptr(args.with_mut_ptr(|array: *mut crate::array::ArrayHeader| {
            crate::array::js_array_push_f64(array, value)
        }));
    };
    push(source.get_nanbox_f64());
    push(destination.get_nanbox_f64());
    let mut i = 0;
    while i < rest_len() {
        push(rest_at(i));
        i += 1;
    }
    push(callback.with_const_ptr(value_from_ptr));

    // `pipeline_with_options` copies its arguments out of `args` on entry.
    if let Err(err) = catch_stream_promises_throw(|| {
        let options = options.as_ref().map(|options| options.get_nanbox_f64());
        args.with_const_ptr(|args| crate::node_stream::pipeline_with_options(args, options));
    }) {
        promise.with_mut_ptr(|promise| crate::promise::js_promise_reject(promise, err));
    }

    promise.with_mut_ptr(promise_value_from_ptr)
}

extern "C" fn stream_promises_finished_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    stream_promises_pipeline_callback(
        closure,
        crate::closure::JsThis::UNDEFINED,
        err,
        undefined_value(),
    )
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_streamP_finished(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    stream: f64,
    options: f64,
) -> f64 {
    use crate::node_stream::eos;
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let options = scope.root_nanbox_f64(options);
    if !eos::is_node_stream(stream.get_nanbox_f64()) {
        return promise_rejected(invalid_finished_stream_error_value(stream.get_nanbox_f64()));
    }
    let sides = eos::EosOptions::of(options.get_nanbox_f64(), true);
    let promise = scope.root_raw_mut_ptr(crate::promise::js_promise_new());
    let callback = js_closure_alloc(
        crate::fn_info!(stream_promises_finished_callback, 1; with_declared(1)),
        1,
    );
    js_closure_set_capture_f64(callback, 0, promise.with_mut_ptr(promise_value_from_ptr));
    let callback = scope.root_nanbox_f64(value_from_ptr(callback as *const u8));
    let signal = options_signal(options.get_nanbox_f64());
    let signal = scope.root_nanbox_f64(signal.unwrap_or(undefined_value()));
    // `on` can be a function of the program.
    if let Err(err) = catch_stream_promises_throw(|| {
        eos::eos(&stream, &sides, Some(signal.get_nanbox_f64()), &callback);
    }) {
        promise.with_mut_ptr(|promise| crate::promise::js_promise_reject(promise, err));
    }
    promise.with_mut_ptr(promise_value_from_ptr)
}
