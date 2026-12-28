use super::*;

#[test]
fn test_copying_minor_promotes_survivor_on_fourth_survival() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _tenuring =
        crate::gc::tenuring::set_survivals_for_test(crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX);
    let child = young_leaf();
    js_shadow_slot_set(0, ptr_bits(child));

    let _ = gc_collect_minor();
    let survivor = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(crate::arena::pointer_in_nursery(survivor));

    let _ = gc_collect_minor();
    let survivor_second = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(survivor_second, survivor);
    assert!(crate::arena::pointer_in_nursery(survivor_second));

    let _ = gc_collect_minor();
    let survivor_third = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(survivor_third, survivor_second);
    assert!(crate::arena::pointer_in_nursery(survivor_third));

    let _ = gc_collect_minor();
    let promoted = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(promoted, survivor_third);
    assert!(crate::arena::pointer_in_old_gen(promoted));
}

#[test]
fn test_copying_minor_sticky_old_to_survivor_edge_promotes_on_fourth_cycle() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _tenuring =
        crate::gc::tenuring::set_survivals_for_test(crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX);
    let child = young_leaf();
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(child);
    }
    js_write_barrier_slot(ptr_bits(old_arr as usize), elements as u64, ptr_bits(child));

    let _ = gc_collect_minor();
    let survivor = unsafe { (*elements & POINTER_MASK) as usize };
    assert!(crate::arena::pointer_in_nursery(survivor));
    assert!(remembered_set_size() > 0);

    let _ = gc_collect_minor();
    let survivor_second = unsafe { (*elements & POINTER_MASK) as usize };
    assert!(crate::arena::pointer_in_nursery(survivor_second));
    assert!(remembered_set_size() > 0);

    let _ = gc_collect_minor();
    let survivor_third = unsafe { (*elements & POINTER_MASK) as usize };
    assert!(crate::arena::pointer_in_nursery(survivor_third));
    assert!(remembered_set_size() > 0);

    let _ = gc_collect_minor();
    let promoted = unsafe { (*elements & POINTER_MASK) as usize };
    assert!(crate::arena::pointer_in_old_gen(promoted));
}

#[test]
fn test_copying_minor_resets_eden_wholesale() {
    let _guard = CopyingNurseryTestGuard::new(1);
    for _ in 0..128 {
        let _ = young_leaf();
    }
    let live = young_leaf();
    js_shadow_slot_set(0, ptr_bits(live));

    let _ = gc_collect_minor();
    let snapshot = crate::arena::arena_telemetry_snapshot();
    let live_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;

    assert_eq!(snapshot.arena.in_use_bytes, 0);
    assert!(crate::arena::pointer_in_nursery(live_after));
}

#[test]
fn test_copying_minor_sweeps_malloc_when_due_on_arena_trigger() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    assert!(copied_minor_malloc_sweep_due(GcTriggerKind::MallocCount));
    let live_young = young_leaf();
    js_shadow_slot_set(0, ptr_bits(live_young));
    let live_malloc = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(live_malloc);
    }
    js_shadow_slot_set(1, ptr_bits(live_malloc as usize));
    activate_malloc_registry_for_tests();

    let churn_headers = allocate_dead_malloc_churn_headers(32);
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        churn_headers.len(),
        "malloc churn should be tracked before the collection"
    );
    let tracked_before = malloc_object_count();
    trigger_guard.make_malloc_sweep_due();
    assert!(copied_minor_malloc_sweep_due(GcTriggerKind::ArenaBytes));

    let outcome = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::ArenaBytes,
        steps_before: Some(GcStepSnapshot::current()),
    });
    let trace = outcome.trace.expect("test requested GC trace capture");

    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, true);
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        0,
        "copied-minor GC must sweep dead malloc churn when malloc pressure is due"
    );
    assert!(
        malloc_user_ptr_tracked(live_malloc),
        "live malloc root should survive copied-minor malloc sweep"
    );
    assert!(
        malloc_object_count() < tracked_before,
        "malloc sweep should reduce the tracked malloc object count"
    );
    assert!(
        outcome.freed_bytes > 0,
        "copied-minor path should report malloc reclaim"
    );
}

#[test]
fn test_gc_check_trigger_copied_minor_malloc_sweep_rebaselines_trigger() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let live_malloc = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(live_malloc);
    }
    js_shadow_slot_set(0, ptr_bits(live_malloc as usize));
    activate_malloc_registry_for_tests();

    let churn_headers = allocate_dead_malloc_churn_headers(48);
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        churn_headers.len(),
        "malloc churn should be tracked before gc_check_trigger"
    );
    let tracked_before = malloc_object_count();
    trigger_guard.make_malloc_sweep_due();
    let collections_before = gc_collection_count();

    gc_check_trigger();

    let mut step_status = JsGcStepResult::default();
    assert_eq!(
        js_gc_step_status(&mut step_status),
        JS_GC_STEP_STATUS_ACTIVE,
        "gc_check_trigger should schedule malloc pressure as bounded assist work"
    );
    assert_eq!(
        gc_collection_count(),
        collections_before,
        "gc_check_trigger must not complete malloc pressure synchronously"
    );
    assert_eq!(
        step_status.trigger_kind,
        GcTriggerKind::MallocCount.ffi_code()
    );

    let completed = complete_budgeted_gc_cycle();
    assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
    assert!(
        gc_collection_count() > collections_before,
        "draining the budgeted malloc-pressure cycle should collect"
    );
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        0,
        "copied-minor collection should reclaim dead malloc churn"
    );
    assert!(
        malloc_user_ptr_tracked(live_malloc),
        "live malloc root should survive gc_check_trigger collection"
    );
    let survivors_after = malloc_object_count();
    assert!(
        survivors_after < tracked_before,
        "malloc sweep should reduce MALLOC_STATE.objects"
    );
    let malloc_step_after = GC_MALLOC_COUNT_STEP.with(|step| step.get());
    let next_malloc_trigger = GC_NEXT_MALLOC_TRIGGER.with(|trigger| trigger.get());
    assert_eq!(
        next_malloc_trigger,
        survivors_after + malloc_step_after,
        "gc_check_trigger should rebaseline the next malloc trigger to survivors + step"
    );
}

/// #9840 on the BUDGETED path — the one cc actually takes. Companion to
/// `debt_pacer::direct_malloc_minor_also_rebaselines_the_whole_arena_trigger`
/// (the direct synchronous arm); the moving safepoint
/// (`gc_safepoint_moving_minor`) is the third caller and shares this same
/// finisher.
///
/// A `MallocCount` minor sweeps the nursery exactly as an `ArenaBytes` minor
/// does, so the whole-arena trigger must be measured from after it. Leaving it
/// where the previous arena-kind collection put it is what let six
/// `MallocCount` minors' promotion walk the arena total across a stale
/// threshold and fire the arena arm on an 856-byte nursery — see the direct
/// test's doc comment for the measurement.
///
/// Sabotage (delete the `gc_rebaseline_arena_trigger_after_collection` call
/// from `gc_finish_malloc_trigger_collection`): the first assertion sees the
/// pre-collection trigger, and the second sees a whole-arena cycle start on
/// the quiet nursery.
#[test]
fn test_budgeted_malloc_minor_rebaselines_the_whole_arena_trigger() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));

    let live_malloc = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(live_malloc);
    }
    js_shadow_slot_set(0, ptr_bits(live_malloc as usize));
    activate_malloc_registry_for_tests();

    let churn_headers = allocate_dead_malloc_churn_headers(48);
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        churn_headers.len(),
        "malloc churn should be tracked before gc_check_trigger"
    );

    // Arena arm armed but NOT due (1 MB of headroom); malloc pressure due.
    let arena_total_before = crate::arena::arena_total_bytes();
    let stale_trigger = arena_total_before + 1024 * 1024;
    GC_NEXT_TRIGGER_BYTES.with(|trigger| trigger.set(stale_trigger));
    trigger_guard.make_malloc_sweep_due();

    let collections_before = gc_collection_count();
    gc_check_trigger();

    let mut step_status = JsGcStepResult::default();
    assert_eq!(
        js_gc_step_status(&mut step_status),
        JS_GC_STEP_STATUS_ACTIVE,
        "gc_check_trigger should schedule malloc pressure as bounded assist work"
    );
    assert_eq!(
        step_status.trigger_kind,
        GcTriggerKind::MallocCount.ffi_code(),
        "the cycle under test must be the MallocCount one"
    );

    let completed = complete_budgeted_gc_cycle();
    assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
    assert!(
        gc_collection_count() > collections_before,
        "draining the budgeted malloc-pressure cycle should collect"
    );
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        0,
        "the cycle must have swept malloc, or it did not take the arm under test"
    );

    // (1) The budgeted finisher re-baselined the whole-arena trigger too.
    let arena_total_after = crate::arena::arena_total_bytes();
    let next_trigger = GC_NEXT_TRIGGER_BYTES.with(|trigger| trigger.get());
    assert!(
        next_trigger >= arena_total_after + gc_trigger_headroom_floor_bytes(),
        "the budgeted MallocCount finisher must re-baseline the whole-arena \
         trigger above the set it left behind (next_trigger={next_trigger}, \
         arena_total_after={arena_total_after}); leaving it at the \
         pre-collection value ({stale_trigger}) is shape (b)'s stale threshold"
    );

    // (2) ...so a little old-generation growth cannot re-arm a whole-arena
    //     cycle on the nursery this collection just emptied.
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    let mut filler = Vec::new();
    for _ in 0..32 {
        filler.push(crate::arena::arena_alloc_gc_old(
            64 * 1024,
            8,
            GC_TYPE_STRING,
        ));
    }
    assert!(
        crate::arena::arena_total_bytes() > stale_trigger,
        "the filler must grow the arena total past the PRE-collection trigger, \
         or the assertion below cannot distinguish the two behaviours"
    );
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));

    let collections_before_growth = gc_collection_count();
    gc_check_trigger();
    let mut after_growth = JsGcStepResult::default();
    assert_ne!(
        js_gc_step_status(&mut after_growth),
        JS_GC_STEP_STATUS_ACTIVE,
        "2 MB of old-generation growth after a nursery collection must not open \
         a whole-arena cycle on the quiet nursery"
    );
    assert_eq!(
        gc_collection_count(),
        collections_before_growth,
        "...nor collect"
    );
    drop(filler);
}

#[test]
fn test_gc_check_trigger_copied_minor_without_malloc_sweep_preserves_malloc_trigger() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    deactivate_malloc_registry_for_tests();

    let live_young = young_leaf();
    js_shadow_slot_set(0, ptr_bits(live_young));
    let churn_headers = allocate_dead_malloc_churn_headers(48);
    let tracked_before = tracked_malloc_headers_matching(&churn_headers);
    assert_eq!(
        tracked_before,
        churn_headers.len(),
        "malloc churn should be tracked before gc_check_trigger"
    );

    let malloc_count_before = malloc_object_count();
    let next_malloc_trigger = malloc_count_before + 1;
    GC_NEXT_MALLOC_TRIGGER.with(|trigger| trigger.set(next_malloc_trigger));
    trigger_guard.make_arena_trigger_due();
    assert!(
        !copied_minor_malloc_sweep_due(GcTriggerKind::ArenaBytes),
        "arena-triggered copied-minor should not sweep malloc while below malloc pressure"
    );

    let collections_before = gc_collection_count();
    gc_check_trigger();

    let mut step_status = JsGcStepResult::default();
    assert_eq!(
        js_gc_step_status(&mut step_status),
        JS_GC_STEP_STATUS_ACTIVE,
        "gc_check_trigger should schedule arena pressure as bounded assist work"
    );
    assert_eq!(
        gc_collection_count(),
        collections_before,
        "gc_check_trigger must not complete arena pressure synchronously"
    );
    assert_eq!(
        step_status.trigger_kind,
        GcTriggerKind::ArenaBytes.ffi_code()
    );

    let completed = complete_budgeted_gc_cycle();
    assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
    assert!(
        gc_collection_count() > collections_before,
        "draining the budgeted arena-pressure cycle should collect"
    );
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        tracked_before,
        "malloc sweep was not due, so dead churn should remain tracked"
    );
    assert_eq!(
        malloc_object_count(),
        malloc_count_before,
        "copied-minor collection should not sweep malloc while below malloc pressure"
    );
    assert_eq!(
        GC_NEXT_MALLOC_TRIGGER.with(|trigger| trigger.get()),
        next_malloc_trigger,
        "arena-triggered copied-minor without malloc sweep must preserve the existing malloc trigger"
    );
}

#[test]
fn test_copied_minor_malloc_scaling_no_roots_skips_registry_walk() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    deactivate_malloc_registry_for_tests();

    let churn_headers = allocate_dead_malloc_churn_headers(512);
    let tracked_before = tracked_malloc_headers_matching(&churn_headers);
    assert_eq!(tracked_before, churn_headers.len());
    let live_young = young_leaf();
    js_shadow_slot_set(0, ptr_bits(live_young));

    let outcome = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    let trace = outcome.trace.expect("test requested GC trace capture");

    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        trace.copying_nursery.malloc_validation_lookups, 0,
        "copied-minor should not probe malloc entries when no roots mention malloc"
    );
    assert_eq!(
        trace.copying_nursery.malloc_registry_rebuilds, 0,
        "copied-minor must not rebuild the malloc registry"
    );
    assert!(
        !malloc_registry_active_for_tests(),
        "copied-minor should leave an inactive malloc registry inactive"
    );
    assert_eq!(
        tracked_malloc_headers_matching(&churn_headers),
        tracked_before,
        "malloc sweep was not due, so dead churn should remain tracked without being walked"
    );
}

#[test]
fn test_copied_minor_malloc_scaling_live_root_with_active_registry() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let live_child = young_leaf();
    let live_malloc = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>() + std::mem::size_of::<u64>(),
        GC_TYPE_CLOSURE,
    );
    let capture_slot =
        unsafe { init_test_closure_with_one_capture(live_malloc, ptr_bits(live_child)) };
    js_shadow_slot_set(0, ptr_bits(live_malloc as usize));
    activate_malloc_registry_for_tests();
    assert!(malloc_registry_active_for_tests());

    let churn_headers = allocate_dead_malloc_churn_headers(128);
    trigger_guard.make_malloc_sweep_due();
    let outcome = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::ArenaBytes,
        steps_before: Some(GcStepSnapshot::current()),
    });
    let trace = outcome.trace.expect("test requested GC trace capture");

    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, true);
    assert!(
        trace.copying_nursery.malloc_validation_lookups > 0,
        "active registry should validate the live malloc root"
    );
    assert!(
        trace.copying_nursery.malloc_validation_lookups < churn_headers.len(),
        "malloc validation should scale with reachable candidates, not dead churn"
    );
    assert_eq!(
        trace.copying_nursery.malloc_registry_rebuilds, 0,
        "copied-minor should use the active registry without rebuilding it"
    );
    assert_eq!(tracked_malloc_headers_matching(&churn_headers), 0);
    assert!(malloc_user_ptr_tracked(live_malloc));
    let capture_after = unsafe { (*capture_slot & POINTER_MASK) as usize };
    assert_ne!(capture_after, live_child);
    assert!(crate::arena::pointer_in_nursery(capture_after));
}

#[test]
fn test_copied_minor_malloc_scaling_falls_back_when_registry_unavailable() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let live_malloc = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(live_malloc);
    }
    let mut raw_root = ptr_bits(live_malloc as usize);
    js_gc_register_global_root(&mut raw_root as *mut u64 as i64);
    deactivate_malloc_registry_for_tests();

    let outcome = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    let trace = outcome.trace.expect("test requested GC trace capture");

    assert_copied_minor_trace(
        &trace,
        false,
        CopiedMinorFallbackReason::MallocRegistryUnavailable,
        false,
    );
    assert_eq!(
        trace.copying_nursery.malloc_registry_rebuilds, 0,
        "copied-minor fallback must not rebuild the malloc registry"
    );
    assert!(malloc_user_ptr_tracked(live_malloc));
    assert_eq!(raw_root, ptr_bits(live_malloc as usize));
    assert!(
        !malloc_registry_active_for_tests(),
        "fallback mark-sweep should not activate the copied-minor malloc registry"
    );
}

#[test]
fn test_copying_minor_falls_back_for_pinned_young_root() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = young_leaf();
    unsafe {
        crate::gc::pin_object(header_from_user_ptr(child as *const u8));
    }
    js_shadow_slot_set(0, ptr_bits(child));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;

    assert_copied_minor_trace(
        &trace,
        false,
        CopiedMinorFallbackReason::PinnedYoungRoot,
        false,
    );
    assert_eq!(after, child);
    unsafe {
        crate::gc::unpin_object(header_from_user_ptr(child as *const u8));
    }
}

#[test]
fn test_copying_minor_falls_back_for_pinned_young_dirty_slot() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = young_leaf();
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(child);
        crate::gc::pin_object(header_from_user_ptr(child as *const u8));
    }
    js_write_barrier_slot(ptr_bits(old_arr as usize), elements as u64, ptr_bits(child));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let child_after = unsafe { (*elements & POINTER_MASK) as usize };

    assert_copied_minor_trace(
        &trace,
        false,
        CopiedMinorFallbackReason::PinnedYoungDirtySlot,
        false,
    );
    assert_eq!(child_after, child);
    unsafe {
        crate::gc::unpin_object(header_from_user_ptr(child as *const u8));
    }
}

// Regression (2026-07 GC audit, old→malloc hole): minors sweep the malloc
// registry, old parents are black leaves, and the barrier must remember old→malloc
// edges too, not only old→NURSERY: a malloc-GC child (RegExp, hook-mode Promise,
// Symbol, large-capture closure) whose sole referrer is a clean old parent would be
// freed while live on the next MallocCount/ArenaBytes minor.
#[test]
fn test_copying_minor_old_to_malloc_child_survives_sweep() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();

    let malloc_child = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(malloc_child);
    }
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(malloc_child as usize);
    }
    js_write_barrier_slot(
        ptr_bits(old_arr as usize),
        elements as u64,
        ptr_bits(malloc_child as usize),
    );
    assert!(
        remembered_set_size() > 0,
        "old→malloc store must dirty the remembered page"
    );

    trigger_guard.make_malloc_sweep_due();
    let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::ArenaBytes,
        steps_before: Some(GcStepSnapshot::current()),
    });

    assert!(
        malloc_user_ptr_tracked(malloc_child),
        "malloc child referenced only by a clean old parent must survive \
         the minor malloc sweep via the remembered old→malloc edge"
    );
}

// Same hole, scenario B: the nursery GRANDCHILD behind an unmarked malloc
// parent needs no malloc sweep to die — the malloc parent was never marked
// in a minor, so its nursery child was unmarked and the nursery reset freed
// it on the very next minor.
#[test]
fn test_copying_minor_old_to_malloc_nursery_grandchild_survives() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();

    let grandchild = young_leaf();
    let malloc_child = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>() + 8,
        GC_TYPE_CLOSURE,
    );
    let capture_slot =
        unsafe { init_test_closure_with_one_capture(malloc_child, ptr_bits(grandchild)) };
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    unsafe {
        *elements = ptr_bits(malloc_child as usize);
    }
    js_write_barrier_slot(
        ptr_bits(old_arr as usize),
        elements as u64,
        ptr_bits(malloc_child as usize),
    );

    trigger_guard.make_malloc_sweep_due();
    let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::ArenaBytes,
        steps_before: Some(GcStepSnapshot::current()),
    });

    assert!(
        malloc_user_ptr_tracked(malloc_child),
        "malloc parent must survive the minor via the remembered edge"
    );
    let grandchild_after = unsafe { (*capture_slot & POINTER_MASK) as usize };
    assert!(
        crate::arena::pointer_in_nursery(grandchild_after)
            || crate::arena::pointer_in_old_gen(grandchild_after),
        "nursery grandchild behind a malloc parent must be evacuated/kept, \
         not left dangling in reset from-space"
    );
}

// #6186 (2026-07-09 GC audit): Date cells are movable. The flag only gates
// old-page defrag, but any move (incl. copied-minor evacuation) runs the
// ExoticExpandoOwner hook — so a Date's `d.foo = …` expando properties must
// migrate with the cell, and the cell's `ts` must survive, exactly like the
// movable Promise precedent.
#[test]
fn test_movable_date_evacuation_migrates_expando_and_preserves_ts() {
    // Date cells are movable (#6186). Their metadata owns the property bag,
    // so evacuation must preserve both that edge and the timestamp, and
    // trace the bag's slots without an address-owned expando entry.
    assert!(
        crate::gc::gc_type_is_movable(crate::gc::GC_TYPE_DATE_CELL),
        "GC_TYPE_DATE_CELL must be movable after #6186"
    );

    let _guard = CopyingNurseryTestGuard::new(1);
    let ts = 1_234_567_890.5_f64;
    let date_addr = (crate::date_hook_slots::alloc_date_cell(ts).to_bits() & POINTER_MASK) as usize;
    assert!(crate::arena::pointer_in_nursery(date_addr));

    // A plain double: the property holder stores numbers in their canonical
    // double form, so an int32-tagged value would not read back bit-identical
    // and this test is about migration, not number canonicalization.
    let expando_val = 42.0_f64;
    crate::object::exotic_expando::test_define_exotic_property(
        date_addr,
        "tag",
        expando_val.to_bits(),
    );

    let bag_before = unsafe { crate::object::exotic_expando::property_bag(date_addr) };
    assert!(!bag_before.is_null(), "the Date owns its property holder");
    js_shadow_slot_set(0, ptr_bits(date_addr));

    let _ = gc_collect_minor();

    let new_addr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(new_addr, 0, "rooted Date must survive the copied minor");
    assert_ne!(
        new_addr, date_addr,
        "the Date cell must have been evacuated (moved)"
    );

    // ts preserved through the move; still a Date at the new address.
    let moved_ts = unsafe { (*(new_addr as *const crate::date::DateCell)).ts };
    assert_eq!(moved_ts, ts, "Date ts must survive evacuation");
    assert!(crate::date::is_date_cell_addr(new_addr));

    // The Date's metadata edge and the holder's value slot both survive.
    let bag_after = unsafe { crate::object::exotic_expando::property_bag(new_addr) };
    assert_ne!(bag_before, bag_after, "the owned holder must evacuate too");
    assert_eq!(
        crate::object::exotic_expando::value_lookup(
            crate::object::exotic_expando::ExoticKind::Date,
            new_addr,
            "tag",
        ),
        Some(expando_val.to_bits()),
    );
}

#[test]
fn test_movable_regexp_evacuation_migrates_all_address_owned_state() {
    assert!(crate::gc::gc_type_is_movable(crate::gc::GC_TYPE_REGEXP));

    let _guard = CopyingNurseryTestGuard::new(1);
    // Builtin prototypes are born old (`gc::never_move`): an old object's
    // shape-keys edge is rewritten by the shape-table scanner, as production
    // registers it (`gc_init`).
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let re = crate::regex::test_alloc_nursery_regexp_for_move("move/source", "gi");
    let old_addr = re as usize;
    assert!(crate::arena::pointer_in_nursery(old_addr));
    // Identity is the header: the fixture registers the address nowhere.
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((old_addr) as i64)).is_some()
    );

    set_regexp_expando(old_addr, "tag", crate::value::JSValue::number(42.0));
    js_shadow_slot_set(0, ptr_bits(old_addr));

    let cycles = crate::gc::copying_minor_cycles();
    let _ = gc_collect_minor();
    assert!(
        crate::gc::copying_minor_cycles() > cycles,
        "test premise: a copying minor ran"
    );

    let new_addr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(new_addr, 0, "rooted RegExp must survive the copied minor");
    assert_ne!(new_addr, old_addr, "the RegExp must be evacuated");
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(new_addr as i64)).is_some()
    );
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((new_addr) as i64)).is_some()
    );

    // The expando owner key moves with the header (`ExoticExpandoOwner`).

    assert_eq!(
        crate::object::js_object_get_field_by_name(
            new_addr as *const crate::ObjectHeader,
            crate::string::intern_ascii_literal(b"tag")
        )
        .bits(),
        crate::value::JSValue::number(42.0).bits()
    );

    let source = crate::regex::js_regexp_get_source(new_addr as *const _);
    assert_eq!(crate::regex::string_as_str(source), r"move\/source");
    let reloaded_addr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let flags = crate::regex::js_regexp_get_flags(reloaded_addr as *const _);
    assert_eq!(crate::regex::string_as_str(flags), "gi");
}

/// Set a user property on a RegExp through the production `[[Set]]` path, so
/// the entry is the one a program's `re.tag = v` would create.
fn set_regexp_expando(addr: usize, key: &str, value: crate::value::JSValue) {
    assert!(crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(addr as i64)).is_some());
    let key = crate::string::intern_ascii_literal(key.as_bytes());
    crate::object::js_object_set_field_by_name(
        addr as *mut crate::ObjectHeader,
        key,
        f64::from_bits(value.bits()),
    );
}

/// #9819 follow-up: `js_regexp_new` allocates the header in the NURSERY. A
/// header that dies young must lose its address-keyed state and its GC program
/// must be reclaimed by the copied minor — even though the from-space flip runs
/// no per-object finalize hooks.
///
/// #11503: RegExp has no registry or death hook of its own any more. Its only
/// address-keyed state is the user's expandos, and the dead-owner fan-out
/// (`prune_dead_exotic_expando_owners`) is what must drop a dead header's
/// entry. If it did not, a fresh cell recycled at the dead header's address
/// would read the dead RegExp's properties as its own.
#[test]
fn nursery_regexp_that_dies_young_is_finalized_by_the_copied_minor() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let dead = crate::regex::test_construct_regexp_and_exec_once("b(?:c)+d-die-young", "g");
    let live = crate::regex::test_construct_regexp_and_exec_once("b(?:c)+d-stay-live", "g");
    let dead_addr = dead as usize;
    let live_addr = live as usize;
    // Premise: production construction is nursery-allocated now.
    assert!(
        crate::arena::pointer_in_nursery(dead_addr),
        "the header must be nursery-allocated"
    );
    set_regexp_expando(dead_addr, "tag", crate::value::JSValue::number(7.0));
    set_regexp_expando(live_addr, "tag", crate::value::JSValue::number(42.0));
    fn programs() -> usize {
        let mut cursor =
            crate::arena::ArenaObjectCursor::new(crate::arena::ArenaWalkOrder::Address);
        let mut remaining = usize::MAX;
        let mut count = 0;
        while let Some((header, _)) = cursor.next_budgeted(&mut remaining) {
            if unsafe { (*(header as *const GcHeader)).obj_type == GC_TYPE_REGEX_PROGRAM } {
                count += 1;
            }
        }
        count
    }
    let dead_program = crate::regex::test_regexp_program_address(dead);
    let live_program = crate::regex::test_regexp_program_address(live);
    assert_ne!(
        dead_program, live_program,
        "different patterns must have distinct GC programs"
    );
    let count_before = programs();
    assert!(count_before >= 2);

    // Evict the shared-program roots so this witness isolates header lifetime.
    crate::regex::perex_cache::clear_for_tests();

    // Only `live` is rooted; `dead` is garbage.
    js_shadow_slot_set(0, ptr_bits(live_addr));
    let cycles = crate::gc::copying_minor_cycles();
    let _ = gc_collect_minor();
    assert!(
        crate::gc::copying_minor_cycles() > cycles,
        "test premise: a copying minor ran"
    );

    let live_new = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(live_new, 0, "the rooted RegExp must survive");
    assert_ne!(live_new, live_addr, "the rooted RegExp must be evacuated");
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(live_new as i64)).is_some()
    );
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((live_new) as i64)).is_some()
    );

    assert_eq!(
        Some(
            crate::object::js_object_get_field_by_name(
                live_new as *const crate::ObjectHeader,
                crate::string::intern_ascii_literal(b"tag")
            )
            .bits()
        ),
        Some(crate::value::JSValue::number(42.0).bits()),
        "the surviving RegExp keeps its own value, not the dead one's"
    );
    assert_eq!(
        programs(),
        count_before - 1,
        "one dead program must be reclaimed, including across relocation"
    );
    assert_ne!(
        crate::regex::test_regexp_program_address(live_new as *const _),
        live_program
    );
    assert!(!heap_objects().contains(&dead_program));
    js_shadow_slot_set(0, 0);
}
