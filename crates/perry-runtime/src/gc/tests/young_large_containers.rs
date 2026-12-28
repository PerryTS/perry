//! Young large containers: a pointer-bearing cell over the large cutoff is
//! born young in dedicated non-moving storage, is traced by every minor, dies
//! with its children, and is promoted at its address with its young children
//! remembered. Each test asserts that its subject ran (a minor or full that
//! actually freed or promoted the container), not merely that nothing broke.
use super::super::*;
use super::support::*;
use crate::arena::{HeapGeneration, HeapSpace};

const LARGE_CAPACITY: u32 = 20_000;

unsafe fn large_array() -> *mut crate::array::ArrayHeader {
    let arr = crate::array::js_array_alloc(LARGE_CAPACITY);
    assert!(
        (*header_from_user_ptr(arr as *const u8)).size as usize
            > LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES,
        "fixture must cross the pointer-bearing cutoff"
    );
    arr
}

unsafe fn small_array() -> *mut crate::array::ArrayHeader {
    let arr = crate::array::js_array_alloc(2);
    crate::array::js_array_set_f64_extend(arr, 0, 42.0);
    arr
}

unsafe fn slot_value(arr: *mut crate::array::ArrayHeader, index: u32) -> usize {
    (crate::array::js_array_get_f64(arr, index).to_bits() & POINTER_MASK) as usize
}

fn full_collection() {
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
}

#[test]
fn full_collection_promotes_a_young_container_and_remembers_its_young_child() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let arr = large_array();
        let p = arr as usize;
        js_shadow_slot_set(0, ptr_bits(p));
        let child = small_array();
        crate::array::js_array_set_f64_extend(arr, 3, f64::from_bits(ptr_bits(child as usize)));
        full_collection();
        assert_eq!(
            crate::arena::classify_heap_generation(p),
            HeapGeneration::Old
        );
        let after = slot_value(arr, 3);
        if crate::arena::pointer_in_nursery(after) {
            let slot = crate::array::array_elements_ptr(arr) as usize + 3 * 8;
            assert!(
                old_page_has_recorded_slot(crate::arena::generation_page_for_addr(slot)),
                "a sweep-promoted container must remember its still-young child"
            );
        }
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        let moved = slot_value(arr, 3);
        assert_eq!(crate::array::js_array_get_f64(moved as *mut _, 0), 42.0);
    })
    .join()
    .unwrap();
}
