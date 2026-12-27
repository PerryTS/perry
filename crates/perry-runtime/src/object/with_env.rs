//! Minimal ECMAScript ObjectEnvironmentRecord helpers for `with`.
//!
//! The compiler lowers `with (obj) { ident }` reads/writes into explicit
//! probes of the captured object value. These helpers provide the runtime
//! pieces that are genuinely dynamic: prototype-chain HasProperty,
//! `Symbol.unscopables`, property reads, and strict PutValue rechecks.

use super::*;
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::{JSValue, js_is_truthy, js_nanbox_pointer, js_nanbox_string};

fn throw_type_error(message: &'static [u8]) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[inline]
fn key_as_value(key: *const StringHeader) -> f64 {
    js_nanbox_string(key as i64)
}

/// `ToObject(bindings)` as the `with` object environment record: null /
/// undefined throw a TypeError; a primitive (number / string / boolean /
/// bigint / symbol) is boxed into its wrapper object; an object passes through.
/// Returns the (possibly boxed) value as a NaN-boxed-pointer f64 so callers can
/// use it for both `HasProperty` probes and field access on a single, stable
/// object. Without the boxing, `with (2)` / `with ("str")` threw instead of
/// probing the wrapper's own properties (and falling back to the outer scope).
#[inline]
fn to_object_bindings(bindings: f64) -> f64 {
    let value = JSValue::from_bits(bindings.to_bits());
    if value.is_null() || value.is_undefined() {
        throw_type_error(b"Cannot convert undefined or null to object");
    }
    if value.is_pointer() {
        return bindings;
    }
    crate::object::alloc::js_object_coerce(bindings)
}

#[inline]
fn object_ptr(bindings: f64) -> *mut ObjectHeader {
    let coerced = to_object_bindings(bindings);
    let coerced_val = JSValue::from_bits(coerced.to_bits());
    if !coerced_val.is_pointer() {
        throw_type_error(b"with object environment requires an object");
    }
    let ptr = coerced_val.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        throw_type_error(b"with object environment requires an object");
    }
    ptr
}

#[inline]
fn has_property(bindings: f64, key: *const StringHeader) -> bool {
    !key.is_null() && js_is_truthy(js_object_has_property(bindings, key_as_value(key))) != 0
}

#[unsafe(no_mangle)]
pub extern "C" fn js_with_has_binding(bindings: f64, key: *const StringHeader) -> i32 {
    if key.is_null() {
        return 0;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_string_ptr(key);
    let bindings = scope.root_nanbox_f64(to_object_bindings(bindings));
    if !key.with_const_ptr(|key| has_property(bindings.get_nanbox_f64(), key)) {
        return 0;
    }
    let symbol = crate::symbol::well_known_symbol("unscopables");
    let unscopables = unsafe {
        crate::symbol::js_object_get_symbol_property(
            bindings.get_nanbox_f64(),
            js_nanbox_pointer(symbol as i64),
        )
    };
    let unscopables = JSValue::from_bits(unscopables.to_bits());
    if unscopables.is_pointer() {
        let obj = unscopables.as_pointer::<ObjectHeader>();
        let blocked = key.with_const_ptr(|key| js_object_get_field_by_name_f64(obj, key));
        if js_is_truthy(blocked) != 0 {
            return 0;
        }
    }

    1
}

#[unsafe(no_mangle)]
pub extern "C" fn js_with_get_binding(bindings: f64, key: *const StringHeader) -> f64 {
    let ptr = object_ptr(bindings);
    js_object_get_field_by_name_f64(ptr as *const ObjectHeader, key)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_with_set_binding(
    bindings: f64,
    key: *const StringHeader,
    value: f64,
    strict: i32,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_string_ptr(key);
    let rhs = scope.root_nanbox_f64(value);
    let target = scope.root_nanbox_f64(to_object_bindings(bindings));
    if strict != 0 && !key.with_const_ptr(|key| has_property(target.get_nanbox_f64(), key)) {
        crate::error::js_throw_reference_error_unresolvable_assignment(
            key.with_const_ptr(key_as_value),
        );
    }
    let coerced = target.get_nanbox_f64();
    crate::proxy::js_put_value_set(
        coerced,
        key.with_const_ptr(key_as_value),
        rhs.get_nanbox_f64(),
        coerced,
        strict,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_with_delete_binding(bindings: f64, key: *const StringHeader) -> i32 {
    let ptr = object_ptr(bindings);
    js_object_delete_field(ptr, key)
}

/// Write `name` on an object of a nested `with` if it has the name. `false`
/// leaves the write to the next object outwards.
#[unsafe(no_mangle)]
pub extern "C" fn js_with_env_set(bindings: f64, name: f64, value: f64, strict: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let bindings = scope.root_nanbox_f64(bindings);
    let value = scope.root_nanbox_f64(value);
    let strict = js_is_truthy(strict);
    let key = scope.root_string_ptr(crate::builtins::js_string_coerce(name));
    let holds = key.with_const_ptr(|key| js_with_has_binding(bindings.get_nanbox_f64(), key)) != 0;
    if holds {
        let (bindings, value) = (bindings.get_nanbox_f64(), value.get_nanbox_f64());
        key.with_const_ptr(|key| js_with_set_binding(bindings, key, value, strict));
    }
    f64::from_bits(JSValue::bool(holds).bits())
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_WITH_ENV_SET: extern "C" fn(f64, f64, f64, f64) -> f64 = js_with_env_set;
