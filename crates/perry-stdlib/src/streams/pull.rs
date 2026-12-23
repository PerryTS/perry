//! The readable side's underlying-source driver: `start()`, the pull microtask and its settlement, and draining the read requests a close or error leaves pending.

use super::{
    build_iter_result, byob, controller_value, error_readable_stream, js_closure_alloc,
    js_closure_call0, js_closure_call1, js_closure_get_capture_ptr, js_closure_set_capture_ptr,
    js_promise_reject, js_promise_resolve, js_promise_then, js_readable_stream_controller_close,
    js_readable_stream_controller_enqueue, js_value_is_promise, native, readable_clear_algorithms,
    rs_rec, tee, tee_source_of, transform_clear_algorithms, transform_writable_for_readable,
    ClosureHeader, JsFunctionInfo, Promise, ReadableState, RsRef, TAG_UNDEFINED,
};
use super::{capture_stream, captured_stream, objects, state, stream_value, with_rs};

/// Run the source's `start(controller)`; returns the stream's ref after it
/// (the call runs JS, so the stream is rooted across it and may have moved).
pub(super) unsafe fn invoke_start(stream_id: usize) -> usize {
    let (cb, controller) = {
        match rs_rec(RsRef(stream_id)).as_deref_mut() {
            Some(s) if !s.started => {
                s.started = true;
                (s.start_cb(), controller_value(stream_id))
            }
            _ => return stream_id,
        }
    };
    if cb == 0 {
        return stream_id;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    js_closure_call1(
        cb as *const ClosureHeader,
        perry_runtime::closure::plain_call_receiver(),
        controller,
    );
    held.id()
}

pub(super) extern "C" fn readable_pull_microtask(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let stream_id = captured_stream(closure, 0);
        let cb = perry_runtime::closure::closure_capture_ref(closure, 1);
        let pull_returns_byte_chunk = js_closure_get_capture_ptr(closure, 2) != 0;
        let should_pull = {
            match rs_rec(RsRef(stream_id)).as_deref_mut() {
                Some(s) if s.state == ReadableState::Readable && s.pulling => {
                    s.pull_again = false;
                    true
                }
                Some(s) => {
                    s.pulling = false;
                    false
                }
                None => false,
            }
        };
        if should_pull {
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
            // pull() ran JS: the stream may have moved.
            let stream_id = held.id();
            match pull_outcome {
                Ok(result) => {
                    if js_value_is_promise(result) != 0 {
                        let promise =
                            perry_runtime::value::js_nanbox_get_pointer(result) as *mut Promise;
                        if !promise.is_null() {
                            let fulfilled = readable_pull_settled_closure(
                                perry_runtime::fn_info!(readable_pull_fulfilled, 1; with_declared(1)),
                                stream_id,
                            );
                            let rejected = readable_pull_settled_closure(
                                perry_runtime::fn_info!(readable_pull_rejected, 1; with_declared(1)),
                                stream_id,
                            );
                            let _ = js_promise_then(promise, fulfilled, rejected);
                            return f64::from_bits(TAG_UNDEFINED);
                        }
                    }
                    let again = with_rs(RsRef(stream_id), |s| {
                        s.pulling = false;
                        std::mem::take(&mut s.pull_again) || s.body_consumer.is_some()
                    });
                    if again == Some(true) {
                        maybe_pull(stream_id);
                    }
                }
                Err(exc) => {
                    if let Some(s) = rs_rec(RsRef(stream_id)).as_deref_mut() {
                        s.pulling = false;
                    }
                    error_readable_stream(stream_id, exc.to_bits());
                }
            }
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn readable_pull_settled_closure(
    info: *const JsFunctionInfo,
    stream_id: usize,
) -> *mut ClosureHeader {
    let closure = js_closure_alloc(info, 1);
    capture_stream(closure, 0, stream_id);
    closure
}

pub(super) extern "C" fn readable_pull_fulfilled(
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

pub(super) extern "C" fn readable_pull_rejected(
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

pub(super) unsafe fn maybe_pull_inner(stream_id: usize, force: bool) {
    if native::pull_native(stream_id) {
        return;
    }
    // ShouldCallPull (#4915): a parked read request always justifies a
    // pull (this is what drives byte streams with highWaterMark 0 — the
    // pull only fires once a `read()` / `read(view)` is waiting);
    // otherwise pull while the queue is under the highWaterMark. `force`
    // (drain path) pulls whenever the queue is empty regardless of strategy.
    let has_byob_pending = byob::has_pending(stream_id);
    let (cb, controller, should_pull, pull_returns_byte_chunk) = {
        match rs_rec(RsRef(stream_id)).as_deref_mut() {
            Some(s) if s.state == ReadableState::Readable && s.started => {
                let has_read_request =
                    !(s.read_request_count() == 0) || s.body_consumer.is_some() || has_byob_pending;
                let need = (force && s.chunks_empty())
                    || has_read_request
                    || (s.chunks_empty() && s.high_water_mark > 0.0)
                    || (!s.chunks_empty() && s.queue_total_size < s.high_water_mark);
                if s.pulling {
                    s.pull_again |= need && s.is_byte_stream;
                    (0, 0.0, false, false)
                } else if need && s.pull_cb() != 0 {
                    s.pulling = true;
                    (
                        s.pull_cb(),
                        stream_value(stream_id),
                        true,
                        s.pull_returns_byte_chunk,
                    )
                } else {
                    (0, 0.0, false, false)
                }
            }
            _ => (0, 0.0, false, false),
        }
    };
    if !should_pull {
        return;
    }
    let pull = js_closure_alloc(
        perry_runtime::fn_info!(readable_pull_microtask, 0; with_declared(0)),
        3,
    );
    js_closure_set_capture_ptr(pull, 0, controller.to_bits() as i64);
    perry_runtime::closure::closure_set_capture_ref(pull, 1, cb);
    perry_runtime::closure::closure_set_capture_word(
        pull,
        2,
        if pull_returns_byte_chunk { 1 } else { 0 },
    );
    perry_runtime::builtins::js_queue_microtask(pull as i64);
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
