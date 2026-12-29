//! `ReadableStream.from(iterable)`, the Blob and Response body bridges, and the `renderToReadableStream` backend.

use super::{
    ClosureHeader, JSValue, JsFunctionInfo, JsThis, ReadableState, RsRef, TAG_NULL, TAG_UNDEFINED,
    alloc_readable, alloc_readable_from_bytes, box_promise, capture_stream, captured_stream,
    controller::error_if_open, controller_stream_id, controller_value, ensure_gc_registered,
    invoke_start, js_closure_alloc, js_closure_get_capture_ptr, js_closure_set_capture_ptr,
    js_native_call_value, js_promise_rejected, js_promise_then,
    js_readable_stream_controller_close, js_readable_stream_controller_enqueue,
    make_type_error_with_code, pull, rs_rec, state, stream_value, throw_type_error_with_code,
};

// Refs #915 (effect smoke fallback path): the `crate::fetch::*` helpers
// referenced below only exist behind the `web-fetch` feature, so the
// streams-only auto-optimize build (`bundled-streams` alone, no
// `web-fetch`) failed to compile. Gate the two blob/response constructors
// on `web-fetch` and provide no-op stubs when it's off — anything that
// actually needs a Blob/Response went through `web-fetch` anyway. (#5174:
// these track `fetch.rs`, which moved from `http-client` to `web-fetch`.)
#[cfg(feature = "web-fetch")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_from_blob(blob_id: f64) -> f64 {
    let bytes = crate::fetch::blob_bytes_clone(blob_id as usize).unwrap_or_default();
    alloc_readable_from_bytes(bytes).value()
}

#[cfg(not(feature = "web-fetch"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_from_blob(_blob_id: f64) -> f64 {
    alloc_readable_from_bytes(Vec::new()).value()
}

#[cfg(feature = "web-fetch")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_from_response(resp_id: f64) -> f64 {
    crate::fetch::response_body_stream(resp_id as usize)
}

#[cfg(not(feature = "web-fetch"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_from_response(_resp_id: f64) -> f64 {
    alloc_readable_from_bytes(Vec::new()).value()
}

fn is_object(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_pointer()
}

/// `value[Symbol.asyncIterator]`; undefined when there is none.
unsafe fn async_iterator_method(value: f64) -> f64 {
    let sym = perry_runtime::symbol::well_known_symbol("asyncIterator");
    if sym.is_null() || !is_object(value) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let sym_value = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
    perry_runtime::symbol::js_object_get_symbol_property(value, sym_value)
}

/// Whether `value` has a callable `Symbol.asyncIterator` (without calling it).
pub(crate) unsafe fn has_async_iterator(value: f64) -> bool {
    let method = async_iterator_method(value);
    is_object(method)
        && perry_runtime::closure::is_closure_ptr(perry_runtime::value::js_nanbox_get_pointer(
            method,
        ) as usize)
}

unsafe fn property(object: f64, name: &str) -> f64 {
    perry_runtime::value::js_get_property(object, name.as_ptr() as i64, name.len() as i64)
}

/// A closure over the traced values `captures`.
pub(super) fn capturing(
    info: *const JsFunctionInfo,
    captures: &[perry_runtime::gc::RuntimeHandle<'_>],
) -> *mut ClosureHeader {
    let closure = js_closure_alloc(info, captures.len() as u32);
    for (i, value) in (0..).zip(captures) {
        js_closure_set_capture_ptr(closure, i, value.get_nanbox_u64() as i64);
    }
    closure
}

pub(super) fn captured(closure: *const ClosureHeader, index: u32) -> f64 {
    f64::from_bits(js_closure_get_capture_ptr(closure, index) as u64)
}

/// `ReadableStream.from(iterable)` (ReadableStreamFromIterable): each pull
/// asks the iterator for one item and waits for it, and a cancel calls its
/// `return()`. `next` is looked up once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_from_iterable(value: f64) -> f64 {
    ensure_gc_registered();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let method = async_iterator_method(value.get_nanbox_f64());
    let iterator = if matches!(method.to_bits(), TAG_UNDEFINED | TAG_NULL) {
        perry_runtime::symbol::js_get_iterator(value.get_nanbox_f64())
    } else {
        js_native_call_value(method, value.get_nanbox_f64(), std::ptr::null(), 0)
    };
    if !is_object(iterator) {
        throw_type_error_with_code(
            "Invalid state: The iterator method must return an object",
            "ERR_INVALID_STATE",
        );
    }
    let iterator = scope.root_nanbox_f64(iterator);
    let next = scope.root_nanbox_f64(property(iterator.get_nanbox_f64(), "next"));
    let pull = scope.root_raw_mut_ptr(capturing(
        perry_runtime::fn_info!(from_iterable_pull, 1; with_declared(1)),
        &[iterator.dup(), next],
    ));
    let cancel = capturing(
        perry_runtime::fn_info!(from_iterable_cancel, 1; with_declared(1)),
        &[iterator],
    );
    let pull = pull.get_raw_mut_ptr::<ClosureHeader>() as i64;
    stream_value(invoke_start(alloc_readable(0, pull, cancel as i64, 0.0)))
}

/// Run one of the reactions, which capture `stream`, once `value` settles.
unsafe fn await_value(
    value: f64,
    stream: &state::Held<'_>,
    fulfilled: *const JsFunctionInfo,
) -> Result<(), f64> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope
        .root_raw_mut_ptr(perry_runtime::promise::async_step::js_promise_resolved_catching(value)?);
    let reaction = |info| {
        let closure = js_closure_alloc(info, 1);
        capture_stream(closure, 0, stream.id());
        closure
    };
    let fulfilled = scope.root_raw_mut_ptr(reaction(fulfilled));
    let rejected = reaction(perry_runtime::fn_info!(from_iterable_failed, 1; with_declared(1)));
    js_promise_then(
        promise.get_raw_mut_ptr(),
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
    Ok(())
}

extern "C" fn from_iterable_pull(
    closure: *const ClosureHeader,
    _this: JsThis,
    controller: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream = state::Held::new(&scope, controller_stream_id(controller));
    let [iterator, next] = [0, 1].map(|i| captured(closure, i));
    let result = js_native_call_value(next, iterator, std::ptr::null(), 0);
    let info = perry_runtime::fn_info!(from_iterable_result, 1; with_declared(1));
    match unsafe { await_value(result, &stream, info) } {
        Ok(()) => f64::from_bits(pull::PULL_PARKED),
        Err(error) => box_promise(js_promise_rejected(error)),
    }
}

/// `next()` settled: close, or enqueue its value, which is awaited when it is
/// an object.
extern "C" fn from_iterable_result(
    closure: *const ClosureHeader,
    _this: JsThis,
    result: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream = state::Held::new(&scope, captured_stream(closure, 0));
    let result = scope.root_nanbox_f64(result);
    let step = perry_runtime::exception::catch_js_throw(|| unsafe {
        if !is_object(result.get_nanbox_f64()) {
            throw_type_error_with_code(
                "Invalid state: The promise returned by the iterator.next() method must fulfill with an object",
                "ERR_INVALID_STATE",
            );
        }
        if perry_runtime::value::js_is_truthy(property(result.get_nanbox_f64(), "done")) != 0 {
            js_readable_stream_controller_close(controller_value(stream.id()));
            return Ok(());
        }
        let value = property(result.get_nanbox_f64(), "value");
        if is_object(value) {
            let info = perry_runtime::fn_info!(from_iterable_value, 1; with_declared(1));
            return await_value(value, &stream, info);
        }
        enqueue(&stream, value);
        Ok(())
    });
    if let Err(error) | Ok(Err(error)) = step {
        unsafe { error_if_open(stream.id(), error) };
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Enqueue the item of a pull, which ends. A stream cancelled since takes none.
unsafe fn enqueue(stream: &state::Held<'_>, value: f64) {
    if rs_rec(RsRef(stream.id())).is_some_and(|s| s.state == ReadableState::Readable) {
        js_readable_stream_controller_enqueue(controller_value(stream.id()), value);
        pull::pull_settled(stream.id());
    }
}

extern "C" fn from_iterable_value(closure: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream = state::Held::new(&scope, captured_stream(closure, 0));
    unsafe { enqueue(&stream, value) };
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn from_iterable_failed(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    unsafe { error_if_open(captured_stream(closure, 0), error) };
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn from_iterable_cancel(
    closure: *const ClosureHeader,
    _this: JsThis,
    reason: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let iterator = scope.root_nanbox_f64(captured(closure, 0));
    unsafe {
        let method = property(iterator.get_nanbox_f64(), "return");
        if method.to_bits() == TAG_UNDEFINED {
            return method;
        }
        let arguments = [reason.get_nanbox_f64()];
        let result = js_native_call_value(method, iterator.get_nanbox_f64(), arguments.as_ptr(), 1);
        let result = perry_runtime::promise::async_step::js_promise_resolved_catching(result)
            .unwrap_or_else(|error| js_promise_rejected(error));
        let result = scope.root_raw_mut_ptr(result);
        let check = js_closure_alloc(
            perry_runtime::fn_info!(from_iterable_returned, 1; with_declared(1)),
            0,
        );
        box_promise(js_promise_then(
            result.get_raw_mut_ptr(),
            check,
            std::ptr::null(),
        ))
    }
}

extern "C" fn from_iterable_returned(
    _closure: *const ClosureHeader,
    _this: JsThis,
    result: f64,
) -> f64 {
    if !is_object(result) {
        let error = unsafe {
            make_type_error_with_code(
                "Invalid state: The promise returned by the iterator.return() method must fulfill with an object",
                "ERR_INVALID_STATE",
            )
        };
        return box_promise(js_promise_rejected(f64::from_bits(error)));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// #1671: `renderToReadableStream` stream backend. Builds a closed
/// single-chunk readable stream carrying the already-rendered HTML string, so
/// hono's `renderToReadableStream(<App/>)` returns a real Web stream that
/// `getReader()` / `for await` can drain. Registered into the runtime via
/// `js_register_jsx_render_stream` from `js_stdlib_init_dispatch` when
/// `bundled-streams` is linked; absent that, the runtime thunk returns the
/// rendered HTML node directly (degraded but usable).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_jsx_render_stream_from_value(html_value: f64) -> f64 {
    ensure_gc_registered();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let html = scope.root_nanbox_f64(html_value);
    let stream = RsRef(alloc_readable(0, 0, 0, 1.0));
    if let Some(s) = rs_rec(stream).as_deref_mut() {
        s.started = true;
        s.push_chunk(html.get_nanbox_u64(), 1.0);
        s.state = ReadableState::Closed;
    }
    stream.value()
}
