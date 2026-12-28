//! #11842: objects the program allocates while a budgeted sweep is still
//! running.
//!
//! A budgeted cycle sweeps across mutator windows. A birth in one of them
//! carries no mark, so the sweep must never be able to reach it, and nothing
//! the sweep does in a later step may lose track of it. Two ways that broke,
//! both found in a compiled package manager whose cold installs failed 10-40%
//! of the time with the incremental collector on (wrong files, lost resolved
//! packages, a crash on a 1.4 GB "string"):
//!
//! * The old-gen hole list from the previous sweep stayed usable, so a
//!   same-size allocation could land in a hole inside a block the walk had not
//!   reached yet. The walk then freed that live, unmarked object.
//! * The block cleanup's last step moves Eden's current block back to the
//!   first empty one and repoints codegen's inline allocator there, without
//!   first storing the inline allocator's offset into the block it was filling.
//!   Everything it had placed in that block since the sweep began sat past the
//!   block's stored offset, and the block's next fill overwrote it.

use super::super::*;
use super::support::*;

/// Total 48 bytes, the same for every old object here, so a reuse is an
/// exact fit.
const PAYLOAD: usize = 40;

fn old_string() -> usize {
    crate::arena::arena_alloc_gc_old(PAYLOAD, 8, GC_TYPE_STRING) as usize
}

fn mark(users: &[usize]) {
    for &user in users {
        let (header, _) = old_test_header_and_size(user);
        unsafe { crate::gc::mark_state::set_marked(header as *mut GcHeader) };
    }
}

fn begin_old() -> std::sync::MutexGuard<'static, ()> {
    let isolation = copying_nursery_isolation_lock();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();
    old_free_reset_for_test();
    crate::arena::old_pages_begin_gc_cycle();
    isolation
}

fn end_old() {
    old_free_reset_for_test();
    clear_marks();
    remembered_set_clear();
}

fn sweep_step(sweep: &mut IncrementalSweepState) -> bool {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    sweep.step(1)
}

/// Two live old objects with a dead one between them, swept once so the dead
/// object's hole is listed. Returns the two live objects.
fn live_pair_around_a_listed_hole() -> [usize; 2] {
    let live_a = old_string();
    let dead = old_string();
    let live_b = old_string();
    mark(&[live_a, live_b]);
    crate::arena::old_pages_begin_gc_cycle();
    let _ = sweep_with_age_bump_and_old_reclaim(false, true);
    let size = old_test_header_and_size(live_a).1;
    assert!(
        old_free_listed_for_test()
            .iter()
            .any(|&(user, listed)| user == dead && listed == size),
        "SUBJECT-LIVE CHECK: the dead object's hole must be listed at the size the test allocates"
    );
    [live_a, live_b]
}

/// Place one object the way codegen's inline allocator does: by bumping the
/// inline state's own copy of the current block's offset, leaving the arena
/// block untouched. Returns `(start, end)`, or `None` when the block is full.
unsafe fn inline_birth() -> Option<(usize, usize)> {
    let state = crate::arena::js_inline_arena_state();
    let total = (GC_HEADER_SIZE + PAYLOAD + 7) & !7;
    let at = ((*state).offset + 7) & !7;
    if (*state).data.is_null() || at + total > (*state).size {
        return None;
    }
    let header = (*state).data.add(at) as *mut GcHeader;
    (*header).obj_type = GC_TYPE_STRING;
    (*header).gc_flags = GC_FLAG_ARENA;
    (*header)._reserved = 0;
    (*header).size = gc_header_size_word(total);
    (*state).offset = at + total;
    Some((header as usize, header as usize + total))
}

#[cfg(perry_gc_instruments)]
#[test]
fn the_sweep_quarantine_poisons_a_swept_old_object_and_never_lists_its_hole() {
    let _isolation = begin_old();
    let _mode =
        crate::arena::OldSweepProtectionGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    let (retired_before, _) = crate::arena::old_sweep_quarantine_stats();

    let live_a = old_string();
    let dead = old_string();
    let live_b = old_string();
    mark(&[live_a, live_b]);
    crate::arena::old_pages_begin_gc_cycle();
    let _ = sweep_with_age_bump_and_old_reclaim(false, true);

    let (retired_after, _) = crate::arena::old_sweep_quarantine_stats();
    assert!(
        retired_after > retired_before,
        "the instrument must have retired the swept object"
    );
    assert!(
        old_free_listed_for_test().is_empty(),
        "under the instrument no hole is ever listed for reuse"
    );
    let first_word = unsafe { (dead as *const u64).read() };
    assert_eq!(
        first_word, 0x7FFD_0000_DEAD_0000,
        "a retired object's payload must read as the poison word"
    );
    assert_ne!(
        old_string(),
        dead,
        "a retired object's bytes were handed out again"
    );
    end_old();
}
