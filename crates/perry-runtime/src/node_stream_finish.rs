//! Writable completion and Transform finalization, shared by JS and payload streams.
use super::*;

pub(in crate::node_stream) fn schedule_writable_finish(stream: f64, callback: Option<f64>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    let st = &stream;
    let cb = || {
        let value = callback.get_nanbox_f64();
        is_callable_value(value).then_some(value)
    };
    if has_truthy_hidden(st.get_nanbox_f64(), hidden_finish_emitted_key())
        || has_truthy_hidden(st.get_nanbox_f64(), hidden_finish_scheduled_key())
        || has_truthy_hidden(st.get_nanbox_f64(), hidden_writable_final_pending_key())
    {
        return;
    }
    if let Some(final_callback) = writable_hidden_final(st.get_nanbox_f64()) {
        let final_callback = scope.root_nanbox_f64(final_callback);
        if !has_truthy_hidden(st.get_nanbox_f64(), hidden_writable_final_invoked_key()) {
            set_hidden_value(
                st.get_nanbox_f64(),
                hidden_writable_final_invoked_key(),
                f64::from_bits(TAG_TRUE),
            );
            set_hidden_value(
                st.get_nanbox_f64(),
                hidden_writable_final_pending_key(),
                f64::from_bits(TAG_TRUE),
            );
            set_pending_writable_finish_callback(st.get_nanbox_f64(), cb());
            let done = js_closure_alloc(crate::fn_info!(ns_writable_final_callback_done, 1), 1);
            js_closure_set_capture_f64(done, 0, st.get_nanbox_f64());
            let cb_value = f64::from_bits(JSValue::pointer(done as *const u8).bits());
            super::write_state::set_writable_sync(st.get_nanbox_f64(), true);
            unsafe {
                let _ = crate::closure::native_call_value_this(
                    final_callback.get_nanbox_f64(),
                    crate::closure::JsThis::from_f64(st.get_nanbox_f64()),
                    [cb_value].as_ptr(),
                    1,
                );
            }
            super::write_state::set_writable_sync(st.get_nanbox_f64(), false);
            return;
        }
    }
    // Kept on the stream, where `destroy()` finds it (`error_buffer`).
    set_pending_writable_finish_callback(st.get_nanbox_f64(), cb());
    // node's `needFinish`: a stream that failed has no 'prefinish' or 'finish'.
    if stream_errored(st.get_nanbox_f64()) {
        return;
    }
    set_hidden_value(
        st.get_nanbox_f64(),
        hidden_finish_scheduled_key(),
        f64::from_bits(TAG_TRUE),
    );
    emit_stream_event_via_method(st.get_nanbox_f64(), literal_string_value(b"prefinish"));
    let closure = js_closure_alloc(crate::fn_info!(ns_writable_finish_microtask, 0), 1);
    js_closure_set_capture_ptr(closure, 0, (st.get_nanbox_f64()).to_bits() as i64);
    if has_truthy_hidden(st.get_nanbox_f64(), hidden_writable_final_invoked_key())
        && crate::node_stream::native_hooks::hooks_of(st.get_nanbox_f64())
            .is_some_and(|h| h.timing == crate::node_stream::native_hooks::StepTiming::DEFERRED)
    {
        // A deferred binding whose _final has completed queues writable
        // finish before Promise continuations from that task. The default
        // Transform final queues readable end first through the normal queue.
        crate::builtins::js_queue_next_tick(closure as i64);
    } else {
        crate::builtins::js_queue_microtask(closure as i64);
    }
}

pub(in crate::node_stream) fn schedule_writable_finish_then_transform_end(
    stream: f64,
    callback: Option<f64>,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    let st = &stream;
    let cb = || {
        let value = callback.get_nanbox_f64();
        is_callable_value(value).then_some(value)
    };
    // node's Transform `final` pushes `null` (queueing the readable `end`)
    // before its callback lets `finish` go, so `end` is queued first when no
    // user `_final` stands in between.
    if is_transform_stream(st.get_nanbox_f64())
        && !has_truthy_hidden(st.get_nanbox_f64(), hidden_transform_finishing_key())
        && !has_truthy_hidden(st.get_nanbox_f64(), hidden_writable_final_pending_key())
        && (writable_hidden_final(st.get_nanbox_f64()).is_none()
            || has_truthy_hidden(st.get_nanbox_f64(), hidden_writable_final_invoked_key()))
    {
        schedule_readable_end(st.get_nanbox_f64());
    }
    schedule_writable_finish(st.get_nanbox_f64(), cb());
    let finish_ready = has_truthy_hidden(st.get_nanbox_f64(), hidden_finish_scheduled_key())
        || has_truthy_hidden(st.get_nanbox_f64(), hidden_finish_emitted_key());
    let final_pending = has_truthy_hidden(st.get_nanbox_f64(), hidden_writable_final_pending_key());
    if is_transform_stream(st.get_nanbox_f64())
        && finish_ready
        && !final_pending
        && !has_truthy_hidden(st.get_nanbox_f64(), hidden_transform_finishing_key())
    {
        schedule_readable_end(st.get_nanbox_f64());
    }
}

pub(in crate::node_stream) fn set_pending_writable_finish_callback(
    stream: f64,
    callback: Option<f64>,
) {
    let Some(callback) = callback else { return };
    let later = pending_writable_finish_callback(stream);
    set_joined_finish_callback(stream, callback, later);
}

/// node's `state[kOnFinished].push(callback)`.
pub(in crate::node_stream) fn join_pending_writable_finish_callback(stream: f64, callback: f64) {
    match pending_writable_finish_callback(stream) {
        Some(first) => set_joined_finish_callback(stream, first, Some(callback)),
        None => set_joined_finish_callback(stream, callback, None),
    }
}

fn set_joined_finish_callback(stream: f64, first: f64, second: Option<f64>) {
    let key = hidden_writable_pending_finish_callback_key();
    let Some(second) = second else {
        return set_hidden_value(stream, key, first);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let callbacks = [first, second].map(|callback| scope.root_nanbox_f64(callback));
    let both = js_closure_alloc(crate::fn_info!(ns_finish_callbacks, 1), 2);
    for (slot, callback) in (0..).zip(&callbacks) {
        js_closure_set_capture_f64(both, slot, callback.get_nanbox_f64());
    }
    set_hidden_value(stream.get_nanbox_f64(), key, box_pointer(both.cast()));
}

extern "C" fn ns_finish_callbacks(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(this.as_f64());
    let err = scope.root_nanbox_f64(err);
    let callbacks =
        [0, 1].map(|slot| scope.root_nanbox_f64(js_closure_get_capture_f64(closure, slot)));
    for callback in &callbacks {
        let err = err.get_nanbox_f64();
        let args = if err.to_bits() == TAG_UNDEFINED {
            &[][..]
        } else {
            &[err]
        };
        call_listener_args(stream.get_nanbox_f64(), callback.get_nanbox_f64(), args);
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(in crate::node_stream) fn pending_writable_finish_callback(stream: f64) -> Option<f64> {
    get_hidden_value(stream, hidden_writable_pending_finish_callback_key())
        .filter(|callback| is_callable_value(*callback))
}

pub(in crate::node_stream) fn take_pending_writable_finish_callback(stream: f64) -> Option<f64> {
    let value = pending_writable_finish_callback(stream);
    set_hidden_value(
        stream,
        hidden_writable_pending_finish_callback_key(),
        f64::from_bits(TAG_UNDEFINED),
    );
    value
}

pub(in crate::node_stream) fn schedule_pending_writable_finish_if_ready(stream: f64) {
    // A write that completes after `destroy()` or after one that failed does
    // not finish the stream.
    if writable_destroyed(stream) || stream_errored(stream) {
        return;
    }
    if has_truthy_hidden(stream, hidden_transform_end_pending_key())
        && writable_length(stream) == 0.0
        && !super::write_state::writable_writing(stream)
    {
        // The transform's deferred `end()`: every write completed, so its
        // flush (or a native stream's Final step) runs now.
        set_hidden_value(
            stream,
            hidden_transform_end_pending_key(),
            f64::from_bits(TAG_FALSE),
        );
        let callback = take_pending_writable_finish_callback(stream);
        if !finish_transform_stream(stream, callback) {
            finish_stream(stream, callback);
        }
        return;
    }
    if !writable_side_ended(stream)
        || has_truthy_hidden(stream, Slot::ConstructPending)
        || has_truthy_hidden(stream, hidden_writable_final_pending_key())
        || has_truthy_hidden(stream, hidden_transform_finishing_key())
        || writable_length(stream) > 0.0
        || super::write_state::writable_writing(stream)
        || has_truthy_hidden(stream, hidden_finish_emitted_key())
        || has_truthy_hidden(stream, hidden_finish_scheduled_key())
    {
        return;
    }
    let callback = take_pending_writable_finish_callback(stream);
    schedule_writable_finish_then_transform_end(stream, callback);
}
