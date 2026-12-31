//! The `pipe()` destination listeners: closures capturing (src, dest, and their siblings) that unpipe, forward errors and finish the destination.

use super::*;

// Native destinations own their emitter. Subscribe through their public
// methods so write(false) can resume the source when their drain fires.
pub(super) fn destination_listener(dest: f64, event: &'static [u8], listener: f64, remove: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(dest);
    let listener = scope.root_nanbox_f64(listener);
    let event = scope.root_nanbox_f64(literal_string_value(event));
    if is_classic_stream_instance_value(dest.get_nanbox_f64()) {
        if remove {
            remove_stream_listener_for_event(
                dest.get_nanbox_f64(),
                event.get_nanbox_f64(),
                listener.get_nanbox_f64(),
            );
        } else {
            add_stream_listener_for_event(
                dest.get_nanbox_f64(),
                event.get_nanbox_f64(),
                listener.get_nanbox_f64(),
            );
        }
    } else {
        let method = if remove {
            crate::runtime_state_key!(b"removeListener")
        } else {
            crate::runtime_state_key!(b"on")
        };
        let args = [event.get_nanbox_f64(), listener.get_nanbox_f64()];
        unsafe {
            method.call_value(dest.get_nanbox_f64(), args.as_ptr(), args.len());
        }
    }
}

fn destination_error_listener_count(dest: f64) -> usize {
    let scope = crate::gc::RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(dest);
    let event = scope.root_nanbox_f64(literal_string_value(b"error"));
    if is_classic_stream_instance_value(dest.get_nanbox_f64()) {
        stream_listener_count_for_event(dest.get_nanbox_f64(), event.get_nanbox_f64())
    } else {
        let args = [event.get_nanbox_f64()];
        let count = unsafe {
            crate::runtime_state_key!(b"listenerCount").call_value(
                dest.get_nanbox_f64(),
                args.as_ptr(),
                args.len(),
            )
        };
        count as usize
    }
}

pub(super) fn pipe_listener_value(listener: *const ClosureHeader) -> f64 {
    box_pointer(listener as *const u8)
}

pub(super) fn set_pipe_listener_captures(
    listener: *mut ClosureHeader,
    src: f64,
    dest: f64,
    unpipe: f64,
    error: f64,
    close: f64,
    finish: f64,
) {
    js_closure_set_capture_f64(listener, 0, src);
    js_closure_set_capture_f64(listener, 1, dest);
    js_closure_set_capture_f64(listener, 2, unpipe);
    js_closure_set_capture_f64(listener, 3, error);
    js_closure_set_capture_f64(listener, 4, close);
    js_closure_set_capture_f64(listener, 5, finish);
}

fn cleanup_pipe_listeners_from_closure(closure: *const ClosureHeader) {
    if closure.is_null() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    let listeners: crate::gc::RootedSlice<'_> = (2..6)
        .map(|i| scope.root_nanbox_f64(js_closure_get_capture_f64(closure, i)))
        .collect();
    for (event, listener) in [b"unpipe".as_slice(), b"error", b"close", b"finish"]
        .into_iter()
        .zip(&listeners)
    {
        destination_listener(
            dest.get_nanbox_f64(),
            event,
            listener.get_nanbox_f64(),
            true,
        );
    }
}

pub(super) extern "C" fn pipe_unpipe_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    src: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let expected_src = js_closure_get_capture_f64(closure, 0);
    if src.to_bits() == expected_src.to_bits() {
        cleanup_pipe_listeners_from_closure(closure);
    }
    f64::from_bits(TAG_UNDEFINED)
}

crate::fn_info!(#[realm(throws = passes(2))] declare
pub(super) extern "C" fn pipe_error_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let capture = |index| closure.with_const_ptr(|c| js_closure_get_capture_f64(c, index));
    let src = scope.root_nanbox_f64(capture(0));
    let dest = scope.root_nanbox_f64(capture(1));
    let err = scope.root_nanbox_f64(err);
    let _ = unpipe_destination(src.get_nanbox_f64(), dest.get_nanbox_f64());
    // Foreign destinations own their unpipe event; cleanup is idempotent.
    closure.with_const_ptr(cleanup_pipe_listeners_from_closure);
    if destination_error_listener_count(dest.get_nanbox_f64()) == 0 {
        crate::exception::throw_program_value(err.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}
);

pub(super) extern "C" fn pipe_close_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let capture = |index| closure.with_const_ptr(|c| js_closure_get_capture_f64(c, index));
    let src = scope.root_nanbox_f64(capture(0));
    let dest = scope.root_nanbox_f64(capture(1));
    let _ = unpipe_destination(src.get_nanbox_f64(), dest.get_nanbox_f64());
    // Foreign destinations own their unpipe event; cleanup is idempotent.
    closure.with_const_ptr(cleanup_pipe_listeners_from_closure);
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) extern "C" fn pipe_finish_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let capture = |index| closure.with_const_ptr(|c| js_closure_get_capture_f64(c, index));
    let src = scope.root_nanbox_f64(capture(0));
    let dest = scope.root_nanbox_f64(capture(1));
    let _ = unpipe_destination(src.get_nanbox_f64(), dest.get_nanbox_f64());
    // Foreign destinations own their unpipe event; cleanup is idempotent.
    closure.with_const_ptr(cleanup_pipe_listeners_from_closure);
    f64::from_bits(TAG_UNDEFINED)
}

/// The captures of [`pipe_drain_callback`].
const DRAIN_SRC: u32 = 0;
const DRAIN_DEST: u32 = 1;
const DRAIN_IS_DUE: u32 = 2;

/// The first 'drain' listener of `src`'s pipes that `is` accepts.
fn find_drain_listener(src: f64, is: impl Fn(*const ClosureHeader) -> bool) -> Option<f64> {
    let listeners = get_hidden_value(src, Slot::PipeDrainListeners)?;
    let listeners = raw_ptr_from_value(listeners) as *const crate::array::ArrayHeader;
    (0..crate::array::js_array_length(listeners))
        .map(|i| crate::array::js_array_get_f64(listeners, i))
        .find(|listener| is(raw_ptr_from_value(*listener) as *const ClosureHeader))
}

fn drain_listener_for(src: f64, dest: f64) -> Option<f64> {
    find_drain_listener(src, |listener| {
        js_closure_get_capture_f64(listener, DRAIN_DEST).to_bits() == dest.to_bits()
    })
}

/// node's `pause()` of a pipe: `dest` took a chunk and is full now, so `src`
/// waits until every full destination has drained. A `dest` that was unpiped
/// during the write is not waited for.
pub(super) fn pause_until_drained(
    src: &crate::gc::RuntimeHandle<'_>,
    dest: &crate::gc::RuntimeHandle<'_>,
) {
    // A destroyed source cannot pause, and never resumes.
    if stream_destroyed(src.get_nanbox_f64())
        || !pipe_destination_contains(src.get_nanbox_f64(), dest.get_nanbox_f64())
    {
        return;
    }
    let due = f64::from_bits(TAG_TRUE);
    if let Some(listener) = drain_listener_for(src.get_nanbox_f64(), dest.get_nanbox_f64()) {
        let listener = raw_ptr_from_value(listener) as *mut ClosureHeader;
        js_closure_set_capture_f64(listener, DRAIN_IS_DUE, due);
    } else {
        let listener =
            js_closure_alloc(crate::fn_info!(pipe_drain_callback, 0; with_declared(0)), 3);
        js_closure_set_capture_f64(listener, DRAIN_SRC, src.get_nanbox_f64());
        js_closure_set_capture_f64(listener, DRAIN_DEST, dest.get_nanbox_f64());
        js_closure_set_capture_f64(listener, DRAIN_IS_DUE, due);
        let scope = crate::gc::RuntimeHandleScope::new();
        let listener = scope.root_nanbox_f64(pipe_listener_value(listener));
        let listeners = ensure_hidden_array(src.get_nanbox_f64(), Slot::PipeDrainListeners);
        let listeners = scope.root_nanbox_f64(listeners);
        rooted_array_push(&listeners, listener.get_nanbox_f64());
        set_hidden_value(
            src.get_nanbox_f64(),
            Slot::PipeDrainListeners,
            listeners.get_nanbox_f64(),
        );
        destination_listener(
            dest.get_nanbox_f64(),
            b"drain",
            listener.get_nanbox_f64(),
            false,
        );
    }
    pause_readable_stream(src.get_nanbox_f64());
}

/// `dest` is no longer piped to. As the last one that `src` waited for, it
/// sets `src` going.
pub(super) fn forget_drain_of(
    src: &crate::gc::RuntimeHandle<'_>,
    dest: &crate::gc::RuntimeHandle<'_>,
) {
    let Some(listener) = drain_listener_for(src.get_nanbox_f64(), dest.get_nanbox_f64()) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let listener = scope.root_nanbox_f64(listener);
    let listeners = |src| ensure_hidden_array(src, Slot::PipeDrainListeners);
    if let Some(rest) = without_value(&scope, src, &listener, listeners) {
        set_hidden_value(
            src.get_nanbox_f64(),
            Slot::PipeDrainListeners,
            rest.get_nanbox_f64(),
        );
    }
    destination_listener(
        dest.get_nanbox_f64(),
        b"drain",
        listener.get_nanbox_f64(),
        true,
    );
    resume_drained(src);
}

/// Resume `src` unless one of its destinations is still full or nobody is left
/// to take its data.
fn resume_drained(src: &crate::gc::RuntimeHandle<'_>) {
    let is_due =
        |listener| js_closure_get_capture_f64(listener, DRAIN_IS_DUE).to_bits() == TAG_TRUE;
    if readable_is_flowing(src.get_nanbox_f64())
        || find_drain_listener(src.get_nanbox_f64(), is_due).is_some()
    {
        return;
    }
    let pipes = raw_ptr_from_value(pipe_destinations(src.get_nanbox_f64()));
    if crate::array::js_array_length(pipes as *const crate::array::ArrayHeader) > 0
        || stream_listener_count_for_event(src.get_nanbox_f64(), literal_string_value(b"data")) > 0
    {
        resume_readable_stream(src.get_nanbox_f64());
    }
}

pub(super) extern "C" fn pipe_drain_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let src = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, DRAIN_SRC));
    js_closure_set_capture_f64(
        closure as *mut ClosureHeader,
        DRAIN_IS_DUE,
        f64::from_bits(TAG_FALSE),
    );
    // A job of the stream the state came from can have taken it back.
    let given = follow_replaced_state(src.get_nanbox_f64());
    if !stream_destroyed(src.get_nanbox_f64()) {
        resume_drained(&src);
    } else if given && !has_writable_side(src.get_nanbox_f64()) {
        // In node a full destination does not pause a destroyed source.
        let flowing = f64::from_bits(TAG_TRUE);
        set_hidden_value(src.get_nanbox_f64(), Slot::ReadableFlowing, flowing);
        super::read_more::hand_out_destroyed(src.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn finish_pipe_destination(dest: f64) {
    if writable_destroyed(dest) || has_truthy_hidden(dest, hidden_finish_emitted_key()) {
        return;
    }
    if writable_length(dest) > 0.0 {
        set_hidden_value(
            dest,
            hidden_stream_pipe_end_pending_key(),
            f64::from_bits(TAG_TRUE),
        );
    } else {
        set_hidden_value(
            dest,
            hidden_stream_pipe_end_pending_key(),
            f64::from_bits(TAG_FALSE),
        );
        if !finish_transform_stream(dest, None) {
            finish_stream(dest, None);
        }
    }
}

pub(super) extern "C" fn pipe_finish_destination_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    finish_pipe_destination(js_closure_get_capture_f64(closure, 0));
    f64::from_bits(TAG_UNDEFINED)
}
