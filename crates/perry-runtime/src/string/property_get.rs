//! Primitive string own properties followed by one canonical chain operation.
use super::{canonical_string_index, js_string_index_get, short_string_index_get};
use crate::value::JSValue;

/// `value[key]` for a key the compiler proved a Number. Such a key names no
/// method, so this entry never yields an object
/// (`perry`'s `primitive_program`); [`js_string_index_get_boxed`] can.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_index_get_number(value: f64, key: f64) -> f64 {
    const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);
    if let Some(own) = super::growing::read::ascii_index(value, key) {
        return own;
    }
    let receiver = JSValue::from_bits(value.to_bits());
    if receiver.is_any_string() && JSValue::from_bits(key.to_bits()).is_number() {
        let own = if receiver.is_short_string() {
            short_string_index_get(receiver, key)
        } else {
            Some(long_string_index_get(
                value,
                key,
                super::heap_string_index_get,
            ))
        };
        if let Some(own) = own.filter(|v| v.to_bits() != crate::value::TAG_UNDEFINED) {
            return own;
        }
    }
    match crate::object_value_doors::object_door!(STRING_INDEX_GET, index_get_boxed) {
        Some(get) => get(value, key),
        None if receiver.is_undefined() || receiver.is_null() => {
            let name = key.to_string();
            crate::error::js_throw_type_error_property_access(
                receiver.is_null() as u32,
                name.as_ptr(),
                name.len(),
            )
        }
        None => UNDEFINED,
    }
}

/// `value[key]` of a string that is not inline, for a Number `key`.
#[inline(always)]
fn long_string_index_get(
    value: f64,
    key: f64,
    flat: impl FnOnce(*const crate::StringHeader, f64) -> f64,
) -> f64 {
    let bits = value.to_bits();
    if crate::value::is_growing_string_bits(bits) {
        return super::growing::read::index_get(value, key);
    }
    flat(
        super::growing::js_string_lend_pointer(value) as *const crate::StringHeader,
        key,
    )
}

pub(crate) fn index_get_boxed(value: f64, key: f64) -> f64 {
    js_string_index_get_boxed(value, key)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_string_index_get_boxed(value: f64, key: f64) -> f64 {
    if let Some(own) = super::growing::read::ascii_index(value, key) {
        return own;
    }
    let receiver = JSValue::from_bits(value.to_bits());
    if !receiver.is_any_string() {
        return crate::value::js_dyn_index_get(value, key);
    }
    let key_value = JSValue::from_bits(key.to_bits());
    if key_value.is_any_string() || unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        return string_property_get_canonical(value, key);
    }
    // Numeric own indices need no observable key conversion or key allocation.
    if key_value.is_number() {
        let own = if receiver.is_short_string() {
            short_string_index_get(receiver, key)
        } else {
            Some(long_string_index_get(value, key, |s, key| {
                js_string_index_get(s, key)
            }))
        };
        if let Some(own) = own.filter(|v| v.to_bits() != crate::value::TAG_UNDEFINED) {
            return own;
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(key);
    let converted = unsafe { crate::object::js_to_property_key(key.get_nanbox_f64()) };
    string_property_get_canonical(receiver.get_nanbox_f64(), converted)
}

pub(crate) fn string_property_get_canonical(value: f64, key: f64) -> f64 {
    let receiver = JSValue::from_bits(value.to_bits());
    let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
    let name = unsafe {
        crate::string::js_string_key_bytes(JSValue::from_bits(key.to_bits()), &mut scratch)
    };
    let index = if let Some(name) = name {
        if name == b"length" {
            return if receiver.is_short_string() {
                receiver.short_string_utf16_len() as f64
            } else {
                crate::value::js_value_length_f64(value)
            };
        }
        // Past the string's own characters, a getter added to
        // `String.prototype` keeps `value` as its `this`.
        crate::string::addref_heap_string_bits(value.to_bits());
        std::str::from_utf8(name)
            .ok()
            .and_then(canonical_string_index)
    } else {
        None
    };
    if let Some(index) = index {
        if let Some(character) = receiver
            .is_short_string()
            .then(|| short_string_index_get(receiver, index as f64))
            .flatten()
        {
            return character;
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(value);
        let key = scope.root_nanbox_f64(key);
        let string = crate::string::js_string_materialize_to_heap(receiver.get_nanbox_f64());
        let own = js_string_index_get(string, index as f64);
        if own.to_bits() != crate::value::TAG_UNDEFINED {
            return own;
        }
        return crate::object::field_get_set::primitive_canonical_get(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            "String",
        );
    }
    crate::object::field_get_set::primitive_canonical_get(value, key, "String")
}

#[cfg(test)]
mod number_key_tests {
    use super::*;

    #[test]
    fn a_number_key_reads_as_the_general_entry_does() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        for text in ["", "abc", "a longer text", "aé€😀z"] {
            let p = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
            for bits in [
                JSValue::string_ptr(p).bits(),
                JSValue::string_value(p).bits(),
            ] {
                let value = f64::from_bits(bits);
                for key in [0.0, -0.0, 1.0, 2.0, 4.0, 1.5, -1.0, 99.0, f64::NAN, 1e21] {
                    let number = js_string_index_get_number(value, key);
                    let general = js_string_index_get_boxed(value, key);
                    assert_eq!(
                        crate::value::js_jsvalue_equals(number, general),
                        1,
                        "{text}[{key}]"
                    );
                }
            }
        }
    }
}
