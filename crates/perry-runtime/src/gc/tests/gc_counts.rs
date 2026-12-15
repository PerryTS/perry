//! GCCOUNT1: the per-collection counts `PERRY_GC_LOG` prints. A heap of known
//! objects gives known counts, and each count has a twin that changes the heap
//! and sees the count move.

use super::super::telemetry::{test_last_counts, CollectionCounts, GcLogTestGuard};
use super::super::*;
use super::support::*;

fn minor_counts(n: u32, survivals: u8) -> (CollectionCounts, u64, u64) {
    let _guard = CopyingNurseryTestGuard::new(n);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _tenuring = crate::gc::tenuring::set_survivals_for_test(survivals);
    let _log = GcLogTestGuard::force_on();
    for i in 0..n {
        js_shadow_slot_set(i, ptr_bits(young_leaf()));
    }
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    let (counts, young) = test_last_counts().expect("the minor logged a line");
    let mut bytes = 0u64;
    for i in 0..n {
        let after = (js_shadow_slot_get(i) & POINTER_MASK) as usize;
        bytes += old_test_header_and_size(after).1 as u64;
    }
    (counts, young, bytes)
}

#[test]
fn minor_counts_copied_objects_and_bytes() {
    let (a, young_a, bytes_a) = minor_counts(5, 4);
    assert_eq!(a.copied_objects, 5);
    assert_eq!(a.copied_bytes, bytes_a);
    assert_eq!(a.promoted_objects, 0);
    assert_eq!(a.promoted_bytes, 0);
    // The survivors are the young bytes left in use.
    assert!(young_a >= bytes_a, "young {young_a} < survivors {bytes_a}");
    // Twin: more survivors, more copies.
    let (b, young_b, bytes_b) = minor_counts(9, 4);
    assert_eq!(b.copied_objects, 9);
    assert_eq!(b.copied_bytes, bytes_b);
    assert!(bytes_b > bytes_a);
    assert!(young_b > young_a);
}

#[test]
fn minor_counts_promoted_objects_and_bytes() {
    let (a, _, bytes_a) = minor_counts(4, 1);
    assert_eq!(a.promoted_objects, 4, "{a:?}");
    assert_eq!(a.promoted_bytes, bytes_a);
    assert_eq!(a.copied_objects, 0, "{a:?}");
    // Twin: a heap that must age first promotes nothing in this minor.
    let (b, _, _) = minor_counts(4, 4);
    assert_eq!(b.promoted_objects, 0);
    assert_eq!(b.copied_objects, 4);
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
    for _ in 0..dead {
        let _ = unsafe { alloc_old_test_object(2) };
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
