//! #11842: the instrument for memory a sweep frees by mistake (`arena::old_sweep_quarantine`).

use super::super::*;
use super::support::*;

/// A malloc object is not on the page heap (`PHEAP_POISON`, `pheap::tests::poison_tests`):
/// `PERRY_GC_PROTECT_OLD_SWEEP` keeps the memory of those the malloc sweep frees.
#[test]
fn the_sweep_quarantine_poisons_a_swept_malloc_object_and_keeps_its_memory() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _mode =
        crate::arena::OldSweepProtectionGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    const PAYLOAD: usize = 40;
    let dead = crate::gc::gc_malloc(PAYLOAD, GC_TYPE_STRING);
    unsafe { std::ptr::write_bytes(dead, 0, PAYLOAD) };
    let header = unsafe { header_from_user_ptr(dead) };
    let (retired_before, _) = crate::arena::old_sweep_quarantine_stats();
    {
        use crate::gc::heap_generation::{HeapChange, HeapChangeKind};
        let _change = HeapChange::begin(HeapChangeKind::Sweep);
        crate::gc::oldgen::sweep_malloc_objects();
    }
    assert!(
        !crate::gc::malloc::gc_malloc_header_is_tracked(header),
        "fixture: the sweep frees the object"
    );
    let (retired_after, _) = crate::arena::old_sweep_quarantine_stats();
    assert!(
        retired_after > retired_before,
        "the instrument must have retired the swept object"
    );
    for word in 0..PAYLOAD / 8 {
        assert_eq!(
            unsafe { dead.cast::<u64>().add(word).read() },
            0x7FFD_0000_DEAD_0000,
            "word {word} of a retired object must read as the poison word"
        );
    }
    for _ in 0..64 {
        assert_ne!(
            crate::gc::gc_malloc(PAYLOAD, GC_TYPE_STRING),
            dead,
            "the memory of a retired object was handed out again"
        );
    }
}
