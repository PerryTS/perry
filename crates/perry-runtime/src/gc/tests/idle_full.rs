//! R-PARK-OWED (IDLEFULL1): the full that pays a dropped burst runs at the
//! park instead of synchronously inside the next burst.
//!
//! Shape: a rooted live set sets the large band; a burst of dead 4 MiB buffers
//! one band short of owing a full is allocated and dropped; the program parks.
//! The park must run the pacer's full (not a reducer attempt), pay the debt,
//! and leave the next equal burst owing nothing. The sabotage variant removes
//! the one-period projection and shows the same burst then owes a synchronous
//! full at the next boundary.

use super::super::allocation_pacing::{
    BurstBoundaryGuard, PARK_LEAD_SABOTAGED, burst_boundary, due, test_debt, test_debt_view,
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

/// The burst ends at a boundary; whether it ran a full there.
fn burst_ran_a_full() -> bool {
    let _boundary = BurstBoundaryGuard::enter();
    let owed = burst_boundary();
    let before = gc_collection_count();
    if owed {
        gc_safepoint_moving_minor();
    }
    let ran = gc_collection_count() > before;
    assert_eq!(owed, ran, "an owed full runs at the boundary's safepoint");
    ran
}

/// Red control: the twin below (`PARK_LEAD_SABOTAGED`).
#[test]
fn a_dropped_burst_is_paid_at_the_park_and_the_next_burst_owes_no_full() {
    let fx = Fixture::new();
    burst_and_drop();
    assert!(
        !due(old_pressure(), true),
        "premise: one burst is under the band, nothing is owed at its end: {:?} pressure={}",
        test_debt_view(),
        old_pressure()
    );
    let starts = idle_reclaim_park_owed_starts();
    let attempts = idle_reclaim_attempts();
    let collections = gc_collection_count();
    let old_before = crate::arena::old_gen_in_use_bytes();

    assert_eq!(idle_reclaim_park_hook(2000), ParkVerdict::Resume);
    assert_eq!(idle_reclaim_park_owed_starts(), starts + 1);
    assert_eq!(idle_reclaim_attempts(), attempts, "not a reducer attempt");
    assert_eq!(gc_collection_count(), collections + 1);
    assert!(!gc_budgeted_cycle_active());
    assert!(
        crate::arena::old_gen_in_use_bytes() + 16 * MIB < old_before,
        "the dead burst was freed at the park: before={old_before} after={}",
        crate::arena::old_gen_in_use_bytes()
    );
    assert_eq!(test_debt(), (0, 0), "the full paid the allocation debt");
    fx.keep_intact();

    // The park's full set the growth band's baseline again; keep that separate
    // trigger out of the byte pacer's fixture.
    policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(usize::MAX / 4));
    burst_and_drop();
    assert!(
        test_debt().0 >= BURST_BUFFERS * 4 * MIB,
        "premise: the next burst is debt: {:?}",
        test_debt_view()
    );
    assert!(!burst_ran_a_full(), "debt={:?}", test_debt_view());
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

    burst_and_drop();
    assert!(burst_ran_a_full(), "debt={:?}", test_debt_view());
    fx.keep_intact();
}

/// `(purges, forced purges)` of the process allocator since the last call.
fn allocator_purges() -> (usize, usize) {
    use crate::gc::cycle_malloc_trim as trim;
    let counts = (
        trim::test_mimalloc_purge_count(),
        trim::test_mimalloc_forced_purge_count(),
    );
    trim::reset_test_mimalloc_purge_count();
    counts
}

/// `(post purges, allocator purges)` of one full owed to growth, of the two
/// parks after it, and of a `gc()`.
fn purges_after_a_growth_full(sabotaged: bool) -> [(u64, (usize, usize)); 4] {
    use crate::gc::cycle_malloc_trim as trim;
    let fx = Fixture::new();
    burst_and_drop();
    trim::clear_park_purge_owed_for_test();
    trim::set_test_park_purge_owed_sabotaged(sabotaged);
    trim::reset_test_mimalloc_purge_count();
    let step = |run: &dyn Fn()| {
        let posts = idle_reclaim_post_purges();
        let _ = allocator_purges();
        run();
        (idle_reclaim_post_purges() - posts, allocator_purges())
    };
    let park = || {
        let _ = idle_reclaim_park_hook(2000);
    };
    let collections = gc_collection_count();
    let full = step(&|| {
        policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        assert!(gc_safepoint_moving_minor());
    });
    assert_eq!(gc_collection_count(), collections + 1, "premise: a full");
    let parks = [step(&park), step(&park)];
    assert_eq!(gc_collection_count(), collections + 1, "no park collected");
    let manual = step(&|| js_gc_collect());
    trim::set_test_park_purge_owed_sabotaged(false);
    fx.keep_intact();
    [full, parks[0], parks[1], manual]
}

/// An ordinary full leaves the freed pages to the allocator's delayed purge
/// and owes the forced one to the next park, which pays it once; `gc()` forces
/// it at once. Red controls: the twin below, and `memory_owed = true` in the
/// `MallocTrim` subphase of `gc/cycle.rs`.
#[test]
fn an_ordinary_full_owes_the_next_park_one_forced_purge() {
    let counted = |purges: (usize, usize)| {
        if crate::gc::cycle_malloc_trim::mimalloc_purge_available() {
            purges
        } else {
            (0, 0)
        }
    };
    assert_eq!(
        purges_after_a_growth_full(false),
        [
            (0, counted((1, 0))),
            (1, counted((1, 1))),
            (0, (0, 0)),
            (0, counted((1, 1))),
        ]
    );
}

#[test]
fn sabotaged_completion_owing_nothing_leaves_the_park_without_a_purge() {
    let [_, park, ..] = purges_after_a_growth_full(true);
    assert_eq!(park, (0, (0, 0)));
}
