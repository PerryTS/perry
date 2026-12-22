//! `ReadableStreamDefaultReader`: `read()`, `releaseLock()`, `closed`, `cancel()`, and the async iterator over a readable stream.

use super::{
    box_promise, build_iter_result, close_pending, js_array_alloc, js_array_push, js_closure_alloc,
    js_closure_get_capture_ptr, js_closure_set_capture_ptr, js_nanbox_get_pointer, js_object_alloc,
    js_object_set_field, js_object_set_keys, js_promise_new, js_promise_reason, js_promise_reject,
    js_promise_resolve, js_promise_state, js_promise_then, js_promise_value,
    js_readable_stream_cancel_inner, js_readable_stream_get_reader, js_stream_unwrap_handle,
    js_string_from_bytes, js_value_is_promise, maybe_pull, provider_js_ffi_root_get_nanbox,
    provider_js_ffi_root_push_nanbox, provider_js_ffi_root_scope_enter,
    provider_js_ffi_root_scope_exit, reader_rec, reject_type_error, rejected_type_error, rs_rec,
    state, stream_id, stream_value, transform, ArrayHeader, ClosureHeader, JSValue, JsFunctionInfo,
    ObjectHeader, Promise, ReadableState, ReaderRef, RsRef, POINTER_MASK, TAG_UNDEFINED,
};

pub(super) extern "C" fn readable_from_chunk_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    value: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let promise = perry_runtime::closure::closure_capture_ref(closure, 0) as *mut Promise;
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise = scope.root_raw_mut_ptr(promise);
        let result = build_iter_result(value.to_bits(), false);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) extern "C" fn readable_from_chunk_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let promise = perry_runtime::closure::closure_capture_ref(closure, 0) as *mut Promise;
    js_promise_reject(promise, reason);
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) unsafe fn resolve_reader_read_value(promise: *mut Promise, value_bits: u64) {
    if std::env::var("PERRY_JSON_PATH").as_deref() == Ok("1") {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 40 {
            eprintln!("[STREAM] read RESOLVED value_bits={value_bits:#018x}");
        }
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(promise);
    let value_root = scope.root_nanbox_u64(value_bits);
    let value = f64::from_bits(value_root.get_nanbox_u64());
    if js_value_is_promise(value) == 0 {
        let result = build_iter_result(value_bits, false);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        return;
    }

    let inner = js_nanbox_get_pointer(value) as *mut Promise;
    if inner.is_null() {
        let result = build_iter_result(value_bits, false);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        return;
    }

    let inner = scope.root_raw_mut_ptr(inner);
    match js_promise_state(inner.get_raw_mut_ptr()) {
        1 => {
            let value = js_promise_value(inner.get_raw_mut_ptr());
            let result = build_iter_result(value.to_bits(), false);
            js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        }
        2 => {
            js_promise_reject(
                promise.get_raw_mut_ptr(),
                js_promise_reason(inner.get_raw_mut_ptr()),
            );
        }
        _ => {
            let fulfill =
                js_closure_alloc(perry_runtime::fn_info!(readable_from_chunk_fulfilled, 1), 1);
            let fulfill = scope.root_raw_mut_ptr(fulfill);
            let reject =
                js_closure_alloc(perry_runtime::fn_info!(readable_from_chunk_rejected, 1), 1);
            let reject = scope.root_raw_mut_ptr(reject);
            perry_runtime::closure::closure_set_capture_ref(
                fulfill.get_raw_mut_ptr(),
                0,
                promise.get_raw_mut_ptr::<Promise>() as i64,
            );
            perry_runtime::closure::closure_set_capture_ref(
                reject.get_raw_mut_ptr(),
                0,
                promise.get_raw_mut_ptr::<Promise>() as i64,
            );
            let _ = js_promise_then(
                inner.get_raw_mut_ptr(),
                fulfill.get_raw_mut_ptr(),
                reject.get_raw_mut_ptr(),
            );
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_reader_read(reader_handle: f64) -> *mut Promise {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(js_promise_new());
    let reader_handle = js_stream_unwrap_handle(reader_handle);
    let reader_id = stream_id(reader_handle);
    if std::env::var("PERRY_JSON_PATH").as_deref() == Ok("1") {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 40 {
            eprintln!("[STREAM] reader_read reader_id={reader_id:#x}");
        }
    }
    let stream_id = match reader_rec(ReaderRef(reader_id)).as_deref() {
        Some(r) if r.locked => r.stream_handle,
        Some(_) => {
            reject_type_error(
                promise.get_raw_mut_ptr(),
                "Reader is no longer locked to a stream",
            );
            return promise.get_raw_mut_ptr();
        }
        None => {
            reject_type_error(promise.get_raw_mut_ptr(), "Invalid reader");
            return promise.get_raw_mut_ptr();
        }
    };
    let mut closed_rejection: Option<(usize, u64)> = None;
    let mut closed_resolution: Option<usize> = None;
    let outcome: Option<(u64, bool, bool)> = {
        match rs_rec(RsRef(stream_id)).as_deref_mut() {
            Some(s) => {
                s.disturbed = true;
                if let Some(c) = s.pop_chunk() {
                    if s.chunks_empty() {
                        if let Some(error) = s.take_pending_error_after_chunks() {
                            s.state = ReadableState::Errored;
                            s.set_error_value(error);
                            s.clear_algorithms();
                            if let Some(reader_id) = s.reader_handle() {
                                closed_rejection = Some((reader_id, error));
                            }
                        } else if s.state == ReadableState::Closed {
                            if let Some(reader_id) = s.reader_handle() {
                                closed_resolution = Some(reader_id);
                            }
                        }
                    }
                    Some((c, false, false))
                } else if s.state == ReadableState::Closed {
                    Some((TAG_UNDEFINED, true, false))
                } else if s.state == ReadableState::Errored {
                    Some((s.error_value(), false, true))
                } else {
                    s.push_read_request(promise.get_raw_mut_ptr());
                    None
                }
            }
            None => Some((TAG_UNDEFINED, true, false)),
        }
    };
    let value_root = scope.root_nanbox_u64(outcome.map(|v| v.0).unwrap_or(TAG_UNDEFINED));
    // Consumer progress: if this readable is a transform's output and its
    // queue just drained (pop emptied it, or the read parked on an empty
    // queue), release write promises parked on backpressure.
    transform::transform_release_writes(stream_id);
    if let Some((reader_id, reason)) = closed_rejection {
        let p = reader_rec(ReaderRef(reader_id))
            .as_deref()
            .map(|r| r.closed_promise);
        if let Some(p) = p {
            js_promise_reject(p, f64::from_bits(reason));
        }
    }
    if let Some(reader_id) = closed_resolution {
        let p = reader_rec(ReaderRef(reader_id))
            .as_deref()
            .map(|r| r.closed_promise);
        if let Some(p) = p {
            js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
        }
        close_pending(stream_id);
    }
    match outcome {
        Some((_, _, true)) => {
            let value = value_root.get_nanbox_u64();
            js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(value));
        }
        Some((_, done, false)) => {
            let value = value_root.get_nanbox_u64();
            if done {
                let result = build_iter_result(value, true);
                js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
            } else {
                resolve_reader_read_value(promise.get_raw_mut_ptr(), value);
            }
        }
        None => {}
    }
    maybe_pull(stream_id);
    promise.get_raw_mut_ptr()
}

pub(super) fn resolved_done_promise() -> f64 {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise = scope.root_raw_mut_ptr(js_promise_new());
        let result = build_iter_result(TAG_UNDEFINED, true);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        box_promise(promise.get_raw_mut_ptr())
    }
}

pub(super) fn closure_capture_value(info: *const JsFunctionInfo, value: f64) -> *mut ClosureHeader {
    // The closure allocation can collect: root the captured value across it.
    let base = provider_call!(provider_js_ffi_root_scope_enter());
    let slot = provider_call!(provider_js_ffi_root_push_nanbox(value.to_bits()));
    let closure = js_closure_alloc(info, 1);
    let value = provider_call!(provider_js_ffi_root_get_nanbox(slot));
    provider_call!(provider_js_ffi_root_scope_exit(base));
    js_closure_set_capture_ptr(closure, 0, value as i64);
    closure
}

pub(super) fn closure_capture_value_get(closure: *const ClosureHeader) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let bits = js_closure_get_capture_ptr(closure, 0) as u64;
    f64::from_bits(bits)
}

pub(super) extern "C" fn readable_stream_iterator_next(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let reader = closure_capture_value_get(closure);
    if reader.to_bits() == TAG_UNDEFINED {
        return resolved_done_promise();
    }
    unsafe { box_promise(js_reader_read(reader)) }
}

pub(super) extern "C" fn readable_stream_iterator_return(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let reader = closure_capture_value_get(closure);
    if reader.to_bits() != TAG_UNDEFINED {
        unsafe {
            let _ = js_reader_release_lock(reader);
        }
    }
    resolved_done_promise()
}

pub(super) extern "C" fn readable_stream_iterator_self(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    closure_capture_value_get(closure)
}

pub(super) unsafe fn build_readable_stream_iterator(stream_handle: f64) -> f64 {
    let reader = js_readable_stream_get_reader(stream_handle);
    // Every allocation and store below can collect: the iterator object, its
    // key list and the key strings live in root slots and are re-read from
    // them after each such call.
    let base = provider_call!(provider_js_ffi_root_scope_enter());
    let root = |bits: u64| provider_call!(provider_js_ffi_root_push_nanbox(bits));
    let read = |slot: usize| provider_call!(provider_js_ffi_root_get_nanbox(slot));
    let ptr = |slot: usize| (read(slot) & POINTER_MASK) as usize;
    let obj = js_object_alloc(0, 2);
    let obj_slot = root(JSValue::object_ptr(obj as *mut u8).bits());
    let keys = js_array_alloc(2);
    let keys_slot = root(JSValue::pointer(keys as *const u8).bits());
    let next = js_string_from_bytes(b"next".as_ptr(), 4);
    let next_slot = root(JSValue::string_ptr(next).bits());
    let ret = js_string_from_bytes(b"return".as_ptr(), 6);
    let return_slot = root(JSValue::string_ptr(ret).bits());
    for key_slot in [next_slot, return_slot] {
        js_array_push(
            ptr(keys_slot) as *mut ArrayHeader,
            JSValue::from_bits(read(key_slot)),
        );
    }
    for (index, info) in [
        perry_runtime::fn_info!(readable_stream_iterator_next, 0; with_declared(0)),
        perry_runtime::fn_info!(readable_stream_iterator_return, 0; with_declared(0)),
    ]
    .into_iter()
    .enumerate()
    {
        let closure = closure_capture_value(info, reader);
        js_object_set_field(
            ptr(obj_slot) as *mut ObjectHeader,
            index as u32,
            JSValue::pointer(closure as *const u8),
        );
    }
    js_object_set_keys(
        ptr(obj_slot) as *mut ObjectHeader,
        ptr(keys_slot) as *mut ArrayHeader,
    );

    let async_iterator = perry_runtime::symbol::well_known_symbol("asyncIterator");
    if !async_iterator.is_null() {
        let symbol_slot = root(JSValue::pointer(async_iterator as *const u8).bits());
        let self_closure = closure_capture_value(
            perry_runtime::fn_info!(readable_stream_iterator_self, 0; with_declared(0)),
            f64::from_bits(read(obj_slot)),
        );
        let closure_value = f64::from_bits(JSValue::pointer(self_closure as *const u8).bits());
        perry_runtime::symbol::js_object_set_symbol_property(
            f64::from_bits(read(obj_slot)),
            f64::from_bits(read(symbol_slot)),
            closure_value,
        );
    }

    let iterator = f64::from_bits(read(obj_slot));
    provider_call!(provider_js_ffi_root_scope_exit(base));
    iterator
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_values(stream_handle: f64) -> f64 {
    build_readable_stream_iterator(stream_handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_reader_release_lock(reader_handle: f64) -> f64 {
    let reader = ReaderRef(stream_id(reader_handle));
    // A released reader is detached and stays inert.
    let stream_id = match reader_rec(reader).as_deref() {
        Some(r) if r.locked => r.stream_handle,
        _ => return f64::from_bits(TAG_UNDEFINED),
    };
    state::detach_reader(reader);
    if let Some(s) = rs_rec(RsRef(stream_id)).as_deref_mut() {
        if s.reader_handle() == Some(reader.0) {
            s.set_reader_handle(None);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_reader_closed(reader_handle: f64) -> *mut Promise {
    let reader_id = stream_id(reader_handle);
    match reader_rec(ReaderRef(reader_id)).as_deref() {
        Some(r) => r.closed_promise,
        None => {
            let p = js_promise_new();
            js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
            p
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_reader_cancel(reader_handle: f64, reason: f64) -> *mut Promise {
    let reader_id = stream_id(reader_handle);
    // The reader's record ends with this statement: both answers below
    // allocate, and no record is held across an allocation.
    let locked_stream = reader_rec(ReaderRef(reader_id))
        .as_deref()
        .map(|r| r.locked.then_some(r.stream_handle));
    let stream_id = match locked_stream {
        Some(Some(stream_id)) => stream_id,
        Some(None) => return rejected_type_error("Reader is no longer locked to a stream"),
        None => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let p = scope.root_raw_mut_ptr(js_promise_new());
            js_promise_resolve(p.get_raw_mut_ptr(), f64::from_bits(TAG_UNDEFINED));
            return p.get_raw_mut_ptr();
        }
    };
    js_readable_stream_cancel_inner(stream_value(stream_id), reason, true)
}
