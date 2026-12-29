//! The triggers of the old reclaim: an arm at its threshold and an escalated
//! young collection run the synchronous full. What a cycle that stays open
//! owes the program is tested with the full marker (`cmark_*`).

use super::super::*;
use super::support::*;

mod refill;

fn budgeted_phase() -> u32 {
    let mut out = JsGcStepResult::default();
    js_gc_step_status(&mut out);
    out.phase
}

fn budgeted_step() {
    let mut out = JsGcStepResult::default();
    js_gc_step_work_units(1, &mut out);
}

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

fn minors_in_cycle() -> u64 {
    super::super::minor_in_cycle::MINORS_IN_CYCLE.with(std::cell::Cell::get)
}

/// An old reclaim that is owed (`pending`), or due because the old bytes grew
/// by the whole band, runs to its end inside the precise safepoint that finds
/// it. Red control: return true from the `OldReclaim` arm of
/// `gc_safepoint_moving_minor_collect` without the collection.
#[test]
fn an_arm_at_its_threshold_runs_the_synchronous_full_at_the_safepoint() {
    for pending in [true, false] {
        std::thread::spawn(move || {
            let _copying = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _pacing = policy::force_moving_gc_pacing();
            let _scan = ConservativeScanDisabledGuard::new();
            reset_global_roots();
            let _roots = ShadowAndGlobalRootResetGuard;
            let baseline = policy::old_gen_reclaimable_pressure_bytes();
            let band = policy::old_reclaim_open_bytes(baseline);
            assert!(
                band < 128 * MIB,
                "premise: below the byte-pacing arm ({band})"
            );
            // Not due while the cells are planted.
            policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|c| c.set(usize::MAX / 4));
            let mut planted = Vec::new();
            for _ in 0..(band / (32 * 1024) + 1) {
                planted
                    .push(crate::arena::arena_alloc_gc_old(32 * 1024, 8, GC_TYPE_STRING) as usize);
            }
            policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES
                .with(|c| c.set(if pending { usize::MAX / 4 } else { baseline }));
            policy::GC_OLD_RECLAIM_PENDING.with(|c| c.set(pending));

            let before = gc_collection_count();
            assert!(gc_safepoint_moving_minor());
            assert_eq!(gc_collection_count(), before + 1, "pending: {pending}");
            assert!(!gc_budgeted_cycle_active());
            assert!(!policy::GC_OLD_RECLAIM_PENDING.with(|c| c.get()));
            assert!(
                planted.iter().all(|&cell| cell_generation(cell).is_none()),
                "pending: {pending}: a full frees dead old cells"
            );
        })
        .join()
        .expect("at-threshold fixture thread must not panic");
    }
}

#[derive(Debug)]
struct Escalated {
    /// The old-reclaim band's headroom when the minor escalated (not the arm
    /// that owes the full).
    band_headroom: usize,
    /// A budgeted cycle was open after the minor.
    active: bool,
    /// Bytes freed by the collection, and the unreachable old bytes planted.
    #[allow(dead_code)] // shown by the assertion messages
    freed: u64,
    planted: u64,
    /// The old reading before and after it.
    old_before: usize,
    old_after: usize,
}

/// Unreachable old cells, the growth arm at its threshold and the old-reclaim
/// band far below its own, then one minor that may escalate.
fn escalated_minor(sabotaged: bool) -> Escalated {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let mut planted = 0u64;
        for _ in 0..(4 * 2 * MIB / 64) {
            let user = crate::arena::arena_alloc_gc_old(56, 8, GC_TYPE_STRING) as usize;
            planted += u64::from((*header_from_user_ptr(user as *const u8)).size);
        }
        let old_before = policy::old_gen_reclaimable_pressure_bytes();
        let band_reading = old_before + policy::external_side_old_reclaim_pressure_bytes();
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|b| b.set(band_reading));
        policy::test_reset_major_pacing_backoff();
        policy::test_set_major_pacing_baseline(0);
        policy::test_set_collection_post_in_use_bytes(policy::major_pacing_config().0);
        use policy::budgeted_test as sw;
        sw::ESCALATION_OPENS_SABOTAGED.with(|s| s.set(sabotaged));
        let step = policy::GC_STEP_BYTES.with(|c| c.replace(usize::MAX / 4));
        let freed_before = GC_STATS.with(|stats| stats.borrow().total_freed_bytes);
        let _ =
            gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
        let out = Escalated {
            band_headroom: policy::gc_old_reclaim_growth_band_bytes(band_reading),
            active: gc_budgeted_cycle_active(),
            freed: GC_STATS.with(|stats| stats.borrow().total_freed_bytes) - freed_before,
            planted,
            old_before,
            old_after: policy::old_gen_reclaimable_pressure_bytes(),
        };
        sw::ESCALATION_OPENS_SABOTAGED.with(|s| s.set(false));
        for _ in 0..1_000_000 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            budgeted_step();
        }
        policy::GC_STEP_BYTES.with(|c| c.set(step));
        out
    })
    .join()
    .expect("escalated-minor fixture thread must not panic")
}

#[test]
fn an_escalated_minor_runs_the_synchronous_full() {
    let e = escalated_minor(false);
    assert!(
        e.band_headroom > 0,
        "premise: the band has headroom, the growth arm none: {e:?}"
    );
    assert!(
        !e.active,
        "the arm is at its threshold: no budgeted full: {e:?}"
    );
    assert!(
        e.old_after as u64 + e.planted <= e.old_before as u64,
        "the dead old bytes are free when the minor returns: {e:?}"
    );
}

#[test]
fn sabotaged_escalation_open_holds_the_dead_bytes_past_the_minor() {
    let e = escalated_minor(true);
    assert!(
        e.active && e.old_after >= e.old_before,
        "a full opened with the band's headroom: the fixture must bite: {e:?}"
    );
}

const MIB: usize = 1024 * 1024;

// ---------------------------------------------------------------------------
// R-LIMIT-COUNTS-PROMOTION (TRIGFULL1 M1): the limit ask before a minor beside
// an open full reads `R + P`, P = what that minor can promote. A young set
// whose promotion passes the goal drains the full first; the minor then runs
// with no full open and its promotion is not kept by that full.
