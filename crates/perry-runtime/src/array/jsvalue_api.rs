//! JSValue-typed convenience wrappers.
use super::*;
use crate::value::JSValue;
use std::ptr;

/// Set an element using JSValue
#[unsafe(no_mangle)]
pub extern "C" fn js_array_set(arr: *mut ArrayHeader, index: u32, value: JSValue) {
    // Convert JSValue bits to f64 for storage
    let bits_as_f64 = f64::from_bits(value.bits());
    js_array_set_f64(arr, index, bits_as_f64);
}

/// Get an element as JSValue
#[unsafe(no_mangle)]
pub extern "C" fn js_array_get(arr: *const ArrayHeader, index: u32) -> JSValue {
    let bits_as_f64 = js_array_get_f64(arr, index);
    JSValue::from_bits(bits_as_f64.to_bits())
}

/// Push a JSValue to the array
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push(arr: *mut ArrayHeader, value: JSValue) -> *mut ArrayHeader {
    let bits_as_f64 = f64::from_bits(value.bits());
    js_array_push_f64(arr, bits_as_f64)
}

/// Allocate and initialize an array from a list of JSValue (stored as u64 bits)
/// This is used for mixed-type arrays where elements can be numbers, strings, objects, etc.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_from_jsvalue(elements: *const u64, count: u32) -> *mut ArrayHeader {
    let arr = js_array_alloc(count);
    unsafe {
        (*arr).length = count;
        let arr_elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
        // Each u64 contains NaN-boxed JSValue bits, store as f64 bits
        for i in 0..count as usize {
            let bits = *elements.add(i);
            let value = f64::from_bits(bits);
            // #5552: demote a uniquely-owned source string before it aliases its
            // slot — the JSValue sibling of the already-covered
            // `js_array_from_values` (#5548). No-op for SSO / non-string.
            crate::string::js_string_addref_if_heap_string(value);
            // GC_STORE_AUDIT(BARRIERED): JSValue array initialization is followed by layout/barrier rebuild.
            ptr::write(arr_elements.add(i), value);
        }
        rebuild_array_layout(arr);
    }
    arr
}

/// Get an element from a mixed-type array (returns raw u64 bits for JSValue)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_get_jsvalue(arr: *const ArrayHeader, index: u32) -> u64 {
    let bits_as_f64 = js_array_get_f64(arr, index);
    bits_as_f64.to_bits()
}

/// Set an element in a mixed-type array (value is raw u64 bits for JSValue)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_jsvalue(arr: *mut ArrayHeader, index: u32, value: u64) {
    let bits_as_f64 = f64::from_bits(value);
    js_array_set_f64(arr, index, bits_as_f64);
}

/// Set an element in a mixed-type array, extending the array if needed.
/// Returns the (possibly reallocated) array pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_jsvalue_extend(
    arr: *mut ArrayHeader,
    index: u32,
    value: u64,
) -> *mut ArrayHeader {
    let bits_as_f64 = f64::from_bits(value);
    js_array_set_f64_extend(arr, index, bits_as_f64)
}

/// Push a JSValue (as u64 bits) to a mixed-type array
#[unsafe(no_mangle)]
pub extern "C" fn js_array_push_jsvalue(arr: *mut ArrayHeader, value: u64) -> *mut ArrayHeader {
    let bits_as_f64 = f64::from_bits(value);
    js_array_push_f64(arr, bits_as_f64)
}
