//! Shared ordinary property operations. Proxy dispatch uses installer slots.
use super::*;

/// Is `value` a callable function value: a closure, a class-ref constructor, or
/// a (possibly callable) proxy? Distinct from `is_callable`, which treats *any*
/// pointer-tagged value as callable — that's too loose for trap validation,
/// where a present-but-non-callable trap (e.g. `apply: {}`) must throw a
/// `TypeError` rather than be silently invoked as a no-op.
pub(crate) fn is_callable_function(value: f64) -> bool {
    let bits = value.to_bits();
    // Class constructor function objects and flagged class-reference dispatch.
    if (bits >> 48) == 0x7FFE || crate::object::class_value::class_value_id(value).is_some() {
        return crate::object::class_ref_id(value).is_some();
    }
    // A proxy whose target is callable is itself callable.
    if lookup(value).is_some() {
        return proxy_wraps_callable(value);
    }
    // Capturing/per-evaluation classes are heap class objects rather than
    // constructor closures. They still have [[Call]] (which throws when used
    // without `new`), so a Proxy must retain their callable classification.
    if crate::object::is_class_object_value(value) {
        return true;
    }
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if crate::web_ffi::members::is_function(value) {
        return true;
    }
    // A POINTER_TAG value is callable only if it points at a closure.
    (bits & !POINTER_MASK) == POINTER_TAG && crate::closure::is_closure_bits(bits)
}

pub(crate) fn is_constructor_function(value: f64) -> bool {
    if lookup(value).is_some() {
        return proxy_is_constructor(value);
    }
    // #11229: a per-evaluation class object (a class that captures its
    // enclosing scope -- every such class in a CommonJS module, and any class
    // returned from a factory) is a heap object, not a closure, so the
    // callable check below rejected it and `Reflect.construct(C, args)` threw
    // `is not a constructor` while `new C(...args)` worked. It is always a
    // constructor, and `js_new_function_construct_with_new_target` already
    // replays its constructor with its own captures.
    if crate::object::is_class_object_value(value) {
        return true;
    }
    if !is_callable_function(value) {
        return false;
    }
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if let Some(constructor) = crate::web_ffi::members::is_constructor(value) {
        return constructor;
    }
    !crate::object::extends_target_must_throw(value)
}
