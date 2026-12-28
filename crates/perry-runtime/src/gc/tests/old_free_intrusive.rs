//! #11505: the old-gen hole free list is threaded through the holes
//! themselves — each listed hole's first payload word links to the next hole
//! of its size — with only per-size heads outside the heap.
//!
//! What that shape newly owes, each pinned below against a real sweep:
//!
//! * the chains stay exact across sweeps: every swept hole listed once on its
//!   own size's chain, reuse unlinks exactly the hole it hands out, and the
//!   next sweep's rebuild lists what is still dead and nothing that was
//!   reused;
//! * a block reset unlinks that block's holes from a chain it SHARES with a
//!   surviving block — the chain runs through the recycled bytes, so a missed
//!   unlink corrupts the survivors' chain, not just one entry — at every
//!   reclaim entry point;
//! * a defrag-time take unlinks the first hole off the excluded pages and
//!   keeps the ones it steps over;
//! * a hole too small to carry its link is not listed — writing the link
//!   would land on the next object's header.

use super::super::*;
use super::support::*;

/// Total 48 bytes: a direct-indexed head.
const SMALL_PAYLOAD: usize = 40;
/// Total above `OLD_FREE_SMALL_MAX`: a head in the size -> head map.
const LARGE_PAYLOAD: usize = 3000;

fn begin() -> std::sync::MutexGuard<'static, ()> {
    let isolation = copying_nursery_isolation_lock();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();
    old_free_reset_for_test();
    crate::arena::old_pages_begin_gc_cycle();
    isolation
}

fn end() {
    old_free_reset_for_test();
    clear_marks();
    remembered_set_clear();
}

fn old_string(payload: usize) -> usize {
    crate::arena::arena_alloc_gc_old(payload, 8, GC_TYPE_STRING) as usize
}

fn mark(users: &[usize]) {
    for &user in users {
        let (header, _) = old_test_header_and_size(user);
        unsafe { crate::gc::mark_state::set_marked(header as *mut GcHeader) };
    }
}

fn full_sweep() {
    crate::arena::old_pages_begin_gc_cycle();
    let _ = sweep_with_age_bump_and_old_reclaim(false, true);
}

/// Every listed hole, after checking the list against the heap: each hole is
/// listed once, still reads as dead, sits on its own size's chain, and lies
/// in an old block whose `old_free_holes` bit is set; the byte counter is the
/// listed total.
fn listed_consistent() -> std::collections::HashSet<usize> {
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0usize;
    for (user, size) in old_free_listed_for_test() {
        assert!(seen.insert(user), "hole {user:#x} is listed twice");
        let (header, header_size) = old_test_header_and_size(user);
        assert_eq!(
            unsafe { (*header).obj_type },
            0,
            "a listed hole must still read as dead to every heap walker"
        );
        assert_eq!(header_size, size, "a hole must sit on its own size's chain");
        match crate::arena::old_arena_block_for_test(user) {
            Some((_, flagged)) => assert!(
                flagged,
                "hole {user:#x}: a listed hole's block must be flagged, or its reset skips the unlink"
            ),
            None => panic!(
                "hole {user:#x} is listed but lies in no old block: its block was recycled \
                 without unlinking it"
            ),
        }
        bytes += size;
    }
    assert_eq!(
        old_free_bytes(),
        bytes,
        "the byte counter follows the chains"
    );
    seen
}

/// The old-block reclaim entry points; each reaches one of the reset sites
/// that must unlink a recycled block's holes.
#[derive(Clone, Copy, Debug)]
enum Reclaim {
    Full,
    Selected,
    StepwiseFull,
    StepwiseSelected,
}

fn reclaim_one_block(how: Reclaim, block_has_live: &[bool], dying_idx: usize) {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    let mut selected = crate::fast_hash::new_ptr_hash_set();
    selected.insert(dying_idx);
    let snapshots = crate::arena::arena_block_snapshots();
    let mut stepwise = match how {
        Reclaim::Full => {
            let _ = crate::arena::old_arena_reclaim_dead_blocks(block_has_live);
            return;
        }
        Reclaim::Selected => {
            let _ = crate::arena::old_arena_reclaim_selected_dead_blocks(block_has_live, &selected);
            return;
        }
        Reclaim::StepwiseFull => crate::arena::OldArenaReclaimDeadBlocksState::new_full(
            block_has_live,
            &snapshots,
            crate::arena::longlived_end(),
        ),
        Reclaim::StepwiseSelected => crate::arena::OldArenaReclaimDeadBlocksState::new_selected(
            block_has_live,
            &snapshots,
            &selected,
            crate::arena::longlived_end(),
        ),
    };
    while !stepwise.step(1) {}
}

fn reset_block_is_unlinked(how: Reclaim) {
    let _isolation = begin();

    // Live/dead pairs of one size across more than one old block, so the
    // size's single chain threads holes of several blocks.
    let mut live = Vec::new();
    let mut dead = Vec::new();
    while dead.len() < 8
        || crate::arena::old_arena_block_for_test(dead[0]).map(|(idx, _)| idx)
            == crate::arena::old_arena_block_for_test(*dead.last().unwrap()).map(|(idx, _)| idx)
    {
        live.push(old_string(SMALL_PAYLOAD));
        dead.push(old_string(SMALL_PAYLOAD));
    }
    live.push(old_string(SMALL_PAYLOAD));
    let total = old_test_header_and_size(dead[0]).1;
    let (dying_idx, _) = crate::arena::old_arena_block_for_test(dead[0]).unwrap();
    let block_of = |user: usize| crate::arena::old_arena_block_for_test(user).map(|(idx, _)| idx);
    let (in_dying, surviving): (Vec<usize>, Vec<usize>) = dead
        .iter()
        .partition(|&&user| block_of(user) == Some(dying_idx));
    assert!(!in_dying.is_empty() && !surviving.is_empty());

    mark(&live);
    full_sweep();
    let listed = listed_consistent();
    assert!(
        in_dying
            .iter()
            .chain(&surviving)
            .all(|user| listed.contains(user)),
        "premise: both blocks' holes are on the shared chain"
    );

    // Reclaim only the first block, as the full sweep does for a block whose
    // last live object died: its bytes are recycled wholesale.
    let mut block_has_live = vec![true; crate::arena::arena_block_count()];
    block_has_live[dying_idx] = false;
    reclaim_one_block(how, &block_has_live, dying_idx);
    assert_eq!(
        crate::arena::old_arena_block_for_test(in_dying[0]),
        None,
        "{how:?}: premise: the dying block was reclaimed"
    );

    let after = listed_consistent();
    for user in &in_dying {
        assert!(
            !after.contains(user),
            "{how:?}: hole {user:#x} in the reset block #{dying_idx} is still linked"
        );
    }
    for user in &surviving {
        assert!(
            after.contains(user),
            "{how:?}: hole {user:#x} in the surviving block must stay reachable"
        );
    }
    let mut drained = Vec::new();
    while let Some(user) = old_free_take(total, None) {
        assert!(
            !in_dying.contains(&user),
            "a recycled block's hole was handed out"
        );
        drained.push(user);
    }
    assert!(
        surviving.iter().all(|user| drained.contains(user)),
        "the chain must still reach every surviving hole past the unlinked ones"
    );

    end();
}
