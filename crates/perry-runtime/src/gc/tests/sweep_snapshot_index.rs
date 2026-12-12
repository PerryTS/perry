//! FEVACMAC3, R-SNAPSHOT-INDEX: after a sweep's walk, the hole rebuild and the
//! block cleanup name a block by the index the sweep's snapshot gave it.
//!
//! `block_has_live` and the block snapshots are indexed by the arena bases of
//! the moment the snapshot was taken (general, survivors, longlived, old). The
//! arenas before the old one only grow, and a budgeted sweep spans mutator
//! windows that grow them. Read again after the walk, the old base names
//! another block: on main, `minor_in_full_uaf.ts` with
//! `PERRY_GC_FORCE_EVACUATE=1` grew it by one, so all 530 old blocks were
//! judged by their neighbour's verdict. The rebuild listed the invalidated
//! cell of a dead 4 MiB extent as a hole (the FEVACMAC1 crash), and the
//! cleanup, whose snapshot check no longer matched, kept every dead old
//! block for the cycle.

use super::super::*;
use super::support::*;
use crate::gc::oldgen::dead_blocks::sabotage;

/// Three megabytes: a dedicated large extent on every target, so the dead
/// cell is the only object of its old block.
const LARGE_PAYLOAD: usize = 3 * 1024 * 1024;

/// A dead old cell in its own block, a sweep that takes its snapshot, a young
/// arena that grows by a block before the walk ends. Returns whether the dead
/// cell's block is still an old block after the sweep, and the growth.
fn dead_block_kept_across_a_grown_arena(sabotaged: bool) -> (bool, usize) {
    std::thread::spawn(move || {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        clear_marks();
        clear_mark_seeds();
        let _sabotage = sabotaged.then(|| sabotage::Guard::arm(sabotage::CURRENT_INDEX_BASES));

        let dead = crate::arena::arena_alloc_gc_old(LARGE_PAYLOAD, 8, GC_TYPE_STRING) as usize;
        assert!(
            crate::arena::is_large_storage(dead),
            "premise: the dead cell owns a dedicated extent"
        );
        assert!(crate::arena::old_arena_block_for_test(dead).is_some());

        // A full's sweep (it reclaims dead old blocks), as a budgeted cycle
        // opens it: the snapshot is taken here.
        let mut sweep = IncrementalSweepState::new(false, true, None, false, false);
        {
            let _heap_change = crate::gc::heap_generation::HeapChange::begin(
                crate::gc::heap_generation::HeapChangeKind::Sweep,
            );
            assert!(!sweep.step(1), "premise: the walk is still open");
        }

        // A mutator window: young-large births until the general arena has
        // pushed a block (a young-large extent takes a tombstone slot first).
        let before = crate::arena::arena_index_bases();
        let mut held = Vec::new();
        for _ in 0..64 {
            if crate::arena::arena_index_bases().old != before.old {
                break;
            }
            let elements = (LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES / 8) + 64;
            let arr = crate::array::js_array_alloc(elements as u32);
            assert!(crate::arena::is_young_large_owner(arr as usize));
            held.push(arr as usize);
        }
        let growth = crate::arena::arena_index_bases().old - before.old;

        {
            let _heap_change = crate::gc::heap_generation::HeapChange::begin(
                crate::gc::heap_generation::HeapChangeKind::Sweep,
            );
            let mut done = false;
            for _ in 0..500_000 {
                if sweep.step(1) {
                    done = true;
                    break;
                }
            }
            assert!(done, "the sweep completes");
        }
        let kept = crate::arena::old_arena_block_for_test(dead).is_some();
        drop(held);
        clear_marks();
        (kept, growth)
    })
    .join()
    .expect("snapshot index test thread must not panic")
}

#[test]
fn a_dead_old_block_is_released_when_the_young_arena_grew_during_the_sweep() {
    let (kept, growth) = dead_block_kept_across_a_grown_arena(false);
    assert!(growth > 0, "premise: the old base moved during the sweep");
    assert!(
        !kept,
        "the cleanup must judge the dead block by its own snapshot entry"
    );
}

/// Sabotage twin: the rebuild and the cleanup read the bases current after
/// the walk (main before the fix). The dead block's index then names a
/// different snapshot entry, the cleanup's snapshot check fails, and the dead
/// block stays.
#[test]
fn sabotage_current_bases_keep_the_dead_block() {
    let (kept, growth) = dead_block_kept_across_a_grown_arena(true);
    assert!(growth > 0, "premise: the old base moved during the sweep");
    assert!(kept, "shifted bases misname the dead block, which is kept");
}
