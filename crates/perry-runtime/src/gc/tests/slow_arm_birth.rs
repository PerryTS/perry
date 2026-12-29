//! A birth through the inline allocator's slow arm while a cycle marks.
//!
//! Compiled code writes the header of the cell the slow arm
//! (`js_inline_arena_slow_alloc`) hands it, and never tells the collector
//! about the birth. The page heap makes it sound by the birth rule: while a
//! cycle runs every run is one cell, so each birth passes the slow arm, which
//! sets the cell's mark.

use super::super::*;
use super::support::*;

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

/// One birth the way compiled code takes the slow arm: the runtime places the
/// cell, then the caller writes the idle header image.
unsafe fn slow_arm_birth(total: usize) -> *mut GcHeader {
    let state = crate::arena::js_inline_arena_state();
    let raw = crate::arena::js_inline_arena_slow_alloc(state, total, 8);
    assert!(!raw.is_null());
    let header = raw as *mut GcHeader;
    (*header).obj_type = GC_TYPE_STRING;
    (*header).gc_flags = GC_FLAG_ARENA;
    (*header)._reserved = 0;
    (*header).size = gc_header_size_word(total);
    header
}

#[test]
fn a_slow_arm_birth_during_a_cycle_is_live_for_it() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    // The cycle opens. No program holds one open between two steps
    // (`gc_budgeted_start_blocked`); a birth inside a collection comes from a
    // hook of its own.
    let state = GcCycleState::new_full(trace_snapshot());
    assert_ne!(gc_birth_extra_flags(), 0, "premise: the cycle marks");

    let header = unsafe { slow_arm_birth(512) };
    assert!(
        unsafe { crate::gc::mark_state::is_marked(header) },
        "a birth during the cycle must be live for it, but the slow arm left it \
         with no mark bit"
    );

    // A page-heap collection cannot be dropped half way: its page pass has to
    // run, and it judges the birth by that mark. Nothing roots the cell.
    let _ = state.run_to_completion();
    assert_eq!(
        cell_generation(header as usize + GC_HEADER_SIZE),
        Some(crate::pheap::Gen::Old),
        "the page pass of the cycle must keep the birth"
    );
}
