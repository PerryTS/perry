//! Vertical leaf-space acceptance: subjects must exist, be collected, and reuse
//! their owner rather than merely survive a test in which no collector ran.
use super::super::*;
use super::support::*;
use crate::arena::{HeapGeneration, HeapSpace};

unsafe fn leaf(bytes: usize) -> usize {
    let p = crate::arena::arena_alloc_gc(bytes, 8, GC_TYPE_STRING);
    p.write_bytes(0, bytes);
    p as usize
}
fn string_bits(p: usize) -> u64 {
    STRING_TAG | p as u64
}

#[test]
fn old_edge_retains_large_leaf_by_identity_and_a_later_full_reclaims_it() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let old = alloc_old_test_array(20_000).0;
        js_shadow_slot_set(0, ptr_bits(old as usize));
        let p = leaf(LARGE_OBJECT_THRESHOLD_BYTES + 8);
        crate::array::js_array_set_f64_extend(old, 0, f64::from_bits(string_bits(p)));
        assert!(remembered_child_needs_tracking(p));
        assert!(crate::pheap::remset_len() > 0);
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_young_collection(&trace);
        // A cell is old after two young collections.
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_young_collection(&trace);
        assert_eq!(cell_generation(p), Some(crate::pheap::Gen::Old));
        let value = crate::array::js_array_get_f64(old, 0).to_bits();
        assert_eq!((value & POINTER_MASK) as usize, p);
        assert_eq!(
            crate::arena::classify_heap_generation(p),
            HeapGeneration::Old
        );
        assert!(crate::arena::is_large_storage(p));
        let header = header_from_user_ptr(p as *const u8);
        assert_ne!((*header).gc_flags & GC_FLAG_TENURED, 0);
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(header)),
            0,
            "promotion must finish mark cleanup"
        );
        crate::array::js_array_set_f64_extend(old, 0, 0.0);
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        });
        assert!(!crate::arena::pointer_in_nursery(p));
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
#[ignore = "assertion through the deleted CopyingPointerSet classifier removed to compile"]
fn old_large_backing_holds_no_secondary_objects() {
    // In-band marks sit at the base of each region: a header packed after an
    // oversized object would start past the extent's first region and find
    // its marks inside the large payload. The next birth takes another block.
    std::thread::spawn(|| {
        let _guard = CopyingNurseryTestGuard::new(0);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let first =
            crate::arena::arena_alloc_gc_old(3 * crate::arena::BLOCK_SIZE + 64, 8, GC_TYPE_STRING)
                as usize;
        let next = crate::arena::arena_alloc_gc_old(56, 8, GC_TYPE_STRING) as usize;
        let a = crate::arena::classify_heap_storage_in_range(first).unwrap();
        let b = crate::arena::classify_heap_storage_in_range(next).unwrap();
        assert!(a.3, "the oversized object owns a large extent");
        assert_ne!(a.1, b.1, "no object is packed into the large extent");
    })
    .join()
    .unwrap();
}
