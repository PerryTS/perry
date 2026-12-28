use super::super::allocation_pacing::{
    burst_boundary, due, finish_full, note_allocation, test_burst_debt, test_debt,
};
use super::super::*;
use super::support::*;

const MIB: usize = 1024 * 1024;
/// 4 MiB buffers it takes to fill one large-birth band (32 MiB floor).
const BURST_BUFFERS: usize = 9;

/// TRIGFULL1 v2 (R-ARM-OWNS rows 1-3): the precise safepoint opens the budgeted
/// full instead of running a synchronous one; it pays its burst when it
/// completes (its limit, or its slices). Complete it.
fn finish_open_full() {
    if policy::gc_budgeted_cycle_active() {
        assert_eq!(
            complete_budgeted_gc_cycle().status,
            JS_GC_STEP_STATUS_COMPLETED
        );
    }
}

#[test]
fn nursery_garbage_cannot_reset_mature_reclaim_backoff() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let frame = js_shadow_frame_push(1);
    let keep = crate::buffer::js_buffer_alloc((17 * MIB) as i32, 37);
    js_shadow_slot_set(0, crate::value::JSValue::pointer(keep.cast()).bits());
    finish_full(17 * MIB, 4 * MIB, None, 0);
    let freed_before = GC_STATS.with(|stats| stats.borrow().total_freed_bytes);
    let nursery_window = policy::GcSuppressScope::new();
    for _ in 0..(64 * MIB / (GC_HEADER_SIZE + 128)) {
        let young = crate::arena::arena_alloc_gc(128, 8, GC_TYPE_BUFFER);
        assert!(crate::arena::pointer_in_nursery(young as usize));
        unsafe {
            std::ptr::write_bytes(young, 0, 128);
        }
    }
    drop(nursery_window);
    assert!(!policy::gc_budgeted_cycle_active());
    {
        let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    }
    assert!(
        GC_STATS.with(|stats| stats.borrow().total_freed_bytes) - freed_before > (56 * MIB) as u64
    );
    for _ in 0..3 {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
    }
    assert!(
        !due(crate::arena::old_gen_in_use_bytes(), true),
        "nursery frees must not reset backoff for an unchanged mature live set"
    );
    let keep = crate::value::JSValue::from_bits(js_shadow_slot_get(0))
        .as_pointer::<crate::buffer::BufferHeader>();
    {
        assert_eq!(crate::buffer::js_buffer_get(keep, 0), 37);
    }
    js_shadow_frame_pop(frame);
}

#[test]
fn an_owed_boundary_full_does_not_start_a_redundant_budgeted_minor() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    let frame = js_shadow_frame_push(2);
    js_shadow_slot_set(0, ptr_bits(young_leaf()));
    let keep = crate::buffer::js_buffer_alloc(MIB as i32, 37);
    js_shadow_slot_set(1, crate::value::JSValue::pointer(keep.cast()).bits());
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
    }
    thresholds.make_arena_trigger_due();
    let before = GC_STATS.with(|stats| stats.borrow().collection_count);
    let old_before = crate::arena::old_gen_in_use_bytes();
    crate::promise::js_promise_run_microtasks_event_loop();
    finish_open_full();
    assert_eq!(
        GC_STATS.with(|stats| stats.borrow().collection_count) - before,
        1,
        "an owed full must not first pay for a nursery-only trace: the burst arm is at its \
         threshold (H = 0), so the safepoint runs the synchronous full"
    );
    assert!(!policy::gc_budgeted_cycle_active());
    assert!(crate::arena::old_gen_in_use_bytes() < old_before - 16 * MIB);
    let keep = crate::value::JSValue::from_bits(js_shadow_slot_get(1))
        .as_pointer::<crate::buffer::BufferHeader>();
    {
        assert_eq!(crate::buffer::js_buffer_get(keep, 0), 37);
    }
    assert_eq!(test_debt(), (0, 0));
    js_shadow_frame_pop(frame);
}

#[test]
fn a_parked_budgeted_minor_cannot_block_a_dead_large_buffer_burst() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    // The old-reclaim growth band is a separate 32 MiB trigger. This fixture
    // is about the byte pacer, so keep that one from picking a full first.
    policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
    let frame = js_shadow_frame_push(2);
    js_shadow_slot_set(0, ptr_bits(young_leaf()));
    let keep = crate::buffer::js_buffer_alloc(MIB as i32, 37);
    js_shadow_slot_set(1, crate::value::JSValue::pointer(keep.cast()).bits());
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
    }
    thresholds.make_arena_trigger_due();
    let mut result = JsGcStepResult::default();
    assert_eq!(
        js_gc_step_work_units(1, &mut result),
        JS_GC_STEP_STATUS_ACTIVE
    );
    assert_eq!(result.collection_kind, GcCollectionKind::Minor.ffi_code());
    let old_before = crate::arena::old_gen_in_use_bytes();
    let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
    burst_boundary();
    assert!(
        !policy::gc_budgeted_cycle_active(),
        "a parking heap must finish the cycle that blocks its owed reclaim"
    );
    assert!(gc_safepoint_moving_minor());
    finish_open_full();
    assert!(crate::arena::old_gen_in_use_bytes() < old_before - 16 * MIB);
    let keep = crate::value::JSValue::from_bits(js_shadow_slot_get(1))
        .as_pointer::<crate::buffer::BufferHeader>();
    {
        assert_eq!(crate::buffer::js_buffer_get(keep, 0), 37);
    }
    assert_eq!(test_debt(), (0, 0));
    js_shadow_frame_pop(frame);
}

#[test]
fn a_budgeted_full_pays_only_the_burst_present_at_its_boundary_start() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 1);
    }
    {
        let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
        policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        let mut result = JsGcStepResult::default();
        assert_eq!(
            js_gc_step_work_units(1, &mut result),
            JS_GC_STEP_STATUS_ACTIVE
        );
        assert_eq!(result.collection_kind, GcCollectionKind::Full.ffi_code());
    }
    // These births pass the burst arm's goal (it opened at its threshold,
    // H = 0): the full ends as the `by=limit` drain at the first of them, which
    // is marked live by it. Its earlier snapshot cannot pay this burst.
    let drains = policy::budgeted_test::LIMIT_DRAINS.with(std::cell::Cell::get);
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 2);
    }
    assert_eq!(
        policy::budgeted_test::LIMIT_DRAINS.with(std::cell::Cell::get),
        drains + 1,
        "births past the goal end the full as one limit drain"
    );
    assert!(!policy::gc_budgeted_cycle_active());
    let old_before = crate::arena::old_gen_in_use_bytes();
    assert!(
        old_before >= BURST_BUFFERS * 4 * MIB,
        "the drained full's births are still resident"
    );
    assert!(
        due(old_before, true),
        "post-snapshot births still need an opportunity"
    );
    let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
    burst_boundary();
    assert!(gc_safepoint_moving_minor());
    finish_open_full();
    assert!(crate::arena::old_gen_in_use_bytes() < old_before - 16 * MIB);
    assert!(
        !due(8 * MIB, true),
        "the later trace pays the remaining burst"
    );
}

#[test]
fn mutator_windows_in_a_budgeted_minor_still_count_allocation() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    let before = test_debt().0;
    // Model the cycle-wide reentrancy flag while no collector step runs.
    let previous =
        policy::GC_FLAGS.with(|flags| flags.replace(flags.get() | policy::GC_FLAG_IN_ALLOC));
    crate::buffer::js_buffer_alloc(MIB as i32, 1);
    let after = test_debt().0;
    policy::GC_FLAGS.with(|flags| flags.set(previous));
    assert!(
        after >= before + MIB,
        "mutator work between steps is pressure"
    );
}

#[test]
fn large_buffer_burst_reclaims_at_a_precise_boundary_and_keeps_roots() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    let frame = js_shadow_frame_push(1);
    let keep = crate::buffer::js_buffer_alloc(MIB as i32, 37);
    js_shadow_slot_set(0, crate::value::JSValue::pointer(keep as *mut u8).bits());
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc(4 * MIB as i32, 13);
    }
    let debt = test_debt();
    assert!(debt.0 >= 36 * MIB && debt.1 >= 36 * MIB);
    assert!(
        !due(37 * MIB, false),
        "the burst has not filled the allocation band"
    );
    assert!(
        due(37 * MIB, true),
        "a completed large burst must get a full opportunity"
    );
    let old_before = crate::arena::old_gen_in_use_bytes();
    let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
    burst_boundary();
    assert!(gc_safepoint_moving_minor());
    finish_open_full();
    assert!(crate::arena::old_gen_in_use_bytes() < old_before - 16 * MIB);
    let keep = crate::value::JSValue::from_bits(js_shadow_slot_get(0))
        .as_pointer::<crate::buffer::BufferHeader>();
    unsafe {
        assert_eq!(crate::buffer::store::raw_length(keep as usize), MIB as u32);
        assert_eq!(crate::buffer::js_buffer_get(keep, 0), 37);
    }
    assert_eq!(test_debt(), (0, 0), "only the completed full pays the debt");
    let collections = gc_total_collection_count();
    burst_boundary();
    gc_safepoint_moving_minor();
    assert_eq!(
        gc_total_collection_count(),
        collections,
        "no per-message collection"
    );
    js_shadow_frame_pop(frame);
}

#[test]
fn minors_preserve_allocation_debt_and_collector_copies_do_not_add_to_it() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    crate::buffer::js_buffer_alloc(2 * MIB as i32, 1);
    let before = test_debt();
    gc_collect_minor();
    assert_eq!(test_debt(), before);
    let _guard = allocation_pacing::CollectorStepGuard::enter();
    crate::buffer::js_buffer_alloc(MIB as i32, 2);
    assert_eq!(test_debt(), before, "relocation is not mutator allocation");
}

#[test]
fn malloc_growth_and_external_releases_keep_byte_pressure() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    let p = gc_malloc(MIB, GC_TYPE_BUFFER);
    let allocated = test_debt().0;
    let p = gc_realloc(p, 3 * MIB);
    assert_eq!(test_debt().0, allocated + 2 * MIB);
    gc_realloc(p, MIB);
    assert_eq!(
        test_debt().0,
        allocated + 2 * MIB,
        "shrinking must not pay full debt"
    );
    policy::gc_note_external_side_alloc(5 * MIB);
    let before_free = test_debt();
    policy::gc_note_external_side_free(5 * MIB);
    assert_eq!(
        test_debt(),
        before_free,
        "explicit external release must not hide churn"
    );
}

#[test]
fn process_pressure_combines_heaps_and_thread_exit_removes_their_debt() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    finish_full(0, 4 * MIB, None, 0);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let (exit_tx, exit_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        allocation_pacing::note_allocation(128 * MIB, false);
        ready_tx.send(()).unwrap();
        exit_rx.recv().unwrap();
    });
    ready_rx.recv().unwrap();
    allocation_pacing::note_allocation(28 * MIB, false);
    assert!(
        !due(40 * MIB, true),
        "shared pressure must not turn nursery-only churn into a full"
    );
    allocation_pacing::note_allocation(4 * MIB, true);
    assert!(due(40 * MIB, true), "another heap's pressure must count");
    exit_tx.send(()).unwrap();
    worker.join().unwrap();
    assert!(
        !due(40 * MIB, true),
        "retired heaps must not leave process pressure behind"
    );
}

#[test]
fn generated_bumps_and_runtime_bumps_are_counted_once() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    let before = test_debt().0;
    crate::arena::arena_alloc_gc(64, 8, GC_TYPE_BUFFER);
    assert_eq!(test_debt().0, before + GC_HEADER_SIZE + 64);
    unsafe {
        let state = &mut *crate::arena::js_inline_arena_state();
        let raw = state.data.add(state.offset);
        std::ptr::write_bytes(raw, 0, 32);
        std::ptr::write(
            raw as *mut GcHeader,
            GcHeader {
                obj_type: GC_TYPE_BUFFER,
                gc_flags: GC_FLAG_ARENA,
                _reserved: 0,
                size: 32,
            },
        );
        state.offset += 32;
        crate::arena::record_arena_object_start(raw as usize, GC_TYPE_BUFFER);
    }
    let after = test_debt();
    assert_eq!(after.0, before + GC_HEADER_SIZE + 64 + 32);
    assert_eq!(
        test_debt(),
        after,
        "a second offset sync must not double count"
    );
    assert_eq!(
        after.1, 0,
        "a synchronized run of small bumps is not a large buffer"
    );
}

#[test]
fn old_hole_reuse_counts_bytes_even_when_the_bump_pointer_stands_still() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    crate::buffer::js_buffer_alloc((MIB / 2) as i32, 3);
    let keep = crate::arena::arena_alloc_gc_old_born_tenured(8, 8, GC_TYPE_BUFFER);
    unsafe {
        std::ptr::write_bytes(keep, 0, 8);
    }
    let frame = js_shadow_frame_push(1);
    js_shadow_slot_set(0, crate::value::JSValue::pointer(keep).bits());
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    let high_water = crate::arena::old_gen_in_use_bytes();
    let holes = old_free_bytes();
    assert!(holes >= MIB / 2, "the full must create a reusable hole");
    let before = test_debt().0;
    crate::buffer::js_buffer_alloc((MIB / 2) as i32, 4);
    assert_eq!(crate::arena::old_gen_in_use_bytes(), high_water);
    assert!(old_free_bytes() < holes);
    assert!(test_debt().0 >= before + MIB / 2);
    js_shadow_frame_pop(frame);
}

#[test]
fn a_mid_task_full_does_not_erase_the_later_dead_buffer_opportunity() {
    let _isolation = GcTestIsolationGuard::new();
    // This fixture measures old-arena debt and holes, so keep its byte payloads there.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    let frame = js_shadow_frame_push(BURST_BUFFERS as u32);
    for slot in 0..BURST_BUFFERS as u32 {
        let buffer = crate::buffer::js_buffer_alloc((4 * MIB) as i32, slot as i32);
        js_shadow_slot_set(slot, crate::value::JSValue::pointer(buffer.cast()).bits());
    }
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(test_debt(), (0, 0));
    for slot in 0..BURST_BUFFERS as u32 {
        js_shadow_slot_set(slot, 0);
    }
    let old_before = crate::arena::old_gen_in_use_bytes();
    assert!(
        due(old_before, true),
        "a mid-task trace found these buffers live; their later boundary still needs an opportunity"
    );
    let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
    burst_boundary();
    assert!(gc_safepoint_moving_minor());
    finish_open_full();
    assert!(crate::arena::old_gen_in_use_bytes() < old_before - 16 * MIB);
    assert!(
        !due(8 * MIB, true),
        "one completed boundary reclaim pays the burst"
    );
    js_shadow_frame_pop(frame);
}

#[test]
fn stable_mature_heap_does_not_turn_nursery_debt_into_old_reclaim() {
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _isolation = GcTestIsolationGuard::new();
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let frame = js_shadow_frame_push(1);
    let keep = crate::buffer::js_buffer_alloc(12 * MIB as i32, 7);
    js_shadow_slot_set(0, ptr_bits(keep as usize));
    {
        let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    }
    let old = policy::old_gen_reclaimable_pressure_bytes();
    assert!(
        old >= 8 * MIB,
        "fixture must exceed the mature pressure guard"
    );
    note_allocation(2 * 1024 * MIB, false);
    assert!(
        !due(old, false),
        "nursery debt scheduled a full on unchanged old storage"
    );
    assert!(
        !due(old, true),
        "task boundary turned nursery garbage into old pressure"
    );
    // Genuine old growth still supplies a full-trace opportunity.
    assert!(due(old.saturating_add(80 * MIB), false));
    js_shadow_frame_pop(frame);
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

#[test]
fn large_births_that_leave_the_mature_heap_unchanged_do_not_owe_a_full() {
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _isolation = GcTestIsolationGuard::new();
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let frame = js_shadow_frame_push(1);
    let keep = crate::buffer::js_buffer_alloc(12 * MIB as i32, 7);
    js_shadow_slot_set(0, ptr_bits(keep as usize));
    {
        let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    }
    let old = policy::old_gen_reclaimable_pressure_bytes();
    assert!(
        old >= 8 * MIB,
        "fixture must exceed the mature pressure guard"
    );
    // A request loop whose large buffers all die young: plenty of large
    // births, no mature growth. A full would pay a trace of the whole live
    // set to free nothing, so neither burst arm may ask for one.
    for _ in 0..8 {
        note_allocation(64 * MIB, true);
    }
    assert!(
        !due(old, true),
        "volume of large births alone must not owe a full"
    );
    assert!(
        due(old + 40 * MIB, true),
        "large births that left the mature heap bigger still owe one"
    );
    js_shadow_frame_pop(frame);
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

#[test]
fn malloc_heap_growth_can_request_full_without_old_arena_growth() {
    let _isolation = GcTestIsolationGuard::new();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    finish_full(0, 4 * MIB, None, 0);
    let old = policy::old_gen_reclaimable_pressure_bytes();
    // Registered malloc objects are nongenerational, so their growth is
    // mature pressure even when the old arena itself has not grown.
    let p = gc_malloc(80 * MIB, GC_TYPE_STRING);
    assert!(!p.is_null());
    assert_eq!(policy::old_gen_reclaimable_pressure_bytes(), old);
    assert!(super::super::malloc::malloc_resident_bytes() >= 80 * MIB);
    note_allocation(2 * 1024 * MIB, false);
    assert!(due(old, false), "malloc growth must still request a full");
    let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct))
        .emit_after_current();
}

#[test]
fn completed_native_input_preserves_its_result_while_draining_owed_collection() {
    for (input, expected) in [
        (b"valid".as_slice(), "valid"),
        (b"a\xf0\x9f\x99".as_slice(), "a\u{fffd}"),
    ] {
        let _isolation = GcTestIsolationGuard::new();
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _moving = policy::force_moving_gc_pacing();
        let thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        finish_full(0, 4 * MIB, None, 0);
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
        let frame = js_shadow_frame_push(2);
        js_shadow_slot_set(0, ptr_bits(young_leaf()));
        let keep = crate::buffer::js_buffer_alloc(MIB as i32, 37);
        js_shadow_slot_set(1, crate::value::JSValue::pointer(keep.cast()).bits());
        for _ in 0..BURST_BUFFERS {
            crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
        }
        if input == b"valid" {
            assert!(!policy::GC_SAFEPOINT_PENDING.with(std::cell::Cell::get));
        } else {
            thresholds.make_arena_trigger_due();
            let mut step = JsGcStepResult::default();
            assert_eq!(
                js_gc_step_work_units(1, &mut step),
                JS_GC_STEP_STATUS_ACTIVE
            );
            assert_eq!(step.collection_kind, GcCollectionKind::Minor.ffi_code());
        }
        let scope = RuntimeHandleScope::new();
        let mut reader = input;
        let result = crate::string::read_utf8(&mut reader, input.len() as u64).unwrap();
        let result = scope.root_string_ptr(result);
        assert!(
            !policy::gc_budgeted_cycle_active(),
            "the completed input must drain the minor blocking its owed bulk reclaim"
        );
        assert!(
            policy::GC_SAFEPOINT_PENDING.with(std::cell::Cell::get),
            "completed bulk debt must arm the caller's existing precise loop poll"
        );
        assert!(gc_safepoint_moving_minor());
        finish_open_full();
        unsafe {
            result.with_string_bytes(|bytes| assert_eq!(bytes, expected.as_bytes()));
        }
        let keep = crate::value::JSValue::from_bits(js_shadow_slot_get(1))
            .as_pointer::<crate::buffer::BufferHeader>();
        assert_eq!(crate::buffer::js_buffer_get(keep, 0), 37);
        js_shadow_frame_pop(frame);
    }
}

#[test]
fn native_input_bulk_debt_does_not_arm_a_disabled_loop_poll() {
    let _isolation = GcTestIsolationGuard::new();
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _off = policy::force_alloc_point_minor_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
    }
    assert!(!policy::GC_SAFEPOINT_PENDING.with(std::cell::Cell::get));
    let scope = RuntimeHandleScope::new();
    let mut input = b"off".as_slice();
    let result = crate::string::read_utf8(&mut input, 3).unwrap();
    let result = scope.root_string_ptr(result);
    assert!(policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.get()));
    assert!(!policy::GC_SAFEPOINT_PENDING.with(std::cell::Cell::get));
    js_gc_collect();
    unsafe {
        result.with_string_bytes(|bytes| assert_eq!(bytes, b"off"));
    }
}

/// OWNER 2026-10-29 (lane GCT): the byte-pacing full is due at the last full's
/// live bytes times the growth factor, and a retaining heap (live data, not
/// garbage) carries a larger multiplier on that term, so a
/// program that is building its live set does not pay a full that frees
/// nothing at 2x. The control (not retaining) fires at the 2x point, so
/// the test can fail if the multiplier is not what moves the boundary.
#[test]
fn a_retaining_heap_scales_the_byte_pacing_full_by_the_growth_multiplier() {
    let _isolation = GcTestIsolationGuard::new();
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let frame = js_shadow_frame_push(1);
    let keep = crate::buffer::js_buffer_alloc((40 * MIB) as i32, 37);
    js_shadow_slot_set(0, crate::value::JSValue::pointer(keep.cast()).bits());
    finish_full(40 * MIB, 0, None, 0);
    let live = crate::arena::old_gen_in_use_bytes();
    assert!(live >= 40 * MIB);
    // Enough allocation debt for every published-bytes band below.
    note_allocation(2048 * MIB, false);
    // Not retaining: due once the mature heap has doubled (live + max(32, live)).
    policy::note_copying_minor_young_survival(0);
    assert!(!due(live + live / 2, false));
    assert!(
        due(live + live + MIB, false),
        "control: the plain 2x point fires"
    );
    // Retaining: the same heap is not due at 2x, nor at 3x, but is at 1 + 3x.
    policy::note_copying_minor_young_survival(1000);
    assert!(policy::major_pacing_retaining());
    assert!(!due(live + live + MIB, false), "retaining heap fired at 2x");
    assert!(
        !due(live + 2 * live, false),
        "retaining heap fired below 4x"
    );
    assert!(
        due(live + 3 * live + MIB, false),
        "retaining heap never fires"
    );
    policy::note_copying_minor_young_survival(0);
    js_shadow_frame_pop(frame);
}

/// A full begun outside a pump boundary (a loop poll) pays every burst byte it
/// found dead: the debt it leaves is at most the large bytes still live, so the
/// next burst boundary does not owe another full for births already reclaimed.
#[test]
fn a_full_outside_a_boundary_keeps_only_live_large_burst_debt() {
    let _isolation = GcTestIsolationGuard::new();
    // Keep the byte payloads in the arena: the sweep's large census is under test.
    let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
    let _moving = policy::force_moving_gc_pacing();
    let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    finish_full(0, 4 * MIB, None, 0);
    let frame = js_shadow_frame_push(1);
    let keep = crate::buffer::js_buffer_alloc((4 * MIB) as i32, 37);
    js_shadow_slot_set(0, crate::value::JSValue::pointer(keep.cast()).bits());
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
    }
    assert!(test_burst_debt().0 >= (BURST_BUFFERS + 1) * 4 * MIB);
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    let (burst, unpaid) = test_burst_debt();
    let live_large = 4 * MIB + 64 * 1024 + policy::external_side_live_bytes();
    assert!(
        burst <= live_large,
        "burst debt {burst} > live large {live_large}"
    );
    assert_eq!(burst, unpaid);
    js_shadow_frame_pop(frame);
}
