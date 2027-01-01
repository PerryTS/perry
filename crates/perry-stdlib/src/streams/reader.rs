//! `ReadableStreamDefaultReader`: `read()`, `releaseLock()`, `closed`, `cancel()`, and the async iterator over a readable stream.

use super::from_source::{captured, capturing};
use super::{
    ArrayHeader, ClosureHeader, JSValue, JsFunctionInfo, ObjectHeader, POINTER_MASK, Promise,
    ReadableState, ReaderRef, RsRef, TAG_UNDEFINED, box_promise, build_iter_result, byob,
    close_pending, js_array_alloc, js_array_push, js_closure_alloc, js_closure_get_capture_ptr,
    js_closure_set_capture_ptr, js_object_alloc, js_object_set_field, js_object_set_keys,
    js_promise_mark_internally_handled, js_promise_new, js_promise_reject, js_promise_rejected,
    js_promise_resolve, js_promise_state, js_promise_then, js_readable_stream_cancel_inner,
    js_readable_stream_get_reader, js_stream_unwrap_handle, js_string_from_bytes,
    make_type_error_with_code, maybe_pull, objects, provider_js_ffi_root_get_nanbox,
    provider_js_ffi_root_push_nanbox, provider_js_ffi_root_scope_enter,
    provider_js_ffi_root_scope_exit, reader_rec, reject_type_error, rejected_type_error_with_code,
    rs_rec, state, stream_id, stream_value, with_rs,
};

const NOT_ATTACHED: &str = "Invalid state: The reader is not attached to a stream";

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_reader_read(reader_handle: f64) -> *mut Promise {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reader_handle = scope.root_nanbox_f64(reader_handle);
    let promise = scope.root_raw_mut_ptr(js_promise_new());
    let reader_handle = js_stream_unwrap_handle(reader_handle.get_nanbox_f64());
    let reader_id = stream_id(reader_handle);
    if super::trace_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 40 {
            eprintln!("[STREAM] reader_read reader_id={reader_id:#x}");
        }
    }
    let stream_id = match reader_rec(ReaderRef(reader_id)).as_deref() {
        Some(r) if r.locked => r.stream_handle,
        Some(_) => return rejected_type_error_with_code(NOT_ATTACHED, "ERR_INVALID_STATE"),
        None => {
            reject_type_error(promise.get_raw_mut_ptr(), "Invalid reader");
            return promise.get_raw_mut_ptr();
        }
    };
    let mut closed_resolution: Option<usize> = None;
    let outcome: Option<(u64, bool, bool)> = {
        match rs_rec(RsRef(stream_id)).as_deref_mut() {
            Some(s) => {
                s.disturbed = true;
                if let Some(c) = s.pop_chunk() {
                    if s.chunks_empty() && s.state == ReadableState::Closed {
                        closed_resolution = s.reader_handle();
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
    let held = state::Held::new(&scope, stream_id);
    let closing_reader = closed_resolution.map(|id| state::Held::new(&scope, id));
    if let Some(reader) = closing_reader {
        let p = reader_rec(ReaderRef(reader.id()))
            .as_deref()
            .map(|r| r.closed_promise);
        if let Some(p) = p {
            js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
        }
        close_pending(held.id());
    }
    match outcome {
        Some((_, _, true)) => {
            let value = value_root.get_nanbox_u64();
            js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(value));
        }
        Some((_, done, false)) => {
            let result = build_iter_result(value_root.get_nanbox_u64(), done);
            js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        }
        None => {}
    }
    maybe_pull(held.id());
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

/// `next()` of the iterator. The read that ends the stream, or fails, releases
/// the lock before the caller sees it: here when it settled at once, and in
/// [`release_ended_iterator`] when it waited.
pub(super) extern "C" fn readable_stream_iterator_next(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reader = scope.root_nanbox_f64(closure_capture_value_get(closure));
    if !iterator_holds_lock(reader.get_nanbox_f64()) {
        return resolved_done_promise();
    }
    if let Some(returned) = state::iterator_return(ReaderRef(stream_id(reader.get_nanbox_f64()))) {
        let returned = scope.root_raw_mut_ptr(returned);
        let done = js_closure_alloc(
            perry_runtime::fn_info!(readable_stream_iterator_cancelled, 1; with_declared(1)),
            0,
        );
        let ended = js_promise_then(returned.get_raw_mut_ptr(), done, done);
        let ended = scope.root_raw_mut_ptr(ended);
        let reader = ReaderRef(stream_id(reader.get_nanbox_f64()));
        state::set_iterator_return(reader, ended.get_raw_mut_ptr());
        return box_promise(ended.get_raw_mut_ptr());
    }
    unsafe {
        let read = scope.root_raw_mut_ptr(js_reader_read(reader.get_nanbox_f64()));
        let promise = read.get_raw_mut_ptr::<Promise>();
        let ended = match js_promise_state(promise) {
            0 => false,
            1 => is_done(
                reader.get_nanbox_f64(),
                perry_runtime::promise::js_promise_value(promise),
            ),
            _ => true,
        };
        if ended {
            js_reader_release_lock(reader.get_nanbox_f64());
        }
        box_promise(read.get_raw_mut_ptr())
    }
}

/// The parked reads of `stream` settled because it ended: an iterator's reader
/// lets go of it.
pub(super) unsafe fn release_ended_iterator(stream: &state::Held<'_>) {
    let reader = rs_rec(RsRef(stream.id())).and_then(|s| s.reader_handle());
    if let Some(reader) = reader.filter(|&r| state::reader_is_iterator(ReaderRef(r))) {
        js_reader_release_lock(stream_value(reader));
    }
}

fn iterator_holds_lock(reader: f64) -> bool {
    state::reader_is_locked(ReaderRef(stream_id(reader)))
}

unsafe fn is_done(reader: f64, result: f64) -> bool {
    // A stream that is readable, or has chunks queued, did not end here.
    let open = reader_rec(ReaderRef(stream_id(reader)))
        .and_then(|r| rs_rec(RsRef(r.stream_handle)))
        .is_some_and(|s| s.state == ReadableState::Readable || !s.chunks_empty());
    !open && {
        let done = perry_runtime::value::js_get_property(result, b"done".as_ptr() as i64, 4);
        perry_runtime::value::js_is_truthy(done) != 0
    }
}

/// A `return()` waits for the reads that `next()` parked: their chunks still
/// arrive, and `method`, the `return()` itself, runs again after the last one.
/// `None` when no read is parked.
unsafe fn return_after_reads(method: *const ClosureHeader, reason: f64) -> Option<f64> {
    let reader = ReaderRef(stream_id(closure_capture_value_get(method)));
    let stream = RsRef(reader_rec(reader).filter(|r| r.locked)?.stream_handle);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let read = with_rs(stream, |s| s.last_read_request()).flatten()?;
    // The calls settle in order: another one behind a `return()` waits for it.
    let last = scope.root_raw_mut_ptr(state::iterator_return(reader).unwrap_or(read));
    let method = scope.root_nanbox_u64(JSValue::pointer(method as *const u8).bits());
    let reason = scope.root_nanbox_f64(reason);
    let resume = capturing(
        perry_runtime::fn_info!(readable_stream_iterator_resume_return, 1; with_declared(1)),
        &[method.dup(), reason],
    );
    let returned = js_promise_then(last.get_raw_mut_ptr(), resume, resume);
    let returned = scope.root_raw_mut_ptr(returned);
    let method = perry_runtime::value::js_nanbox_get_pointer(method.get_nanbox_f64());
    let reader = closure_capture_value_get(method as *const ClosureHeader);
    state::set_iterator_return(ReaderRef(stream_id(reader)), returned.get_raw_mut_ptr());
    Some(box_promise(returned.get_raw_mut_ptr()))
}

extern "C" fn readable_stream_iterator_resume_return(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _read: f64,
) -> f64 {
    let [method, reason] = [0, 1].map(|i| captured(closure, i));
    super::js_closure_call1(
        perry_runtime::value::js_nanbox_get_pointer(method) as *const ClosureHeader,
        perry_runtime::closure::plain_call_receiver(),
        reason,
    )
}

/// `return()` of the iterator, which a `break` calls: the source is cancelled
/// before the lock is released.
extern "C" fn readable_stream_iterator_return(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    if let Some(waiting) = unsafe { return_after_reads(closure, reason) } {
        return waiting;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reader = scope.root_nanbox_f64(closure_capture_value_get(closure));
    if !iterator_holds_lock(reader.get_nanbox_f64()) {
        return resolved_done_promise();
    }
    unsafe {
        let cancelled = scope.root_raw_mut_ptr(js_reader_cancel(reader.get_nanbox_f64(), reason));
        js_reader_release_lock(reader.get_nanbox_f64());
        let done = js_closure_alloc(
            perry_runtime::fn_info!(readable_stream_iterator_cancelled, 1; with_declared(1)),
            0,
        );
        box_promise(js_promise_then(
            cancelled.get_raw_mut_ptr(),
            done,
            std::ptr::null(),
        ))
    }
}

extern "C" fn readable_stream_iterator_cancelled(
    _closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(unsafe { build_iter_result(TAG_UNDEFINED, true) })
}

/// `return()` of `values({ preventCancel: true })`.
extern "C" fn readable_stream_iterator_release(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    if let Some(waiting) = unsafe { return_after_reads(closure, reason) } {
        return waiting;
    }
    unsafe { js_reader_release_lock(closure_capture_value_get(closure)) };
    resolved_done_promise()
}

pub(super) extern "C" fn readable_stream_iterator_self(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    closure_capture_value_get(closure)
}

pub(super) unsafe fn build_readable_stream_iterator(
    stream_handle: f64,
    prevent_cancel: bool,
) -> f64 {
    let reader = js_readable_stream_get_reader(stream_handle);
    state::mark_iterator(ReaderRef(stream_id(reader)));
    // Every allocation and store below can collect: the iterator object, its
    // key list and the key strings live in root slots and are re-read from
    // them after each such call.
    let base = provider_call!(provider_js_ffi_root_scope_enter());
    let root = |bits: u64| provider_call!(provider_js_ffi_root_push_nanbox(bits));
    let read = |slot: usize| provider_call!(provider_js_ffi_root_get_nanbox(slot));
    let ptr = |slot: usize| (read(slot) & POINTER_MASK) as usize;
    let reader_slot = root(reader.to_bits());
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
    let set_method = |index, closure: *mut ClosureHeader| {
        js_object_set_field(
            ptr(obj_slot) as *mut ObjectHeader,
            index,
            JSValue::pointer(closure as *const u8),
        )
    };
    let capturing_reader = |info| closure_capture_value(info, f64::from_bits(read(reader_slot)));
    set_method(
        0,
        capturing_reader(
            perry_runtime::fn_info!(#[realm(realm_decl! { "%ReadableStreamIteratorNext%", provider = closure, births = [Uint8Array], effects = { returns(promise(fresh(Object.prototype, fields = {value: islot(islot(islot(callee, self), stream), queue) | prim(undefined), done: prim(bool)}), reject = islot(islot(islot(callee, self), stream), storedError) | fresh(TypeError.prototype))) } })] export crate::streams::reader::readable_stream_iterator_next, 0; with_name("next"), with_declared(0)),
        ),
    );
    set_method(
        1,
        capturing_reader(if prevent_cancel {
            perry_runtime::fn_info!(readable_stream_iterator_release, 1; with_declared(0))
        } else {
            perry_runtime::fn_info!(#[realm(realm_decl! { "%ReadableStreamIteratorReturn%", provider = closure, births = [Uint8Array], effects = { stores(arg(0) -> islot(islot(islot(callee, self), stream), cancelReason)); returns(promise(fresh(Object.prototype, fields = {value: arg(0) | prim(undefined), done: prim(bool)}), reject = islot(islot(islot(callee, self), stream), storedError) | islot(islot(islot(callee, self), stream), cancelError) | fresh(TypeError.prototype))) } })] export crate::streams::reader::readable_stream_iterator_return, 1; with_name("return"), with_declared(1))
        }),
    );
    js_object_set_keys(
        ptr(obj_slot) as *mut ObjectHeader,
        ptr(keys_slot) as *mut ArrayHeader,
    );

    let async_iterator = perry_runtime::symbol::well_known_symbol("asyncIterator");
    if !async_iterator.is_null() {
        let symbol_slot = root(JSValue::pointer(async_iterator as *const u8).bits());
        let self_closure = closure_capture_value(
            perry_runtime::fn_info!(#[realm(realm_decl! { "%ReadableStreamIteratorSelf%", provider = closure, effects = { returns(islot(callee, self)) } })] export crate::streams::reader::readable_stream_iterator_self, 0; with_name("[Symbol.asyncIterator]"), with_declared(0)),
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
pub(crate) unsafe extern "C" fn js_readable_stream_values(stream_handle: f64, options: f64) -> f64 {
    // The option may be a getter (JS): the stream is rooted across it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream_handle);
    let prevent_cancel = JSValue::from_bits(options.to_bits()).is_pointer() && {
        let name = b"preventCancel";
        let option =
            perry_runtime::value::js_get_property(options, name.as_ptr() as i64, name.len() as i64);
        perry_runtime::value::js_is_truthy(option) != 0
    };
    build_readable_stream_iterator(stream.get_nanbox_f64(), prevent_cancel)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_reader_release_lock(reader_handle: f64) -> f64 {
    let reader = ReaderRef(stream_id(reader_handle));
    // A released reader is detached and stays inert.
    let stream_id = match reader_rec(reader).as_deref() {
        Some(r) if r.locked => r.stream_handle,
        _ => return f64::from_bits(TAG_UNDEFINED),
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reader = state::Held::new(&scope, reader.0);
    let stream = state::Held::new(&scope, stream_id);
    reject_released_closed(&reader);
    let error = scope.root_nanbox_u64(make_type_error_with_code(
        "Invalid state: Releasing reader",
        "ERR_INVALID_STATE",
    ));
    byob::park_auto_allocated_if_it_fits(stream.id());
    reject_read_requests(&stream, &error);
    byob::release_pending_byob(stream.id(), &error);
    state::detach_reader(ReaderRef(reader.id()));
    if let Some(s) = rs_rec(RsRef(stream.id())).as_deref_mut()
        && s.reader_handle() == Some(reader.id())
    {
        s.set_reader_handle(None);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// ReadableStreamReaderGenericRelease: the `closed` promise of `reader`
/// rejects, and a settled one gives way to a new rejected one.
unsafe fn reject_released_closed(reader: &state::Held<'_>) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_u64(make_type_error_with_code(
        "Invalid state: Reader released",
        "ERR_INVALID_STATE",
    ));
    let closed = || {
        reader_rec(ReaderRef(reader.id()))
            .as_deref()
            .map_or(std::ptr::null_mut(), |r| r.closed_promise)
    };
    if js_promise_state(closed()) == 0 {
        js_promise_reject(closed(), error.get_nanbox_f64());
        return;
    }
    let released = js_promise_rejected(error.get_nanbox_f64());
    js_promise_mark_internally_handled(released);
    state::set_reader_closed(ReaderRef(reader.id()), released);
}

/// Reject the parked default reads of `stream`, in order. False without one.
pub(super) unsafe fn reject_read_requests(
    stream: &state::Held<'_>,
    error: &perry_runtime::gc::RuntimeHandle<'_>,
) -> bool {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    // The detached batch keeps its promises alive while each one settles.
    let promises = scope.root_nanbox_f64(
        with_rs(RsRef(stream.id()), |s| s.take_read_requests())
            .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );
    let count = objects::array_len(promises.get_nanbox_f64());
    for k in 0..count {
        let p = state::promise_of(objects::array_get(promises.get_nanbox_f64(), k));
        js_promise_reject(p, error.get_nanbox_f64());
    }
    count != 0
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_reader_closed(reader_handle: f64) -> *mut Promise {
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
pub(crate) unsafe extern "C" fn js_reader_cancel(reader_handle: f64, reason: f64) -> *mut Promise {
    let reader_id = stream_id(reader_handle);
    // The reader's record ends with this statement: both answers below
    // allocate, and no record is held across an allocation.
    let locked_stream = reader_rec(ReaderRef(reader_id))
        .as_deref()
        .map(|r| r.locked.then_some(r.stream_handle));
    let stream_id = match locked_stream {
        Some(Some(stream_id)) => stream_id,
        Some(None) => return rejected_type_error_with_code(NOT_ATTACHED, "ERR_INVALID_STATE"),
        None => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let p = scope.root_raw_mut_ptr(js_promise_new());
            js_promise_resolve(p.get_raw_mut_ptr(), f64::from_bits(TAG_UNDEFINED));
            return p.get_raw_mut_ptr();
        }
    };
    js_readable_stream_cancel_inner(stream_value(stream_id), reason, true)
}
