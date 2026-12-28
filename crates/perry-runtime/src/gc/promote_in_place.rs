//! Policy for whole-block in-place promotion (#7742).
//!
//! The mechanism lives in `arena/promote.rs`; this is the decision layer, and
//! the decision is made from a **measurement**, not a guess.
//!
//! # The measurement
//!
//! Every copying minor already computes `live_from_bytes` — the bytes of the
//! young generation that survived — and the from-space size it started with.
//! Their ratio is the young-survival ratio. Measured on the GC benchmark set
//! (`gc-handoff/bench`, best-of-5 on the pinned M1 mini):
//!
//! | workload | copying minors | young-survival ratio |
//! |---|--:|--:|
//! | `retain`, `retain1`, `retain_wide` | 5–7 | **0.999 – 1.000** |
//! | `deeplist` | 3 | **1.000** |
//! | `churn`, `churn_alloc`, `push_cls` | 105 | 0.000 – 0.004 |
//! | `push_num`, `cycles` | 16–18 | 0.000 |
//! | `tree`, `tree_wide`, `churn_read` | 0 | — (no copying minor runs) |
//!
//! The population is bimodal with a gap of three orders of magnitude, so the
//! threshold is not a tuning knob in any interesting sense — anything in
//! `[0.01, 0.99]` classifies this set identically. It is set at
//! [`PROMOTE_SURVIVAL_THRESHOLD_PERMILLE`] = 95% purely to bound the footprint
//! cost, which is what the constant's value is actually justified against.
//!
//! # Why a per-cycle decision is safe
//!
//! A block's liveness is not knowable before the trace, and Eden blocks are
//! recycled at offset 0 so per-block history means nothing. The decision is
//! therefore per cycle, taken from the PREVIOUS cycle's ratio. The thing that
//! makes that sound rather than optimistic is that a promoting cycle **still
//! traces**, so it measures the ratio too: the feedback never goes stale, and a
//! workload that flips from live to garbage pays at most ONE nursery of
//! retained garbage before the policy turns itself off.
//!
//! An untraced promotion (#7888) measures nothing, so an untraced run is
//! bounded by a FIXED byte budget ([`UNTRACED_PROMOTION_BUDGET_BYTES`]); the
//! cycle that ends it traces, and where it can roll back it keeps its own
//! promotion only if its own trace agrees. Garbage promoted blind after a
//! live-to-garbage flip is therefore at most the budget plus the nursery that
//! crosses it, whatever the size of old-gen.
//!
//! Two further bounds:
//!
//! * [`PROMOTED_DEAD_BUDGET_BYTES`] caps the running total of dead bytes
//!   promoted since the last full collection. Reaching it disables in-place
//!   promotion until a full runs and actually reclaims them, so a workload
//!   that sits just above the threshold forever cannot bleed footprint
//!   indefinitely.
//! * `PERRY_GC_FORCE_EVACUATE` — and every mode that implies it, a resolved
//!   `PERRY_GC_SCHEDULE_SEED` included — turns it off outright. Those
//!   knobs exist to make objects MOVE; a promoting cycle moves nothing, and an
//!   instrument that silently stops exercising its subject is exactly the
//!   failure mode CLAUDE.md's "a gate must assert its subject was live" rule
//!   is about.

use super::*;

/// Young-survival ratio, in permille, at or above which the next copying minor
/// promotes the whole young generation in place instead of evacuating it.
///
/// Chosen for footprint, not for classification (see the module docs): at 95%
/// a mispredicted cycle retains at most 5% of the young generation as old-gen
/// garbage, which against the 64 MB young-cap ceiling is ≤ 3.2 MB before the
/// re-measured ratio turns the policy off.
pub(super) const PROMOTE_SURVIVAL_THRESHOLD_PERMILLE: u64 = 950;

/// Young-survival ratio, in permille, at or above which a promoting cycle may
/// skip the TRACE as well as the copy (#7888).
///
/// Deliberately stricter than [`PROMOTE_SURVIVAL_THRESHOLD_PERMILLE`]: a
/// promoting cycle that still traces knows exactly which objects are garbage
/// and pays only footprint for a misprediction, while an untraced one assumes
/// the whole young generation is live. Only the regime the measurement calls
/// *fully* live earns that; the bimodal population's live mode sits at
/// **992–1000** and its garbage mode at 0–4, three orders of magnitude apart.
///
/// # Why this is 990 and not the 999 it was introduced at (#7888)
///
/// 999 was read off `retain`/`retain_wide`/`deeplist`, whose every cycle
/// measured exactly 999 or 1000 — and **that reading was partly an artifact of
/// the flat 16 KB born-tenured threshold.** `all.push(rec)` grows its backing
/// store by doubling, and every intermediate store over 16 KB was born in
/// old-gen, so the garbage those growths abandon was never in the young
/// generation to be counted. With pointer-bearing objects nursery-resident up
/// to 128 KB the abandoned stores land where they belong, and `retain`'s FIRST
/// cycle now measures **992** — deterministically, on all four `retain*`
/// variants and on `phase_flip`. Every LATER cycle measures 1000 rather than
/// 999, i.e. the estimator is strictly more confident once the startup garbage
/// has actually been collected.
///
/// At 999 that one permille costs exactly one traced cycle per program, worth
/// `retain1` +15.7% and `retain_wide1` +11.3% on the quiet mini. The threshold
/// was over-fitted to a measurement that has since become more accurate.
///
/// The exposure this widens is small and already bounded twice.
/// [`note_untraced_promotion`] charges `promoted × (1000 − permille) / 1000`
/// against [`PROMOTED_DEAD_BUDGET_BYTES`]; the binding bound is the fixed
/// untraced budget ([`UNTRACED_PROMOTION_BUDGET_BYTES`]) whatever the threshold.
///
/// #7902: that arithmetic is what the code does only because `permille` is now
/// CLAMPED to this threshold (see [`implied_dead_bytes`]). Taken from the last
/// measurement verbatim, a stationary 1000‰ reading charged zero and the
/// paragraph above described a bound nothing enforced.
///
/// # Why this is 980 and not 990 (#8122)
///
/// The 992 above was read off a FIRST cycle that fired on the raw 16 MB byte
/// band, before any object census existed. #8122 seeds the nursery cap's
/// object denomination from an allocation census before the first minor
/// (`gc::tenuring::maybe_seed_object_census_from_allocation`), so that cycle
/// now fires when the band's OBJECT budget is spent — ~11 MB for a 48 B
/// two-field object. The startup garbage is unchanged (the same ~131 KB of
/// abandoned `all.push` backing stores), so as a fraction of a smaller first
/// nursery `retain`/`retain1` measure **988** on their first cycle — and at
/// 990 the second cycle traced again, costing `retain1` +13% instructions.
/// The live mode is now 988–1000; the garbage mode is still 0–4. 980 keeps a
/// wider margin under the live mode than 990 kept under 992, and the exposure
/// arithmetic above becomes 2.56 MB against the same 32 MB cap — still an
/// order of magnitude under it.
pub(super) const UNTRACED_PROMOTION_SURVIVAL_PERMILLE: u64 = 980;

/// Bytes an untraced run may promote before a cycle has to measure again, on an
/// UNCONSTRAINED heap: the worst-case garbage the untraced path promotes on one
/// stale reading (plus the nursery that crosses it).
///
/// Two young-cap ceilings (2 × 64 MB). The traced path's own misprediction
/// bound is "at most ONE nursery of retained garbage before the policy turns
/// itself off" (see the module docs); this is that bound doubled, which is
/// what buys a fully-live workload a run of free cycles instead of re-measuring
/// every other one (#7902: a process with a configured heap budget gets a
/// quarter of it instead).
///
/// GCFIX4: FIXED, not grown with old-gen at the last measurement. After a
/// live-to-churn flip a grown budget promotes ever larger nurseries of garbage on the
/// refill's reading (gcstress `fragment`: 522 MB promoted, 0 bytes live). A
/// large live old heap is not evidence that the young generation is still
/// live. Re-measuring after EVERY untraced cycle instead costs a trace of a
/// fully-live nursery per cycle (+19% instructions on `string-build` and
/// `pipeline`), which is what this budget exists to avoid.
pub(super) const UNTRACED_PROMOTION_BUDGET_BYTES: usize = 128 * 1024 * 1024;

/// Running cap on dead bytes promoted in place since the last full collection.
///
/// The per-cycle bound above is self-correcting; this bounds the pathological
/// steady state it does NOT cover — a workload whose ratio sits just above the
/// threshold every single cycle, where each cycle is individually "fine" and
/// the total still grows without limit. 32 MB is half the 64 MB young-cap
/// ceiling: it lets a fully-live workload promote unboundedly (it produces zero
/// dead bytes) while capping the marginal case at a fraction of one nursery
/// before a full collection has to justify continuing.
pub(super) const PROMOTED_DEAD_BUDGET_BYTES: usize = 32 * 1024 * 1024;

/// R-PROBE-BOUNDED: the side cost, in percent, a live workload may pay for the
/// bounded probe that now precedes every untraced promotion. It is landing
/// rule 112's bound on a side regression, not a tuning choice.
pub(super) const BOUNDED_PROBE_SIDE_COST_PERCENT: u64 = 2;

/// R-PROBE-BOUNDED: what tracing a fully-live promoting minor costs over not
/// tracing it, in percent of the program's instructions: the worst measured
/// figure of R-PROMOTE-OWN-TRACE (an always-traced promotion; +39..75% on
/// `30-string-build`, `51-pipeline`, `retain`).
pub(super) const FULL_TRACE_COST_PERCENT: u64 = 75;

/// R-PROBE-BOUNDED: the byte cap of the bounded probe over `young_bytes`.
///
/// `young x 2 / 75` (~2.7% of the young generation), derived, not tuned: 2 is
/// landing rule 112's 2% bound on a side regression
/// ([`BOUNDED_PROBE_SIDE_COST_PERCENT`]) and 75 is the measured worst cost of a
/// full trace of a live promoting minor ([`FULL_TRACE_COST_PERCENT`], 75%). A
/// probe that marks at most `2/75` of a full trace costs a live workload at most
/// `2/75 x 75% = 2%` (the probe's mark is a prefix of the full trace it
/// replaces). It moves with the young generation and nothing else.
///
/// What each outcome proves: a mark that ends under the cap measured the
/// cohort's survival exactly (`< cap / young`, i.e. under ~27 permille), which
/// is the dying cohort the untraced path must not promote (gchostile
/// closures 1, strings ~10, async 6-11 permille). A mark that reaches the cap
/// proves survival at least `cap / young`, which is all the untraced path needs
/// to know; the untraced budget (`UNTRACED_PROMOTION_BUDGET_BYTES`) stays the
/// backstop for mixed cohorts between ~27 and 980 permille.
pub(super) fn bounded_probe_cap_bytes(young_bytes: usize) -> usize {
    ((young_bytes as u64).saturating_mul(BOUNDED_PROBE_SIDE_COST_PERCENT) / FULL_TRACE_COST_PERCENT)
        as usize
}

thread_local! {
    /// Young-survival ratio of the most recent copying minor, in permille.
    /// `None` until one has run — the first copying minor is always a real
    /// evacuation, because nothing has been measured yet.
    static LAST_YOUNG_SURVIVAL_PERMILLE: Cell<Option<u64>> = const { Cell::new(None) };
    /// Dead bytes promoted in place since the last full collection.
    static PROMOTED_DEAD_BYTES: Cell<usize> = const { Cell::new(0) };
    /// Cycle counters, for the trace and for tests that need to prove the
    /// subject actually ran.
    static IN_PLACE_PROMOTION_CYCLES: Cell<u64> = const { Cell::new(0) };
    static IN_PLACE_PROMOTED_OBJECTS: Cell<u64> = const { Cell::new(0) };
    /// Young capacity the last promotion handed to old-gen, owed back to the
    /// next arena-bytes trigger as headroom. See
    /// `arena::InPlacePromotion::reserved_bytes`.
    static YOUNG_CAPACITY_CREDIT: Cell<usize> = const { Cell::new(0) };
    /// Bytes promoted by cycles that did NOT trace, since the last cycle that
    /// did (or the last full collection): assumed live, not yet measured. This
    /// is the quantity the untraced budget bounds.
    static UNTRACED_PROMOTED_BYTES: Cell<usize> = const { Cell::new(0) };
    /// Live-subject counters for the untraced path (#7888). A benchmark that
    /// never entered it proves nothing about it.
    static UNTRACED_PROMOTION_CYCLES: Cell<u64> = const { Cell::new(0) };
    static UNTRACED_PROMOTED_OBJECTS: Cell<u64> = const { Cell::new(0) };
    /// R-PROBE-BOUNDED live-subject counters: probes run, and those that
    /// reached their cap (the rest measured and evacuated).
    static BOUNDED_PROBES: Cell<u64> = const { Cell::new(0) };
    static BOUNDED_PROBES_CAPPED: Cell<u64> = const { Cell::new(0) };
    /// #7937 live-subject counters for the first-cycle attempt and its
    /// rollback.
    static FIRST_CYCLE_PROMOTION_ATTEMPTS: Cell<u64> = const { Cell::new(0) };
    static FIRST_CYCLE_PROMOTION_ROLLBACKS: Cell<u64> = const { Cell::new(0) };
}

/// Record that `bytes` of young capacity became old-gen, so the next
/// arena-bytes trigger restores the allocation runway a copying minor would
/// have kept by recycling those same blocks.
pub(super) fn note_promoted_young_capacity(bytes: usize) {
    YOUNG_CAPACITY_CREDIT.with(|c| c.set(c.get().saturating_add(bytes)));
}

/// Consume the credit. Read exactly once, by the post-collection trigger
/// rebaseline — leaving it set would compound across cycles into unbounded
/// headroom, which is the failure `gc_bump_arena_trigger_target`'s own comment
/// records (a trigger that ratcheted hundreds of MB above the live set and
/// never fired again).
pub(super) fn take_promoted_young_capacity_credit() -> usize {
    YOUNG_CAPACITY_CREDIT.with(|c| c.replace(0))
}

/// `PERRY_GC_PROMOTE_IN_PLACE=0|off|false` reverts to object-by-object
/// evacuation on every cycle. Bisection escape hatch for a change that alters
/// where every surviving object lives; its OFF state is asserted by
/// `gc::tests::promote_in_place::promote_in_place_knob_parses_both_states`.
/// GCLAY3 / T3 experiment. `PERRY_EXP_MIP=1`: every young collection marks in
/// place and promotes the young blocks where they are; nothing is copied.
pub(crate) fn exp_mip() -> bool {
    static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        std::env::var_os("PERRY_EXP_MIP").is_some_and(|v| v != "0")
    })
}
/// T3b: `PERRY_EXP_MIP=2` (arm M1r): M0 plus page-granular retention.
pub(crate) fn exp_mip_pages() -> bool {
    static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        std::env::var_os("PERRY_EXP_MIP").is_some_and(|v| v == "2")
    })
}
/// `PERRY_EXP_MIP_VERIFY=1`: heap check at every young collection (fatal).
pub(crate) fn exp_mip_verify() -> bool {
    static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        std::env::var_os("PERRY_EXP_MIP_VERIFY").is_some_and(|v| v != "0")
    })
}
/// `PERRY_EXP_MIP_STAT=1`: one `[mip]` line per collection, totals at exit.
pub(crate) fn exp_mip_stat() -> bool {
    static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        std::env::var_os("PERRY_EXP_MIP_STAT").is_some_and(|v| v != "0")
    })
}

pub(super) fn promote_in_place_enabled() -> bool {
    parse_promote_in_place(std::env::var("PERRY_GC_PROMOTE_IN_PLACE").ok().as_deref())
}

/// Pure knob parse, so both states are asserted without touching the process
/// environment (see `gc/tests/fromspace_protect.rs` for why the live readers
/// are never poked directly from a test).
///
/// Default is ON. Only the three explicit off-spellings turn it off — a typo
/// must not silently change which collector a bisect is measuring.
pub(super) fn parse_promote_in_place(raw: Option<&str>) -> bool {
    match raw {
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false"
        ),
        None => true,
    }
}

/// Young-survival ratio, in permille, at or above which the FIRST copying
/// minor of a thread keeps the promotion it attempted (#7937).
///
/// # Why this is not [`PROMOTE_SURVIVAL_THRESHOLD_PERMILLE`]
///
/// 950 bounds a PREDICTION: the steady-state policy commits to a promotion
/// from the previous cycle's ratio, and a workload that flips costs one
/// nursery of retained garbage before the re-measurement turns it off. It has
/// to be conservative because it can be wrong repeatedly.
///
/// Cycle 0 is not predicting. It attempts the promotion, TRACES (its trace is
/// a mark pass over the very blocks it would keep), and then reads the ratio it
/// just measured — so the number here answers a different question: *given* the
/// measured ratio, is keeping this nursery cheaper than evacuating it? Keeping
/// costs `(1 − ratio) × young bytes` of old-gen garbage ONCE, bounded by the
/// scavenge nursery cap, and charged to [`PROMOTED_DEAD_BUDGET_BYTES`] like
/// every other promotion. At 500‰ over a 16 MB cap that is ≤ 8 MB — a quarter
/// of that budget — against a copy of every surviving object.
///
/// # The measured population it separates
///
/// Cycle-0 young survival over `gc-handoff/bench` + `gc-handoff/apps`
/// (`gc-handoff/c0/cycles.py`, 2026-08-12, `origin/main` @ `d78efca41`):
///
/// | ‰ | programs |
/// |--:|---|
/// | 0–1 | `tree`, `tree_wide`, `cycles`, `push_num`, `pipeline`, `churn`, `churn_alloc`, `push_cls` |
/// | 23–25 | `interp`, `iso_miss`, `shapes`, `asyncpipe` |
/// | 992–1000 | `retain`, `retain1`, `retain_wide`, `retain_wide1`, `deeplist` |
///
/// 500 sits in the empty band, which on this reading runs 25 → 992 and would
/// admit the steady-state 950 too.
///
/// ★ It is set below 950 anyway: a cycle-0 threshold that only works while the
/// corpus happens to be bimodal is fitted to a coincidence, and this one is
/// justified by its exposure instead — see above.
pub(super) const FIRST_CYCLE_PROMOTE_SURVIVAL_PERMILLE: u64 = 500;

/// The guards every in-place promotion shares, whatever supplies the ratio.
fn in_place_promotion_admissible() -> bool {
    // In test builds the path is opt-in per thread. The unit suite drives
    // `gc_collect_minor` directly and asserts object IDENTITY across it
    // ("the survivor is at a new address"), so a policy keyed on the whole
    // thread's Eden liveness would make those assertions depend on which other
    // test allocated first. `in_place_promotion_opt_in_for_tests` turns it on
    // for the tests that are ABOUT this path — and those assert the live-
    // subject counters, so the production behaviour is genuinely exercised, not
    // merely compiled.
    #[cfg(test)]
    if !TEST_OPT_IN.with(Cell::get) {
        return false;
    }
    if !promote_in_place_enabled() {
        return false;
    }
    // Forced evacuation exists to make objects move — and it is what every
    // stress mode implies (a resolved schedule seed included), so this one
    // predicate covers them all. Leave them a copier to drive.
    if gc_force_evacuate_enabled() {
        return false;
    }
    if old_holes_take_a_nursery() {
        return false;
    }
    PROMOTED_DEAD_BYTES.with(Cell::get) < PROMOTED_DEAD_BUDGET_BYTES
}

/// Can old-gen's reusable holes take a whole nursery? Then the minor evacuates
/// into them instead of promoting in place (GCPROMO1 X2).
///
/// In-place promotion saves the copy of a live young generation, and its price
/// is footprint: the nursery's blocks become old-gen and the arena maps a fresh
/// nursery. While old-gen is full that is the same footprint a copy would add.
/// Once a full has left holes (the old-gen free list) that can take a whole
/// nursery, an evacuating minor puts the same live bytes into memory the heap
/// already holds, and promoting in place leaves those holes empty while the
/// arena grows by one nursery. gcstress `bursts_0ms`: after the full that freed
/// the first burst, old-gen held 142 MB of holes and an untraced minor promoted
/// the next 140 MB burst in place: arena 582 -> 838 MB, the phase's RSS peak.
///
/// The copies this costs are bounded by the holes the last full left: each one
/// fills them, and once fewer than a nursery remain in-place promotion resumes.
fn old_holes_take_a_nursery() -> bool {
    old_holes_take_a_nursery_with(
        old_holes_bytes(),
        super::tenuring::scavenge_nursery_cap_effective_bytes(),
    )
}

/// Pure form of [`old_holes_take_a_nursery`].
pub(super) fn old_holes_take_a_nursery_with(holes: usize, nursery: usize) -> bool {
    nursery != 0 && holes >= nursery
}

fn old_holes_bytes() -> usize {
    #[cfg(test)]
    if let Some(bytes) = TEST_OLD_HOLES_BYTES.with(Cell::get) {
        return bytes;
    }
    super::old_free_bytes()
}

#[cfg(test)]
thread_local! {
    static TEST_OLD_HOLES_BYTES: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Test seam: the old-gen hole reading [`old_holes_take_a_nursery`] sees.
#[cfg(test)]
pub(super) fn test_set_old_holes_bytes(bytes: Option<usize>) -> Option<usize> {
    TEST_OLD_HOLES_BYTES.with(|c| c.replace(bytes))
}

/// May the FIRST copying minor of this thread *attempt* a promotion? (#7937)
///
/// The steady-state policy declines here by construction — it reads the
/// previous cycle's ratio and there is no previous cycle — and cycle 0 is the
/// largest single GC pause on the fully-live workloads precisely because of
/// that (58–81% of all GC pause on the `retain*` cluster).
///
/// This answers only "may it try". The decision itself is taken AFTER the
/// trace, from this cycle's own measurement, by
/// [`first_cycle_promotion_holds_up`] — see `gc::copying` for the rollback and
/// the proof that it restores the pre-cycle state exactly.
pub(super) fn should_attempt_first_cycle_promotion() -> bool {
    if exp_mip() {
        return false;
    }
    if LAST_YOUNG_SURVIVAL_PERMILLE.with(Cell::get).is_some() {
        return false;
    }
    in_place_promotion_admissible()
}

/// The pending parent-mortality probe may use its own trace instead of the
/// previous minor's survival. It shares all ordinary promotion exclusions.
pub(super) fn should_attempt_parent_probe_promotion(policy: tenuring::PromotionPolicy) -> bool {
    if exp_mip() {
        return false;
    }
    policy.parent_probe_active() && in_place_promotion_admissible()
}

/// Commit a probing attempt (the parent probe, or the measuring cycle after an
/// untraced promotion) only at the steady-state survival criterion. The running
/// dead-byte budget remains the admission bound.
pub(super) fn parent_probe_promotion_holds_up(young_bytes: usize, live_bytes: usize) -> bool {
    young_bytes != 0
        && (live_bytes as u64).saturating_mul(1000) / young_bytes as u64
            >= PROMOTE_SURVIVAL_THRESHOLD_PERMILLE
}

/// Did the attempt's own trace agree with it?
///
/// `young_bytes` is the from-space size the cycle started with, `live_bytes`
/// what the trace marked. Below the threshold the caller rolls the promotion
/// back and re-runs the cycle as an ordinary evacuation.
pub(super) fn first_cycle_promotion_holds_up(young_bytes: usize, live_bytes: usize) -> bool {
    if young_bytes == 0 {
        return false;
    }
    let permille = (live_bytes as u64)
        .saturating_mul(1000)
        .checked_div(young_bytes as u64)
        .unwrap_or(0);
    permille >= FIRST_CYCLE_PROMOTE_SURVIVAL_PERMILLE
}

/// Count a first-cycle attempt and how it resolved. These are the live-subject
/// counters: a corpus that never attempted the path proves nothing about it,
/// and one that attempted and never rolled back proves nothing about the
/// rollback — which is the half that can corrupt the heap.
pub(super) fn note_first_cycle_promotion(rolled_back: bool) {
    FIRST_CYCLE_PROMOTION_ATTEMPTS.with(|c| c.set(c.get().saturating_add(1)));
    if rolled_back {
        FIRST_CYCLE_PROMOTION_ROLLBACKS.with(|c| c.set(c.get().saturating_add(1)));
    }
}

pub fn first_cycle_promotion_attempts() -> u64 {
    FIRST_CYCLE_PROMOTION_ATTEMPTS.with(Cell::get)
}

pub fn first_cycle_promotion_rollbacks() -> u64 {
    FIRST_CYCLE_PROMOTION_ROLLBACKS.with(Cell::get)
}

/// Should this copying minor promote the young generation whole, in place?
pub(super) fn should_promote_young_in_place() -> bool {
    if exp_mip() {
        return true;
    }
    if !in_place_promotion_admissible() {
        return false;
    }
    // `None` — no copying minor has run on this thread — deliberately does NOT
    // promote here. That case is `should_attempt_first_cycle_promotion`, which
    // decides from its own trace rather than from a measurement it does not
    // have.
    LAST_YOUNG_SURVIVAL_PERMILLE
        .with(Cell::get)
        .is_some_and(|permille| permille >= PROMOTE_SURVIVAL_THRESHOLD_PERMILLE)
}

/// Should this promoting cycle also skip the trace?
///
/// Caller has already established that the cycle promotes the WHOLE young
/// generation in place ([`should_promote_young_in_place`] plus a non-empty
/// retag), which is what makes the trace's remaining products enumerable —
/// see `gc::copying`'s `untraced` binding for the enumeration and the
/// gates that go with it. This half answers only the policy question.
pub(super) fn should_promote_young_untraced() -> bool {
    if exp_mip() {
        return false;
    }
    // In test builds this path is opt-in per thread, for the same reason
    // `should_promote_young_in_place` is: the unit suite drives
    // `gc_collect_minor` directly and asserts what a TRACING cycle does with
    // its marks (identity, liveness, weak tombstoning). Silently rerouting
    // those to a path that produces no marks would leave the traced path
    // untested wherever this one is admissible. The tests that are ABOUT this
    // path opt in and assert the live-subject counters.
    #[cfg(test)]
    if !TEST_UNTRACED_OPT_IN.with(Cell::get) {
        return false;
    }
    // An untraced cycle measured nothing, so the ratio a run is admitted on
    // still describes the cohort BEFORE it. The run is bounded in bytes by a
    // fixed budget, not by old-gen: see `UNTRACED_PROMOTION_BUDGET_BYTES`.
    if untraced_run_spent() {
        return false;
    }
    LAST_YOUNG_SURVIVAL_PERMILLE
        .with(Cell::get)
        .is_some_and(|permille| permille >= UNTRACED_PROMOTION_SURVIVAL_PERMILLE)
}

/// Has the untraced run since the last measurement (a traced copying minor or a
/// full) spent its budget? Then the next copying minor traces, and where it can
/// roll back it is a probe: it keeps its promotion only if its own trace
/// measures the steady-state criterion ([`parent_probe_promotion_holds_up`]).
pub(super) fn untraced_run_spent() -> bool {
    if exp_mip() {
        return false;
    }
    let bytes = UNTRACED_PROMOTED_BYTES.with(Cell::get);
    bytes > 0 && bytes >= untraced_promotion_budget_bytes()
}

/// [`UNTRACED_PROMOTION_BUDGET_BYTES`], or a quarter of a configured heap
/// budget (one young cap, 4 MB, at the least).
pub(super) fn untraced_promotion_budget_bytes() -> usize {
    untraced_promotion_budget_with(super::gc_heap_budget_bytes())
}

/// Pure form of [`untraced_promotion_budget_bytes`].
pub(super) fn untraced_promotion_budget_with(heap_budget: Option<usize>) -> usize {
    super::budget_scaled_with(
        heap_budget,
        UNTRACED_PROMOTION_BUDGET_BYTES,
        1,
        4,
        4 * 1024 * 1024,
    )
}

/// Charge an untraced promotion against the budgets and count the subject.
///
/// Two charges, against two different bounds:
///
/// * `UNTRACED_PROMOTED_BYTES` bounds how STALE the estimator may get before a
///   cycle has to measure again.
/// * `PROMOTED_DEAD_BYTES` — the footprint cap the traced path already feeds
///   from an exact measurement — is charged the dead bytes the last measurement
///   IMPLIES. Without this an untraced run would disarm that cap entirely
///   (charging zero is not "no garbage", it is "no answer"), and a workload
///   sitting just inside the survival threshold could park garbage indefinitely
///   with each individual cycle looking fine. With it, the two paths share one
///   footprint bound; they differ only in whether the dead figure is measured
///   or extrapolated, and the untraced budget is what bounds the extrapolation.
pub(super) fn note_untraced_promotion(promoted_bytes: usize, promoted_objects: usize) {
    PROMOTED_DEAD_BYTES.with(|c| {
        c.set(c.get().saturating_add(implied_dead_bytes(
            promoted_bytes,
            LAST_YOUNG_SURVIVAL_PERMILLE.with(Cell::get),
        )))
    });
    UNTRACED_PROMOTED_BYTES.with(|c| c.set(c.get().saturating_add(promoted_bytes)));
    UNTRACED_PROMOTION_CYCLES.with(|c| c.set(c.get().saturating_add(1)));
    UNTRACED_PROMOTED_OBJECTS.with(|c| c.set(c.get().saturating_add(promoted_objects as u64)));
}

/// Dead bytes an untraced promotion of `promoted_bytes` implies (#7902).
///
/// The extrapolation is capped at [`UNTRACED_PROMOTION_SURVIVAL_PERMILLE`], not
/// taken from the last measurement verbatim. A stationary 1000‰ measurement
/// says nothing about the cycle being promoted — it is by construction the
/// PREVIOUS cycle's answer — so charging `1000 − 1000 = 0` disarmed
/// [`PROMOTED_DEAD_BUDGET_BYTES`] entirely on exactly the workloads that enter
/// this path. The most optimistic honest assumption is the worst ratio the
/// decision itself admits, which is also the figure
/// [`UNTRACED_PROMOTION_SURVIVAL_PERMILLE`]'s own doc computes its 1.28 MB
/// bound from: before this the doc and the code disagreed.
fn implied_dead_bytes(promoted_bytes: usize, last_survival_permille: Option<u64>) -> usize {
    let assumed_survival = last_survival_permille
        .unwrap_or(0)
        .min(UNTRACED_PROMOTION_SURVIVAL_PERMILLE);
    let dead_permille = 1000u64.saturating_sub(assumed_survival);
    (promoted_bytes as u64)
        .saturating_mul(dead_permille)
        .checked_div(1000)
        .unwrap_or(0) as usize
}

/// Count a bounded probe and how it ended (R-PROBE-BOUNDED).
pub(super) fn note_bounded_probe(capped: bool, _marked_bytes: usize) {
    #[cfg(test)]
    LAST_BOUNDED_PROBE_MARKED_BYTES.with(|c| c.set(_marked_bytes));
    BOUNDED_PROBES.with(|c| c.set(c.get().saturating_add(1)));
    if capped {
        BOUNDED_PROBES_CAPPED.with(|c| c.set(c.get().saturating_add(1)));
    }
}

#[cfg(test)]
thread_local! {
    static LAST_BOUNDED_PROBE_MARKED_BYTES: Cell<usize> = const { Cell::new(0) };
}

/// The bytes the last bounded probe on this thread marked before it ended.
#[cfg(test)]
pub(super) fn last_bounded_probe_marked_bytes() -> usize {
    LAST_BOUNDED_PROBE_MARKED_BYTES.with(Cell::get)
}

/// Bounded probes run on this thread, and those that reached their cap.
#[cfg(test)]
pub(super) fn bounded_probes() -> u64 {
    BOUNDED_PROBES.with(Cell::get)
}

#[cfg(test)]
pub(super) fn bounded_probes_capped() -> u64 {
    BOUNDED_PROBES_CAPPED.with(Cell::get)
}

/// Cycles that promoted without tracing, and the objects they promoted.
pub fn untraced_promotion_cycles() -> u64 {
    UNTRACED_PROMOTION_CYCLES.with(Cell::get)
}

pub fn untraced_promoted_objects() -> u64 {
    UNTRACED_PROMOTED_OBJECTS.with(Cell::get)
}

/// Record the young-survival ratio a copying minor just measured. Called on
/// EVERY copying minor that TRACES, promoting or evacuating — that is what
/// keeps the predictor from going stale under repeated promotion. An untraced
/// promotion deliberately does NOT call this: it measured nothing, and
/// recording its assumption as a measurement would turn the feedback loop into
/// a mirror.
pub(super) fn note_young_survival(young_bytes: usize, live_bytes: usize) {
    // A real measurement landed, so the untraced cycle it follows is settled.
    let untraced_run_bytes = UNTRACED_PROMOTED_BYTES.replace(0);
    if young_bytes == 0 {
        return;
    }
    let permille = (live_bytes as u64)
        .saturating_mul(1000)
        .checked_div(young_bytes as u64)
        .unwrap_or(0)
        .min(1000);
    LAST_YOUNG_SURVIVAL_PERMILLE.with(|c| c.set(Some(permille)));
    // #7902: this measurement is the FIRST evidence about the cohort the
    // preceding untraced cycles promoted on faith. If it contradicts the
    // predictor that admitted them, that cohort is probably garbage sitting in
    // old-gen — and nothing else will look at it, because the traced cycle
    // measures only its own young generation and old-reclaim pacing was told
    // the promoted bytes were live. Ask for the old-gen reclaim now instead of
    // waiting for growth pressure to notice a heap that is not growing.
    if untraced_run_bytes > 0 && permille < UNTRACED_PROMOTION_SURVIVAL_PERMILLE {
        super::request_old_reclaim_for_untraced_promotions(untraced_run_bytes);
    }
}

/// Charge the dead bytes an in-place promotion just moved into old-gen against
/// the running budget.
pub(super) fn note_in_place_promotion(
    young_bytes: usize,
    live_bytes: usize,
    promoted_objects: usize,
) {
    let dead = young_bytes.saturating_sub(live_bytes);
    PROMOTED_DEAD_BYTES.with(|c| c.set(c.get().saturating_add(dead)));
    IN_PLACE_PROMOTION_CYCLES.with(|c| c.set(c.get().saturating_add(1)));
    IN_PLACE_PROMOTED_OBJECTS.with(|c| c.set(c.get().saturating_add(promoted_objects as u64)));
}

/// A full collection reclaimed old-gen, so the retained-garbage budget starts
/// over — and the untraced cohort (assumed-live promoted bytes that were never
/// checked) has just been checked by a full trace and either kept or freed.
pub(super) fn note_full_collection_reclaimed_old_gen() {
    PROMOTED_DEAD_BYTES.with(|c| c.set(0));
    UNTRACED_PROMOTED_BYTES.with(|c| c.set(0));
}

/// A promoted-cohort full measured, with its own mark, that `live_bytes` of the
/// `promoted_bytes` the minor at the same safepoint promoted survived — and
/// proved that a minor over that young generation would have measured the same
/// (#10241, `promoted_cohort::survival`, `MinorView::Exact`). The caller feeds
/// nothing else.
///
/// That is the ratio the predictor describes, taken by a trace at the same
/// safepoint, so a figure under [`PROMOTE_SURVIVAL_THRESHOLD_PERMILLE`]
/// replaces the ratio the promotion was admitted on: the next minor evacuates
/// and measures again instead of promoting the churn on faith. A figure at or
/// above it leaves the predictor alone — it confirms the promotion, and the
/// minor's own measurement is the one untraced admission was priced against.
///
/// Why not force a measuring minor after every reclaiming full instead: on a
/// parse loop whose trees die one tree later every cohort full reclaims its
/// whole cohort, and a traced minor over a 58 MB young generation costs ~95 ms
/// against ~11 ms untraced (`records_array_20m:parse`). There the full measures
/// 500‰ but a dead born-old tree array refers into the promoted blocks, so a
/// minor would have measured them live and nothing is fed.
pub(super) fn note_full_measured_promotion_survival(
    promoted_bytes: usize,
    live_bytes: usize,
) -> Option<u64> {
    let permille = super::promoted_cohort::survival::survival_permille(promoted_bytes, live_bytes)?;
    if permille < PROMOTE_SURVIVAL_THRESHOLD_PERMILLE {
        LAST_YOUNG_SURVIVAL_PERMILLE.with(|c| c.set(Some(permille)));
    }
    Some(permille)
}

/// A mark-sweep's Eden census measured the young generation (P2, GCPROMO1).
///
/// The sweep walk classifies every Eden byte live or dead from a mark that
/// starts at the roots, so it measures the ratio this predictor describes, and
/// later than the reading it holds. Below [`PROMOTE_SURVIVAL_THRESHOLD_PERMILLE`]
/// it replaces that reading, as a copying minor's own measurement would: the
/// next minor evacuates and measures instead of promoting a dying nursery on a
/// fully-live reading taken before the full (the full also resets the untraced
/// budget, so without this every full re-arms a blind promotion run). At or
/// above the threshold it leaves the reading alone, as
/// [`note_full_measured_promotion_survival`] does: it confirms the promotion.
///
/// Cost on a program whose young generation is live again after the full (the
/// parse loop above): one traced minor per full, after which that minor's own
/// measurement restores the reading.
pub(super) fn note_sweep_measured_young_survival(
    eden_live_bytes: usize,
    eden_dead_bytes: usize,
) -> Option<u64> {
    let classified = eden_live_bytes.saturating_add(eden_dead_bytes);
    if classified == 0 {
        return None;
    }
    let permille = (eden_live_bytes as u64)
        .saturating_mul(1000)
        .checked_div(classified as u64)
        .unwrap_or(0)
        .min(1000);
    if permille < PROMOTE_SURVIVAL_THRESHOLD_PERMILLE {
        LAST_YOUNG_SURVIVAL_PERMILLE.with(|c| c.set(Some(permille)));
        super::note_sweep_measured_young_survival_for_pacing(permille);
    }
    Some(permille)
}

/// How many cycles promoted in place, and how many objects they promoted.
/// The "did the subject actually run?" counters — a green benchmark that never
/// entered the path proves nothing.
pub fn in_place_promotion_cycles() -> u64 {
    IN_PLACE_PROMOTION_CYCLES.with(Cell::get)
}

pub fn in_place_promoted_objects() -> u64 {
    IN_PLACE_PROMOTED_OBJECTS.with(Cell::get)
}

/// Last measured young-survival ratio in permille, or `None` before the first
/// copying minor. Trace/test observability.
pub(crate) fn last_young_survival_permille() -> Option<u64> {
    LAST_YOUNG_SURVIVAL_PERMILLE.with(Cell::get)
}

/// #10169: did the previous copying minor measure the young generation as
/// retained wholesale? This is the in-place promotion signal read directly,
/// without the test-build opt-in that gates the promotion itself, so a
/// scheduling decision elsewhere can key on the measurement alone. `None` —
/// no copying minor has run on this thread — is deliberately `false`.
pub(crate) fn young_generation_measured_retained() -> bool {
    LAST_YOUNG_SURVIVAL_PERMILLE
        .with(Cell::get)
        .is_some_and(|permille| permille >= PROMOTE_SURVIVAL_THRESHOLD_PERMILLE)
}

/// #10169: the complement that is NOT `!measured_retained`: the previous
/// copying minor measured the young generation as mostly garbage. `None` — no
/// measurement yet — is `false` here too, so an unmeasured young generation
/// is neither retained nor dying.
pub(crate) fn young_generation_measured_dying() -> bool {
    LAST_YOUNG_SURVIVAL_PERMILLE
        .with(Cell::get)
        .is_some_and(|permille| permille < PROMOTE_SURVIVAL_THRESHOLD_PERMILLE)
}

#[cfg(test)]
pub(crate) fn promoted_dead_bytes_since_full() -> usize {
    PROMOTED_DEAD_BYTES.with(Cell::get)
}

#[cfg(test)]
thread_local! {
    static TEST_OPT_IN: Cell<bool> = const { Cell::new(false) };
    static TEST_UNTRACED_OPT_IN: Cell<bool> = const { Cell::new(false) };
}

/// Opt this thread's copying minors into the in-place promotion path, and
/// restore the previous state (plus the whole policy state) on drop.
#[cfg(test)]
pub(super) struct InPlacePromotionTestGuard {
    previous_opt_in: bool,
    previous_survival: Option<u64>,
    previous_dead: usize,
    previous_untraced: usize,
    previous_untraced_opt_in: bool,
}

#[cfg(test)]
impl InPlacePromotionTestGuard {
    pub(super) fn enabled(survival_permille: u64) -> Self {
        let guard = Self {
            previous_opt_in: TEST_OPT_IN.replace(true),
            previous_survival: LAST_YOUNG_SURVIVAL_PERMILLE.get(),
            previous_dead: PROMOTED_DEAD_BYTES.get(),
            previous_untraced: UNTRACED_PROMOTED_BYTES.get(),
            previous_untraced_opt_in: TEST_UNTRACED_OPT_IN.get(),
        };
        LAST_YOUNG_SURVIVAL_PERMILLE.with(|c| c.set(Some(survival_permille)));
        PROMOTED_DEAD_BYTES.with(|c| c.set(0));
        guard
    }

    /// Opt into the UNTRACED promotion path as well (#7888): fresh budget, and
    /// a survival ratio in the fully-live regime.
    pub(super) fn untraced() -> Self {
        let guard = Self::enabled(1000);
        UNTRACED_PROMOTED_BYTES.with(|c| c.set(0));
        TEST_UNTRACED_OPT_IN.with(|c| c.set(true));
        guard
    }
}

#[cfg(test)]
impl Drop for InPlacePromotionTestGuard {
    fn drop(&mut self) {
        TEST_OPT_IN.with(|c| c.set(self.previous_opt_in));
        LAST_YOUNG_SURVIVAL_PERMILLE.with(|c| c.set(self.previous_survival));
        PROMOTED_DEAD_BYTES.with(|c| c.set(self.previous_dead));
        UNTRACED_PROMOTED_BYTES.with(|c| c.set(self.previous_untraced));
        TEST_UNTRACED_OPT_IN.with(|c| c.set(self.previous_untraced_opt_in));
    }
}

/// Put the thread back in the state it boots in: no copying minor has run, so
/// nothing has been measured. Distinct from seeding 0 permille — that is a
/// MEASUREMENT of "almost nothing survived", and only this exercises the
/// `None` arm of the decision.
#[cfg(test)]
pub(crate) fn clear_young_survival_for_tests() {
    LAST_YOUNG_SURVIVAL_PERMILLE.with(|c| c.set(None));
}

#[cfg(test)]
pub(crate) fn seed_young_survival_for_tests(permille: u64) {
    LAST_YOUNG_SURVIVAL_PERMILLE.with(|c| c.set(Some(permille)));
}

#[cfg(test)]
pub(super) fn seed_promoted_dead_bytes_for_tests(bytes: usize) {
    PROMOTED_DEAD_BYTES.with(|c| c.set(bytes));
}

#[cfg(test)]
pub(super) fn seed_untraced_promoted_bytes_for_tests(bytes: usize) {
    UNTRACED_PROMOTED_BYTES.with(|c| c.set(bytes));
}
