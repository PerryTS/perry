use super::super::*;
use super::support::*;

fn reset_old_reclaim_pressure() {
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
}

fn synchronous_only_test_root_scanner(_visitor: &mut RuntimeRootVisitor<'_>) {}

#[test]
fn no_pressure_budgeted_step_reports_idle_without_starting_cycle() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();

    let before = gc_collection_count();
    let mut result = JsGcStepResult::default();

    assert_eq!(js_gc_step_status(&mut result), JS_GC_STEP_STATUS_IDLE);
    assert_eq!(result.active, 0);
    assert_eq!(result.completed, 0);

    assert_eq!(
        js_gc_step_work_units(0, &mut result),
        JS_GC_STEP_STATUS_IDLE
    );
    assert_eq!(js_gc_step_us(0, &mut result), JS_GC_STEP_STATUS_IDLE);
    assert_eq!(
        js_gc_step_work_units(1, &mut result),
        JS_GC_STEP_STATUS_IDLE
    );
    assert_eq!(gc_collection_count(), before);
}

/// Allocate one unreachable old-arena object and return only its size. Kept
/// `#[inline(never)]` so the raw `dead_old` pointer lives and dies entirely
/// within this frame — it never lands on the caller's stack where a conservative
/// scan could pin it. (The GC test guard already pins `Auto` scan mode, which
/// skips the native-stack scan, but isolating the pointer makes the reclaim
/// assertion robust regardless of scan mode.)
#[inline(never)]
fn allocate_unreachable_old_for_reclaim() -> u64 {
    let dead_old = crate::arena::arena_alloc_gc_old(32, 8, GC_TYPE_STRING);
    unsafe { (*header_from_user_ptr(dead_old as *const u8)).size as u64 }
}

/// #5476: a compute-only workload that churns large temporaries never runs a
/// host GC step, so the old-gen reclaim cycle must complete without one. The
/// allocator hook (`gc_check_trigger`) defers it to the next precise safepoint
/// (#11873) and the loop's back-edge poll (`js_gc_loop_safepoint`) drives the
/// full reclaim to completion and returns the dead old block, rather than
/// leaving it stalled mid-flight as bounded mutator-assist stepping does.
#[test]
fn check_trigger_drives_old_reclaim_to_completion_without_host_stepping() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();

    let live = young_leaf();
    js_shadow_slot_set(0, ptr_bits(live));
    let dead_old_size = allocate_unreachable_old_for_reclaim();
    let freed_before = GC_STATS.with(|stats| stats.borrow().total_freed_bytes);
    let collections_before = gc_collection_count();

    // Old-gen reclaim pressure is due, but the host never steps GC.
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    gc_check_trigger();
    js_gc_loop_safepoint();

    assert!(
        !gc_budgeted_cycle_active(),
        "old-reclaim cycle must not be left stalled mid-flight"
    );
    let mut status = JsGcStepResult::default();
    assert_eq!(js_gc_step_status(&mut status), JS_GC_STEP_STATUS_IDLE);
    assert!(
        gc_collection_count() > collections_before,
        "a full collection must have completed"
    );
    let freed_after = GC_STATS.with(|stats| stats.borrow().total_freed_bytes);
    assert!(
        freed_after.saturating_sub(freed_before) >= dead_old_size,
        "gc_check_trigger must reclaim unreachable old-arena bytes under reclaim pressure"
    );
    assert_eq!(
        js_shadow_slot_get(0) & POINTER_MASK,
        live as u64,
        "live root must survive the reclaim"
    );
}
