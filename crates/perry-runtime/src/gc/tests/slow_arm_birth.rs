//! A birth through the inline allocator's slow arm while a cycle marks.
//!
//! Compiled code bumps its own copy of the nursery cursor and writes the
//! object's header itself, so it never tells the collector about a birth. A
//! cycle makes that sound with the block's TAMS (top at mark start): a bump
//! above it is live for the cycle with no bit, and the snapshot never traces
//! it. The TAMS of a block is recorded the first time the cycle enters it.
//!
//! The slow arm (`js_inline_arena_slow_alloc`) is the one entry that places a
//! cell without bumping the inline cursor: the runtime allocates, and the
//! compiled code writes the header (no birth colour) afterwards. When that
//! allocation moved into a block the cycle had not entered, the TAMS was
//! recorded after the allocation, so the cell sat below it with no bit: a
//! birth the mark neither traced nor counted live, which a black parent could
//! then keep alone until the sweep freed it.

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

fn block_of(address: usize) -> usize {
    crate::arena::arena_block_snapshots()
        .iter()
        .find(|b| b.data != 0 && address >= b.data && address < b.data + b.size)
        .expect("the address lies in an arena block")
        .data
}

#[test]
fn a_slow_arm_birth_into_a_block_the_cycle_had_not_entered_is_live_for_it() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    // The cell below cannot fit in the current block, so the runtime has to
    // move allocation to another one.
    prime_current_block_near_full();
    let entered = unsafe { (*crate::arena::js_inline_arena_state()).data } as usize;

    // The cycle opens: birth colour on, TAMS recorded in the block the
    // program is bumping.
    let state = GcCycleState::new_full(trace_snapshot());
    assert_ne!(gc_birth_extra_flags(), 0, "premise: the cycle marks");

    let header = unsafe { slow_arm_birth(512) };
    assert_ne!(
        block_of(header as usize),
        block_of(entered),
        "SUBJECT-LIVE CHECK: the birth must land in a block the cycle had not entered"
    );
    assert!(
        unsafe { crate::gc::mark_state::is_marked(header) },
        "a birth during the cycle must be live for it, but the slow arm left it \
         below its block's TAMS with no mark bit"
    );

    // Nothing was traced; drop the cycle (disarms the barrier, clears TAMS).
    drop(state);
}
