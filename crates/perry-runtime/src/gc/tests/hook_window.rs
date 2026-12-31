//! `HookWindow`: nothing collects inside, and what was asked for inside runs at
//! the next allocation or safepoint instead of at the close.

use super::super::*;
use super::support::*;

fn armed() -> bool {
    GC_SAFEPOINT_PENDING.with(Cell::get)
}

#[test]
fn a_trigger_inside_the_window_arms_the_safepoint_as_it_closes() {
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = policy::force_moving_gc_pacing();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::set_safepoint_pending(false);
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    let before = gc_total_collection_count();

    let window = HookWindow::open();
    gc_check_trigger();
    assert!(!gc_safepoint_moving_minor(), "a poll in a hook must refuse");
    drop(window);

    assert_eq!(gc_total_collection_count(), before);
    assert!(armed(), "the refused trigger must not be lost");
    assert!(gc_safepoint_moving_minor());
    assert!(gc_total_collection_count() > before);
    assert!(!armed());
}

#[test]
fn a_manual_collection_waits_for_the_safepoint_after_the_outermost_window() {
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = policy::force_moving_gc_pacing();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::set_safepoint_pending(false);
    let before = gc_total_collection_count();

    let outer = HookWindow::open();
    {
        let _inner = HookWindow::open();
        js_gc_collect();
        js_gc_module_minor();
    }
    // The end of a JSON.parse in the hook must not end the window.
    gc_suppress();
    gc_unsuppress();
    js_gc_collect();
    assert!(!armed(), "the outer window is still open");
    drop(outer);
    assert_eq!(
        gc_total_collection_count(),
        before,
        "the callers of the hook are still running when the window closes"
    );

    assert!(armed());
    assert!(gc_safepoint_moving_minor());
    let after = gc_total_collection_count();
    assert!(after > before, "the owed collection must run");
    assert!(gc_safepoint_moving_minor());
    assert_eq!(gc_total_collection_count(), after, "it is owed once");
}

#[test]
fn a_throw_closes_the_window_before_it_is_raised_again() {
    let _isolation = GcTestIsolationGuard::new();
    let finished = Cell::new(0);
    let outcome = crate::exception::catch_thrown(|| {
        HookWindow::run(
            || crate::exception::throw_program_value(7.0),
            || {
                assert!(gc_root_lock_held(), "`finish` runs inside the window");
                finished.set(finished.get() + 1);
            },
        );
    });
    assert_eq!(outcome.err().map(|error| error.value()), Some(7.0));
    assert_eq!(finished.get(), 1);
    assert!(!gc_root_lock_held(), "a window left open stops collection");
}

/// Scan targets: compiled code holds no poll, so a program that reaches no
/// microtask boundary gets the collection at its next evaluated allocation.
#[test]
fn an_owed_collection_runs_at_the_next_allocation_where_the_scan_reads_every_frame() {
    let _isolation = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::set_safepoint_pending(false);
    let before = gc_total_collection_count();

    {
        let _window = HookWindow::open();
        js_gc_collect();
        policy::test_allocation_slow_path();
        assert_eq!(gc_total_collection_count(), before, "inside the window");
    }
    assert_eq!(gc_total_collection_count(), before, "at its close");
    policy::test_allocation_slow_path();
    let after = gc_total_collection_count();
    assert!(after > before, "the owed collection must run");
    assert!(!armed());
    policy::test_allocation_slow_path();
    assert_eq!(gc_total_collection_count(), after, "it is owed once");
}

/// Where the scan cannot read the runtime's frames (wasm) an allocation does
/// not run it: the next point in compiled code does.
#[test]
fn an_owed_collection_waits_for_compiled_code_where_the_scan_cannot_run() {
    let _isolation = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let _wasm = crate::gc::roots::ConservativeScanEffectiveTestGuard::set(false);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::set_safepoint_pending(false);
    let before = gc_total_collection_count();

    {
        let _window = HookWindow::open();
        js_gc_collect();
        policy::test_compiled_allocation_slow_path();
    }
    policy::test_allocation_slow_path();
    assert_eq!(gc_total_collection_count(), before);
    assert!(armed(), "still owed");
    policy::test_compiled_allocation_slow_path();
    assert!(gc_total_collection_count() > before);
    assert!(!armed());
}

/// Jobs and ticks without a loop reach no other safepoint before the queue is
/// empty.
#[test]
fn a_refused_trigger_runs_once_between_two_callbacks() {
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = policy::force_moving_gc_pacing();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::set_safepoint_pending(false);
    let before = gc_total_collection_count();
    crate::gc::arm_precise_safepoint();
    HookWindow::between_callbacks();
    assert_eq!(gc_total_collection_count(), before, "no window asked");
    assert!(armed(), "the poll that armed it still answers");

    let window = HookWindow::open();
    js_gc_collect();
    HookWindow::between_callbacks();
    assert_eq!(gc_total_collection_count(), before, "the window is open");
    drop(window);
    HookWindow::between_callbacks();
    let after = gc_total_collection_count();
    assert!(after > before, "the owed collection must run here");
    assert!(!armed());
    HookWindow::between_callbacks();
    assert_eq!(gc_total_collection_count(), after, "it is owed once");
}
