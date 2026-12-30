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
fn live_large_array_is_promoted_by_identity_and_remembers_its_young_child() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let arr = large_array();
        let p = arr as usize;
        js_shadow_slot_set(0, ptr_bits(p));
        let child = small_array();
        crate::array::js_array_set_f64_extend(arr, 0, f64::from_bits(ptr_bits(child as usize)));
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_young_collection(&trace);
        // A cell is old after two young collections. A child written between
        // them stays young when the container becomes old.
        assert!(
            crate::gc::kept_in_place(slot_value(arr, 0), child as usize),
            "the collection must have reached the first child"
        );
        let child = small_array();
        crate::array::js_array_set_f64_extend(arr, 0, f64::from_bits(ptr_bits(child as usize)));
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_young_collection(&trace);
        assert_eq!(cell_generation(p), Some(crate::pheap::Gen::Old));
        assert_eq!(
            (js_shadow_slot_get(0) & POINTER_MASK) as usize,
            p,
            "never moved"
        );
        assert_eq!(
            crate::arena::classify_heap_generation(p),
            HeapGeneration::Old
        );
        assert!(crate::arena::is_large_storage(p));
        let header = header_from_user_ptr(p as *const u8);
        assert_ne!((*header).gc_flags & GC_FLAG_TENURED, 0);
        let moved = slot_value(arr, 0);
        assert!(
 crate::gc::kept_in_place(moved, child as usize),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
        assert_eq!(crate::array::js_array_get_f64(moved as *mut _, 0), 42.0);
        // The child has survived one collection, its container two.
        assert_eq!(cell_generation(moved), Some(crate::pheap::Gen::Survivor));
        assert!(
            crate::pheap::reads_slot(
                header as *mut u8,
                crate::array::array_elements_ptr(arr) as usize
            ),
            "a promoted container must remember its still-young child"
        );
        // The next minor reaches the child through that entry alone.
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        assert_eq!(cell_generation(moved), Some(crate::pheap::Gen::Old));
        let again = slot_value(arr, 0);
        assert_eq!(crate::array::js_array_get_f64(again as *mut _, 0), 42.0);
        assert_eq!(
            crate::arena::classify_heap_generation(p),
            HeapGeneration::Old
        );
    })
    .join()
    .unwrap();
}

#[test]
fn old_parent_retains_young_large_array_and_a_later_full_reclaims_it() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let (old, elements) = alloc_old_test_array(4);
        js_shadow_slot_set(0, ptr_bits(old as usize));
        let arr = large_array();
        let p = arr as usize;
        let child = small_array();
        crate::array::js_array_set_f64_extend(arr, 7, f64::from_bits(ptr_bits(child as usize)));
        *elements = ptr_bits(p);
        runtime_write_barrier_slot(old as usize, elements as usize, ptr_bits(p));
        assert!(remembered_child_needs_tracking(p));
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        assert_eq!(
            cell_generation(p),
            Some(crate::pheap::Gen::Old),
            "old after two young collections"
        );
        assert_eq!((*elements & POINTER_MASK) as usize, p);
        assert_eq!(
            crate::arena::classify_heap_generation(p),
            HeapGeneration::Old
        );
        let kept = slot_value(arr, 7);
        assert_eq!(crate::array::js_array_get_f64(kept as *mut _, 0), 42.0);
        *elements = 0;
        full_collection();
        assert_eq!(
            crate::arena::classify_heap_space(p),
            HeapSpace::Unknown,
            "old-large ownership is retired by the later full"
        );
    })
    .join()
    .unwrap();
}

#[test]
fn growth_past_the_cutoff_forwards_into_young_large_storage() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let source = small_array();
        let child = small_array();
        crate::array::js_array_set_f64_extend(source, 1, f64::from_bits(ptr_bits(child as usize)));
        // The root keeps the pre-grow address: the minor must follow the stub.
        js_shadow_slot_set(0, ptr_bits(source as usize));
        let grown = crate::array::js_array_grow(source, LARGE_CAPACITY);
        let g = grown as usize;
        assert_ne!(g, source as usize);
        assert_eq!(
            crate::arena::classify_heap_generation(g),
            HeapGeneration::Nursery
        );
        assert!(
            crate::arena::is_large_storage(g),
            "a young source grows into young large storage"
        );
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_young_collection(&trace);
        assert!(
            crate::gc::kept_in_place(js_shadow_slot_get(0), source as usize),
            "the root still names the stub"
        );
        assert!(
            collection_reached(g),
            "the grown array is reached through the stub"
        );
        assert!(
            collection_reached(child as usize),
            "the element is reached through the grown array"
        );
        let kept = slot_value(grown, 1);
        assert_eq!(crate::array::js_array_get_f64(kept as *mut _, 0), 42.0);
        // A young large source grows young again, and its stub dies at the minor.
        js_shadow_slot_set(0, 0);
        let big = large_array();
        js_shadow_slot_set(0, ptr_bits(big as usize));
        let bigger = crate::array::js_array_grow(big, 2 * LARGE_CAPACITY) as usize;
        // Nothing names the stub from here on: the root names the grown array.
        js_shadow_slot_set(0, ptr_bits(bigger));
        assert_eq!(
            crate::arena::classify_heap_generation(bigger),
            HeapGeneration::Nursery
        );
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        assert_eq!((js_shadow_slot_get(0) & POINTER_MASK) as usize, bigger);
        assert_eq!(
            cell_generation(big as usize),
            None,
            "the unnamed stub dies at the minor"
        );
        assert!(
            collection_reached(bigger),
            "the grown large array is reached"
        );
    })
    .join()
    .unwrap();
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
            assert!(
                crate::pheap::reads_slot(
                    header_from_user_ptr(arr.cast()) as *mut u8,
                    crate::array::array_elements_ptr(arr).add(3) as usize
                ),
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
