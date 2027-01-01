use super::super::allocation_pacing::{
    burst_boundary, due, finish_full, note_allocation, test_debt,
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

/// `bytes` born in the page heap, uncharged until a sample. Not a buffer: above
/// `BYTES_INLINE_MAX` its bytes are a native backing, charged at its birth.
fn bear(bytes: usize) {
    std::hint::black_box(crate::arena::arena_alloc_gc_old(
        bytes,
        8,
        crate::gc::GC_TYPE_STRING,
    ));
}

/// 2 MiB born since the last sample, more than one batch of debt.
fn owe_an_unsampled_batch() {
    super::super::allocation_pacing::checkpoint();
    bear(2 << 20);
    let left = super::super::allocation_pacing::test_unpublished();
    assert!(left >= 2 << 20, "only {left} bytes wait for a sample");
}

/// The question off a boundary samples once a batch may be owed, and not
/// before: the births below a batch are charged by the next sample.
#[test]
fn an_unsampled_batch_is_published_by_the_question() {
    let _guard = CopyingNurseryTestGuard::new(0);
    crate::pheap::test_verify_pacing(false);
    owe_an_unsampled_batch();
    assert!(!super::super::allocation_pacing::due(0, false));
    // Read without a sample: the question itself published the batch.
    assert_eq!(super::super::allocation_pacing::test_unpublished(), 0);
    let before = test_debt().0;
    bear(8 << 10);
    assert!(!super::super::allocation_pacing::due(0, false));
    let left = super::super::allocation_pacing::test_unpublished();
    assert!(
        (8 << 10..1 << 20).contains(&left),
        "{left} bytes unpublished"
    );
    assert!(test_debt().0 >= before + (8 << 10));
}

/// Where the safepoint does not move (`PERRY_GC_MOVING_SAFEPOINT=0`) a boundary asks no
/// burst question, and a poll that the watermark answers asks none at all: the entry of
/// the boundary publishes the batch.
#[test]
fn the_entry_of_a_boundary_publishes_a_batch() {
    let _guard = CopyingNurseryTestGuard::new(0);
    owe_an_unsampled_batch();
    let _boundary = allocation_pacing::BurstBoundaryGuard::enter();
    assert_eq!(super::super::allocation_pacing::test_unpublished(), 0);
}

/// External bytes publish debt between the questions and leave the unsampled
/// births out. What they leave out stays below one batch however often it
/// happens, and the births do get charged.
#[test]
fn external_debt_does_not_hide_births_without_bound() {
    let _guard = CopyingNurseryTestGuard::new(0);
    super::super::allocation_pacing::checkpoint();
    let first = crate::arena::allocation_totals().0;
    let mut most = 0;
    for _ in 0..64 {
        bear(100 << 10);
        super::super::allocation_pacing::note_allocation(1 << 20, false);
        super::super::allocation_pacing::due(0, false);
        let left = super::super::allocation_pacing::test_unpublished();
        assert!(left < 1 << 20, "{left} bytes are missing from the debt");
        most = most.max(left);
    }
    assert!(crate::arena::allocation_totals().0 - first >= 6 << 20);
    assert!(most > 0, "no question left a birth out: nothing was tested");
}

/// Sabotage: a bound that reads no birth leaves out a sample that publishes.
#[test]
#[should_panic(expected = "would have published debt")]
fn the_verifier_reports_a_left_out_sample() {
    let _guard = CopyingNurseryTestGuard::new(0);
    crate::pheap::test_verify_pacing(true);
    owe_an_unsampled_batch();
    super::super::allocation_pacing::due(0, false);
}

/// A burst 512 KiB short of its band, then 600 KiB born in cells of `size`: less than one
/// batch, so only the bound of the burst arms can ask for the sample. True when the
/// boundary owes a full.
fn a_burst_ends_in_births(size: usize) -> bool {
    finish_full(0, 0, Some(0), 0);
    note_allocation((32 << 20) - (512 << 10), true);
    assert!(!due(40 << 20, true), "premise: the burst is below its band");
    for _ in 0..(600 << 10) / size {
        bear(size);
    }
    due(40 << 20, true)
}

#[test]
fn a_boundary_counts_the_births_that_complete_a_burst() {
    let _guard = CopyingNurseryTestGuard::new(0);
    assert!(a_burst_ends_in_births(600 << 10), "large births");
    // Small births complete the debt of total allocation, which also waits for the
    // other heaps: the verifier says whether the boundary counted them.
    crate::pheap::test_verify_pacing(false);
    a_burst_ends_in_births(1 << 10);
}

/// Sabotage: with a bound that reads no birth the boundary misses the burst.
#[test]
#[should_panic(expected = "would have owed a burst")]
fn the_verifier_reports_a_left_out_burst() {
    let _guard = CopyingNurseryTestGuard::new(0);
    crate::pheap::test_verify_pacing(true);
    a_burst_ends_in_births(1 << 10);
}
