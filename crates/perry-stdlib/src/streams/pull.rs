//! The readable side's underlying-source driver: `start()`, the pull microtask and its settlement, and draining the read requests a close or error leaves pending.

use super::{
    box_promise, build_iter_result, byob, controller_value, error_readable_stream,
    js_closure_alloc, js_closure_call0, js_closure_call1, js_promise_reject, js_promise_resolve,
    js_promise_then, js_readable_stream_controller_close, js_readable_stream_controller_enqueue,
    js_readable_stream_controller_error, js_value_is_promise, native, readable_clear_algorithms,
    rs_rec, tee, tee_source_of, transform_clear_algorithms, transform_writable_for_readable,
    ClosureHeader, JsFunctionInfo, Promise, ReadableState, RsRef, TAG_UNDEFINED,
};
use super::{capture_stream, captured_stream, objects, state, with_rs};
use perry_runtime::promise::async_step::js_async_fn_result;

/// Run the source's `start(controller)`; returns the stream's ref after it
/// (the call runs JS, so the stream is rooted across it and may have moved).
/// `started` waits for the result to settle, and with it the first `pull()`.
pub(super) unsafe fn invoke_start(stream_id: usize) -> usize {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let cb = with_rs(RsRef(stream_id), |s| s.start_cb()).unwrap_or(0);
    let result = if cb == 0 {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        js_closure_call1(
            cb as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
            controller_value(stream_id),
        )
    };
    // Only `pull()` reads the flag, and only an object can still reject.
    if !perry_runtime::JSValue::from_bits(result.to_bits()).is_pointer()
        && with_rs(RsRef(held.id()), |s| {
            s.started = s.pull_cb() == 0;
            s.started
        }) != Some(false)
    {
        return held.id();
    }
    let result = scope.root_nanbox_f64(result);
    let start = perry_runtime::exception::js_call_catching(|| {
        box_promise(js_async_fn_result(result.get_nanbox_f64()))
    });
    react(
        start.unwrap_or_else(|reason| {
            box_promise(perry_runtime::promise::js_promise_rejected(reason))
        }),
        &held,
        perry_runtime::fn_info!(readable_start_fulfilled, 1; with_declared(1)),
        perry_runtime::fn_info!(readable_start_rejected, 1; with_declared(1)),
    );
    held.id()
}

/// Run `fulfilled` or `rejected`, which capture the stream, once `promise` settles.
unsafe fn react(
    promise: f64,
    held: &state::Held<'_>,
    fulfilled: *const JsFunctionInfo,
    rejected: *const JsFunctionInfo,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise);
    let fulfilled = scope.root_raw_mut_ptr(stream_closure(fulfilled, held));
    let rejected = stream_closure(rejected, held);
    js_promise_then(
        perry_runtime::value::js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut Promise,
        fulfilled.get_raw_mut_ptr(),
        rejected,
    );
}

extern "C" fn readable_start_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    let stream_id = captured_stream(closure, 0);
    let force = with_rs(RsRef(stream_id), |s| {
        s.started = true;
        std::mem::take(&mut s.forced_before_start)
    });
    if begin_pull(stream_id, force == Some(true)) {
        unsafe { run_pull(stream_id) };
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_start_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        js_readable_stream_controller_error(controller_value(captured_stream(closure, 0)), reason)
    }
}

extern "C" fn readable_pull_microtask(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe { run_pull(captured_stream(closure, 0)) };
    f64::from_bits(TAG_UNDEFINED)
}

/// Call the source's `pull()` for a [`begin_pull`] that said yes. A stream
/// that closed or errored since has no more use for it.
unsafe fn run_pull(stream_id: usize) {
    let source = with_rs(RsRef(stream_id), |s| {
        s.pulling = s.pulling && s.state == ReadableState::Readable && s.pull_cb() != 0;
        s.pulling.then(|| (s.pull_cb(), s.pull_returns_byte_chunk))
    });
    let Some((cb, pull_returns_byte_chunk)) = source.flatten() else {
        return;
    };
    // A Web Streams `pull()` that throws must ERROR the stream (its
    // pending reads reject with the exception) — it must NOT `longjmp`
    // past this Rust microtask frame. Without the local trap the throw
    // unwinds to the microtask loop, skipping the `pulling = false`
    // reset (and any live frames), leaving the stream wedged and, under
    // concurrency, crashing the process. Catch it here and route to the
    // spec error path so `reader.read()` rejects and the consumer's own
    // handler surfaces the error, exactly as Node does.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let pull_outcome = perry_runtime::exception::js_call_catching(|| {
        if pull_returns_byte_chunk {
            pull_deferred_byte_chunk(stream_id, cb);
            f64::from_bits(TAG_UNDEFINED)
        } else {
            js_closure_call1(
                cb as *const ClosureHeader,
                perry_runtime::closure::plain_call_receiver(),
                controller_value(stream_id),
            )
        }
    });
    match pull_outcome {
        Ok(result) if js_value_is_promise(result) != 0 => react(
            result,
            &held,
            perry_runtime::fn_info!(readable_pull_fulfilled, 1; with_declared(1)),
            perry_runtime::fn_info!(readable_pull_rejected, 1; with_declared(1)),
        ),
        Ok(_) => {
            let again = with_rs(RsRef(held.id()), |s| {
                s.pulling = false;
                std::mem::take(&mut s.pull_again) || s.body_consumer.is_some()
            });
            if again == Some(true) {
                maybe_pull(held.id());
            }
        }
        Err(exc) => {
            with_rs(RsRef(held.id()), |s| s.pulling = false);
            error_readable_stream(held.id(), exc.to_bits());
        }
    }
}

/// A closure over the stream alone, for a reaction or a microtask.
fn stream_closure(info: *const JsFunctionInfo, held: &state::Held<'_>) -> *mut ClosureHeader {
    let closure = js_closure_alloc(info, 1);
    capture_stream(closure, 0, held.id());
    closure
}

extern "C" fn readable_pull_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe {
        let stream_id = captured_stream(closure, 0);
        // A byte stream pulls again only when something asked for more since;
        // a tee and a body consumer drive their source without asking.
        let again = with_rs(RsRef(stream_id), |s| {
            s.pulling = false;
            std::mem::take(&mut s.pull_again)
                || !s.is_byte_stream
                || s.body_consumer.is_some()
                || s.tee_branches().is_some()
        });
        if again == Some(true) {
            maybe_pull(stream_id);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_pull_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let stream_id = captured_stream(closure, 0);
        let should_error = {
            match rs_rec(RsRef(stream_id)).as_deref_mut() {
                Some(stream) => {
                    stream.pulling = false;
                    stream.state == ReadableState::Readable
                }
                None => false,
            }
        };
        if should_error {
            error_readable_stream(stream_id, reason.to_bits());
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(crate) unsafe fn maybe_pull(stream_id: usize) {
    // #5989: a read on a tee branch pulls its SOURCE — the branch carries no
    // `pull_cb` of its own; the source's enqueue fans the chunk out to both
    // branches. `force` so a highWaterMark-0 flight producer actually pulls.
    if let Some(source) = tee_source_of(stream_id) {
        // Tick parity: a demand-initiated pull travels TWO microtask cycles
        // (Node's sourceReader.read() resolution + .then(fanout) reaction);
        // buffered chunks + close discovery included. A live producer is
        // driven from the pull job.
        tee::tee_schedule_pull_demand(source);
        return;
    }
    maybe_pull_inner(stream_id, false);
}

/// `maybe_pull` that pulls whenever the source can produce more, ignoring the
/// highWaterMark / read-request gate. Used by the synchronous body drain
/// (`new Response(stream)` / `new Request(url, { body: stream })`): that drain
/// has no parked reader, so for a `highWaterMark: 0` stream the normal
/// `maybe_pull` would refuse to pull and the body would drain EMPTY (CodeRabbit
/// #5776). Forcing the pull when the queue is empty drives such a stream to
/// completion regardless of its strategy.
pub(crate) unsafe fn maybe_pull_force(stream_id: usize) {
    if let Some(source) = tee_source_of(stream_id) {
        tee::tee_schedule_pull_demand(source);
        return;
    }
    maybe_pull_inner(stream_id, true);
}

unsafe fn maybe_pull_inner(stream_id: usize, force: bool) {
    if native::pull_native(stream_id) || !begin_pull(stream_id, force) {
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let pull = stream_closure(
        perry_runtime::fn_info!(readable_pull_microtask, 0; with_declared(0)),
        &held,
    );
    perry_runtime::builtins::js_queue_microtask(pull as i64);
}

/// ShouldCallPull (#4915): a parked read request always justifies a
/// pull (this is what drives byte streams with highWaterMark 0 — the
/// pull only fires once a `read()` / `read(view)` is waiting);
/// otherwise pull while the queue is under the highWaterMark. `force`
/// (drain path) pulls whenever the queue is empty regardless of strategy.
/// True marks the stream as pulling: the caller runs the pull, now or in a
/// microtask, and the decision is not taken again there.
fn begin_pull(stream_id: usize, force: bool) -> bool {
    let has_byob_pending = byob::has_pending(stream_id);
    with_rs(RsRef(stream_id), |s| {
        if s.state != ReadableState::Readable {
            return false;
        }
        if !s.started {
            // A forced pull leaves no parked request behind for the start to see.
            s.forced_before_start |= force;
            return false;
        }
        let has_read_request =
            !(s.read_request_count() == 0) || s.body_consumer.is_some() || has_byob_pending;
        let need = (force && s.chunks_empty())
            || has_read_request
            || (s.chunks_empty() && s.high_water_mark > 0.0)
            || (!s.chunks_empty() && s.queue_total_size < s.high_water_mark);
        if s.pulling {
            s.pull_again |= need && s.is_byte_stream;
            return false;
        }
        s.pulling = need && s.pull_cb() != 0;
        s.pulling
    })
    .unwrap_or(false)
}

pub(super) unsafe fn pull_deferred_byte_chunk(stream_id: usize, cb: i64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let chunk = js_closure_call0(
        cb as *const ClosureHeader,
        perry_runtime::closure::plain_call_receiver(),
    );
    let stream_id = held.id();
    if chunk.to_bits() == TAG_UNDEFINED {
        let _ = js_readable_stream_controller_close(controller_value(stream_id));
    } else {
        let _ = js_readable_stream_controller_enqueue(controller_value(stream_id), chunk);
    }
}

pub(super) unsafe fn close_pending(stream_id: usize) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    byob::close_pending_byob(held.id(), true);
    close_read_requests(held.id());
}

/// ReadableStreamClose: a byte stream's parked BYOB reads stay, for the source
/// to answer with `respond(0)`.
pub(super) unsafe fn close_read_requests(stream_id: usize) {
    // Every allocation below can move the stream; its ref is read back from
    // this root.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    native::advance_body(stream_id);
    settle_read_requests(held.id());
    // ReadableStreamClose with the queue drained (or after the cancel
    // algorithm ran): the controller's ClearAlgorithms step.
    readable_clear_algorithms(held.id());
}

/// Settle the parked default reads as done.
pub(super) unsafe fn settle_read_requests(stream_id: usize) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    // The detached batch keeps its promises alive while each result
    // allocates; it is rooted and each promise is read after the result.
    let promises = scope.root_nanbox_f64(
        with_rs(RsRef(held.id()), |s| s.take_read_requests())
            .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );
    for k in 0..objects::array_len(promises.get_nanbox_f64()) {
        #[cfg(test)]
        super::pipe_gc::collect_at(super::pipe_gc::Point::IterResult);
        let result = build_iter_result(TAG_UNDEFINED, true);
        let p = state::promise_of(objects::array_get(promises.get_nanbox_f64(), k));
        js_promise_resolve(p, f64::from_bits(result));
    }
}

pub(super) unsafe fn error_pending(stream_id: usize, reason_bits: u64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_u64(reason_bits);
    let held = state::Held::new(&scope, stream_id);
    native::advance_body(stream_id);
    // The detached batch, rooted as in close_pending.
    let promises = scope.root_nanbox_f64(
        with_rs(RsRef(held.id()), |s| s.take_read_requests())
            .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );
    for k in 0..objects::array_len(promises.get_nanbox_f64()) {
        let p = state::promise_of(objects::array_get(promises.get_nanbox_f64(), k));
        js_promise_reject(p, f64::from_bits(reason.get_nanbox_u64()));
    }
    byob::error_pending_byob(held.id(), reason.get_nanbox_u64());
    // ReadableStreamDefaultControllerError / ReadableByteStreamControllerError
    // clear the source algorithms; on a TransformStream's readable side this
    // is TransformStreamError, which clears the transformer's too.
    readable_clear_algorithms(held.id());
    if let Some(writable_id) = transform_writable_for_readable(held.id()) {
        transform_clear_algorithms(writable_id);
    }
}
