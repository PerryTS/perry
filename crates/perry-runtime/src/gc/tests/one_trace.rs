//! R-ONE-TRACE: a full whose cause is this young collection's own survivors
//! runs in its place, and committed bytes ask for no young collection where
//! the page heap sizes its window by the data held.

use super::super::policy::{
    BudgetedGcTrigger, GC_LAST_OLD_RECLAIM_IN_USE_BYTES, GC_NEXT_TRIGGER_BYTES,
    force_moving_gc_pacing, gc_budgeted_due_trigger, gc_old_reclaim_growth_band_bytes,
};
use super::super::trigger_watermark::{nothing_due, trigger_watermark_fast_path_hits};
use super::super::*;
use super::support::*;
use crate::pheap::{test_collections, test_rule_on, test_set_bytes, young_window_bytes};

const KB: usize = 1024;

/// One young request with `expected` survivor bytes owed to the old
/// generation, `short` bytes below the point where they make a full due:
/// `(young collections, full collections)` it ran.
fn request(expected: usize, short: usize) -> (u64, u64) {
    let baseline = 0;
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(baseline));
    let external = policy::external_side_old_reclaim_pressure_bytes();
    let due_at = baseline + gc_old_reclaim_growth_band_bytes(baseline);
    test_set_bytes(due_at - external - expected - short, expected);
    let (youngs, fulls) = test_collections();
    let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
    let (youngs_after, fulls_after) = test_collections();
    (youngs_after - youngs, fulls_after - fulls)
}

#[test]
fn a_full_its_survivors_would_make_due_runs_instead_of_the_young() {
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = force_moving_gc_pacing();
    test_rule_on();
    assert_eq!(
        request(4096 * KB, 0),
        (0, 1),
        "at the band: one full, no young"
    );
    test_rule_on();
    assert_eq!(
        request(4096 * KB, 1),
        (1, 0),
        "one byte below it: the young"
    );
}

/// Garbage: no byte of the window is expected to stay, so a request beside a
/// nearly full band stays a young collection, however many bytes it holds.
#[test]
fn a_window_that_dies_never_becomes_a_full() {
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = force_moving_gc_pacing();
    test_rule_on();
    {
        // The window is the fixture: no birth in it leaves the question to
        // a collecting one.
        use crate::arena::sabotage;
        let _always = sabotage::Guard::arm(sabotage::NO_COLLECT_DECLINES);
        for _ in 0..64 {
            let _ = crate::arena::arena_alloc_gc_no_collect(1024, 8, GC_TYPE_STRING);
        }
    }
    assert!(
        crate::pheap::young_bytes_since_gc() != 0,
        "fixture: a window"
    );
    assert_eq!(request(0, 1), (1, 0));
}

/// The heap maps its regions once and never gives one back to a young
/// collection: committed bytes past the armed trigger say nothing.
#[test]
fn committed_bytes_ask_for_nothing_where_the_window_is_sized_by_the_data() {
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = force_moving_gc_pacing();
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _ = crate::arena::js_inline_arena_state();
    triggers.make_arena_trigger_due();
    assert_eq!(
        gc_budgeted_due_trigger(),
        Some(BudgetedGcTrigger::ArenaBytes),
        "fixture: under the inherited ladder the committed-bytes arm is due"
    );
    let armed_at = GC_NEXT_TRIGGER_BYTES.with(|bytes| bytes.get());
    assert!(crate::arena::arena_total_bytes() >= armed_at);
    test_rule_on();
    assert_eq!(gc_budgeted_due_trigger(), None);
}

/// The watermark's answer is the ladder's, on both sides of the window.
#[test]
fn the_watermark_and_the_ladder_agree_on_the_bounded_window() {
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = force_moving_gc_pacing();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _ = crate::arena::js_inline_arena_state();
    test_rule_on();
    crate::pheap::test_set_reads(usize::MAX >> 20);
    let window = young_window_bytes().expect("fixture: the rule is on");
    crate::pheap::test_set_young_bytes(window - 1);
    gc_check_trigger();
    let hits = trigger_watermark_fast_path_hits();
    gc_check_trigger();
    assert!(
        trigger_watermark_fast_path_hits() > hits,
        "the fast path answered"
    );
    assert!(nothing_due());
    assert_eq!(gc_budgeted_due_trigger(), None);
    crate::pheap::test_set_young_bytes(window);
    assert!(!nothing_due());
    assert_eq!(
        gc_budgeted_due_trigger(),
        Some(BudgetedGcTrigger::YoungScavengeCap)
    );
    crate::pheap::test_set_young_bytes(0);
}

/// R-ROOM-BAND: a cycle that starts inside the band of the baseline is measured in it,
/// whatever garbage is held beside the baseline; one that starts past it in what it holds.
#[test]
fn a_cycle_is_measured_in_the_band_it_was_started_by() {
    use crate::pheap::cmark::{S2_BANDOFALL, sabotage2_in_tests};
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = force_moving_gc_pacing();
    test_rule_on();
    let baseline = 512 << 20;
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(baseline));
    let external = policy::external_side_old_reclaim_pressure_bytes();
    let band = gc_old_reclaim_growth_band_bytes(baseline);
    test_set_bytes(baseline + band - 1 - external, 0);
    assert_eq!(policy::cmark_band(), band, "inside the band");
    sabotage2_in_tests(S2_BANDOFALL);
    assert!(policy::cmark_band() > band, "the sabotage word");
    sabotage2_in_tests(0);
    test_set_bytes(baseline + band - external, 0);
    assert_eq!(
        policy::cmark_band(),
        gc_old_reclaim_growth_band_bytes(baseline + band),
        "past it"
    );
    test_set_bytes(0, 0);
}

/// R-WINDOW-FLOOR: below one region the limit is the floor of the window, which is not
/// worked out; the answer to "is a young collection due" is that of the window itself.
#[test]
fn below_the_floor_the_window_is_not_worked_out() {
    use super::super::policy::{dueness_limit, scavenge_nursery_cap_dueness_bytes};
    use crate::pheap::{test_set_reads, young_window_floor};
    let _isolation = GcTestIsolationGuard::new();
    let _pacing = force_moving_gc_pacing();
    test_rule_on();
    let _ = young_window_bytes();
    let floor = young_window_floor().expect("the default rule has a floor");
    for (cells, held) in [(0, 0), (1 << 20, 256 << 20), (7, 1 << 30)] {
        test_set_reads(cells);
        test_set_bytes(held, 0);
        let window = scavenge_nursery_cap_dueness_bytes();
        assert!(window >= floor, "{window} below the floor");
        for in_use in [0, floor - 1, floor, window - 1, window, 2 * window] {
            let limit = dueness_limit(in_use);
            assert_eq!(limit, if in_use < floor { floor } else { window });
            assert_eq!(in_use >= limit, in_use >= window, "{in_use} of {window}");
        }
    }
    test_set_reads(0);
    test_set_bytes(0, 0);
}
