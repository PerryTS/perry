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
    let (hwm, size) = strategy::writable_strategy(&scope, hwm);
    start_writable(callbacks, hwm, size)
}

unsafe fn start_writable(
    [start, write, close, abort]: [perry_runtime::gc::RuntimeHandle<'_>; 4],
    hwm: f64,
    size: perry_runtime::gc::RuntimeHandle<'_>,
) -> f64 {
    let [write_cb, close_cb, abort_cb] =
        [write, close, abort].map(|bits| closure_from_bits(bits.get_nanbox_f64().to_bits()));
    let id = alloc_writable_with_strategy(
        write_cb,
        close_cb,
        abort_cb,
        hwm,
        size.get_raw_mut_ptr::<ClosureHeader>() as i64,
    );
    let start_cb = closure_from_bits(start.get_nanbox_f64().to_bits());
    // Start owns the queue's first turn, with size zero. Its fulfillment
    // advances the same queue as a completed write, including a write
    // submitted by pipeTo before the constructor's reaction runs.
    with_ws(WsRef(id), |s| s.in_flight = true);
    let result = if start_cb != 0 {
        js_closure_call1(
            start_cb as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
            state::writable_controller_value(id),
        )
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    // Node wraps start's result in a fresh promise. A returned promise
    // must pass through adoption before the startup reaction runs.
    let start = perry_runtime::promise::async_step::js_async_fn_result(result);
    attach_writable_write_handlers(id, std::ptr::null_mut(), start);
    stream_value(id)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_new_from_sink_object(sink: f64, hwm: f64) -> f64 {
    // Every field read may run a getter (JS): the sink and each value already
    // read are rooted across the later reads.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let sink = scope.root_nanbox_f64(sink);
    let strategy = scope.root_nanbox_f64(hwm);
    ensure_gc_registered();
    let field =
        |name: &[u8]| scope.root_nanbox_f64(stream_object_field(sink.get_nanbox_f64(), name));
    let sink_type = stream_object_field(sink.get_nanbox_f64(), b"type");
    if sink_type.to_bits() != TAG_UNDEFINED {
        throw_range_error_with_code(
            "The argument 'type' is invalid. Received a non-undefined value",
            "ERR_INVALID_ARG_VALUE",
        );
    }

    let (hwm, size) = strategy::writable_strategy(&scope, strategy.get_nanbox_f64());
    let callbacks = [
        field(b"start"),
        field(b"write"),
        field(b"close"),
        field(b"abort"),
    ];
    start_writable(callbacks, hwm, size)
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
    // `Ok`: the request waits, or starts now. `Err`: the stream already ended.
    let requested = match ws_rec(WsRef(id)).as_deref_mut() {
        Some(s) if matches!(s.state, WritableState::Writable | WritableState::Closing) => {
            if s.state == WritableState::Closing && !s.close_request_promise.is_null() {
                return s.close_request_promise;
            }
            s.state = WritableState::Closing;
            s.close_request_promise = promise;
            Ok(!s.in_flight && s.write_queue.is_empty())
        }
        Some(s) if s.state == WritableState::Errored => Err(Some(s.error_value)),
        _ => Err(None),
    };
    // The settles and the sink's close() can collect.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = scope.root_raw_mut_ptr(promise);
    match requested {
        Ok(true) => finish_writable_close(id),
        Ok(false) => {}
        Err(Some(error)) => js_promise_reject(promise, f64::from_bits(error)),
        Err(None) => js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED)),
    }
    held.get_raw_mut_ptr()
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
    // The promise's allocation and the sink's abort() (JS) can move the
    // reason and every value read from the record: all are rooted before the
    // promise is made and read back after.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held_reason = scope.root_nanbox_f64(reason);
    let id = stream_id(stream_handle);
    let reason_bits = reason.to_bits();
    let mut locked_reject = false;
    let mut already_terminal = false;
    let mut waiting_abort = None;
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
                    waiting_abort = s.transform_pending_abort;
                    (0, std::ptr::null_mut(), std::ptr::null_mut())
                } else {
                    s.state = WritableState::Errored;
                    s.error_value = reason_bits;
                    s.aborted = true;
                    // Startup or a write still owns the queue. Its completion
                    // rejects any requests that abort leaves behind.
                    s.pending_error = s.in_flight.then_some(reason_bits);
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
        return rejected_type_error("Invalid state: WritableStream is locked");
    }
    if let Some(answer) = waiting_abort {
        return answer;
    }
    let held_closed = scope.root_raw_mut_ptr(closed_p);
    let held_close_request = scope.root_raw_mut_ptr(close_request);
    let held_cb = scope.root_raw_mut_ptr(cb as *mut ClosureHeader);
    let held_controller = scope.root_nanbox_u64(abort_controller);
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::PromiseBirth);
    let held_promise = scope.root_raw_mut_ptr(js_promise_new());
    if already_terminal {
        js_promise_resolve(
            held_promise.get_raw_mut_ptr(),
            f64::from_bits(TAG_UNDEFINED),
        );
        return held_promise.get_raw_mut_ptr();
    }
    // WritableStreamAbort: signal abort on the controller's [[abortController]]
    // with the reason (its listeners run before the sink's abort()).
    if abort_controller != 0 {
        js_abort_controller_abort_reason(
            js_nanbox_get_pointer(held_controller.get_nanbox_f64()) as *mut ObjectHeader,
            held_reason.get_nanbox_f64(),
        );
    }
    if transform::transform_abort_waits(id) {
        with_ws(WsRef(id), |s| {
            s.pending_error = Some(held_reason.get_nanbox_u64());
            s.transform_pending_abort = Some(held_promise.get_raw_mut_ptr());
        });
        return held_promise.get_raw_mut_ptr();
    }
    let reason = held_reason.get_nanbox_f64();
    let cb = held_cb.get_raw_mut_ptr::<ClosureHeader>() as i64;
    let called = if cb != 0 {
        Some(try_call_stream_action(cb, reason))
    } else {
        None
    };
    // Adopting the action and every settle below can run JS: each value is
    // read back from its root where it is used.
    let action = match called {
        Some(Ok(result)) => stream_action_promise(result).map(|a| scope.root_raw_mut_ptr(a)),
        Some(Err(error)) => {
            js_promise_reject(held_promise.get_raw_mut_ptr(), f64::from_bits(error));
            None
        }
        None => None,
    };
    // [[AbortSteps]]: the abort algorithm ran, ClearAlgorithms. On a
    // TransformStream's writable side this is the sink abort algorithm
    // (abort, readable cancel, terminate), which clears the transformer too.
    writable_clear_algorithms(id);
    transform_clear_algorithms(id);
    transform::transform_abort_readable(id, held_reason.get_nanbox_f64());
    if !closed_p.is_null() {
        js_promise_reject(held_closed.get_raw_mut_ptr(), held_reason.get_nanbox_f64());
    }
    if !close_request.is_null() {
        js_promise_reject(
            held_close_request.get_raw_mut_ptr(),
            held_reason.get_nanbox_f64(),
        );
    }
    // #5437: writable stream aborted (terminal Errored) — drop expandos.
    super::expando::stream_expando_clear(id);
    super::idalloc::retire_writable_terminal(id);
    if perry_runtime::promise::js_promise_state(held_promise.get_raw_mut_ptr()) == 0 {
        if let Some(action) = action {
            settle_stream_action_promise(
                held_promise.get_raw_mut_ptr(),
                &[action.get_raw_mut_ptr()],
            );
        } else {
            js_promise_resolve(
                held_promise.get_raw_mut_ptr(),
                f64::from_bits(TAG_UNDEFINED),
            );
        }
    }
    held_promise.get_raw_mut_ptr()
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
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::Backpressure);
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

extern "C" fn writable_write_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe {
        let stream_id = writable_capture_usize(closure, 0);
        let write_promise = writable_capture_promise(closure, 1);
        finish_writable_write_success(stream_id, write_promise);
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
        let write_promise = writable_capture_promise(closure, 1);
        finish_writable_write_error(stream_id, write_promise, reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

unsafe fn attach_writable_write_handlers(
    stream_id: usize,
    write_promise: *mut Promise,
    sink_promise: *mut Promise,
) {
    attach_writable_handlers(
        stream_id,
        write_promise,
        sink_promise,
        perry_runtime::fn_info!(writable_write_fulfilled, 1; with_declared(1)),
        perry_runtime::fn_info!(writable_write_rejected, 1; with_declared(1)),
    );
}

unsafe fn attach_writable_handlers(
    stream_id: usize,
    request: *mut Promise,
    sink: *mut Promise,
    fulfilled: *const perry_runtime::closure::JsFunctionInfo,
    rejected: *const perry_runtime::closure::JsFunctionInfo,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let request = scope.root_raw_mut_ptr(request);
    let sink = scope.root_raw_mut_ptr(sink);
    let handler = |info| {
        let cb = perry_runtime::closure::js_closure_alloc(info, 2);
        perry_runtime::closure::js_closure_set_capture_ptr(
            cb,
            0,
            (stream_id as f64).to_bits() as i64,
        );
        perry_runtime::closure::closure_set_capture_ref(
            cb,
            1,
            request.get_raw_mut_ptr::<Promise>() as i64,
        );
        cb
    };
    let fulfilled = scope.root_raw_mut_ptr(handler(fulfilled));
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::SecondHandler);
    let rejected = handler(rejected);
    let _ = perry_runtime::promise::js_promise_then(
        sink.get_raw_mut_ptr(),
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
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
    attach_writable_handlers(
        stream_id,
        close_promise,
        sink_promise,
        perry_runtime::fn_info!(writable_close_fulfilled, 1; with_declared(1)),
        perry_runtime::fn_info!(writable_close_rejected, 1; with_declared(1)),
    );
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
    writable_clear_algorithms(stream_id);
    let result = match result {
        Ok(result) => result,
        Err(reason) => {
            finish_writable_close_error(
                stream_id,
                held_close.get_raw_mut_ptr(),
                f64::from_bits(reason),
            );
            return;
        }
    };
    let sink_promise = perry_runtime::promise::js_promise_resolved(result);
    let close_promise = held_close.get_raw_mut_ptr();
    if !sink_promise.is_null() {
        attach_writable_close_handlers(stream_id, close_promise, sink_promise);
        return;
    }
    finish_writable_close_success(stream_id, close_promise);
}

pub(super) unsafe fn finish_writable_close_success(stream_id: usize, promise: *mut Promise) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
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
    let closed = scope.root_raw_mut_ptr(closed);
    let ready = scope.root_raw_mut_ptr(ready);
    if !promise.is_null() {
        js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
    }
    let ready = ready.get_raw_mut_ptr::<Promise>();
    if !ready.is_null() {
        js_promise_resolve(ready, f64::from_bits(TAG_UNDEFINED));
    }
    let closed = closed.get_raw_mut_ptr::<Promise>();
    if !closed.is_null() {
        js_promise_resolve(closed, f64::from_bits(TAG_UNDEFINED));
    }
    // #5437: writable stream reached its terminal Closed state — drop expandos.
    super::expando::stream_expando_clear(stream_id);
    super::idalloc::retire_writable_terminal(stream_id);
}

unsafe fn finish_writable_close_error(stream_id: usize, promise: *mut Promise, reason: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason_root = scope.root_nanbox_f64(reason);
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
    let promises = [promise, ready, closed].map(|p| scope.root_raw_mut_ptr(p));
    reject_all(&promises, &reason_root);
    // #5437: writable stream reached its terminal Errored state — drop expandos.
    super::expando::stream_expando_clear(stream_id);
    super::idalloc::retire_writable_terminal(stream_id);
}

/// Reject each promise that is not null. A settle can move the next one, so
/// all of them and the reason are roots.
unsafe fn reject_all(
    promises: &[perry_runtime::gc::RuntimeHandle<'_>],
    reason: &perry_runtime::gc::RuntimeHandle<'_>,
) {
    for promise in promises {
        let promise = promise.get_raw_mut_ptr::<Promise>();
        if !promise.is_null() {
            js_promise_reject(promise, reason.get_nanbox_f64());
        }
    }
}

unsafe fn run_writable_write(stream_id: usize, cb: i64, chunk: f64, promise: *mut Promise) {
    if cb == 0 {
        finish_writable_write_success(stream_id, promise);
        return;
    }
    // The sink's write() is JS: a collection at one of its safepoints may move
    // the write request promise, so the frame roots it across the call.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held_promise = scope.root_raw_mut_ptr(promise);
    let called = try_call_writable_write(stream_id, cb, chunk);
    let result = match called {
        Ok(result) => result,
        Err(reason) => {
            finish_writable_write_error(
                stream_id,
                held_promise.get_raw_mut_ptr(),
                f64::from_bits(reason),
            );
            return;
        }
    };
    let sink_promise = perry_runtime::promise::js_promise_resolved(result);
    let promise = held_promise.get_raw_mut_ptr();
    if !sink_promise.is_null() {
        attach_writable_write_handlers(stream_id, promise, sink_promise);
        return;
    }
    finish_writable_write_success(stream_id, promise);
}

pub(super) unsafe fn writable_stream_write(
    stream_id: usize,
    writer_id: usize,
    chunk: f64,
) -> *mut Promise {
    // The strategy's size(chunk) is user JS — run it before taking the
    // registry lock (it may re-enter the streams FFI). A collection inside it
    // may move the chunk: the frame roots it across the call, and the write
    // request promise is born after it.
    let size_cb = ws_rec(WsRef(stream_id))
        .as_deref()
        .map(|s| s.strategy_size_cb)
        .unwrap_or(0);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held_chunk = scope.root_nanbox_f64(chunk);
    let chunk_size = if size_cb != 0 {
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
        size
    } else {
        1.0
    };
    let promise = js_promise_new();
    let request = scope.root_raw_mut_ptr(promise);
    let mut start_write = false;
    let mut needs_pending_ready = false;
    // A refused write is rejected after the registry lock is released. The
    // TypeError and the reject allocate: a collection there moves the request,
    // so it is read back from its root and `promise` is never used again.
    let refused = match ws_rec(WsRef(stream_id)).as_deref_mut() {
        Some(s) if s.pending_error.is_some() => Some(s.pending_error),
        Some(s) if s.state == WritableState::Writable => {
            let before = writable_desired_size(s);
            start_write = !s.in_flight;
            if s.in_flight {
                s.write_queue
                    .push_back((held_chunk.get_nanbox_u64(), promise, chunk_size));
            } else {
                s.in_flight = true;
                s.in_flight_size = chunk_size;
            }
            let after = writable_desired_size(s);
            needs_pending_ready = before > 0.0 && after <= 0.0;
            None
        }
        Some(s) if s.state == WritableState::Errored => Some(Some(s.error_value)),
        _ => Some(None),
    };
    if let Some(error) = refused {
        let error = scope.root_nanbox_u64(match error {
            Some(error) => error,
            None => make_type_error_with_message("Stream is closed or closing"),
        });
        #[cfg(test)]
        super::pipe_gc::collect_at(super::pipe_gc::Point::RefusedWrite);
        js_promise_reject(request.get_raw_mut_ptr(), error.get_nanbox_f64());
        return request.get_raw_mut_ptr();
    }
    if needs_pending_ready {
        install_writable_backpressure_ready(stream_id, writer_id);
    }
    if start_write {
        let cb = with_ws(WsRef(stream_id), |s| s.write_cb).unwrap_or(0);
        run_writable_write(
            stream_id,
            cb,
            held_chunk.get_nanbox_f64(),
            request.get_raw_mut_ptr(),
        );
    }
    request.get_raw_mut_ptr()
}

unsafe fn finish_writable_write_success(stream_id: usize, promise: *mut Promise) {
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

    let scope = perry_runtime::gc::RuntimeHandleScope::new();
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
                            (scope.root_nanbox_u64(chunk), scope.root_raw_mut_ptr(p))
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

    // Resolving ready can re-enter through the pipe and run size() or
    // write(). Publish the next request as in flight before that happens.
    if !ready.is_null() {
        js_promise_resolve(ready, f64::from_bits(TAG_UNDEFINED));
    }
    if let Some((chunk, queued_promise)) = next {
        let cb = with_ws(WsRef(stream_id), |s| s.write_cb).unwrap_or(0);
        run_writable_write(
            stream_id,
            cb,
            chunk.get_nanbox_f64(),
            queued_promise.get_raw_mut_ptr(),
        );
    } else if close_now {
        finish_writable_close(stream_id);
    }
}

/// `promise` (the settled write, when any) rejects with `reason`; the stream
/// errors with its first stored error: a pending `controller.error(e)`, an
/// earlier `abort(reason)`, else `reason` (WritableStreamDealWithRejection).
pub(super) unsafe fn finish_writable_write_error(
    stream_id: usize,
    promise: *mut Promise,
    reason: f64,
) {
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

    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream_error = scope.root_nanbox_f64(stream_error);
    let promises: Vec<_> = queued
        .into_iter()
        .chain([ready, close_request, closed])
        .map(|p| scope.root_raw_mut_ptr(p))
        .collect();
    if !promise.is_null() {
        js_promise_reject(promise, reason);
    }
    reject_all(&promises, &stream_error);
    super::idalloc::retire_writable_terminal(stream_id);
}

/// The stream `writer_id` holds the lock of. The registry's guard ends here:
/// the refusal allocates, and the root scan takes the same lock.
fn writer_stream(writer_id: usize) -> Option<usize> {
    writer_rec(WriterRef(writer_id))
        .as_deref()
        .and_then(|w| w.locked.then_some(w.stream_handle))
}

/// The answer of an operation on a released writer.
unsafe fn writer_released() -> *mut Promise {
    rejected_type_error_with_code(
        "Invalid state: Writer is not bound to a WritableStream",
        "ERR_INVALID_STATE",
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_write(writer_handle: f64, chunk: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    let Some(stream_id) = writer_stream(writer_id) else {
        return writer_released();
    };
    if transform_of_writable(WsRef(stream_id)).is_some() {
        return transform_write(stream_id, chunk);
    }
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
    let Some(stream_id) = writer_stream(writer_id) else {
        return writer_released();
    };
    if transform_of_writable(WsRef(stream_id)).is_some() {
        return transform_close(stream_id);
    }
    js_writable_stream_close(stream_value(stream_id))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writer_abort(writer_handle: f64, reason: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    let Some(stream_id) = writer_stream(writer_id) else {
        return writer_released();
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
        // A second release leaves the next writer's lock alone.
        if s.writer_handle == Some(writer_id) {
            s.writer_handle = None;
        }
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
