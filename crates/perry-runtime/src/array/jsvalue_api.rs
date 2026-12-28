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

/// Removes the first element with exactly `value`'s bits, keeping the order and
/// the array's address; returns 0 when there is none. For an array a binding
/// owns: no holes or descriptors. Runs no JS and cannot collect.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_remove_value(arr: *mut ArrayHeader, value: JSValue) -> u32 {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return 0;
    }
    unsafe {
        let elements = array_elements_ptr(arr);
        let len = (*arr).length.min((*arr).capacity) as usize;
        let Some(index) = std::slice::from_raw_parts(elements, len)
            .iter()
            .position(|&bits| bits == value.bits())
        else {
            return 0;
        };
        if index == 0 {
            super::storage::shift_dense(arr);
            return 1;
        }
        let (removed, tail) = (elements.add(index), len - index - 1);
        // The removed word leaves the object and the tail changes slots: a
        // marking cycle must see them.
        crate::gc::satb_log_range(removed, tail + 1);
        // GC_STORE_AUDIT(BARRIERED): the dense-move finisher below translates
        // the moved slots' remembered pages.
        ptr::copy(removed.add(1), removed, tail);
        array_truncate_length(arr, len as u32 - 1);
        super::ek_lower_prefix(arr, index as u32);
        finish_array_dense_move_layout(arr, removed.add(1), removed, tail, removed, 0);
    }
    1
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

#[cfg(test)]
mod remove_value_tests {
    use super::*;

    #[test]
    fn removes_first_middle_and_last_in_place_and_in_order() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let values = [1.0, 2.0, 3.0, 4.0, 5.0].map(|n: f64| JSValue::from_bits(n.to_bits()));
        let array =
            scope.root_raw_mut_ptr(js_array_from_jsvalue(values.map(|v| v.bits()).as_ptr(), 5));
        let arr = array.with_mut_ptr(|a: *mut ArrayHeader| a);
        let read = || {
            (0..js_array_length(arr))
                .map(|i| js_array_get_f64(arr, i))
                .collect::<Vec<_>>()
        };
        for (value, removed, left) in [
            (3.0f64, 1, vec![1.0, 2.0, 4.0, 5.0]),
            (1.0, 1, vec![2.0, 4.0, 5.0]),
            (5.0, 1, vec![2.0, 4.0]),
            (3.0, 0, vec![2.0, 4.0]),
            (4.0, 1, vec![2.0]),
            (2.0, 1, vec![]),
            (2.0, 0, vec![]),
        ] {
            let value = JSValue::from_bits(value.to_bits());
            assert_eq!(js_array_remove_value(arr, value), removed);
            assert_eq!(read(), left);
        }
    }
}
