use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_get_capture_ptr,
    js_closure_set_capture_f64, js_closure_set_capture_ptr,
};
use crate::node_stream::Slot;
use crate::value::JSValue;

use super::{
    TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED, get_hidden_value, has_truthy_hidden,
    held_readable_state, hidden_error_key, set_hidden_value, stream_value_from_handle, this_value,
};

/// The tick that starts the flow is queued, and still hands out the buffer of
/// this destroyed stream.
pub(super) fn waits_for_flow(stream: f64) -> bool {
    super::stream_destroyed(stream)
        && has_truthy_hidden(stream, super::hidden_readable_resume_scheduled_key())
        && super::readable_is_flowing(stream)
        && super::pending_readable_chunk_count(stream) > 0
}

pub(super) extern "C" fn ns_destroy_error_microtask(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_u64(js_closure_get_capture_ptr(closure, 0) as u64);
    let closure = scope.root_raw_const_ptr(closure);
    super::follow_replaced_state(stream.get_nanbox_f64());
    if waits_for_flow(stream.get_nanbox_f64()) {
        // These events are a tick in node, behind that one.
        closure.with_const_ptr(|c: *const ClosureHeader| {
            crate::builtins::js_queue_next_tick(c as i64)
        });
        return f64::from_bits(TAG_UNDEFINED);
    }
    let after_end = closure.with_const_ptr(|c| js_closure_get_capture_f64(c, 2));
    let after_end = after_end.to_bits() == TAG_TRUE;
    let scheduled = has_truthy_hidden(stream.get_nanbox_f64(), Slot::CloseScheduled);
    if scheduled {
        let job = js_closure_alloc(crate::fn_info!(ns_close_given_state, 0), 2);
        js_closure_set_capture_f64(job, 0, stream.get_nanbox_f64());
        let automatic = if after_end { TAG_TRUE } else { TAG_FALSE };
        js_closure_set_capture_f64(job, 1, f64::from_bits(automatic));
        crate::builtins::js_queue_microtask(job as i64);
    }
    let err = closure.with_const_ptr(|c| js_closure_get_capture_f64(c, 1));
    let bits = err.to_bits();
    // A state given to a Readable since `destroy()` did not fail with `err`.
    let errors = [hidden_error_key(), Slot::DestroyError]
        .map(|key| get_hidden_value(stream.get_nanbox_f64(), key));
    let given = !super::has_writable_side(stream.get_nanbox_f64())
        && !super::stream_destroyed(stream.get_nanbox_f64())
        && errors[1].is_none_or(|own| own.to_bits() != bits);
    let emitted = scope.root_nanbox_f64(errors[0].unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    // node's `errorEmitted`: a stream without `autoDestroy` failed before.
    let failed_before = errors[0].is_some_and(|emitted| {
        errors[1].is_some_and(|own| own.to_bits() == emitted.to_bits()) && emitted.to_bits() != bits
    });
    if bits != TAG_UNDEFINED && bits != TAG_NULL && !failed_before {
        let err = scope.root_nanbox_f64(err);
        set_hidden_value(
            stream.get_nanbox_f64(),
            hidden_error_key(),
            err.get_nanbox_f64(),
        );
        super::state_record::note_side_error_emitted(stream.get_nanbox_f64(), err.get_nanbox_f64());
        let error = super::literal_string_value(b"error");
        let _ = super::event_emitter::emit_stream_event(
            stream.get_nanbox_f64(),
            error,
            &[err.get_nanbox_f64()],
        );
    }
    let given = !super::follow_replaced_state(stream.get_nanbox_f64()) && given;
    // It keeps the error it came with, and is not `closed`: node notes both at
    // `destroy()`.
    if !super::has_writable_side(stream.get_nanbox_f64())
        && !super::stream_destroyed(stream.get_nanbox_f64())
    {
        if given {
            set_hidden_value(
                stream.get_nanbox_f64(),
                hidden_error_key(),
                emitted.get_nanbox_f64(),
            );
        }
        super::emit_close(stream.get_nanbox_f64(), after_end);
        return f64::from_bits(TAG_UNDEFINED);
    }
    let state = scope.root_nanbox_f64(held_readable_state(stream.get_nanbox_f64()));
    // For a listener of 'close', and a state it gives, the 'close' is over.
    if scheduled {
        let over = f64::from_bits(TAG_FALSE);
        set_hidden_value(stream.get_nanbox_f64(), Slot::CloseScheduled, over);
    }
    super::mark_stream_closed_and_emit_close(stream.get_nanbox_f64(), after_end);
    super::follow_replaced_state(stream.get_nanbox_f64());
    if scheduled
        && held_readable_state(stream.get_nanbox_f64()).to_bits()
            == state.get_nanbox_f64().to_bits()
    {
        let scheduled = f64::from_bits(TAG_TRUE);
        set_hidden_value(stream.get_nanbox_f64(), Slot::CloseScheduled, scheduled);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_destroy_option_done(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // node's `called`: only the first call counts.
    let called = js_closure_get_capture_f64(closure, 3).to_bits() == TAG_TRUE;
    if called {
        return f64::from_bits(TAG_UNDEFINED);
    }
    js_closure_set_capture_f64(closure as *mut ClosureHeader, 3, f64::from_bits(TAG_TRUE));
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let closure = scope.root_raw_const_ptr(closure);
    let given = scope.root_nanbox_f64(err);
    // node's `onDestroy(err)`: the error `_destroy` hands its callback is
    // the outcome; `cb()` destroys without an error, whatever `destroy(err)`
    // was given (IncomingMessage's `onError` relies on it).
    let destroy_err = if err.to_bits() == TAG_NULL {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        err
    };
    let destroy_err = scope.root_nanbox_f64(destroy_err);
    super::state_record::note_destroy_done(stream.get_nanbox_f64(), destroy_err.get_nanbox_f64());
    let [after_end, callback] =
        closure.with_const_ptr(|c| [1, 2].map(|i| js_closure_get_capture_f64(c, i)));
    let after_end = after_end.to_bits() == TAG_TRUE;
    if super::is_callable_value(callback) {
        super::mark_stream_closed(stream.get_nanbox_f64());
        super::proto_methods::call_callback(callback, &[given.get_nanbox_f64()]);
    }
    queue_destroy_events(
        stream.get_nanbox_f64(),
        destroy_err.get_nanbox_f64(),
        after_end,
    );
    f64::from_bits(TAG_UNDEFINED)
}

/// What the callback of a `_destroy` after 'end' does that it calls at once
/// without an error.
pub(super) fn destroyed_without_error(stream: f64) {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    super::state_record::note_destroy_done(stream.get_nanbox_f64(), undefined);
    queue_destroy_events(stream.get_nanbox_f64(), undefined, true);
}

fn queue_destroy_events(stream: f64, err: f64, after_end: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let err = scope.root_nanbox_f64(err);
    // Destroy has completed, even though error/close delivery is deferred.
    // A custom asynchronous _destroy reaches this point only via its callback.
    super::mark_stream_closed(stream.get_nanbox_f64());
    let closure = js_closure_alloc(crate::fn_info!(ns_destroy_error_microtask, 0), 3);
    js_closure_set_capture_ptr(closure, 0, stream.get_nanbox_u64() as i64);
    js_closure_set_capture_f64(closure, 1, err.get_nanbox_f64());
    js_closure_set_capture_f64(
        closure,
        2,
        f64::from_bits(if after_end { TAG_TRUE } else { TAG_FALSE }),
    );
    #[cfg(test)]
    if super::native_hooks::stream_sabotage("close_sync") {
        ns_destroy_error_microtask(
            closure,
            crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
        );
        return;
    }
    let failed = err.get_nanbox_u64() != TAG_UNDEFINED && err.get_nanbox_u64() != TAG_NULL;
    if super::read_more::read_failed(stream.get_nanbox_f64())
        && super::async_iterator::loop_reads(stream.get_nanbox_f64())
        || failed && super::async_iterator::left_by_loop(stream.get_nanbox_f64())
    {
        // Behind the chunk that the loop got from the same `_read`, or what its
        // own end wakes.
        crate::builtins::js_queue_next_tick(closure as i64);
    } else {
        crate::builtins::js_queue_microtask(closure as i64);
    }
    // Only what reads such a stream asks for it.
    if super::has_writable_side(stream.get_nanbox_f64())
        && super::js_node_stream_has_readable_side(stream.get_nanbox_f64())
    {
        let scheduled = f64::from_bits(TAG_TRUE);
        set_hidden_value(stream.get_nanbox_f64(), Slot::CloseScheduled, scheduled);
    }
}

/// In node the 'close' of a Duplex is a tick, behind every promise job that is
/// queued. Here it is a job, so this one, queued right before the events, closes
/// a readable state that such a job gave the stream meanwhile. What reacts to
/// them runs later, and its state stays open.
extern "C" fn ns_close_given_state(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let none = f64::from_bits(TAG_UNDEFINED);
    let after_end = js_closure_get_capture_f64(closure, 1).to_bits() == TAG_TRUE;
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    if !has_truthy_hidden(stream.get_nanbox_f64(), Slot::CloseScheduled) {
        return none;
    }
    let scheduled = f64::from_bits(TAG_FALSE);
    set_hidden_value(stream.get_nanbox_f64(), Slot::CloseScheduled, scheduled);
    super::follow_replaced_state(stream.get_nanbox_f64());
    if !after_end {
        super::note_close_emitted(stream.get_nanbox_f64(), false);
    }
    none
}

pub(super) fn destroy_stream(stream: f64, err: f64) {
    destroy_stream_with(stream, err, false, f64::from_bits(TAG_UNDEFINED));
}

/// node's `destroy(err, cb)`: `cb` gets what `_destroy` called back with, or no
/// argument from a stream that is destroyed already.
fn destroy_stream_then(stream: f64, err: f64, callback: f64) {
    destroy_stream_with(stream, err, false, callback);
}

/// [`destroy_stream`] for a reader that gives up, node's `destroyer`.
pub(super) fn destroy_read_stream(stream: f64, err: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let err = scope.root_nanbox_f64(err);
    release_request_socket(&stream);
    destroy_stream(stream.get_nanbox_f64(), err.get_nanbox_f64());
}

/// The program can still answer a request that is only read no more, so its
/// `destroy()` must not find the socket.
pub(super) fn release_request_socket(stream: &crate::gc::RuntimeHandle<'_>) {
    let value = stream.get_nanbox_f64();
    if super::http_incoming::is_incoming_message(value) && !super::stream_destroyed(value) {
        crate::runtime_state_key!(b"socket").write_value(value, f64::from_bits(TAG_NULL));
    }
}

/// `autoDestroy` once 'end' was emitted.
pub(super) fn destroy_stream_after_end(stream: f64) {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    destroy_stream_with(stream, undefined, true, undefined);
}

fn destroy_stream_with(stream: f64, err: f64, after_end: bool, callback: f64) {
    if super::async_iterator::is_readable_handle(stream) {
        unsafe {
            let args = [err, callback];
            let count = if callback.to_bits() == TAG_UNDEFINED {
                1
            } else {
                2
            };
            crate::runtime_state_key!(b"destroy").call_value(stream, args.as_ptr(), count);
        }
        return;
    }
    // The side that is destroyed here is the one of the state it has now.
    super::follow_replaced_state(stream);
    // node's guard: one destroyed side is enough.
    if super::writable_destroyed(stream) || super::stream_destroyed(stream) {
        super::proto_methods::call_callback(callback, &[]);
        return;
    }
    set_hidden_value(stream, Slot::Destroyed, f64::from_bits(TAG_TRUE));
    super::state_record::set_side_destroyed(stream, true);
    super::refresh_readable_aborted_flag(stream);
    // node's `state.errored`, which cancels a request's queued 'end'. The
    // `_destroy` callback comes too late: it waits for the socket.
    if crate::value::js_is_truthy(err) != 0 && super::http_incoming::is_incoming_message(stream) {
        set_hidden_value(stream, hidden_error_key(), err);
    }
    // A native-payload stream releases its codec now, before any event is
    // queued: the native memory returns at once, not at the next sweep, and
    // a still-queued step finds the stream destroyed (STREAM-PAYLOAD §2).
    super::native_hooks::release_on_destroy(stream);
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = [stream, err, callback].map(|value| scope.root_nanbox_f64(value));
    // node's `destroy(err)`: `errored` reads the first error at once.
    if err.to_bits() != TAG_UNDEFINED && err.to_bits() != TAG_NULL {
        super::state_record::note_destroy_error(stream, err);
    }
    super::write_state::queue_error_buffer(rooted[0].get_nanbox_f64());
    let [stream, err, callback] = rooted.map(|value| value.get_nanbox_f64());
    if super::has_truthy_hidden(stream, Slot::ConstructPending) {
        let waits = if super::is_callable_value(callback) {
            callback
        } else {
            f64::from_bits(TAG_TRUE)
        };
        set_hidden_value(stream, Slot::DestroyWaits, waits);
        return;
    }
    run_destroy(stream, err, after_end, callback);
}

/// Runs the `destroy()` that waited for `_construct`, which gave `err`.
/// `false`: none waits.
pub(super) fn run_waiting_destroy(stream: f64, err: f64) -> bool {
    if !super::has_truthy_hidden(stream, Slot::DestroyWaits) {
        return false;
    }
    let callback = get_hidden_value(stream, Slot::DestroyWaits).unwrap_or(err);
    let done = f64::from_bits(TAG_FALSE);
    set_hidden_value(stream, Slot::DestroyWaits, done);
    set_hidden_value(stream, Slot::ConstructPending, done);
    let given = get_hidden_value(stream, Slot::DestroyError);
    run_destroy(stream, given.unwrap_or(err), false, callback);
    true
}

/// The hook that `destroy()` runs: a `_destroy` that the program gave the stream
/// after its birth wins over the one the stream was built with.
pub(super) fn destroy_hook(stream: f64) -> Option<f64> {
    let name = b"_destroy";
    let own = crate::object::js_object_get_own_field_or_undef(stream, name.as_ptr(), 8);
    if super::is_callable_value(own) {
        return Some(own);
    }
    get_hidden_value(stream, super::STREAM_DESTROY_KEY)
        .filter(|hook| super::is_callable_value(*hook))
}

/// node's `_destroy(self, err, cb)` of `destroyImpl`.
fn run_destroy(stream: f64, err: f64, after_end: bool, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [stream, err, callback] = [stream, err, callback].map(|value| scope.root_nanbox_f64(value));
    let destroy_arg = || {
        if err.get_nanbox_u64() == TAG_UNDEFINED {
            f64::from_bits(TAG_NULL)
        } else {
            err.get_nanbox_f64()
        }
    };
    let Some(destroy) = destroy_hook(stream.get_nanbox_f64()) else {
        if super::is_callable_value(callback.get_nanbox_f64()) {
            super::mark_stream_closed(stream.get_nanbox_f64());
            super::proto_methods::call_callback(callback.get_nanbox_f64(), &[destroy_arg()]);
        }
        queue_destroy_events(stream.get_nanbox_f64(), err.get_nanbox_f64(), after_end);
        return;
    };
    if after_end
        && err.get_nanbox_u64() == TAG_UNDEFINED
        && callback.get_nanbox_u64() == TAG_UNDEFINED
        && super::http_incoming::destroy_if_finished(stream.get_nanbox_f64(), destroy)
    {
        return;
    }
    let destroy = scope.root_nanbox_f64(destroy);
    let cb = js_closure_alloc(
        crate::fn_info!(ns_destroy_option_done, 1; with_declared(1)),
        4,
    );
    js_closure_set_capture_f64(cb, 0, stream.get_nanbox_f64());
    let automatic = if after_end { TAG_TRUE } else { TAG_FALSE };
    js_closure_set_capture_f64(cb, 1, f64::from_bits(automatic));
    js_closure_set_capture_f64(cb, 2, callback.get_nanbox_f64());
    js_closure_set_capture_f64(cb, 3, f64::from_bits(TAG_FALSE));
    let cb = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(cb as *const u8).bits()));
    let thrown = crate::exception::catch_js_throw(|| {
        let args = [destroy_arg(), cb.get_nanbox_f64()];
        unsafe {
            crate::closure::native_call_value_this(
                destroy.get_nanbox_f64(),
                crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            )
        }
    });
    if let Err(error) = thrown {
        super::proto_methods::call_callback(cb.get_nanbox_f64(), &[error]);
        return;
    }
    // Called later, the 'close' is no longer that of the 'end': the
    // program had time to give the stream another state.
    let cb = super::raw_ptr_from_value(cb.get_nanbox_f64()) as *mut ClosureHeader;
    js_closure_set_capture_f64(cb, 1, f64::from_bits(TAG_FALSE));
}

pub(super) extern "C" fn ns_destroy2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    err: f64,
    callback: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(this_value(closure, this));
    destroy_stream_then(stream.get_nanbox_f64(), err, callback);
    stream.get_nanbox_f64()
}

/// `stream.destroyed` property getter on typed stream instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_destroyed(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    f64::from_bits(
        if super::writable_destroyed(stream) && super::stream_destroyed(stream) {
            TAG_TRUE
        } else {
            TAG_FALSE
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_destroy(
    stream_handle: i64,
    err: f64,
    callback: f64,
) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_destroy_value(stream) {
        return result;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    destroy_stream_then(stream.get_nanbox_f64(), err, callback);
    stream.get_nanbox_f64()
}
