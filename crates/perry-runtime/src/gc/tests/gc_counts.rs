//! GCCOUNT1: the per-collection counts `PERRY_GC_LOG` prints. A heap of known
//! objects gives known counts, and each count has a twin that changes the heap
//! and sees the count move.

use super::super::telemetry::{CollectionCounts, GcLogTestGuard, test_last_counts};
use super::super::*;
use super::support::*;

/// `n` rooted leaves, `rounds` young collections: the last line's counts and
/// the leaves' cell bytes.
fn minor_counts(n: u32, rounds: u32) -> (CollectionCounts, u64) {
    let _guard = CopyingNurseryTestGuard::new(n);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _conservative = ConservativeScanDisabledGuard::new();
    full_collection_precise();
    let _log = GcLogTestGuard::force_on();
    let mut bytes = 0u64;
    for i in 0..n {
        let leaf = young_leaf();
        bytes += crate::pheap::cell_of(leaf - GC_HEADER_SIZE).unwrap().bytes as u64;
        js_shadow_slot_set(i, ptr_bits(leaf));
    }
    for _ in 0..rounds {
        let _ = collect_minor_trace(GcTriggerKind::Direct);
    }
    (
        test_last_counts().expect("the minor logged a line").0,
        bytes,
    )
}

/// Red control: drop the `promoted_*` assignments in `GcCycleState`'s sweep end.
#[test]
fn a_young_collection_counts_what_it_made_old() {
    let promoted = |n, rounds| {
        let (counts, bytes) = minor_counts(n, rounds);
        (counts.promoted_objects, counts.promoted_bytes, bytes)
    };
    let (first, ..) = promoted(5, 1);
    let (a, a_bytes, a_leaves) = promoted(5, 2);
    let (b, b_bytes, b_leaves) = promoted(9, 2);
    assert!(first < a, "one survival promotes nothing: {first} {a}");
    assert_eq!(b - a, 4);
    assert_eq!(b_bytes - a_bytes, b_leaves - a_leaves);
}

fn full_counts(live: u32, dead: u32) -> (CollectionCounts, u64) {
    let _guard = CopyingNurseryTestGuard::new(live.max(1));
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _conservative = ConservativeScanDisabledGuard::new();
    let _log = GcLogTestGuard::force_on();
    let full = || {
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        });
    };
    // Settle: what earlier fixtures left behind dies here.
    full();
    let mut size = 0u64;
    // A full counts the dead cells it finalizes, so the dead ones are Maps.
    for _ in 0..dead {
        let _ = crate::map::js_map_alloc(4);
    }
    for i in 0..live {
        let (obj, _) = unsafe { alloc_old_test_object(2) };
        size = old_test_header_and_size(obj as usize).1 as u64;
        js_shadow_slot_set(i, ptr_bits(obj as usize));
    }
    full();
    (test_last_counts().expect("the full logged a line").0, size)
}

#[test]
fn full_counts_marked_objects_and_bytes() {
    let (a, size) = full_counts(4, 0);
    let (b, _) = full_counts(7, 0);
    assert_eq!(b.marked_objects - a.marked_objects, 3, "{a:?} {b:?}");
    assert_eq!(b.marked_bytes - a.marked_bytes, 3 * size, "{a:?} {b:?}");
}

#[test]
fn full_counts_dead_objects() {
    let (a, _) = full_counts(4, 0);
    let (b, _) = full_counts(4, 6);
    assert_eq!(b.dead_objects - a.dead_objects, 6, "{a:?} {b:?}");
    // The dead ones are not marked.
    assert_eq!(b.marked_objects, a.marked_objects, "{a:?} {b:?}");
}
