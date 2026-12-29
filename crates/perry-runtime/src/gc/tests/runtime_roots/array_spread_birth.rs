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

#[test]
fn a_spread_birth_that_moves_its_source_reads_it_at_its_new_address() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let source = mixed_source();
    let before = words(source);
    js_shadow_slot_set(0, ptr_bits(source as usize));
    force_next_general_arena_alloc_slow();
    crate::gc::testing::poison();
    arm_birth_collection(&triggers);
    let born = crate::array::js_array_clone_for_spread(f64::from_bits(ptr_bits(source as usize)));
    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as *const ArrayHeader;
    assert!(
        crate::gc::kept_in_place(moved, source as *const _),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let after = words(moved);
    assert!(
        crate::gc::kept_in_place(&after[100..], &before[100..]),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(after[..100], before[..100]);
    assert_eq!(words(born), after);
}
