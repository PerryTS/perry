//! O1 separates collecting nonmoving holders from ordinary movable backing.
use super::super::*;
use super::support::*;

unsafe fn cell(collecting_holder: bool) -> usize {
    let p = if collecting_holder {
        crate::arena::arena_alloc_gc_collecting_holder(40, 8, GC_TYPE_STRING)
    } else {
        crate::arena::arena_alloc_gc_old(40, 8, GC_TYPE_STRING)
    };
    std::ptr::write_bytes(p, 0, 40);
    p as usize
}

#[test]
fn collecting_holder_publication_blocks_emergency_collection() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _publication = crate::gc::GcSuppressScope::new();
    assert!(!super::super::gc_try_emergency_reclaim());
}
