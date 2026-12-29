use super::*;

const MB: usize = 1024 * 1024;

// Existing cases describe completed Eden windows. Early survivor-driven
// collections exercise the explicit fourth input below.
fn retune_after_scavenge(eden_live: usize, copied: usize, first_round: usize) {
    super::retune_after_scavenge(eden_live, copied, first_round, true);
}

/// #7929: the constant band must buy a CONSTANT NUMBER OF OBJECTS.
///
/// The discriminating quantity is deliberately `band / mean` (the object
/// budget), not "the band changed". A test that only asserted the band
/// moved would pass under any scaling at all — including one that made the
/// mismatch worse. Only a band proportional to the mean holds this ratio
/// fixed, and the final assertion shows the *un*-denominated band does not:
/// without the term this test cannot pass.
#[test]
fn constant_band_buys_a_constant_object_count() {
    reset_for_test();
    let base = gc_scavenge_nursery_cap_bytes();
    let band_of = |mean: usize| base * nursery_cap_object_scale_permille(mean) / 1000;

    // The two representations #7928 moved between.
    let reference = NURSERY_CAP_REFERENCE_OBJECT_BYTES; // 72 B
    let shrunk = 56; // #7928's two-field literal
    let objects_at_reference = band_of(reference) / reference;
    let objects_at_shrunk = band_of(shrunk) / shrunk;
    let drift = objects_at_reference.abs_diff(objects_at_shrunk) * 1000 / objects_at_reference;
    assert!(
        drift <= 5,
        "object budget must be representation-invariant: {objects_at_reference} objects at \
             {reference} B vs {objects_at_shrunk} at {shrunk} B ({drift} permille drift)"
    );

    // The band this replaces does NOT hold the ratio: 72 -> 56 is exactly
    // the 1.286x the issue measured. This is the sabotage arm inline — it
    // is what the assertion above is distinguishing itself from.
    let undenominated = base / shrunk * 1000 / (base / reference);
    assert!(
        undenominated >= 1250,
        "a byte-denominated band must inflate the object budget by ~72/56; measured \
             {undenominated} permille — if this is 1000 the two arms are the same and the \
             assertion above proves nothing"
    );
    reset_for_test();
}

/// The clamp is one-sided, and each endpoint is a named failure it exists
/// to prevent.
#[test]
fn object_scale_clamps_are_one_sided() {
    // No measurement yet: exactly today's band.
    assert_eq!(nursery_cap_object_scale_permille(0), 1000);
    // The calibration anchor is a no-op by construction.
    assert_eq!(
        nursery_cap_object_scale_permille(NURSERY_CAP_REFERENCE_OBJECT_BYTES),
        1000
    );
    // Shrunk representations scale proportionally.
    assert_eq!(nursery_cap_object_scale_permille(56), 777);
    assert_eq!(nursery_cap_object_scale_permille(54), 750);
    // Larger-than-reference is NOT scaled up: retain_wide (104 B) keeps
    // the band it has today...
    assert_eq!(nursery_cap_object_scale_permille(104), 1000);
    // ...and push_num's 3600 B array-dominated mean — the documented
    // #7929 blocker — cannot explode the cap ~50x.
    assert_eq!(nursery_cap_object_scale_permille(3600), 1000);
    // The floor bounds how far a small-survivor workload pulls the band
    // down (tree_wide measures 32.8 B; unclamped that is 456 permille).
    assert_eq!(nursery_cap_object_scale_permille(32), 500);
    assert_eq!(nursery_cap_object_scale_permille(8), 500);
}

/// The census is the only writer, and a cycle that moved nothing must not
/// be read as "mean size zero" — `tree`/`cycles` move single digits of
/// objects per minor and skip cycles entirely.
#[test]
fn census_carries_forward_across_a_cycle_that_moved_nothing() {
    reset_for_test();
    // #11549: a fresh thread paces at the ladder's floor, a quarter of the
    // base, and the object denomination scales that.
    let base = nursery_cap_floor_bytes();
    assert_eq!(
        ladder_nursery_cap_bytes(),
        base,
        "unmeasured process must pace exactly as the pre-#7929 collector did"
    );

    note_surviving_object_census(56 * 1000, 1000);
    let after_measurement = ladder_nursery_cap_bytes();
    assert_eq!(after_measurement, base * 777 / 1000);

    note_surviving_object_census(0, 0);
    note_surviving_object_census(4096, 0);
    assert_eq!(
        ladder_nursery_cap_bytes(),
        after_measurement,
        "a cycle with no moved objects is a missing measurement, not a zero one"
    );
    reset_for_test();
    assert_eq!(ladder_nursery_cap_bytes(), base);
}

#[test]
fn target_formula_matches_projected_occupancy() {
    // Largest S with (S-1) * influx <= desired.
    assert_eq!(compute_target_survivals(0, MB), 4);
    assert_eq!(compute_target_survivals(20 * 1024, MB), 4); // churn-like
    assert_eq!(compute_target_survivals(MB / 3 - 1, MB), 4);
    assert_eq!(compute_target_survivals(MB / 2, MB), 3);
    assert_eq!(compute_target_survivals(MB, MB), 2);
    assert_eq!(compute_target_survivals(MB + MB / 20, MB), 1); // tree-like
    assert_eq!(compute_target_survivals(16 * MB, MB), 1); // retain-like
}

#[test]
fn cap_scale_grows_on_heavy_influx_and_shrinks_when_quiet() {
    reset_for_test();
    // #11549: a fresh thread starts at the floor, a quarter of the base.
    let floor = nursery_cap_floor_bytes();
    let base = gc_scavenge_nursery_cap_bytes();
    assert_eq!(floor, base / 4);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    // Influx above 4% of the cap: one debounce cycle, then a ×2 step.
    retune_after_scavenge(floor / 15, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    retune_after_scavenge(floor / 15, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor * 2);
    // Growth halves the observed ratio into the dead band: stable.
    retune_after_scavenge(floor / 15, 0, 0);
    retune_after_scavenge(floor / 15, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor * 2);
    // A heavier influx takes every step the one-step rule would take in a
    // row, in ONE debounced move. 7% of the base is above 4% of 8 MB and
    // of 16 MB but below 4% of 32 MB, so the move lands at 32 MB — where
    // one-step moves would have settled — and not at the ceiling.
    retune_after_scavenge(base * 7 / 100, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor * 2);
    retune_after_scavenge(base * 7 / 100, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), base * 2);
    // Heavier still reaches the ×4-of-base ceiling and stops there.
    for _ in 0..4 {
        retune_after_scavenge(base, 0, 0);
    }
    assert_eq!(scavenge_nursery_cap_effective_bytes(), base * 4);
    // A quiet reading walks back down in one debounced move, as far as
    // the reading stays under 1% of each level: 0.6% of 64 MB is 1.2% of
    // 32 MB, so this move is a single step.
    let reading = base * 4 * 6 / 1000;
    retune_after_scavenge(reading, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), base * 4);
    retune_after_scavenge(reading, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), base * 2);
    // A dead-quiet reading goes all the way to the floor, never below.
    for _ in 0..2 {
        retune_after_scavenge(0, 0, 0);
    }
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    for _ in 0..4 {
        retune_after_scavenge(0, 0, 0);
    }
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    reset_for_test();
}

/// EK (2026-10-23): a sawtooth influx is judged by its phase mean, not by
/// where on the tooth the minors land. The readings follow AWFY Storage's
/// at 8 MB: each tooth climbs past 4% for two minors and drops below 1% for
/// two, and its mean is inside the band, so the ladder must hold in both
/// directions.
#[test]
fn a_sawtooth_influx_is_judged_by_its_phase_mean() {
    reset_for_test();
    let floor = nursery_cap_floor_bytes();
    let two = floor * 2;
    // Leave the floor on a steady 6% so the test starts at 8 MB.
    retune_after_scavenge(floor * 6 / 100, 0, 0);
    retune_after_scavenge(floor * 6 / 100, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), two);
    let tooth = [
        two * 2 / 100,
        two * 25 / 1000,
        two * 3 / 100,
        two * 35 / 1000,
        two * 39 / 1000,
        two * 44 / 1000,
        two * 48 / 1000,
        two / 200,
        two / 150,
        two * 15 / 1000,
    ];
    // The tip and the trough really are two readings beyond each edge: the
    // per-reading rule alone would grow at one and shrink at the other.
    assert!(tooth[5] > two / 25 && tooth[6] > two / 25 && tooth[4] < two / 25);
    assert!(tooth[7] < two / 100 && tooth[8] < two / 100 && tooth[9] > two / 100);
    for _ in 0..6 {
        for &reading in &tooth {
            retune_after_scavenge(reading, 0, 0);
            assert_eq!(scavenge_nursery_cap_effective_bytes(), two);
        }
    }
    reset_for_test();
}

/// EK (2026-10-23): a reading on the far side of the band from the phase
/// mean starts a new phase, so a long quiet phase does not delay the
/// response to a heavy one: two heavy readings still move the ladder.
#[test]
fn a_heavy_phase_after_a_long_quiet_one_moves_after_two_readings() {
    reset_for_test();
    let floor = nursery_cap_floor_bytes();
    for _ in 0..64 {
        retune_after_scavenge(floor / 1000, 0, 0);
    }
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    retune_after_scavenge(floor * 6 / 100, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    retune_after_scavenge(floor * 6 / 100, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor * 2);
    // And back: at 8 MB, a quiet phase after the heavy one shrinks after
    // two quiet readings.
    for _ in 0..2 {
        retune_after_scavenge(floor * 3 / 100, 0, 0);
    }
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor * 2);
    retune_after_scavenge(0, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor * 2);
    retune_after_scavenge(0, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    reset_for_test();
}

/// EK (2026-10-23): one heavy cycle — a startup cohort — moves nothing
/// even while it holds the phase mean past the edge: the readings after
/// it alternate around 4% and are never above it twice in a row.
#[test]
fn a_startup_cohort_alone_does_not_leave_the_floor() {
    reset_for_test();
    let floor = nursery_cap_floor_bytes();
    retune_after_scavenge(floor / 4, 0, 0);
    for _ in 0..8 {
        retune_after_scavenge(floor * 3 / 100, 0, 0);
        retune_after_scavenge(floor * 5 / 100, 0, 0);
        assert_eq!(scavenge_nursery_cap_effective_bytes(), floor);
    }
    reset_for_test();
}

/// EK (2026-10-23): a move lands where the current reading and the mean
/// both put it. A startup cohort keeps the mean high; the landing may not
/// follow it past what the reading justifies (AWFY Json/CD went from the
/// floor straight to 16 MB that way).
#[test]
fn a_startup_cohort_does_not_carry_the_landing() {
    reset_for_test();
    let floor = nursery_cap_floor_bytes();
    // 40% then 6% of the floor: the mean (23%) is above 4% of 16 MB, the
    // reading (6%) only above 4% of the floor.
    retune_after_scavenge(floor * 40 / 100, 0, 0);
    retune_after_scavenge(floor * 6 / 100, 0, 0);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor * 2);
    reset_for_test();
}

// GCL (2026-10-23): the whole-cycle rule (T2). These drive the ladder with
// byte readings stated as percentages of the current level's band edge
// (the design states them at a 2/4 grow edge G = 400 000 B). "Dead"
// readings follow a copied cohort none of which survived its first round.
const COHORT: usize = 64 * 1024;

fn cap_scale() -> u8 {
    NURSERY_CAP_SCALE.with(TriggerInput::get)
}

fn pct(edge: usize, percent: usize) -> usize {
    edge * percent / 100
}

fn dead(reading: usize) {
    retune_after_scavenge(reading, COHORT, 0);
}

/// Climb from the floor to `scale` on unfollowed readings (3% of the
/// target level's cap, above 4% of every level below it), the last of
/// which copies a cohort when `seed` is set, so the first reading of the
/// test is followed.
fn start_at(scale: u8, seed: bool) {
    reset_for_test();
    let reading = nursery_cap_floor_bytes() * scale as usize * 3 / 100;
    retune_after_scavenge(reading, 0, 0);
    retune_after_scavenge(reading, if seed { COHORT } else { 0 }, 0);
    assert_eq!(cap_scale(), scale);
}

/// The current level's grow edge (4% of its cap) and shrink edge (1%).
fn grow_edge() -> usize {
    scavenge_nursery_cap_effective_bytes() / 25
}

fn shrink_edge() -> usize {
    scavenge_nursery_cap_effective_bytes() / 100
}

/// Feed dead readings (percent of the edge at the start) and assert the
/// scale after each one.
fn dead_trail(edge: usize, percents: &[usize], scales: &[u8]) {
    assert_eq!(percents.len(), scales.len());
    for (k, (&percent, &scale)) in percents.iter().zip(scales).enumerate() {
        dead(pct(edge, percent));
        assert_eq!(cap_scale(), scale, "after reading {}", k + 1);
    }
}

/// Storage's beat: a run of dead readings that rises through the grow
/// edge and wraps. Its rising half holds a phase mean beyond the edge for
/// two readings in a row (plain EK21 grows at reading 3), but the whole
/// cycle's level is inside the band.
#[test]
fn a_drifting_beat_with_dead_cohorts_is_not_a_level() {
    start_at(2, true);
    let g = grow_edge();
    dead_trail(g, &[90, 105, 120, 30, 90, 105, 120, 30], &[2; 8]);
    reset_for_test();
}

/// The same rise with 10% of each cohort surviving is a structure
/// accumulating, so it is a level and grows as under EK21.
#[test]
fn a_rising_run_whose_cohorts_survive_still_grows() {
    start_at(2, true);
    let g = grow_edge();
    retune_after_scavenge(pct(g, 90), COHORT, COHORT / 10);
    retune_after_scavenge(pct(g, 105), COHORT, COHORT / 10);
    assert_eq!(cap_scale(), 2);
    retune_after_scavenge(pct(g, 120), COHORT, COHORT / 10);
    assert!(cap_scale() > 2);
    reset_for_test();
}

/// A flat heavy phase of dead cohorts is a cycle of one reading: the
/// third reading is its first boundary and the fourth closes it. Only a
/// whole cycle is a level (GCL T2), so it grows at the fourth reading,
/// not at EK21's second.
#[test]
fn a_flat_heavy_phase_of_dead_cohorts_grows_after_one_whole_cycle() {
    start_at(2, true);
    let g = grow_edge();
    for _ in 0..3 {
        dead(pct(g, 105));
        assert_eq!(cap_scale(), 2);
    }
    dead(pct(g, 105));
    assert!(cap_scale() > 2);
    reset_for_test();
}

/// The mirror of the beat: a run of dead readings falling through the
/// shrink edge holds the level; plain EK21 shrinks at reading 3.
#[test]
fn a_falling_run_of_dead_cohorts_does_not_shrink() {
    start_at(4, true);
    let s = shrink_edge();
    dead_trail(s, &[110, 95, 80, 300, 110, 95, 80, 300], &[4; 8]);
    reset_for_test();
}

/// A reading whose previous cohort was not copied measured no lifetime:
/// it is not a death, so the phase is EK21's and the rise grows.
#[test]
fn an_unfollowed_cohort_is_not_a_death() {
    start_at(2, false);
    let g = grow_edge();
    retune_after_scavenge(pct(g, 90), 0, 0);
    retune_after_scavenge(pct(g, 105), 0, 0);
    assert_eq!(cap_scale(), 2);
    retune_after_scavenge(pct(g, 120), 0, 0);
    assert!(cap_scale() > 2);
    reset_for_test();
}

/// A move starts a new phase: the cycles measured at 2/4 are not the
/// level at 4/4. Carried over, they would hold the 4/4 grow.
#[test]
fn the_whole_cycles_start_fresh_at_a_move() {
    start_at(2, true);
    let g = grow_edge();
    dead_trail(g, &[112, 125, 112, 125, 112], &[2, 2, 2, 2, 4]);
    let g = grow_edge();
    dead_trail(g, &[112, 125, 112, 125, 112], &[4, 4, 4, 4, 8]);
    reset_for_test();
}

/// Storage at 1/4 (GCL9): a sawtooth whose trough lies below the shrink
/// edge and whose whole cycle's mean is beyond the grow edge. The far-side
/// restart at each wrap does not cut the cycle, so the phase grows once a
/// whole cycle has closed (T1 held it at every wrap; EK21 grows at
/// reading 5 on the first rising half).
#[test]
fn a_sawtooth_crossing_the_far_edge_grows_on_its_whole_cycle_mean() {
    start_at(2, true);
    let g = grow_edge();
    assert!(pct(g, 20) < shrink_edge());
    let tooth = [20, 62, 105, 148, 190];
    let percents: Vec<usize> = tooth.iter().cycle().take(14).copied().collect();
    let mut scales = [2u8; 14];
    scales[13] = 4;
    dead_trail(g, &percents, &scales);
    reset_for_test();
}

/// Storage at 2/4 (GCL9): the wrap after a heavy half restarts EK21's
/// mean, and the two trough readings that follow are a fragment of the
/// cycle, not its level. T1 and EK21 shrink at reading 5.
#[test]
fn a_trough_fragment_does_not_shrink() {
    start_at(2, true);
    let g = grow_edge();
    assert!(pct(g, 10) < shrink_edge());
    dead_trail(g, &[95, 105, 115, 1, 10], &[2; 5]);
    reset_for_test();
}

/// A phase that starts on a cycle's heavy half: the readings before the
/// first boundary are a fragment (EK21 grows at reading 2), and the first
/// whole cycle is inside the band.
#[test]
fn a_phase_that_starts_mid_cycle_waits_for_its_first_whole_one() {
    start_at(2, true);
    let g = grow_edge();
    dead_trail(g, &[105, 120, 30, 90, 105, 120, 30], &[2; 7]);
    reset_for_test();
}

/// The boundaries compare bytes. The cap a reading is judged against
/// moves between readings with the object census; a flat run of bytes
/// whose share of a growing cap falls once still closes its cycle at the
/// fourth reading.
#[test]
fn a_growing_cap_does_not_move_a_cycle_boundary() {
    start_at(2, true);
    note_surviving_object_census(60 * 1000, 1000);
    let g1 = grow_edge();
    let reading = pct(g1, 110);
    dead(reading);
    note_surviving_object_census(63 * 1000, 1000);
    let g2 = grow_edge();
    // The shape: the same bytes, beyond the new edge, a smaller share.
    assert!(g2 > g1 && reading > g2);
    for _ in 0..2 {
        dead(reading);
        assert_eq!(cap_scale(), 2);
    }
    dead(reading);
    assert!(cap_scale() > 2);
    reset_for_test();
}

/// #11549: a ladder move lands where one-step moves would settle, so a
/// steady influx reaches the same size it always did — and never
/// oscillates. Checked exhaustively over influxes from the floor's dead
/// band to far above the ceiling's.
#[test]
fn multi_step_moves_land_in_the_dead_band_and_hold() {
    let base = gc_scavenge_nursery_cap_bytes();
    let floor = nursery_cap_floor_bytes();
    for permille_of_base in (0..=2000).step_by(7) {
        reset_for_test();
        let influx = base * permille_of_base / 1000;
        for _ in 0..4 {
            retune_after_scavenge(influx, 0, 0);
        }
        let settled = scavenge_nursery_cap_effective_bytes();
        assert!(settled >= floor && settled <= base * 4);
        // In the dead band, unless pinned at an end of the ladder.
        assert!(
            influx <= settled / 25 || settled == base * 4,
            "influx {influx} still above 4% of the {settled} cap it settled at"
        );
        assert!(
            influx >= settled / 100 || settled == floor,
            "influx {influx} still below 1% of the {settled} cap it settled at"
        );
        // The smallest such level: one step down would be above 4%.
        assert!(
            settled == floor || influx > settled / 2 / 25,
            "influx {influx} overshot: {settled} is bigger than the one-step rule settles at"
        );
        // Fixed point: many more cycles of the same influx move nothing.
        for _ in 0..8 {
            retune_after_scavenge(influx, 0, 0);
            assert_eq!(scavenge_nursery_cap_effective_bytes(), settled);
        }
    }
    reset_for_test();
}

// ── The cap does not grow with old-gen (MINORPAUSE1) ─────────────
//
// #7596 made the cap `max(influx_driven, tenured / 2)`. A minor copies or
// promotes up to one cap of live young bytes, so that term made a fully live
// minor cost half of old-gen (gcstress bursts: 310 ms at 410 MB old-gen).
// The cap is the ladder alone; a large known-live old-gen must not move it.

#[test]
fn nursery_cap_does_not_grow_with_old_gen() {
    reset_for_test();
    let base = gc_scavenge_nursery_cap_bytes();
    let ladder = ladder_nursery_cap_bytes();
    let previous =
        crate::gc::policy::GC_LAST_FULL_OLD_IN_USE_BYTES.with(|bytes| bytes.replace(512 * MB));
    let cap = scavenge_nursery_cap_effective_bytes();
    crate::gc::policy::GC_LAST_FULL_OLD_IN_USE_BYTES.with(|bytes| bytes.set(previous));
    assert_eq!(
        cap, ladder,
        "512 MB of known-live old-gen must not raise the cap"
    );
    assert!(cap <= base * 4, "the ladder ceiling bounds a minor's work");
    reset_for_test();
}

// ── #7598's mark-sweep seed ─────────────────────────────────────────
//
// The lock above cannot engage before the SECOND copying minor. These
// exercise the seed that reads the same proof off a completed mark-sweep,
// one collection earlier.

#[test]
fn sweep_seed_rule_is_a_pure_function_of_the_census() {
    // Table over the policy itself, with no heap state involved (#7024: a
    // test whose subject never ran).
    let d = 1024 * 1024;
    // Both conditions met.
    assert!(full_seed_promotes_on_first_copy(4 * d, d / 10, d));
    // Exactly at the 90% survival boundary: 9 live, 1 dead.
    assert!(full_seed_promotes_on_first_copy(9 * d, d, d));
    // One byte under it.
    assert!(!full_seed_promotes_on_first_copy(9 * d - 1, d + 1, d));
    // Occupancy says the cohort fits the survivor space.
    assert!(!full_seed_promotes_on_first_copy(d / 2, 0, d));
    // An empty census decides nothing (and must not divide by zero).
    assert!(!full_seed_promotes_on_first_copy(0, 0, d));
    assert!(!full_seed_promotes_on_first_copy(0, 4 * d, d));
}

// P2 (GCPROMO1): the census above also measures the young generation for
// the in-place promotion predictor. After a fully-live build (`redC`) a full
// found the nursery 26% live, yet the predictor kept the build's 1000 permille
// and the retaining latch, and the next minors promoted their dying nurseries
// untraced (old-gen 90 -> 507 MB, nothing freed).

fn fixed_cost_scale() -> u8 {
    FIXED_COST_SCALE.with(TriggerInput::get)
}

/// One fixed-cost reading at the current effective cap: `fixed_permille` of
/// the mutator time that filled it. The mutator runs 1 us per Eden byte, so
/// the window's time scales with the cap and a minor's fixed cost is many
/// times the first touch of a doubling's pages (the price is paid at once).
fn fixed_cost_reading(fixed_permille: u64) {
    let cap = scavenge_nursery_cap_effective_bytes();
    let mutator_ns = cap as u64 * 1000;
    let fixed_ns = mutator_ns * fixed_permille / 1000;
    retune_fixed_cost_scale(fixed_ns, fixed_ns, mutator_ns, cap);
}

/// One reading at the current effective cap with explicit times.
fn fixed_cost_reading_ns(fixed_ns: u64, mutator_ns: u64) {
    let cap = scavenge_nursery_cap_effective_bytes();
    retune_fixed_cost_scale(fixed_ns, fixed_ns, mutator_ns, cap);
}

/// F4: a minor whose fixed cost is 4% of the mutator time that filled its
/// Eden doubles Eden, where the same reading predicts 2%; one reading alone
/// moves nothing.
#[test]
fn a_fixed_cost_above_two_percent_grows_the_floor_after_two_readings() {
    reset_for_test();
    let floor_cap = scavenge_nursery_cap_effective_bytes();
    fixed_cost_reading(40);
    assert_eq!(
        fixed_cost_scale(),
        NURSERY_CAP_SCALE_MIN,
        "one reading moves nothing"
    );
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), floor_cap * 2);
    // At the new size the same minor is 2% of the mutator time: inside the
    // band, it holds.
    fixed_cost_reading(20);
    fixed_cost_reading(20);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
    reset_for_test();
}

/// One slow minor between ordinary ones is not a level.
#[test]
fn one_heavy_fixed_cost_reading_moves_nothing() {
    reset_for_test();
    for _ in 0..4 {
        fixed_cost_reading(5);
        fixed_cost_reading(300);
    }
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN);
    reset_for_test();
}

/// A truly fixed cost halves with every doubling: the floor grows one
/// doubling per move, each step checked by the second reading at the new
/// size, and stops at the first size where the share is at the edge.
#[test]
fn the_fixed_cost_floor_grows_one_checked_doubling_at_a_time() {
    reset_for_test();
    // 16% at the floor is 2% three doublings up.
    fixed_cost_reading(160);
    fixed_cost_reading(160);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2, "one step");
    for scale in [2, 4] {
        // The first window at the new size is not a reading of it, the
        // second checks the step, the third (with the second) moves on.
        let permille = 160 / scale as u64;
        fixed_cost_reading(permille);
        fixed_cost_reading(permille);
        assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * scale);
        fixed_cost_reading(permille);
        assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * scale * 2);
    }
    for _ in 0..4 {
        fixed_cost_reading(20);
    }
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 8, "2% holds");
    // It never passes the ladder's ceiling.
    fixed_cost_reading(1000);
    fixed_cost_reading(1000);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MAX);
    for _ in 0..4 {
        fixed_cost_reading(500);
    }
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MAX);
    reset_for_test();
}

/// A cost that grows with Eden is not bought down by a larger one: the step
/// whose share does not fall is taken back, and the floor stays there until
/// the share at that size doubles.
#[test]
fn a_fixed_cost_step_that_buys_nothing_is_taken_back_and_held() {
    reset_for_test();
    fixed_cost_reading(40);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN, "taken back");
    for _ in 0..4 {
        fixed_cost_reading(40);
        fixed_cost_reading(70);
    }
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN, "held");
    fixed_cost_reading(80);
    fixed_cost_reading(80);
    assert_eq!(
        fixed_cost_scale(),
        NURSERY_CAP_SCALE_MIN * 2,
        "a doubled share grows again"
    );
    reset_for_test();
}

/// The floor gives the memory back once the fixed cost is small: a reading
/// at or below 1% at the smaller size, twice.
#[test]
fn a_small_fixed_cost_shrinks_the_floor_back() {
    reset_for_test();
    fixed_cost_reading(80);
    fixed_cost_reading(80);
    fixed_cost_reading(40);
    fixed_cost_reading(40);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 4);
    fixed_cost_reading(20);
    fixed_cost_reading(20);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 4);
    // 0.8% at 4x is 1.6% at 2x and 3.2% at 1x: it only shrinks to where 1%
    // still holds, which is 4x itself. No move.
    fixed_cost_reading(8);
    fixed_cost_reading(8);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 4);
    // 0.1% at 4x is 0.4% at the floor.
    fixed_cost_reading(1);
    assert_eq!(
        fixed_cost_scale(),
        NURSERY_CAP_SCALE_MIN * 4,
        "one reading moves nothing"
    );
    fixed_cost_reading(1);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN);
    reset_for_test();
}

/// The effective cap is the larger of the two dials, and the fixed-cost
/// floor is priced against the Eden the reading was measured at.
#[test]
fn the_fixed_cost_floor_composes_with_the_influx_scale() {
    reset_for_test();
    NURSERY_CAP_SCALE.with(|s| s.set(NURSERY_CAP_SCALE_MIN * 8));
    let cap8 = scavenge_nursery_cap_effective_bytes();
    // 1.5% at 8x: inside the band, nothing to do.
    fixed_cost_reading(15);
    fixed_cost_reading(15);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), cap8);
    // 4% at 8x: one step above the influx scale.
    fixed_cost_reading(40);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 16);
    assert_eq!(scavenge_nursery_cap_effective_bytes(), cap8 * 2);
    reset_for_test();
}

/// NXGC7: a doubling costs the first touch of the pages it adds. A short
/// program with cheap minors (0.1 ns of mutator per Eden byte, a 4% fixed
/// share) grows only once the fixed cost the doubling would have saved, over
/// its readings at this size, adds up to that price.
#[test]
fn the_fixed_cost_floor_grows_only_once_the_saved_minors_pay_the_first_touch() {
    reset_for_test();
    let cap = scavenge_nursery_cap_effective_bytes();
    let mutator_ns = cap as u64 / 10;
    let fixed_ns = (mutator_ns * 4 / 100) & !1;
    // The doubling adds `cap` bytes and would save half of every fixed cost.
    let price_ns = first_touch_price_ns(cap);
    let readings = price_ns.div_ceil(fixed_ns / 2);
    assert!(
        readings > 2,
        "the price must outweigh the debounce: {readings}"
    );
    for _ in 1..readings {
        fixed_cost_reading_ns(fixed_ns, mutator_ns);
    }
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN, "not paid yet");
    fixed_cost_reading_ns(fixed_ns, mutator_ns);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2, "paid");
    assert_eq!(scavenge_nursery_cap_effective_bytes(), cap * 2);
    reset_for_test();
}

/// A step whose fixed share halves but whose window costs more thread CPU per
/// Eden byte (the larger Eden made the mutator dearer) saved less than it
/// cost: taken back and held like a step that bought nothing.
#[test]
fn a_fixed_cost_step_whose_total_cpu_does_not_fall_is_taken_back() {
    reset_for_test();
    fixed_cost_reading(40);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
    let cap2 = scavenge_nursery_cap_effective_bytes();
    // The first window pays the first touch; not a reading of the size.
    fixed_cost_reading_ns(cap2 as u64 * 4000, cap2 as u64 * 2000);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
    // 2% of a mutator 10% slower per byte: 1100 * 1.02 > 1000 * 1.04.
    let mutator_ns = cap2 as u64 * 1100;
    fixed_cost_reading_ns(mutator_ns * 2 / 100, mutator_ns);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN, "taken back");
    for _ in 0..4 {
        fixed_cost_reading(40);
    }
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN, "held");
    reset_for_test();
}

/// One reading with an Eden of `cap` bytes (the minor's own entry cap, not
/// the ladder's): a fixed share of `share_ppm` of a mutator running 1 us per
/// Eden byte.
fn fixed_cost_reading_at(share_ppm: u64, cap: usize) {
    let mutator_ns = cap as u64 * 1000;
    let fixed_ns = mutator_ns * share_ppm / 1_000_000;
    retune_fixed_cost_scale(fixed_ns, fixed_ns, mutator_ns, cap);
}

/// The step check scales with the cap the step actually bought: from B to A
/// bytes a fixed share falls to B/A, and the step bought nothing above the
/// midpoint `(A + B) / 2A`. A doubling keeps F4's three quarters.
#[test]
fn the_step_check_is_the_midpoint_of_the_fall_the_cap_ratio_buys() {
    let step = FixedCostStep {
        floor: NURSERY_CAP_SCALE_MIN,
        share_ppm: 40_000,
        cap_bytes: 3 << 20,
        total_per_mib: 0,
    };
    assert!(
        !step.bought_nothing(30_000, 6 << 20),
        "doubling: 3/4 is kept"
    );
    assert!(
        step.bought_nothing(30_001, 6 << 20),
        "doubling: above 3/4 is not"
    );
    // +33%: the midpoint is 7/8 of the share.
    assert!(!step.bought_nothing(35_000, 4 << 20));
    assert!(step.bought_nothing(35_001, 4 << 20));
}

/// A step the ladder cut short (+33%, as the old-gen term cut low's 4.19 MB
/// to 5.58 MB) whose share fell by a fifth paid off and is kept, though a
/// fixed three quarters would take it back; one whose share fell by a
/// twentieth bought nothing and is taken back.
#[test]
fn a_short_fixed_cost_step_is_judged_by_its_own_cap_ratio() {
    for (share_after_ppm, kept) in [(32_000, true), (38_000, false)] {
        reset_for_test();
        let cap = scavenge_nursery_cap_effective_bytes();
        fixed_cost_reading_at(40_000, cap);
        fixed_cost_reading_at(40_000, cap);
        assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
        let short = cap / 3 * 4;
        // The first window pays the first touch; not a reading of the size.
        fixed_cost_reading_at(share_after_ppm, short);
        fixed_cost_reading_at(share_after_ppm, short);
        let expected = if kept {
            NURSERY_CAP_SCALE_MIN * 2
        } else {
            NURSERY_CAP_SCALE_MIN
        };
        assert_eq!(
            fixed_cost_scale(),
            expected,
            "share after {share_after_ppm} ppm"
        );
    }
    reset_for_test();
}

/// One slow minor at the held size does not release the hold of a step that
/// bought nothing; two readings in a row at twice the held share do.
#[test]
fn a_single_outlier_does_not_release_the_fixed_cost_hold() {
    reset_for_test();
    fixed_cost_reading(40);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN * 2);
    fixed_cost_reading(40);
    fixed_cost_reading(40);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN, "taken back");
    for _ in 0..4 {
        fixed_cost_reading(80);
        fixed_cost_reading(40);
    }
    assert_eq!(
        fixed_cost_scale(),
        NURSERY_CAP_SCALE_MIN,
        "one outlier at a time holds"
    );
    fixed_cost_reading(80);
    assert_eq!(fixed_cost_scale(), NURSERY_CAP_SCALE_MIN);
    fixed_cost_reading(80);
    assert_eq!(
        fixed_cost_scale(),
        NURSERY_CAP_SCALE_MIN * 2,
        "two doubled readings in a row release it"
    );
    reset_for_test();
}
