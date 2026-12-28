//! The birth of an array from a spread reads its operands after the collection
//! that its own allocation runs.
use super::*;
use crate::array::{ArrayHeader, js_array_alloc, js_array_push_f64};

fn words(array: *const ArrayHeader) -> Vec<u64> {
    unsafe {
        let elements = crate::array::array_elements_ptr(array) as *const u64;
        (0..(*array).length as usize)
            .map(|i| *elements.add(i))
            .collect()
    }
}

/// An array of 100 numbers and two strings, which nothing else holds.
fn mixed_source() -> *mut ArrayHeader {
    let mut array = js_array_alloc(102);
    for i in 0..100 {
        array = js_array_push_f64(array, f64::from(i));
    }
    for _ in 0..2 {
        let child = f64::from_bits(string_bits(young_leaf()));
        array = js_array_push_f64(array, child);
    }
    array
}
