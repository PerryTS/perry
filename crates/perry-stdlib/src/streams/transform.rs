// ─────────────────────────────────────────────────────────────────────
// TransformStream FFI
// ─────────────────────────────────────────────────────────────────────

use super::*;
use flate2::Compression;
use flate2::read::{
    DeflateDecoder, DeflateEncoder, GzDecoder, GzEncoder, ZlibDecoder, ZlibEncoder,
};
use std::io::Read;

/// `new TransformStream(transformer, writableStrategy, readableStrategy)`
/// (#4915): both strategy params accept a plain highWaterMark number, a
/// strategy object (`{ highWaterMark, size }`, e.g. a
/// ByteLengthQueuingStrategy), or undefined.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_transform_stream_new(
    start_bits: f64,
    transform_bits: f64,
    flush_bits: f64,
    writable_strategy: f64,
    readable_strategy: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let [start, transform, flush, no_transformer] =
        [start_bits, transform_bits, flush_bits, undefined].map(|bits| scope.root_nanbox_f64(bits));
    let writable = scope.root_nanbox_f64(writable_strategy);
    let readable = scope.root_nanbox_f64(readable_strategy);
    new_transform_stream(
        &scope,
        no_transformer.dup(),
        start,
        writable,
        readable,
        || [transform, flush, no_transformer],
    )
}

/// Node reads start, then the *readable* strategy (argument 3) before the
/// writable one (argument 2), then the remaining transformer members. Each
/// strategy reads highWaterMark before size, unlike a standalone stream.
unsafe fn new_transform_stream<'s>(
    scope: &'s perry_runtime::gc::RuntimeHandleScope,
    transformer: perry_runtime::gc::RuntimeHandle<'s>,
    start: perry_runtime::gc::RuntimeHandle<'s>,
    writable: perry_runtime::gc::RuntimeHandle<'s>,
    readable: perry_runtime::gc::RuntimeHandle<'s>,
    algorithms: impl FnOnce() -> [perry_runtime::gc::RuntimeHandle<'s>; 3],
) -> f64 {
    let (r_hwm, r_size) = if readable.get_nanbox_f64().to_bits() == TAG_UNDEFINED {
        (0.0, 0)
    } else {
        parse_strategy_value(readable.get_nanbox_f64())
    };
    let r_size = scope.root_raw_mut_ptr(r_size as *mut ClosureHeader);
    let (w_hwm, w_size) = parse_strategy_value(writable.get_nanbox_f64());
    let w_size = scope.root_raw_mut_ptr(w_size as *mut ClosureHeader);
    let callbacks = algorithms();
    let id = alloc_transform_stream(
        None,
        (w_hwm, w_size.get_raw_mut_ptr::<ClosureHeader>() as i64),
        (
            if r_hwm.is_nan() { 0.0 } else { r_hwm },
            r_size.get_raw_mut_ptr::<ClosureHeader>() as i64,
        ),
    );
    let [transform_cb, flush_cb, cancel_cb] = callback_closures(
        callbacks,
        [
            "transformer.transform",
            "transformer.flush",
            "transformer.cancel",
        ],
    );
    with_ts(id, |t| {
        t.transformer = transformer.get_nanbox_u64();
        t.transform_cb = transform_cb;
        t.flush_cb = flush_cb;
        t.cancel_cb = cancel_cb;
    });
    start_transform(
        id,
        transformer,
        present_callback_closure(start.get_nanbox_f64(), "transformer.start"),
    );
    id.value()
}

/// A TransformStream with no transformer, which has not started.
unsafe fn alloc_transform_stream(
    native: Option<NativeTransformKind>,
    (w_hwm, w_size_cb): (f64, i64),
    (r_hwm, r_size_cb): (f64, i64),
) -> TsRef {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let r_size = scope.root_raw_mut_ptr(r_size_cb as *mut ClosureHeader);
    ensure_gc_registered();
    let writable_id = alloc_writable_with_strategy(0, 0, 0, w_hwm, w_size_cb);
    // The readable side is born owned by the transform: its controller is a
    // TransformStreamDefaultController.
    let id = next_stream_id();
    let readable = alloc_readable_owned(
        0,
        0,
        0,
        r_hwm,
        false,
        r_size.get_raw_mut_ptr::<ClosureHeader>() as i64,
        Some(id),
    );
    with_ws(WsRef(writable_id), |s| s.owner_transform = Some(id));
    insert_ts(
        TsRef(id),
        TransformStreamData {
            props: Default::default(),
            readable: stream_value(readable).to_bits(),
            writable_handle: writable_id,
            transformer: TAG_UNDEFINED,
            transform_cb: 0,
            flush_cb: 0,
            cancel_cb: 0,
            cleared: false,
            native,
            backpressure: true,
            pull_pending: false,
            parked_chunk: None,
            finish: std::ptr::null_mut(),
            reactions: [0; 4],
            expando: Vec::new(),
            controller_expando: Vec::new(),
        },
    );
    TsRef(id)
}

/// Run `start(controller)`. Both sides adopt one start promise, made before
/// the call, and a throw leaves the constructor.
unsafe fn start_transform(
    t: TsRef,
    transformer: perry_runtime::gc::RuntimeHandle<'_>,
    start_cb: i64,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let start_cb = scope.root_raw_mut_ptr(start_cb as *mut ClosureHeader);
    let _pinned = idalloc::pin(&scope, t.0);
    let start = scope.root_raw_mut_ptr(js_promise_new());
    writable::react(
        perry_runtime::promise::async_step::js_async_fn_result(box_promise(
            start.get_raw_mut_ptr(),
        )),
        t.value(),
        perry_runtime::fn_info!(transform_started, 1; with_declared(1)),
        perry_runtime::fn_info!(transform_start_rejected, 1; with_declared(1)),
    );
    let mut result = f64::from_bits(TAG_UNDEFINED);
    if !start_cb.get_raw_mut_ptr::<ClosureHeader>().is_null() {
        result = js_closure_call1(
            start_cb.get_raw_mut_ptr(),
            JsThis::from_f64(transformer.get_nanbox_f64()),
            controller_value(readable_of(t)),
        );
    }
    if JSValue::from_bits(result.to_bits()).is_pointer() {
        let result = scope.root_raw_mut_ptr(writable::algorithm_promise(|| result));
        js_promise_resolve_with_promise(start.get_raw_mut_ptr(), result.get_raw_mut_ptr());
    } else {
        js_promise_resolve(start.get_raw_mut_ptr(), f64::from_bits(TAG_UNDEFINED));
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_transform_stream_new_from_transformer_object(
    transformer: f64,
    writable_strategy: f64,
    readable_strategy: f64,
) -> f64 {
    // Every field read may run a getter (JS): the transformer, the strategies
    // and each value already read are rooted across the later reads.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let transformer = scope.root_nanbox_f64(transformer);
    let writable_strategy = scope.root_nanbox_f64(writable_strategy);
    let readable_strategy = scope.root_nanbox_f64(readable_strategy);
    strategy::require_object(transformer.get_nanbox_f64(), "transformer");
    strategy::require_strategy(writable_strategy.get_nanbox_f64(), "writableStrategy");
    strategy::require_strategy(readable_strategy.get_nanbox_f64(), "readableStrategy");
    ensure_gc_registered();
    let field = |name: &[u8]| {
        scope.root_nanbox_f64(stream_object_field(transformer.get_nanbox_f64(), name))
    };
    let _ = field(b"readableType");
    let _ = field(b"writableType");
    let start = field(b"start");
    new_transform_stream(
        &scope,
        transformer.dup(),
        start,
        writable_strategy,
        readable_strategy,
        || [field(b"transform"), field(b"flush"), field(b"cancel")],
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_transform_stream_readable(handle: f64) -> f64 {
    let id = stream_id(handle);
    ts_rec(TsRef(id))
        .as_deref()
        .map(|t| stream_value(t.readable_handle()))
        .unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_transform_stream_writable(handle: f64) -> f64 {
    let id = stream_id(handle);
    ts_rec(TsRef(id))
        .as_deref()
        .map(|t| stream_value(t.writable_handle))
        .unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

fn readable_of(t: TsRef) -> usize {
    with_ts(t, |s| s.readable_handle()).unwrap_or(0)
}

fn writable_of(t: TsRef) -> usize {
    with_ts(t, |s| s.writable_handle).unwrap_or(0)
}

// ── reactions ──

/// The reactions that capture the transform alone, made once each.
#[derive(Clone, Copy)]
enum Reaction {
    /// The readable side's pull ended.
    Pulled,
    /// Backpressure ended: transform the parked chunk.
    Unparked,
    Transformed,
    TransformFailed,
}

fn reaction(t: TsRef, which: Reaction) -> *mut ClosureHeader {
    let made = with_ts(t, |s| s.reactions[which as usize]).unwrap_or(0);
    if made != 0 {
        return made as *mut ClosureHeader;
    }
    let info = match which {
        Reaction::Pulled => perry_runtime::fn_info!(transform_pulled, 0; with_declared(0)),
        Reaction::Unparked => perry_runtime::fn_info!(transform_unparked, 0; with_declared(0)),
        Reaction::Transformed => perry_runtime::fn_info!(transform_done, 1; with_declared(1)),
        Reaction::TransformFailed => {
            perry_runtime::fn_info!(transform_failed, 1; with_declared(1))
        }
    };
    let closure = js_closure_alloc(info, 1);
    capture_stream(closure, 0, t.0);
    with_ts(t, |s| s.reactions[which as usize] = closure as i64);
    closure
}

extern "C" fn transform_started(closure: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    unsafe {
        writable::writable_start_settled(writable_of(t), None);
        let readable = readable_of(t);
        with_rs(RsRef(readable), |s| s.started = true);
        maybe_pull(readable);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn transform_start_rejected(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    unsafe {
        writable::writable_start_settled(writable_of(t), Some(error.get_nanbox_f64()));
        super::controller::error_if_open(readable_of(t), error.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn transform_pulled(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    unsafe { super::pull::pull_settled(readable_of(TsRef(captured_stream(closure, 0)))) };
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn transform_unparked(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    let parked = with_ts(t, |s| Some((s.writable_handle, s.parked_chunk.take()?)));
    if let Some((writable_id, chunk)) = parked.flatten() {
        let erroring = with_ws(WsRef(writable_id), |s| {
            (s.state != WritableState::Writable).then_some(s.error_value)
        });
        unsafe {
            match erroring.flatten() {
                Some(error) => reject_write_next(writable_id, f64::from_bits(error)),
                None => perform_transform(t, writable_id, f64::from_bits(chunk)),
            }
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The write settles a microtask after its transform() did.
extern "C" fn transform_done(closure: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    let writable_id = writable_of(TsRef(captured_stream(closure, 0)));
    unsafe {
        let [fulfilled, _] = writable::write_reactions(writable_id);
        perry_runtime::builtins::js_queue_microtask(fulfilled as i64);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn transform_failed(closure: *const ClosureHeader, _this: JsThis, error: f64) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    unsafe {
        transform_error(t, error.get_nanbox_f64());
        reject_write_next(writable_of(t), error.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Fail the write in flight in the next microtask.
unsafe fn reject_write_next(writable_id: usize, error: f64) {
    writable::settle_with(Err(error), || writable::write_reactions(writable_id));
}

// ── backpressure ──

/// TransformStreamSetBackpressure: the pull that waited for backpressure ends,
/// or the write that waited for its end runs.
unsafe fn set_backpressure(t: TsRef, backpressure: bool) {
    let waiting = with_ts(t, |s| {
        s.backpressure = backpressure;
        if backpressure {
            std::mem::take(&mut s.pull_pending).then_some(Reaction::Pulled)
        } else {
            s.parked_chunk.is_some().then_some(Reaction::Unparked)
        }
    });
    if let Some(which) = waiting.flatten() {
        perry_runtime::builtins::js_queue_microtask(reaction(t, which) as i64);
    }
}

/// TransformStreamDefaultSourcePullAlgorithm. The pull ends with the next
/// chunk that fills the readable side.
pub(super) unsafe fn source_pull(t: TsRef) {
    if with_ts(t, |s| s.backpressure) == Some(true) {
        set_backpressure(t, false);
    }
    with_ts(t, |s| s.pull_pending = true);
}

/// The backpressure half of TransformStreamDefaultControllerEnqueue.
pub(super) unsafe fn chunk_enqueued(t: TsRef) {
    if with_ts(t, |s| s.backpressure) == Some(false)
        && !super::pull::should_call_pull(readable_of(t))
    {
        set_backpressure(t, true);
    }
}

// ── errors ──

/// TransformStreamError: `controller.error()` and a failed transform().
pub(super) unsafe fn transform_error(t: TsRef, reason: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    super::controller::error_if_open(readable_of(t), reason.get_nanbox_f64());
    error_writable_and_unblock(t, reason.get_nanbox_f64());
}

/// TransformStreamErrorWritableAndUnblockWrite.
unsafe fn error_writable_and_unblock(t: TsRef, reason: f64) {
    with_ts(t, |s| s.clear_algorithms());
    fail_writable(t, reason);
}

unsafe fn fail_writable(t: TsRef, reason: f64) {
    writable::writable_controller_error(writable_of(t), reason);
    if with_ts(t, |s| s.backpressure) == Some(true) {
        set_backpressure(t, false);
    }
}

/// `controller.terminate()`.
pub(super) unsafe fn terminate(t: TsRef) {
    js_readable_stream_controller_close(controller_value(readable_of(t)));
    let error = make_type_error_with_code(
        "Invalid state: TransformStream has been terminated",
        "ERR_INVALID_STATE",
    );
    error_writable_and_unblock(t, f64::from_bits(error));
}

// ── algorithms ──

/// TransformStreamDefaultSinkWriteAlgorithm. The writable side has one write
/// in flight, so one chunk at most waits here.
pub(super) unsafe fn sink_write(t: TsRef, writable_id: usize, chunk: f64) {
    let parked = with_ts(t, |s| {
        if s.backpressure {
            s.parked_chunk = Some(chunk.to_bits());
        }
        s.backpressure
    });
    if parked != Some(true) {
        perform_transform(t, writable_id, chunk);
    }
}

/// TransformStreamDefaultControllerPerformTransform, and the reaction of the
/// write in flight to it. The codec leaves the record for its step: its
/// enqueue and its coercion of the chunk reach this registry.
unsafe fn perform_transform(t: TsRef, writable_id: usize, chunk: f64) {
    let Some((cb, transformer, readable, native, cleared)) = with_ts(t, |s| {
        let native = if s.cleared { None } else { s.native.take() };
        (
            s.transform_cb,
            s.transformer,
            s.readable_handle(),
            native,
            s.cleared,
        )
    }) else {
        return;
    };
    let undefined = f64::from_bits(TAG_UNDEFINED);
    if cleared {
        writable::settle_with(Ok(undefined), || writable::write_reactions(writable_id));
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let _pinned = idalloc::pin(&scope, t.0);
    let result = if let Some(mut native) = native {
        let step = perry_runtime::exception::catch_js_throw(|| {
            native_transform_write(&mut native, readable, chunk)
        });
        with_ts(t, |s| s.native = Some(native));
        codec_result(step)
    } else {
        perry_runtime::exception::js_call_catching(|| {
            let controller = controller_value(readable);
            if cb == 0 {
                js_readable_stream_controller_enqueue(controller, chunk)
            } else {
                js_closure_call2(
                    cb as *const ClosureHeader,
                    JsThis::from_f64(f64::from_bits(transformer)),
                    chunk,
                    controller,
                )
            }
        })
    };
    writable::settle_with(result, || {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let done = scope.root_raw_mut_ptr(reaction(t, Reaction::Transformed));
        let failed = reaction(t, Reaction::TransformFailed);
        [done.get_raw_mut_ptr(), failed]
    });
}

fn codec_result(step: Result<Result<(), u64>, f64>) -> Result<f64, f64> {
    match step {
        Ok(Ok(())) => Ok(f64::from_bits(TAG_UNDEFINED)),
        Ok(Err(error)) => Err(f64::from_bits(error)),
        Err(error) => Err(error),
    }
}

/// The finish promise a close, an abort or a cancel already made.
fn finish_of(t: TsRef) -> Option<*mut Promise> {
    with_ts(t, |s| s.finish).filter(|finish| !finish.is_null())
}

/// Claim the end of the transform with a new finish promise.
fn claim_finish(t: TsRef) {
    let finish = internal_promise();
    with_ts(t, |s| s.finish = finish);
}

/// TransformStreamDefaultSinkCloseAlgorithm.
pub(super) unsafe fn sink_close(t: TsRef) -> *mut Promise {
    if let Some(finish) = finish_of(t) {
        return finish;
    }
    claim_finish(t);
    let Some((cb, transformer, readable, native)) = with_ts(t, |s| {
        let native = if s.cleared { None } else { s.native.take() };
        (s.flush_cb, s.transformer, s.readable_handle(), native)
    }) else {
        return internal_promise();
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let _pinned = idalloc::pin(&scope, t.0);
    let flushed = if let Some(mut native) = native {
        let step = perry_runtime::exception::catch_js_throw(|| {
            native_transform_close(&mut native, readable)
        });
        with_ts(t, |s| s.native = Some(native));
        match codec_result(step) {
            Ok(value) => perry_runtime::promise::js_promise_resolved(value),
            Err(error) => js_promise_rejected(error),
        }
    } else {
        writable::algorithm_promise(|| {
            if cb == 0 {
                return f64::from_bits(TAG_UNDEFINED);
            }
            js_closure_call1(
                cb as *const ClosureHeader,
                JsThis::from_f64(f64::from_bits(transformer)),
                controller_value(readable),
            )
        })
    };
    with_ts(t, |s| s.clear_algorithms());
    writable::react(
        flushed,
        t.value(),
        perry_runtime::fn_info!(transform_flushed, 1; with_declared(1)),
        perry_runtime::fn_info!(transform_flush_failed, 1; with_declared(1)),
    );
    finish_of(t).unwrap_or_default()
}

/// Settle the finish promise of the transform.
unsafe fn settle_finish(t: TsRef, error: Option<f64>) {
    if let Some(finish) = finish_of(t) {
        match error {
            Some(error) => js_promise_reject(finish, error),
            None => js_promise_resolve(finish, f64::from_bits(TAG_UNDEFINED)),
        }
    }
}

/// The readable side failed with `error`, and so does the finish promise.
unsafe fn fail_readable_finish(t: TsRef, error: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    super::controller::error_if_open(readable_of(t), error.get_nanbox_f64());
    settle_finish(t, Some(error.get_nanbox_f64()));
}

extern "C" fn transform_flushed(closure: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    let readable = readable_of(t);
    unsafe {
        let failed = super::controller::failure_of(readable);
        if failed.is_none() {
            js_readable_stream_controller_close(controller_value(readable));
        }
        settle_finish(t, failed);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn transform_flush_failed(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    unsafe { fail_readable_finish(TsRef(captured_stream(closure, 0)), error) };
    f64::from_bits(TAG_UNDEFINED)
}

/// Run `transformer.cancel(reason)` and one of the reactions, which capture
/// the transform and the reason.
unsafe fn run_cancel(
    t: TsRef,
    reason: f64,
    fulfilled: *const JsFunctionInfo,
    rejected: *const JsFunctionInfo,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let _pinned = idalloc::pin(&scope, t.0);
    claim_finish(t);
    let (cb, transformer) =
        with_ts(t, |s| (s.cancel_cb, s.transformer)).unwrap_or((0, TAG_UNDEFINED));
    let cancelled = scope.root_raw_mut_ptr(writable::algorithm_promise(|| {
        if cb == 0 {
            return f64::from_bits(TAG_UNDEFINED);
        }
        js_closure_call1(
            cb as *const ClosureHeader,
            JsThis::from_f64(f64::from_bits(transformer)),
            reason.get_nanbox_f64(),
        )
    }));
    with_ts(t, |s| s.clear_algorithms());
    let handler = |info| {
        let cb = js_closure_alloc(info, 2);
        capture_stream(cb, 0, t.0);
        js_closure_set_capture_ptr(cb, 1, reason.get_nanbox_u64() as i64);
        cb
    };
    let fulfilled = scope.root_raw_mut_ptr(handler(fulfilled));
    let rejected = handler(rejected);
    js_promise_then(
        cancelled.get_raw_mut_ptr(),
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
}

fn captured_reason(closure: *const ClosureHeader) -> f64 {
    f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64)
}

/// TransformStreamDefaultSinkAbortAlgorithm.
pub(super) unsafe fn sink_abort(t: TsRef, reason: f64) -> *mut Promise {
    if finish_of(t).is_none() {
        run_cancel(
            t,
            reason,
            perry_runtime::fn_info!(sink_abort_cancelled, 1; with_declared(1)),
            perry_runtime::fn_info!(transform_flush_failed, 1; with_declared(1)),
        );
    }
    // The algorithm is an async function: its promise adopts the finish one.
    let finish = finish_of(t).unwrap_or_else(internal_promise);
    perry_runtime::promise::async_step::js_async_fn_result(box_promise(finish))
}

extern "C" fn sink_abort_cancelled(
    closure: *const ClosureHeader,
    _this: JsThis,
    _value: f64,
) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    let readable = readable_of(t);
    unsafe {
        let failed = super::controller::failure_of(readable);
        if failed.is_none() {
            super::controller::error_if_open(readable, captured_reason(closure));
        }
        settle_finish(t, failed);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// TransformStreamDefaultSourceCancelAlgorithm.
pub(super) unsafe fn source_cancel(t: TsRef, reason: f64) -> *mut Promise {
    if finish_of(t).is_none() {
        run_cancel(
            t,
            reason,
            perry_runtime::fn_info!(source_cancelled, 1; with_declared(1)),
            perry_runtime::fn_info!(source_cancel_failed, 1; with_declared(1)),
        );
    }
    finish_of(t).unwrap_or_else(internal_promise)
}

extern "C" fn source_cancelled(closure: *const ClosureHeader, _this: JsThis, _value: f64) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    let failed = with_ws(WsRef(writable_of(t)), |s| {
        (s.state == WritableState::Errored).then(|| f64::from_bits(s.error_value))
    });
    unsafe {
        if failed.flatten().is_none() {
            fail_writable(t, captured_reason(closure));
        }
        settle_finish(t, failed.flatten());
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn source_cancel_failed(
    closure: *const ClosureHeader,
    _this: JsThis,
    error: f64,
) -> f64 {
    let t = TsRef(captured_stream(closure, 0));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    unsafe {
        fail_writable(t, error.get_nanbox_f64());
        settle_finish(t, Some(error.get_nanbox_f64()));
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn split_utf8_prefix(bytes: &[u8]) -> Result<(usize, bool), ()> {
    match std::str::from_utf8(bytes) {
        Ok(_) => Ok((bytes.len(), false)),
        Err(err) => {
            if err.error_len().is_none() {
                Ok((err.valid_up_to(), true))
            } else {
                Err(())
            }
        }
    }
}

unsafe fn enqueue_string(readable_id: usize, text: &str) {
    let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    js_readable_stream_controller_enqueue(
        controller_value(readable_id),
        f64::from_bits(JSValue::string_ptr(ptr).bits()),
    );
}

/// Decodes `pending` as UTF-8 with U+FFFD for each invalid sequence, leaving
/// a trailing incomplete sequence in `pending` unless `flush`.
pub(super) fn decode_utf8_lossy_prefix(pending: &mut Vec<u8>, flush: bool) -> String {
    let mut text = String::new();
    let mut start = 0;
    while start < pending.len() {
        let err = match std::str::from_utf8(&pending[start..]) {
            Ok(valid) => {
                text.push_str(valid);
                start = pending.len();
                break;
            }
            Err(err) => err,
        };
        let valid_end = start + err.valid_up_to();
        text.push_str(std::str::from_utf8(&pending[start..valid_end]).unwrap_or_default());
        match err.error_len() {
            Some(len) => {
                text.push(char::REPLACEMENT_CHARACTER);
                start = valid_end + len;
            }
            None if flush => {
                text.push(char::REPLACEMENT_CHARACTER);
                start = pending.len();
            }
            None => {
                start = valid_end;
                break;
            }
        }
    }
    pending.drain(..start);
    text
}

fn invalid_utf8_error() -> u64 {
    unsafe {
        make_type_error_with_code(
            "The encoded data was not valid for encoding utf-8",
            "ERR_ENCODING_INVALID_ENCODED_DATA",
        )
    }
}

/// The text `pending` decodes to so far; `fatal` turns any invalid sequence,
/// and an incomplete one at `flush`, into an error.
fn decode_pending(pending: &mut Vec<u8>, fatal: bool, flush: bool) -> Result<String, u64> {
    if !fatal {
        return Ok(decode_utf8_lossy_prefix(pending, flush));
    }
    let (valid_len, incomplete) = split_utf8_prefix(pending).map_err(|_| invalid_utf8_error())?;
    let text = std::str::from_utf8(&pending[..valid_len])
        .map_err(|_| invalid_utf8_error())?
        .to_string();
    pending.drain(..valid_len);
    if !pending.is_empty() && (flush || !incomplete) {
        return Err(invalid_utf8_error());
    }
    Ok(text)
}

unsafe fn native_text_decoder_drain(
    decoder: &mut TextDecoderState,
    readable_id: usize,
    flush: bool,
) -> Result<(), u64> {
    let mut text = decode_pending(&mut decoder.pending, decoder.fatal, flush)?;
    // Only the stream's first character can be a byte order mark.
    if !decoder.bom_checked && !text.is_empty() {
        decoder.bom_checked = true;
        if !decoder.ignore_bom && text.starts_with('\u{FEFF}') {
            text.drain(..'\u{FEFF}'.len_utf8());
        }
    }
    if !text.is_empty() {
        enqueue_string(readable_id, &text);
    }
    Ok(())
}

/// The codec of `format` in one direction, picked at construction (see
/// `NativeTransformKind::Compression`).
pub(super) fn web_compression_codec(
    format: WebCompressionFormat,
    decompress: bool,
) -> super::WebCompressionCodec {
    fn read_all(mut reader: impl Read) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        reader.read_to_end(&mut out)?;
        Ok(out)
    }
    match (format, decompress) {
        (WebCompressionFormat::Gzip, false) => {
            |input| read_all(GzEncoder::new(input, Compression::default()))
        }
        (WebCompressionFormat::Gzip, true) => |input| read_all(GzDecoder::new(input)),
        (WebCompressionFormat::Deflate, false) => {
            |input| read_all(ZlibEncoder::new(input, Compression::default()))
        }
        (WebCompressionFormat::Deflate, true) => |input| read_all(ZlibDecoder::new(input)),
        (WebCompressionFormat::DeflateRaw, false) => {
            |input| read_all(DeflateEncoder::new(input, Compression::default()))
        }
        (WebCompressionFormat::DeflateRaw, true) => |input| read_all(DeflateDecoder::new(input)),
        #[cfg(feature = "streams-brotli")]
        (WebCompressionFormat::Brotli, false) => {
            |input| read_all(brotli::CompressorReader::new(input, 4096, 11, 22))
        }
        #[cfg(feature = "streams-brotli")]
        (WebCompressionFormat::Brotli, true) => {
            |input| read_all(brotli::Decompressor::new(input, 4096))
        }
        // Unreachable through JS: `parse_web_compression_format` refuses
        // "brotli" at construction when the codec is not compiled in. Kept so
        // the match stays exhaustive and a future direct caller gets an error,
        // not silently empty output.
        #[cfg(not(feature = "streams-brotli"))]
        (WebCompressionFormat::Brotli, _) => |_| {
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Brotli CompressionStream support is not compiled into this binary",
            ))
        },
    }
}

/// U+FFFD in UTF-8.
const REPLACEMENT: &[u8] = "\u{FFFD}".as_bytes();

/// The spec's "encode and enqueue a chunk": `text` in UTF-8, where a surrogate
/// without its pair is U+FFFD. `high` is a high surrogate from the end of the
/// chunk before, and takes the one that ends this chunk.
pub(super) fn encode_text_chunk(high: &mut Option<u16>, text: &[u8]) -> Vec<u8> {
    let surrogate = |bytes: &[u8]| match *bytes {
        [0xED, second @ 0xA0..=0xBF, third, ..] => {
            Some(0xD000 | u16::from(second & 0x3F) << 6 | u16::from(third & 0x3F))
        }
        _ => None,
    };
    let mut out = Vec::with_capacity(text.len() + REPLACEMENT.len());
    let mut rest = text;
    while !rest.is_empty() {
        let unit = surrogate(rest);
        let pair = unit.and_then(|unit| char::decode_utf16([(*high)?, unit]).next()?.ok());
        if let Some(pair) = pair {
            *high = None;
            out.extend_from_slice(pair.encode_utf8(&mut [0; 4]).as_bytes());
            rest = &rest[3..];
            continue;
        }
        if high.take().is_some() {
            out.extend_from_slice(REPLACEMENT);
        }
        let len = match unit {
            Some(0xD800..=0xDBFF) => {
                *high = unit;
                3
            }
            Some(_) => {
                out.extend_from_slice(REPLACEMENT);
                3
            }
            None => {
                // A surrogate is all that is not UTF-8 in WTF-8.
                let len = match std::str::from_utf8(rest) {
                    Ok(valid) => valid.len(),
                    Err(error) => error.valid_up_to().max(1),
                };
                out.extend_from_slice(&rest[..len]);
                len
            }
        };
        rest = &rest[len..];
    }
    out
}

unsafe fn native_transform_write(
    native: &mut NativeTransformKind,
    readable_id: usize,
    chunk: f64,
) -> Result<(), u64> {
    match native {
        NativeTransformKind::TextEncoder { high } => {
            // Coercion runs JS and the chunk allocates: the readable is read
            // back from its root.
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let held = state::Held::new(&scope, readable_id);
            let text = js_string_value_bytes(chunk, true).unwrap_or_default();
            let bytes = encode_text_chunk(high, &text);
            if !bytes.is_empty() {
                let bytes = alloc_uint8array_from_bytes(&bytes);
                js_readable_stream_controller_enqueue(
                    controller_value(held.id()),
                    f64::from_bits(bytes),
                );
            }
            Ok(())
        }
        NativeTransformKind::TextDecoder(decoder) => {
            let bytes = read_bytes_from_chunk(chunk.to_bits()).ok_or_else(|| {
                make_type_error_with_code(
                    "The \"chunk\" argument must be an instance of Buffer, TypedArray, DataView, or ArrayBuffer",
                    "ERR_INVALID_ARG_TYPE",
                )
            })?;
            decoder.pending.extend_from_slice(&bytes);
            native_text_decoder_drain(decoder, readable_id, false)
        }
        NativeTransformKind::Compression { chunks, .. } => {
            let bytes = body_chunk_bytes(chunk.to_bits()).ok_or_else(|| {
                if JSValue::from_bits(chunk.to_bits()).is_null() {
                    return make_type_error_with_code(
                        "May not write null values to stream",
                        "ERR_STREAM_NULL_VALUES",
                    );
                }
                native::not_a_chunk(chunk)
            })?;
            chunks.extend_from_slice(&bytes);
            Ok(())
        }
    }
}

unsafe fn native_transform_close(
    native: &mut NativeTransformKind,
    readable_id: usize,
) -> Result<(), u64> {
    match native {
        NativeTransformKind::TextEncoder { high } => {
            if high.take().is_some() {
                let bytes = alloc_uint8array_from_bytes(REPLACEMENT);
                js_readable_stream_controller_enqueue(
                    controller_value(readable_id),
                    f64::from_bits(bytes),
                );
            }
            Ok(())
        }
        NativeTransformKind::TextDecoder(decoder) => {
            native_text_decoder_drain(decoder, readable_id, true)
        }
        NativeTransformKind::Compression { codec, chunks } => match codec(chunks) {
            Ok(out) => {
                let chunk = alloc_uint8array_from_bytes(&out);
                js_readable_stream_controller_enqueue(
                    controller_value(readable_id),
                    f64::from_bits(chunk),
                );
                chunks.clear();
                Ok(())
            }
            Err(err) => Err(make_type_error_with_code(&err.to_string(), "Z_DATA_ERROR")),
        },
    }
}

unsafe fn attach_stream_field(object_value: f64, name: &[u8], value: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object_value);
    let value = scope.root_nanbox_f64(value);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let ptr = js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut ObjectHeader;
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return;
    }
    js_object_set_field_by_name(ptr, key, value.get_nanbox_f64());
}

unsafe fn attach_stream_string_field(object_value: f64, name: &[u8], value: &[u8]) {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    attach_stream_field(
        object_value,
        name,
        f64::from_bits(JSValue::string_ptr(ptr).bits()),
    );
}

unsafe fn attach_stream_bool_field(object_value: f64, name: &[u8], value: bool) {
    attach_stream_field(
        object_value,
        name,
        f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE }),
    );
}

unsafe fn bool_option(options: f64, name: &[u8]) -> bool {
    let jsval = JSValue::from_bits(options.to_bits());
    if !jsval.is_pointer() {
        return false;
    }
    let value =
        perry_runtime::value::js_get_property(options, name.as_ptr() as i64, name.len() as i64);
    perry_runtime::value::js_is_truthy(value) != 0
}

unsafe fn parse_text_decoder_stream_label(label: f64) {
    let jsval = JSValue::from_bits(label.to_bits());
    if jsval.is_undefined()
        || value_string_equals(label, b"utf-8")
        || value_string_equals(label, b"utf8")
    {
        return;
    }
    let label_text = js_string_value_to_string(label, true).unwrap_or_default();
    let message = format!("The \"{label_text}\" encoding is not supported");
    throw_range_error_with_code(&message, "ERR_ENCODING_NOT_SUPPORTED");
}

unsafe fn parse_web_compression_format(value: f64, constructor_name: &str) -> WebCompressionFormat {
    if value_string_equals(value, b"gzip") {
        return WebCompressionFormat::Gzip;
    }
    if value_string_equals(value, b"deflate") {
        return WebCompressionFormat::Deflate;
    }
    if value_string_equals(value, b"deflate-raw") {
        return WebCompressionFormat::DeflateRaw;
    }
    if value_string_equals(value, b"brotli") {
        #[cfg(feature = "streams-brotli")]
        return WebCompressionFormat::Brotli;
        // Fail LOUDLY at construction rather than on the first write. Should be
        // unreachable: auto-optimize enables `streams-brotli` whenever the
        // program references CompressionStream/DecompressionStream or has
        // deferred dynamic code. If it is ever hit, that detection missed.
        #[cfg(not(feature = "streams-brotli"))]
        throw_type_error_with_code(
            &format!(
                "Failed to construct '{constructor_name}': Brotli support is not compiled into this binary (perry-stdlib feature `streams-brotli`)"
            ),
            "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
        );
    }
    let received =
        js_string_value_to_string(value, true).unwrap_or_else(|| "undefined".to_string());
    let message = format!(
        "Failed to construct '{constructor_name}': 1st argument value '{received}' is not a valid enum value of type CompressionFormat."
    );
    throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
}

/// Node builds the text codecs on a TransformStream with its default marks,
/// and the compression ones on a stream that takes input before any read.
pub(super) unsafe fn new_native_transform(native: NativeTransformKind) -> f64 {
    let readable_mark = if matches!(native, NativeTransformKind::Compression { .. }) {
        1.0
    } else {
        0.0
    };
    let id = alloc_transform_stream(Some(native), (1.0, 0), (readable_mark, 0));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    start_transform(id, scope.root_nanbox_u64(TAG_UNDEFINED), 0);
    id.value()
}

unsafe fn build_native_transform_object(object_value: f64, native: NativeTransformKind) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object_value);
    let handle = scope.root_nanbox_f64(new_native_transform(native));
    let readable = js_transform_stream_readable(handle.get_nanbox_f64());
    attach_stream_field(object.get_nanbox_f64(), b"readable", readable);
    let writable = js_transform_stream_writable(handle.get_nanbox_f64());
    attach_stream_field(object.get_nanbox_f64(), b"writable", writable);
    object.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_stream_web_text_encoder_stream_new() -> f64 {
    unsafe {
        let object = perry_runtime::object::js_text_encoder_stream_new();
        attach_stream_string_field(object, b"encoding", b"utf-8");
        build_native_transform_object(object, NativeTransformKind::TextEncoder { high: None })
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_stream_web_text_decoder_stream_new(
    label: f64,
    options: f64,
) -> f64 {
    // The label's toString and the option getters are JS: the options object
    // is rooted across them.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    parse_text_decoder_stream_label(label);
    let fatal = bool_option(options.get_nanbox_f64(), b"fatal");
    let ignore_bom = bool_option(options.get_nanbox_f64(), b"ignoreBOM");
    let object = perry_runtime::object::js_text_decoder_stream_new();
    attach_stream_string_field(object, b"encoding", b"utf-8");
    attach_stream_bool_field(object, b"fatal", fatal);
    attach_stream_bool_field(object, b"ignoreBOM", ignore_bom);
    build_native_transform_object(
        object,
        NativeTransformKind::TextDecoder(TextDecoderState {
            fatal,
            ignore_bom,
            bom_checked: false,
            pending: Vec::new(),
        }),
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_stream_web_compression_stream_new(format: f64) -> f64 {
    let format = parse_web_compression_format(format, "CompressionStream");
    let object = perry_runtime::object::js_compression_stream_new();
    build_native_transform_object(
        object,
        NativeTransformKind::Compression {
            codec: web_compression_codec(format, false),
            chunks: Vec::new(),
        },
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_stream_web_decompression_stream_new(format: f64) -> f64 {
    let format = parse_web_compression_format(format, "DecompressionStream");
    let object = perry_runtime::object::js_decompression_stream_new();
    build_native_transform_object(
        object,
        NativeTransformKind::Compression {
            codec: web_compression_codec(format, true),
            chunks: Vec::new(),
        },
    )
}

// BYOB readers and ByteLengthQueuingStrategy accounting are implemented
// (#4915) — the old `js_streams_throw_*_not_implemented` stubs are gone.
