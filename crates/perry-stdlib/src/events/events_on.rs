//! `events.on(...)` async-iterator machinery.
//!
//! An iterator and its listeners capture the same GC-traced state.

use super::*;

use perry_runtime::{
    js_array_alloc, js_array_length, js_array_push_f64, js_nanbox_get_pointer, js_nanbox_pointer,
    js_promise_new, js_promise_reject, js_promise_resolve, ArrayHeader, ClosureHeader, JSValue,
    Promise, StringHeader,
};

// FIFO queues of argument arrays and waiting promises, followed by the
// terminal state and the registrations needed to detach on every exit.
const EVENTS_ON_BUFFER: u32 = 0;
const EVENTS_ON_PENDING: u32 = 1;
const EVENTS_ON_DONE: u32 = 2;
const EVENTS_ON_ERROR: u32 = 3;
const EVENTS_ON_EMITTER: u32 = 4;
const EVENTS_ON_LISTENER: u32 = 5;
const EVENTS_ON_EVENT: u32 = 6;
const EVENTS_ON_CLOSE_EVENTS: u32 = 7;
const EVENTS_ON_CLOSE_LISTENER: u32 = 8;
const EVENTS_ON_SIGNAL: u32 = 9;
const EVENTS_ON_ABORT_LISTENER: u32 = 10;
const EVENTS_ON_ERROR_LISTENER: u32 = 11;
const EVENTS_ON_ITER_SHAPE_ID: u32 = 0x7FFF_FF61;

unsafe fn events_on_state_new() -> *mut ArrayHeader {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_raw_mut_ptr(js_array_alloc(EVENTS_ON_ERROR_LISTENER + 1));
    for _ in EVENTS_ON_BUFFER..=EVENTS_ON_PENDING {
        let queue = js_array_alloc(0);
        js_array_push_f64(state.get_raw_mut_ptr(), js_nanbox_pointer(queue as i64));
    }
    js_array_push_f64(state.get_raw_mut_ptr(), TAG_FALSE_F64);
    for _ in EVENTS_ON_ERROR..=EVENTS_ON_ERROR_LISTENER {
        js_array_push_f64(state.get_raw_mut_ptr(), undefined_value());
    }
    state.get_raw_mut_ptr()
}

unsafe fn events_on_state_array(state: *mut ArrayHeader, idx: u32) -> *mut ArrayHeader {
    js_nanbox_get_pointer(perry_runtime::array::js_array_get_f64(state, idx)) as *mut ArrayHeader
}

unsafe fn events_on_state_set(state: *mut ArrayHeader, idx: u32, value: f64) {
    perry_runtime::array::js_array_set_f64_unchecked(state, idx, value);
}

/// Build a `{ value, done }` iterator-result object.
fn events_iter_result(value: f64, done: bool) -> f64 {
    unsafe {
        perry_runtime::iter_result::make_iter_result(JSValue::from_bits(value.to_bits()), done)
    }
}

/// A Promise already resolved with `{ value, done }`.
fn events_resolved_iter_promise(value: f64, done: bool) -> f64 {
    let p = perry_runtime::promise::js_promise_resolved(events_iter_result(value, done));
    f64::from_bits(JSValue::pointer(p as *const u8).bits())
}

/// The queue listener fired for each emitted event. Resolves a blocked `next()`
/// Promise immediately if one is waiting, otherwise buffers the args array.
extern "C" fn events_on_queue_listener(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    rest: f64,
) -> f64 {
    let state = perry_runtime::closure::closure_capture_ref(closure, 0) as *mut ArrayHeader;
    if state.is_null() {
        return f64::from_bits(TAG_UNDEFINED_F64_BITS);
    }
    unsafe {
        if perry_runtime::array::js_array_get_f64(state, EVENTS_ON_DONE).to_bits()
            == TAG_TRUE_F64.to_bits()
        {
            return undefined_value();
        }
        let args_val = if JSValue::from_bits(rest.to_bits()).is_pointer() {
            rest
        } else {
            js_nanbox_pointer(js_array_alloc(0) as i64)
        };

        let pending = events_on_state_array(state, EVENTS_ON_PENDING);
        if !pending.is_null() && js_array_length(pending) > 0 {
            let promise = js_nanbox_get_pointer(perry_runtime::array::js_array_shift_f64(pending))
                as *mut Promise;
            if !promise.is_null() {
                let scope = perry_runtime::gc::RuntimeHandleScope::new();
                let promise = scope.root_raw_mut_ptr(promise);
                let result = events_iter_result(args_val, false);
                js_promise_resolve(promise.get_raw_mut_ptr(), result);
            }
        } else {
            let buffer = events_on_state_array(state, EVENTS_ON_BUFFER);
            if !buffer.is_null() {
                let _ = js_array_push_f64(buffer, args_val);
            }
        }
    }

    f64::from_bits(TAG_UNDEFINED_F64_BITS)
}

/// Buffered events precede a stored error, which only one pull observes.
extern "C" fn events_on_next(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let state = perry_runtime::closure::closure_capture_ref(closure, 0) as *mut ArrayHeader;
    if state.is_null() {
        return events_resolved_iter_promise(f64::from_bits(TAG_UNDEFINED_F64_BITS), true);
    }
    unsafe {
        let buffer = events_on_state_array(state, EVENTS_ON_BUFFER);
        if !buffer.is_null() && js_array_length(buffer) > 0 {
            let args_val = perry_runtime::array::js_array_shift_f64(buffer);
            return events_resolved_iter_promise(args_val, false);
        }
        let error = perry_runtime::array::js_array_get_f64(state, EVENTS_ON_ERROR);
        if error.to_bits() != TAG_UNDEFINED_F64_BITS {
            events_on_state_set(state, EVENTS_ON_ERROR, undefined_value());
            return js_nanbox_pointer(perry_runtime::js_promise_rejected(error) as i64);
        }
        let done = perry_runtime::array::js_array_get_f64(state, EVENTS_ON_DONE);
        if done.to_bits() == TAG_TRUE_F64.to_bits() {
            return events_resolved_iter_promise(f64::from_bits(TAG_UNDEFINED_F64_BITS), true);
        }
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let pending = scope.root_raw_mut_ptr(events_on_state_array(state, EVENTS_ON_PENDING));
        let p = scope.root_raw_mut_ptr(js_promise_new());
        let value = || js_nanbox_pointer(p.get_raw_mut_ptr::<Promise>() as i64);
        js_array_push_f64(pending.get_raw_mut_ptr(), value());
        value()
    }
}

/// Node rejects only the oldest waiter. With no waiter it saves a truthy
/// reason for next(), even when the queue still contains events.
unsafe fn finish(state: *mut ArrayHeader, error: Option<f64>) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_raw_mut_ptr(state);
    let pending = scope.root_raw_mut_ptr(events_on_state_array(
        state.get_raw_mut_ptr(),
        EVENTS_ON_PENDING,
    ));
    let shift = || {
        let value = perry_runtime::array::js_array_shift_f64(pending.get_raw_mut_ptr());
        js_nanbox_get_pointer(value) as *mut Promise
    };
    if let Some(reason) = error {
        if js_array_length(pending.get_raw_mut_ptr()) > 0 {
            let reason = scope.root_nanbox_f64(reason);
            js_promise_reject(shift(), reason.get_nanbox_f64());
        } else if perry_runtime::value::js_is_truthy(reason) != 0 {
            events_on_state_set(state.get_raw_mut_ptr(), EVENTS_ON_ERROR, reason);
        }
    }
    detach_queue_listener(state.get_raw_mut_ptr());
    events_on_state_set(state.get_raw_mut_ptr(), EVENTS_ON_DONE, TAG_TRUE_F64);
    let done = scope.root_nanbox_f64(events_iter_result(undefined_value(), true));
    while js_array_length(pending.get_raw_mut_ptr()) > 0 {
        js_promise_resolve(shift(), done.get_nanbox_f64());
    }
    done.get_nanbox_f64()
}

extern "C" fn events_on_return(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let state = perry_runtime::closure::closure_capture_ref(closure, 0) as *mut ArrayHeader;
    let done = unsafe { finish(state, None) };
    js_nanbox_pointer(perry_runtime::js_promise_resolved(done) as i64)
}

extern "C" fn events_on_error_listener(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    let state = perry_runtime::closure::closure_capture_ref(closure, 0) as *mut ArrayHeader;
    unsafe { finish(state, Some(reason)) };
    undefined_value()
}

extern "C" fn events_on_throw(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let state = scope.root_raw_mut_ptr(
        perry_runtime::closure::closure_capture_ref(closure, 0) as *mut ArrayHeader
    );
    if perry_runtime::object::js_instanceof(
        reason.get_nanbox_f64(),
        perry_runtime::error::CLASS_ID_ERROR,
    )
    .to_bits()
        != TAG_TRUE_F64.to_bits()
    {
        throw_invalid_arg_type(&invalid_instance_property_message(
            "EventEmitter.AsyncIterator",
            "Error",
            reason.get_nanbox_f64(),
        ));
    }
    unsafe { finish(state.get_raw_mut_ptr(), Some(reason.get_nanbox_f64())) };
    undefined_value()
}

extern "C" fn events_on_aiter_self(
    _closure: *const ClosureHeader,
    this: perry_runtime::closure::JsThis,
) -> f64 {
    this.as_f64()
}

unsafe fn events_on_iterator(state: *mut ArrayHeader) -> *mut ObjectHeader {
    use perry_runtime::closure::js_closure_alloc;

    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_raw_mut_ptr(state);
    let packed = b"next\0return\0throw\0";
    let obj = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc_with_shape(
        EVENTS_ON_ITER_SHAPE_ID,
        3,
        packed.as_ptr(),
        packed.len() as u32,
    ));
    for (index, info) in [
        perry_runtime::fn_info!(events_on_next, 0; with_name("next"), with_declared(0)),
        perry_runtime::fn_info!(events_on_return, 0; with_name("return"), with_declared(0)),
        perry_runtime::fn_info!(events_on_throw, 1; with_name("throw"), with_declared(1)),
    ]
    .into_iter()
    .enumerate()
    {
        let method = js_closure_alloc(info, 1);
        perry_runtime::closure::closure_set_capture_ref(
            method,
            0,
            state.get_raw_mut_ptr::<ArrayHeader>() as i64,
        );
        perry_runtime::object::js_object_set_field(
            obj.get_raw_mut_ptr(),
            index as u32,
            JSValue::pointer(method as *const u8),
        );
    }
    let self_cl = scope.root_raw_mut_ptr(js_closure_alloc(
        perry_runtime::fn_info!(events_on_aiter_self, 0; with_declared(0)),
        0,
    ));
    let sym = perry_runtime::symbol::well_known_symbol("asyncIterator");
    perry_runtime::symbol::js_object_set_symbol_property(
        js_nanbox_pointer(obj.get_raw_mut_ptr::<ObjectHeader>() as i64),
        js_nanbox_pointer(sym as i64),
        js_nanbox_pointer(self_cl.get_raw_mut_ptr::<ClosureHeader>() as i64),
    );
    obj.get_raw_mut_ptr()
}

/// Clear the slots before user removeListener hooks run. Node disposes
/// the signal first, then removes emitter listeners in reverse order.
unsafe fn detach_queue_listener(state: *mut ArrayHeader) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_raw_mut_ptr(state);
    let take = |index| {
        let value = scope.root_nanbox_f64(perry_runtime::array::js_array_get_f64(
            state.get_raw_mut_ptr(),
            index,
        ));
        events_on_state_set(state.get_raw_mut_ptr(), index, undefined_value());
        value
    };
    let emitter = scope.root_nanbox_f64(perry_runtime::array::js_array_get_f64(
        state.get_raw_mut_ptr(),
        EVENTS_ON_EMITTER,
    ));
    let listener = take(EVENTS_ON_LISTENER);
    let error_listener = take(EVENTS_ON_ERROR_LISTENER);
    let close_events = take(EVENTS_ON_CLOSE_EVENTS);
    let close_listener = take(EVENTS_ON_CLOSE_LISTENER);
    let signal = take(EVENTS_ON_SIGNAL);
    let abort_listener = take(EVENTS_ON_ABORT_LISTENER);
    let event = scope.root_nanbox_f64(perry_runtime::array::js_array_get_f64(
        state.get_raw_mut_ptr(),
        EVENTS_ON_EVENT,
    ));
    let remove = |event: f64, listener: f64| {
        if let Some(target) = event_target_ptr(emitter.get_nanbox_f64()) {
            let event_ptr =
                perry_runtime::value::js_get_string_pointer_unified(event) as *const StringHeader;
            perry_runtime::event_target_hook_slots::js_event_target_remove_event_listener(
                target,
                event_ptr,
                js_nanbox_get_pointer(listener),
            );
        } else {
            let _ = call_emitter_method(
                emitter.get_nanbox_f64(),
                "removeListener",
                &[event, listener],
            );
        }
    };
    if abort_listener.get_nanbox_u64() != TAG_UNDEFINED_F64_BITS {
        remove_abort_listener(signal.get_nanbox_f64(), abort_listener.get_nanbox_f64());
    }
    if close_events.get_nanbox_u64() != TAG_UNDEFINED_F64_BITS {
        let events = || js_nanbox_get_pointer(close_events.get_nanbox_f64()) as *mut ArrayHeader;
        for index in (0..js_array_length(events())).rev() {
            let name = perry_runtime::array::js_array_get_f64(events(), index);
            remove(name, close_listener.get_nanbox_f64());
        }
    }
    if error_listener.get_nanbox_u64() != TAG_UNDEFINED_F64_BITS {
        remove(name_value("error"), error_listener.get_nanbox_f64());
    }
    if listener.get_nanbox_u64() != TAG_UNDEFINED_F64_BITS {
        remove(event.get_nanbox_f64(), listener.get_nanbox_f64());
    }
}

extern "C" fn events_on_abort_listener(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_raw_mut_ptr(
        perry_runtime::closure::closure_capture_ref(closure, 0) as *mut ArrayHeader
    );
    let reason = perry_runtime::event_target_hook_slots::js_abort_error_value();
    unsafe { finish(state.get_raw_mut_ptr(), Some(reason)) };
    undefined_value()
}

/// `events.on(emitter, eventName[, options])` returns the async iterator itself.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_events_on(
    target_value: f64,
    event_name_ptr: *const StringHeader,
    options: f64,
) -> *mut ObjectHeader {
    use perry_runtime::closure::js_closure_alloc;

    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let target_value = scope.root_nanbox_f64(target_value);
    let event_name = scope.root_string_ptr(event_name_ptr);
    let options = scope.root_nanbox_f64(options);
    let target = event_helper_target(target_value.get_nanbox_f64())
        .unwrap_or_else(|| throw_invalid_emitter(target_value.get_nanbox_f64()));
    let state = scope.root_raw_mut_ptr(events_on_state_new());
    let iter = scope.root_raw_mut_ptr(events_on_iterator(state.get_raw_mut_ptr()));
    let Some(name) = string_from_header(event_name.get_raw_const_ptr()) else {
        return iter.get_raw_mut_ptr();
    };
    let signal =
        options_signal_or_throw(options.get_nanbox_f64()).map(|s| scope.root_nanbox_f64(s));
    if signal
        .as_ref()
        .is_some_and(|signal| signal_is_aborted(signal.get_nanbox_f64()))
    {
        perry_runtime::exception::throw_open(
            perry_runtime::event_target_hook_slots::js_abort_error_value(),
        );
    }

    let listener = scope.root_raw_mut_ptr(js_closure_alloc(
        perry_runtime::fn_info!(events_on_queue_listener, 1; with_rest(0)),
        1,
    ));
    perry_runtime::closure::closure_set_capture_ref(
        listener.get_raw_mut_ptr(),
        0,
        state.get_raw_mut_ptr::<ArrayHeader>() as i64,
    );
    let event = scope.root_nanbox_f64(event_value(event_name.get_raw_const_ptr()));
    let listener_value = || js_nanbox_pointer(listener.get_raw_mut_ptr::<ClosureHeader>() as i64);

    match target {
        EventHelperTarget::EventTarget(_) => {
            let target = js_nanbox_get_pointer(target_value.get_nanbox_f64()) as *mut ObjectHeader;
            perry_runtime::event_target_hook_slots::js_event_target_add_event_listener(
                target,
                event_name.get_raw_const_ptr(),
                listener.get_raw_mut_ptr::<ClosureHeader>() as i64,
            );
        }
        EventHelperTarget::Emitter(_) => {
            let _ = call_emitter_method(
                target_value.get_nanbox_f64(),
                "on",
                &[event.get_nanbox_f64(), listener_value()],
            );
        }
    }

    // Record the emitter, listener and event so `return()` / abort detach.
    let state_ptr = state.get_raw_mut_ptr::<ArrayHeader>();
    events_on_state_set(state_ptr, EVENTS_ON_EMITTER, target_value.get_nanbox_f64());
    events_on_state_set(state_ptr, EVENTS_ON_LISTENER, listener_value());
    events_on_state_set(state_ptr, EVENTS_ON_EVENT, event.get_nanbox_f64());

    if matches!(target, EventHelperTarget::Emitter(_)) && name != "error" {
        let error = scope.root_nanbox_f64(name_value("error"));
        let handler = js_closure_alloc(
            perry_runtime::fn_info!(events_on_error_listener, 1; with_name("errorHandler")),
            1,
        );
        perry_runtime::closure::closure_set_capture_ref(
            handler,
            0,
            state.get_raw_mut_ptr::<ArrayHeader>() as i64,
        );
        let handler = js_nanbox_pointer(handler as i64);
        events_on_state_set(state.get_raw_mut_ptr(), EVENTS_ON_ERROR_LISTENER, handler);
        call_emitter_method(
            target_value.get_nanbox_f64(),
            "on",
            &[error.get_nanbox_f64(), handler],
        );
    }

    if let Some(close) = get_object_property(options.get_nanbox_f64(), b"close")
        .filter(|value| !JSValue::from_bits(value.to_bits()).is_null())
    {
        let close = scope.root_nanbox_f64(close);
        let close_listener = scope.root_raw_mut_ptr(js_closure_alloc(
            perry_runtime::fn_info!(events_on_return, 0; with_declared(0)),
            1,
        ));
        perry_runtime::closure::closure_set_capture_ref(
            close_listener.get_raw_mut_ptr(),
            0,
            state.get_raw_mut_ptr::<ArrayHeader>() as i64,
        );
        let close_events = scope.root_raw_mut_ptr(js_array_alloc(0));
        events_on_state_set(
            state.get_raw_mut_ptr(),
            EVENTS_ON_CLOSE_EVENTS,
            js_nanbox_pointer(close_events.get_raw_mut_ptr::<ArrayHeader>() as i64),
        );
        events_on_state_set(
            state.get_raw_mut_ptr(),
            EVENTS_ON_CLOSE_LISTENER,
            js_nanbox_pointer(close_listener.get_raw_mut_ptr::<ClosureHeader>() as i64),
        );
        let length_key = scope.root_nanbox_f64(name_value("length"));
        let mut index = 0u32;
        loop {
            let length = perry_runtime::object::js_object_get_property_key(
                close.get_nanbox_f64(),
                length_key.get_nanbox_f64(),
            );
            if !(f64::from(index) < JSValue::from_bits(length.to_bits()).to_number()) {
                break;
            }
            let key = scope.root_nanbox_f64(name_value(&index.to_string()));
            let event = scope.root_nanbox_f64(perry_runtime::object::js_object_get_property_key(
                close.get_nanbox_f64(),
                key.get_nanbox_f64(),
            ));
            let _ = js_array_push_f64(close_events.get_raw_mut_ptr(), event.get_nanbox_f64());
            if let Some(target) = event_target_ptr(target_value.get_nanbox_f64()) {
                let event_ptr =
                    perry_runtime::value::js_get_string_pointer_unified(event.get_nanbox_f64())
                        as *const StringHeader;
                perry_runtime::event_target_hook_slots::js_event_target_add_event_listener(
                    target,
                    event_ptr,
                    close_listener.get_raw_mut_ptr::<ClosureHeader>() as i64,
                );
            } else {
                let _ = call_emitter_method(
                    target_value.get_nanbox_f64(),
                    "on",
                    &[
                        event.get_nanbox_f64(),
                        js_nanbox_pointer(close_listener.get_raw_mut_ptr::<ClosureHeader>() as i64),
                    ],
                );
            }
            index += 1;
        }
    }

    if let Some(signal) = &signal {
        if object_ptr_from_value(signal.get_nanbox_f64()).is_some() {
            let abort_listener = scope.root_raw_mut_ptr(js_closure_alloc(
                perry_runtime::fn_info!(events_on_abort_listener, 0),
                1,
            ));
            perry_runtime::closure::closure_set_capture_ref(
                abort_listener.get_raw_mut_ptr(),
                0,
                state.get_raw_mut_ptr::<ArrayHeader>() as i64,
            );
            events_on_state_set(
                state.get_raw_mut_ptr(),
                EVENTS_ON_SIGNAL,
                signal.get_nanbox_f64(),
            );
            events_on_state_set(
                state.get_raw_mut_ptr(),
                EVENTS_ON_ABORT_LISTENER,
                js_nanbox_pointer(abort_listener.get_raw_mut_ptr::<ClosureHeader>() as i64),
            );
            let abort_event = scope.root_nanbox_f64(abort_event_value());
            if let Some(signal_ptr) = object_ptr_from_value(signal.get_nanbox_f64()) {
                perry_runtime::event_target_hook_slots::js_abort_signal_add_listener(
                    signal_ptr,
                    abort_event.get_nanbox_f64(),
                    js_nanbox_pointer(abort_listener.get_raw_mut_ptr::<ClosureHeader>() as i64),
                );
            }
        }
    }

    iter.get_raw_mut_ptr()
}
