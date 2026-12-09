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
    hole_size: usize,
}

/// Allocate 4.5 blocks of 64-byte old strings, root all of them, and turn one
/// object in the second block into a hole. Its size is unique in the old arena
/// so the free list can be asked for exactly that hole.
unsafe fn plant() -> Planted {
    let mut users = Vec::new();
    let mut bytes = 0usize;
    let mut hole_user = 0usize;
    while bytes < 4 * crate::arena::BLOCK_SIZE + crate::arena::BLOCK_SIZE / 2 {
        let payload = if hole_user == 0 && bytes > crate::arena::BLOCK_SIZE + 4096 {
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
        "premise: interior block"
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
        hole_size,
    }
}

fn synchronous_full() {
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
        GcTriggerKind::OldGenBytes,
    ));
}

fn hole_listed(planted: &Planted) -> bool {
    let taken = super::super::old_free::old_free_take(planted.hole_size, None);
    if let Some(user) = taken {
        // Put it back so the sweep's accounting is left as found.
        super::super::old_free::old_free_push_for_test(user, planted.hole_size);
    }
    taken == Some(planted.hole_user)
}

#[test]
fn a_hole_in_a_live_block_reaches_the_free_list() {
    // No census proves a block hole-free any more, so the rebuild skips none.
    run_isolated(|| {
        let planted = unsafe { plant() };

        synchronous_full();

        assert!(
            hole_listed(&planted),
            "the pre-existing hole in a live block must still be on the free list"
        );
    });
}

/// Root 4.5 blocks of old strings except two ADJACENT 200-byte ones in the
/// second block, which die. Returns the roots and the two dead objects.
unsafe fn plant_adjacent_pair() -> (Vec<Box<u64>>, (usize, usize), (usize, usize)) {
    let mut users = Vec::new();
    let mut bytes = 0usize;
    let mut dead = Vec::new();
    while bytes < 4 * crate::arena::BLOCK_SIZE + crate::arena::BLOCK_SIZE / 2 {
        let payload = if dead.len() < 2 && bytes > crate::arena::BLOCK_SIZE + 4096 {
            200
        } else {
            56
        };
        let user = crate::arena::arena_alloc_gc_old(payload, 8, GC_TYPE_STRING) as usize;
        let size = old_test_header_and_size(user).1;
        if payload == 200 {
            dead.push((user, size));
        } else {
            users.push(user);
        }
        bytes += size;
    }
    let (a, b) = (dead[0], dead[1]);
    assert_eq!(a.0 + a.1, b.0, "premise: the two dead objects are adjacent");
    let roots = users
        .iter()
        .map(|&user| {
            let mut slot = Box::new(string_bits(user));
            js_gc_register_global_root(&mut *slot as *mut u64 as i64);
            slot
        })
        .collect();
    (roots, a, b)
}

#[test]
fn adjacent_dead_objects_become_one_hole_that_splits_for_a_smaller_birth() {
    run_isolated(|| {
        let (_roots, (a, a_size), (b, b_size)) = unsafe { plant_adjacent_pair() };
        synchronous_full();
        // The merged hole is listed once, under the pair's size.
        let merged = super::super::old_free::old_free_take(a_size + b_size, None);
        assert_eq!(
            merged,
            Some(a),
            "the two dead neighbours must merge into one hole"
        );
        super::super::old_free::old_free_push_for_test(a, a_size + b_size);
        // A birth of the first object's size takes the head and leaves the
        // rest listed as a hole of the second's size, at its address.
        assert_eq!(super::super::old_free::old_free_take(a_size, None), Some(a));
        assert_eq!(super::super::old_free::old_free_take(b_size, None), Some(b));
    });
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

#[test]
fn sabotaged_hole_birth_mark_loses_the_object() {
    run_isolated(|| assert!(!hole_birth_during_marking_survives(true)));
}
