//! Old => TENURED holds for every old-generation birth. The barrier's parent
//! gate (`parent_flags_may_need_remembering`, mirrored by codegen) reads an
//! untenured arena header as young and remembers nothing, so an old object
//! born without the bit loses the young children stored into it at the next
//! minor whenever its page is not already dirty for another reason.

use super::super::*;
use super::support::*;

unsafe fn assert_born_tenured(user: usize, path: &str) {
    assert!(
        crate::arena::pointer_in_old_gen(user),
        "{path}: premise, born old"
    );
    let flags = (*header_from_user_ptr(user as *const u8)).gc_flags;
    assert_ne!(flags & GC_FLAG_ARENA, 0, "{path}: arena header");
    assert_ne!(
        flags & GC_FLAG_TENURED,
        0,
        "{path}: born old but not TENURED"
    );
    assert!(
        super::super::barrier_store::parent_flags_may_need_remembering(flags),
        "{path}: the barrier's parent gate would skip this old object"
    );
}

/// Red control: drop `GC_FLAG_TENURED` in `arena::paged_old_birth`.
#[test]
fn every_old_generation_birth_and_promotion_is_tenured() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    for (size, path) in [(64, "small old birth"), (40_000, "large old birth")] {
        let cell = crate::arena::arena_alloc_gc_old(size, 8, GC_TYPE_STRING) as usize;
        assert_eq!(
            cell_generation(cell),
            Some(crate::pheap::Gen::Old),
            "{path}"
        );
        unsafe { assert_born_tenured(cell, path) };
    }
    for cell in [
        crate::arena::arena_alloc_gc(64, 8, GC_TYPE_STRING),
        crate::arena::arena_alloc_gc(40_000, 8, GC_TYPE_STRING),
        crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_STRING),
        crate::arena::arena_alloc_gc_old(40_000, 8, GC_TYPE_STRING),
        gc_malloc(64, GC_TYPE_STRING),
    ] {
        assert_eq!(
            unsafe { crate::arena::cell_in_nursery(cell) },
            crate::arena::pointer_in_nursery(cell as usize),
            "the header and the page name one generation"
        );
    }
    let leaf = young_leaf();
    js_shadow_slot_set(0, ptr_bits(leaf));
    let _ = gc_collect_minor();
    let _ = gc_collect_minor();
    assert_eq!(cell_generation(leaf), Some(crate::pheap::Gen::Old));
    unsafe { assert_born_tenured(leaf, "promotion") };
}
