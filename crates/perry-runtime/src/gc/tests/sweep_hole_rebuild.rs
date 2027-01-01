//! A full's hole-list rebuild (`old_free_rebuild_from_live_old_blocks`) lists
//! a hole in a live old block.
//!
//! The population fills several old blocks. One interior block keeps every
//! object rooted but carries a pre-existing hole (an invalidated header, the
//! shape a dead object leaves behind in a live block). The hole must reach the
//! free list.

use super::super::*;
use super::support::*;

fn run_isolated(test: fn()) {
    std::thread::spawn(move || {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        test();
    })
    .join()
    .expect("hole-rebuild test thread must not panic");
}

fn block_base(user: usize) -> usize {
    crate::arena::classify_heap_space_in_range(user)
        .map(|(_, base, _)| base)
        .expect("planted object must be in a registered arena block")
}

struct Planted {
    /// Every planted user pointer except the hole, rooted.
    _roots: Vec<Box<u64>>,
    hole_user: usize,
}

/// Allocate 4.5 regions of 64-byte old strings, root all of them, and turn one
/// object in the second region into a hole. Its size is unique in the old arena
/// so the free list can be asked for exactly that hole.
unsafe fn plant() -> Planted {
    let mut users = Vec::new();
    let mut bytes = 0usize;
    let mut hole_user = 0usize;
    // The page heap's region, not the block heap's: that one is smaller on some targets.
    const REGION: usize = crate::pheap::REGION_BYTES;
    while bytes < 4 * REGION + REGION / 2 {
        let payload = if hole_user == 0 && bytes > REGION + 4096 {
            200
        } else {
            56
        };
        let user = crate::arena::arena_alloc_gc_old(payload, 8, GC_TYPE_STRING) as usize;
        let size = old_test_header_and_size(user).1;
        if payload == 200 {
            hole_user = user;
        } else {
            users.push(user);
        }
        bytes += size;
    }
    let (hole_header, hole_size) = old_test_header_and_size(hole_user);
    assert_ne!(
        block_base(hole_user),
        block_base(users[0]),
        "premise: interior region"
    );
    super::super::invalidate_dead_old_arena_header(hole_header, hole_size);
    let roots = users
        .iter()
        .map(|&user| {
            let mut slot = Box::new(string_bits(user));
            js_gc_register_global_root(&mut *slot as *mut u64 as i64);
            slot
        })
        .collect();
    Planted {
        _roots: roots,
        hole_user,
    }
}

fn synchronous_full() {
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
        GcTriggerKind::OldGenBytes,
    ));
}

/// An old birth into a listed hole below the marking start is live for the
/// cycle only through its mark bit; skipping that one set loses it.
fn hole_birth_during_marking_survives(sabotage: bool) -> bool {
    let planted = unsafe { plant() };
    synchronous_full();
    let mut state = GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    state.set_progress_kind(GcProgressKind::NormalIncremental);
    state.step(GcWorkBudget::bounded(1));
    assert_eq!(state.phase(), GcCyclePhase::MarkPropagation);
    if sabotage {
        crate::arena::mark_sabotage::arm(1);
    }
    let user = crate::arena::arena_alloc_gc_old(200, 8, GC_TYPE_STRING) as usize;
    crate::arena::mark_sabotage::arm(0);
    assert_eq!(
        user, planted.hole_user,
        "premise: the birth reuses the hole"
    );
    for _ in 0..1_000_000 {
        if state.phase() == GcCyclePhase::Complete {
            break;
        }
        state.step(GcWorkBudget::bounded(64));
    }
    assert_eq!(state.phase(), GcCyclePhase::Complete);
    heap_objects().contains(&user)
}

#[test]
fn a_hole_birth_during_marking_is_born_marked() {
    run_isolated(|| assert!(hole_birth_during_marking_survives(false)));
}
