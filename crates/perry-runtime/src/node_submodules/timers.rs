//! `node:timers/promises` + `node:timers` namespace thunks (#1213).
//!
//! Extracted from `mod.rs` so the parent module stays under the file-size
//! gate. Pure code movement — no logic changes.

use super::TAG_UNDEFINED;
use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};
use crate::object::{js_object_alloc, js_object_set_field_by_name};
use crate::string::js_string_from_bytes;
use crate::value::JSValue;

/// #3067 — `node:timers/promises` helpers reject a non-number `delay` and a
/// non-object `options` with the same `TypeError [ERR_INVALID_ARG_TYPE]` shape
/// Node emits. A missing (`undefined`) argument is allowed: Node defaults the
/// delay and treats absent options as the empty object. `NaN` is a number, so
/// it passes here (the warn/coerce path is tracked by #2966).
fn invalid_arg_type_error(message: &str) -> f64 {
    crate::fs::validate::build_type_error_with_code_value(message, "ERR_INVALID_ARG_TYPE")
}

fn rejected_promise_value(reason: f64) -> f64 {
    crate::value::js_nanbox_pointer(crate::promise::js_promise_rejected(reason) as i64)
}

fn validate_delay(delay: f64) -> Result<(), f64> {
    let jv = JSValue::from_bits(delay.to_bits());
    if jv.is_undefined() || crate::fs::validate::is_numeric(jv) {
        return Ok(());
    }
    let message = format!(
        "The \"delay\" argument must be of type number. Received {}",
        crate::fs::validate::describe_received(delay)
    );
    Err(invalid_arg_type_error(&message))
}

/// Accept `undefined` (no options) or a non-null, non-array object; anything
/// else throws like Node's `validateObject`. Mirrors the `Array`/`null`
/// detection used by `describe_received`.
fn validate_options(options: f64) -> Result<(), f64> {
    let jv = JSValue::from_bits(options.to_bits());
    if jv.is_undefined() || is_plain_object(options) {
        return Ok(());
    }
    let message = format!(
        "The \"options\" argument must be of type object. Received {}",
        crate::fs::validate::describe_received(options)
    );
    Err(invalid_arg_type_error(&message))
}

/// True when `value` is a heap object that is not an array — the shape Node's
/// `validateObject` admits for a timer `options` bag.
fn is_plain_object(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let ptr = jv.as_pointer::<u8>();
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return false;
    }
    let gc_header = unsafe { &*(ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader) };
    crate::gc_type_is_not_array!(gc_header.obj_type)
}

fn options_ref(options: f64) -> Result<bool, f64> {
    let Some(value) = super::stream_promises::get_object_property(options, b"ref") else {
        return Ok(true);
    };
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_bool() {
        return Ok(jv.as_bool());
    }
    let message = format!(
        "The \"options.ref\" property must be of type boolean. Received {}",
        crate::fs::validate::describe_received(value)
    );
    Err(invalid_arg_type_error(&message))
}

/// The timer behind a `node:timers/promises` promise: a `setTimeout` of `delay`
/// milliseconds, or a `setImmediate` for `None`, whose callback resolves the
/// promise with `value`. As a callback it runs in its place among the others,
/// and the reactions of the promise run before the next one. An abort of
/// `signal` cancels it.
fn promise_timer(delay: Option<f64>, value: f64, has_ref: bool, signal: Option<f64>) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let signal = scope.root_nanbox_f64(signal.unwrap_or(undefined));
    let promise = scope.root_nanbox_f64(boxed_ptr(crate::promise::js_promise_new()));
    let fired = js_closure_alloc(crate::fn_info!(promise_timer_fired, 0), 4);
    js_closure_set_capture_f64(fired, 0, promise.get_nanbox_f64());
    js_closure_set_capture_f64(fired, 1, value.get_nanbox_f64());
    js_closure_set_capture_f64(fired, 2, signal.get_nanbox_f64());
    js_closure_set_capture_f64(fired, 3, undefined);
    let fired = scope.root_nanbox_f64(boxed_ptr(fired));
    let callback = crate::value::js_nanbox_get_pointer(fired.get_nanbox_f64());
    let id = crate::timer::schedule_promise_callback_timer(callback, delay);
    if !has_ref {
        crate::timer::js_timer_unref(id);
    }
    if super::stream_promises::object_ptr_from_value(signal.get_nanbox_f64()).is_some() {
        let listener = js_closure_alloc(crate::fn_info!(promise_timer_aborted, 0), 3);
        js_closure_set_capture_f64(listener, 0, promise.get_nanbox_f64());
        js_closure_set_capture_f64(listener, 1, id as f64);
        js_closure_set_capture_f64(listener, 2, signal.get_nanbox_f64());
        let listener = scope.root_nanbox_f64(boxed_ptr(listener));
        let fired = boxed_value_to_ptr(fired.get_nanbox_f64());
        js_closure_set_capture_f64(fired, 3, listener.get_nanbox_f64());
        let event = boxed_abort_event();
        if let Some(signal) = super::stream_promises::object_ptr_from_value(signal.get_nanbox_f64())
        {
            crate::event_target_hook_slots::js_abort_signal_add_listener(
                signal,
                event,
                listener.get_nanbox_f64(),
            );
        }
    }
    promise.get_nanbox_f64()
}

fn boxed_abort_event() -> f64 {
    f64::from_bits(JSValue::string_ptr(string_key(b"abort")).bits())
}

fn remove_abort_listener(
    signal: &crate::gc::RuntimeHandle<'_>,
    listener: &crate::gc::RuntimeHandle<'_>,
) {
    let event = boxed_abort_event();
    if let Some(signal) = super::stream_promises::object_ptr_from_value(signal.get_nanbox_f64()) {
        crate::event_target_hook_slots::js_abort_signal_remove_listener(
            signal,
            event,
            listener.get_nanbox_f64(),
        );
    }
}

extern "C" fn promise_timer_fired(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [promise, value, signal, listener] =
        [0, 1, 2, 3].map(|i| scope.root_nanbox_f64(js_closure_get_capture_f64(closure, i)));
    if !JSValue::from_bits(listener.get_nanbox_u64()).is_undefined() {
        remove_abort_listener(&signal, &listener);
    }
    let promise = boxed_value_to_ptr(promise.get_nanbox_f64());
    let value = value.get_nanbox_f64();
    // Only an object can be a promise or another thenable.
    if JSValue::from_bits(value.to_bits()).is_pointer() {
        crate::promise::assimilate::promise_resolve_assimilating(promise, value);
    } else {
        crate::promise::js_promise_resolve(promise, value);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn promise_timer_aborted(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let id = js_closure_get_capture_f64(closure, 1) as i64;
    let signal = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 2));
    let listener = scope.root_nanbox_f64(boxed_ptr(closure));
    crate::timer::clearTimeout(id);
    crate::timer::clearImmediate(id);
    // The listener leaves the signal after the abort and before the reactions of the wait.
    let settled = js_closure_alloc(crate::fn_info!(promise_timer_abort_settled, 0), 2);
    js_closure_set_capture_f64(settled, 0, signal.get_nanbox_f64());
    js_closure_set_capture_f64(settled, 1, listener.get_nanbox_f64());
    crate::builtins::js_queue_microtask(settled as i64);
    let error = super::stream_promises::abort_error_value();
    crate::promise::js_promise_reject(boxed_value_to_ptr(promise.get_nanbox_f64()), error);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn promise_timer_abort_settled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [signal, listener] =
        [0, 1].map(|i| scope.root_nanbox_f64(js_closure_get_capture_f64(closure, i)));
    remove_abort_listener(&signal, &listener);
    f64::from_bits(TAG_UNDEFINED)
}

/// node:timers/promises.setTimeout(delay, value?) — a Promise that resolves
/// with `value` (or undefined) after `delay` ms. The closure dispatch pads a missing
/// `value` arg with undefined (arity registered in `ensure_export_singleton`).
/// Refs #1213.
pub(crate) extern "C" fn timers_promises_set_timeout(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    delay_ms: f64,
    value: f64,
    options: f64,
) -> f64 {
    if let Err(err) = validate_delay(delay_ms) {
        return rejected_promise_value(err);
    }
    if let Err(err) = validate_options(options) {
        return rejected_promise_value(err);
    }
    let signal = super::stream_promises::options_signal(options);
    let has_ref = match options_ref(options) {
        Ok(has_ref) => has_ref,
        Err(err) => return rejected_promise_value(err),
    };
    if let Some(signal) = signal {
        if super::stream_promises::signal_aborted(signal) {
            let reason = super::stream_promises::signal_reason(signal);
            return rejected_promise_value(reason);
        }
    }
    promise_timer(Some(delay_ms), value, has_ref, signal)
}

/// node:timers/promises.setImmediate(value?, options?) — a Promise that
/// resolves with `value` (or undefined) in the check phase and honors the same
/// `signal` / `ref` option bag as the other timers/promises helpers.
/// Refs #1213.
pub(crate) extern "C" fn timers_promises_set_immediate(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    options: f64,
) -> f64 {
    if let Err(err) = validate_options(options) {
        return rejected_promise_value(err);
    }
    let signal = super::stream_promises::options_signal(options);
    let has_ref = match options_ref(options) {
        Ok(has_ref) => has_ref,
        Err(err) => return rejected_promise_value(err),
    };
    if let Some(signal) = signal {
        if super::stream_promises::signal_aborted(signal) {
            let reason = super::stream_promises::signal_reason(signal);
            return rejected_promise_value(reason);
        }
    }
    promise_timer(None, value, has_ref, signal)
}

pub(crate) extern "C" fn timers_promises_scheduler_wait(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    delay_ms: f64,
    options: f64,
) -> f64 {
    timers_promises_set_timeout(
        _closure,
        this,
        delay_ms,
        f64::from_bits(TAG_UNDEFINED),
        options,
    )
}

pub(crate) extern "C" fn timers_promises_scheduler_yield(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    promise_timer(None, f64::from_bits(TAG_UNDEFINED), true, None)
}

fn string_key(bytes: &[u8]) -> *mut crate::string::StringHeader {
    js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn boxed_ptr<T>(ptr: *const T) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *const u8).bits())
}

fn boxed_value_to_ptr<T>(value: f64) -> *mut T {
    let value = JSValue::from_bits(value.to_bits());
    if value.is_pointer() {
        value.as_pointer::<T>() as *mut T
    } else {
        std::ptr::null_mut()
    }
}

fn iter_result(value: f64, done: bool) -> f64 {
    unsafe {
        crate::iter_result::make_iter_result(
            crate::value::JSValue::from_bits(value.to_bits()),
            done,
        )
    }
}

extern "C" fn timers_promises_interval_next(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let value = js_closure_get_capture_f64(closure, 0);
    let signal = js_closure_get_capture_f64(closure, 1);
    let delay_ms = js_closure_get_capture_f64(closure, 2);
    let closed = js_closure_get_capture_f64(closure, 3);
    let has_ref = js_closure_get_capture_f64(closure, 4) != 0.0;
    let validation_error = js_closure_get_capture_f64(closure, 5);
    if closed != 0.0 {
        return boxed_ptr(crate::promise::js_promise_resolved(iter_result(
            f64::from_bits(TAG_UNDEFINED),
            true,
        )) as *const u8);
    }
    if !JSValue::from_bits(validation_error.to_bits()).is_undefined() {
        js_closure_set_capture_f64(closure as *mut ClosureHeader, 3, 1.0);
        js_closure_set_capture_f64(
            closure as *mut ClosureHeader,
            5,
            f64::from_bits(TAG_UNDEFINED),
        );
        return boxed_ptr(crate::promise::js_promise_rejected(validation_error) as *const u8);
    }
    if !JSValue::from_bits(signal.to_bits()).is_undefined()
        && super::stream_promises::signal_aborted(signal)
    {
        let reason = super::stream_promises::signal_reason(signal);
        js_closure_set_capture_f64(closure as *mut ClosureHeader, 3, 1.0);
        return boxed_ptr(crate::promise::js_promise_rejected(reason) as *const u8);
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal);
    let result = iter_result(value, false);
    promise_timer(
        Some(delay_ms),
        result,
        has_ref,
        Some(signal.get_nanbox_f64()),
    )
}

extern "C" fn timers_promises_interval_self(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    js_closure_get_capture_f64(closure, 0)
}

extern "C" fn timers_promises_interval_return(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let next_value = js_closure_get_capture_f64(closure, 0);
    let next = boxed_value_to_ptr::<ClosureHeader>(next_value);
    js_closure_set_capture_f64(next, 3, 1.0);
    boxed_ptr(
        crate::promise::js_promise_resolved(iter_result(f64::from_bits(TAG_UNDEFINED), true))
            as *const u8,
    )
}

/// node:timers/promises.setInterval(delay, value, options) — async iterator
/// that resolves each `.next()` after the requested delay until it is
/// returned or the optional AbortSignal rejects the pending tick.
pub(crate) extern "C" fn timers_promises_set_interval(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    delay_ms: f64,
    value: f64,
    options: f64,
) -> f64 {
    let mut validation_error = f64::from_bits(TAG_UNDEFINED);
    if let Err(err) = validate_delay(delay_ms) {
        validation_error = err;
    } else if let Err(err) = validate_options(options) {
        validation_error = err;
    }
    let signal = if JSValue::from_bits(validation_error.to_bits()).is_undefined() {
        super::stream_promises::options_signal(options)
            .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
    } else {
        f64::from_bits(TAG_UNDEFINED)
    };
    let has_ref = if JSValue::from_bits(validation_error.to_bits()).is_undefined() {
        match options_ref(options) {
            Ok(has_ref) => has_ref,
            Err(err) => {
                validation_error = err;
                true
            }
        }
    } else {
        true
    };
    let obj = js_object_alloc(0, 4);
    let obj_value = boxed_ptr(obj as *const u8);

    let next = js_closure_alloc(crate::fn_info!(timers_promises_interval_next, 0), 6);
    js_closure_set_capture_f64(next, 0, value);
    js_closure_set_capture_f64(next, 1, signal);
    js_closure_set_capture_f64(next, 2, delay_ms);
    js_closure_set_capture_f64(next, 3, 0.0);
    js_closure_set_capture_f64(next, 4, has_ref as i32 as f64);
    js_closure_set_capture_f64(next, 5, validation_error);
    js_object_set_field_by_name(obj, string_key(b"next"), boxed_ptr(next as *const u8));

    let ret = js_closure_alloc(crate::fn_info!(timers_promises_interval_return, 0), 1);
    js_closure_set_capture_f64(ret, 0, boxed_ptr(next as *const u8));
    js_object_set_field_by_name(obj, string_key(b"return"), boxed_ptr(ret as *const u8));

    let ret = js_closure_alloc(crate::fn_info!(timers_promises_interval_self, 0), 1);
    js_closure_set_capture_f64(ret, 0, obj_value);
    let sym = crate::symbol::well_known_symbol("asyncIterator");
    if !sym.is_null() {
        unsafe {
            crate::symbol::js_object_set_symbol_property(
                obj_value,
                boxed_ptr(sym as *const u8),
                boxed_ptr(ret as *const u8),
            );
        }
    }

    obj_value
}

// ── node:timers namespace (`import * as timers from "node:timers"`) ──────────
// Route to the SAME global timer runtime fns the bare globals use, so
// `timers.setTimeout(...)` matches `setTimeout(...)`. NOTE: named imports
// (`import { setTimeout } from "node:timers"`) deliberately bypass this and
// keep the codegen global fast-path (which handles `setTimeout(fn, delay,
// ...args)` varargs) — compile.rs skips registering node:timers named imports
// as submodule exports. Refs #1213.
fn callback_arg_to_i64(v: f64) -> i64 {
    (v.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64
}

fn rest_array_values(rest: f64) -> crate::gc::HeldValues {
    let value = JSValue::from_bits(rest.to_bits());
    if !value.is_pointer() {
        return crate::gc::HeldValues::new();
    }

    let arr = value.as_pointer::<crate::array::ArrayHeader>();
    let len = crate::array::js_array_length(arr);
    let mut values = crate::gc::HeldValues::with_capacity(len as usize);
    for index in 0..len {
        values.push(crate::array::js_array_get_f64(arr, index));
    }
    values
}

pub(crate) extern "C" fn timers_ns_set_timeout(
    _c: *const ClosureHeader,
    _this: crate::closure::JsThis,
    cb: f64,
    ms: f64,
    rest: f64,
) -> f64 {
    let args = rest_array_values(rest);
    crate::value::js_nanbox_pointer(unsafe {
        crate::timer::js_set_timeout_callback_args(
            callback_arg_to_i64(cb),
            ms,
            args.as_ptr(),
            args.len() as i32,
        )
    })
}
pub(crate) extern "C" fn timers_ns_set_interval(
    _c: *const ClosureHeader,
    _this: crate::closure::JsThis,
    cb: f64,
    ms: f64,
    rest: f64,
) -> f64 {
    let args = rest_array_values(rest);
    crate::value::js_nanbox_pointer(unsafe {
        crate::timer::js_set_interval_callback_args(
            callback_arg_to_i64(cb),
            ms,
            args.as_ptr(),
            args.len() as i32,
        )
    })
}
pub(crate) extern "C" fn timers_ns_set_immediate(
    _c: *const ClosureHeader,
    _this: crate::closure::JsThis,
    cb: f64,
    rest: f64,
) -> f64 {
    let args = rest_array_values(rest);
    crate::value::js_nanbox_pointer(unsafe {
        crate::timer::js_set_immediate_callback_args(
            callback_arg_to_i64(cb),
            args.as_ptr(),
            args.len() as i32,
        )
    })
}
pub(crate) extern "C" fn timers_ns_clear_timeout(
    _c: *const ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::timer::js_clear_timeout_value(arg);
    f64::from_bits(TAG_UNDEFINED)
}
pub(crate) extern "C" fn timers_ns_clear_interval(
    _c: *const ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::timer::js_clear_interval_value(arg);
    f64::from_bits(TAG_UNDEFINED)
}
pub(crate) extern "C" fn timers_ns_clear_immediate(
    _c: *const ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::timer::js_clear_immediate_value(arg);
    f64::from_bits(TAG_UNDEFINED)
}

pub(crate) extern "C" fn timers_promises_scheduler(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    let msg = b"scheduler is not a function";
    let msg = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let err = crate::error::CoreError::type_error(msg);
    crate::exception::throw_core(err)
}
