//! Teeth for whole-block in-place promotion (#7742).
//!
//! Two obligations, and the second is the one that matters:
//!
//! 1. The policy classifies the measured workload population correctly, and
//!    every knob that can turn the path off is asserted in BOTH states (the GC
//!    knob kill-policy in CLAUDE.md).
//! 2. A cycle that takes the path actually promotes something, and the
//!    promoted object comes out the far side at the SAME address, in old-gen,
//!    `GC_FLAG_TENURED`, and findable through the old-gen page index. A test
//!    that merely observes "nothing threw" would pass against a promotion that
//!    silently indexed nothing — which is precisely the shape that turns into a
//!    swept-live-object crash one cycle later.

use super::super::promote_in_place::{
    clear_young_survival_for_tests, first_cycle_promotion_holds_up, note_untraced_promotion,
    old_holes_take_a_nursery_with, parse_promote_in_place, promoted_dead_bytes_since_full,
    seed_promoted_dead_bytes_for_tests, seed_untraced_promoted_bytes_for_tests,
    seed_young_survival_for_tests, should_attempt_first_cycle_promotion, test_set_old_holes_bytes,
    untraced_promotion_budget_bytes, untraced_promotion_budget_with, InPlacePromotionTestGuard,
    PROMOTED_DEAD_BUDGET_BYTES, PROMOTE_SURVIVAL_THRESHOLD_PERMILLE,
    UNTRACED_PROMOTION_BUDGET_BYTES, UNTRACED_PROMOTION_SURVIVAL_PERMILLE,
};
use super::super::*;
use super::support::*;

// ---------------------------------------------------------------------------
// Knob + policy (pure)
// ---------------------------------------------------------------------------

#[test]
fn promote_in_place_knob_parses_both_states() {
    // ON is the default and every unrecognised spelling — a typo must not
    // silently change which collector a bisect is measuring.
    for raw in [None, Some("1"), Some("on"), Some("true"), Some("banana")] {
        assert!(
            parse_promote_in_place(raw),
            "{raw:?} must leave in-place promotion ON"
        );
    }
    for raw in ["0", "off", "false", "OFF", " false "] {
        assert!(
            !parse_promote_in_place(Some(raw)),
            "{raw} must turn in-place promotion OFF"
        );
    }
}

#[test]
fn threshold_separates_the_measured_workload_population() {
    // The ratios actually measured on gc-handoff/bench (see the module docs on
    // gc/promote_in_place.rs). This is the claim the constant rests on: the
    // population is bimodal, so the threshold is not a tuning dial.
    let fully_live = [999u64, 1000, 1000, 1000];
    let churny = [0u64, 1, 2, 3, 4];
    for r in fully_live {
        assert!(
            r >= PROMOTE_SURVIVAL_THRESHOLD_PERMILLE,
            "retain/deeplist-shaped ratio {r} must promote in place"
        );
    }
    for r in churny {
        assert!(
            r < PROMOTE_SURVIVAL_THRESHOLD_PERMILLE,
            "churn-shaped ratio {r} must NOT promote in place"
        );
    }
}

#[test]
fn a_promoting_cycle_still_measures_so_the_predictor_cannot_go_stale() {
    let _guard = InPlacePromotionTestGuard::enabled(1000);
    assert!(should_promote_young_in_place());

    // The promoting cycle traces, so it measures. A workload that flips to
    // garbage turns the policy off on the very next decision — one nursery of
    // retained garbage, not an unbounded run of them.
    note_young_survival(16 * 1024 * 1024, 4 * 1024);
    assert!(
        !should_promote_young_in_place(),
        "a measured collapse in survival must disable in-place promotion immediately"
    );

    note_young_survival(16 * 1024 * 1024, 16 * 1024 * 1024);
    assert!(should_promote_young_in_place());
}

#[test]
fn an_unmeasured_thread_never_promotes() {
    // Both no-promote arms, and they are genuinely different states: `None` is
    // "no copying minor has run on this thread", 0 permille is a MEASUREMENT of
    // "almost nothing survived". The first copying minor of a process is in the
    // former, and it must evacuate and measure rather than promote on no
    // evidence — so the `None` arm needs asserting in its own right.
    let _guard = InPlacePromotionTestGuard::enabled(1000);
    clear_young_survival_for_tests();
    assert!(
        !should_promote_young_in_place(),
        "an unmeasured thread has no basis for promoting"
    );
    seed_young_survival_for_tests(0);
    assert!(
        !should_promote_young_in_place(),
        "a measured 0 permille must not promote either"
    );
}

#[test]
fn dead_byte_budget_stops_promotion_until_a_full_reclaims() {
    let _guard = InPlacePromotionTestGuard::enabled(1000);
    assert!(should_promote_young_in_place());

    seed_promoted_dead_bytes_for_tests(PROMOTED_DEAD_BUDGET_BYTES);
    assert!(
        !should_promote_young_in_place(),
        "the running dead-byte budget is the bound on the steady state the \
         per-cycle re-measurement does NOT cover"
    );

    note_full_collection_reclaimed_old_gen();
    assert!(
        should_promote_young_in_place(),
        "a full collection reclaimed the parked garbage, so the budget resets"
    );
}

// ---------------------------------------------------------------------------
// End to end: the object does not move, and it is a first-class old-gen object
// afterwards.
// ---------------------------------------------------------------------------

#[test]
fn in_place_promotion_leaves_the_object_at_its_address_in_old_gen() {
    // NOTE: `CopyingNurseryTestGuard::new` takes the copying-nursery isolation
    // lock itself — taking it again here is a self-deadlock.
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::enabled(1000);
    // NO `reset_shadow_stack()` here: the guard has already pushed the frame
    // whose slot 0 is written below, and resetting would drop it — the object
    // would then have no root, die, and the test would read as "the in-place
    // path promoted nothing".
    let child = young_leaf();
    js_shadow_slot_set(0, ptr_bits(child));
    assert!(crate::arena::pointer_in_nursery(child));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);

    // Live subject: a green row that promoted nothing proves nothing.
    assert!(
        trace.copying_nursery.in_place_promotion,
        "the cycle must have taken the in-place path"
    );
    assert!(
        trace.copying_nursery.in_place_promoted_objects > 0,
        "the in-place path must have promoted at least one object"
    );
    assert!(
        trace.copying_nursery.in_place_promoted_blocks > 0,
        "the in-place path must have taken at least one block"
    );
    assert_eq!(
        trace.copying_nursery.copied_objects, 0,
        "an in-place promotion copies nothing"
    );

    // The whole point: the address is unchanged, and every slot that pointed
    // at it is therefore still correct without any rewrite.
    let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_eq!(after, child, "in-place promotion must not move the object");
    assert!(
        crate::arena::pointer_in_old_gen(child),
        "the promoted object must classify as old-gen afterwards"
    );

    // `Old ⟹ TENURED` (#7511): the generated write barrier's fast path skips
    // the remembering call outright when this bit is missing.
    let header = unsafe { header_from_user_ptr(child as *const u8) };
    assert_ne!(
        unsafe { (*header).gc_flags } & GC_FLAG_TENURED,
        0,
        "a promoted object must carry GC_FLAG_TENURED"
    );

    // Findable through the old-gen page index — this is what the remembered-set
    // dirty scan uses to reach it, so an unindexed promoted object is a
    // missed old→young edge waiting to happen.
    let page = crate::arena::generation_page_for_addr(header as usize);
    let meta = crate::arena::old_page_meta_for_tests(page)
        .expect("the promoted object's page must have old-gen metadata");
    assert!(
        meta.live_object_count > 0 && meta.live_bytes > 0,
        "the promoted object must be indexed as live on its old page, got {meta:?}"
    );
}

// ---------------------------------------------------------------------------
// #7888: promoting WITHOUT tracing
// ---------------------------------------------------------------------------

#[test]
fn untraced_promotion_needs_the_fully_live_regime_not_merely_the_promoting_one() {
    let _guard = InPlacePromotionTestGuard::untraced();
    assert!(should_promote_young_in_place());
    assert!(should_promote_young_untraced());

    // The band BETWEEN the two thresholds is the whole point of having two:
    // 96% live is worth promoting in place (5% of a nursery in footprint) and
    // is NOT worth promoting blind (the 4% this would silently keep is real
    // garbage the trace would have identified for free, since it was running
    // anyway).
    for permille in [
        PROMOTE_SURVIVAL_THRESHOLD_PERMILLE,
        UNTRACED_PROMOTION_SURVIVAL_PERMILLE - 1,
    ] {
        seed_young_survival_for_tests(permille);
        assert!(
            should_promote_young_in_place(),
            "{permille}‰ is in the in-place band"
        );
        assert!(
            !should_promote_young_untraced(),
            "{permille}‰ is NOT in the untraced band"
        );
    }
}

#[test]
fn an_untraced_cycle_charges_the_dead_bytes_its_last_measurement_implies() {
    // Charging zero is not "no garbage", it is "no answer" — and it would
    // disarm the footprint cap for the whole untraced run. The two paths share
    // one bound; they differ only in whether the dead figure is measured or
    // extrapolated.
    let _guard = InPlacePromotionTestGuard::untraced();
    seed_young_survival_for_tests(UNTRACED_PROMOTION_SURVIVAL_PERMILLE);
    let before = promoted_dead_bytes_since_full();
    note_untraced_promotion(100 * 1000, 1);
    let expected_dead = 100 * 1000 * (1000 - UNTRACED_PROMOTION_SURVIVAL_PERMILLE as usize) / 1000;
    assert_eq!(
        promoted_dead_bytes_since_full() - before,
        expected_dead,
        "{} permille of 100_000 bytes is the dead figure a {} permille \
         measurement implies",
        1000 - UNTRACED_PROMOTION_SURVIVAL_PERMILLE,
        UNTRACED_PROMOTION_SURVIVAL_PERMILLE
    );

    // ...and it is the SAME cap: enough implied dead bytes stop in-place
    // promotion until a full collection reclaims them, exactly as a measured
    // collapse would.
    //
    // The cap is read by `should_promote_young_in_place` alone.
    // `should_promote_young_untraced` is a SUB-decision — `copying.rs`
    // evaluates it only after the promoting decision has said yes AND the
    // retag came back non-empty — so what the cap closes is the composite, and
    // that is what this asserts. Asserting the sub-decision on its own would
    // read as a stronger statement than the code makes; it passed before only
    // because the seeded ratio was under the then-999 untraced threshold, i.e.
    // for a reason that had nothing to do with the cap.
    seed_promoted_dead_bytes_for_tests(PROMOTED_DEAD_BUDGET_BYTES);
    assert!(!should_promote_young_in_place());
    assert!(
        !(should_promote_young_in_place() && should_promote_young_untraced()),
        "an exhausted dead-bytes budget must close the untraced path too"
    );
}

/// #7902: the extrapolation must not be taken from a stationary 1000‰ reading.
///
/// The predictor is by construction the PREVIOUS cycle's answer, so a fully-live
/// measurement says nothing about the cohort being promoted now. Charging
/// `1000 − 1000 = 0` disarmed `PROMOTED_DEAD_BUDGET_BYTES` on exactly the
/// workloads that reach this path — and contradicted
/// `UNTRACED_PROMOTION_SURVIVAL_PERMILLE`'s own doc, which derives its 1.28 MB
/// bound from the threshold rather than from the measurement.
#[test]
fn a_stationary_fully_live_predictor_still_charges_implied_dead_bytes() {
    let _guard = InPlacePromotionTestGuard::untraced();
    seed_young_survival_for_tests(1000);
    let before = promoted_dead_bytes_since_full();
    note_untraced_promotion(100 * 1000, 1);
    let charged = promoted_dead_bytes_since_full() - before;
    let at_threshold = 100 * 1000 * (1000 - UNTRACED_PROMOTION_SURVIVAL_PERMILLE as usize) / 1000;
    assert_eq!(
        charged, at_threshold,
        "a 1000 permille predictor must still be charged at the threshold the \
         decision admits ({UNTRACED_PROMOTION_SURVIVAL_PERMILLE} permille), not \
         at its own optimism"
    );

    // ...and the charge is enough to close the composite decision once the
    // footprint cap is spent, so the untraced path cannot bleed indefinitely
    // while every individual cycle looks fine.
    seed_promoted_dead_bytes_for_tests(PROMOTED_DEAD_BUDGET_BYTES);
    assert!(!should_promote_young_in_place());
}

/// GCFIX4: the untraced budget bounds what one stale reading may promote blind,
/// so it must not grow with old-gen (it reached 512 MB on a 305 MB old heap and
/// promoted 522 MB of churn in gcstress `fragment`). Fixed on an unconstrained
/// heap; a quarter of a configured heap budget otherwise (#7902).
#[test]
#[cfg(target_pointer_width = "64")]
fn the_untraced_promotion_budget_is_fixed_and_scales_to_the_heap_budget() {
    assert_eq!(
        untraced_promotion_budget_with(None),
        UNTRACED_PROMOTION_BUDGET_BYTES
    );
    let budget = 64 * 1024 * 1024;
    assert_eq!(
        untraced_promotion_budget_with(Some(budget)),
        budget / 4,
        "#7902: a 128 MB budget is larger than this whole configured heap"
    );
}

/// #7902: the forced measuring cycle is the FIRST evidence about the cohort the
/// preceding untraced cycles promoted on faith. When it contradicts the
/// predictor, that cohort must be scheduled for reclamation — a traced minor
/// measures only its own young generation and can neither identify nor free
/// bytes already sitting in old-gen.
#[test]
fn a_contradicting_measurement_schedules_the_old_reclaim_it_needs() {
    let _guard = InPlacePromotionTestGuard::untraced();
    let previous = GC_OLD_RECLAIM_PENDING.with(TriggerInput::get);

    // A measurement that AGREES with the predictor changes nothing.
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    seed_untraced_promoted_bytes_for_tests(64 * 1024 * 1024);
    note_young_survival(16 * 1024 * 1024, 16 * 1024 * 1024);
    assert!(
        !GC_OLD_RECLAIM_PENDING.with(TriggerInput::get),
        "a confirming measurement must not schedule a reclaim"
    );

    // A phase change does: 1000 permille promoted the cohort, 0 permille says
    // it was garbage.
    seed_untraced_promoted_bytes_for_tests(64 * 1024 * 1024);
    note_young_survival(16 * 1024 * 1024, 0);
    assert!(
        GC_OLD_RECLAIM_PENDING.with(TriggerInput::get),
        "#7902: a contradicted predictor must schedule the old-gen reclaim that \
         can decide the cohort it already promoted"
    );

    // With no outstanding untraced run there is nothing to recover, so a low
    // measurement on its own must not force a reclaim.
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    seed_untraced_promoted_bytes_for_tests(0);
    note_young_survival(16 * 1024 * 1024, 0);
    assert!(
        !GC_OLD_RECLAIM_PENDING.with(TriggerInput::get),
        "a low measurement with no untraced run behind it schedules nothing"
    );
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(previous));
}

#[test]
fn untraced_budget_forces_a_measuring_cycle_and_a_measurement_clears_it() {
    let _guard = InPlacePromotionTestGuard::untraced();
    assert!(should_promote_young_untraced());

    seed_untraced_promoted_bytes_for_tests(usize::MAX);
    assert!(
        !should_promote_young_untraced(),
        "an exhausted budget must force the next cycle to measure"
    );
    assert!(
        should_promote_young_in_place(),
        "...but it is still a promoting cycle — the budget buys a TRACE, not an \
         evacuation"
    );

    // The measuring cycle it forced re-arms the run.
    note_young_survival(16 * 1024 * 1024, 16 * 1024 * 1024);
    assert!(should_promote_young_untraced());

    // So does a full collection: its trace is a stronger answer to the same
    // question, and it reclaimed whatever the untraced run retained.
    seed_untraced_promoted_bytes_for_tests(usize::MAX);
    assert!(!should_promote_young_untraced());
    note_full_collection_reclaimed_old_gen();
    assert!(should_promote_young_untraced());
}

#[test]
fn an_untraced_promotion_indexes_the_objects_it_could_not_prove_live() {
    // The load-bearing property. An untraced cycle has no marks, so it registers
    // EVERY object on the promoted block into the old-gen page index. If it
    // registered none — or only the ones some stale mark bit happened to name —
    // the next remembered-set dirty scan could not reach a promoted parent, and
    // a young child stored into it afterwards would be swept while live.
    //
    // The second collection is deliberately an EVACUATING one (survival seeded
    // low): on a promoting cycle every young object survives whether or not
    // anything reached it, which would make this test pass against a promotion
    // that indexed nothing at all.
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();

    let payload = std::mem::size_of::<crate::array::ArrayHeader>() + 8;
    let parent = unsafe {
        let arr = crate::arena::arena_alloc_gc(payload, 8, GC_TYPE_ARRAY)
            as *mut crate::array::ArrayHeader;
        (*arr).length = 1;
        (*arr).capacity = 1;
        let elements =
            crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64;
        *elements = 0;
        (arr, elements)
    };
    let (parent_arr, elements) = parent;
    js_shadow_slot_set(0, ptr_bits(parent_arr as usize));
    assert!(crate::arena::pointer_in_nursery(parent_arr as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert!(
        trace.copying_nursery.in_place_promotion,
        "the cycle must have promoted in place"
    );
    // Live subject: the counters must show the UNTRACED path ran, not merely
    // that a promoting one did.
    assert!(
        untraced_promotion_cycles() > 0 && untraced_promoted_objects() > 0,
        "the untraced path must have run and promoted something (cycles={}, objects={}); \
         the cycle declined it because: {}",
        untraced_promotion_cycles(),
        untraced_promoted_objects(),
        crate::gc::copying::last_untraced_decline_reason()
    );
    assert_eq!(
        trace.remembered_set.dirty_objects_scanned, 0,
        "an untraced cycle must not run the dirty scan — that scan IS the \
         per-object mark pass this change removes"
    );
    assert_eq!(
        parent_arr as usize,
        (js_shadow_slot_get(0) & POINTER_MASK) as usize,
        "in-place promotion must not move the parent"
    );
    assert!(crate::arena::pointer_in_old_gen(parent_arr as usize));

    // Now the edge that only the page index can carry.
    let child = young_leaf();
    unsafe {
        *elements = ptr_bits(child);
        layout_note_slot(parent_arr as usize, 0, *elements);
        runtime_write_barrier_slot(parent_arr as usize, elements as usize, *elements);
    }
    // Drop the direct root: the child is now reachable ONLY through the
    // untraced-promoted parent.
    js_shadow_slot_set(0, ptr_bits(parent_arr as usize));

    seed_young_survival_for_tests(10);
    seed_untraced_promoted_bytes_for_tests(usize::MAX);
    assert!(!should_promote_young_in_place());
    let trace2 = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace2, true, CopiedMinorFallbackReason::None, false);
    assert!(
        !trace2.copying_nursery.in_place_promotion,
        "the second cycle must EVACUATE, or an unreached child would survive \
         anyway and this test would prove nothing"
    );
    assert_eq!(
        trace2.copying_nursery.copied_objects, 1,
        "the child must have been found through the promoted parent and copied"
    );
    let child_after = unsafe { (*elements & POINTER_MASK) as usize };
    assert_ne!(
        child_after, child,
        "an evacuating cycle relocates the child and rewrites the slot in its \
         promoted parent"
    );
    assert!(crate::arena::pointer_in_nursery(child_after));
    unsafe {
        assert_ne!(
            (*header_from_user_ptr(child_after as *const u8)).size,
            0,
            "the relocated child must be a live object"
        );
    }
}

/// #7965: an UNTRACED promotion must credit the old-reclaim baseline.
///
/// The baseline is the base of a GROWTH measurement, not a liveness claim, so
/// "an untraced cycle proved nothing" is not a reason to withhold it — see
/// `credit_promoted_bytes_to_old_baseline`. #7902 withheld it and pinned the
/// baseline at 0 on every fully-live workload, which cost `retain` two full
/// mark-sweeps and 2 841 M → 8 237 M instructions retired.
///
/// Two halves, because either alone is a presence check:
///
/// 1. the real collector, driven through the same entry point as production,
///    must move the baseline by exactly the bytes it moved into old-gen — and
///    the counters must show the UNTRACED path is what ran;
/// 2. the CONSEQUENCE, replayed on `retain`'s measured promotion schedule: the
///    credited baseline keeps `old_reclaim_pressure_due` false at every step,
///    and the same schedule against an uncredited baseline fires. Without that
///    second half a green run would not distinguish "the credit works" from
///    "this schedule never approached a trigger".
#[test]
fn an_untraced_promotion_credits_the_old_reclaim_baseline() {
    {
        let _guard = CopyingNurseryTestGuard::new(4);
        let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _promote = InPlacePromotionTestGuard::untraced();

        let child = young_leaf();
        js_shadow_slot_set(0, ptr_bits(child));

        let before = GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.get());
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);

        // Live subject: the UNTRACED promotion path ran and moved something.
        // A cycle that evacuated, or promoted with a trace, would exercise the
        // arm this test is not about.
        assert!(
            trace.copying_nursery.in_place_promotion
                && untraced_promotion_cycles() > 0
                && trace.copying_nursery.promoted_bytes > 0,
            "the untraced promotion must have run and promoted something \
             (in_place={}, untraced_cycles={}, promoted_bytes={}); declined because: {}",
            trace.copying_nursery.in_place_promotion,
            untraced_promotion_cycles(),
            trace.copying_nursery.promoted_bytes,
            crate::gc::copying::last_untraced_decline_reason()
        );

        let after = GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.get());
        assert_eq!(
            after.saturating_sub(before),
            trace.copying_nursery.promoted_bytes,
            "#7965: the baseline must advance by exactly the bytes this cycle \
             relocated into old-gen, whether or not it traced them"
        );
    }

    let _iso = GcTestIsolationGuard::new();

    // The mechanism as arithmetic, independent of which arm happens to fire
    // and of the `GC_MAJOR_PACING_RETAINING` latch: a baseline pinned at zero
    // collapses the band's proportional half, so an adaptive band degenerates
    // into the constant floor however large the live old generation grows.
    let floor_band = gc_old_reclaim_growth_band_bytes(0);
    assert!(
        gc_old_reclaim_growth_band_bytes(512 * 1024 * 1024) > floor_band,
        "the proportional half is what a zero baseline collapses; without it \
         this test is not about the same quantity"
    );

    // `retain`'s measured promotion steps (#7965 trace, `PERRY_GC_DIAG=1`).
    // Cycle 0 evacuates and every following cycle promotes the whole young
    // generation untraced, so on a workload like this NOTHING else credits the
    // baseline — which is why withholding the credit pins it at zero forever.
    const RETAIN_UNTRACED_PROMOTION_BYTES: [usize; 4] =
        [18_742_816, 26_213_656, 35_650_552, 37_747_640];

    let previous = GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.get());
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(0));
    let mut old_in_use = 0usize;
    let mut uncredited_fired = false;
    for step in RETAIN_UNTRACED_PROMOTION_BYTES.iter().cycle().take(16) {
        old_in_use += step;
        credit_promoted_bytes_to_old_baseline(*step);
        let baseline = GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.get());
        assert!(
            !old_reclaim_pressure_due(old_in_use, baseline),
            "a full scheduled purely because promotion moved bytes into old-gen \
             is guaranteed to free nothing (old_in_use={old_in_use}, baseline={baseline})"
        );
        // The same occupancy read against a baseline nobody credits — the
        // #7902 state.
        uncredited_fired |= old_reclaim_pressure_due(old_in_use, 0);
    }
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(previous));

    // The subject was genuinely at risk: a heap made ENTIRELY of objects a
    // minor just relocated there does schedule a full once the baseline stops
    // tracking it. Without this the loop above would not distinguish "the
    // credit works" from "this schedule never approached a trigger".
    assert!(
        uncredited_fired,
        "#7965: an uncredited baseline must make this schedule due — if it does \
         not, the assertions above prove nothing about the credit"
    );
}

#[test]
fn a_low_survival_cycle_still_evacuates_and_moves_the_object() {
    // NOTE: `CopyingNurseryTestGuard::new` takes the copying-nursery isolation
    // lock itself — taking it again here is a self-deadlock.
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    // Opted in, but the measurement says "mostly garbage" — the OFF arm of the
    // policy, driven through the same entry point as the ON arm above.
    let _promote = InPlacePromotionTestGuard::enabled(10);
    let child = young_leaf();
    js_shadow_slot_set(0, ptr_bits(child));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert!(
        !trace.copying_nursery.in_place_promotion,
        "a 1% survival reading must evacuate, not promote"
    );

    let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(
        after, child,
        "the ordinary copying path must still relocate"
    );
    assert!(crate::arena::pointer_in_nursery(after));
}

// ---------------------------------------------------------------------------
// #7937: the FIRST copying minor decides from its own trace
// ---------------------------------------------------------------------------

#[test]
fn only_an_unmeasured_thread_may_attempt_the_first_cycle_promotion() {
    let _guard = InPlacePromotionTestGuard::enabled(1000);
    clear_young_survival_for_tests();
    assert!(
        should_attempt_first_cycle_promotion(),
        "no copying minor has run, so there is nothing for the steady-state \
         policy to read and the attempt is the only way to find out"
    );
    // Once ANY measurement exists the steady-state policy owns the decision —
    // including a measurement of "almost nothing survived", which is a
    // genuinely different state from `None`.
    for measured in [0u64, 500, 1000] {
        seed_young_survival_for_tests(measured);
        assert!(
            !should_attempt_first_cycle_promotion(),
            "{measured} permille is a measurement; the first-cycle attempt must \
             not re-run on a thread that already has one"
        );
    }
}

#[test]
fn the_first_cycle_attempt_shares_every_guard_the_steady_state_policy_has() {
    // The dead-byte budget is the one that can differ between the two — it is
    // read by both, and a first-cycle attempt that ignored it would park a
    // nursery of garbage the budget exists to bound.
    let _guard = InPlacePromotionTestGuard::enabled(1000);
    clear_young_survival_for_tests();
    assert!(should_attempt_first_cycle_promotion());
    seed_promoted_dead_bytes_for_tests(PROMOTED_DEAD_BUDGET_BYTES);
    assert!(
        !should_attempt_first_cycle_promotion(),
        "the running dead-byte budget must bound the first cycle too"
    );
}

#[test]
fn first_cycle_threshold_separates_the_measured_cycle0_population() {
    // Cycle-0 young survival measured over gc-handoff/bench + gc-handoff/apps
    // (gc-handoff/c0/cycles.py, 2026-08-12). This is the claim
    // FIRST_CYCLE_PROMOTE_SURVIVAL_PERMILLE rests on.
    let young = 16 * 1024 * 1024usize;
    // churn, churn_alloc, push_cls, push_num, cycles, pipeline, tree,
    // tree_wide (0-1), then interp, iso_miss, shapes, asyncpipe (23-25).
    for permille in [0u64, 1, 23, 25] {
        assert!(
            !first_cycle_promotion_holds_up(young, young * permille as usize / 1000),
            "{permille} permille at cycle 0 must roll back and evacuate"
        );
    }
    // 770 is what `asyncpipe` measured before #7959 changed its shape — a
    // reading squarely BETWEEN the modes, which is why this threshold is set
    // from its exposure rather than from the gap the corpus happens to have
    // today. Then retain/retain1/retain_wide/retain_wide1/deeplist.
    for permille in [770u64, 992, 1000] {
        assert!(
            first_cycle_promotion_holds_up(young, young * permille as usize / 1000),
            "{permille} permille at cycle 0 must keep the promotion"
        );
    }
    // An empty young generation is not a fully-live one: 0/0 must not read as
    // 1000 permille and keep a promotion of nothing.
    assert!(!first_cycle_promotion_holds_up(0, 0));
}

/// The rollback is the half that can corrupt the heap, so it is driven end to
/// end rather than asserted about: an unmeasured thread whose nursery is mostly
/// garbage must ATTEMPT the promotion, read its own trace, undo the retag, and
/// come out the far side having EVACUATED — object relocated, still live, still
/// in the nursery.
///
/// A rollback that forgot to undo the retag would leave the survivor at its old
/// address in old-gen, so `assert_ne!` on the address is the teeth; a rollback
/// that forgot `clear_marks` would leave the second attempt's trace unable to
/// mark anything, so `copied_objects` would read 0.
#[test]
fn a_first_cycle_attempt_that_its_own_trace_refutes_rolls_back_and_evacuates() {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::enabled(1000);
    clear_young_survival_for_tests();

    let attempts_before = first_cycle_promotion_attempts();
    let rollbacks_before = first_cycle_promotion_rollbacks();
    let old_pages_before = crate::arena::old_page_summary().pages;

    // One live leaf in a nursery sized for many: survival is far under the
    // threshold, so the attempt's own trace refutes it.
    let child = young_leaf();
    for _ in 0..64 {
        let _garbage = young_leaf();
    }
    js_shadow_slot_set(0, ptr_bits(child));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        first_cycle_promotion_attempts() - attempts_before,
        1,
        "the first cycle must have ATTEMPTED the promotion — a test that never \
         entered the path proves nothing about it"
    );
    assert_eq!(
        first_cycle_promotion_rollbacks() - rollbacks_before,
        1,
        "and its own trace must have refuted it"
    );
    assert!(
        !trace.copying_nursery.in_place_promotion,
        "the cycle that actually ran is the rolled-back-to evacuation"
    );
    assert!(
        trace.copying_nursery.copied_objects >= 1,
        "the second attempt must have marked and copied the survivor; zero here \
         means the rollback left stale marks behind"
    );

    let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(after, child, "a rolled-back cycle still evacuates");
    assert!(
        crate::arena::pointer_in_nursery(after),
        "undoing the retag must put the block back in the young generation — a \
         survivor in old-gen here means the rollback did not run"
    );
    unsafe {
        assert_ne!(
            (*header_from_user_ptr(after as *const u8)).size,
            0,
            "the relocated survivor must be a live object"
        );
    }
    // The retag is not only a relabel: an `Old` retag normally MINTS one
    // old-gen page-metadata entry per 4 KB of every block it touches, and a
    // `HashMap` never gives that capacity back — so an attempt that may be
    // undone must not mint them in the first place (measured: +1 MB `churn`,
    // +3 MB `tree`, +6 MB `tree_wide` of peak RSS when it did). Registering
    // eagerly here turns this red.
    assert_eq!(
        crate::arena::old_page_summary().pages,
        old_pages_before,
        "a rolled-back attempt must leave no old-gen page metadata behind"
    );
}

/// The rollback's remembered-set half: a speculative attempt consumes no
/// remembered bit. Here an old parent's recorded slot is the survivor's only
/// path. An attempt that took the slot's bit (and, skipping remembering, put
/// nothing back) left its rolled-back-to evacuation nothing to visit: the
/// survivor moved and the old slot kept naming its from-space copy (gcstress
/// `atoms`: a global read through such a slot came back as a reused object).
#[test]
fn a_rolled_back_first_cycle_attempt_keeps_the_old_slots_bit() {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::enabled(1000);
    let _scan = ConservativeScanDisabledGuard::new();
    clear_young_survival_for_tests();
    let rollbacks_before = first_cycle_promotion_rollbacks();

    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    let child = young_leaf();
    for _ in 0..64 {
        let _garbage = young_leaf();
    }
    unsafe { *fields = ptr_bits(child) };
    js_write_barrier_slot(ptr_bits(parent as usize), fields as u64, ptr_bits(child));
    js_shadow_slot_set(0, ptr_bits(parent as usize));

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_eq!(
        first_cycle_promotion_rollbacks() - rollbacks_before,
        1,
        "fixture: the first cycle must attempt the promotion and roll it back"
    );
    assert!(!trace.copying_nursery.in_place_promotion);
    let after = (unsafe { *fields } & POINTER_MASK) as usize;
    assert_ne!(
        after, child,
        "the old slot must be rewritten to the survivor's new address"
    );
    assert!(
        crate::arena::pointer_in_nursery(after),
        "the survivor was evacuated, still young"
    );
    assert!(
        crate::arena::remembered_slot_is_set(fields as usize),
        "the slot still names a young child: its bit stays"
    );
}

// ---------------------------------------------------------------------------
// #7913 interaction: old-page relocation vs a still-DESCRIBED promoted run
// ---------------------------------------------------------------------------

/// #7914 describes a promoted page's object list by its `first_header` address
/// and expands it lazily; #7913 relocates old pages BY DEFAULT. If a page
/// carrying an unexpanded run could be relocated, the deferred expansion would
/// later parse stale addresses — the silent-corruption shape.
///
/// It cannot, and this pins the mechanism that makes it so:
/// `evacuate_selected_old_pages_collecting` snapshots its source-block
/// occupants through `old_arena_walk_objects_on_pages`, which expands every
/// pending run on every page of the source blocks BEFORE a single object is
/// forwarded. #7913 widened that enumeration from the selected pages to the
/// whole containing source blocks, so it covers strictly more than before.
///
/// The test is written so it cannot pass by accident: the objects are removed
/// from the eager index first, so a run that is NOT expanded leaves
/// `source_headers` empty, the all-or-nothing guard returns early, and
/// `old_page_moved_objects` reads 0 instead of 3. Deleting the
/// `materialize_promoted_page_runs` call in `old_arena_walk_objects_on_pages`
/// turns this red.
#[test]
fn old_page_relocation_expands_a_described_run_before_it_moves_anything() {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Compaction,
    );
    let _isolation = copying_nursery_isolation_lock();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();
    CONS_PINNED.with(|s| s.borrow_mut().clear());

    // Three real old-gen objects, contiguous and linearly parseable — the
    // shape a promoted block hands to OLD_ARENA.
    let users: Vec<usize> = (0..3)
        .map(|_| crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_OBJECT) as usize)
        .collect();
    let headers: Vec<(*mut GcHeader, usize)> =
        users.iter().map(|&u| old_test_header_and_size(u)).collect();
    let first = headers[0].0 as usize;
    let last = headers[2].0 as usize;
    let total: usize = headers.iter().map(|&(_, t)| t).sum();

    let mut selected_pages = crate::fast_hash::new_ptr_hash_set();
    for &(header, size) in &headers {
        for (page, _) in crate::arena::old_object_page_overlaps(header as usize, size) {
            selected_pages.insert(page);
        }
    }
    // All three must share one page for the run to describe them as one span;
    // 64-byte objects out of a fresh block do, but assert rather than assume.
    assert_eq!(
        selected_pages.len(),
        1,
        "test setup expects one page; a multi-page split would need one run per page"
    );
    let page = *selected_pages.iter().next().unwrap();

    // Drop the eager index built at birth, then DESCRIBE the same objects.
    // From here the run is the only record that this page has occupants.
    crate::arena::old_arena_page_index_clear_for_tests();
    crate::arena::register_promoted_page_run(page, first, last, headers.len(), total);
    assert_eq!(
        crate::arena::pending_promoted_page_runs(),
        1,
        "the page must be DESCRIBED going in, or this test proves nothing"
    );

    for &(header, _) in &headers {
        unsafe {
            crate::gc::mark_state::set_marked(header);
        }
    }

    let mut new_headers = Vec::new();
    let mut original_headers = Vec::new();
    let moved = evacuate_selected_old_pages_collecting(
        &selected_pages,
        &mut new_headers,
        &mut original_headers,
    );

    assert_eq!(
        moved.old_page_moved_objects,
        headers.len(),
        "relocation must see every occupant of a DESCRIBED page. Seeing fewer \
         means it relocated a block while some occupants were still only \
         described — their memory would be released with live objects in it, \
         and the deferred expansion would parse recycled addresses"
    );
    assert_eq!(
        crate::arena::pending_promoted_page_runs(),
        0,
        "the run must have been consumed by the relocation's own enumeration"
    );
    for &(header, _) in &headers {
        unsafe {
            assert_ne!(
                (*header).gc_flags & GC_FLAG_FORWARDED,
                0,
                "every described occupant must be forwarded, not just indexed"
            );
        }
    }

    release_evacuated_original_forwarding_stubs(&original_headers);
    clear_marks();
    CONS_PINNED.with(|s| s.borrow_mut().clear());
}

/// The second, independent line of defence, stated as a test rather than a
/// comment: a page that has only just been promoted is not defrag-eligible at
/// all, because `register_promoted_page_run` records live bytes and never dead
/// ones, and `old_page_defrag_eligible` requires `dead_bytes > 0`. Dead bytes
/// come only from the old-gen sweep, and since #10182 the sweep expands a
/// page's pending run before it invalidates the first dead header on that page
/// (`PendingOldUnregister::defer`), so no page with dead bytes keeps a run.
#[test]
fn a_freshly_described_page_is_not_defrag_eligible() {
    let _isolation = copying_nursery_isolation_lock();
    let user = crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_OBJECT) as usize;
    let (header, size) = old_test_header_and_size(user);
    let page = crate::arena::old_object_page_overlaps(header as usize, size)[0].0;
    crate::arena::old_arena_page_index_clear_for_tests();
    crate::arena::register_promoted_page_run(page, header as usize, header as usize, 1, size);

    let meta = crate::arena::old_page_meta_for_tests(page).expect("promotion records page meta");
    assert_eq!(
        meta.dead_bytes, 0,
        "a promotion records live bytes only; dead bytes are the sweep's to record"
    );
    assert!(
        !super::super::oldgen_defrag::old_page_defrag_eligible(meta),
        "a page whose run is still described must not be a defrag candidate"
    );
}

/// #7946: **another agent's** incremental cycle must not veto this thread's
/// untraced promotion.
///
/// `PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT` is a process-global armed by
/// whichever thread has a cycle running — deliberately conservative, because on
/// the write barrier's fast path a false positive costs one call that returns.
/// The untraced-promotion veto read it directly, so one agent's cycle turned
/// another agent's promotion policy off, and under `cargo test` "another agent"
/// means "any of the other 2 200 tests":
/// `an_untraced_promotion_indexes_the_objects_it_could_not_prove_live` failed 25
/// runs in 200 with `cycles=0, objects=0` for exactly this reason.
///
/// Both directions, because a veto that never fires is as wrong as one that
/// always does:
///
/// * count armed WITHOUT this thread's `valid_ptrs` pointer — the state another
///   agent's cycle creates — must NOT veto;
/// * this thread's own barrier armed MUST veto, or #7888's stale-mark hazard is
///   back.
#[test]
fn another_agents_incremental_cycle_does_not_veto_this_threads_untraced_promotion() {
    use std::sync::atomic::Ordering;

    let _guard = GcTestIsolationGuard::new();

    /// Restores the count even if an assertion unwinds — leaking an arm would
    /// pin every later test into the conservative arm.
    struct ForeignArm;
    impl ForeignArm {
        fn new() -> Self {
            PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.fetch_add(1, Ordering::Release);
            Self
        }
    }
    impl Drop for ForeignArm {
        fn drop(&mut self) {
            PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.fetch_sub(1, Ordering::Release);
        }
    }

    let veto_before = crate::gc::copying::test_untraced_promotion_instrument_veto();
    assert_eq!(
        veto_before, None,
        "test premise: nothing else may be vetoing before the arm"
    );

    {
        let _foreign = ForeignArm::new();
        // The subject has to be live: if the count were still idle this test
        // would pass having armed nothing.
        assert!(
            !crate::gc::incremental_mark_barrier_globally_idle(),
            "test premise: the global count must read as armed"
        );
        assert_eq!(
            crate::gc::copying::test_untraced_promotion_instrument_veto(),
            None,
            "a cycle on ANOTHER thread must not veto this thread's untraced \
             promotion — its marks cannot reach this thread's nursery"
        );
    }

    // The local direction. `GcTestIsolationGuard` above owns the root registry,
    // so the barrier sees exactly this scope's pointers.
    clear_marks();
    let valid_ptrs = build_valid_pointer_set();
    {
        let _barrier = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        assert_eq!(
            crate::gc::copying::test_untraced_promotion_instrument_veto(),
            Some("incremental_mark_in_progress"),
            "this thread's own incremental cycle MUST veto: an allocate-black \
             birth would carry GC_FLAG_MARKED into old-gen (#7888)"
        );
    }
    clear_marks();

    assert_eq!(
        crate::gc::copying::test_untraced_promotion_instrument_veto(),
        None,
        "and the veto must lift when this thread's cycle ends"
    );
}

// ---------------------------------------------------------------------------
// #11736: a promoting minor ages idle Eden blocks like a recycling one
// ---------------------------------------------------------------------------

/// ★ #11736: promotion takes Eden's occupied blocks and leaves the idle ones
/// behind; those must be counted and released by the same rule as in every
/// other collector, or a promoting minor re-arms the whole-arena trigger a
/// block higher per idle block it kept.
///
/// Prologue: a moving minor empties ten blocks of garbage (all used, count 0),
/// then a budgeted minor finds them idle (count 1). The promoting minor is the
/// second idle collection. Fails on the defect: the promotion reset zeroed every
/// count, so the idle blocks stayed mapped.
#[test]
fn a_promoting_minor_releases_eden_blocks_two_collections_found_idle() {
    std::thread::spawn(|| {
        let _guard = CopyingNurseryTestGuard::new(4);
        let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(crate::arena::old_gen_in_use_bytes()));
        GC_OLD_RECLAIM_PENDING.with(|p| p.set(false));

        let target = crate::arena::arena_total_bytes() + 10 * crate::arena::BLOCK_SIZE;
        while crate::arena::arena_total_bytes() < target {
            let _ = young_leaf();
        }
        trigger_guard.make_arena_trigger_due();
        assert!(super::super::gc_safepoint_moving_minor());
        trigger_guard.make_arena_trigger_due();
        let step = {
            let _legacy = policy::force_legacy_gc_pacing();
            loop {
                let step = gc_runtime_safepoint();
                if step.status != JS_GC_STEP_STATUS_ACTIVE {
                    break step;
                }
            }
        };
        assert_eq!(step.status, JS_GC_STEP_STATUS_COMPLETED);
        let before = crate::arena::arena_total_bytes();

        let _promote = InPlacePromotionTestGuard::enabled(1000);
        let child = young_leaf();
        js_shadow_slot_set(0, ptr_bits(child));
        let trace = collect_minor_trace(GcTriggerKind::Direct);

        // ★ Live subject: the cycle took the promoting path.
        assert!(
            trace.copying_nursery.in_place_promotion
                && trace.copying_nursery.in_place_promoted_blocks > 0,
            "the cycle must have promoted in place"
        );
        assert!(
            crate::arena::arena_total_bytes() + 4 * crate::arena::BLOCK_SIZE <= before,
            "the promoting minor must release the idle Eden blocks (before={before} after={})",
            crate::arena::arena_total_bytes()
        );
    })
    .join()
    .unwrap();
}

#[test]
fn s7b_class_identity_word_survives_a_speculative_promotion_rollback() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::enabled(1000);
    clear_young_survival_for_tests();
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let rollbacks = first_cycle_promotion_rollbacks();
    let proto = crate::object::js_object_alloc(0, 1);
    crate::object::js_object_set_field(proto, 0, crate::JSValue::number(42.0));
    let pid = crate::object::shapes::class_identity_proto_id(190_709);
    crate::object::shapes::write_identity_word(pid, ptr_bits(proto as usize));
    for _ in 0..64 {
        let _ = young_leaf();
    }
    // No carrier or constructor roots this holder. A speculative retag to
    // PromotedYoung must keep the word logged for the evacuation retry.
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(first_cycle_promotion_rollbacks() - rollbacks, 1);
    let moved = (crate::object::shapes::identity_prototype_word(pid) & POINTER_MASK) as usize;
    assert_ne!(moved, proto as usize);
    assert_eq!(
        crate::object::js_object_get_field(moved as *const _, 0).bits(),
        42.0f64.to_bits()
    );
    js_shadow_slot_set(0, 0);
}

/// `count` young strings of `bytes` each, unrooted: churn.
fn young_churn(count: usize, bytes: usize) {
    let payload = vec![b'x'; bytes];
    for _ in 0..count {
        let s = crate::string::js_string_from_bytes(payload.as_ptr(), payload.len() as u32);
        assert!(crate::arena::pointer_in_nursery(s as usize));
    }
}

/// R-PROBE-BOUNDED: root, in shadow slot `slot`, a young chain of twice the
/// bounded probe's cap over the young generation it joins (~5%), so the next
/// promoting minor's probe reaches its cap and the cycle promotes untraced,
/// churn included. The GCFIX4/GCPROMO1 fixtures below promote churn blind as
/// their subject; this keeps that subject on a cohort the rule still promotes
/// on faith (survival above ~27 permille) instead of one it now measures.
fn root_live_share_above_the_probe_cap(slot: u32) {
    let mut head = 0usize;
    let mut bytes = 0usize;
    loop {
        let young = crate::arena::moving_from_space_in_use_bytes();
        if bytes >= 2 * super::super::promote_in_place::bounded_probe_cap_bytes(young) + 4096 {
            break;
        }
        let (obj, fields) = unsafe { alloc_nursery_test_object(1) };
        unsafe {
            fields.write(if head == 0 {
                crate::value::TAG_UNDEFINED
            } else {
                ptr_bits(head)
            });
            bytes += (*header_from_user_ptr(obj as *const u8)).size as usize;
        }
        head = obj as usize;
        js_shadow_slot_set(slot, ptr_bits(head));
    }
}

/// GCFIX4 (gcstress `fragment`): after a fully-live refill the program turns to
/// pure churn. The untraced run may promote blind on the refill's 1000 permille
/// until its budget is spent; the cycle that ends it must trace, find the churn
/// dead, and keep none of it. Before the fix that cycle committed an in-place
/// promotion on the same stale reading, a second garbage nursery.
#[test]
fn churn_after_a_fully_live_refill_promotes_at_most_one_nursery_blind() {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    // The run is one cycle short of its budget: the next untraced cycle spends it.
    seed_untraced_promoted_bytes_for_tests(untraced_promotion_budget_bytes() - 1);
    let untraced_before = untraced_promotion_cycles();

    young_churn(256, 1024);
    root_live_share_above_the_probe_cap(1);
    let old_before = crate::arena::old_gen_in_use_bytes();
    let first = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&first, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        untraced_promotion_cycles(),
        untraced_before + 1,
        "live subject: the first minor after the flip promotes untraced; declined because: {}",
        crate::gc::copying::last_untraced_decline_reason()
    );
    let blind_nursery = first.copying_nursery.promoted_bytes;
    assert!(blind_nursery > 0);
    let old_after_blind = crate::arena::old_gen_in_use_bytes();

    young_churn(256, 1024);
    let second = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&second, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        untraced_promotion_cycles(),
        untraced_before + 1,
        "the minor after the run spent its budget must trace"
    );
    assert!(
        !second.copying_nursery.in_place_promotion,
        "the traced cycle measured the churn dead, so it must not keep a promotion of it"
    );
    assert!(
        super::super::promote_in_place::last_young_survival_permille()
            .is_some_and(|p| p < PROMOTE_SURVIVAL_THRESHOLD_PERMILLE),
        "the trace must have replaced the refill's reading"
    );
    let old_after = crate::arena::old_gen_in_use_bytes();
    assert_eq!(
        old_after, old_after_blind,
        "the traced cycle must add nothing to old-gen"
    );
    assert!(
        old_after.saturating_sub(old_before) <= blind_nursery,
        "the measuring cycle adds nothing: blind garbage is the run's ({} > {blind_nursery})",
        old_after.saturating_sub(old_before)
    );
}

/// GCFIX4: the nursery cap's tenured term must not rise on old bytes no trace
/// vouched for. An untraced promotion of pure garbage grows old-gen occupancy;
/// before the fix the cap followed occupancy, so after a live-to-churn flip
/// every blind promotion was larger than the last (`fragment`: 124 -> 385 MB).
#[test]
fn the_nursery_cap_does_not_rise_on_old_bytes_promoted_blind() {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    let previous_baseline = super::super::policy::test_set_major_pacing_baseline(0);
    let cap_before = super::super::tenuring::scavenge_nursery_cap_effective_bytes();
    let untraced_before = untraced_promotion_cycles();

    // Old bytes well past twice the cap, so a cap that follows occupancy moves.
    let garbage = 3 * cap_before;
    young_churn(garbage / 8192 + 1, 8192);
    root_live_share_above_the_probe_cap(1);
    let old_before = crate::arena::old_gen_in_use_bytes();
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        untraced_promotion_cycles(),
        untraced_before + 1,
        "live subject: the cycle must have promoted untraced; declined because: {}",
        crate::gc::copying::last_untraced_decline_reason()
    );
    assert!(
        crate::arena::old_gen_in_use_bytes().saturating_sub(old_before) >= garbage,
        "the subject: old-gen must have grown by the promoted churn"
    );
    let cap_after = super::super::tenuring::scavenge_nursery_cap_effective_bytes();
    super::super::policy::test_set_major_pacing_baseline(previous_baseline);
    // The ladder half may move on its own reading; the tenured half must not.
    let ladder_after = super::super::tenuring::ladder_nursery_cap_bytes();
    assert!(
        cap_after <= cap_before.max(ladder_after),
        "the cap must read the old bytes known live, not occupancy that includes \
         {garbage} bytes promoted without a trace (cap {cap_before} -> {cap_after}, \
         ladder {ladder_after})"
    );
}

/// GCFIX4: the same flip when the measuring cycle cannot roll back (a young
/// large object is live, as `kept`/`refill`'s backing stores are in gcstress
/// `fragment`). It must evacuate rather than commit an in-place promotion on
/// the stale reading, which kept a second garbage nursery.
#[test]
fn the_cycle_ending_an_untraced_run_evacuates_when_it_cannot_roll_back() {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    seed_untraced_promoted_bytes_for_tests(untraced_promotion_budget_bytes() - 1);
    let untraced_before = untraced_promotion_cycles();

    young_churn(256, 1024);
    root_live_share_above_the_probe_cap(1);
    let first = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&first, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        untraced_promotion_cycles(),
        untraced_before + 1,
        "live subject: the run's last untraced cycle; declined because: {}",
        crate::gc::copying::last_untraced_decline_reason()
    );

    // A young large array, rooted: the measuring cycle's rollback precondition fails.
    let big = crate::array::js_array_alloc(200_000);
    js_shadow_slot_set(0, ptr_bits(big as usize));
    assert!(
        crate::arena::young_large_in_use_bytes() > 0,
        "fixture: a young large object"
    );
    young_churn(256, 1024);
    let old_before = crate::arena::old_gen_in_use_bytes();
    let second = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&second, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(untraced_promotion_cycles(), untraced_before + 1);
    assert!(
        !second.copying_nursery.in_place_promotion,
        "a measuring cycle that cannot roll back must evacuate, not promote the churn"
    );
    assert!(
        super::super::promote_in_place::last_young_survival_permille()
            .is_some_and(|p| p < PROMOTE_SURVIVAL_THRESHOLD_PERMILLE),
        "the evacuation measured the churn dead"
    );
    // The rooted large array may be tenured by this cycle; the churn may not.
    assert!(
        crate::arena::old_gen_in_use_bytes() <= old_before + 200_000 * 8 + 64 * 1024,
        "the churn must not reach old-gen ({} -> {})",
        old_before,
        crate::arena::old_gen_in_use_bytes()
    );
}

/// GCPROMO1 X2 (gcstress `bursts_0ms`): once old-gen's holes can take a whole
/// nursery, a fully-live reading no longer promotes in place, traced or
/// untraced: the minor evacuates into the holes. Below that it still promotes
/// untraced (the live subject, so the test cannot pass on a path that never
/// promotes at all).
#[test]
fn old_holes_that_take_a_whole_nursery_are_filled_by_evacuating_it() {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    let nursery = super::super::tenuring::scavenge_nursery_cap_effective_bytes();
    assert!(nursery > 0);
    assert!(!old_holes_take_a_nursery_with(nursery - 1, nursery));
    assert!(old_holes_take_a_nursery_with(nursery, nursery));

    // Holes one byte short of a nursery: the fully-live reading promotes blind.
    let previous = test_set_old_holes_bytes(Some(nursery - 1));
    let untraced_before = untraced_promotion_cycles();
    young_churn(64, 1024);
    root_live_share_above_the_probe_cap(1);
    let first = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&first, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        untraced_promotion_cycles(),
        untraced_before + 1,
        "live subject: below a nursery of holes the minor promotes untraced; declined because: {}",
        crate::gc::copying::last_untraced_decline_reason()
    );

    // Holes that take a whole nursery: the same reading evacuates.
    test_set_old_holes_bytes(Some(nursery));
    seed_young_survival_for_tests(1000);
    seed_untraced_promoted_bytes_for_tests(0);
    assert!(!crate::gc::should_promote_young_in_place());
    young_churn(64, 1024);
    let second = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&second, true, CopiedMinorFallbackReason::None, false);
    assert!(
        !second.copying_nursery.in_place_promotion,
        "old-gen holes that take a whole nursery must be filled by evacuating it"
    );
    assert_eq!(untraced_promotion_cycles(), untraced_before + 1);
    test_set_old_holes_bytes(previous);
}

// ---------------------------------------------------------------------------
// R-PROBE-BOUNDED: an untraced promotion first marks up to a cap
// ---------------------------------------------------------------------------

use super::super::copying::bounded_probe_sabotage;
use super::super::promote_in_place::{
    bounded_probe_cap_bytes, bounded_probes, bounded_probes_capped, last_bounded_probe_marked_bytes,
};

/// A chain of `count` young one-field objects, each naming the one before,
/// rooted at its head in shadow slot 0. Returns `(head, bytes)`.
fn rooted_young_chain(count: usize) -> (usize, usize) {
    let mut head = 0usize;
    let mut bytes = 0usize;
    for _ in 0..count {
        let (obj, fields) = unsafe { alloc_nursery_test_object(1) };
        unsafe {
            fields.write(if head == 0 {
                crate::value::TAG_UNDEFINED
            } else {
                ptr_bits(head)
            });
            bytes += (*header_from_user_ptr(obj as *const u8)).size as usize;
        }
        head = obj as usize;
        js_shadow_slot_set(0, ptr_bits(head));
    }
    (head, bytes)
}

#[derive(Debug)]
struct LiveCohort {
    capped: u64,
    finished: u64,
    untraced: u64,
    head_kept_in_place_old: bool,
    marked_bytes: usize,
    cap_bytes: usize,
    young_bytes: usize,
}

/// A fully-live nursery on a 1000 permille reading: the probe reaches its cap,
/// rolls back, and the cycle promotes untraced, at the object's address.
fn live_cohort_meets_the_cap(sabotage: u8) -> LiveCohort {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);
    let (head, chain_bytes) = rooted_young_chain(20_000);
    assert!(
        crate::arena::pointer_in_nursery(head),
        "premise: a young cohort"
    );
    let young_bytes = crate::arena::moving_from_space_in_use_bytes();
    assert!(
        chain_bytes * 10 >= young_bytes * 9,
        "premise: the cohort is the young generation ({chain_bytes} of {young_bytes})"
    );
    let (capped, probes, untraced) = (
        bounded_probes_capped(),
        bounded_probes(),
        untraced_promotion_cycles(),
    );
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    let capped = bounded_probes_capped() - capped;
    let result = LiveCohort {
        capped,
        finished: bounded_probes() - probes - capped,
        untraced: untraced_promotion_cycles() - untraced,
        head_kept_in_place_old: (js_shadow_slot_get(0) & POINTER_MASK) as usize == head
            && crate::arena::classify_heap_generation(head) == crate::arena::HeapGeneration::Old,
        marked_bytes: last_bounded_probe_marked_bytes(),
        cap_bytes: bounded_probe_cap_bytes(young_bytes),
        young_bytes,
    };
    js_shadow_slot_set(0, 0);
    result
}

/// R-PROBE-BOUNDED (b): a live cohort reaches the cap after marking ~2.7% of
/// itself, and the cycle promotes it untraced, in place.
#[test]
fn a_live_cohort_reaches_the_probe_cap_and_promotes_untraced() {
    let r = live_cohort_meets_the_cap(0);
    assert_eq!(
        (r.capped, r.finished),
        (1, 0),
        "the probe ran and met its cap: {r:?}"
    );
    assert_eq!(r.untraced, 1, "the retry promoted untraced: {r:?}");
    assert!(
        r.head_kept_in_place_old,
        "promoted in place, not copied: {r:?}"
    );
    assert!(
        r.cap_bytes > 0 && r.cap_bytes * 30 <= r.young_bytes,
        "the cap is ~2.7% of the young generation: {r:?}"
    );
    assert!(
        r.marked_bytes >= r.cap_bytes && r.marked_bytes <= r.cap_bytes + 4096,
        "the probe stopped at its cap, not after a full trace: {r:?}"
    );
}

#[test]
fn sabotaged_uncapped_probe_traces_the_whole_live_cohort() {
    let r = live_cohort_meets_the_cap(bounded_probe_sabotage::UNCAPPED);
    assert_eq!(
        r.untraced, 1,
        "premise: the cohort still promotes untraced: {r:?}"
    );
    assert!(
        r.marked_bytes > r.cap_bytes + 4096,
        "without the cap the probe pays a full trace of the live cohort: the fixture must bite: {r:?}"
    );
}

#[derive(Debug)]
struct DyingAfterLive {
    live_untraced: u64,
    dying_finished: u64,
    dying_untraced: u64,
    dying_in_place: bool,
    reading_after: Option<u64>,
    old_growth: usize,
    churn_bytes: usize,
}

/// R-PROBE-BOUNDED (a): a phase that turns from fully live (1000 permille, the
/// `world` phase of gchostile) to churn. The live nursery promotes untraced
/// after a capped probe; the churn nursery's probe finishes under its cap, so
/// the cohort is measured, the predictor is fed, and the cycle evacuates.
fn dying_cohort_after_a_live_phase(sabotage: u8) -> DyingAfterLive {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);
    rooted_young_chain(20_000);
    let untraced = untraced_promotion_cycles();
    let live = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&live, true, CopiedMinorFallbackReason::None, false);
    let live_untraced = untraced_promotion_cycles() - untraced;
    assert_eq!(
        super::super::promote_in_place::last_young_survival_permille(),
        Some(1000),
        "premise: the live phase leaves the 1000 permille reading"
    );

    const CHURN: usize = 1024;
    young_churn(CHURN, 1024);
    let old_before = crate::arena::old_gen_in_use_bytes();
    let (probes, capped, untraced) = (
        bounded_probes(),
        bounded_probes_capped(),
        untraced_promotion_cycles(),
    );
    let dying = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&dying, true, CopiedMinorFallbackReason::None, false);
    let result = DyingAfterLive {
        live_untraced,
        dying_finished: (bounded_probes() - probes) - (bounded_probes_capped() - capped),
        dying_untraced: untraced_promotion_cycles() - untraced,
        dying_in_place: dying.copying_nursery.in_place_promotion,
        reading_after: super::super::promote_in_place::last_young_survival_permille(),
        old_growth: crate::arena::old_gen_in_use_bytes().saturating_sub(old_before),
        churn_bytes: CHURN * 1024,
    };
    js_shadow_slot_set(0, 0);
    result
}

#[test]
fn a_dying_cohort_after_a_live_phase_is_measured_and_evacuated() {
    let r = dying_cohort_after_a_live_phase(0);
    assert_eq!(
        r.live_untraced, 1,
        "premise: the live phase promoted untraced: {r:?}"
    );
    assert_eq!(
        r.dying_finished, 1,
        "the probe finished under its cap: {r:?}"
    );
    assert_eq!(
        r.dying_untraced, 0,
        "no untraced promotion of the churn: {r:?}"
    );
    assert!(!r.dying_in_place, "the measured churn is evacuated: {r:?}");
    assert!(
        r.reading_after
            .is_some_and(|p| p < PROMOTE_SURVIVAL_THRESHOLD_PERMILLE),
        "the probe fed the predictor: {r:?}"
    );
    assert!(
        r.old_growth < r.churn_bytes / 10,
        "the churn does not reach old-gen: {r:?}"
    );
}

#[test]
fn sabotaged_no_probe_promotes_the_dying_cohort_on_faith() {
    let r = dying_cohort_after_a_live_phase(bounded_probe_sabotage::NO_PROBE);
    assert_eq!(r.live_untraced, 1, "premise: {r:?}");
    assert_eq!(
        r.dying_untraced, 1,
        "without the probe the churn promotes untraced: {r:?}"
    );
    assert!(
        r.old_growth >= r.churn_bytes && r.reading_after == Some(1000),
        "the churn is parked in old-gen and the reading stays stale: the fixture must bite: {r:?}"
    );
}

/// The members of a chain built by [`rooted_young_chain`], head first.
fn chain_members(head: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = head;
    while at != 0 {
        out.push(at);
        let next = unsafe {
            (at as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *const u64
        };
        let bits = unsafe { next.read() };
        at = if bits == crate::value::TAG_UNDEFINED {
            0
        } else {
            (bits & POINTER_MASK) as usize
        };
    }
    out
}

fn user_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

#[derive(Debug)]
struct ProbeMarks {
    capped: u64,
    finished: u64,
    /// Members of the promoted (capped) chain that carry a mark bit after the minor.
    promoted_marked: usize,
    #[allow(dead_code)] // shown by the assertion messages
    chain_len: usize,
    /// The evacuated parent/child of the finished probe that carry a mark bit.
    evacuated_marked: usize,
    /// Fresh young objects, born over the rolled-back nursery, that carry one.
    fresh_young_marked: usize,
    /// After a full: every member of the promoted chain is still a heap object.
    chain_kept_by_full: bool,
    /// After the full: the evacuated child of the finished probe is kept.
    evacuated_child_kept: bool,
}

/// R-PROBE-BOUNDED: neither probe outcome leaves a mark bit behind. A stale bit
/// on a promoted object would make the next full read it as already traced and
/// never scan its children; one on a nursery address would make a later in-place
/// promotion (`mark_promoted_young`) skip the object born there.
///
/// Where the bits go: a capped probe's rollback (`collector.clear_marks()` before
/// `ProbeCapped`) is the only clear its blocks get, because the retry promotes
/// them untraced and they stay old; this is what `KEEP_MARKS` removes. A finished
/// probe's rollback clears them the same way, and the evacuating retry then resets
/// every from-space block (`Block::clear_object_starts` -> `MarkBits::clear_block`),
/// so on that path the rollback's clear is not the last line.
fn probe_marks(sabotage: u8) -> ProbeMarks {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);

    // Capped: a live chain on the 1000 permille reading promotes untraced in place.
    let (head, _) = rooted_young_chain(20_000);
    let (probes, capped) = (bounded_probes(), bounded_probes_capped());
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert!(
        trace.copying_nursery.in_place_promotion,
        "premise: the chain is promoted in place"
    );
    let chain = chain_members(head);
    assert!(
        chain.len() == 20_000 && crate::arena::pointer_in_old_gen(head),
        "premise: the whole chain is old at its address"
    );
    let promoted_marked = chain.iter().filter(|&&a| user_marked(a)).count();
    let capped_now = bounded_probes_capped() - capped;
    assert_eq!(bounded_probes() - probes, 1, "premise: one probe ran");

    // Finished: a small live parent/child beside churn; the probe measures it and
    // the cycle evacuates.
    let (parent, parent_fields) = unsafe { alloc_nursery_test_object(1) };
    let (child, child_fields) = unsafe { alloc_nursery_test_object(1) };
    unsafe {
        child_fields.write(crate::value::TAG_UNDEFINED);
        parent_fields.write(ptr_bits(child as usize));
    }
    js_shadow_slot_set(1, ptr_bits(parent as usize));
    young_churn(1024, 1024);
    let finished_before = bounded_probes() - bounded_probes_capped();
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    assert!(
        !trace.copying_nursery.in_place_promotion,
        "premise: the measured cohort is evacuated"
    );
    let finished = (bounded_probes() - bounded_probes_capped()) - finished_before;
    let parent2 = (js_shadow_slot_get(1) & POINTER_MASK) as usize;
    assert_ne!(parent2, parent as usize, "premise: the parent moved");
    let child2 = chain_members(parent2)[1];
    let evacuated_marked = [parent2, child2]
        .iter()
        .filter(|&&a| user_marked(a))
        .count();
    let fresh: Vec<usize> = (0..4000).map(|_| young_leaf()).collect();
    let fresh_young_marked = fresh.iter().filter(|&&a| user_marked(a)).count();

    // A full: it must trace through every promoted object to its child.
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    let live = crate::gc::mark::heap_objects();
    let chain_kept_by_full = chain.iter().all(|a| live.contains(a));
    let child3 = chain_members((js_shadow_slot_get(1) & POINTER_MASK) as usize)
        .get(1)
        .copied()
        .unwrap_or(0);
    let evacuated_child_kept = child3 != 0 && live.contains(&child3);
    js_shadow_slot_set(0, 0);
    js_shadow_slot_set(1, 0);
    ProbeMarks {
        capped: capped_now,
        finished,
        promoted_marked,
        chain_len: chain.len(),
        evacuated_marked,
        fresh_young_marked,
        chain_kept_by_full,
        evacuated_child_kept,
    }
}

#[test]
fn a_bounded_probe_leaves_no_mark_bit_and_the_next_full_traces_the_promoted_objects() {
    let r = probe_marks(0);
    assert_eq!(
        (r.capped, r.finished),
        (1, 1),
        "premise: one capped and one finished probe: {r:?}"
    );
    assert_eq!(
        r.promoted_marked, 0,
        "no promoted object carries a probe mark: {r:?}"
    );
    assert_eq!(
        r.evacuated_marked, 0,
        "no evacuated survivor carries one: {r:?}"
    );
    assert_eq!(
        r.fresh_young_marked, 0,
        "no young object born after the probes carries one: {r:?}"
    );
    assert!(
        r.chain_kept_by_full,
        "the full traced every promoted object's child: {r:?}"
    );
    assert!(
        r.evacuated_child_kept,
        "the full kept the evacuated child: {r:?}"
    );
}

#[test]
fn sabotaged_probe_rollback_keeping_its_marks_leaves_stale_mark_bits() {
    let r = probe_marks(bounded_probe_sabotage::KEEP_MARKS);
    assert_eq!(r.capped, 1, "premise: {r:?}");
    assert!(
        r.promoted_marked > 0 && !r.chain_kept_by_full,
        "a capped probe whose rollback keeps its marks leaves stale bits on the promoted \
         chain, and the full skips their children: the fixture must bite: {r:?}"
    );
}

// ---------------------------------------------------------------------------
// R-PROBE-DISCARDS: the bounded probe never commits, so it gates on the
// rollback terms only. Young-large objects and young store holders no longer
// stop it; it records and consumes no remembered-set entry.
// ---------------------------------------------------------------------------

const PROBED_NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

/// A young one-field object holding 42.0.
fn young_number() -> usize {
    let (obj, fields) = unsafe { alloc_nursery_test_object(1) };
    unsafe { fields.write(PROBED_NUMBER) };
    obj as usize
}

fn holds_number(addr: usize) -> bool {
    unsafe {
        ((addr as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *const u64)
            .read()
            == PROBED_NUMBER
    }
}

fn young_large_container() -> *mut crate::array::ArrayHeader {
    let elements = (crate::gc::LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES / 8) + 64;
    let arr = crate::array::js_array_alloc(elements as u32);
    assert!(
        crate::arena::is_young_large_owner(arr as usize),
        "premise: a young-large container"
    );
    arr
}

/// The live phase of the dying-cohort fixtures: a fully-live young chain,
/// rooted in shadow slot 0, promotes untraced on the 1000 permille reading.
fn live_phase_promoted_untraced() {
    rooted_young_chain(20_000);
    let untraced = untraced_promotion_cycles();
    let live = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&live, true, CopiedMinorFallbackReason::None, false);
    assert_eq!(
        untraced_promotion_cycles() - untraced,
        1,
        "premise: the live phase promotes untraced"
    );
    assert_eq!(
        super::super::promote_in_place::last_young_survival_permille(),
        Some(1000),
        "premise: the live phase leaves the 1000 permille reading"
    );
}

const KEEP_CHILDREN: u32 = 8;

#[derive(Debug)]
struct YoungLargeDying {
    finished: u64,
    capped: u64,
    in_place: bool,
    /// The old parent's slot names the evacuated `y`, intact, and keeps its bit.
    old_slot_follows_y: bool,
    old_slot_bit: bool,
    /// The rooted young-large container `keep` and every child it holds.
    keep_children_intact: bool,
    /// Young-large bytes before and after the cycle (dying leaves freed).
    young_large_before: usize,
    young_large_after: usize,
}

/// Test 1: a live young-large container `keep` (rooted, holding young
/// children), dying young-large leaves, churn, and an old parent `o` whose
/// remembered slot names a young `y`, after a live phase. The probe runs with
/// young large present, finishes under its cap, and the retry evacuates: `y`
/// moves and `o`'s slot follows it, `keep`'s children are intact, and the
/// leaves are freed.
fn young_large_beside_a_dying_cohort(sabotage: u8) -> YoungLargeDying {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);
    live_phase_promoted_untraced();

    let keep = young_large_container();
    js_shadow_slot_set(1, ptr_bits(keep as usize));
    for i in 0..KEEP_CHILDREN {
        let child = young_number();
        crate::array::js_array_set_f64_extend(keep, i, f64::from_bits(ptr_bits(child)));
    }
    let (o, o_fields) = unsafe { alloc_old_test_object(1) };
    js_shadow_slot_set(2, ptr_bits(o as usize));
    let y = young_number();
    unsafe { *o_fields = ptr_bits(y) };
    js_write_barrier_slot(ptr_bits(o as usize), o_fields as u64, ptr_bits(y));
    assert!(
        crate::arena::remembered_slot_is_set(o_fields as usize),
        "premise: o's slot is remembered"
    );
    for _ in 0..4 {
        let _leaf = young_large_container();
    }
    young_churn(1024, 1024);
    let young_large_before = crate::arena::young_large_in_use_bytes();

    let (probes, capped) = (bounded_probes(), bounded_probes_capped());
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    let capped = bounded_probes_capped() - capped;
    let y_after = (unsafe { *o_fields } & POINTER_MASK) as usize;
    let keep_after =
        (js_shadow_slot_get(1) & POINTER_MASK) as usize as *mut crate::array::ArrayHeader;
    let keep_children_intact = (0..KEEP_CHILDREN).all(|i| {
        let bits = crate::array::js_array_get_f64(keep_after, i).to_bits();
        let child = (bits & POINTER_MASK) as usize;
        crate::arena::pointer_in_nursery(child) && holds_number(child)
    });
    let result = YoungLargeDying {
        finished: bounded_probes() - probes - capped,
        capped,
        in_place: trace.copying_nursery.in_place_promotion,
        old_slot_follows_y: y_after != y
            && crate::arena::pointer_in_nursery(y_after)
            && holds_number(y_after),
        old_slot_bit: crate::arena::remembered_slot_is_set(o_fields as usize),
        keep_children_intact,
        young_large_before,
        young_large_after: crate::arena::young_large_in_use_bytes(),
    };
    unsafe { *o_fields = crate::value::TAG_UNDEFINED };
    for slot in 0..3 {
        js_shadow_slot_set(slot, 0);
    }
    result
}

#[test]
fn a_probe_with_young_large_in_use_measures_the_dying_cohort_and_evacuates() {
    let r = young_large_beside_a_dying_cohort(0);
    assert_eq!(
        (r.finished, r.capped),
        (1, 0),
        "the probe ran with young large present: {r:?}"
    );
    assert!(!r.in_place, "the measured cohort is evacuated: {r:?}");
    assert!(
        r.old_slot_follows_y && r.old_slot_bit,
        "the old slot follows the evacuated `y`: {r:?}"
    );
    assert!(
        r.keep_children_intact,
        "the live container keeps its children: {r:?}"
    );
    assert!(
        r.young_large_after * 2 < r.young_large_before,
        "the dying young-large leaves are freed: {r:?}"
    );
}

/// A probe that consumes the remembered bit leaves the evacuating retry
/// without `o`'s edge to `y`: the old-to-young edge verifier finds it missing
/// (UAF class (a)).
#[test]
#[should_panic(expected = "old-young-edge-verifier failed")]
fn sabotaged_probe_that_consumes_bits_loses_the_old_slots_young_child() {
    young_large_beside_a_dying_cohort(bounded_probe_sabotage::PROBE_REMEMBERS);
}

#[derive(Debug)]
struct CappedWithYoungLarge {
    capped: u64,
    untraced: u64,
    bits_before: usize,
    bits_after: usize,
    old_slot_bit: bool,
}

/// Test 2: a live cohort over the cap with a young-large container in use and
/// an old parent's remembered slot naming a young object. The probe reaches
/// its cap, rolls back, and the untraced retry runs; the remembered-bit
/// population is the same after the cycle as before it (the untraced retry
/// with young large present keeps the set).
fn capped_probe_with_young_large(sabotage: u8) -> CappedWithYoungLarge {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);
    let (o, o_fields) = unsafe { alloc_old_test_object(1) };
    js_shadow_slot_set(2, ptr_bits(o as usize));
    let y = young_number();
    unsafe { *o_fields = ptr_bits(y) };
    js_write_barrier_slot(ptr_bits(o as usize), o_fields as u64, ptr_bits(y));
    let keep = young_large_container();
    js_shadow_slot_set(1, ptr_bits(keep as usize));
    rooted_young_chain(20_000);
    let bits_before = crate::arena::remembered_slot_count();
    assert!(bits_before >= 1, "premise: o's slot is remembered");

    let (capped, untraced) = (bounded_probes_capped(), untraced_promotion_cycles());
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    let result = CappedWithYoungLarge {
        capped: bounded_probes_capped() - capped,
        untraced: untraced_promotion_cycles() - untraced,
        bits_before,
        bits_after: crate::arena::remembered_slot_count(),
        old_slot_bit: crate::arena::remembered_slot_is_set(o_fields as usize),
    };
    unsafe { *o_fields = crate::value::TAG_UNDEFINED };
    for slot in 0..3 {
        js_shadow_slot_set(slot, 0);
    }
    result
}

#[test]
fn a_capped_probe_with_young_large_in_use_leaves_the_remembered_bits_as_they_were() {
    let r = capped_probe_with_young_large(0);
    assert_eq!(
        r.capped, 1,
        "the probe ran with young large present and met its cap: {r:?}"
    );
    assert_eq!(r.untraced, 1, "the retry promoted untraced: {r:?}");
    assert_eq!(
        r.bits_after, r.bits_before,
        "the probe took and recorded nothing: {r:?}"
    );
    assert!(r.old_slot_bit, "o's bit is intact: {r:?}");
}

#[test]
fn sabotaged_remembering_probe_changes_the_remembered_bits() {
    let r = capped_probe_with_young_large(bounded_probe_sabotage::PROBE_REMEMBERS);
    assert_eq!((r.capped, r.untraced), (1, 1), "premise: {r:?}");
    assert!(
        r.bits_after != r.bits_before || !r.old_slot_bit,
        "a probe that remembers consumes o's bit before its rollback: the fixture must bite: {r:?}"
    );
}

#[derive(Debug)]
struct DyingHolder {
    finished: u64,
    untraced: u64,
    in_place: bool,
    holder_flag_after: bool,
}

/// Test 3: a dying Map in the churn after a live phase (no young large). The
/// probe runs with a young store holder present, finishes, and the
/// evacuating retry finalizes the dead holder: no holder is left young.
fn dying_map_after_a_live_phase(sabotage: u8) -> DyingHolder {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);
    live_phase_promoted_untraced();
    let map = crate::map::js_map_alloc(16);
    let mut map = map;
    for i in 0..64 {
        map = crate::map::js_map_set(map, i as f64, i as f64);
    }
    assert!(
        crate::arena::young_owned_stores_may_exist(),
        "premise: a young store holder"
    );
    assert_eq!(
        crate::arena::young_large_in_use_bytes(),
        0,
        "premise: no young large"
    );
    young_churn(1024, 1024);
    let (probes, capped, untraced) = (
        bounded_probes(),
        bounded_probes_capped(),
        untraced_promotion_cycles(),
    );
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    let result = DyingHolder {
        finished: (bounded_probes() - probes) - (bounded_probes_capped() - capped),
        untraced: untraced_promotion_cycles() - untraced,
        in_place: trace.copying_nursery.in_place_promotion,
        holder_flag_after: crate::arena::young_owned_stores_may_exist(),
    };
    js_shadow_slot_set(0, 0);
    result
}

#[test]
fn a_probe_with_a_dying_store_holder_lets_the_retry_finalize_it() {
    let r = dying_map_after_a_live_phase(0);
    assert_eq!(
        r.finished, 1,
        "the probe ran with a young store holder present: {r:?}"
    );
    assert_eq!(r.untraced, 0, "no untraced promotion of the churn: {r:?}");
    assert!(!r.in_place, "the measured cohort is evacuated: {r:?}");
    assert!(
        !r.holder_flag_after,
        "the dead holder was finalized, none is left young: {r:?}"
    );
}

#[test]
fn sabotaged_commit_terms_keep_the_dying_holder_unprobed() {
    let r = dying_map_after_a_live_phase(bounded_probe_sabotage::COMMIT_TERMS);
    assert!(
        r.finished == 0 && r.untraced == 1 && r.holder_flag_after,
        "with the owned-store term the probe does not run and the dead holder is promoted \
         untraced: the fixture must bite: {r:?}"
    );
}

#[derive(Debug)]
struct StringsShape {
    probes: u64,
    keep_intact: bool,
    young_large_after: usize,
    young_large_peak: usize,
}

/// Test 6: the gchostile `strings` shape. After a live phase, a long-lived
/// young-large container `keep` and a live Map stay rooted while each round
/// births dying young-large leaves and churn. Before the rule, `keep` and the
/// Map's stale holder flag vetoed every probe, and the churn promoted
/// untraced until the run was spent.
fn strings_shape(sabotage: u8) -> StringsShape {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);
    live_phase_promoted_untraced();
    let keep = young_large_container();
    js_shadow_slot_set(1, ptr_bits(keep as usize));
    let mut map = crate::map::js_map_alloc(16);
    for i in 0..64 {
        map = crate::map::js_map_set(map, i as f64, i as f64);
    }
    js_shadow_slot_set(2, ptr_bits(map as usize));
    let probes = bounded_probes();
    let mut young_large_peak = 0;
    for round in 0..4u32 {
        let keep =
            (js_shadow_slot_get(1) & POINTER_MASK) as usize as *mut crate::array::ArrayHeader;
        let child = young_number();
        crate::array::js_array_set_f64_extend(keep, round, f64::from_bits(ptr_bits(child)));
        for _ in 0..4 {
            let _leaf = young_large_container();
        }
        young_churn(1024, 1024);
        young_large_peak = young_large_peak.max(crate::arena::young_large_in_use_bytes());
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    }
    let keep = (js_shadow_slot_get(1) & POINTER_MASK) as usize as *mut crate::array::ArrayHeader;
    let keep_intact = (0..4u32).all(|i| {
        let child = (crate::array::js_array_get_f64(keep, i).to_bits() & POINTER_MASK) as usize;
        holds_number(child)
    });
    let result = StringsShape {
        probes: bounded_probes() - probes,
        keep_intact,
        young_large_after: crate::arena::young_large_in_use_bytes(),
        young_large_peak,
    };
    for slot in 0..3 {
        js_shadow_slot_set(slot, 0);
    }
    result
}

#[test]
fn the_strings_shape_probes_past_its_long_lived_young_large_container() {
    let r = strings_shape(0);
    assert!(r.probes >= 1, "the probe runs in the strings shape: {r:?}");
    assert!(
        r.keep_intact,
        "the long-lived container keeps its children: {r:?}"
    );
    assert!(
        r.young_large_after < r.young_large_peak,
        "dying leaves are freed: {r:?}"
    );
}

#[test]
fn sabotaged_commit_terms_never_probe_the_strings_shape() {
    let r = strings_shape(bounded_probe_sabotage::COMMIT_TERMS);
    assert_eq!(
        r.probes, 0,
        "with the commit terms no probe runs: the fixture must bite: {r:?}"
    );
}
