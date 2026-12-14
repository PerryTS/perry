//! R-PARK-OWED (IDLEFULL1): the full that pays a dropped burst runs at the
//! park, in slices, instead of synchronously inside the next burst.
//!
//! Shape: a rooted live set sets the large band; a burst of dead 4 MiB buffers
//! one band short of owing a full is allocated and dropped; the program parks.
//! The park must open the pacer's budgeted full (not a reducer attempt), finish
//! it in slices, pay the debt, and leave the next equal burst owing nothing.
//! The sabotage variant removes the one-period projection and shows the same
//! burst then owes a synchronous full at the next boundary.

use super::super::allocation_pacing::{
    burst_boundary, due, test_debt, test_debt_view, BurstBoundaryGuard, PARK_LEAD_SABOTAGED,
};
use super::super::idle_reclaim::test_support::*;
use super::super::*;
use super::support::*;

const MIB: usize = 1024 * 1024;
/// The rooted live set: above the 32 MiB floor, so it is the large band.
const LIVE_MIB: usize = 48;
/// Dead 4 MiB buffers per burst: 36 MiB, under the band, so no arm is owed
/// at the end of one burst; two bursts are.
const BURST_BUFFERS: usize = 9;

struct Fixture {
    _isolation: GcTestIsolationGuard,
    _placement: policy::ByteStorePolicyTestGuard,
    _moving: policy::LegacyGcPacingGuard,
    _thresholds: GcTriggerThresholdTestGuard,
    _reducer: IdleReclaimTestGuard,
    frame: u64,
}

impl Fixture {
    fn new() -> Self {
        let isolation = GcTestIsolationGuard::new();
        // Keep byte payloads in the old arena: the burst is old-gen debt.
        let placement = policy::ByteStorePolicyTestGuard::new(usize::MAX);
        let moving = policy::force_moving_gc_pacing();
        let thresholds = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let reducer = IdleReclaimTestGuard::new(0);
        let frame = js_shadow_frame_push(1);
        let keep = crate::buffer::js_buffer_alloc((LIVE_MIB * MIB) as i32, 37);
        js_shadow_slot_set(0, crate::value::JSValue::pointer(keep.cast()).bits());
        // The last full, begun at a boundary so it pays the burst present at
        // its start: live_after_full = the rooted set, debt and the park
        // period start from here.
        {
            let _boundary = BurstBoundaryGuard::enter();
            gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
                GcTriggerKind::Direct,
            ));
        }
        // Its allocator purge is not what these parks measure.
        crate::gc::cycle_malloc_trim::clear_park_purge_owed_for_test();
        // The growth band is a separate trigger (and the full above re-set its
        // baseline); this fixture is the byte pacer.
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
        Self {
            _isolation: isolation,
            _placement: placement,
            _moving: moving,
            _thresholds: thresholds,
            _reducer: reducer,
            frame,
        }
    }

    fn keep_intact(&self) {
        let keep = crate::value::JSValue::from_bits(js_shadow_slot_get(0))
            .as_pointer::<crate::buffer::BufferHeader>();
        assert_eq!(crate::buffer::js_buffer_get(keep, 0), 37);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        PARK_LEAD_SABOTAGED.with(|s| s.set(false));
        js_shadow_frame_pop(self.frame);
    }
}

fn burst_and_drop() {
    for _ in 0..BURST_BUFFERS {
        crate::buffer::js_buffer_alloc((4 * MIB) as i32, 13);
    }
}

fn old_pressure() -> usize {
    policy::old_gen_reclaimable_pressure_bytes().saturating_add(policy::external_side_live_bytes())
}

fn drive_to_completion(budget_ms: u64) {
    for _ in 0..10_000 {
        if !gc_budgeted_cycle_active() {
            return;
        }
        let _ = idle_reclaim_park_hook(budget_ms);
    }
    panic!("the park-owed cycle did not complete");
}

#[test]
fn a_dropped_burst_is_paid_at_the_park_and_the_next_burst_owes_no_full() {
    let fx = Fixture::new();
    burst_and_drop();
    assert!(
        !due(old_pressure(), true),
        "premise: one burst is under the band, nothing is owed at its end: \
         (allocated, large, burst, live_after_full, process)={:?} pressure={}",
        test_debt_view(),
        old_pressure()
    );
    let starts = idle_reclaim_park_owed_starts();
    let attempts = idle_reclaim_attempts();
    let collections = gc_total_collection_count();
    let old_before = crate::arena::old_gen_in_use_bytes();

    assert_eq!(
        idle_reclaim_park_hook(2000),
        ParkVerdict::Resume,
        "the park must open and step the owed-next-period full"
    );
    assert_eq!(idle_reclaim_park_owed_starts(), starts + 1);
    assert_eq!(idle_reclaim_attempts(), attempts, "not a reducer attempt");
    drive_to_completion(2000);
    assert!(
        gc_total_collection_count() > collections,
        "LIVE SUBJECT: the full ran"
    );
    assert!(
        crate::arena::old_gen_in_use_bytes() + 16 * MIB < old_before,
        "the dead burst was swept in the sleep: before={old_before} after={}",
        crate::arena::old_gen_in_use_bytes()
    );
    assert_eq!(
        test_debt(),
        (0, 0),
        "the park's full paid the allocation debt"
    );
    fx.keep_intact();

    // The next burst of the same size: no arm is owed at its boundary, so no
    // synchronous full runs inside it.
    // (The park's full re-set the growth band's baseline; keep that separate
    // trigger out of the byte pacer's fixture again.)
    policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
    burst_and_drop();
    assert!(
        test_debt().0 >= BURST_BUFFERS * 4 * MIB,
        "premise: the next burst is debt: {:?} pending={}",
        test_debt_view(),
        policy::GC_OLD_RECLAIM_PENDING.with(|p| p.get())
    );
    {
        let _boundary = BurstBoundaryGuard::enter();
        assert!(!burst_boundary(), "the next burst owes no full");
        gc_safepoint_moving_minor();
    }
    // Only a full pays allocation debt (a minor preserves it): the burst's
    // debt still standing is the witness that no full ran inside it.
    assert!(
        test_debt().0 >= BURST_BUFFERS * 4 * MIB,
        "no synchronous full inside the next burst: debt={:?}",
        test_debt()
    );
    fx.keep_intact();
}

#[test]
fn sabotage_without_the_projection_the_next_burst_pays_a_synchronous_full() {
    let fx = Fixture::new();
    PARK_LEAD_SABOTAGED.with(|s| s.set(true));
    burst_and_drop();
    let starts = idle_reclaim_park_owed_starts();
    assert!(
        matches!(idle_reclaim_park_hook(2000), ParkVerdict::Park(_)),
        "owed-now only: the park finds nothing owed and sleeps"
    );
    assert_eq!(idle_reclaim_park_owed_starts(), starts);
    assert!(!gc_budgeted_cycle_active());

    burst_and_drop();
    {
        let _boundary = BurstBoundaryGuard::enter();
        assert!(burst_boundary(), "two bursts owe the full");
        assert!(gc_safepoint_moving_minor());
    }
    // TRIGFULL1 v2: the boundary opens the full (rows 1-3) rather than
    // running it synchronously; either way a full is under way inside the burst.
    assert!(
        policy::gc_budgeted_full_cycle_active() || test_debt() == (0, 0),
        "a full opens inside the burst: debt={:?}",
        test_debt()
    );
    fx.keep_intact();
}

#[test]
fn a_burst_boundary_advances_an_open_full_instead_of_draining_it() {
    let fx = Fixture::new();
    // One burst: the park opens the full owed next period ahead (H > 0; an
    // arm owed at H = 0 runs its full synchronously in the park instead,
    // R-PARK-AT-THRESHOLD-IS-SYNC). Leave it open: one single-call slice.
    burst_and_drop();
    assert!(
        !due(old_pressure(), true),
        "premise: one burst owes nothing now, the park opens ahead"
    );
    set_test_slice_us(Some(0));
    set_test_max_slices(Some(1));
    assert_eq!(idle_reclaim_park_hook(2000), ParkVerdict::Resume);
    assert!(gc_budgeted_cycle_active(), "premise: the full is open");
    // Owed now: two more bursts of dead allocation while the full is open.
    // Their allocation points would pay the small full to its end in
    // assists; this test's subject is the boundary, so the bursts run in a
    // suppression window (the assists owed are paid when it closes, after
    // the boundary).
    let window = policy::GcSuppressScope::new();
    burst_and_drop();
    burst_and_drop();
    assert!(
        gc_budgeted_cycle_active(),
        "premise: the full is still open at the boundary"
    );
    assert!(
        due(old_pressure(), true),
        "premise: the boundary owes a full"
    );
    let collections = gc_total_collection_count();
    {
        let _boundary = BurstBoundaryGuard::enter();
        assert!(!burst_boundary(), "the open full is the reclaim being paid");
    }
    assert!(
        gc_budgeted_cycle_active(),
        "the boundary did not drain the open full"
    );
    assert_eq!(gc_total_collection_count(), collections);
    drop(window);
    set_test_max_slices(None);
    set_test_slice_us(None);
    drive_to_completion(2000);
    assert!(gc_total_collection_count() > collections);
    fx.keep_intact();
}

// ---------------------------------------------------------------------------
// R-OPEN-JUDGED: the minor that opens the park's full judges the young-large
// containers, so a dropped burst's container cannot root its burst through
// the snapshot's young-space shade (R-YOUNG-ROOT).
// ---------------------------------------------------------------------------

/// Old children of the dropped container: the burst the park's full must pay.
const BURST_CHILDREN: usize = 20_000;

/// A burst of old objects is held only by a young-large container born after
/// they were promoted (array growth births a new backing at the end of a
/// burst); the burst is dropped and the park opens its full while the
/// young-generation reading admits an untraced promotion. Returns
/// `(burst bytes, bytes the cycle left of them, the opening minor's untraced
/// decline reason, bounded probes the cycle ran)`.
fn dropped_container_at_the_park(sabotaged: bool) -> (usize, usize, &'static str, u64) {
    dropped_container_at_the_park_with(sabotaged, 0)
}

fn dropped_container_at_the_park_with(
    sabotaged: bool,
    probe_sabotage: u8,
) -> (usize, usize, &'static str, u64) {
    std::thread::spawn(move || unsafe {
        let _probe_sabotage =
            super::super::copying::bounded_probe_sabotage::Guard::arm(probe_sabotage);
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _promote = super::super::promote_in_place::InPlacePromotionTestGuard::untraced();

        let old_before = crate::arena::old_gen_in_use_bytes();
        let elements =
            BURST_CHILDREN.max((crate::gc::LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES / 8) + 64);
        let container = crate::array::js_array_alloc(elements as u32);
        for i in 0..BURST_CHILDREN {
            let (child, _) = alloc_old_test_object(2);
            crate::array::js_array_set_f64_extend(
                container,
                i as u32,
                f64::from_bits(ptr_bits(child as usize)),
            );
        }
        let burst = crate::arena::old_gen_in_use_bytes().saturating_sub(old_before);
        assert!(
            crate::arena::is_young_large_owner(container as usize),
            "premise: the container is a young-large owner"
        );
        // The burst is dropped (nothing roots the container). A live young
        // object keeps the opening minor's in-place retag non-empty.
        let (keep, _) = alloc_nursery_test_object(0);
        js_shadow_slot_set(0, ptr_bits(keep as usize));
        assert!(crate::arena::young_large_in_use_bytes() > 0);

        super::super::copying::OPEN_JUDGED_SABOTAGED.with(|s| s.set(sabotaged));
        let probes = super::super::promote_in_place::bounded_probes();
        policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        let why = policy::gc_park_try_start_old_reclaim();
        let probes = super::super::promote_in_place::bounded_probes() - probes;
        super::super::copying::OPEN_JUDGED_SABOTAGED.with(|s| s.set(false));
        assert_eq!(
            why,
            Some("pending"),
            "premise: the park opens the owed full"
        );
        let reason = super::super::copying::last_untraced_decline_reason();
        for _ in 0..64 {
            if !gc_budgeted_cycle_active() {
                break;
            }
            policy::gc_drain_active_budgeted_cycle("test");
        }
        assert!(!gc_budgeted_cycle_active(), "the park's full completes");
        let left = crate::arena::old_gen_in_use_bytes().saturating_sub(old_before);
        js_shadow_slot_set(0, crate::value::TAG_UNDEFINED);
        (burst, left, reason, probes)
    })
    .join()
    .expect("R-OPEN-JUDGED fixture thread must not panic")
}

#[test]
fn the_parks_full_frees_a_burst_held_only_by_a_dropped_young_large_container() {
    let (burst, left, reason, _) = dropped_container_at_the_park(false);
    assert!(
        burst >= BURST_CHILDREN * 16,
        "premise: the burst is old-gen bytes ({burst})"
    );
    assert_eq!(
        reason, "opens a budgeted full with young-large containers (R-OPEN-JUDGED)",
        "the opening minor must decline the untraced promotion for this reason"
    );
    assert!(
        left < burst / 4,
        "the full that pays the burst must free it: {left} of {burst} bytes left"
    );
}

#[test]
fn sabotaged_open_judged_lets_the_dropped_container_keep_its_burst() {
    let (burst, left, reason, _) = dropped_container_at_the_park(true);
    assert_eq!(
        reason, "",
        "premise: sabotaged, the opening minor runs untraced"
    );
    assert!(
        left >= burst * 3 / 4,
        "without the rule the snapshot shades the dead container's children and \
         the full keeps them ({left} of {burst} bytes left): the fixture must bite"
    );
}

/// R-PROBE-DISCARDS test 4: the minor that opens a budgeted full with
/// young-large containers in use runs no bounded probe (the opener term): it
/// is traced anyway (R-OPEN-JUDGED), and an untraced retry would be refused.
#[test]
fn the_opening_minor_with_young_large_runs_no_bounded_probe() {
    let (burst, left, reason, probes) = dropped_container_at_the_park_with(false, 0);
    assert_eq!(
        reason, "opens a budgeted full with young-large containers (R-OPEN-JUDGED)",
        "premise: the opening minor is traced for R-OPEN-JUDGED"
    );
    assert_eq!(probes, 0, "the opener runs no bounded probe");
    assert!(
        left < burst / 4,
        "the full still frees the burst: {left} of {burst}"
    );
}

#[test]
fn sabotaged_opener_term_probes_the_opening_minor() {
    let (_, _, _, probes) = dropped_container_at_the_park_with(
        false,
        super::super::copying::bounded_probe_sabotage::NO_OPENER_TERM,
    );
    assert!(
        probes >= 1,
        "without the opener term the opening minor probes first: the fixture must bite ({probes})"
    );
}

// ---------------------------------------------------------------------------
// R-PARK-DRIVES-OPEN-FULL: the park drives the full it opened ahead to its end
// (no work cap while parked), stops within one slice for a wake, and the
// completion gets the park's trim + purge.
// ---------------------------------------------------------------------------

struct ParkRun {
    verdict: ParkVerdict,
    slices: u64,
    open_after: bool,
    purges: u64,
    yields: u64,
}

/// One burst (owes nothing now, so the park opens the next period's full
/// ahead), then ONE park of 2 s with one stepper call per slice and a pinned
/// clock (the timer deadline never passes). `cap` restores the removed work
/// cap (sabotage) charging each slice that many ms; `wake_after` posts a wake
/// after that many slices of the park.
fn park_with_open_ahead_full(fx: &Fixture, cap: Option<u64>, wake_after: Option<u32>) -> ParkRun {
    let _ = fx;
    burst_and_drop();
    assert!(
        !due(old_pressure(), true),
        "premise: one burst owes nothing now, the park opens ahead"
    );
    assert!(
        !gc_budgeted_cycle_active(),
        "premise: no full open before the park"
    );
    set_test_slice_us(Some(0));
    set_test_park_work_cap(cap);
    set_test_wake_after_slices(wake_after);
    let (slices, purges, yields) = (
        idle_reclaim_slices(),
        idle_reclaim_post_purges(),
        idle_reclaim_yields(),
    );
    let verdict = idle_reclaim_park_hook(2000);
    let run = ParkRun {
        verdict,
        slices: idle_reclaim_slices() - slices,
        open_after: gc_budgeted_cycle_active(),
        purges: idle_reclaim_post_purges() - purges,
        yields: idle_reclaim_yields() - yields,
    };
    set_test_park_work_cap(None);
    set_test_wake_after_slices(None);
    set_test_slice_us(None);
    run
}

#[test]
fn a_park_drives_its_open_full_to_completion_and_purges() {
    let fx = Fixture::new();
    let collections = gc_total_collection_count();
    let run = park_with_open_ahead_full(&fx, None, None);
    assert_eq!(
        run.verdict,
        ParkVerdict::Resume,
        "the park did collector work"
    );
    assert!(!run.open_after, "the full completed inside the one park");
    assert!(
        run.slices > 3,
        "premise: the full needs more slices than the cap allowed ({} slices)",
        run.slices
    );
    assert_eq!(
        run.purges, 1,
        "the park-completed full got the trim + purge"
    );
    assert_eq!(run.yields, 0);
    assert!(gc_total_collection_count() > collections);
    assert_eq!(
        policy::test_open_full_assists(),
        None,
        "no full is left open for the next burst's assists to pay"
    );
    fx.keep_intact();
}

#[test]
fn a_wake_mid_cycle_stops_the_park_within_one_slice_and_leaves_the_full_open() {
    let fx = Fixture::new();
    let run = park_with_open_ahead_full(&fx, None, Some(2));
    assert_eq!(
        run.verdict,
        ParkVerdict::Resume,
        "a pending wake is 'do not park'"
    );
    assert_eq!(run.slices, 2, "the wake was seen before the next slice");
    assert_eq!(run.yields, 1);
    assert!(run.open_after, "the full stays open across the wake");
    assert_eq!(run.purges, 0);
    // The loop consumes the notify; later parks finish the same full.
    crate::event_pump::js_wait_for_event();
    let collections = gc_total_collection_count();
    drive_to_completion(2000);
    assert!(gc_total_collection_count() > collections);
    fx.keep_intact();
}

#[test]
fn sabotaged_work_cap_in_the_park_leaves_the_open_full_open() {
    let fx = Fixture::new();
    // Each slice charged 200 ms of the 500 ms/s cap: three slices, then park.
    let run = park_with_open_ahead_full(&fx, Some(200), None);
    assert!(
        matches!(run.verdict, ParkVerdict::Park(_)),
        "the capped park sleeps: {:?}",
        run.verdict
    );
    assert_eq!(run.slices, 3);
    assert!(run.open_after, "the capped park leaves the full open");
    assert_eq!(run.purges, 0);
    drive_to_completion(2000);
    fx.keep_intact();
}

// ---------------------------------------------------------------------------
// R-COMPLETION-OWES-PURGE: a full completed outside a park (here: opened at a
// safepoint, paid to its end by allocation assists) owes the park's trim +
// forced purge; the next park pays it once.
// ---------------------------------------------------------------------------

/// Returns `(post purges of park 1, of park 2, forced mimalloc purges of park 1)`.
fn assist_completed_full_then_two_parks(sabotaged: bool) -> (u64, u64, usize) {
    let fx = Fixture::new();
    burst_and_drop();
    crate::gc::cycle_malloc_trim::set_test_park_purge_owed_sabotaged(sabotaged);
    crate::gc::cycle_malloc_trim::clear_park_purge_owed_for_test();
    assert!(
        policy::test_open_old_full_at_safepoint(8 * MIB),
        "premise: the safepoint arm opens the full"
    );
    let collections = gc_total_collection_count();
    for _ in 0..1_000_000 {
        if !gc_budgeted_cycle_active() {
            break;
        }
        // One allocation assist's share as the gc-log reports it.
        policy::test_assist_step(16_384);
    }
    assert!(
        !gc_budgeted_cycle_active(),
        "premise: assists completed the full"
    );
    assert!(gc_total_collection_count() > collections);
    crate::gc::cycle_malloc_trim::set_test_park_purge_owed_sabotaged(false);

    crate::gc::cycle_malloc_trim::reset_test_mimalloc_purge_count();
    let purges = idle_reclaim_post_purges();
    let _ = idle_reclaim_park_hook(2000);
    let first = idle_reclaim_post_purges() - purges;
    let forced = crate::gc::cycle_malloc_trim::test_mimalloc_forced_purge_count();
    let purges = idle_reclaim_post_purges();
    let _ = idle_reclaim_park_hook(2000);
    let second = idle_reclaim_post_purges() - purges;
    assert!(
        !gc_budgeted_cycle_active(),
        "premise: the parks opened no full"
    );
    fx.keep_intact();
    (first, second, forced)
}

#[test]
fn a_full_completed_by_assists_owes_the_next_park_one_purge() {
    let (first, second, forced) = assist_completed_full_then_two_parks(false);
    assert_eq!(first, 1, "the first park pays the purge the full owed");
    assert_eq!(second, 0, "paid once: the second park owes nothing");
    if crate::gc::cycle_malloc_trim::mimalloc_purge_available() {
        assert_eq!(forced, 1, "the park's purge is forced");
    }
}

#[test]
fn sabotaged_completion_owing_nothing_leaves_the_park_without_a_purge() {
    let (first, second, forced) = assist_completed_full_then_two_parks(true);
    assert_eq!(first, 0, "no owed flag: the park purges nothing");
    assert_eq!(second, 0);
    assert_eq!(forced, 0);
}
