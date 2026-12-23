// ─────────────────────────────────────────────────────────────────────
// TransformStream FFI
// ─────────────────────────────────────────────────────────────────────

use super::*;
use flate2::read::{
    DeflateDecoder, DeflateEncoder, GzDecoder, GzEncoder, ZlibDecoder, ZlibEncoder,
};
use flate2::Compression;
use std::io::Read;

/// `new TransformStream(transformer, writableStrategy, readableStrategy)`
/// (#4915): both strategy params accept a plain highWaterMark number, a
/// strategy object (`{ highWaterMark, size }`, e.g. a
/// ByteLengthQueuingStrategy), or undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_transform_stream_new(
    start_bits: f64,
    transform_bits: f64,
    flush_bits: f64,
    writable_strategy: f64,
    readable_strategy: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let [start, transform, flush] =
        [start_bits, transform_bits, flush_bits].map(|bits| scope.root_nanbox_f64(bits));
    let writable = scope.root_nanbox_f64(writable_strategy);
    let readable = scope.root_nanbox_f64(readable_strategy);
    new_transform_stream(&scope, start, writable, readable, || [transform, flush])
}

/// Node reads start, then the *readable* strategy (argument 3) before the
/// writable one (argument 2), then the remaining transformer members. Each
/// strategy reads highWaterMark before size, unlike a standalone stream.
unsafe fn new_transform_stream<'s>(
    scope: &'s perry_runtime::gc::RuntimeHandleScope,
    start: perry_runtime::gc::RuntimeHandle<'s>,
    writable: perry_runtime::gc::RuntimeHandle<'s>,
    readable: perry_runtime::gc::RuntimeHandle<'s>,
    algorithms: impl FnOnce() -> [perry_runtime::gc::RuntimeHandle<'s>; 2],
) -> f64 {
    let (r_hwm, r_size) = if readable.get_nanbox_f64().to_bits() == TAG_UNDEFINED {
        (0.0, 0)
    } else {
        parse_strategy_value(readable.get_nanbox_f64())
    };
    let r_size = scope.root_raw_mut_ptr(r_size as *mut ClosureHeader);
    let (w_hwm, w_size) = parse_strategy_value(writable.get_nanbox_f64());
    let w_size = scope.root_raw_mut_ptr(w_size as *mut ClosureHeader);
    let [transform, flush] = algorithms();
    let [start_cb, transform_cb, flush_cb] =
        [start, transform, flush].map(|bits| closure_from_bits(bits.get_nanbox_f64().to_bits()));
    alloc_transform_stream_with_strategies(
        start_cb,
        transform_cb,
        flush_cb,
        None,
        (w_hwm, w_size.get_raw_mut_ptr::<ClosureHeader>() as i64),
        (
            if r_hwm.is_nan() { 0.0 } else { r_hwm },
            r_size.get_raw_mut_ptr::<ClosureHeader>() as i64,
        ),
    )
}

pub(super) unsafe fn alloc_transform_stream(
    start_cb: i64,
    transform_cb: i64,
    flush_cb: i64,
    native: Option<NativeTransformKind>,
    hwm: f64,
) -> f64 {
    alloc_transform_stream_with_strategies(
        start_cb,
        transform_cb,
        flush_cb,
        native,
        (hwm, 0),
        (hwm, 0),
    )
}

unsafe fn alloc_transform_stream_with_strategies(
    start_cb: i64,
    transform_cb: i64,
    flush_cb: i64,
    native: Option<NativeTransformKind>,
    (w_hwm, w_size_cb): (f64, i64),
    (r_hwm, r_size_cb): (f64, i64),
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let [start, transform, flush, w_size, r_size] =
        [start_cb, transform_cb, flush_cb, w_size_cb, r_size_cb]
            .map(|cb| scope.root_raw_mut_ptr(cb as *mut ClosureHeader));
    ensure_gc_registered();

    // Allocate the readable side empty (controller is its own handle).
    // The transform's id comes first: its readable side is born owned by it
    // (its controller is a TransformStreamDefaultController).
    let id = next_stream_id();
    let readable = state::Held::new(
        &scope,
        alloc_readable_owned(
            0,
            0,
            0,
            r_hwm,
            false,
            r_size.get_raw_mut_ptr::<ClosureHeader>() as i64,
            Some(id),
        ),
    );
    {
        if let Some(s) = rs_rec(RsRef(readable.id())).as_deref_mut() {
            s.started = native.is_some();
            s.high_water_mark = if r_hwm.is_nan() { 0.0 } else { r_hwm.max(0.0) };
        }
    }

    // Allocate writable side; its write_cb is synthesized via the
    // dispatcher table below to invoke transform(chunk, controller).
    let writable_id = next_stream_id();
    let ready = scope.root_raw_mut_ptr(internal_promise());
    let closed = scope.root_raw_mut_ptr(internal_promise());
    js_promise_resolve(ready.get_raw_mut_ptr(), f64::from_bits(TAG_UNDEFINED));
    // Sentinel: write_cb=0, close_cb=0 — the dispatcher checks the writable's
    // `owner_transform` first and routes through the user transform_cb /
    // flush_cb instead.
    let mut writable = WritableStreamData::new(
        0,
        0,
        0,
        w_size.get_raw_mut_ptr::<ClosureHeader>() as i64,
        if w_hwm.is_nan() || w_hwm <= 0.0 {
            1.0
        } else {
            w_hwm
        },
        ready.get_raw_mut_ptr(),
        closed.get_raw_mut_ptr(),
    );

    writable.owner_transform = Some(id);
    insert_ws(WsRef(writable_id), writable);
    insert_ts(
        TsRef(id),
        TransformStreamData {
            props: Default::default(),
            readable: stream_value(readable.id()).to_bits(),
            writable_handle: writable_id,
            transform_cb: transform.get_raw_mut_ptr::<ClosureHeader>() as i64,
            flush_cb: flush.get_raw_mut_ptr::<ClosureHeader>() as i64,
            native,
            backpressure: r_hwm <= 0.0,
            expando: Vec::new(),
            controller_expando: Vec::new(),
        },
    );

    // A transform adopts its shared startup promise before the first
    // pipe pull can release backpressure.
    if !with_ts(TsRef(id), |s| s.native.is_some()).unwrap_or(false) {
        let start = perry_runtime::promise::js_promise_resolved(f64::from_bits(TAG_UNDEFINED));
        let adopted = scope.root_raw_mut_ptr(
            perry_runtime::promise::async_step::js_async_fn_result(box_promise(start)),
        );
        let pull = js_closure_alloc(
            perry_runtime::fn_info!(transform_pipe_started, 1; with_declared(1)),
            1,
        );
        capture_stream(pull, 0, readable.id());
        js_promise_then(adopted.get_raw_mut_ptr(), pull, std::ptr::null());
    }

    // #1644: TransformStream `start(controller)` fires synchronously at
    // construction. The controller is the readable-side handle (same value the
    // transform/flush callbacks receive), so `controller.enqueue(c)` /
    // `controller.terminate()` / `controller.error(e)` act on the readable.
    let start_cb = start.get_raw_mut_ptr::<ClosureHeader>();
    if !start_cb.is_null() {
        js_closure_call1(
            start_cb,
            perry_runtime::closure::plain_call_receiver(),
            controller_value(readable.id()),
        );
    }
    stream_value(id)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_transform_stream_new_from_transformer_object(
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
    ensure_gc_registered();
    let field = |name: &[u8]| {
        scope.root_nanbox_f64(stream_object_field(transformer.get_nanbox_f64(), name))
    };
    field(b"readableType");
    field(b"writableType");
    let start = field(b"start");
    new_transform_stream(&scope, start, writable_strategy, readable_strategy, || {
        let transform = field(b"transform");
        let flush = field(b"flush");
        field(b"cancel");
        [transform, flush]
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_transform_stream_readable(handle: f64) -> f64 {
    let id = stream_id(handle);
    ts_rec(TsRef(id))
        .as_deref()
        .map(|t| stream_value(t.readable_handle()))
        .unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_transform_stream_writable(handle: f64) -> f64 {
    let id = stream_id(handle);
    ts_rec(TsRef(id))
        .as_deref()
        .map(|t| stream_value(t.writable_handle))
        .unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

pub(super) fn transform_writable_for_readable(readable_id: usize) -> Option<usize> {
    let transform = transform_of_readable(RsRef(readable_id))?;
    with_ts(transform, |t| t.writable_handle)
}

/// The transform behind `writable_id`: its callback `cb`, its readable side,
/// and its native codec taken out of the record. The codec runs outside the
/// registry guard (its enqueue resolves the readable through the transform's
/// controller, which reads this registry, and it allocates); the caller puts
/// it back after the step.
fn transform_parts(
    writable_id: usize,
    cb: impl FnOnce(&TransformStreamData) -> i64,
) -> (i64, usize, Option<(TsRef, NativeTransformKind)>) {
    let Some(t_id) = transform_of_writable(WsRef(writable_id)) else {
        return (0, 0, None);
    };
    match ts_rec(t_id).as_deref_mut() {
        Some(t) => (
            cb(t),
            t.readable_handle(),
            t.native.take().map(|native| (t_id, native)),
        ),
        None => (0, 0, None),
    }
}

extern "C" fn transform_pipe_started(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    let readable = captured_stream(closure, 0);
    if with_rs(RsRef(readable), |s| {
        s.started = true;
        s.read_request_count() > 0
    })
    .unwrap_or(false)
    {
        unsafe {
            transform_release_writes(readable);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) unsafe fn pipe_transform_write(writable_id: usize, chunk: f64) -> *mut Promise {
    transform_write_inner::<true>(writable_id, chunk)
}

/// Replacement `writer.write` for the writable side of a TransformStream
/// — invokes the user transform with (chunk, transformController) where
/// the transformController is the readable-side stream handle (so
/// `controller.enqueue(...)` reuses the readable controller path).
pub(super) unsafe fn transform_write(writable_id: usize, chunk: f64) -> *mut Promise {
    transform_write_inner::<false>(writable_id, chunk)
}

unsafe fn transform_write_inner<const PIPE: bool>(writable_id: usize, chunk: f64) -> *mut Promise {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let chunk_root = scope.root_nanbox_f64(chunk);
    // A refusal is read under the registry lock and answered after it is
    // released: the answer allocates, and the root scan takes the same lock.
    let refused = match ws_rec(WsRef(writable_id)).as_deref() {
        Some(s) if s.state == WritableState::Writable => None,
        Some(s) if s.state == WritableState::Errored => Some(Some(s.error_value)),
        _ => Some(None),
    };
    match refused {
        Some(Some(error)) => return js_promise_rejected(f64::from_bits(error)),
        Some(None) => return rejected_type_error("Stream is closed or closing"),
        None => {}
    }
    let promise = js_promise_new();
    let chunk = chunk_root.get_nanbox_f64();
    let (transform_cb, readable_id, native) = transform_parts(writable_id, |t| t.transform_cb);
    // The coercion and every allocation below can move the promise and the
    // readable: both are read back from roots.
    let promise_root = scope.root_raw_mut_ptr(promise);
    let held = state::Held::new(&scope, readable_id);
    if let Some((t_id, mut native)) = native {
        // The coercion is JS that can abort or close this stream.
        with_ws(WsRef(writable_id), |s| {
            s.transform_pending_writes += 1;
            s.transform_running = true;
        });
        let error = native_transform_write(&mut native, readable_id, chunk)
            .err()
            .map(|bits| scope.root_nanbox_u64(bits));
        with_ts(t_id, |t| t.native = Some(native));
        let Some(error) = error else {
            js_promise_resolve(
                promise_root.get_raw_mut_ptr(),
                f64::from_bits(TAG_UNDEFINED),
            );
            transform_write_job_done(writable_id);
            return promise_root.get_raw_mut_ptr();
        };
        transform_write_failed(
            held.id(),
            writable_id,
            promise_root.get_raw_mut_ptr(),
            error.get_nanbox_f64(),
        );
        return promise_root.get_raw_mut_ptr();
    }
    // A pipe already runs in the forwarding job. With demand it can
    // transform now, otherwise the pull queues its continuation. The
    // PerformTransform reaction precedes the pipe's write reaction.
    let cb_root = scope.root_raw_mut_ptr(transform_cb as *mut u8);
    let writable = state::Held::new(&scope, writable_id);
    let job = perry_runtime::closure::js_closure_alloc(
        if PIPE {
            perry_runtime::fn_info!(transform_write_job2, 0; with_declared(0))
        } else {
            perry_runtime::fn_info!(transform_write_job, 0; with_declared(0))
        },
        5,
    );
    let (readable_id, writable_id) = (held.id(), writable.id());
    let promise = promise_root.get_raw_mut_ptr::<Promise>();
    perry_runtime::closure::closure_set_capture_ref(job, 0, cb_root.get_raw_mut_ptr::<u8>() as i64);
    super::capture_stream(job, 1, readable_id);
    perry_runtime::closure::js_closure_set_capture_ptr(
        job,
        2,
        chunk_root.get_nanbox_f64().to_bits() as i64,
    );
    perry_runtime::closure::closure_set_capture_ref(job, 3, promise as i64);
    super::capture_stream(job, 4, writable_id);
    // #6607: a `writer.close()` in the same synchronous run must not close the
    // readable ahead of this queued job — count it so transform_close defers.
    with_ws(WsRef(writable_id), |s| s.transform_pending_writes += 1);
    if transform_initial_backpressure(readable_id) {
        with_rs(RsRef(readable_id), |s| s.defer_job(job));
    } else if PIPE {
        transform_write_job2(job, perry_runtime::closure::JsThis::UNDEFINED);
    } else {
        perry_runtime::builtins::js_queue_microtask(job as i64);
    }
    if PIPE {
        js_promise_then(
            promise_root.get_raw_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
        )
    } else {
        promise_root.get_raw_mut_ptr()
    }
}

/// A direct writer queues the sink algorithm before PerformTransform.
extern "C" fn transform_write_job(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    {
        let job = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(transform_write_job2, 0; with_declared(0)),
            5,
        );
        for i in 0..5 {
            perry_runtime::closure::js_closure_set_capture_ptr(
                job,
                i,
                perry_runtime::closure::js_closure_get_capture_ptr(closure, i),
            );
        }
        perry_runtime::builtins::js_queue_microtask(job as i64);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn transform_write_job2(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let transform_cb = perry_runtime::closure::closure_capture_ref(closure, 0);
        let readable_id = super::captured_stream(closure, 1);
        let chunk_bits = perry_runtime::closure::js_closure_get_capture_ptr(closure, 2) as u64;
        let promise = perry_runtime::closure::closure_capture_ref(closure, 3) as *mut Promise;
        let writable_id = super::captured_stream(closure, 4);
        let chunk = f64::from_bits(chunk_bits);
        // The stream errored while this write was queued. The write an abort
        // waits for still runs.
        let error = with_ws(WsRef(writable_id), |s| {
            let refused = s.state == WritableState::Errored
                && (s.transform_running || s.transform_pending_abort.is_none());
            s.transform_running |= !refused;
            refused.then(|| f64::from_bits(s.error_value))
        });
        if let Some(error) = error.flatten() {
            js_promise_reject(promise, error);
            transform_write_job_done(writable_id);
            return f64::from_bits(TAG_UNDEFINED);
        }
        // transform() is JS: the readable and the write promise are rooted
        // across it and read back.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held = super::state::Held::new(&scope, readable_id);
        let promise_root = scope.root_raw_mut_ptr(promise);
        if transform_cb != 0 && readable_id != 0 {
            let called = perry_runtime::exception::js_call_catching(|| {
                js_closure_call2(
                    transform_cb as *const ClosureHeader,
                    perry_runtime::closure::plain_call_receiver(),
                    chunk,
                    controller_value(readable_id),
                )
            });
            let ret = match called {
                Ok(ret) => ret,
                Err(reason) => {
                    let promise = promise_root.get_raw_mut_ptr();
                    transform_write_failed(held.id(), writable_id, promise, reason);
                    return f64::from_bits(TAG_UNDEFINED);
                }
            };
            // Spec PerformTransform: `Promise.resolve(transformer.transform(
            // chunk, controller))` — an async transform's returned promise
            // gates the write's settlement. Next's buffered transform returns
            // a setImmediate-deferred flush promise; ignoring it let Perry's
            // pipe run a macrotask ahead of Node per write.
            if perry_runtime::promise::js_value_is_promise(ret) != 0 {
                let inner = perry_runtime::value::js_nanbox_get_pointer(ret) as *mut Promise;
                if !inner.is_null() {
                    let inner = scope.root_raw_mut_ptr(inner);
                    let handler = |info| {
                        let cb = js_closure_alloc(info, 3);
                        super::capture_stream(cb, 0, held.id());
                        perry_runtime::closure::closure_set_capture_ref(
                            cb,
                            1,
                            promise_root.get_raw_mut_ptr::<Promise>() as i64,
                        );
                        super::capture_stream(cb, 2, writable_id);
                        cb
                    };
                    let fulfilled = scope.root_raw_mut_ptr(handler(
                        perry_runtime::fn_info!(transform_write_settle_fulfilled, 1; with_declared(1)),
                    ));
                    let rejected = handler(
                        perry_runtime::fn_info!(transform_write_settle_rejected, 1; with_declared(1)),
                    );
                    let _ = js_promise_then(
                        inner.get_raw_mut_ptr(),
                        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
                        rejected,
                    );
                    return f64::from_bits(TAG_UNDEFINED);
                }
            }
        } else if readable_id != 0 {
            // A codec's coercion is JS that can write to its own writer while
            // the codec is out of the record: that write queues here, behind
            // the outer chunk, and is encoded once the codec is back.
            match transform_parts(writable_id, |_| 0).2 {
                Some((t_id, mut native)) => {
                    let error = native_transform_write(&mut native, held.id(), chunk).err();
                    with_ts(t_id, |t| t.native = Some(native));
                    if let Some(error) = error {
                        transform_write_failed(
                            held.id(),
                            writable_id,
                            promise_root.get_raw_mut_ptr(),
                            f64::from_bits(error),
                        );
                        return f64::from_bits(TAG_UNDEFINED);
                    }
                }
                // Identity transform — pass-through.
                None => {
                    js_readable_stream_controller_enqueue(controller_value(readable_id), chunk);
                }
            }
        }
        // Spec backpressure (TransformStreamDefaultSinkWriteAlgorithm): the
        // readable side's default highWaterMark is 0, so any chunk sitting
        // undrained in its queue keeps backpressure ON and the write promise
        // PENDING until the consumer catches up (a read pops the queue empty
        // or parks on it). Resolving unconditionally let a `pipeTo` upstream
        // keep pulling at full speed — in a teed pipeline the fast pipe
        // pre-filled the sibling branch's queue and reordered promise chains
        // racing the stream (Next.js cold-start head reorder: node's pipe is
        // stalled here, so the flight branch's read #3 stays pending while
        // the module-require chain finishes).
        settle_transform_write(held.id(), promise_root.get_raw_mut_ptr());
        transform_write_job_done(writable_id);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Settle a write whose transform() succeeded: park it on backpressure while
/// undrained chunks remain, else resolve it. A `controller.error()` inside the
/// transform fails the later writes, not this one.
unsafe fn settle_transform_write(readable_id: usize, promise: *mut Promise) {
    let initial_backpressure = transform_initial_backpressure(readable_id);
    let parked = with_rs(RsRef(readable_id), |s| {
        let park = s.state != ReadableState::Errored
            && transform_has_backpressure(s, initial_backpressure);
        if park {
            s.park_write(promise);
        }
        park
    });
    if parked != Some(true) {
        js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
    }
}

/// PerformTransform failed: TransformStreamError, then the write rejects.
unsafe fn transform_write_failed(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    reason: f64,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let promise = scope.root_raw_mut_ptr(promise);
    super::controller::error_if_open(readable_id, reason.get_nanbox_f64());
    transform_error_writable(writable_id, reason.get_nanbox_f64());
    js_promise_reject(promise.get_raw_mut_ptr(), reason.get_nanbox_f64());
    transform_write_job_done(writable_id);
}

/// The stored error of an errored writable stream.
fn writable_error(writable_id: usize) -> Option<f64> {
    with_ws(WsRef(writable_id), |s| {
        (s.state == WritableState::Errored).then(|| f64::from_bits(s.error_value))
    })
    .flatten()
}

/// TransformStreamErrorWritableAndUnblockWrite: new and queued writes fail
/// with `reason` from here on. `closed` rejects now, or after the write whose
/// transform() runs. A no-op on a writable side that already ended.
pub(super) unsafe fn transform_error_writable(writable_id: usize, reason: f64) {
    let write_runs = with_ws(WsRef(writable_id), |s| {
        if !matches!(s.state, WritableState::Writable | WritableState::Closing) {
            return None;
        }
        let write_runs = s.transform_pending_writes > 0;
        if write_runs {
            s.state = WritableState::Errored;
            s.error_value = reason.to_bits();
            s.pending_error = Some(reason.to_bits());
        }
        Some(write_runs)
    });
    if write_runs.flatten() == Some(false) {
        writable::finish_writable_write_error(writable_id, std::ptr::null_mut(), reason);
    }
}

/// An abort waits for the write or the close in flight, whose chunks still
/// reach the readable side (WritableStreamFinishErroring runs after them). A
/// write that waits for read demand is not in flight.
pub(super) fn transform_abort_waits(writable_id: usize) -> bool {
    let Some(readable_id) = transform_readable(writable_id) else {
        return false;
    };
    let demand = !transform_initial_backpressure(readable_id);
    with_rs(RsRef(readable_id), |s| s.state == ReadableState::Readable) == Some(true)
        && with_ws(WsRef(writable_id), |s| {
            s.transform_running || (demand && s.transform_pending_writes > 0)
        }) == Some(true)
}

/// The operation an abort waited for settled: TransformStreamDefaultSink-
/// AbortAlgorithm. A readable side that failed by itself refuses the abort.
unsafe fn settle_waiting_abort(writable_id: usize) {
    let waiting = with_ws(WsRef(writable_id), |s| {
        Some((s.transform_pending_abort.take()?, s.error_value))
    });
    let Some((answer, reason)) = waiting.flatten() else {
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let answer = scope.root_raw_mut_ptr(answer);
    let failure = transform_readable(writable_id)
        .and_then(|readable| errored_readable_reason(RsRef(readable)))
        .map(|error| scope.root_nanbox_f64(error));
    writable_clear_algorithms(writable_id);
    transform_abort_readable(writable_id, f64::from_bits(reason));
    transform_clear_algorithms(writable_id);
    super::expando::stream_expando_clear(writable_id);
    match failure {
        Some(error) => js_promise_reject(answer.get_raw_mut_ptr(), error.get_nanbox_f64()),
        None => js_promise_resolve(answer.get_raw_mut_ptr(), f64::from_bits(TAG_UNDEFINED)),
    }
}

/// #6607: a queued transform write job finished delivering its chunk. When the
/// last pending job for the writable drains, run any close request that
/// arrived while the jobs were still queued (see `transform_close`).
unsafe fn transform_write_job_done(writable_id: usize) {
    let drained = with_ws(WsRef(writable_id), |s| match s.transform_pending_writes {
        0 => true,
        n => {
            s.transform_pending_writes = n - 1;
            n == 1
        }
    })
    .unwrap_or(true);
    if !drained {
        return;
    }
    with_ws(WsRef(writable_id), |s| s.transform_running = false);
    settle_waiting_abort(writable_id);
    let deferred = with_ws(WsRef(writable_id), |s| s.transform_pending_close.take()).flatten();
    if let Some(promise) = deferred {
        // The stream may have errored (writer.abort(), controller.error(...))
        // while the close waited on the jobs — settle the close request with
        // that error instead of running flush on an errored stream.
        match writable_error(writable_id) {
            Some(reason) => js_promise_reject(promise, reason),
            None => perform_transform_close(writable_id, promise),
        }
    }
    finish_pending_error(writable_id);
}

/// Reject `closed` with the error that waited for the operation in flight.
unsafe fn finish_pending_error(writable_id: usize) {
    let pending_error = with_ws(WsRef(writable_id), |s| s.pending_error).flatten();
    if let Some(error) = pending_error {
        writable::finish_writable_write_error(
            writable_id,
            std::ptr::null_mut(),
            f64::from_bits(error),
        );
    }
}

/// The async transformer's returned promise fulfilled — settle the write with
/// the same backpressure gate as the synchronous path.
extern "C" fn transform_write_settle_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe {
        let readable_id = super::captured_stream(closure, 0);
        let promise = perry_runtime::closure::closure_capture_ref(closure, 1) as *mut Promise;
        let writable_id = super::captured_stream(closure, 2);
        settle_transform_write(readable_id, promise);
        transform_write_job_done(writable_id);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The async transformer's returned promise rejected — error the readable side
/// and reject the write (spec: transformResultPromise rejection errors the
/// TransformStream).
extern "C" fn transform_write_settle_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let readable_id = super::captured_stream(closure, 0);
        let promise = perry_runtime::closure::closure_capture_ref(closure, 1) as *mut Promise;
        let writable_id = super::captured_stream(closure, 2);
        transform_write_failed(readable_id, writable_id, promise, reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Consumer progress on a transform's readable side: release parked write
/// promises once its queue has drained (spec: the source pull algorithm sets
/// backpressure = false). Called from the reader-read paths in `streams.rs`,
/// and when either side errors.
pub(super) unsafe fn transform_release_writes(readable_id: usize) {
    set_transform_initial_backpressure(readable_id, false);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, readable_id);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let jobs = scope.root_nanbox_f64(
        with_rs(RsRef(held.id()), |s| s.take_deferred_jobs()).unwrap_or(undefined),
    );
    for k in 0..objects::array_len(jobs.get_nanbox_f64()) {
        let job = closure_of_value(objects::array_get(jobs.get_nanbox_f64(), k));
        perry_runtime::builtins::js_queue_microtask(job as i64);
    }
    let parked = with_rs(RsRef(held.id()), |s| {
        (s.state == ReadableState::Errored || !transform_has_backpressure(s, false))
            .then(|| s.take_parked_writes())
    });
    let parked = scope.root_nanbox_f64(parked.flatten().unwrap_or(undefined));
    for k in 0..objects::array_len(parked.get_nanbox_f64()) {
        let p = state::promise_of(objects::array_get(parked.get_nanbox_f64(), k));
        js_promise_resolve(p, undefined);
    }
}

/// The readable side of the transform `writable_id` belongs to.
fn transform_readable(writable_id: usize) -> Option<usize> {
    transform_of_writable(WsRef(writable_id))
        .and_then(|transform| with_ts(transform, |stream| stream.readable_handle()))
}

/// TransformStreamDefaultSinkAbortAlgorithm: the readable side errors with the
/// abort's reason. The jobs this releases see the writable side errored.
pub(super) unsafe fn transform_abort_readable(writable_id: usize, reason: f64) {
    let Some(readable_id) = transform_readable(writable_id) else {
        return;
    };
    // A cancelled or terminated readable side is closed already, and the
    // chunks a terminated one still holds stay readable.
    if with_rs(RsRef(readable_id), |s| s.state == ReadableState::Readable) == Some(true) {
        if super::tee::tee_delivery_pending(readable_id) {
            // The last chunk still travels to the branches of a tee.
            with_rs(RsRef(readable_id), |s| {
                s.set_pending_error_after_chunks(Some(reason.to_bits()))
            });
            return;
        }
        super::controller::error_readable_stream(readable_id, reason.to_bits());
    } else {
        transform_release_writes(readable_id);
    }
}

/// A closure value back as its raw pointer.
fn closure_of_value(value: f64) -> *mut ClosureHeader {
    state::promise_of(value) as *mut ClosureHeader
}

fn transform_has_backpressure(stream: &ReadableStreamData, initial: bool) -> bool {
    initial || (!stream.chunks_empty() && stream.queue_total_size >= stream.high_water_mark)
}

fn transform_initial_backpressure(readable_id: usize) -> bool {
    transform_of_readable(RsRef(readable_id))
        .and_then(|transform| with_ts(transform, |stream| stream.backpressure))
        .unwrap_or(false)
}

fn set_transform_initial_backpressure(readable_id: usize, value: bool) {
    if let Some(transform) = transform_of_readable(RsRef(readable_id)) {
        with_ts(transform, |stream| stream.backpressure = value);
    }
}

#[cfg(test)]
mod backpressure_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TRANSFORM_CALLS: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn capture_transform(
        _closure: *const ClosureHeader,
        _this: perry_runtime::closure::JsThis,
        _chunk: f64,
        _controller: f64,
    ) -> f64 {
        TRANSFORM_CALLS.fetch_add(1, Ordering::Relaxed);
        f64::from_bits(TAG_UNDEFINED)
    }

    #[test]
    fn default_transform_starts_backpressured_until_read_demand() {
        let _serial = crate::streams::tests::serial_guard();
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let transform = unsafe {
            js_transform_stream_new(undefined, undefined, undefined, undefined, undefined)
        };
        let readable = stream_id(unsafe { js_transform_stream_readable(transform) });

        assert!(transform_initial_backpressure(readable));
        unsafe { transform_release_writes(readable) };
        assert!(!transform_initial_backpressure(readable));
    }

    #[test]
    fn initial_backpressure_defers_transform_until_read_demand() {
        let _serial = crate::streams::tests::serial_guard();
        TRANSFORM_CALLS.store(0, Ordering::Relaxed);
        let transform = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(capture_transform, 2; with_declared(2)),
            0,
        );
        let transform_value = f64::from_bits(JSValue::pointer(transform as *const u8).bits());
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let stream = unsafe {
            js_transform_stream_new(undefined, transform_value, undefined, undefined, undefined)
        };
        let readable = stream_id(unsafe { js_transform_stream_readable(stream) });
        let writable = stream_id(unsafe { js_transform_stream_writable(stream) });
        let write = unsafe { transform_write(writable, 1.0) };

        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(TRANSFORM_CALLS.load(Ordering::Relaxed), 0);
        assert_eq!(perry_runtime::promise::js_promise_state(write), 0);

        unsafe { transform_release_writes(readable) };
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(TRANSFORM_CALLS.load(Ordering::Relaxed), 1);
        assert_eq!(perry_runtime::promise::js_promise_state(write), 1);
    }

    #[test]
    fn abort_rejects_transform_waiting_for_read_demand() {
        let _serial = crate::streams::tests::serial_guard();
        TRANSFORM_CALLS.store(0, Ordering::Relaxed);
        let transform = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(capture_transform, 2; with_declared(2)),
            0,
        );
        let transform_value = f64::from_bits(JSValue::pointer(transform as *const u8).bits());
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let stream = unsafe {
            js_transform_stream_new(undefined, transform_value, undefined, undefined, undefined)
        };
        let writable = stream_id(unsafe { js_transform_stream_writable(stream) });
        let write = unsafe { transform_write(writable, 1.0) };

        unsafe {
            super::writable::js_writable_stream_abort_inner(stream_value(writable), 7.0, true);
        }
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(TRANSFORM_CALLS.load(Ordering::Relaxed), 0);
        assert_eq!(perry_runtime::promise::js_promise_state(write), 2);
        assert_eq!(perry_runtime::promise::js_promise_reason(write), 7.0);
    }
}

pub(super) unsafe fn transform_close(writable_id: usize) -> *mut Promise {
    // #6607 (WHATWG TransformStreamDefaultSinkCloseAlgorithm ordering): the
    // sink close runs only after queued writes complete. `transform_write`
    // defers the transformer invocation through a two-hop microtask job, so a
    // same-run `writer.close()` would otherwise close the readable before the
    // jobs deliver their chunks — controller_enqueue would then silently drop
    // them on a Closed readable. Defer the whole close (flush included)
    // behind the pending jobs; `transform_write_job_done` resumes it.
    if let Some(pending) = with_ws(WsRef(writable_id), |s| s.transform_pending_close).flatten() {
        return pending;
    }
    let promise = js_promise_new();
    let jobs_pending = with_ws(WsRef(writable_id), |s| s.transform_pending_writes).unwrap_or(0) > 0;
    if jobs_pending {
        with_ws(WsRef(writable_id), |s| {
            s.transform_pending_close = Some(promise)
        });
        // Close is requested: writes arriving during the wait must reject
        // ("Stream is closed or closing"), same as the plain-writable path.
        if let Some(s) = ws_rec(WsRef(writable_id)).as_deref_mut() {
            if s.state == WritableState::Writable {
                s.state = WritableState::Closing;
            }
        }
        return promise;
    }
    // The close runs flush() and settles promises: the answer may move.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = scope.root_raw_mut_ptr(promise);
    perform_transform_close(writable_id, promise);
    held.get_raw_mut_ptr()
}

unsafe fn perform_transform_close(writable_id: usize, promise: *mut Promise) {
    let (flush_cb, readable_id, native) = transform_parts(writable_id, |t| t.flush_cb);
    let mut handled_native = false;
    let mut native_error = None;
    if let Some((t_id, mut native)) = native {
        handled_native = true;
        native_error = native_transform_close(&mut native, readable_id).err();
        with_ts(t_id, |t| t.native = Some(native));
    }
    // Writable ProcessClose: the close algorithm (TransformStreamDefaultSink-
    // CloseAlgorithm: flush, then TransformStreamDefaultControllerClear-
    // Algorithms) runs, then the writable's ClearAlgorithms.
    let clear_close_algorithms = || {
        transform_clear_algorithms(writable_id);
        writable_clear_algorithms(writable_id);
    };
    if let Some(error_bits) = native_error {
        clear_close_algorithms();
        error_transform_close(writable_id, readable_id, promise, error_bits);
        return;
    }
    // Invoke the user `flush(controller)`. It may return a promise: e.g.
    // Next.js' `createBufferedTransformStream` buffers chunks in `transform()`
    // and enqueues the coalesced chunk from a `setImmediate`, with `flush()`
    // returning a promise that resolves only once that deferred enqueue runs.
    // Per the WHATWG spec the transformer's flush completion is awaited before
    // the readable side is closed; closing early drops the not-yet-enqueued
    // chunk (the #5989 Next.js `bytes=0` empty-body bug — the buffered HTML
    // never reached `res.write`). So when flush returns a still-pending
    // promise, defer the readable close until it settles.
    // flush() is JS: the readable and the close promise are rooted across it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = super::state::Held::new(&scope, readable_id);
    let promise_root = scope.root_raw_mut_ptr(promise);
    with_ws(WsRef(writable_id), |s| s.transform_running = true);
    let flush_result = if !handled_native && flush_cb != 0 && readable_id != 0 {
        Some(perry_runtime::exception::js_call_catching(|| {
            js_closure_call1(
                flush_cb as *const ClosureHeader,
                perry_runtime::closure::plain_call_receiver(),
                controller_value(readable_id),
            )
        }))
    } else {
        None
    };
    clear_close_algorithms();
    let flush_result = match flush_result {
        Some(Err(reason)) => {
            let promise = promise_root.get_raw_mut_ptr();
            error_transform_close(writable_id, held.id(), promise, reason.to_bits());
            return;
        }
        Some(Ok(result)) => Some(result),
        None => None,
    };
    let readable_id = held.id();
    let promise = promise_root.get_raw_mut_ptr::<Promise>();

    if let Some(fv) = flush_result {
        if perry_runtime::promise::js_value_is_promise(fv) != 0 {
            let inner = js_nanbox_get_pointer(fv) as *mut Promise;
            if !inner.is_null() {
                match perry_runtime::promise::js_promise_state(inner) {
                    // Already fulfilled — nothing deferred; close synchronously.
                    1 => {}
                    // Rejected — error the readable and reject the close request.
                    2 => {
                        let reason = perry_runtime::promise::js_promise_reason(inner);
                        error_transform_close(writable_id, readable_id, promise, reason.to_bits());
                        return;
                    }
                    // Pending — chain the close onto flush's settlement so the
                    // deferred enqueue lands on the still-open readable first.
                    _ => {
                        let inner = scope.root_raw_mut_ptr(inner);
                        let handler = |info| {
                            let cb = js_closure_alloc(info, 3);
                            super::capture_stream(cb, 0, writable_id);
                            super::capture_stream(cb, 1, held.id());
                            perry_runtime::closure::closure_set_capture_ref(
                                cb,
                                2,
                                promise_root.get_raw_mut_ptr::<Promise>() as i64,
                            );
                            cb
                        };
                        let fulfill = scope.root_raw_mut_ptr(handler(perry_runtime::fn_info!(
                            transform_flush_fulfilled,
                            1
                        )));
                        let reject = handler(perry_runtime::fn_info!(transform_flush_rejected, 1));
                        let _ = js_promise_then(
                            inner.get_raw_mut_ptr(),
                            fulfill.get_raw_mut_ptr::<ClosureHeader>(),
                            reject,
                        );
                        return;
                    }
                }
            }
        }
    }

    finish_transform_close(writable_id, readable_id, promise);
}

/// Close a TransformStream's writable side once `flush()` has settled: close
/// the readable (delivering any chunk flush enqueued, possibly from a deferred
/// `setImmediate`), mark the writable closed, and resolve both its closed
/// promise and the close-request promise the caller (pipeTo/writer.close) is
/// awaiting.
unsafe fn finish_transform_close(
    writable_id: usize,
    readable_id: usize,
    close_promise: *mut Promise,
) {
    // flush() errored the stream, or it was aborted meanwhile.
    if let Some(error) = errored_readable_reason(RsRef(readable_id)) {
        error_transform_close(writable_id, readable_id, close_promise, error.to_bits());
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let close_promise = scope.root_raw_mut_ptr(close_promise);
    // A close that succeeds wins over the abort that waited for it.
    let waiting = with_ws(WsRef(writable_id), |s| s.transform_pending_abort.take())
        .flatten()
        .map(|answer| scope.root_raw_mut_ptr(answer));
    if readable_id != 0 {
        js_readable_stream_controller_close(controller_value(readable_id));
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    js_promise_resolve(close_promise.get_raw_mut_ptr(), undefined);
    if let Some(answer) = waiting {
        js_promise_resolve(answer.get_raw_mut_ptr(), undefined);
    }
    writable::finish_writable_close_success(writable_id, std::ptr::null_mut());
}

/// Error a TransformStream whose `flush()` failed: both sides, `closed` and
/// the close-request promise.
unsafe fn error_transform_close(
    writable_id: usize,
    readable_id: usize,
    close_promise: *mut Promise,
    reason_bits: u64,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_u64(reason_bits);
    let close_promise = scope.root_raw_mut_ptr(close_promise);
    super::controller::error_if_open(readable_id, reason.get_nanbox_f64());
    transform_error_writable(writable_id, reason.get_nanbox_f64());
    js_promise_reject(close_promise.get_raw_mut_ptr(), reason.get_nanbox_f64());
    settle_waiting_abort(writable_id);
    finish_pending_error(writable_id);
}

extern "C" fn transform_flush_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        let writable_id = super::captured_stream(closure, 0);
        let readable_id = super::captured_stream(closure, 1);
        let close_promise = perry_runtime::closure::closure_capture_ref(closure, 2) as *mut Promise;
        finish_transform_close(writable_id, readable_id, close_promise);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn transform_flush_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        let writable_id = super::captured_stream(closure, 0);
        let readable_id = super::captured_stream(closure, 1);
        let close_promise = perry_runtime::closure::closure_capture_ref(closure, 2) as *mut Promise;
        error_transform_close(writable_id, readable_id, close_promise, reason.to_bits());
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

unsafe fn native_transform_write(
    native: &mut NativeTransformKind,
    readable_id: usize,
    chunk: f64,
) -> Result<(), u64> {
    match native {
        NativeTransformKind::TextEncoder => {
            // Coercion runs JS and the chunk allocates: the readable is read
            // back from its root.
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let held = state::Held::new(&scope, readable_id);
            let text = js_string_value_to_string(chunk, true).unwrap_or_default();
            let bytes = alloc_uint8array_from_bytes(text.as_bytes());
            js_readable_stream_controller_enqueue(
                controller_value(held.id()),
                f64::from_bits(bytes),
            );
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
            let bytes = read_bytes_from_chunk(chunk.to_bits()).ok_or_else(|| {
                make_type_error_with_code(
                    "The \"chunk\" argument must be an instance of Buffer, TypedArray, DataView, or ArrayBuffer",
                    "ERR_INVALID_ARG_TYPE",
                )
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
        NativeTransformKind::TextEncoder => Ok(()),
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
    let label_text = if perry_runtime::string::asymmetric_key_meta(label).is_some() {
        "[object KeyObject]".to_string()
    } else {
        js_string_value_to_string(label, true).unwrap_or_default()
    };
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

unsafe fn build_native_transform_object(object_value: f64, native: NativeTransformKind) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object_value);
    let handle = alloc_transform_stream(0, 0, 0, Some(native), 1.0);
    let handle = scope.root_nanbox_f64(handle);
    let readable = js_transform_stream_readable(handle.get_nanbox_f64());
    attach_stream_field(object.get_nanbox_f64(), b"readable", readable);
    let writable = js_transform_stream_writable(handle.get_nanbox_f64());
    attach_stream_field(object.get_nanbox_f64(), b"writable", writable);
    object.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_stream_web_text_encoder_stream_new() -> f64 {
    let object = perry_runtime::object::js_text_encoder_stream_new();
    attach_stream_string_field(object, b"encoding", b"utf-8");
    build_native_transform_object(object, NativeTransformKind::TextEncoder)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_stream_web_text_decoder_stream_new(label: f64, options: f64) -> f64 {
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
pub unsafe extern "C" fn js_stream_web_compression_stream_new(format: f64) -> f64 {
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
pub unsafe extern "C" fn js_stream_web_decompression_stream_new(format: f64) -> f64 {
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
