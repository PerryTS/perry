// ─────────────────────────────────────────────────────────────────────
// WritableStream FFI
// ─────────────────────────────────────────────────────────────────────

use super::*;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_new(
    start_bits: f64,
    write_bits: f64,
    close_bits: f64,
    abort_bits: f64,
    hwm: f64,
) -> f64 {
    js_writable_stream_new_with_sink_type(
        start_bits,
        write_bits,
        close_bits,
        abort_bits,
        hwm,
        f64::from_bits(TAG_UNDEFINED),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_new_with_sink_type(
    start_bits: f64,
    write_bits: f64,
    close_bits: f64,
    abort_bits: f64,
    hwm: f64,
    sink_type: f64,
) -> f64 {
    if sink_type.to_bits() != TAG_UNDEFINED {
        throw_range_error_with_code(
            "The argument 'type' is invalid. Received a non-undefined value",
            "ERR_INVALID_ARG_VALUE",
        );
    }

    ensure_gc_registered();
    // `hwm` may be a plain number or a whole strategy object (#4915). Its
    // getters are JS: the callbacks are rooted across them.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callbacks =
        [start_bits, write_bits, close_bits, abort_bits].map(|bits| scope.root_nanbox_f64(bits));
    let (hwm, size_cb) = parse_strategy_value(hwm);
    let [start_cb, write_cb, close_cb, abort_cb] =
        callbacks.map(|bits| closure_from_bits(bits.get_nanbox_f64().to_bits()));
    let id = alloc_writable_with_strategy(write_cb, close_cb, abort_cb, hwm, size_cb);
    // #1545: WritableStream `start(controller)` fires synchronously at
    // construction (before any write), matching the WHATWG order
    // start → write → close. The controller arg is the stream's
    // WritableStreamDefaultController (`id | STREAM_CONTROLLER_BIT`).
    if start_cb != 0 {
        js_closure_call1(
            start_cb as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
            state::writable_controller_value(id),
        );
    }
    stream_value(id)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_new_from_sink_object(sink: f64, hwm: f64) -> f64 {
    ensure_gc_registered();
    // Every field read may run a getter (JS): the sink and each value already
    // read are rooted across the later reads.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let sink = scope.root_nanbox_f64(sink);
    let field =
        |name: &[u8]| scope.root_nanbox_f64(stream_object_field(sink.get_nanbox_f64(), name));
    let sink_type = stream_object_field(sink.get_nanbox_f64(), b"type");
    if sink_type.to_bits() != TAG_UNDEFINED {
        throw_range_error_with_code(
            "The argument 'type' is invalid. Received a non-undefined value",
            "ERR_INVALID_ARG_VALUE",
        );
    }

    let (hwm, size_cb) = parse_strategy_value(hwm);
    let size = scope.root_raw_mut_ptr(size_cb as *mut ClosureHeader);
    let (write, close, abort, start) = (
        field(b"write"),
        field(b"close"),
        field(b"abort"),
        field(b"start"),
    );
    let closure = |value: &perry_runtime::gc::RuntimeHandle<'_>| {
        closure_from_bits(value.get_nanbox_f64().to_bits())
    };
    let id = alloc_writable_with_strategy(
        closure(&write),
        closure(&close),
        closure(&abort),
        hwm,
        size.get_raw_mut_ptr::<ClosureHeader>() as i64,
    );
    let start_cb = closure(&start);
    if start_cb != 0 {
        js_closure_call1(
            start_cb as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
            state::writable_controller_value(id),
        );
    }
    stream_value(id)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_throw_invalid_sink() -> f64 {
    throw_invalid_arg_type("The \"sink\" argument must be of type object")
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_get_writer(stream_handle: f64) -> f64 {
    ensure_gc_registered();
    let id = stream_id(stream_handle);
    match acquire_writer(WsRef(id)) {
        Ok(writer) => writer.value(),
        Err(AcquireError::Locked) => throw_type_error_with_code(
            "Invalid state: WritableStream is locked",
            "ERR_INVALID_STATE",
        ),
        Err(AcquireError::Missing) => f64::from_bits(TAG_UNDEFINED),
    }
}

/// AcquireWritableStreamDefaultWriter: mint a writer record locked to `w`
/// (getWriter() and pipeTo share it).
pub(super) fn acquire_writer(w: WsRef) -> Result<WriterRef, AcquireError> {
    let (closed_p, ready_p, writer) = {
        let Some(mut rec) = ws_rec(w) else {
            return Err(AcquireError::Missing);
        };
        let s = &mut *rec;
        if s.writer_handle.is_some() {
            return Err(AcquireError::Locked);
        }
        let writer = WriterRef(next_stream_id());
        s.writer_handle = Some(writer.0);
        (s.closed_promise, s.ready_promise, writer)
    };
    insert_writer(writer, WriterData::new(w.0, closed_p, ready_p));
    Ok(writer)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_locked(stream_handle: f64) -> f64 {
    let id = stream_id(stream_handle);
    let locked = with_ws(WsRef(id), |s| s.writer_handle.is_some()).unwrap_or(false);
    f64::from_bits(if locked { TAG_TRUE } else { TAG_FALSE })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_close(stream_handle: f64) -> *mut Promise {
    let promise = js_promise_new();
    let id = stream_id(stream_handle);
    let start_close = {
        match ws_rec(WsRef(id)).as_deref_mut() {
            Some(s) => match s.state {
                WritableState::Writable => {
                    s.state = WritableState::Closing;
                    s.close_request_promise = promise;
                    !s.in_flight && s.write_queue.is_empty()
                }
                WritableState::Closing => {
                    if !s.close_request_promise.is_null() {
                        return s.close_request_promise;
                    }
                    s.close_request_promise = promise;
                    !s.in_flight && s.write_queue.is_empty()
                }
                WritableState::Closed => {
                    js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
                    return promise;
                }
                WritableState::Errored => {
                    js_promise_reject(promise, f64::from_bits(s.error_value));
                    return promise;
                }
            },
            None => {
                js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
                return promise;
            }
        }
    };
    if start_close {
        // The close runs the sink's close() (JS): root the promise across it.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held = scope.root_raw_mut_ptr(promise);
        finish_writable_close(id);
        return held.get_raw_mut_ptr();
    }
    promise
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_abort(stream_handle: f64, reason: f64) -> *mut Promise {
    js_writable_stream_abort_inner(stream_handle, reason, false)
}

pub(super) unsafe fn js_writable_stream_abort_inner(
    stream_handle: f64,
    reason: f64,
    allow_locked: bool,
) -> *mut Promise {
    let promise = js_promise_new();
    let id = stream_id(stream_handle);
    let reason_bits = reason.to_bits();
    let mut locked_reject = false;
    let mut already_terminal = false;
    let mut abort_controller = 0u64;
    let (cb, closed_p, close_request) = {
        match ws_rec(WsRef(id)).as_deref_mut() {
            Some(s) => {
                if !allow_locked && s.writer_handle.is_some() {
                    locked_reject = true;
                    (0, std::ptr::null_mut(), std::ptr::null_mut())
                } else if matches!(s.state, WritableState::Closed | WritableState::Errored) {
                    // WritableStreamAbort steps 2-3: a closed or errored stream
                    // keeps its state and stored error; its sink (whose
                    // algorithms the close/abort cleared) is not consulted.
                    already_terminal = true;
                    (0, std::ptr::null_mut(), std::ptr::null_mut())
                } else {
                    s.state = WritableState::Errored;
                    s.error_value = reason_bits;
                    s.aborted = true;
                    s.pending_error = None;
                    abort_controller = s.abort_controller;
                    let close_request = s.close_request_promise;
                    s.close_request_promise = std::ptr::null_mut();
                    s.close_started = false;
                    (s.abort_cb, s.closed_promise, close_request)
                }
            }
            None => (0, std::ptr::null_mut(), std::ptr::null_mut()),
        }
    };
    if locked_reject {
        reject_type_error(promise, "Invalid state: WritableStream is locked");
        return promise;
    }
    if already_terminal {
        js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
        return promise;
    }
    // The sink's abort() is JS: root what the frame still settles after it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held_promise = scope.root_raw_mut_ptr(promise);
    let held_closed = scope.root_raw_mut_ptr(closed_p);
    let held_close_request = scope.root_raw_mut_ptr(close_request);
    let held_reason = scope.root_nanbox_f64(reason);
    let held_cb = scope.root_raw_mut_ptr(cb as *mut ClosureHeader);
    // WritableStreamAbort: signal abort on the controller's [[abortController]]
    // with the reason (its listeners run before the sink's abort()).
    if abort_controller != 0 {
        js_abort_controller_abort_reason(
            js_nanbox_get_pointer(f64::from_bits(abort_controller)) as *mut ObjectHeader,
            reason,
        );
    }
    let reason = held_reason.get_nanbox_f64();
    let cb = held_cb.get_raw_mut_ptr::<ClosureHeader>() as i64;
    let called = if cb != 0 {
        Some(try_call_stream_action(cb, reason))
    } else {
        None
    };
    let promise = held_promise.get_raw_mut_ptr::<Promise>();
    let closed_p = held_closed.get_raw_mut_ptr::<Promise>();
    let close_request = held_close_request.get_raw_mut_ptr::<Promise>();
    let reason = held_reason.get_nanbox_f64();
    let action = match called {
        Some(Ok(result)) => stream_action_promise(result),
        Some(Err(error)) => {
            js_promise_reject(promise, f64::from_bits(error));
            None
        }
        None => None,
    };
    // [[AbortSteps]]: the abort algorithm ran, ClearAlgorithms. On a
    // TransformStream's writable side this is the sink abort algorithm
    // (abort, readable cancel, terminate), which clears the transformer too.
    writable_clear_algorithms(id);
    transform_clear_algorithms(id);
    if !closed_p.is_null() {
        js_promise_reject(closed_p, reason);
    }
    if !close_request.is_null() {
        js_promise_reject(close_request, reason);
    }
    transform::transform_abort_pending_writes(id, reason);
    // #5437: writable stream aborted (terminal Errored) — drop expandos.
    super::expando::stream_expando_clear(id);
    super::idalloc::retire_writable_terminal(id);
    if perry_runtime::promise::js_promise_state(promise) == 0 {
        if let Some(action) = action {
            settle_stream_action_promise(promise, &[action]);
        } else {
            js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
        }
    }
    promise
}

#[allow(improper_ctypes)]
unsafe extern "C" {
    fn js_abort_controller_new() -> *mut ObjectHeader;
    fn js_abort_controller_signal(controller: *mut ObjectHeader) -> *mut ObjectHeader;
    fn js_abort_controller_abort_reason(controller: *mut ObjectHeader, reason: f64);
}

// ─────────────────────────────────────────────────────────────────────
// WritableStreamDefaultController FFI
// ─────────────────────────────────────────────────────────────────────

/// `controller.error(e)` (WritableStreamDefaultControllerError): only a
/// writable stream errors; its algorithms are cleared, and with a write in
/// flight it finishes erroring once that write settles. An in-flight close
/// completes the stream instead (WritableStreamFinishInFlightClose).
pub(crate) unsafe fn writable_controller_error(stream_id: usize, error: f64) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let (in_flight, ready) = match ws_rec(WsRef(stream_id)).as_deref_mut() {
        Some(s)
            if matches!(s.state, WritableState::Writable | WritableState::Closing)
                && !s.close_started
                && s.pending_error.is_none() =>
        {
            if s.in_flight {
                s.pending_error = Some(error.to_bits());
            }
            (s.in_flight, s.ready_promise)
        }
        _ => return undefined,
    };
    writable_clear_algorithms(stream_id);
    if in_flight {
        // WritableStreamStartErroring: the writer's ready rejects now; later
        // writes reject with `error` (writable_stream_write).
        if !ready.is_null() {
            js_promise_reject(ready, error);
        }
    } else {
        finish_writable_write_error(stream_id, std::ptr::null_mut(), error);
    }
    undefined
}

/// `controller.signal`: the controller's [[abortController]]'s signal, born
/// on first read (aborted with the stored reason when `abort()` came first).
pub(crate) unsafe fn writable_controller_signal(stream_id: usize) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let Some((existing, aborted, reason)) = with_ws(WsRef(stream_id), |s| {
        (s.abort_controller, s.aborted, s.error_value)
    }) else {
        return undefined;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let controller = if existing != 0 {
        scope.root_nanbox_u64(existing)
    } else {
        let born = js_abort_controller_new();
        if born.is_null() {
            return undefined;
        }
        let held = scope.root_nanbox_f64(perry_runtime::value::js_nanbox_pointer(born as i64));
        let bits = held.get_nanbox_u64();
        with_ws(WsRef(stream_id), |s| s.abort_controller = bits);
        if aborted {
            js_abort_controller_abort_reason(
                js_nanbox_get_pointer(held.get_nanbox_f64()) as *mut ObjectHeader,
                f64::from_bits(reason),
            );
        }
        held
    };
    let signal = js_abort_controller_signal(
        js_nanbox_get_pointer(controller.get_nanbox_f64()) as *mut ObjectHeader
    );
    if signal.is_null() {
        return undefined;
    }
    perry_runtime::value::js_nanbox_pointer(signal as i64)
}

// ─────────────────────────────────────────────────────────────────────
// WritableStreamDefaultWriter FFI
// ─────────────────────────────────────────────────────────────────────

fn writable_desired_size(s: &WritableStreamData) -> f64 {
    let queued: f64 = s.write_queue.iter().map(|(_, _, size)| size).sum();
    s.high_water_mark - s.in_flight_size - queued
}

fn sync_writer_ready_promise(stream_id: usize, writer_id: usize, ready: *mut Promise) {
    if let Some(w) = writer_rec(WriterRef(writer_id)).as_deref_mut() {
        if w.stream_handle == stream_id {
            w.ready_promise = ready;
        }
    }
}

pub(super) unsafe fn install_writable_backpressure_ready(stream_id: usize, writer_id: usize) {
    let ready = internal_promise();
    if let Some(s) = ws_rec(WsRef(stream_id)).as_deref_mut() {
        s.ready_promise = ready;
    }
    sync_writer_ready_promise(stream_id, writer_id, ready);
}

fn writable_capture_usize(closure: *const ClosureHeader, idx: u32) -> usize {
    let bits = perry_runtime::closure::js_closure_get_capture_ptr(closure, idx) as u64;
    f64::from_bits(bits) as usize
}

fn writable_capture_promise(closure: *const ClosureHeader, idx: u32) -> *mut Promise {
    perry_runtime::closure::closure_capture_ref(closure, idx) as *mut Promise
}

extern "C" fn writable_write_start_microtask(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let stream_id = writable_capture_usize(closure, 0);
        let writer_id = writable_capture_usize(closure, 1);
        let cb = perry_runtime::closure::closure_capture_ref(closure, 2);
        let chunk_bits = perry_runtime::closure::js_closure_get_capture_ptr(closure, 3) as u64;
        let write_promise = writable_capture_promise(closure, 4);
        run_writable_write(
            stream_id,
            writer_id,
            cb,
            f64::from_bits(chunk_bits),
            write_promise,
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn writable_write_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe {
        let stream_id = writable_capture_usize(closure, 0);
        let writer_id = writable_capture_usize(closure, 1);
        let write_promise = writable_capture_promise(closure, 2);
        finish_writable_write_success(stream_id, writer_id, write_promise);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn writable_write_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let stream_id = writable_capture_usize(closure, 0);
        let write_promise = writable_capture_promise(closure, 2);
        finish_writable_write_error(stream_id, write_promise, reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

unsafe fn attach_writable_write_handlers(
    stream_id: usize,
    writer_id: usize,
    write_promise: *mut Promise,
    sink_promise: *mut Promise,
) {
    let on_fulfilled = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(writable_write_fulfilled, 1; with_declared(1)),
        3,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(
        on_fulfilled,
        0,
        (stream_id as f64).to_bits() as i64,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(
        on_fulfilled,
        1,
        (writer_id as f64).to_bits() as i64,
    );
    perry_runtime::closure::closure_set_capture_ref(on_fulfilled, 2, write_promise as i64);

    let on_rejected = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(writable_write_rejected, 1; with_declared(1)),
        3,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(
        on_rejected,
        0,
        (stream_id as f64).to_bits() as i64,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(
        on_rejected,
        1,
        (writer_id as f64).to_bits() as i64,
    );
    perry_runtime::closure::closure_set_capture_ref(on_rejected, 2, write_promise as i64);

    let _ = perry_runtime::promise::js_promise_then(sink_promise, on_fulfilled, on_rejected);
}

/// The sink's `write(chunk, controller)`.
unsafe fn try_call_writable_write(stream_id: usize, cb: i64, chunk: f64) -> Result<f64, u64> {
    perry_runtime::exception::catch_js_throw(|| {
        js_closure_call2(
            cb as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
            chunk,
            state::writable_controller_value(stream_id),
        )
    })
    .map_err(f64::to_bits)
}

unsafe fn try_call_writable_close(cb: i64) -> Result<f64, u64> {
    perry_runtime::exception::catch_js_throw(|| {
        js_closure_call0(
            cb as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
        )
    })
    .map_err(f64::to_bits)
}

extern "C" fn writable_close_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe {
        let stream_id = writable_capture_usize(closure, 0);
        let close_promise = writable_capture_promise(closure, 1);
        finish_writable_close_success(stream_id, close_promise);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn writable_close_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let stream_id = writable_capture_usize(closure, 0);
        let close_promise = writable_capture_promise(closure, 1);
        finish_writable_close_error(stream_id, close_promise, reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

unsafe fn attach_writable_close_handlers(
    stream_id: usize,
    close_promise: *mut Promise,
    sink_promise: *mut Promise,
) {
    let on_fulfilled = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(writable_close_fulfilled, 1; with_declared(1)),
        2,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(
        on_fulfilled,
        0,
        (stream_id as f64).to_bits() as i64,
    );
    perry_runtime::closure::closure_set_capture_ref(on_fulfilled, 1, close_promise as i64);

    let on_rejected = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(writable_close_rejected, 1; with_declared(1)),
        2,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(
        on_rejected,
        0,
        (stream_id as f64).to_bits() as i64,
    );
    perry_runtime::closure::closure_set_capture_ref(on_rejected, 1, close_promise as i64);

    let _ = perry_runtime::promise::js_promise_then(sink_promise, on_fulfilled, on_rejected);
}

unsafe fn finish_writable_close(stream_id: usize) {
    let (cb, close_promise) = {
        match ws_rec(WsRef(stream_id)).as_deref_mut() {
            Some(s) if s.state == WritableState::Closing => {
                if s.in_flight || !s.write_queue.is_empty() || s.close_started {
                    return;
                }
                s.close_started = true;
                (s.close_cb, s.close_request_promise)
            }
            _ => return,
        }
    };

    // WritableStreamDefaultControllerProcessClose: call the close algorithm,
    // then ClearAlgorithms, whatever its outcome.
    if cb == 0 {
        writable_clear_algorithms(stream_id);
        finish_writable_close_success(stream_id, close_promise);
        return;
    }
    // The sink's close() is JS: root the close request promise across it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held_close = scope.root_raw_mut_ptr(close_promise);
    let result = try_call_writable_close(cb);
    let close_promise = held_close.get_raw_mut_ptr::<Promise>();
    writable_clear_algorithms(stream_id);
    let result = match result {
        Ok(result) => result,
        Err(reason) => {
            finish_writable_close_error(stream_id, close_promise, f64::from_bits(reason));
            return;
        }
    };
    let sink_promise = perry_runtime::promise::js_promise_resolved(result);
    if !sink_promise.is_null() {
        attach_writable_close_handlers(stream_id, close_promise, sink_promise);
        return;
    }
    finish_writable_close_success(stream_id, close_promise);
}

unsafe fn finish_writable_close_success(stream_id: usize, promise: *mut Promise) {
    let (ready, closed) = {
        match ws_rec(WsRef(stream_id)).as_deref_mut() {
            Some(s) => {
                s.state = WritableState::Closed;
                s.close_request_promise = std::ptr::null_mut();
                s.close_started = false;
                (s.ready_promise, s.closed_promise)
            }
            None => (std::ptr::null_mut(), std::ptr::null_mut()),
        }
    };
    if !promise.is_null() {
        js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
    }
    if !ready.is_null() {
        js_promise_resolve(ready, f64::from_bits(TAG_UNDEFINED));
    }
    if !closed.is_null() {
        js_promise_resolve(closed, f64::from_bits(TAG_UNDEFINED));
    }
    // #5437: writable stream reached its terminal Closed state — drop expandos.
    super::expando::stream_expando_clear(stream_id);
    super::idalloc::retire_writable_terminal(stream_id);
}

unsafe fn finish_writable_close_error(stream_id: usize, promise: *mut Promise, reason: f64) {
    let (ready, closed) = {
        match ws_rec(WsRef(stream_id)).as_deref_mut() {
            Some(s) => {
                s.state = WritableState::Errored;
                s.error_value = reason.to_bits();
                s.close_request_promise = std::ptr::null_mut();
                s.close_started = false;
                (s.ready_promise, s.closed_promise)
            }
            None => (std::ptr::null_mut(), std::ptr::null_mut()),
        }
    };
    if !promise.is_null() {
        js_promise_reject(promise, reason);
    }
    if !ready.is_null() {
        js_promise_reject(ready, reason);
    }
    if !closed.is_null() {
        js_promise_reject(closed, reason);
    }
    // #5437: writable stream reached its terminal Errored state — drop expandos.
    super::expando::stream_expando_clear(stream_id);
    super::idalloc::retire_writable_terminal(stream_id);
}

pub(super) unsafe fn run_writable_write(
    stream_id: usize,
    writer_id: usize,
    cb: i64,
    chunk: f64,
    promise: *mut Promise,
) {
    if cb == 0 {
        finish_writable_write_success(stream_id, writer_id, promise);
        return;
    }
    // The sink's write() is JS: a collection at one of its safepoints may move
    // the write request promise, so the frame roots it across the call.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held_promise = scope.root_raw_mut_ptr(promise);
    let called = try_call_writable_write(stream_id, cb, chunk);
    let promise = held_promise.get_raw_mut_ptr::<Promise>();
    let result = match called {
        Ok(result) => result,
        Err(reason) => {
            finish_writable_write_error(stream_id, promise, f64::from_bits(reason));
            return;
        }
    };
    let sink_promise = perry_runtime::promise::js_promise_resolved(result);
    if !sink_promise.is_null() {
        attach_writable_write_handlers(stream_id, writer_id, promise, sink_promise);
        return;
    }
    finish_writable_write_success(stream_id, writer_id, promise);
}

pub(super) unsafe fn writable_stream_write(
    stream_id: usize,
    writer_id: usize,
    chunk: f64,
) -> *mut Promise {
    if transform_of_writable(WsRef(stream_id)).is_some() {
        return transform_write(stream_id, chunk);
    }
    // The strategy's size(chunk) is user JS — run it before taking the
    // registry lock (it may re-enter the streams FFI). A collection inside it
    // may move the chunk: the frame roots it across the call, and the write
    // request promise is born after it.
    let size_cb = ws_rec(WsRef(stream_id))
        .as_deref()
        .map(|s| s.strategy_size_cb)
        .unwrap_or(0);
    let (chunk, chunk_size) = if size_cb != 0 {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held_chunk = scope.root_nanbox_f64(chunk);
        let size = JSValue::from_bits(
            js_closure_call1(
                size_cb as *const ClosureHeader,
                perry_runtime::closure::plain_call_receiver(),
                chunk,
            )
            .to_bits(),
        )
        .to_number();
        if size.is_nan() || size < 0.0 || size.is_infinite() {
            let message = invalid_size_message(size);
            throw_range_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
        }
        (held_chunk.get_nanbox_f64(), size)
    } else {
        (chunk, 1.0)
    };
    let promise = js_promise_new();
    let mut start_write = None;
    let needs_pending_ready;
    {
        let mut rec = ws_rec(WsRef(stream_id));
        let s = match rec.as_deref_mut() {
            Some(s) if s.pending_error.is_some() => {
                js_promise_reject(
                    promise,
                    f64::from_bits(s.pending_error.unwrap_or(TAG_UNDEFINED)),
                );
                return promise;
            }
            Some(s) if s.state == WritableState::Writable => s,
            Some(s) if s.state == WritableState::Errored => {
                let e = s.error_value;
                js_promise_reject(promise, f64::from_bits(e));
                return promise;
            }
            _ => {
                reject_type_error(promise, "Stream is closed or closing");
                return promise;
            }
        };
        let before = writable_desired_size(s);
        if s.in_flight {
            s.write_queue
                .push_back((chunk.to_bits(), promise, chunk_size));
        } else {
            s.in_flight = true;
            s.in_flight_size = chunk_size;
            start_write = Some((s.write_cb, chunk, promise));
        }
        let after = writable_desired_size(s);
        needs_pending_ready = before > 0.0 && after <= 0.0;
    }
    if needs_pending_ready {
        install_writable_backpressure_ready(stream_id, writer_id);
    }
    if let Some((cb, chunk, write_promise)) = start_write {
        let job = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(writable_write_start_microtask, 0; with_declared(0)),
            5,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            job,
            0,
            (stream_id as f64).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            job,
            1,
            (writer_id as f64).to_bits() as i64,
        );
        perry_runtime::closure::closure_set_capture_ref(job, 2, cb);
        perry_runtime::closure::js_closure_set_capture_ptr(job, 3, chunk.to_bits() as i64);
        perry_runtime::closure::closure_set_capture_ref(job, 4, write_promise as i64);
        perry_runtime::builtins::js_queue_microtask(job as i64);
    }
    promise
}

unsafe fn finish_writable_write_success(stream_id: usize, writer_id: usize, promise: *mut Promise) {
    if !promise.is_null() {
        js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
    }
    // `controller.error(e)` arrived while this write was in flight: nothing
    // is in flight now, so the stream finishes erroring with `e`.
    let pending_error = ws_rec(WsRef(stream_id))
        .as_deref_mut()
        .and_then(|s| s.pending_error.take());
    if let Some(error) = pending_error {
        finish_writable_write_error(stream_id, std::ptr::null_mut(), f64::from_bits(error));
        return;
    }

    let (next, ready, close_now) = {
        match ws_rec(WsRef(stream_id)).as_deref_mut() {
            Some(s) => {
                s.in_flight = false;
                s.in_flight_size = 0.0;
                let next =
                    if s.state == WritableState::Writable || s.state == WritableState::Closing {
                        s.write_queue.pop_front().map(|(chunk, p, size)| {
                            s.in_flight = true;
                            s.in_flight_size = size;
                            (s.write_cb, f64::from_bits(chunk), p)
                        })
                    } else {
                        None
                    };
                let ready = if s.state == WritableState::Writable && writable_desired_size(s) > 0.0
                {
                    s.ready_promise
                } else {
                    std::ptr::null_mut()
                };
                let close_now = s.state == WritableState::Closing
                    && next.is_none()
                    && !s.in_flight
                    && s.write_queue.is_empty();
                (next, ready, close_now)
            }
            None => (None, std::ptr::null_mut(), false),
        }
    };

    if !ready.is_null() {
        js_promise_resolve(ready, f64::from_bits(TAG_UNDEFINED));
    }
    if let Some((cb, chunk, queued_promise)) = next {
        run_writable_write(stream_id, writer_id, cb, chunk, queued_promise);
    } else if close_now {
        finish_writable_close(stream_id);
    }
}

/// `promise` (the settled write, when any) rejects with `reason`; the stream
/// errors with its first stored error: a pending `controller.error(e)`, an
/// earlier `abort(reason)`, else `reason` (WritableStreamDealWithRejection).
unsafe fn finish_writable_write_error(stream_id: usize, promise: *mut Promise, reason: f64) {
    let mut stream_error = reason;
    let (ready, closed, close_request, queued) = {
        match ws_rec(WsRef(stream_id)).as_deref_mut() {
            Some(s) => {
                s.in_flight = false;
                s.in_flight_size = 0.0;
                if let Some(pending) = s.pending_error.take() {
                    s.error_value = pending;
                } else if s.state != WritableState::Errored {
                    s.error_value = reason.to_bits();
                }
                stream_error = f64::from_bits(s.error_value);
                s.state = WritableState::Errored;
                let close_request = s.close_request_promise;
                s.close_request_promise = std::ptr::null_mut();
                s.close_started = false;
                let queued: Vec<*mut Promise> =
                    s.write_queue.drain(..).map(|(_, p, _)| p).collect();
                (s.ready_promise, s.closed_promise, close_request, queued)
            }
            None => (
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                Vec::new(),
            ),
        }
    };

    if !promise.is_null() {
        js_promise_reject(promise, reason);
    }
    for queued_promise in queued {
        if !queued_promise.is_null() {
            js_promise_reject(queued_promise, stream_error);
        }
    }
    if !ready.is_null() {
        js_promise_reject(ready, stream_error);
    }
    if !close_request.is_null() {
        js_promise_reject(close_request, stream_error);
    }
    if !closed.is_null() {
        js_promise_reject(closed, stream_error);
    }
    super::idalloc::retire_writable_terminal(stream_id);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_write(writer_handle: f64, chunk: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    let stream_id = match writer_rec(WriterRef(writer_id)).as_deref() {
        Some(w) if w.locked => w.stream_handle,
        _ => {
            let promise = js_promise_new();
            reject_type_error(promise, "Writer is no longer locked to a stream");
            return promise;
        }
    };
    writable_stream_write(stream_id, writer_id, chunk)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_desired_size(writer_handle: f64) -> f64 {
    let writer_id = stream_id(writer_handle);
    let stream_id = match writer_rec(WriterRef(writer_id)).as_deref() {
        Some(w) => w.stream_handle,
        None => return 0.0,
    };
    match ws_rec(WsRef(stream_id)).as_deref() {
        Some(s) if s.state == WritableState::Writable => writable_desired_size(s),
        Some(s) if s.state == WritableState::Errored => f64::NAN,
        _ => 0.0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_close(writer_handle: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    let stream_id = match writer_rec(WriterRef(writer_id)).as_deref() {
        Some(w) => w.stream_handle,
        None => {
            let p = js_promise_new();
            js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
            return p;
        }
    };
    if transform_of_writable(WsRef(stream_id)).is_some() {
        return transform_close(stream_id);
    }
    js_writable_stream_close(stream_value(stream_id))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_abort(writer_handle: f64, reason: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    let stream_id = match writer_rec(WriterRef(writer_id)).as_deref() {
        Some(w) => w.stream_handle,
        None => {
            let p = js_promise_new();
            js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
            return p;
        }
    };
    js_writable_stream_abort_inner(stream_value(stream_id), reason, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_release_lock(writer_handle: f64) -> f64 {
    let writer_id = stream_id(writer_handle);
    let stream_id = {
        match writer_rec(WriterRef(writer_id)).as_deref_mut() {
            Some(w) => {
                w.locked = false;
                w.stream_handle
            }
            None => return f64::from_bits(TAG_UNDEFINED),
        }
    };
    if let Some(s) = ws_rec(WsRef(stream_id)).as_deref_mut() {
        s.writer_handle = None;
    }
    // #5437: writer instance done — drop its expando entries (see the reader
    // release path in streams.rs).
    super::expando::stream_expando_clear(writer_id);
    super::idalloc::retire_writer_if_released(writer_id);
    f64::from_bits(TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_closed(writer_handle: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    match writer_rec(WriterRef(writer_id)).as_deref() {
        Some(w) => w.closed_promise,
        None => {
            let p = js_promise_new();
            js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
            p
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_ready(writer_handle: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    match writer_rec(WriterRef(writer_id)).as_deref() {
        Some(w) => w.ready_promise,
        None => {
            let p = js_promise_new();
            js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
            p
        }
    }
}
