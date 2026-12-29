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

/// A burst boundary owes its full either way, but it arms the precise poll only
/// where compiled loops poll. Red control: drop the
/// `gc_moving_loop_polls_enabled()` term of `burst_boundary`.
#[test]
fn a_burst_boundary_arms_the_poll_only_where_loops_poll() {
    for polls in [false, true] {
        let _isolation = GcTestIsolationGuard::new();
        // This fixture measures old-arena debt, so keep its byte payloads there.
        let _placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let _pacing = if polls {
            policy::force_moving_gc_pacing()
        } else {
            policy::force_alloc_point_minor_pacing()
        };
        let _thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
        finish_full(0, 4 * MIB, None, 0);
        for _ in 0..BURST_BUFFERS {
            crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
        }
        policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
        policy::set_safepoint_pending(false);

        assert!(burst_boundary(), "premise: the burst owes a full");
        assert!(policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.get()));
        assert_eq!(
            policy::GC_SAFEPOINT_PENDING.with(|pending| pending.get()),
            polls
        );
        policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
        policy::set_safepoint_pending(false);
    }
}
