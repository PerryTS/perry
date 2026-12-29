//! The heap generation advances across every kind of event that frees or moves
//! heap memory (#10164's cross-call search position depends on it).
//!
//! Each test drives one kind through its production entry point and asserts two
//! things: the generation advanced, and a scope of that kind opened. The second
//! is what makes the test fail when that kind's `HeapChange::begin` is removed,
//! even where an enclosing scope would still advance the generation.

use super::super::heap_generation::{HeapChangeKind, heap_changes_of_kind, heap_generation};
use super::super::*;
use super::support::*;

fn assert_advanced(kind: HeapChangeKind, generation_before: u64, kind_before: u64) {
    assert!(
        heap_generation() > generation_before,
        "{kind:?} must advance the heap generation"
    );
    assert!(
        heap_changes_of_kind(kind) > kind_before,
        "{kind:?} must open its own HeapChange scope"
    );
}

fn full_collection(kind: GcTriggerKind) {
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind,
        steps_before: Some(GcStepSnapshot::current()),
    });
}

#[test]
fn a_full_sweep_advances_the_heap_generation() {
    let _isolation = copying_nursery_isolation_lock();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let _dead = crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_STRING);
    let (generation, kind) = (
        heap_generation(),
        heap_changes_of_kind(HeapChangeKind::Sweep),
    );

    full_collection(GcTriggerKind::Direct);

    assert_advanced(HeapChangeKind::Sweep, generation, kind);
}

#[test]
fn an_emergency_reclaim_advances_the_heap_generation() {
    let _isolation = copying_nursery_isolation_lock();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let _dead = crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_STRING);
    let (generation, kind) = (
        heap_generation(),
        heap_changes_of_kind(HeapChangeKind::Sweep),
    );

    // The emergency full is the ordinary full cycle under another trigger; it
    // frees through the same Sweep scope.
    full_collection(GcTriggerKind::Emergency);

    assert_advanced(HeapChangeKind::Sweep, generation, kind);
}

#[test]
fn freeing_a_malloc_object_advances_the_heap_generation() {
    let _isolation = copying_nursery_isolation_lock();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let dead = gc_malloc(256, GC_TYPE_STRING);
    let header = unsafe { header_from_user_ptr(dead as *const u8) };
    assert!(gc_malloc_header_is_tracked(header));
    let (generation, kind) = (
        heap_generation(),
        heap_changes_of_kind(HeapChangeKind::Sweep),
    );

    full_collection(GcTriggerKind::Direct);

    assert!(
        !gc_malloc_header_is_tracked(header),
        "the unreachable malloc object must have been freed"
    );
    assert_advanced(HeapChangeKind::Sweep, generation, kind);
}

struct ResetGcTestState;

impl Drop for ResetGcTestState {
    fn drop(&mut self) {
        reset_shadow_stack();
        reset_global_roots();
        reset_remembered_set();
        clear_marks();
        clear_mark_seeds();
        CONS_PINNED.with(|s| s.borrow_mut().clear());
    }
}

macro_rules! evacuation_setup {
    () => {
        let _reset = ResetGcTestState;
        let _scan = ConservativeScanDisabledGuard::new();
        let _isolation = copying_nursery_isolation_lock();
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _force = ForcedEvacuationTestGuard::on();
        let _barrier_guard = GeneratedWriteBarrierTestGuard::active();
        reset_shadow_stack();
        reset_global_roots();
        reset_remembered_set();
        clear_marks();
        clear_mark_seeds();
        CONS_PINNED.with(|s| s.borrow_mut().clear());
    };
}

/// Restores the pinned scan mode a test lifted to engage a valve's guard.
struct RestoreScanOverride(Option<roots::ConservativeStackScanMode>);

impl Drop for RestoreScanOverride {
    fn drop(&mut self) {
        roots::set_conservative_stack_scan_override(self.0);
    }
}

#[test]
fn a_moving_realloc_advances_the_heap_generation() {
    let _isolation = copying_nursery_isolation_lock();
    let mut ptr = gc_malloc(64, GC_TYPE_STRING);
    let original = unsafe { header_from_user_ptr(ptr as *const u8) };
    let (generation, kind) = (
        heap_generation(),
        heap_changes_of_kind(HeapChangeKind::Realloc),
    );

    for payload in [1024 * 1024, 4 * 1024 * 1024, 16 * 1024 * 1024] {
        ptr = gc_realloc(ptr, payload);
        if unsafe { header_from_user_ptr(ptr as *const u8) } != original {
            break;
        }
    }

    assert_ne!(
        unsafe { header_from_user_ptr(ptr as *const u8) },
        original,
        "the realloc must have moved the object"
    );
    assert_advanced(HeapChangeKind::Realloc, generation, kind);
}

#[test]
// `debug_assert_heap_change_open` is `#[cfg(debug_assertions)]`, so under a
// release profile it cannot panic and this twin cannot pass. CI's cargo-test
// builds debug and never sees it; `cargo test --release -p perry-runtime` did.
// Do NOT "fix" the test instead: it is correct, the profile changed what the
// code means. `[profile.gcaudit]` is the only profile giving release codegen
// with assertions live, and is where this should be exercised under release.
#[cfg_attr(not(debug_assertions), ignore = "asserts a debug_assert! fires")]
fn a_free_or_move_outside_every_scope_is_caught_in_debug_builds() {
    let caught = crate::test_support::child_unwind(|| {
        crate::gc::heap_generation::debug_assert_heap_change_open();
    });
    assert!(
        caught.is_err(),
        "the funnel assertion must fire with no scope open"
    );
    let _scope = crate::gc::heap_generation::HeapChange::begin(HeapChangeKind::Sweep);
    crate::gc::heap_generation::debug_assert_heap_change_open();
}
