// ─────────────────────────────────────────────────────────────────────
// WritableStream FFI
// ─────────────────────────────────────────────────────────────────────

use super::*;

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writable_stream_new(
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
pub(crate) unsafe extern "C" fn js_writable_stream_new_with_sink_type(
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
    let no_receiver = scope.root_nanbox_u64(TAG_UNDEFINED);
    start_writable(no_receiver, callbacks, hwm, size)
}

/// `sink` is the receiver of every callback (undefined when the caller split a
/// literal whose callbacks use none).
unsafe fn start_writable(
    sink: perry_runtime::gc::RuntimeHandle<'_>,
    [start, write, close, abort]: [perry_runtime::gc::RuntimeHandle<'_>; 4],
    hwm: f64,
    size: perry_runtime::gc::RuntimeHandle<'_>,
) -> f64 {
    let [write_cb, close_cb, abort_cb] = callback_closures(
        [write, close, abort],
        ["sink.write", "sink.close", "sink.abort"],
    );
    let id = alloc_writable_with_strategy(
        write_cb,
        close_cb,
        abort_cb,
        hwm,
        size.get_raw_mut_ptr::<ClosureHeader>() as i64,
    );
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let _pinned = idalloc::pin(&scope, id);
    with_ws(WsRef(id), |s| s.sink = sink.get_nanbox_u64());
    let start_cb = callback_closure(start.get_nanbox_f64(), "sink.start");
    let result = if start_cb != 0 {
        js_closure_call1(
            start_cb as *const ClosureHeader,
            JsThis::from_f64(sink.get_nanbox_f64()),
            state::writable_controller_value(id),
        )
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    if JSValue::from_bits(result.to_bits()).is_pointer() {
        react(
            algorithm_promise(|| result),
            WsRef(id).value(),
            perry_runtime::fn_info!(writable_started, 1; with_declared(1)),
            perry_runtime::fn_info!(writable_start_rejected, 1; with_declared(1)),
        );
    } else {
        queue_reaction(
            WsRef(id).value(),
            perry_runtime::fn_info!(writable_started, 1; with_declared(1)),
        );
    }
    stream_value(id)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writable_stream_new_from_sink_object(
    sink: f64,
    hwm: f64,
) -> f64 {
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
    start_writable(sink, callbacks, hwm, size)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_writable_stream_throw_invalid_sink() -> f64 {
    unsafe { throw_invalid_arg_type("The \"sink\" argument must be of type object") }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writable_stream_get_writer(stream_handle: f64) -> f64 {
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
    // An owed handle trace runs here: the id is minted under the table's lock.
    idalloc::birth_point();
    let writer = with_ws(w, |s| {
        if s.writer_handle.is_some() {
            return Err(AcquireError::Locked);
        }
        let writer = WriterRef(next_stream_id());
        s.writer_handle = Some(writer.0);
        Ok(writer)
    })
    .unwrap_or(Err(AcquireError::Missing))?;
    insert_writer(writer, WriterData::new(w.0));
    Ok(writer)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writable_stream_locked(stream_handle: f64) -> f64 {
    let id = stream_id(stream_handle);
    let locked = with_ws(WsRef(id), |s| s.writer_handle.is_some()).unwrap_or(false);
    f64::from_bits(if locked { TAG_TRUE } else { TAG_FALSE })
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writable_stream_close(stream_handle: f64) -> *mut Promise {
    let id = stream_id(stream_handle);
    let refused = with_ws(WsRef(id), |s| {
        if s.writer_handle.is_some() {
            Some("Invalid state: WritableStream is locked")
        } else if s.close_requested() {
            Some("Invalid state: Failure closing WritableStream")
        } else {
            None
        }
    });
    match refused.flatten() {
        Some(message) => rejected_type_error_with_code(message, "ERR_INVALID_STATE"),
        None => writable_close(id),
    }
}

/// WritableStreamClose, for a stream with no close requested yet.
unsafe fn writable_close(stream_id: usize) -> *mut Promise {
    let ended = with_ws(WsRef(stream_id), |s| {
        matches!(s.state, WritableState::Closed | WritableState::Errored)
    });
    if ended != Some(false) {
        return rejected_type_error_with_code(STREAM_CLOSED, "ERR_INVALID_STATE");
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(js_promise_new());
    let release_ready = with_ws(WsRef(stream_id), |s| {
        s.close_request = promise.get_raw_mut_ptr();
        s.backpressure && s.state == WritableState::Writable
    });
    if release_ready == Some(true) {
        settle_ready(stream_id);
    }
    advance_queue(stream_id);
    promise.get_raw_mut_ptr()
}

/// WritableStreamDefaultWriterCloseWithErrorPropagation: the close of a pipe.
pub(super) unsafe fn writable_close_propagating(stream_id: usize) -> *mut Promise {
    let (done, error) = with_ws(WsRef(stream_id), |s| {
        (
            s.close_requested() || s.state == WritableState::Closed,
            (s.state == WritableState::Errored).then_some(s.error_value),
        )
    })
    .unwrap_or((true, None));
    match error {
        _ if done => perry_runtime::promise::js_promise_resolved(f64::from_bits(TAG_UNDEFINED)),
        Some(error) => js_promise_rejected(f64::from_bits(error)),
        None => writable_close(stream_id),
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writable_stream_abort(
    stream_handle: f64,
    reason: f64,
) -> *mut Promise {
    js_writable_stream_abort_inner(stream_handle, reason, false)
}

/// WritableStreamAbort. The stream errors once the operation in flight
/// settled, and the answer waits for the sink's `abort()` after it.
pub(super) unsafe fn js_writable_stream_abort_inner(
    stream_handle: f64,
    reason: f64,
    allow_locked: bool,
) -> *mut Promise {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let id = stream_id(stream_handle);
    let _pinned = idalloc::pin(&scope, id);
    if !allow_locked && with_ws(WsRef(id), |s| s.writer_handle.is_some()) == Some(true) {
        return rejected_type_error_with_code(
            "Invalid state: WritableStream is locked",
            "ERR_INVALID_STATE",
        );
    }
    let ended = || {
        with_ws(WsRef(id), |s| {
            matches!(s.state, WritableState::Closed | WritableState::Errored)
        }) != Some(false)
    };
    if ended() {
        return perry_runtime::promise::js_promise_resolved(f64::from_bits(TAG_UNDEFINED));
    }
    // The signal's listeners run before the sink's abort(), and can end the
    // stream themselves.
    let controller = with_ws(WsRef(id), |s| {
        s.abort_reason.get_or_insert(reason.get_nanbox_u64());
        s.abort_controller
    });
    if let Some(controller) = controller.filter(|&controller| controller != 0) {
        js_abort_controller_abort_reason(
            js_nanbox_get_pointer(f64::from_bits(controller)) as *mut ObjectHeader,
            reason.get_nanbox_f64(),
        );
    }
    if ended() {
        return perry_runtime::promise::js_promise_resolved(f64::from_bits(TAG_UNDEFINED));
    }
    if let Some(waiting) = with_ws(WsRef(id), |s| s.pending_abort.as_ref().map(|a| a.promise))
        && let Some(promise) = waiting
    {
        return promise;
    }
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::PromiseBirth);
    let promise = scope.root_raw_mut_ptr(js_promise_new());
    let was_already_erroring = with_ws(WsRef(id), |s| {
        let was_already_erroring = s.state == WritableState::Erroring;
        s.pending_abort = Some(state::PendingAbort {
            promise: promise.get_raw_mut_ptr(),
            reason: reason.get_nanbox_u64(),
            was_already_erroring,
        });
        was_already_erroring
    });
    if was_already_erroring == Some(false) {
        start_erroring(id, reason.get_nanbox_f64());
    }
    promise.get_raw_mut_ptr()
}

unsafe extern "C" {
    fn js_abort_controller_new() -> *mut ObjectHeader;
    fn js_abort_controller_signal(controller: *mut ObjectHeader) -> *mut ObjectHeader;
    fn js_abort_controller_abort_reason(controller: *mut ObjectHeader, reason: f64);
}

// ─────────────────────────────────────────────────────────────────────
// WritableStreamDefaultController FFI
// ─────────────────────────────────────────────────────────────────────

/// `controller.error(e)` (WritableStreamDefaultControllerErrorIfNeeded).
pub(crate) unsafe fn writable_controller_error(stream_id: usize, error: f64) -> f64 {
    if with_ws(WsRef(stream_id), |s| s.state == WritableState::Writable) == Some(true) {
        writable_clear_algorithms(stream_id);
        start_erroring(stream_id, error);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `controller.signal`: the controller's [[abortController]]'s signal, born
/// on first read (aborted already when `abort()` came first).
pub(crate) unsafe fn writable_controller_signal(stream_id: usize) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let Some(existing) = with_ws(WsRef(stream_id), |s| s.abort_controller) else {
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
        let reason = with_ws(WsRef(stream_id), |s| {
            s.abort_controller = held.get_nanbox_u64();
            s.abort_reason
        });
        if let Some(reason) = reason.flatten() {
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
// Reactions
// ─────────────────────────────────────────────────────────────────────

/// A closure over one traced value.
fn capturing(info: *const JsFunctionInfo, value: f64) -> *mut ClosureHeader {
    super::reader::closure_capture_value(info, value)
}

/// Run `fulfilled` or `rejected`, which capture `value`, once `promise` settles.
pub(super) unsafe fn react(
    promise: *mut Promise,
    value: f64,
    fulfilled: *const JsFunctionInfo,
    rejected: *const JsFunctionInfo,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(promise);
    let value = scope.root_nanbox_f64(value);
    let fulfilled = scope.root_raw_mut_ptr(capturing(fulfilled, value.get_nanbox_f64()));
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::SecondHandler);
    let rejected = capturing(rejected, value.get_nanbox_f64());
    js_promise_then(
        promise.get_raw_mut_ptr(),
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
}

/// Run a reaction that captures `value` in the next microtask.
pub(super) unsafe fn queue_reaction(value: f64, info: *const JsFunctionInfo) {
    perry_runtime::builtins::js_queue_microtask(capturing(info, value) as i64);
}

/// The promise of an algorithm that Node wraps in an async function: a throw
/// rejects it, and a returned promise is adopted.
pub(super) unsafe fn algorithm_promise(algorithm: impl FnOnce() -> f64) -> *mut Promise {
    match perry_runtime::exception::js_call_catching(|| {
        box_promise(perry_runtime::promise::async_step::js_async_fn_result(
            algorithm(),
        ))
    }) {
        Ok(promise) => js_nanbox_get_pointer(promise) as *mut Promise,
        Err(error) => js_promise_rejected(error),
    }
}

/// Settle an operation whose algorithm gave `result` with one of `reactions`:
/// a value that is no object fulfills it in the next microtask.
pub(super) unsafe fn settle_with(
    result: Result<f64, f64>,
    reactions: impl FnOnce() -> [*mut ClosureHeader; 2],
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let result = result
        .map(|value| scope.root_nanbox_f64(value))
        .map_err(|error| scope.root_nanbox_f64(error));
    let [fulfilled, rejected] = reactions().map(|cb| scope.root_raw_mut_ptr(cb));
    let promise = match result {
        Ok(value) => {
            let value = value.get_nanbox_f64();
            if !JSValue::from_bits(value.to_bits()).is_pointer() {
                perry_runtime::builtins::js_queue_microtask(
                    fulfilled.get_raw_mut_ptr::<ClosureHeader>() as i64,
                );
                return;
            }
            perry_runtime::promise::async_step::js_promise_resolved_catching(value)
                .unwrap_or_else(js_promise_rejected)
        }
        Err(error) => js_promise_rejected(error.get_nanbox_f64()),
    };
    js_promise_then(
        promise,
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected.get_raw_mut_ptr::<ClosureHeader>(),
    );
}

/// The stream's two write reactions, made once: they capture the stream alone,
/// and one write is in flight at a time.
pub(super) unsafe fn write_reactions(stream_id: usize) -> [*mut ClosureHeader; 2] {
    let made = with_ws(WsRef(stream_id), |s| s.write_reactions).unwrap_or_default();
    if made[0] != 0 {
        return made.map(|cb| cb as *mut ClosureHeader);
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let fulfilled = scope.root_raw_mut_ptr(capturing(
        perry_runtime::fn_info!(writable_write_fulfilled, 1; with_declared(1)),
        stream_value(stream_id),
    ));
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::SecondHandler);
    let rejected = capturing(
        perry_runtime::fn_info!(writable_write_rejected, 1; with_declared(1)),
        stream_value(stream_id),
    );
    let made = [fulfilled.get_raw_mut_ptr(), rejected];
    with_ws(WsRef(stream_id), |s| {
        s.write_reactions = made.map(|cb| cb as i64)
    });
    made
}

extern "C" fn writable_started(closure: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    unsafe { writable_start_settled(captured_stream(closure, 0), None) };
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn writable_start_rejected(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    unsafe { writable_start_settled(captured_stream(closure, 0), Some(error)) };
    f64::from_bits(TAG_UNDEFINED)
}

/// `start()` settled: the first write may run, or the stream errors.
pub(super) unsafe fn writable_start_settled(stream_id: usize, error: Option<f64>) {
    with_ws(WsRef(stream_id), |s| s.started = true);
    match error {
        None => advance_queue(stream_id),
        Some(error) => deal_with_rejection(stream_id, error),
    }
}

extern "C" fn writable_write_fulfilled(
    closure: *const ClosureHeader,
    _this: JsThis,
    _value: f64,
) -> f64 {
    let stream_id = captured_stream(closure, 0);
    let written = with_ws(WsRef(stream_id), |s| {
        let request = std::mem::take(&mut s.in_flight);
        s.queue_total_size = (s.queue_total_size - s.in_flight_size).max(0.0);
        s.in_flight_size = 0.0;
        request
    });
    if let Some(request) = written.filter(|request| !request.is_null()) {
        js_promise_resolve(request, f64::from_bits(TAG_UNDEFINED));
        unsafe {
            update_backpressure(stream_id);
            advance_queue(stream_id);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn writable_write_rejected(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    unsafe { write_failed(captured_stream(closure, 0), error) };
    f64::from_bits(TAG_UNDEFINED)
}

/// WritableStreamFinishInFlightWriteWithError.
pub(super) unsafe fn write_failed(stream_id: usize, error: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let request = with_ws(WsRef(stream_id), |s| {
        if s.state == WritableState::Writable {
            s.clear_algorithms();
        }
        s.in_flight_size = 0.0;
        std::mem::take(&mut s.in_flight)
    });
    if let Some(request) = request.filter(|request| !request.is_null()) {
        js_promise_reject(request, error.get_nanbox_f64());
        deal_with_rejection(stream_id, error.get_nanbox_f64());
    }
}

extern "C" fn writable_close_fulfilled(
    closure: *const ClosureHeader,
    _this: JsThis,
    _value: f64,
) -> f64 {
    let stream_id = captured_stream(closure, 0);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let undefined = f64::from_bits(TAG_UNDEFINED);
    // A close that succeeds wins over the error that waited for it.
    let settled = with_ws(WsRef(stream_id), |s| {
        s.state = WritableState::Closed;
        s.error_value = TAG_UNDEFINED;
        s.close_in_flight = false;
        let close = std::mem::take(&mut s.close_request);
        [
            close,
            s.pending_abort
                .take()
                .map_or(std::ptr::null_mut(), |abort| abort.promise),
            writer_promise(s, |w| w.closed_promise),
        ]
        .map(|promise| scope.root_raw_mut_ptr(promise))
    });
    for promise in settled.iter().flatten() {
        let promise = promise.get_raw_mut_ptr::<Promise>();
        if !promise.is_null() {
            js_promise_resolve(promise, undefined);
        }
    }
    super::expando::stream_expando_clear(stream_id);
    undefined
}

extern "C" fn writable_close_rejected(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    let stream_id = captured_stream(closure, 0);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let failed = with_ws(WsRef(stream_id), |s| {
        s.close_in_flight = false;
        [
            std::mem::take(&mut s.close_request),
            s.pending_abort
                .take()
                .map_or(std::ptr::null_mut(), |abort| abort.promise),
        ]
        .map(|promise| scope.root_raw_mut_ptr(promise))
    });
    unsafe {
        reject_all(failed.as_ref().map_or(&[], |all| &all[..]), &error);
        deal_with_rejection(stream_id, error.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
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

// ─────────────────────────────────────────────────────────────────────
// The queue
// ─────────────────────────────────────────────────────────────────────

/// A promise of the stream's writer; null when nothing asked for it.
fn writer_promise(
    s: &WritableStreamData,
    get: impl FnOnce(&WriterData) -> *mut Promise,
) -> *mut Promise {
    s.writer_handle
        .and_then(|writer| writer_rec(WriterRef(writer)).as_deref().map(get))
        .unwrap_or_default()
}

/// Resolve the writer's `ready`. The pump of a pipe hooks it and writes at
/// once, so the caller has published the stream's new state.
unsafe fn settle_ready(stream_id: usize) {
    let ready = with_ws(WsRef(stream_id), |s| writer_promise(s, |w| w.ready_promise));
    if let Some(ready) = ready.filter(|ready| !ready.is_null()) {
        js_promise_resolve(ready, f64::from_bits(TAG_UNDEFINED));
    }
}

/// WritableStreamUpdateBackpressure, for a stream that still takes writes.
unsafe fn update_backpressure(stream_id: usize) {
    let released = with_ws(WsRef(stream_id), |s| {
        if s.state != WritableState::Writable || s.close_requested() {
            return false;
        }
        let backpressure = s.desired_size() <= 0.0;
        if std::mem::replace(&mut s.backpressure, backpressure) == backpressure {
            return false;
        }
        if backpressure {
            // The next read of `ready` makes the promise of this wait.
            if let Some(writer) = s.writer_handle {
                with_writer(WriterRef(writer), |w| {
                    w.ready_promise = std::ptr::null_mut()
                });
            }
        }
        !backpressure
    });
    if released == Some(true) {
        settle_ready(stream_id);
    }
}

enum Step {
    FinishErroring,
    Write(u64),
    Close,
}

/// WritableStreamDefaultControllerAdvanceQueueIfNeeded: start the next
/// operation when none is in flight.
unsafe fn advance_queue(stream_id: usize) {
    let step = with_ws(WsRef(stream_id), |s| {
        if !s.started || s.has_in_flight() {
            return None;
        }
        match s.state {
            WritableState::Erroring => return Some(Step::FinishErroring),
            WritableState::Writable => {}
            WritableState::Closed | WritableState::Errored => return None,
        }
        if let Some((chunk, request, size)) = s.write_queue.pop_front() {
            s.in_flight = request;
            s.in_flight_size = size;
            return Some(Step::Write(chunk));
        }
        s.close_in_flight = s.close_requested();
        s.close_in_flight.then_some(Step::Close)
    });
    match step.flatten() {
        Some(Step::FinishErroring) => finish_erroring(stream_id),
        Some(Step::Write(chunk)) => process_write(stream_id, f64::from_bits(chunk)),
        Some(Step::Close) => process_close(stream_id),
        None => {}
    }
}

unsafe fn process_write(stream_id: usize, chunk: f64) {
    let Some((cb, sink, transform)) = with_ws(WsRef(stream_id), |s| {
        (s.write_cb, s.sink, s.owner_transform)
    }) else {
        return;
    };
    if let Some(transform) = transform {
        transform::sink_write(TsRef(transform), stream_id, chunk);
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let _pinned = idalloc::pin(&scope, stream_id);
    let result = if cb == 0 {
        Ok(f64::from_bits(TAG_UNDEFINED))
    } else {
        perry_runtime::exception::js_call_catching(|| {
            js_closure_call2(
                cb as *const ClosureHeader,
                JsThis::from_f64(f64::from_bits(sink)),
                chunk,
                state::writable_controller_value(stream_id),
            )
        })
    };
    settle_with(result, || write_reactions(stream_id));
}

unsafe fn process_close(stream_id: usize) {
    let Some((cb, sink, transform)) = with_ws(WsRef(stream_id), |s| {
        (s.close_cb, s.sink, s.owner_transform)
    }) else {
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let _pinned = idalloc::pin(&scope, stream_id);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let promise = match transform {
        Some(transform) => transform::sink_close(TsRef(transform)),
        None if cb == 0 => perry_runtime::promise::js_promise_resolved(undefined),
        None => algorithm_promise(|| {
            js_closure_call0(
                cb as *const ClosureHeader,
                JsThis::from_f64(f64::from_bits(sink)),
            )
        }),
    };
    writable_clear_algorithms(stream_id);
    react(
        promise,
        stream_value(stream_id),
        perry_runtime::fn_info!(writable_close_fulfilled, 1; with_declared(1)),
        perry_runtime::fn_info!(writable_close_rejected, 1; with_declared(1)),
    );
}

// ─────────────────────────────────────────────────────────────────────
// Erroring
// ─────────────────────────────────────────────────────────────────────

/// WritableStreamStartErroring: writes fail with `reason` from here on; the
/// stream finishes erroring once nothing is in flight.
unsafe fn start_erroring(stream_id: usize, reason: f64) {
    let started = with_ws(WsRef(stream_id), |s| {
        s.state = WritableState::Erroring;
        s.error_value = reason.to_bits();
        let ready = writer_promise(s, |w| w.ready_promise);
        // A `ready` that settled gives way to one rejected with the error.
        if let Some(writer) = s.writer_handle {
            with_writer(WriterRef(writer), |w| {
                if ready.is_null() || js_promise_state(ready) != 0 {
                    w.ready_promise = std::ptr::null_mut();
                }
            });
        }
        (ready, s.started && !s.has_in_flight())
    });
    let Some((ready, finish)) = started else {
        return;
    };
    if !ready.is_null() && js_promise_state(ready) == 0 {
        js_promise_reject(ready, reason);
    }
    if finish {
        finish_erroring(stream_id);
    }
}

/// WritableStreamDealWithRejection.
unsafe fn deal_with_rejection(stream_id: usize, error: f64) {
    match with_ws(WsRef(stream_id), |s| s.state) {
        Some(WritableState::Writable) => start_erroring(stream_id, error),
        Some(WritableState::Erroring) => finish_erroring(stream_id),
        _ => {}
    }
}

/// WritableStreamFinishErroring: the queued writes fail, then the sink's
/// `abort()` runs for an abort that waited, then the close and `closed` fail.
unsafe fn finish_erroring(stream_id: usize) {
    with_ws(WsRef(stream_id), |s| {
        s.state = WritableState::Errored;
        s.queue_total_size = 0.0;
    });
    while let Some((request, error)) = with_ws(WsRef(stream_id), |s| {
        s.write_queue
            .pop_front()
            .map(|(_, request, _)| (request, s.error_value))
    })
    .flatten()
    {
        js_promise_reject(request, f64::from_bits(error));
    }
    let Some(abort) = with_ws(WsRef(stream_id), |s| s.pending_abort.take()).flatten() else {
        reject_close_and_closed(stream_id);
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let _pinned = idalloc::pin(&scope, stream_id);
    let answer = scope.root_raw_mut_ptr(abort.promise);
    if abort.was_already_erroring {
        let error = with_ws(WsRef(stream_id), |s| s.error_value).unwrap_or(TAG_UNDEFINED);
        js_promise_reject(answer.get_raw_mut_ptr(), f64::from_bits(error));
        reject_close_and_closed(stream_id);
        return;
    }
    let Some((cb, sink, transform)) = with_ws(WsRef(stream_id), |s| {
        s.abort_running = true;
        (s.abort_cb, s.sink, s.owner_transform)
    }) else {
        return;
    };
    let reason = f64::from_bits(abort.reason);
    let action = match transform {
        Some(transform) => transform::sink_abort(TsRef(transform), reason),
        None if cb == 0 => {
            perry_runtime::promise::js_promise_resolved(f64::from_bits(TAG_UNDEFINED))
        }
        None => algorithm_promise(|| {
            js_closure_call1(
                cb as *const ClosureHeader,
                JsThis::from_f64(f64::from_bits(sink)),
                reason,
            )
        }),
    };
    let action = scope.root_raw_mut_ptr(action);
    writable_clear_algorithms(stream_id);
    let handler = |info| {
        let cb = js_closure_alloc(info, 2);
        capture_stream(cb, 0, stream_id);
        perry_runtime::closure::closure_set_capture_ref(
            cb,
            1,
            answer.get_raw_mut_ptr::<Promise>() as i64,
        );
        cb
    };
    let fulfilled = scope.root_raw_mut_ptr(handler(
        perry_runtime::fn_info!(writable_abort_fulfilled, 1; with_declared(1)),
    ));
    let rejected = handler(perry_runtime::fn_info!(writable_abort_rejected, 1; with_declared(1)));
    js_promise_then(
        action.get_raw_mut_ptr(),
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
}

extern "C" fn writable_abort_fulfilled(
    closure: *const ClosureHeader,
    _this: JsThis,
    _value: f64,
) -> f64 {
    let answer = perry_runtime::closure::closure_capture_ref(closure, 1) as *mut Promise;
    let stream_id = captured_stream(closure, 0);
    js_promise_resolve(answer, f64::from_bits(TAG_UNDEFINED));
    unsafe { reject_close_and_closed(stream_id) };
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn writable_abort_rejected(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    let answer = perry_runtime::closure::closure_capture_ref(closure, 1) as *mut Promise;
    let stream_id = captured_stream(closure, 0);
    js_promise_reject(answer, error);
    unsafe { reject_close_and_closed(stream_id) };
    f64::from_bits(TAG_UNDEFINED)
}

/// WritableStreamRejectCloseAndClosedPromiseIfNeeded: the last step of an
/// errored stream.
unsafe fn reject_close_and_closed(stream_id: usize) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let settled = with_ws(WsRef(stream_id), |s| {
        s.abort_running = false;
        let close = std::mem::take(&mut s.close_request);
        (
            [close, writer_promise(s, |w| w.closed_promise)]
                .map(|promise| scope.root_raw_mut_ptr(promise)),
            scope.root_nanbox_u64(s.error_value),
        )
    });
    if let Some((promises, error)) = settled {
        reject_all(&promises, &error);
        writable_clear_algorithms(stream_id);
        super::expando::stream_expando_clear(stream_id);
    }
}

// ─────────────────────────────────────────────────────────────────────
// WritableStreamDefaultWriter FFI
// ─────────────────────────────────────────────────────────────────────

const STREAM_CLOSED: &str = "Invalid state: WritableStream is closed";
const WRITER_UNBOUND: &str = "Invalid state: Writer is not bound to a WritableStream";

/// The strategy's `size(chunk)`. A throw, or a size that is no length, errors
/// the stream: `Err` when the request must still queue behind that error.
unsafe fn chunk_size(stream_id: usize, chunk: f64) -> Result<f64, f64> {
    let size_cb = with_ws(WsRef(stream_id), |s| s.strategy_size_cb).unwrap_or(0);
    if size_cb == 0 {
        return Ok(1.0);
    }
    let size = perry_runtime::exception::js_call_catching(|| {
        JSValue::from_bits(
            js_closure_call1(
                size_cb as *const ClosureHeader,
                perry_runtime::closure::plain_call_receiver(),
                chunk,
            )
            .to_bits(),
        )
        .to_number()
    });
    match size {
        Ok(size) if size.is_nan() || size < 0.0 || size.is_infinite() => {
            let message = invalid_size_message(size);
            Err(stream_range_error_with_code(&message, "ERR_INVALID_ARG_VALUE").value())
        }
        Ok(size) => Ok(size),
        Err(error) => {
            writable_controller_error(stream_id, error);
            Ok(1.0)
        }
    }
}

/// WritableStreamDefaultWriterWrite.
pub(super) unsafe fn writable_stream_write(
    stream_id: usize,
    writer_id: usize,
    chunk: f64,
) -> *mut Promise {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(chunk);
    let _pinned = idalloc::pin(&scope, stream_id);
    let _writer = idalloc::pin(&scope, writer_id);
    let size =
        chunk_size(stream_id, chunk.get_nanbox_f64()).map_err(|error| scope.root_nanbox_f64(error));
    // size() can release the writer.
    if with_writer(WriterRef(writer_id), |w| !w.locked) == Some(true) {
        return rejected_type_error_with_code(
            "Invalid state: Mismatched WritableStreams",
            "ERR_INVALID_STATE",
        );
    }
    // The answer of a refusal allocates, and the root scan takes the lock the
    // state is read under.
    let refused = with_ws(WsRef(stream_id), |s| match s.state {
        WritableState::Errored => Some(Some(s.error_value)),
        WritableState::Closed => Some(None),
        _ if s.close_requested() => Some(None),
        WritableState::Erroring => Some(Some(s.error_value)),
        WritableState::Writable => None,
    });
    match refused.unwrap_or(Some(None)) {
        Some(Some(error)) => return js_promise_rejected(f64::from_bits(error)),
        Some(None) => return rejected_type_error_with_code(STREAM_CLOSED, "ERR_INVALID_STATE"),
        None => {}
    }
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::PromiseBirth);
    let promise = scope.root_raw_mut_ptr(js_promise_new());
    with_ws(WsRef(stream_id), |s| {
        let size = *size.as_ref().unwrap_or(&0.0);
        s.write_queue
            .push_back((chunk.get_nanbox_u64(), promise.get_raw_mut_ptr(), size));
        s.queue_total_size += size;
    });
    match size {
        Ok(_) => {
            update_backpressure(stream_id);
            advance_queue(stream_id);
        }
        Err(error) => {
            writable_controller_error(stream_id, error.get_nanbox_f64());
        }
    }
    promise.get_raw_mut_ptr()
}

/// True while a write should wait for the writer's `ready`.
pub(super) fn writable_has_backpressure(stream_id: usize) -> bool {
    with_ws(WsRef(stream_id), |s| {
        s.state == WritableState::Writable && !s.close_requested() && s.backpressure
    })
    .unwrap_or(false)
}

/// The stream `writer_id` holds the lock of. The registry's guard ends here:
/// the refusal allocates, and the root scan takes the same lock.
fn writer_stream(writer_id: usize) -> Option<usize> {
    with_writer(WriterRef(writer_id), |w| {
        w.locked.then_some(w.stream_handle)
    })
    .flatten()
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writer_write(writer_handle: f64, chunk: f64) -> *mut Promise {
    let writer_id = stream_id(writer_handle);
    match writer_stream(writer_id) {
        Some(stream_id) => writable_stream_write(stream_id, writer_id, chunk),
        None => rejected_type_error_with_code(WRITER_UNBOUND, "ERR_INVALID_STATE"),
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writer_desired_size(writer_handle: f64) -> f64 {
    let Some(stream_id) = writer_stream(stream_id(writer_handle)) else {
        throw_type_error_with_code(WRITER_UNBOUND, "ERR_INVALID_STATE");
    };
    with_ws(WsRef(stream_id), |s| match s.state {
        WritableState::Writable => s.desired_size(),
        WritableState::Closed => 0.0,
        WritableState::Erroring | WritableState::Errored => f64::from_bits(TAG_NULL),
    })
    .unwrap_or(0.0)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writer_close(writer_handle: f64) -> *mut Promise {
    let Some(stream_id) = writer_stream(stream_id(writer_handle)) else {
        return rejected_type_error_with_code(WRITER_UNBOUND, "ERR_INVALID_STATE");
    };
    if with_ws(WsRef(stream_id), |s| s.close_requested()) == Some(true) {
        return rejected_type_error_with_code(
            "Invalid state: Failure to close WritableStream",
            "ERR_INVALID_STATE",
        );
    }
    writable_close(stream_id)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writer_abort(writer_handle: f64, reason: f64) -> *mut Promise {
    match writer_stream(stream_id(writer_handle)) {
        Some(stream_id) => js_writable_stream_abort_inner(stream_value(stream_id), reason, true),
        None => rejected_type_error_with_code(WRITER_UNBOUND, "ERR_INVALID_STATE"),
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writer_release_lock(writer_handle: f64) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let writer_id = stream_id(writer_handle);
    let Some(stream_id) = writer_stream(writer_id) else {
        return undefined;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    // `ready` and `closed` reject; one that settled gives way to a rejected one.
    let waiting = with_writer(WriterRef(writer_id), |w| {
        w.locked = false;
        [&mut w.ready_promise, &mut w.closed_promise].map(|slot| {
            let pending = !slot.is_null() && js_promise_state(*slot) == 0;
            let promise = if pending { *slot } else { std::ptr::null_mut() };
            *slot = promise;
            scope.root_raw_mut_ptr(promise)
        })
    });
    with_ws(WsRef(stream_id), |s| s.writer_handle = None);
    if let Some(waiting) = waiting
        && waiting
            .iter()
            .any(|promise| !promise.get_raw_mut_ptr::<Promise>().is_null())
    {
        let error = scope.root_nanbox_u64(writer_released_error());
        reject_all(&waiting, &error);
    }
    super::expando::stream_expando_clear(writer_id);
    undefined
}

unsafe fn writer_released_error() -> u64 {
    make_type_error_with_code(
        "Invalid state: Writer has been released",
        "ERR_INVALID_STATE",
    )
}

enum Observed {
    Pending,
    Resolved,
    Rejected(Option<u64>),
}

/// The writer's promise in `slot`, made on first read in the state that
/// `observe` finds. A writer without its lock has a rejected one.
unsafe fn observed_promise(
    writer_id: usize,
    slot: fn(&mut WriterData) -> &mut *mut Promise,
    observe: fn(&WritableStreamData) -> Observed,
) -> *mut Promise {
    let writer = WriterRef(writer_id);
    let state = match with_writer(writer, |w| (*slot(w), w.locked, w.stream_handle)) {
        Some((made, ..)) if !made.is_null() => return made,
        Some((_, true, stream)) => {
            with_ws(WsRef(stream), |s| observe(s)).unwrap_or(Observed::Resolved)
        }
        Some((_, false, _)) => Observed::Rejected(None),
        None => Observed::Resolved,
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(match state {
        Observed::Pending | Observed::Resolved => internal_promise(),
        Observed::Rejected(error) => {
            let error = error.unwrap_or_else(|| writer_released_error());
            let promise = js_promise_rejected(f64::from_bits(error));
            js_promise_mark_internally_handled(promise);
            promise
        }
    });
    with_writer(writer, |w| *slot(w) = promise.get_raw_mut_ptr());
    if matches!(state, Observed::Resolved) {
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(TAG_UNDEFINED));
    }
    promise.get_raw_mut_ptr()
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writer_closed(writer_handle: f64) -> *mut Promise {
    observed_promise(
        stream_id(writer_handle),
        |w| &mut w.closed_promise,
        |s| match s.state {
            WritableState::Writable | WritableState::Erroring => Observed::Pending,
            WritableState::Closed => Observed::Resolved,
            WritableState::Errored if s.abort_running => Observed::Pending,
            WritableState::Errored => Observed::Rejected(Some(s.error_value)),
        },
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_writer_ready(writer_handle: f64) -> *mut Promise {
    observed_promise(
        stream_id(writer_handle),
        |w| &mut w.ready_promise,
        |s| match s.state {
            WritableState::Writable if s.backpressure && !s.close_requested() => Observed::Pending,
            WritableState::Writable | WritableState::Closed => Observed::Resolved,
            WritableState::Erroring | WritableState::Errored => {
                Observed::Rejected(Some(s.error_value))
            }
        },
    )
}
