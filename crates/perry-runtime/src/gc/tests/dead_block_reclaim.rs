//! A synchronous full reclaims a wholly dead block without visiting its
//! objects (`ArenaSweepObjectsState::skip_dead_blocks`): the block's mark
//! bitmap is clear and its block word says no object of it owes per-object
//! sweep work. A dead block holding an object that does owe it (a type with a
//! finalize hook, set at birth; a pin) is still visited object by object.

use super::super::*;
use super::support::*;
use crate::gc::oldgen::dead_blocks::{self, sabotage};

/// About four old blocks of 64-byte cells.
const OBJECTS: usize = 4 * 2 * 1024 * 1024 / 64;

#[derive(Clone, Copy, PartialEq)]
enum Owing {
    Nothing,
    /// One object in the middle is a lazy JSON array: a type with a finalize
    /// hook (its tape release), recorded in its block at birth.
    FinalizeHook,
    /// One object in the middle is pinned.
    Pin,
}

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

fn block_of(addr: usize) -> usize {
    crate::arena::MarkBits::of(addr).base()
}

struct Outcome {
    /// Blocks holding only planted (unreachable) objects.
    interior: Vec<usize>,
    /// The block of the owing object, if one was planted.
    owing: Option<usize>,
    reclaimed: Vec<usize>,
    reclaimed_count: u64,
}

unsafe fn plant_and_collect(owing: Owing) -> Outcome {
    let mut blocks = Vec::new();
    let mut owing_block = None;
    for i in 0..OBJECTS {
        let special = owing != Owing::Nothing && i == OBJECTS / 2;
        let obj_type = if special && owing == Owing::FinalizeHook {
            GC_TYPE_LAZY_ARRAY
        } else {
            GC_TYPE_STRING
        };
        let user = crate::arena::arena_alloc_gc_old(56, 8, obj_type) as usize;
        let header = user - GC_HEADER_SIZE;
        if special && owing == Owing::Pin {
            crate::gc::pin_object(header as *mut GcHeader);
        }
        let block = block_of(header);
        if blocks.last() != Some(&block) {
            blocks.push(block);
        }
        if special {
            owing_block = Some(block);
        }
    }
    assert!(
        blocks.len() >= 4,
        "premise: the plant spans blocks: {}",
        blocks.len()
    );
    // The first and last block may also hold objects allocated before.
    let interior = blocks[1..blocks.len() - 1].to_vec();
    if let Some(block) = owing_block {
        assert!(
            interior.contains(&block),
            "premise: the owing object is interior"
        );
    }
    let before = dead_blocks::dead_blocks_reclaimed();
    let _ = GcCycleState::new_full(trace_snapshot()).run_to_completion();
    Outcome {
        interior,
        owing: owing_block,
        reclaimed: dead_blocks::last_reclaimed_block_bases()
            .into_iter()
            .map(block_of)
            .collect(),
        reclaimed_count: dead_blocks::dead_blocks_reclaimed() - before,
    }
}

fn on_fresh_thread(owing: Owing, sabotaged: bool) -> Outcome {
    std::thread::spawn(move || {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        let _sabotage = sabotaged.then(|| sabotage::Guard::arm(sabotage::FORGET_PER_OBJECT_SWEEP));
        unsafe { plant_and_collect(owing) }
    })
    .join()
    .expect("dead-block test thread must not panic")
}

#[test]
fn a_wholly_dead_block_is_reclaimed_without_visiting_its_objects() {
    let outcome = on_fresh_thread(Owing::Nothing, false);
    assert!(outcome.reclaimed_count >= outcome.interior.len() as u64);
    for block in &outcome.interior {
        assert!(
            outcome.reclaimed.contains(block),
            "dead block {block:#x} was walked object by object"
        );
    }
}

#[test]
fn a_dead_block_with_an_object_owing_sweep_work_is_still_visited() {
    for owing in [Owing::FinalizeHook, Owing::Pin] {
        let outcome = on_fresh_thread(owing, false);
        let owing_block = outcome.owing.expect("planted");
        assert!(
            !outcome.reclaimed.contains(&owing_block),
            "the block of a finalize-hook or pinned object was reclaimed unvisited"
        );
        for block in outcome.interior.iter().filter(|&&b| b != owing_block) {
            assert!(
                outcome.reclaimed.contains(block),
                "premise: neighbour {block:#x} reclaimed"
            );
        }
    }
}

#[test]
fn sabotaged_block_fact_reclaims_the_owing_block_unvisited() {
    let outcome = on_fresh_thread(Owing::FinalizeHook, true);
    let owing_block = outcome.owing.expect("planted");
    assert!(
        outcome.reclaimed.contains(&owing_block),
        "ignoring the block fact must reclaim the finalize-hook block whole"
    );
}
