//! R-OLD-ROOM: a birth into the old reading is counted against the published "nothing is
//! due" and asks nothing. One test per event that moves the limit: with the event left out
//! (`SILENCED`) the published answer is wrong.
use super::super::policy::{
    BudgetedGcTrigger, GC_LAST_OLD_RECLAIM_IN_USE_BYTES, GC_NEXT_TRIGGER_BYTES,
    force_moving_gc_pacing, gc_budgeted_due_trigger, gc_bump_malloc_trigger_with_snapshot,
    set_arena_trigger,
};
use super::super::trigger_watermark::{
    EV_DEBT, EV_MALLOC, EV_OLD, EV_SWEPT, SILENCED, nothing_due, trigger_watermark_fast_path_hits,
};
use super::super::*;
use super::support::*;
use crate::pheap::{cmark, sweep, test_rule_on};

fn fixture() -> impl Sized {
    let isolation = GcTestIsolationGuard::new();
    let pacing = force_moving_gc_pacing();
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    let _ = crate::arena::js_inline_arena_state();
    (scan, triggers, pacing, isolation)
}
/// Events of `mask` do nothing while this lives.
struct Silence;
impl Silence {
    fn of(mask: u8) -> Self {
        SILENCED.with(|s| s.set(mask));
        Self
    }
}
impl Drop for Silence {
    fn drop(&mut self) {
        SILENCED.with(|s| s.set(0));
        cmark::configure(false, 0, 0);
    }
}
fn set_baseline(bytes: usize) {
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(bytes));
}

/// A heap and accounts of its own: a thread's.
fn fresh<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(run).join().expect("the case panicked")
}

/// Births from an empty band until the ladder says an old reclaim is due. Did the births
/// ask by then, how many births were there and how many of them asked?
fn until_due(marker: bool, silent: u8, birth: fn()) -> (bool, u32, u32) {
    let _fixture = fixture();
    test_rule_on();
    cmark::configure(marker, 0, 0);
    let _silence = Silence::of(silent);
    birth();
    set_baseline(policy::cmark_old_bytes());
    gc_check_trigger();
    assert!(nothing_due(), "fixture: published");
    let (mut births, mut asked) = (0, 0);
    loop {
        birth();
        births += 1;
        let quiet = nothing_due();
        if let Some(due) = gc_budgeted_due_trigger() {
            assert_eq!(due, BudgetedGcTrigger::OldReclaim);
            return (!quiet, births, asked);
        }
        assert!(births < 200_000, "fixture: never due");
        if !quiet {
            asked += 1;
            gc_check_trigger();
            assert!(nothing_due(), "published again");
        }
    }
}
fn small_old() {
    std::hint::black_box(unsafe { alloc_old_test_object(200).0 });
}
fn large_old() {
    std::hint::black_box(unsafe { alloc_old_test_object(1 << 13).0 });
}
fn external() {
    gc_note_external_side_alloc(8 << 10);
}

#[test]
fn births_into_the_old_reading_ask_when_a_reclaim_is_due() {
    for (name, birth) in [
        ("small", small_old as fn()),
        ("large", large_old as fn()),
        ("external", external as fn()),
    ] {
        for marker in [false, true] {
            let (asked_in_time, births, asked) = fresh(move || until_due(marker, 0, birth));
            assert!(asked_in_time, "{name}, marker {marker}: due and not asked");
            // One question per batch of published debt (1 MiB), and those that close in
            // on the limit; before the rule it was one per birth.
            assert!(
                births > 200 && asked * 3 < births,
                "{name}, marker {marker}: {asked} of {births} births asked"
            );
            assert!(
                !fresh(move || until_due(marker, EV_OLD, birth)).0,
                "{name}, marker {marker}: the test does not depend on the event"
            );
        }
    }
}

/// Bytes released outside a collection stay in the reading, and none enter it.
#[test]
fn an_external_release_moves_nothing() {
    let _fixture = fixture();
    test_rule_on();
    gc_note_external_side_alloc(1 << 20);
    gc_check_trigger();
    let (old, hits) = (
        policy::cmark_old_bytes(),
        trigger_watermark_fast_path_hits(),
    );
    gc_note_external_side_free(1 << 20);
    assert_eq!(policy::cmark_old_bytes(), old);
    gc_check_trigger();
    assert_eq!(trigger_watermark_fast_path_hits(), hits + 1);
}

const CELLS: u32 = 64;
/// A cycle that ended: its sweep is pending. Its `CELLS` large cells are garbage, or, if
/// `held`, named by the slots of the open shadow frame.
fn unswept(held: bool) {
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    for slot in 0..CELLS {
        let cell = unsafe { alloc_old_test_object(1 << 13).0 };
        if held {
            js_shadow_slot_set(slot, ptr_bits(cell as usize));
        }
    }
    let reclaim = || {
        drop(gc_collect_old_reclaim(GcTriggerSnapshot::capture(
            GcTriggerKind::OldGenBytes,
        )))
    };
    reclaim();
    cmark::run_to_end(0);
    reclaim();
    assert!(sweep::pending(), "fixture");
}

/// While the last cycle is unswept no cycle may start, and the published answer says so.
/// At the end of the sweep the question is open again.
///
/// The cells are held: a sweep that empties a region gives it back, and that retires the
/// whole answer by itself (`pheap::region::unmap`), whatever the end of the sweep does.
#[test]
fn the_end_of_the_sweep_opens_the_question_of_a_start() {
    let asks = |silent: u8| {
        let _fixture = fixture();
        test_rule_on();
        gc_note_external_side_alloc(64 << 20);
        let frame = js_shadow_frame_push(CELLS);
        unswept(true);
        let _silence = Silence::of(silent);
        // All but a little of the band is used, and by births: a cycle is due.
        let old = policy::cmark_old_bytes();
        let band = policy::old_reclaim_open_bytes(0);
        assert!(old > 2 * band, "fixture");
        set_baseline(old + (1 << 20) - band);
        gc_check_trigger();
        assert!(nothing_due(), "fixture: published while unswept");
        let mapped = crate::pheap::committed_bytes();
        super::super::pheap_cycle::finish_pending_sweep();
        assert_eq!(
            crate::pheap::committed_bytes(),
            mapped,
            "fixture: a region went, which asks by itself"
        );
        gc_note_external_side_alloc(8);
        let quiet = nothing_due();
        assert_eq!(
            gc_budgeted_due_trigger(),
            Some(BudgetedGcTrigger::OldReclaim),
            "fixture: a cycle is due"
        );
        js_shadow_frame_pop(frame);
        !quiet
    };
    assert!(
        fresh(move || asks(0)),
        "the birth after the sweep does not ask"
    );
    assert!(
        !fresh(move || asks(EV_SWEPT)),
        "the test does not depend on the event"
    );
}

/// What births owe an unswept heap is paid where the trigger is evaluated.
#[test]
fn a_sweep_debt_worth_a_step_is_paid_by_the_birth_that_owes_it() {
    let asks = |silent: u8| {
        let _fixture = fixture();
        test_rule_on();
        unswept(false);
        let _silence = Silence::of(silent);
        set_baseline(policy::cmark_old_bytes());
        gc_check_trigger();
        assert!(nothing_due() && !sweep::owes_step(), "fixture");
        while !sweep::owes_step() {
            assert!(nothing_due(), "asked before the step is owed");
            gc_note_external_side_alloc(4 << 10);
        }
        let asks = !nothing_due();
        gc_check_trigger();
        assert_eq!(sweep::owes_step(), !asks);
        asks
    };
    assert!(fresh(move || asks(0)), "the debt is not paid");
    assert!(
        !fresh(move || asks(EV_DEBT)),
        "the test does not depend on the event"
    );
}

/// `JSON.parse` sets the malloc threshold each time: the published bound moves with it.
#[test]
fn the_malloc_bound_moves_with_its_threshold() {
    let right = |silent: u8| {
        let _fixture = fixture();
        test_rule_on();
        // A thread without a malloc object has the count 0, and a threshold of 0 is the
        // retired answer itself: it would ask without the event.
        let _ = gc_malloc(32, GC_TYPE_STRING);
        let _silence = Silence::of(silent);
        gc_check_trigger();
        assert!(nothing_due(), "fixture: published");
        assert_ne!(malloc_object_count(), 0, "fixture");
        let hits = trigger_watermark_fast_path_hits();
        gc_bump_malloc_trigger_with_snapshot(malloc_object_count(), 0);
        gc_check_trigger();
        assert_eq!(
            trigger_watermark_fast_path_hits(),
            hits + 1,
            "a raised threshold is no question"
        );
        let step = GC_MALLOC_COUNT_STEP.with(|s| s.replace(0));
        gc_bump_malloc_trigger_with_snapshot(malloc_object_count(), 0);
        GC_MALLOC_COUNT_STEP.with(|s| s.set(step));
        assert_eq!(
            gc_budgeted_due_trigger(),
            Some(BudgetedGcTrigger::MallocCount)
        );
        !nothing_due()
    };
    assert!(fresh(move || right(0)), "the lowered threshold is not seen");
    assert!(
        !fresh(move || right(EV_MALLOC)),
        "the test does not depend on the event"
    );
}

/// The arena-bytes trigger is no input where the page heap's window rules, and is one
/// where main's ladder does.
#[test]
fn the_arena_trigger_is_asked_where_it_is_read() {
    let _fixture = fixture();
    let old = GC_NEXT_TRIGGER_BYTES.with(TriggerInput::get);
    test_rule_on();
    gc_check_trigger();
    set_arena_trigger(1);
    assert!(nothing_due());
    assert_eq!(gc_budgeted_due_trigger(), None);
    set_arena_trigger(old);
    crate::pheap::test_inherited_rule_on();
    crate::arena::fill_one_young_block();
    gc_check_trigger();
    assert!(nothing_due(), "fixture: published under main's ladder");
    set_arena_trigger(1);
    assert!(!nothing_due());
    set_arena_trigger(old);
    test_rule_on();
}
