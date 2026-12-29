//! The heap's numbers read the page heap: `used` is the walk of its cells,
//! the allocation debt is what it handed out, and a large-buffer burst is owed.
//!
//! Red controls: drop `h.young_bytes.saturating_sub(bytes)` in
//! `pheap::alloc_old`, or the survivors in `pheap::occupied_bytes` (the walk
//! differs); let `arena::allocation_totals` answer `(0, 0)` (no burst is owed);
//! let `PagedFullStats::large_live_bytes` be 0 (the live share of the debt is lost).

use super::super::allocation_pacing::{self, BurstBoundaryGuard};
use super::super::*;
use super::support::*;

/// What a walk of the heap finds: a large cell's run header is part of its pages.
fn walked_bytes() -> usize {
    let mut bytes = 0;
    crate::pheap::for_each_cell(&mut |c| bytes += c.bytes + if c.large { 16 } else { 0 });
    bytes
}

fn assert_used_is_the_walk(at: &str) {
    let (mut used, mut total) = (0u64, 0u64);
    crate::arena::js_arena_stats(&mut used, &mut total);
    assert_eq!(used as usize, walked_bytes(), "{at}: heapUsed");
    assert!(total >= used, "{at}: heapTotal {total} < heapUsed {used}");
}

#[test]
fn heap_used_is_the_walk_of_the_page_heap_at_every_age() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(0, ptr_bits(young_leaf()));
    for _ in 0..500 {
        let _ = young_leaf();
    }
    assert_used_is_the_walk("after young births");
    let _ = crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_STRING);
    let large = crate::arena::arena_alloc_gc_old(40_000, 8, GC_TYPE_STRING);
    js_shadow_slot_set(1, ptr_bits(large as usize));
    assert_used_is_the_walk("after old births");
    let _ = gc_collect_minor();
    assert_eq!(
        cell_generation((js_shadow_slot_get(0) & POINTER_MASK) as usize),
        Some(crate::pheap::Gen::Survivor),
        "premise: a survivor, in neither the old nor the young bytes"
    );
    assert_used_is_the_walk("with a survivor");
    let _ = gc_collect_minor();
    assert_used_is_the_walk("after its promotion");
    js_shadow_slot_set(1, 0);
    let before = crate::arena::arena_live_allocated_bytes();
    full_collection_precise();
    assert_used_is_the_walk("after a full");
    assert!(
        crate::arena::arena_live_allocated_bytes() + 40_000 <= before,
        "the full gave the dead large cell back"
    );
}

#[test]
fn every_birth_is_allocation_debt_once_and_only_large_objects_are_large() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let bytes_of = |user: *mut u8| {
        let c = crate::pheap::cell_of(user as usize - GC_HEADER_SIZE).expect("a page-heap cell");
        c.bytes + if c.large { 16 } else { 0 }
    };
    // (payload, old birth, counted as large)
    for (payload, old, large) in [
        (32, false, false),
        (32, true, false),
        (3_000, false, false),
        (40_000, false, true),
        (40_000, true, true),
    ] {
        let before = crate::arena::allocation_totals();
        let cell = if old {
            crate::arena::arena_alloc_gc_old(payload, 8, GC_TYPE_STRING)
        } else {
            crate::arena::arena_alloc_gc(payload, 8, GC_TYPE_STRING)
        };
        let after = crate::arena::allocation_totals();
        let bytes = bytes_of(cell);
        assert_eq!(after.0 - before.0, bytes, "payload {payload} old {old}");
        assert_eq!(after.1 - before.1, if large { bytes } else { 0 });
    }
    let before = crate::arena::allocation_totals();
    full_collection_precise();
    assert!(
        crate::arena::allocation_totals() >= before,
        "a full takes no birth back"
    );
}

/// Which fulls give every empty region back: one that somebody asked for and
/// the idle one. A full the allocation asked for keeps what the next window
/// takes. Red control: `release_empty(None)` for every full.
#[test]
fn a_full_nobody_waits_for_keeps_the_regions_of_the_next_window() {
    std::thread::spawn(|| {
        let _guard = CopyingNurseryTestGuard::new(0);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let left_after = |kind| {
            for _ in 0..100_000 {
                let _ = young_leaf();
            }
            let before = crate::pheap::committed_bytes();
            let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(kind));
            (crate::pheap::committed_bytes(), before)
        };
        let (left, before) = left_after(GcTriggerKind::OldGenBytes);
        assert!(before >= 2 * crate::pheap::REGION_BYTES);
        assert_eq!(left, before, "the window that ended took them all");
        for kind in [GcTriggerKind::IdleReclaim, GcTriggerKind::Manual] {
            let (left, before) = left_after(kind);
            assert!(left < before, "{left} of {before} bytes stay mapped");
        }
    })
    .join()
    .unwrap();
}

const BUFFER: usize = 8 * 1024 * 1024;

fn buffer() -> usize {
    crate::arena::arena_alloc_gc_old(BUFFER, 8, GC_TYPE_STRING) as usize
}

/// A thread of its own: the debt of another test is not part of the account.
fn on_fresh_account(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(8);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        full_collection_precise();
        f();
    })
    .join()
    .unwrap();
}

/// Was `large_buffer_burst_reclaims_at_a_precise_boundary_and_keeps_roots`.
#[test]
fn a_dead_buffer_burst_is_owed_at_the_boundary_and_its_full_keeps_the_rooted_one() {
    on_fresh_account(|| {
        let kept = buffer();
        js_shadow_slot_set(0, ptr_bits(kept));
        let dead: Vec<usize> = (0..6).map(|_| buffer()).collect();
        {
            let _boundary = BurstBoundaryGuard::enter();
            assert!(
                allocation_pacing::burst_boundary(),
                "56 MiB of buffers owe a full"
            );
            full_collection_precise();
        }
        assert!(cell_generation(kept).is_some());
        for cell in dead {
            assert!(cell_generation(cell).is_none(), "a dead buffer was kept");
        }
        assert!(!allocation_pacing::burst_boundary(), "the burst is paid");
    });
}

#[test]
fn a_full_outside_a_boundary_keeps_only_live_large_burst_debt() {
    on_fresh_account(|| {
        js_shadow_slot_set(0, ptr_bits(buffer()));
        for _ in 0..3 {
            let _ = buffer();
        }
        assert!(allocation_pacing::test_burst_debt().0 >= 4 * BUFFER);
        full_collection_precise();
        let (burst, unpaid) = allocation_pacing::test_burst_debt();
        assert_eq!(burst, unpaid);
        assert!(
            (BUFFER..2 * BUFFER).contains(&burst),
            "one live buffer is still owed, the three dead ones are paid: {burst}"
        );
    });
}

#[test]
fn a_mid_task_full_does_not_erase_the_later_dead_buffer_opportunity() {
    on_fresh_account(|| {
        for slot in 0..6 {
            js_shadow_slot_set(slot, ptr_bits(buffer()));
        }
        // Mid-task: every buffer is live, the full can pay nothing.
        full_collection_precise();
        for slot in 0..6 {
            js_shadow_slot_set(slot, 0);
        }
        let _ = buffer();
        let _boundary = BurstBoundaryGuard::enter();
        assert!(
            allocation_pacing::burst_boundary(),
            "the buffers that died after the full are still owed: {:?}",
            allocation_pacing::test_debt_view()
        );
    });
}

/// Red control: remove `note_surviving_object_census` from
/// `pheap_cycle::feed_nursery_policy_inner`.
#[test]
fn a_young_collection_feeds_the_object_denomination_census() {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    super::super::tenuring::reset_for_test();
    let before = super::super::tenuring::mean_surviving_object_bytes();
    for slot in 0..4 {
        let cell = crate::arena::arena_alloc_gc(1_500, 8, GC_TYPE_STRING);
        js_shadow_slot_set(slot, ptr_bits(cell as usize));
    }
    let _ = gc_collect_minor();
    let after = super::super::tenuring::mean_surviving_object_bytes();
    super::super::tenuring::reset_for_test();
    assert_ne!(after, before, "the survivors' mean size was not reported");
}
