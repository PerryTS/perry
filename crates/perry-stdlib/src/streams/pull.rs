//! The readable side's underlying-source driver: `start()`, the call of `pull()` and its settlement, and draining the read requests a close or error leaves pending.

use super::{
    ClosureHeader, JsFunctionInfo, JsThis, Promise, ReadableState, RsRef, TAG_UNDEFINED, TsRef,
    box_promise, build_iter_result, byob, controller_value, error_readable_stream,
    js_closure_alloc, js_closure_call0, js_closure_call1, js_promise_new, js_promise_reject,
    js_promise_resolve, js_promise_then, js_readable_stream_controller_close,
    js_readable_stream_controller_enqueue, js_readable_stream_controller_error,
    js_value_is_promise, native, readable_clear_algorithms, tee, tee_source_of, transform,
};
use super::{capture_stream, captured_stream, controller::error_if_open, objects, state, with_rs};
use perry_runtime::promise::async_step::js_async_fn_result;

/// Run the source's `start(controller)`; returns the stream's ref after it
/// (the call runs JS, so the stream is rooted across it and may have moved).
/// `started` waits for the result to settle, and with it the first `pull()`.
pub(super) unsafe fn invoke_start(stream_id: usize) -> usize {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let (cb, source) = with_rs(RsRef(stream_id), |s| (s.start_cb(), s.source()))
        .unwrap_or((0, f64::from_bits(TAG_UNDEFINED)));
    let result = if cb == 0 {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        js_closure_call1(
            cb as *const ClosureHeader,
            JsThis::from_f64(source),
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
    with_rs(RsRef(stream_id), |s| s.started = true);
    if begin_pull(stream_id) {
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

/// `pull()` returned no promise: it settles in a microtask, as a resolved
/// promise would.
extern "C" fn readable_pull_returned(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe { pull_settled(captured_stream(closure, 0)) };
    f64::from_bits(TAG_UNDEFINED)
}

/// What a pull algorithm of the runtime returns when it calls [`pull_settled`]
/// itself: the array hole, which no program value is.
pub(super) const PULL_PARKED: u64 = 0x7FFC_0000_0000_0010;

/// Call the source's `pull()` for a [`begin_pull`] that said yes. A stream
/// that closed or errored since has no more use for it.
unsafe fn run_pull(stream_id: usize) {
    let source = with_rs(RsRef(stream_id), |s| {
        s.pulling = s.pulling && s.state == ReadableState::Readable && s.pull_cb() != 0;
        s.pulling
            .then(|| (s.pull_cb(), s.source(), s.pull_returns_byte_chunk))
    });
    let Some((cb, source, pull_returns_byte_chunk)) = source.flatten() else {
        return;
    };
    // A `pull()` that throws must ERROR the stream (its pending reads reject
    // with the exception); it must not unwind past this frame into the
    // `read()` or `enqueue()` that called it. It counts as a rejected promise,
    // so the stream errors in a microtask.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let pull_outcome = perry_runtime::exception::js_call_catching(|| {
        if pull_returns_byte_chunk {
            pull_deferred_byte_chunk(stream_id, cb);
            f64::from_bits(TAG_UNDEFINED)
        } else {
            js_closure_call1(
                cb as *const ClosureHeader,
                JsThis::from_f64(source),
                controller_value(stream_id),
            )
        }
    });
    match pull_outcome {
        Ok(result) if result.to_bits() == PULL_PARKED => {}
        Ok(result) if js_value_is_promise(result) != 0 => react(
            result,
            &held,
            perry_runtime::fn_info!(readable_pull_fulfilled, 1; with_declared(1)),
            perry_runtime::fn_info!(readable_pull_rejected, 1; with_declared(1)),
        ),
        Ok(_) => {
            let settled = stream_closure(
                perry_runtime::fn_info!(readable_pull_returned, 0; with_declared(0)),
                &held,
            );
            perry_runtime::builtins::js_queue_microtask(settled as i64);
        }
        Err(exc) => {
            let exc = scope.root_nanbox_f64(exc);
            let promise = scope.root_raw_mut_ptr(js_promise_new());
            js_promise_reject(promise.get_raw_mut_ptr(), exc.get_nanbox_f64());
            react(
                box_promise(promise.get_raw_mut_ptr()),
                &held,
                perry_runtime::fn_info!(readable_pull_fulfilled, 1; with_declared(1)),
                perry_runtime::fn_info!(readable_pull_rejected, 1; with_declared(1)),
            );
        }
    }
}

/// A closure over the stream alone, for a reaction or a microtask.
fn stream_closure(info: *const JsFunctionInfo, held: &state::Held<'_>) -> *mut ClosureHeader {
    let closure = js_closure_alloc(info, 1);
    capture_stream(closure, 0, held.id());
    closure
}

/// The source's `pull()` ended: it runs again only when something asked for
/// more since it began.
pub(super) unsafe fn pull_settled(stream_id: usize) {
    if with_rs(RsRef(stream_id), |s| {
        s.pulling = false;
        std::mem::take(&mut s.pull_again)
    }) == Some(true)
    {
        maybe_pull(stream_id);
    }
}

extern "C" fn readable_pull_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe { pull_settled(captured_stream(closure, 0)) };
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_pull_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let stream_id = captured_stream(closure, 0);
        with_rs(RsRef(stream_id), |s| s.pulling = false);
        error_if_open(stream_id, reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// ReadableStreamDefaultControllerCallPullIfNeeded and its byte twin: runs
/// after a read, an enqueue and a settled `pull()`. The source's `pull()` runs
/// before this returns, so the caller roots what it still needs.
pub(crate) unsafe fn maybe_pull(stream_id: usize) {
    // A tee branch has no `pull()` of its own: a read on it pulls its SOURCE,
    // whose chunks reach both branches.
    if let Some(source) = tee_source_of(stream_id) {
        tee::tee_schedule_pull_demand(source);
        return;
    }
    if raise_error_after_chunks(stream_id) {
        return;
    }
    if native::pull_native(stream_id) || !begin_pull(stream_id) {
        return;
    }
    if let Some(owner) = with_rs(RsRef(stream_id), |s| s.owner_transform).flatten() {
        transform::source_pull(TsRef(owner));
        return;
    }
    run_pull(stream_id);
}

/// The tee of the stream had a chunk on its way when the stream failed: it
/// errors once that chunk reached the branches that wait for it. True when
/// there is such an error, raised or not.
pub(super) unsafe fn raise_error_after_chunks(stream_id: usize) -> bool {
    let waits = tee::tee_delivery_pending(stream_id);
    let error = with_rs(RsRef(stream_id), |s| {
        if s.state != ReadableState::Readable || !s.chunks_empty() {
            return None;
        }
        if waits {
            return s.pending_error_after_chunks().map(|_| None);
        }
        s.take_pending_error_after_chunks().map(Some)
    });
    match error.flatten() {
        Some(Some(error)) => {
            error_readable_stream(stream_id, error);
            true
        }
        Some(None) => true,
        None => false,
    }
}

/// A read waits for the stream's next bytes. A body consumer waits for every
/// chunk, and a tee's source has a read waiting while a branch does.
pub(super) fn read_waits(stream_id: usize) -> bool {
    with_rs(RsRef(stream_id), |s| {
        s.body_consumer.is_some() || s.read_request_count() != 0
    })
    .unwrap_or(false)
        || byob::has_pending(stream_id)
        || tee::tee_source_read_waits(stream_id)
}

/// ReadableStreamDefaultControllerShouldCallPull: a waiting read justifies a
/// pull, and so does a queue under the high water mark. The settled `start()`
/// asks again.
pub(super) fn should_call_pull(stream_id: usize) -> bool {
    let own = with_rs(RsRef(stream_id), |s| {
        if s.state != ReadableState::Readable
            || !s.started
            || s.pending_error_after_chunks().is_some()
        {
            return Some(false);
        }
        (s.queue_total_size < s.high_water_mark).then_some(true)
    });
    own.unwrap_or(Some(false))
        .unwrap_or_else(|| read_waits(stream_id))
}

/// True marks the stream as pulling: the caller runs the pull. A request made while
/// a pull runs is remembered for [`pull_settled`].
fn begin_pull(stream_id: usize) -> bool {
    let need = should_call_pull(stream_id);
    with_rs(RsRef(stream_id), |s| {
        if s.pull_cb() == 0 && s.owner_transform.is_none() {
            return false;
        }
        if s.pulling {
            s.pull_again |= need;
            return false;
        }
        s.pulling = need;
        need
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
    let count = objects::array_len(promises.get_nanbox_f64());
    for k in 0..count {
        #[cfg(test)]
        super::pipe_gc::collect_at(super::pipe_gc::Point::IterResult);
        let result = build_iter_result(TAG_UNDEFINED, true);
        let p = state::promise_of(objects::array_get(promises.get_nanbox_f64(), k));
        js_promise_resolve(p, f64::from_bits(result));
    }
    if count != 0 {
        super::reader::release_ended_iterator(&held);
    }
}

pub(super) unsafe fn error_pending(stream_id: usize, reason_bits: u64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_u64(reason_bits);
    let held = state::Held::new(&scope, stream_id);
    native::advance_body(stream_id);
    if super::reader::reject_read_requests(&held, &reason) {
        super::reader::release_ended_iterator(&held);
    }
    byob::error_pending_byob(held.id(), reason.get_nanbox_u64());
    // ReadableStreamDefaultControllerError / ReadableByteStreamControllerError
    // clear the source algorithms.
    readable_clear_algorithms(held.id());
}
