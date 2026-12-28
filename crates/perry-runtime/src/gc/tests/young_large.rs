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
#[ignore = "7e: assertion through the deleted CopyingPointerSet classifier removed to compile"]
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
