//! What counts as an array does not depend on its length, only on its
//! allocation.

use super::*;
use crate::gc::GcSuppressScope;

const LEN: u32 = 100_000_001;

/// A three-element array grown to room for `LEN` + 1 elements: the address it
/// had before, and the one it has now. The elements in between are never read.
unsafe fn grown() -> (*mut ArrayHeader, *mut ArrayHeader) {
    let mut old = js_array_alloc(MIN_ARRAY_CAPACITY);
    for value in 0..3 {
        old = js_array_push_f64(old, value as f64);
    }
    let arr = js_array_grow(old, LEN + 1);
    assert_ne!(arr, old);
    (*arr).length = LEN;
    (old, arr)
}

#[test]
fn a_dense_array_of_any_length_is_an_array() {
    let _no_move = GcSuppressScope::new();
    unsafe {
        let (old, arr) = grown();
        assert_eq!(clean_arr_ptr(arr), arr as *const _);
        assert_eq!(clean_arr_ptr(old), arr as *const _);
        js_array_set_f64(old, LEN - 1, 7.0);
        assert_eq!(js_array_get_f64(old, LEN - 1), 7.0);
        assert_eq!(js_array_push_f64(old, 8.0), arr);
        assert_eq!(
            (js_array_length(old), js_array_get_f64(arr, LEN)),
            (LEN + 1, 8.0)
        );
        let value = crate::value::js_nanbox_pointer(old as i64);
        crate::object::js_object_prevent_extensions(value);
        assert_ne!(
            array_object_flags_resolved(arr) & crate::gc::OBJ_FLAG_NO_EXTEND,
            0
        );
        // The two far elements go back to holes with the length; all between
        // them and the first three still are.
        for index in [LEN - 1, LEN] {
            // GC_STORE_AUDIT(POINTER_FREE): `TAG_HOLE` names nothing.
            array_elements_ptr(arr)
                .add(index as usize)
                .write(crate::value::TAG_HOLE);
        }
        (*arr).length = 3;
    }
}

#[test]
fn a_capacity_the_allocation_does_not_have_is_refused() {
    let _no_move = GcSuppressScope::new();
    unsafe {
        let arr = js_array_push_f64(js_array_alloc(MIN_ARRAY_CAPACITY), 1.0);
        let (length, capacity) = ((*arr).length, (*arr).capacity);
        // Far elements live in the named layout: any length is one.
        (*arr).length = LEN;
        assert_eq!(clean_arr_ptr(arr), arr as *const _);
        (*arr).capacity = LEN - 1;
        assert!(clean_arr_ptr(arr).is_null());
        (*arr).length = length;
        (*arr).capacity = capacity;
    }
}
