//! Small arrays must keep distinct identities and survive earlier growth/GC.
use super::*;

#[test]
fn small_arrays_reserve_four_slots_without_sharing_mutable_identity() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let empty = js_array_alloc(0);
    let other = js_array_alloc(0);
    assert_ne!(empty, other);
    unsafe {
        assert_eq!((*empty).capacity, 4);
        assert_eq!(array_physical_capacity(empty), 4);
        for index in 0..4 {
            assert_eq!(
                *array_elements_ptr(empty).add(index),
                crate::value::TAG_HOLE
            );
        }
        for requested in [1, 3, 4, 5, 16, 33] {
            let arr = js_array_alloc(requested);
            let pointers = js_array_alloc_pointer_elements(requested);
            assert_eq!((*pointers).capacity, requested.max(4));
            assert_eq!((*arr).capacity, requested.max(4));
            let holey = js_array_alloc_with_length(requested);
            assert_eq!((*holey).length, requested);
            assert_eq!((*holey).capacity, requested.max(4));
            for index in 0..requested {
                assert_eq!(
                    *array_elements_ptr(holey).add(index as usize),
                    crate::value::TAG_HOLE
                );
            }
        }
    }
    for i in 0..4 {
        assert_eq!(js_array_push_f64(empty, i as f64), empty);
    }
    assert_eq!(js_array_length(other), 0);
    let grown = js_array_push_f64(empty, 4.0);
    assert_ne!(grown, empty);
    assert_eq!(js_array_length(empty), 5);
    for i in 0..5 {
        assert_eq!(js_array_get_f64(empty, i), i as f64);
    }
}
