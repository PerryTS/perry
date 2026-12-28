//! The budgeted collection cycle: starting it, stepping it under a work or
//! time budget, draining it, and the `js_gc_step_*` entries that report its
//! progress.

use super::*;

pub const JS_GC_STEP_STATUS_IDLE: u32 = 0;
pub const JS_GC_STEP_STATUS_ACTIVE: u32 = 1;
pub const JS_GC_STEP_STATUS_COMPLETED: u32 = 2;
pub const JS_GC_STEP_STATUS_SKIPPED: u32 = 3;
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct JsGcStepResult {
    pub status: u32,
    pub phase: u32,
    pub collection_kind: u32,
    pub trigger_kind: u32,
    pub active: u32,
    pub completed: u32,
    pub arena_debt_bytes: u64,
    pub malloc_debt_objects: u64,
    pub old_reclaim_debt_bytes: u64,
}
#[derive(Clone, Copy)]
enum BudgetedGcRebaseline {
    ArenaBytes { pre_in_use: usize },
    MallocCount { pre_count: usize, pre_in_use: usize },
    OldReclaim,
}
struct BudgetedGcCycle {
    state: GcCycleState,
    trigger_kind: GcTriggerKind,
    collection_kind: GcCollectionKind,
    rebaseline: BudgetedGcRebaseline,
    /// Next automatic slice. Caller-requested budgets do not advance it.
    automatic_work_units: usize,
    /// The mature bytes (`mature_reading`) when a full opened, right after its
    /// opening minor, i.e. at its snapshot: the work the full traces, the base
    /// of the pacer's estimate and calibration. 0 for a minor.
    opened_old_bytes: usize,
    /// The pacer (all 0 for a minor), all in the one reading `R*`
    /// (`full_reading`, R-ONE-READING): the goal `R*_open + H`, `H` the headroom
    /// of the arm that owes this full (where that arm's synchronous full would
    /// have run); the hard limit, equal to the goal (R-LIMIT-AT-GOAL); the
    /// reading the pacer last charged growth from; the work units this cycle
    /// has run in bounded steps; and the paced work not yet run because one
    /// step's share is capped at the slice ceiling.
    goal_old_bytes: usize,
    limit_old_bytes: usize,
    paced_old_bytes: usize,
    work_done: usize,
    owed_units: usize,
    /// R-WORK-COUNTS-SWEEP: the units this full's sweep walks, counted on the
    /// heap at the open (`sweep_units_at_open`), and the units its steps ran
    /// before the sweep (the mark's, what the measured rate prices).
    sweep_units: usize,
    mark_done: usize,
    /// A step of this cycle ran unbounded (a drain): its work count is short.
    drained: bool,
    /// R-ASSIST-QUANTUM: the steps allocation paid (`MutatorAssist`), for the
    /// done line.
    assists: usize,
    /// A promoted-cohort full (#10182): the cohort, its bound and the reading
    /// before it, read out at completion (`finish_promoted_cohort_full`).
    cohort: Option<(usize, usize, usize)>,
}

/// R-ARM-OWNS (TRIGFULL1 v2): the arm that owes an old full and its headroom
/// `H = T_a - r_a` (bytes of growth left to the threshold at which the arm's
/// synchronous full runs; 0 when it opens at its threshold). The arm supplies
/// only `H`: the full's goal and limit are `R_open + H`.
#[derive(Clone, Copy, Debug)]
pub(in crate::gc) struct FullOwed {
    pub(in crate::gc) arm: &'static str,
    pub(in crate::gc) headroom: usize,
}

impl FullOwed {
    /// The growth band's arm: `T = baseline + band(baseline)`, `r` the band's
    /// reading (old reclaimable + external old-reclaim bytes).
    pub(in crate::gc) fn band(arm: &'static str) -> Self {
        let baseline = GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(TriggerInput::get);
        let threshold = baseline.saturating_add(
            super::old_reclaim::gc_old_reclaim_growth_band_bytes(baseline),
        );
        Self {
            arm,
            headroom: threshold.saturating_sub(old_reclaim_reading()),
        }
    }

    /// The arena-growth arm: `T` the reading that escalates the next minor, `r`
    /// the old bytes the last collection left. 0 when the arm is due. With
    /// arena-growth pacing disabled no reading escalates: the band.
    pub(in crate::gc) fn growth() -> Self {
        match super::major_pacing::major_pacing_escalation_threshold_bytes() {
            Some(threshold) => Self {
                arm: "growth",
                headroom: threshold
                    .saturating_sub(super::major_pacing::pacing_escalation_reading_bytes()),
            },
            None => Self::band("band"),
        }
    }

    /// Whoever owes the old reclaim now: a byte-pacing arm past its threshold
    /// (asked as at a boundary when `burst_boundary`), else the band.
    pub(in crate::gc) fn now(burst_boundary: bool) -> Self {
        match super::allocation_pacing::owing_arm(burst_boundary) {
            Some((arm, headroom)) => Self { arm, headroom },
            None => Self::band("band"),
        }
    }
}

impl BudgetedGcCycle {
    /// R-ARM-OWNS one pacer (TRIGFULL1 v2): the share of an old full's
    /// remaining work that the growth of `R*` since the last step owes:
    /// `U_rem x dR* / max(goal - R*_paced, dR*)`, so the full completes by the
    /// goal at a steady growth rate (Go's and G1's pacer shape). Past the goal
    /// the whole remainder is owed. An estimate short of the real work is paid
    /// by the limit drain, not by every step. A share above the slice ceiling
    /// stays owed for the next step; a step never runs longer than the ceiling.
    /// R-ONE-READING: `R*` is the reading every limit ask reads, so between
    /// minors every young byte and every direct old birth moves the pacer; a
    /// minor or a sweep that frees bytes lowers `R*` and the reset below hands
    /// that headroom back.
    fn paced_share(&mut self) -> usize {
        if self.opened_old_bytes == 0 {
            return 0;
        }
        #[cfg(test)]
        if budgeted_test::PACE_PROPORTIONAL_SABOTAGED.with(Cell::get) {
            return 0;
        }
        let reading = full_reading();
        #[cfg(test)]
        let reading = if budgeted_test::PACE_OLD_ONLY_SABOTAGED.with(Cell::get) {
            FullReading {
                promote: 0,
                ..reading
            }
        } else {
            reading
        };
        let reading = reading.total();
        if reading < self.paced_old_bytes {
            self.paced_old_bytes = reading;
        }
        let growth = reading - self.paced_old_bytes;
        if growth > 0 {
            let remaining = self.remaining_units();
            let headroom = self
                .goal_old_bytes
                .saturating_sub(self.paced_old_bytes)
                .max(growth);
            let share = ((remaining as u128 * growth as u128) / headroom as u128) as usize;
            #[cfg(test)]
            budgeted_test::PACED_UNITS.with(|c| c.set(c.get().saturating_add(share)));
            self.owed_units = self.owed_units.saturating_add(share);
            self.paced_old_bytes = reading;
        }
        self.owed_units.min(GC_AUTOMATIC_WORK_UNITS_CEILING)
    }

    /// Account one step's budget: bounded work counts toward the estimate and
    /// pays the owed share; an unbounded one marks the count short.
    fn note_step_work(&mut self, work_units: usize, in_sweep: bool) {
        if work_units == usize::MAX {
            self.drained = true;
            self.owed_units = 0;
            return;
        }
        self.work_done = self.work_done.saturating_add(work_units);
        if !in_sweep {
            self.mark_done = self.mark_done.saturating_add(work_units);
        }
        self.owed_units = self.owed_units.saturating_sub(work_units);
    }

    /// R-WORK-COUNTS-SWEEP: `U_rem`, the work this full still owes, from its
    /// open: the mark's part (old bytes at the open over the measured old
    /// bytes per mark unit, less the mark units run; none once the sweep
    /// began) plus the sweep's units counted on the heap at the open, less the
    /// units the sweep has walked (none once it is done); plus one slice
    /// ceiling per step boundary still ahead (`steps_left`: a step ends at
    /// every phase and sweep-subphase boundary and spends its whole budget,
    /// so each boundary costs at most one slice beyond the units). Every term
    /// only falls, so `U_rem` never steps up, at the mark -> sweep transition
    /// included.
    fn remaining_units(&self) -> usize {
        let phase = self.state.phase().ffi_code();
        let sweep = GcCyclePhase::Sweep.ffi_code();
        let mark = if phase < sweep {
            let bytes_per_unit = FULL_BYTES_PER_WORK_UNIT
                .try_with(Cell::get)
                .unwrap_or(1)
                .max(1);
            (self.opened_old_bytes / bytes_per_unit).saturating_sub(self.mark_done)
        } else {
            0
        };
        let swept = if phase < sweep {
            0
        } else {
            self.state.sweep_units_walked()
        };
        let sweep_rem = if phase > sweep {
            0
        } else {
            self.sweep_units.saturating_sub(swept)
        };
        mark.saturating_add(sweep_rem).saturating_add(
            self.state
                .steps_left()
                .saturating_mul(GC_AUTOMATIC_WORK_UNITS_CEILING),
        )
    }

    /// At completion: how many old bytes one unit of this full's work covered,
    /// the next full's estimate (measured, per thread; a drained cycle's count
    /// is short and is not used).
    fn calibrate_pacer(&self) {
        // R-WORK-COUNTS-SWEEP: the sweep's units are counted on the heap, so
        // the measured rate prices the mark alone.
        if self.opened_old_bytes == 0 || self.drained || self.mark_done == 0 {
            return;
        }
        FULL_BYTES_PER_WORK_UNIT.with(|c| c.set((self.opened_old_bytes / self.mark_done).max(1)));
    }
}

crate::perry_thread_local! {
    /// R-PACE-OLD (D2): old bytes one work unit of the last completed
    /// old-reclaim full covered. Before any: the assist controller's gain.
    static FULL_BYTES_PER_WORK_UNIT: Cell<usize> =
        const { Cell::new(GC_ASSIST_DEBT_BYTES_PER_WORK_UNIT as usize) };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gc) enum BudgetedGcTrigger {
    OldReclaim,
    ArenaBytes,
    /// The young-generation scavenge cap ([`young_scavenge_cap_due`]).
    ///
    /// Split out of `ArenaBytes` by #7909. Every *collection* treats the two
    /// identically — the split exists solely so the budgeted stepper can tell
    /// them apart at the moment it decides whether to START a cycle, because
    /// the quantity this one tests (`copying_from_space_in_use_bytes`) is one
    /// a budgeted low-pause NON-MOVING cycle cannot lower: a non-moving minor
    /// sweeps in place and leaves from-space occupied (see `nursery_cap_active`
    /// in `gc/policy/nursery_cap.rs`, which gates [`young_scavenge_cap_due`]).
    YoungScavengeCap,
    MallocCount,
}
crate::perry_thread_local! {
    static GC_BUDGETED_CYCLE: RefCell<Option<BudgetedGcCycle>> = const { RefCell::new(None) };
    pub(super) static GC_BUDGETED_CYCLE_ACTIVE: TriggerInput<bool> = const { TriggerInput::new(false) };
    pub(super) static GC_BUDGETED_STEP_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn gc_budgeted_cycle_active() -> bool {
    GC_BUDGETED_CYCLE_ACTIVE.with(TriggerInput::get)
}

/// Whether the open budgeted cycle is a full (it pays old reclaim). Read only
/// at a burst boundary, never on an allocation path.
pub(in crate::gc) fn gc_budgeted_full_cycle_active() -> bool {
    gc_budgeted_cycle_active()
        && GC_BUDGETED_CYCLE.with(|slot| {
            slot.borrow()
                .as_ref()
                .is_some_and(|cycle| matches!(cycle.collection_kind, GcCollectionKind::Full))
        })
}

/// R-MINOR-IN-CYCLE (TRIGFULL1): an open budgeted full past its snapshot holds
/// the young space outside itself, so a copying minor may run beside it.
pub(in crate::gc) fn gc_budgeted_full_holds_young_out() -> bool {
    gc_budgeted_cycle_active()
        && GC_BUDGETED_CYCLE.with(|slot| {
            slot.try_borrow().is_ok_and(|slot| {
                slot.as_ref().is_some_and(|cycle| {
                    matches!(cycle.collection_kind, GcCollectionKind::Full)
                        && cycle.state.holds_young_out()
                })
            })
        })
}

/// R-ASSIST-QUANTUM (TRIGFULL1 assist step): while an old full with a pacer is
/// open, the inline bump limit is also capped at `offset + q`, so allocation
/// trips one assist slice every `q` bytes. `q` is the growth of `R*` whose
/// pacer share is one slice ceiling `C`: `q = C x (goal - R*) / U_rem`
/// (`paced_share`'s formula solved for a share of `C`), floored at one page.
/// Past the estimate (`U_rem = 0`) the formula owes nothing per byte, so the
/// quantum is the whole headroom (no cap below it). Recomputed wherever the
/// limit is (`allocation_limit`): every slow-path entry and every
/// `refresh_inline_allocation_limit` (open, each step, close). `None`: no old
/// full open, the limit is the block's.
#[inline(always)]
pub(crate) fn open_full_assist_quantum() -> Option<usize> {
    // `try_with`: the limit is also refreshed when a dropped cycle finishes
    // during thread teardown, after this thread's locals are gone.
    if !GC_BUDGETED_CYCLE_ACTIVE
        .try_with(TriggerInput::get)
        .unwrap_or(false)
    {
        return None;
    }
    open_full_assist_quantum_cycle()
}

#[cold]
#[inline(never)]
fn open_full_assist_quantum_cycle() -> Option<usize> {
    #[cfg(test)]
    if budgeted_test::ASSIST_QUANTUM_SABOTAGED.with(Cell::get) {
        return None;
    }
    let (remaining, goal) = GC_BUDGETED_CYCLE
        .try_with(|slot| {
            slot.try_borrow().ok().and_then(|slot| {
                slot.as_ref()
                    .filter(|c| matches!(c.collection_kind, GcCollectionKind::Full))
                    .filter(|c| c.opened_old_bytes != 0)
                    .map(|c| (c.remaining_units(), c.goal_old_bytes))
            })
        })
        .ok()
        .flatten()?;
    let remaining = remaining.max(1);
    let headroom = goal.saturating_sub(full_reading().total());
    let q = (GC_AUTOMATIC_WORK_UNITS_CEILING as u128 * headroom as u128) / remaining as u128;
    Some((q.min(usize::MAX as u128) as usize).max(ASSIST_QUANTUM_FLOOR_BYTES))
}

/// One page: v2's existing pacing floor (an allocation stall at most every
/// page), not a tuning knob.
const ASSIST_QUANTUM_FLOOR_BYTES: usize = 4096;

/// The mature bytes an old full traces (`R` of R-ARM-OWNS): its work base.
fn mature_reading() -> usize {
    super::super::allocation_pacing::mature_resident_bytes()
}

/// R-ONE-READING (TRIGFULL1 assist step): the one reading `R*` of an open old
/// full, `old + promote`: the mature bytes plus what a minor run now can move
/// into old (`promotable_young_bytes`). The pacer and every limit ask read it,
/// so a cycle paced to finish by `R* = goal` is finished before a limit ask
/// can fire. Young garbage counts as if it could survive: that is the limit's
/// own bound, so the pacer charges it too.
#[derive(Clone, Copy, Debug)]
struct FullReading {
    old: usize,
    promote: usize,
}

impl FullReading {
    fn total(self) -> usize {
        self.old.saturating_add(self.promote)
    }
}

fn full_reading() -> FullReading {
    FullReading {
        old: mature_reading(),
        promote: promotable_young_bytes(),
    }
}

/// The old-reclaim band's reading: reclaimable old-gen bytes plus external
/// side-buffer bytes (#6010).
fn old_reclaim_reading() -> usize {
    old_gen_reclaimable_pressure_bytes().saturating_add(external_side_old_reclaim_pressure_bytes())
}

/// R-PACE-OLD (TRIGFULL1): the minor that just ran beside the open full pays
/// it. The minor is where old grows (promotion), so it is where the full is
/// paced: one automatic slice carrying the pacer's share
/// (`BudgetedGcCycle::paced_share`, at most `GC_AUTOMATIC_WORK_UNITS_CEILING`),
/// beside the allocation assists, which carry it too. Hard limit
/// (`drain_open_full_past_limit`): the reported drain. Never an allocation stall.
pub(in crate::gc) fn pace_open_full_after_minor() {
    let open = GC_BUDGETED_CYCLE.with(|slot| {
        slot.try_borrow().ok().is_some_and(|slot| {
            slot.as_ref()
                .is_some_and(|cycle| matches!(cycle.collection_kind, GcCollectionKind::Full))
        })
    });
    if !open || ask_open_full_limit(LimitAsk::Minor) {
        return;
    }
    #[cfg(test)]
    if budgeted_test::PACE_SLICE_SABOTAGED.with(Cell::get) {
        return;
    }
    let log = super::super::telemetry::gc_log_enabled();
    let before = log.then(pacer_reading).flatten();
    let started = log.then(Instant::now);
    let _ = gc_budgeted_step_work_units_inner_with_progress(
        GC_MUTATOR_ASSIST_WORK_UNITS,
        GcProgressKind::NormalIncremental,
        true,
    );
    // PERRY_GC_LOG: one line per in-cycle minor's slice (units it ran, what
    // stays owed, the band's reading against the goal and the limit).
    if let (Some((done, _, r, goal, limit)), Some(started)) = (before, started) {
        let after = pacer_reading();
        eprintln!(
            "[gc-log] kind=pace units={} owed={} reading={} old={} promote={} goal={goal} limit={limit} completed={} slice_us={}",
            after.map_or(0, |a| a.0.saturating_sub(done)),
            after.map_or(0, |a| a.1),
            r.total(),
            r.old,
            r.promote,
            after.is_none(),
            started.elapsed().as_micros()
        );
    }
}

/// `(work_done, owed_units, reading, goal, limit)` of the open full, for the log.
fn pacer_reading() -> Option<(usize, usize, FullReading, usize, usize)> {
    GC_BUDGETED_CYCLE.with(|slot| {
        slot.try_borrow().ok().and_then(|slot| {
            slot.as_ref().map(|c| {
                (
                    c.work_done,
                    c.owed_units,
                    full_reading(),
                    c.goal_old_bytes,
                    c.limit_old_bytes,
                )
            })
        })
    })
}

/// R-LIMIT-AT-GOAL + R-LIMIT-ASKED (TRIGFULL1 v2 step 1b): an open old full
/// whose reading `R` reached its limit (= its goal, where the arm that owes it
/// would have run the synchronous full) is finished as the reported drain:
/// that synchronous full, less the work already done. The limit is asked
/// wherever `R` can pass it: at the open itself (only fulls opened ahead,
/// `H > 0`, open: R-AT-THRESHOLD-IS-SYNC), after each in-cycle minor, at each
/// allocation-point growth (arena block refill, large birth, malloc birth:
/// `gc_check_trigger`), and at the external birth that crosses the headroom
/// left (the birth step counter, re-armed at each ask that finds headroom).
/// At a declared precise safepoint the drain runs there (`by=limit`).
/// Elsewhere it is the #11873 deferral, unchanged: the precise safepoint is
/// armed and asks again first thing; once old has grown the deferral slack
/// past that point without one, the allocation point drains (`by=valve`).
/// Draining an open snapshot cycle scans no stack conservatively: its roots
/// were taken at the open, later births are born marked. Returns whether it
/// drained.
/// Where the limit is asked; whether the point is precise follows from it.
#[derive(Clone, Copy, Debug)]
pub(in crate::gc) enum LimitAsk {
    /// At an open whose point is not known to be precise (a minor's
    /// escalation, a step's pressure start): precise at a declared safepoint.
    Open,
    /// After a minor inside the open full: always at a precise safepoint.
    Minor,
    /// A precise safepoint: first thing at its poll, or the open of the
    /// safepoint arm (old reclaim, promoted cohort) there.
    Safepoint,
    /// An allocation point (`gc_check_trigger`): not precise.
    Alloc,
    /// R-LIMIT-COUNTS-PROMOTION: before a minor enters the open full
    /// (`minor_in_cycle::enter`). The reading is `R*` as at every ask
    /// (R-ONE-READING), which counts what the minor can promote: past the
    /// limit the full drains first and the minor runs with no full open.
    /// Precise at a declared safepoint, else the #11873 deferral.
    PreMinor,
}

/// R-LIMIT-COUNTS-PROMOTION: `P`, the most a minor run now can move into old
/// (the `promote` part of `R*`, R-ONE-READING):
/// the from-space in use (Eden and the active survivor space, the copy's upper
/// bound) plus the young large leaves it would retag old. Read from the heap
/// at the ask.
fn promotable_young_bytes() -> usize {
    #[cfg(test)]
    if budgeted_test::PROMOTION_UNCOUNTED_SABOTAGED.with(Cell::get) {
        return 0;
    }
    crate::arena::copying_from_space_in_use_bytes()
        .saturating_add(crate::arena::young_large_in_use_bytes())
}

pub(in crate::gc) fn ask_open_full_limit(at: LimitAsk) -> bool {
    #[cfg(test)]
    if budgeted_test::LIMIT_ASKED_SABOTAGED.with(Cell::get) && !matches!(at, LimitAsk::Minor) {
        return false;
    }
    let limit = GC_BUDGETED_CYCLE.with(|slot| {
        slot.try_borrow().ok().and_then(|slot| {
            slot.as_ref()
                .filter(|cycle| cycle.limit_old_bytes != 0)
                .map(|cycle| cycle.limit_old_bytes)
        })
    });
    let Some(limit) = limit else {
        return false;
    };
    #[cfg(test)]
    if budgeted_test::LIMIT_SABOTAGED.with(Cell::get) {
        return false;
    }
    // R-ONE-READING: every ask reads `R*`, the reading the pacer paces by.
    let FullReading { old, promote } = full_reading();
    let reading = old.saturating_add(promote);
    if reading < limit {
        super::external_side::ask_limit_at_external_birth(limit - reading);
        return false;
    }
    let precise = match at {
        LimitAsk::Minor | LimitAsk::Safepoint => true,
        LimitAsk::Alloc => false,
        LimitAsk::Open | LimitAsk::PreMinor => GC_AT_DECLARED_SAFEPOINT.with(Cell::get),
    };
    if !precise && super::old_reclaim::defer_open_full_limit_to_precise_safepoint() {
        return false;
    }
    #[cfg(test)]
    budgeted_test::LIMIT_DRAINS.with(|c| c.set(c.get() + 1));
    if super::super::telemetry::gc_log_enabled() {
        eprintln!(
            "[gc-log] kind=limit at={at:?} reading={reading} limit={limit} old={old} promote={promote}"
        );
    }
    gc_drain_active_budgeted_cycle(if precise { "limit" } else { "valve" });
    true
}

/// Fixture view of the open full's pacer: `(work_done, owed_units)`.
#[cfg(test)]
pub(in crate::gc) fn test_open_full_pacer() -> Option<(usize, usize)> {
    GC_BUDGETED_CYCLE.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|cycle| (cycle.work_done, cycle.owed_units))
    })
}

/// Fixture view of the open full's `(U_rem, sweep units)`.
#[cfg(test)]
pub(in crate::gc) fn test_open_full_remaining() -> Option<(usize, usize)> {
    GC_BUDGETED_CYCLE.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|cycle| (cycle.remaining_units(), cycle.sweep_units))
    })
}

/// Fixture view of the open full's goal: `(R_open, goal, limit)`.
#[cfg(test)]
pub(in crate::gc) fn test_open_full_goal() -> Option<(usize, usize, usize)> {
    GC_BUDGETED_CYCLE.with(|slot| {
        slot.borrow().as_ref().map(|cycle| {
            (
                cycle.opened_old_bytes,
                cycle.goal_old_bytes,
                cycle.limit_old_bytes,
            )
        })
    })
}

/// Fixture: the reading `R*` an open old full is paced and limited by.
#[cfg(test)]
pub(in crate::gc) fn test_mature_reading() -> usize {
    full_reading().total()
}

/// Fixture: charge the open full's pacer now (no step runs):
/// `(work_done, owed_units)` after the charge.
#[cfg(test)]
pub(in crate::gc) fn test_charge_pacer() -> Option<(usize, usize)> {
    GC_BUDGETED_CYCLE.with(|slot| {
        slot.borrow_mut().as_mut().map(|cycle| {
            let _ = cycle.paced_share();
            (cycle.work_done, cycle.owed_units)
        })
    })
}

/// Fixture: the two parts `(old, promote)` of `R*`.
#[cfg(test)]
pub(in crate::gc) fn test_full_reading_parts() -> (usize, usize) {
    let r = full_reading();
    (r.old, r.promote)
}

/// Fixture: one allocation assist of `units`.
#[cfg(test)]
pub(in crate::gc) fn test_assist_step(units: usize) {
    let _ =
        gc_mutator_assist_step_work_units_inner_with_progress(units, GcProgressKind::MutatorAssist);
}

/// Fixture: the safepoint arm's open (its ask at the open included) at a
/// declared precise safepoint, for an arm with headroom `headroom`.
#[cfg(test)]
pub(in crate::gc) fn test_open_old_full_at_safepoint(headroom: usize) -> bool {
    let _declared = super::safepoint::DeclaredSafepointGuard::enter();
    gc_safepoint_try_open_old_reclaim(FullOwed {
        arm: "fixture",
        headroom,
    })
}

/// Fixture: the automatic slice ceiling.
#[cfg(test)]
pub(in crate::gc) fn test_open_full_assists() -> Option<usize> {
    GC_BUDGETED_CYCLE.with(|slot| slot.borrow().as_ref().map(|c| c.assists))
}

#[cfg(test)]
pub(in crate::gc) fn test_automatic_work_units_ceiling() -> usize {
    GC_AUTOMATIC_WORK_UNITS_CEILING
}

/// Fixture: set the pacer's measured bytes per work unit; returns the old one.
#[cfg(test)]
pub(in crate::gc) fn test_set_full_bytes_per_work_unit(bytes: usize) -> usize {
    FULL_BYTES_PER_WORK_UNIT.with(|c| c.replace(bytes))
}

/// Fixture switches and counters for R-PACE-OLD (thread-local).
#[cfg(test)]
pub(in crate::gc) mod budgeted_test {
    thread_local! {
        /// Sabotage: no assist quantum (the inline limit is the block's while
        /// an old full is open, as before R-ASSIST-QUANTUM).
        pub(in crate::gc) static ASSIST_QUANTUM_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// The largest budget an allocation assist step ran with.
        pub(in crate::gc) static MAX_ASSIST_UNITS: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
        /// Sabotage: an open full blocks the precise safepoint again.
        pub(in crate::gc) static SAFEPOINT_BLOCK_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: a minor beside the open full pays it no slice.
        pub(in crate::gc) static PACE_SLICE_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the pacer reads old growth only (`R`, not `R*`), as
        /// before R-ONE-READING.
        pub(in crate::gc) static PACE_OLD_ONLY_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the pacer owes nothing (one flat slice per step).
        pub(in crate::gc) static PACE_PROPORTIONAL_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: every full takes its goal from the growth band
        /// (`baseline + band`), whatever arm owes it (v1).
        pub(in crate::gc) static GOAL_FROM_BAND_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the park opens a budgeted full at `H = 0` (before
        /// R-PARK-AT-THRESHOLD-IS-SYNC).
        pub(in crate::gc) static PARK_AT_THRESHOLD_SYNC_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the sweep's units join the owed work only once the
        /// sweep is built (before R-WORK-COUNTS-SWEEP).
        pub(in crate::gc) static SWEEP_TERM_AT_BUILD_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        pub(in crate::gc) static SWEEP_TERM_PENDING: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the safepoint runs its synchronous old-reclaim full again.
        pub(in crate::gc) static TRIG_OPEN_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the assist's arena-debt drain applies to an open old
        /// full again (two limits).
        pub(in crate::gc) static ONE_LIMIT_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: no hard limit.
        pub(in crate::gc) static LIMIT_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the limit is asked only after in-cycle minors (step 1),
        /// not at the open nor at the growth points between minors.
        pub(in crate::gc) static LIMIT_ASKED_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: an escalating minor opens a budgeted full with the band's
        /// headroom (before R-ESCALATION-IS-SYNC).
        pub(in crate::gc) static ESCALATION_OPENS_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: an arm at its threshold (H = 0) opens a budgeted cycle
        /// (step 1b) instead of its caller's synchronous full.
        pub(in crate::gc) static AT_THRESHOLD_SYNC_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// Sabotage: the ask before a minor reads `R` alone (`P` = 0), as
        /// before R-LIMIT-COUNTS-PROMOTION.
        pub(in crate::gc) static PROMOTION_UNCOUNTED_SABOTAGED: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
        /// The reading `R` right after the last drain on this thread finished
        /// its full (what that full kept).
        pub(in crate::gc) static DRAIN_OLD_AFTER: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
        /// Units the pacer charged on this thread (every share, paid or owed).
        pub(in crate::gc) static PACED_UNITS: std::cell::Cell<usize> =
            const { std::cell::Cell::new(0) };
        /// `by=limit` drains on this thread.
        pub(in crate::gc) static LIMIT_DRAINS: std::cell::Cell<u64> =
            const { std::cell::Cell::new(0) };
    }
}

/// GCCONC slice 3 P4: the most an automatic slice grows to (64 assist slices).
pub(super) const GC_AUTOMATIC_WORK_UNITS_CEILING: usize = GC_MUTATOR_ASSIST_WORK_UNITS << 6;

fn gc_budgeted_start_blocked() -> bool {
    // EXPERIMENT B STEP III: no sliced cycle on the page heap (marking is one
    // stop, SATB off): a budgeted start is always refused, as it already is
    // in every compiled program.
    crate::pheap::full_only()
        || gc_start_guards_hold()
        || registered_root_scanners_block_budgeted_gc()
}

/// EXPERIMENT B STEP III: the start guards alone (what a synchronous full at
/// the park must also respect).
fn gc_start_guards_hold() -> bool {
    GC_FLAGS.with(|f| f.get()) & (GC_FLAG_IN_ALLOC | GC_FLAG_SUPPRESSED) != 0
        || gc_blocked_by_unsafe_zone()
        || GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() != 0)
}

fn gc_budgeted_resume_blocked() -> bool {
    GC_FLAGS.with(|f| f.get()) & GC_FLAG_SUPPRESSED != 0
        || gc_blocked_by_unsafe_zone()
        || GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() != 0)
        || registered_root_scanners_block_budgeted_gc()
}

struct BudgetedGcStepGuard;

impl BudgetedGcStepGuard {
    fn enter() -> Option<Self> {
        super::allocation_pacing::checkpoint();
        GC_BUDGETED_STEP_ACTIVE.with(|active| {
            if active.get() {
                None
            } else {
                active.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for BudgetedGcStepGuard {
    fn drop(&mut self) {
        GC_BUDGETED_STEP_ACTIVE.with(|active| active.set(false));
    }
}

fn gc_start_budgeted_full_cycle(
    trigger_kind: GcTriggerKind,
    rebaseline: BudgetedGcRebaseline,
    progress_kind: GcProgressKind,
    owed: FullOwed,
) -> BudgetedGcCycle {
    gc_start_budgeted_full_cycle_with(
        trigger_kind,
        rebaseline,
        progress_kind,
        owed,
        OpeningMinor::Run,
    )
}

/// Whether a budgeted full runs its own opening minor.
#[derive(Clone, Copy)]
enum OpeningMinor {
    Run,
    /// The minor that just ran at this point is the opening minor.
    AlreadyRan,
}

/// R-WORK-COUNTS-SWEEP: the units the sweep of a full opened now walks, read
/// off the heap in the sweep's own unit: one per old object registered on an
/// old page (the headers the arena sweep walks; an object overlapping `k`
/// pages is counted `k` times, so the count exceeds the walk by at most the
/// old pages such objects span) and one per malloc header (the malloc sweep).
fn sweep_units_at_open() -> usize {
    crate::arena::old_page_summary()
        .object_count
        .saturating_add(malloc_object_count())
}

/// [`gc_start_budgeted_full_cycle`], with or without its own opening minor.
fn gc_start_budgeted_full_cycle_with(
    trigger_kind: GcTriggerKind,
    rebaseline: BudgetedGcRebaseline,
    progress_kind: GcProgressKind,
    owed: FullOwed,
    opening: OpeningMinor,
) -> BudgetedGcCycle {
    // #9231: budgeted cycles construct GcCycleState directly instead of
    // entering through gc_collect_{minor,full}_with_trigger, so the lazy
    // stack-map index must be built here while allocation is still legal.
    // Otherwise the first root-scan step reaches #9182's fail-closed guard
    // with an owed index and aborts.
    crate::arena::sync_inline_arena_state();
    super::roots::ensure_stack_maps_built();
    // GCCONC slice 3: the cycle opens on a minor. The copy empties Eden, so
    // the snapshot taken next (roots, TAMS, SATB arm: one pause) starts with
    // every survivor already out of the nursery. Opening without it is sound
    // (R-YOUNG-ROOT's region scan walks Eden too) but measured dearer: the
    // snapshot then seeds every Eden object's young referents, and the cycle
    // marks the populated Eden the copy would have emptied (gcs800 +1%
    // instructions and a longer pause, agent 11). It is a pause of this
    // low-pause cycle: a fallback (non-copying) minor takes the low-pause
    // veto and moves nothing (no old-page defrag, no heap rewrite).
    if super::super::gen_gc_enabled() && matches!(opening, OpeningMinor::Run) {
        let minor_started = std::time::Instant::now();
        let _ = super::super::gc_collect_minor_with_trigger_inner(
            GcTriggerSnapshot::capture(trigger_kind),
            super::super::FullEscalation::Refused,
            super::super::CopyingFastPath::Allowed,
            super::super::FallbackMoves::LowPause,
        );
        super::instruments::note_start_minor_duration(
            minor_started
                .elapsed()
                .as_micros()
                .min(u128::from(u64::MAX)) as u64,
        );
    }
    super::diagnostic_hooks::before_collection();
    // R-ARM-OWNS (TRIGFULL1 v2) + R-ONE-READING: one reading `R*` for the
    // cycle; the arm that owes the full supplies only its headroom H.
    // goal = R*_open + H, limit = goal. The work base stays the mature bytes.
    let open_reading = full_reading();
    let opened_old_bytes = open_reading.old.max(1);
    let opened_reading = open_reading.total().max(1);
    let sweep_units = sweep_units_at_open();
    #[cfg(test)]
    let sweep_units = if budgeted_test::SWEEP_TERM_AT_BUILD_SABOTAGED.with(Cell::get) {
        budgeted_test::SWEEP_TERM_PENDING.with(|c| c.set(true));
        0
    } else {
        sweep_units
    };
    let goal = opened_reading.saturating_add(owed.headroom);
    #[cfg(test)]
    let goal = if budgeted_test::GOAL_FROM_BAND_SABOTAGED.with(Cell::get) {
        let baseline = GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(TriggerInput::get);
        baseline.saturating_add(super::old_reclaim::gc_old_reclaim_growth_band_bytes(
            baseline,
        ))
    } else {
        goal
    };
    if super::super::telemetry::gc_log_enabled() {
        eprintln!(
            "[gc-log] kind=open arm={} trigger={trigger_kind:?} reading={opened_reading} H={} goal={goal} old={} promote={} units_sweep={sweep_units}",
            owed.arm, owed.headroom, open_reading.old, open_reading.promote
        );
    }
    let mut state = GcCycleState::new_full(GcTriggerSnapshot::capture(trigger_kind));
    state.set_progress_kind(progress_kind);
    BudgetedGcCycle {
        collection_kind: state.collection_kind(),
        state,
        trigger_kind,
        rebaseline,
        automatic_work_units: GC_MUTATOR_ASSIST_WORK_UNITS,
        opened_old_bytes,
        goal_old_bytes: goal,
        limit_old_bytes: goal,
        paced_old_bytes: opened_reading,
        work_done: 0,
        owed_units: 0,
        sweep_units,
        mark_done: 0,
        drained: false,
        assists: 0,
        cohort: None,
    }
}

fn gc_start_budgeted_minor_fallback_cycle(
    trigger_kind: GcTriggerKind,
    rebaseline: BudgetedGcRebaseline,
    progress_kind: GcProgressKind,
) -> BudgetedGcCycle {
    gc_start_budgeted_minor_fallback_cycle_with_snapshot(
        GcTriggerSnapshot::capture(trigger_kind),
        rebaseline,
        progress_kind,
    )
}

fn gc_start_budgeted_minor_fallback_cycle_with_snapshot(
    trigger: GcTriggerSnapshot,
    rebaseline: BudgetedGcRebaseline,
    progress_kind: GcProgressKind,
) -> BudgetedGcCycle {
    crate::snap_funnel!(Gc);
    // Same direct-constructor path as gc_start_budgeted_full_cycle above.
    crate::arena::sync_inline_arena_state();
    super::roots::ensure_stack_maps_built();
    super::diagnostic_hooks::before_collection();
    let prev_in_alloc = GC_FLAGS.with(|f| {
        let prev = f.get();
        f.set(prev | GC_FLAG_IN_ALLOC);
        prev & GC_FLAG_IN_ALLOC
    });
    let mut trace = crate::gc::diagnostic_hooks::start_trace(GcCollectionKind::Minor, trigger);
    if let Some(trace) = trace.as_mut() {
        trace.progress_kind = progress_kind;
    }
    let start = Instant::now();
    crate::arena::old_pages_begin_gc_cycle();
    clear_mark_seeds();
    let previous_pause_us = gc_last_pause_us();
    let current_rss_bytes = crate::process::get_rss_bytes();
    let low_pause_non_moving = progress_kind.is_budgeted();
    // The move veto has two controllers (#7611): `low_pause_non_moving` (behavioural test
    // `budgeted_low_pause_minor_does_not_evacuate`) and the imprecise-point
    // veto (`an_imprecise_point_moves_no_object`), both in `evacuation_veto`.
    let move_veto = evacuation_veto(low_pause_non_moving);
    let evacuation_policy_allowed = move_veto.is_none();
    let force_evacuation = evacuation_policy_allowed && gc_force_evacuate_enabled();
    let evacuation_policy_disabled_reason = move_veto.unwrap_or(EVACUATION_POLICY_DISABLED_REASON);
    let old_page_selection = if evacuation_policy_allowed && old_to_young_tracking_complete() {
        select_old_page_defrag_pages(force_evacuation)
    } else {
        OldPageDefragSelection::default()
    };
    let old_page_source_blocks =
        crate::arena::old_arena_source_blocks_for_pages(&old_page_selection.pages);
    let state = GcCycleState::new_minor_fallback(
        trigger,
        trace,
        start,
        progress_kind,
        prev_in_alloc,
        previous_pause_us,
        current_rss_bytes,
        evacuation_policy_allowed,
        force_evacuation,
        evacuation_policy_disabled_reason,
        old_page_selection,
        old_page_source_blocks,
    );
    BudgetedGcCycle {
        collection_kind: state.collection_kind(),
        state,
        trigger_kind: trigger.kind,
        rebaseline,
        automatic_work_units: GC_MUTATOR_ASSIST_WORK_UNITS,
        opened_old_bytes: 0,
        sweep_units: 0,
        mark_done: 0,
        goal_old_bytes: 0,
        limit_old_bytes: 0,
        paced_old_bytes: 0,
        work_done: 0,
        owed_units: 0,
        drained: false,
        assists: 0,
        cohort: None,
    }
}

#[cfg(test)]
pub(in crate::gc) fn test_start_budgeted_minor_fallback_state_with_trace(
    trigger_kind: GcTriggerKind,
    progress_kind: GcProgressKind,
) -> GcCycleState {
    let trigger = GcTriggerSnapshot {
        kind: trigger_kind,
        steps_before: Some(GcStepSnapshot::current()),
    };
    let cycle = gc_start_budgeted_minor_fallback_cycle_with_snapshot(
        trigger,
        BudgetedGcRebaseline::ArenaBytes {
            pre_in_use: crate::arena::arena_in_use_bytes(),
        },
        progress_kind,
    );
    cycle.state
}

fn gc_start_budgeted_cycle_for_pressure(progress_kind: GcProgressKind) -> Option<BudgetedGcCycle> {
    let trigger = gc_budgeted_due_trigger()?;
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    Some(match trigger {
        BudgetedGcTrigger::OldReclaim => {
            let owed = FullOwed::now(super::allocation_pacing::BurstBoundaryGuard::active());
            GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
            gc_start_budgeted_full_cycle(
                GcTriggerKind::OldGenBytes,
                BudgetedGcRebaseline::OldReclaim,
                progress_kind,
                owed,
            )
        }
        // #7909: identical treatment — a cycle that DOES start for nursery
        // pressure (a non-budgeted one, which can evacuate) is the same
        // arena-bytes collection it always was.
        BudgetedGcTrigger::ArenaBytes | BudgetedGcTrigger::YoungScavengeCap => {
            let rebaseline = BudgetedGcRebaseline::ArenaBytes {
                pre_in_use: crate::arena::arena_in_use_bytes(),
            };
            // Major-GC pacing: escalate to a full when arena live-bytes grew
            // past K× the last full's live set — the non-moving minor can't free
            // array-growth forwarding stubs (see `arena_growth_full_escalation_due`).
            if gen_gc_enabled() && !arena_growth_full_escalation_due() {
                gc_start_budgeted_minor_fallback_cycle(
                    GcTriggerKind::ArenaBytes,
                    rebaseline,
                    progress_kind,
                )
            } else {
                gc_start_budgeted_full_cycle(
                    GcTriggerKind::ArenaBytes,
                    rebaseline,
                    progress_kind,
                    FullOwed::growth(),
                )
            }
        }
        BudgetedGcTrigger::MallocCount => {
            let rebaseline = BudgetedGcRebaseline::MallocCount {
                pre_count: malloc_object_count(),
                pre_in_use: crate::arena::arena_in_use_bytes(),
            };
            // Major-GC pacing (malloc-count trigger twin of the ArenaBytes branch).
            if gen_gc_enabled() && !arena_growth_full_escalation_due() {
                gc_start_budgeted_minor_fallback_cycle(
                    GcTriggerKind::MallocCount,
                    rebaseline,
                    progress_kind,
                )
            } else {
                gc_start_budgeted_full_cycle(
                    GcTriggerKind::MallocCount,
                    rebaseline,
                    progress_kind,
                    FullOwed::growth(),
                )
            }
        }
    })
}

/// What one budgeted step decided, without the debt figures.
///
/// The step machinery returns this; only callers that hand a
/// [`JsGcStepResult`] to someone attach the debt, through
/// [`GcStepReport::with_debt`]. The runtime's own polls (regex quanta, the
/// microtask pump, the event loop) discard the result, and a
/// `GcDebtSnapshot` costs a second evaluation of the nursery cap, the arena
/// trigger and the old-reclaim band on every poll that finds nothing due.
///
/// Attaching the debt after the step returns reads the same values as reading it
/// inside the step: the snapshot is the last thing a step computes, and the only
/// work between that point and the caller is dropping
/// `BudgetedGcStepGuard`, which clears a flag the snapshot does not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GcStepReport {
    pub(crate) status: u32,
    phase: u32,
    collection_kind: u32,
    trigger_kind: u32,
    active: bool,
    completed: bool,
}

impl GcStepReport {
    /// The FFI result, with the debt measured now.
    pub(crate) fn with_debt(self) -> JsGcStepResult {
        let debt = GcDebtSnapshot::current();
        JsGcStepResult {
            status: self.status,
            phase: self.phase,
            collection_kind: self.collection_kind,
            trigger_kind: self.trigger_kind,
            active: u32::from(self.active),
            completed: u32::from(self.completed),
            arena_debt_bytes: debt.arena_debt_bytes,
            malloc_debt_objects: debt.malloc_debt_objects,
            old_reclaim_debt_bytes: debt.old_reclaim_debt_bytes,
        }
    }
}

fn gc_step_result(
    status: u32,
    phase: u32,
    collection_kind: u32,
    trigger_kind: u32,
    active: bool,
    completed: bool,
) -> GcStepReport {
    GcStepReport {
        status,
        phase,
        collection_kind,
        trigger_kind,
        active,
        completed,
    }
}

fn gc_idle_step_result() -> GcStepReport {
    gc_step_result(JS_GC_STEP_STATUS_IDLE, 0, 0, 0, false, false)
}

fn gc_cycle_step_result(status: u32, cycle: &BudgetedGcCycle, completed: bool) -> GcStepReport {
    gc_step_result(
        status,
        cycle.state.phase().ffi_code(),
        cycle.collection_kind.ffi_code(),
        cycle.trigger_kind.ffi_code(),
        !completed,
        completed,
    )
}

fn gc_budgeted_status_result() -> GcStepReport {
    if !gc_budgeted_cycle_active() {
        return gc_idle_step_result();
    }

    let result = GC_BUDGETED_CYCLE.with(|slot| {
        let slot = slot.borrow();
        slot.as_ref()
            .map(|cycle| gc_cycle_step_result(JS_GC_STEP_STATUS_ACTIVE, cycle, false))
    });
    match result {
        Some(result) => result,
        None => {
            GC_BUDGETED_CYCLE_ACTIVE.with(|active| active.set(false));
            gc_idle_step_result()
        }
    }
}

fn gc_budgeted_skipped_result() -> GcStepReport {
    if !gc_budgeted_cycle_active() {
        return gc_step_result(JS_GC_STEP_STATUS_SKIPPED, 0, 0, 0, false, false);
    }

    GC_BUDGETED_CYCLE.with(|slot| {
        let slot = slot.borrow();
        slot.as_ref()
            .map(|cycle| gc_cycle_step_result(JS_GC_STEP_STATUS_SKIPPED, cycle, false))
            .unwrap_or_else(|| gc_step_result(JS_GC_STEP_STATUS_SKIPPED, 0, 0, 0, false, false))
    })
}

fn gc_finish_budgeted_cycle(mut cycle: BudgetedGcCycle) -> GcStepReport {
    if cycle.opened_old_bytes != 0 && super::super::telemetry::gc_log_enabled() {
        // R-WORK-COUNTS-SWEEP: each part's estimate against the work run.
        let bytes_per_unit = FULL_BYTES_PER_WORK_UNIT.with(Cell::get).max(1);
        eprintln!(
            "[gc-log] kind=work est_mark={} done_mark={} est_sweep={} walked_sweep={} done={} drained={}",
            cycle.opened_old_bytes / bytes_per_unit,
            cycle.mark_done,
            cycle.sweep_units,
            cycle.state.sweep_units_walked(),
            cycle.work_done,
            cycle.drained
        );
    }
    cycle.calibrate_pacer();
    if matches!(cycle.collection_kind, GcCollectionKind::Full) {
        super::super::telemetry::note_full_assists(cycle.assists);
    }
    let outcome = cycle
        .state
        .take_outcome()
        .expect("completed budgeted GC cycle must produce an outcome");
    let freed_for_diag = outcome.freed_bytes;
    match cycle.rebaseline {
        BudgetedGcRebaseline::ArenaBytes { pre_in_use } => {
            gc_finish_arena_trigger_collection(pre_in_use, outcome);
        }
        BudgetedGcRebaseline::MallocCount {
            pre_count,
            pre_in_use,
        } => {
            gc_finish_malloc_trigger_collection(pre_count, pre_in_use, outcome);
        }
        BudgetedGcRebaseline::OldReclaim => {
            let freed = outcome.emit_after_current();
            if matches!(cycle.trigger_kind, GcTriggerKind::IdleReclaim) {
                super::idle_reclaim::note_cycle_completed(freed);
            }
        }
    }
    if let Some((cohort, bound, before)) = cycle.cohort {
        super::safepoint::finish_promoted_cohort_full(cohort, bound, before);
    }
    GC_BUDGETED_CYCLE_ACTIVE.with(|active| active.set(false));
    // R-ASSIST-QUANTUM: no full open, the limit is the block's again.
    crate::arena::refresh_inline_allocation_limit();
    super::diagnostic_hooks::site_budgeted_completed(freed_for_diag);
    gc_step_result(
        JS_GC_STEP_STATUS_COMPLETED,
        GcCyclePhase::Complete.ffi_code(),
        cycle.collection_kind.ffi_code(),
        cycle.trigger_kind.ffi_code(),
        false,
        true,
    )
}

enum BudgetedStepOutcome {
    Result(GcStepReport),
    Completed(BudgetedGcCycle),
}

/// Finish any parked budgeted cycle through its own machinery before a
/// synchronous (direct/manual/emergency) collection constructs a fresh
/// `GcCycleState`. Two cycles must never be alive at once: they share
/// `GC_FLAG_MARKED`, the mark-seed queue, the incremental-barrier TLS, and
/// the allocate-black birth-flag lifecycle — a synchronous full mark-sweep
/// landing mid-budgeted-cycle erases the parked cycle's marks, so its
/// eventual sweep frees whatever the interloper didn't re-mark (measured as
/// the manual-`gc()` SIGSEGV escalation of the #6224 stress). One unbounded
/// step drives the parked cycle to completion via the normal finisher.
pub(in crate::gc) fn gc_drain_active_budgeted_cycle(cause: &'static str) {
    if !gc_budgeted_cycle_active() {
        return;
    }
    // PERRY_GC_LOG: a drain is a pause of its own, ahead of the collection
    // (or birth) that asked for it; name it and its asker.
    let started = super::super::telemetry::gc_log_enabled().then(Instant::now);
    let mut steps = 0u32;
    let log = |steps: u32| {
        if let Some(started) = started {
            eprintln!(
                "[gc-log] kind=drain by={cause} pause_us={} steps={steps}",
                started.elapsed().as_micros()
            );
        }
    };
    // One `step()` call advances only the CURRENT phase (even with an
    // unbounded budget) — completing the whole cycle takes one call per
    // remaining phase, exactly like `run_to_completion`'s loop. Bound the
    // loop defensively: 8 phases, and a blocked stepper (suppression /
    // unsafe zone / reentrancy guard) returns without progress — bail then
    // rather than spin.
    let window = GC_BUDGETED_CYCLE.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|cycle| cycle.state.mutator_window_opened())
    });
    for _ in 0..64 {
        let result = gc_budgeted_step_work_units_inner(usize::MAX);
        steps += 1;
        if !gc_budgeted_cycle_active() {
            #[cfg(test)]
            budgeted_test::DRAIN_OLD_AFTER.with(|c| c.set(mature_reading()));
            log(steps);
            return;
        }
        GC_BUDGETED_CYCLE.with(|slot| {
            if let Some(cycle) = slot.borrow_mut().as_mut() {
                cycle.state.drain_step_opened_no_window(window);
            }
        });
        if result.status == JS_GC_STEP_STATUS_SKIPPED {
            break;
        }
    }
    log(steps);
    if crate::gc::diagnostic_hooks::enabled() {
        eprintln!("[gc-drain] WARNING: parked budgeted cycle could not be drained before synchronous collection");
    }
}

fn gc_budgeted_step_work_units_inner(work_units: usize) -> GcStepReport {
    gc_budgeted_step_work_units_inner_with_progress(
        work_units,
        GcProgressKind::NormalIncremental,
        false,
    )
}

/// Start a FULL budgeted cycle on behalf of the idle-time reclaim
/// (`gc/idle_reclaim.rs`), bypassing the pressure predicates: the reducer's
/// whole point is to collect when nothing is due. Same start guards as every
/// budgeted cycle; the block-pool drain is armed so the sweep's released
/// blocks leave the process, and the sticky old-reclaim debt is consumed
/// because a full satisfies it. Returns whether a cycle was opened.
pub(in crate::gc) fn gc_idle_reclaim_try_start() -> bool {
    if gc_budgeted_cycle_active() || gc_budgeted_start_blocked() {
        return false;
    }
    let Some(_guard) = BudgetedGcStepGuard::enter() else {
        return false;
    };
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    crate::arena::request_block_pool_drain();
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    let cycle = gc_start_budgeted_full_cycle(
        GcTriggerKind::IdleReclaim,
        BudgetedGcRebaseline::OldReclaim,
        GcProgressKind::NormalIncremental,
        FullOwed::band("idle"),
    );
    GC_BUDGETED_CYCLE.with(|slot| {
        *slot.borrow_mut() = Some(cycle);
    });
    GC_BUDGETED_CYCLE_ACTIVE.with(|active| active.set(true));
    super::instruments::note_incremental_cycle_start();
    true
}

/// EXPERIMENT B STEP III: may the idle reclaim run as one synchronous full at
/// this park? (Full-only: no budgeted cycle exists to open.)
pub(in crate::gc) fn gc_idle_reclaim_sync_may_start() -> bool {
    crate::pheap::full_only()
        && !gc_budgeted_cycle_active()
        && !gc_start_guards_hold()
        && !GC_OLD_RECLAIM_IN_PROGRESS.with(Cell::get)
        && !crate::event_pump::main_thread_wake_pending()
}

/// EXPERIMENT B STEP III: the idle reclaim's full, synchronous, at the park
/// (precise roots, nobody waiting). Returns the bytes it freed.
pub(in crate::gc) fn gc_idle_reclaim_sync_full() -> u64 {
    let _reentry = OldReclaimReentryGuard::enter();
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    let before = crate::pheap::old_bytes() + crate::pheap::young_bytes_since_gc();
    super::diagnostic_hooks::site_set_full_site("park_idle_reclaim");
    // STEP VII-3, rule NP-5: the entry of the idle full.
    crate::pheap::scan::from_entry(|| {
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::IdleReclaim))
    })
    .emit_after_current();
    before.saturating_sub(crate::pheap::old_bytes()) as u64
}

/// IDLEFULL1, rule R-PARK-OWED: at the park, open the pacer's own budgeted
/// full (OldGenBytes, rebaselined as an old reclaim) when old reclaim is owed
/// now (the pending flag, a byte-pacing arm, the growth band) or would be owed
/// by the next activity period if it adds what the last one did
/// (`allocation_pacing::owed_at_park`). The idle hook then drives it in
/// wake-checked slices, so the full that pays a dropped burst runs while the
/// program sleeps instead of synchronously inside its next burst. The park is
/// the outermost boundary: the cycle begins inside a `BurstBoundaryGuard`, so
/// it pays the whole burst it finds dead. Returns the reason, when it opened
/// the full or, at the owing arm's threshold, ran it synchronously
/// (R-PARK-AT-THRESHOLD-IS-SYNC: no cycle is open then).
pub(in crate::gc) fn gc_park_try_start_old_reclaim() -> Option<&'static str> {
    // EXPERIMENT B STEP III: full-only is not a refusal here; the owed
    // reclaim is paid below by the synchronous full.
    let paged_sync = crate::pheap::full_only();
    if gc_budgeted_cycle_active()
        || if paged_sync { gc_start_guards_hold() } else { gc_budgeted_start_blocked() }
        || GC_OLD_RECLAIM_IN_PROGRESS.with(Cell::get)
        || super::schedule::budgeted_old_reclaim_forced()
    {
        return None;
    }
    // Asked at every park: it also records the park as the start of the next
    // activity period.
    // R-ARM-OWNS (TRIGFULL1 v2): the arm the park opens for supplies the
    // full's headroom; pending is owed by whichever arm owes now, else the band.
    let arm = super::allocation_pacing::owed_at_park();
    let (why, owed) = if GC_OLD_RECLAIM_PENDING.with(TriggerInput::get) {
        ("pending", FullOwed::now(true))
    } else if let Some((arm, headroom)) = arm {
        (arm, FullOwed { arm, headroom })
    } else if old_reclaim_pressure_due(
        old_gen_reclaimable_pressure_bytes()
            .saturating_add(external_side_old_reclaim_pressure_bytes()),
        GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.get()),
    ) {
        ("growth_band", FullOwed::band("band"))
    } else {
        return None;
    };
    let _boundary = super::allocation_pacing::BurstBoundaryGuard::enter();
    let headroom = owed.headroom;
    if paged_sync || !park_opens_ahead(owed) {
        return park_sync_full(why).then_some(why);
    }
    let opened = open_old_reclaim_full(why, owed);
    if opened && super::super::telemetry::gc_log_enabled() {
        eprintln!("[gc-log] kind=park-open why={why} H={headroom}");
    }
    opened.then_some(why)
}

/// R-PARK-AT-THRESHOLD-IS-SYNC (TRIGFULL1): the park opens a budgeted full
/// only ahead of the owing arm's threshold (`H > 0`), as the safepoint does.
fn park_opens_ahead(owed: FullOwed) -> bool {
    #[cfg(test)]
    if budgeted_test::PARK_AT_THRESHOLD_SYNC_SABOTAGED.with(Cell::get) {
        return true;
    }
    opens_ahead(owed)
}

/// R-PARK-AT-THRESHOLD-IS-SYNC (TRIGFULL1): an arm at its threshold (`H = 0`)
/// at the park is paid there by main's synchronous full, the one the
/// safepoint's OldReclaim arm runs at `H = 0`, not by a budgeted full the next
/// safepoint would drain by its limit at once. A wake is handled as for main's
/// idle full (`idle_compact::maybe_compact`): one already pending declines it
/// (the arm stays owed for the next boundary); one arriving during it waits for
/// its end, and the park then resumes (`park_hook`). Returns whether it ran.
fn park_sync_full(why: &'static str) -> bool {
    if crate::event_pump::main_thread_wake_pending() {
        return false;
    }
    let started = Instant::now();
    let _reentry = OldReclaimReentryGuard::enter();
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    super::diagnostic_hooks::note_reclaim_reason(why);
    super::diagnostic_hooks::site_trigger_decision("park", "OldReclaim");
    super::diagnostic_hooks::site_set_full_site("park_old_reclaim");
    // STEP VII-3, rule NP-5: the entry of the park full.
    crate::pheap::scan::from_entry(|| {
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes))
    })
    .emit_after_current();
    if super::super::telemetry::gc_log_enabled() {
        eprintln!(
            "[gc-log] kind=park-sync why={why} H=0 pause_us={}",
            started.elapsed().as_micros()
        );
    }
    true
}

/// R-TRIG-OPEN (TRIGFULL1, rows 1-3 of v2 §1a): at a precise safepoint where
/// the band, a pacing arm or the pending flag owes an old reclaim, open the
/// budgeted full (opening minor included) instead of running a synchronous
/// one; `owed` is the arm that owes it. Returns false when none may open here
/// (the arm is at its threshold, `H = 0`: R-AT-THRESHOLD-IS-SYNC; a cycle is
/// open, a start guard holds, the schedule forces the sync path): the caller
/// keeps its synchronous full.
pub(in crate::gc) fn gc_safepoint_try_open_old_reclaim(owed: FullOwed) -> bool {
    #[cfg(test)]
    if budgeted_test::TRIG_OPEN_SABOTAGED.with(Cell::get) {
        return false;
    }
    if !opens_ahead(owed)
        || gc_budgeted_cycle_active()
        || gc_budgeted_start_blocked()
        || GC_OLD_RECLAIM_IN_PROGRESS.with(Cell::get)
        || super::schedule::budgeted_old_reclaim_forced()
    {
        return false;
    }
    if !open_old_reclaim_full("safepoint", owed) {
        return false;
    }
    // R-LIMIT-ASKED (a): the open asks its limit.
    ask_open_full_limit(LimitAsk::Safepoint);
    true
}

/// R-AT-THRESHOLD-IS-SYNC (TRIGFULL1 PR1): only a full opened ahead of the
/// threshold of the arm that owes it (`H > 0`) is a budgeted cycle. An arm at
/// its threshold (`H = 0`) is where its synchronous full runs: the opener does
/// not open, and its caller runs that full.
fn opens_ahead(owed: FullOwed) -> bool {
    #[cfg(test)]
    if budgeted_test::AT_THRESHOLD_SYNC_SABOTAGED.with(Cell::get) {
        return true;
    }
    owed.headroom > 0
}

/// Sabotage of R-ESCALATION-IS-SYNC: the escalating minor opens a budgeted full
/// with the old-reclaim band's headroom, not the growth arm's (which is 0).
#[cfg(test)]
pub(in crate::gc) fn test_open_escalated_full(prev_in_alloc: u8) -> GcCollectOutcome {
    super::super::cycle::restore_minor_in_alloc(prev_in_alloc);
    assert!(open_old_reclaim_full(
        "escalation",
        FullOwed::band("escalation")
    ));
    GcCollectOutcome {
        freed_bytes: 0,
        malloc_swept: false,
        trace: None,
    }
}

/// Row 5 of v2 §1a: the promoted cohort at its bound opens the budgeted full
/// (arm cohort, `H = bound - promoted`); the safepoint minor that brought it
/// there is the opening minor. Its survival probe is armed by the caller and
/// read out at completion. Returns whether it opened.
pub(in crate::gc) fn gc_safepoint_try_open_cohort_full(
    cohort: usize,
    bound: usize,
    before: usize,
) -> bool {
    // The caller holds the old-reclaim reentry guard (it asked it first).
    // A cohort at its bound is at its threshold (R-AT-THRESHOLD-IS-SYNC).
    let owed = FullOwed {
        arm: "cohort",
        headroom: bound.saturating_sub(cohort),
    };
    if !opens_ahead(owed)
        || gc_budgeted_cycle_active()
        || gc_budgeted_start_blocked()
        || super::schedule::budgeted_old_reclaim_forced()
    {
        return false;
    }
    let Some(_guard) = BudgetedGcStepGuard::enter() else {
        return false;
    };
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    let mut cycle = gc_start_budgeted_full_cycle_with(
        GcTriggerKind::OldGenBytes,
        BudgetedGcRebaseline::OldReclaim,
        GcProgressKind::NormalIncremental,
        owed,
        OpeningMinor::AlreadyRan,
    );
    cycle.cohort = Some((cohort, bound, before));
    install_old_full(cycle);
    drop(_guard);
    ask_open_full_limit(LimitAsk::Safepoint);
    true
}

/// Open the budgeted old full now (OldGenBytes, rebaselined as an old
/// reclaim) for `owed`, consuming the pending flag. The park and the precise
/// safepoint share it.
fn open_old_reclaim_full(why: &'static str, owed: FullOwed) -> bool {
    let Some(_guard) = BudgetedGcStepGuard::enter() else {
        return false;
    };
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    super::diagnostic_hooks::note_reclaim_reason(why);
    let cycle = gc_start_budgeted_full_cycle(
        GcTriggerKind::OldGenBytes,
        BudgetedGcRebaseline::OldReclaim,
        GcProgressKind::NormalIncremental,
        owed,
    );
    install_old_full(cycle);
    true
}

/// Publish a just-opened budgeted old full as the active cycle.
fn install_old_full(cycle: BudgetedGcCycle) {
    super::diagnostic_hooks::site_budgeted_started(
        cycle.trigger_kind,
        cycle.collection_kind,
        GcProgressKind::NormalIncremental,
    );
    GC_BUDGETED_CYCLE.with(|slot| {
        *slot.borrow_mut() = Some(cycle);
    });
    GC_BUDGETED_CYCLE_ACTIVE.with(|active| active.set(true));
    super::instruments::note_incremental_cycle_start();
    // R-ASSIST-QUANTUM: the open full caps the inline limit from here.
    crate::arena::refresh_inline_allocation_limit();
}

/// One time slice of the active budgeted cycle for the idle-time reclaim:
/// normal-increment work units, repeated until `budget_us` has elapsed or the
/// cycle stops reporting `ACTIVE`. Never starts a cycle of its own — when none
/// is active the stepper's pressure check runs exactly as it would at any host
/// safepoint.
pub(in crate::gc) fn gc_idle_reclaim_step(budget_us: u64) -> GcStepReport {
    crate::snap_funnel!(Gc);
    let start = Instant::now();
    let mut result = gc_budgeted_step_work_units_inner_with_progress(
        GC_NORMAL_INCREMENTAL_WORK_UNITS,
        GcProgressKind::NormalIncremental,
        true,
    );
    while result.status == JS_GC_STEP_STATUS_ACTIVE
        && start.elapsed().as_micros() < u128::from(budget_us)
    {
        result = gc_budgeted_step_work_units_inner_with_progress(
            GC_NORMAL_INCREMENTAL_WORK_UNITS,
            GcProgressKind::NormalIncremental,
            true,
        );
    }
    result
}

/// #7909: arm the precise-root safepoint for nursery pressure the budgeted
/// stepper just declined, mirroring `gc_check_trigger`'s deferral arm exactly
/// (including the arena baseline the slack valve measures from — leaving that
/// stale would make `moving_defer_within_slack` read an already-exceeded
/// baseline and disable deferral for the rest of the process, the #7024 shape).
pub(super) fn defer_nursery_cap_to_precise_safepoint() {
    super::arm_precise_safepoint();
}

/// STEP VII-3, rule NP-5: the entry of every budgeted step (idle step, park,
/// runtime safepoint, the host's step calls, an allocation's assist).
fn gc_budgeted_step_work_units_inner_with_progress(
    work_units: usize,
    start_progress_kind: GcProgressKind,
    automatic: bool,
) -> GcStepReport {
    crate::pheap::scan::from_entry(|| {
        gc_budgeted_step_work_units_below_entry(work_units, start_progress_kind, automatic)
    })
}

fn gc_budgeted_step_work_units_below_entry(
    work_units: usize,
    start_progress_kind: GcProgressKind,
    automatic: bool,
) -> GcStepReport {
    #[cfg(feature = "external-gc")]
    assert!(
        !super::host_active(),
        "external-GC foundation: budgeted collector is not ported"
    );
    match gc_budgeted_poll(work_units, start_progress_kind, automatic) {
        BudgetedPoll::Stepped(report) => report,
        BudgetedPoll::NothingDue => gc_idle_step_result(),
    }
}

/// What one budgeted step did.
enum BudgetedPoll {
    /// The step ran, was skipped by a guard, or acted on a trigger.
    Stepped(GcStepReport),
    /// No cycle was active and the trigger ladder answered "nothing due" —
    /// from the published watermark or from a repeatable evaluation — and
    /// the step wrote no collector state. Asking the ladder again before the
    /// mutator runs gives the same answer.
    NothingDue,
}

#[inline(always)]
fn gc_budgeted_poll(
    work_units: usize,
    start_progress_kind: GcProgressKind,
    automatic: bool,
) -> BudgetedPoll {
    if work_units == 0 {
        return BudgetedPoll::Stepped(gc_budgeted_status_result());
    }

    // "Nothing due" is the allocation point's question too, and is answered
    // the same way (#10698): from the watermark the last evaluation published,
    // while none of its inputs has changed (an active cycle retires it). Asked
    // before the guard, whose entry checkpoint samples the arena: a runtime
    // poll (each regex capture copy, the microtask pump) paid that sample and
    // the whole ladder, ~800 instructions, to learn nothing was due. A
    // reentrant step still reports the skip below.
    if !GC_BUDGETED_STEP_ACTIVE.with(Cell::get) && super::trigger_watermark::nothing_due() {
        #[cfg(test)]
        super::trigger_watermark::verify_nothing_due();
        super::instruments::note_budgeted_step_skip(
            super::instruments::BudgetedStepSkip::NoTrigger,
        );
        return BudgetedPoll::NothingDue;
    }

    let Some(_guard) = BudgetedGcStepGuard::enter() else {
        super::instruments::note_budgeted_step_skip(
            super::instruments::BudgetedStepSkip::Reentrant,
        );
        return BudgetedPoll::Stepped(gc_budgeted_skipped_result());
    };

    // The common host poll: no cycle, nothing due. Everything past this point
    // (starting and stepping a cycle) lives out of line, so that poll does not
    // pay the multi-kilobyte frame the cycle machinery needs. `_guard` stays
    // held across the call, exactly as when the code was inline.
    let due = if gc_budgeted_cycle_active() {
        None
    } else {
        let (due, repeatable, watermark) = gc_budgeted_due_trigger_probe();
        // A "nothing due" answers the next poll (above) and the next
        // allocation point, published under the conditions
        // `gc_check_trigger` publishes under: no cycle active, no root lock.
        if due.is_none() && !gc_root_lock_held() {
            super::trigger_watermark::publish_trigger_watermark(watermark);
        }
        let Some(due) = due else {
            super::instruments::note_budgeted_step_skip(
                super::instruments::BudgetedStepSkip::NoTrigger,
            );
            return if repeatable {
                BudgetedPoll::NothingDue
            } else {
                BudgetedPoll::Stepped(gc_idle_step_result())
            };
        };
        Some(due)
    };
    let opens = due.is_some();
    let report = gc_budgeted_start_or_step(due, work_units, start_progress_kind, automatic);
    drop(_guard);
    // R-LIMIT-ASKED (a): a full this step opened asks its limit at the open.
    if opens && ask_open_full_limit(LimitAsk::Open) {
        return BudgetedPoll::Stepped(gc_budgeted_status_result());
    }
    BudgetedPoll::Stepped(report)
}

/// The part of [`gc_budgeted_step_work_units_inner_with_progress`] that starts
/// a cycle for `due` (when `Some`, i.e. no cycle was active and a trigger was
/// due) and steps the active cycle. The caller holds `BudgetedGcStepGuard`.
#[inline(never)]
fn gc_budgeted_start_or_step(
    due: Option<BudgetedGcTrigger>,
    work_units: usize,
    start_progress_kind: GcProgressKind,
    automatic: bool,
) -> GcStepReport {
    crate::snap_funnel!(Gc);
    if let Some(due) = due {
        if start_progress_kind.is_budgeted()
            && (due == BudgetedGcTrigger::YoungScavengeCap
                || (automatic
                    && gc_moving_loop_polls_enabled()
                    && matches!(
                        due,
                        BudgetedGcTrigger::ArenaBytes | BudgetedGcTrigger::MallocCount
                    )))
        {
            // Nursery allocation and reserved capacity are minor pressure, even
            // when old storage makes the whole-arena trigger cross first. A
            // non-moving budgeted cycle blocks the precise minor that can pay
            // this debt. Use the allocation path's existing deferral for all
            // nursery triggers. OldReclaim is selected earlier from old growth.
            super::instruments::note_budgeted_step_skip(
                super::instruments::BudgetedStepSkip::NurseryCapUndischargeable,
            );
            defer_nursery_cap_to_precise_safepoint();
            return gc_idle_step_result();
        }
        if gc_budgeted_start_blocked() {
            super::instruments::note_budgeted_step_skip(
                super::instruments::BudgetedStepSkip::StartBlocked,
            );
            return gc_budgeted_skipped_result();
        }
        super::diagnostic_hooks::site_trigger_decision("budgeted_start", "due");
        let cycle = gc_start_budgeted_cycle_for_pressure(start_progress_kind)
            .expect("budgeted GC pressure was observed before starting cycle");
        super::diagnostic_hooks::site_budgeted_started(
            cycle.trigger_kind,
            cycle.collection_kind,
            start_progress_kind,
        );
        GC_BUDGETED_CYCLE.with(|slot| {
            *slot.borrow_mut() = Some(cycle);
        });
        GC_BUDGETED_CYCLE_ACTIVE.with(|active| active.set(true));
        super::instruments::note_incremental_cycle_start();
    }

    if gc_budgeted_resume_blocked() {
        super::instruments::note_budgeted_step_skip(
            super::instruments::BudgetedStepSkip::ResumeBlocked,
        );
        return gc_budgeted_skipped_result();
    }

    let outcome = GC_BUDGETED_CYCLE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(cycle) = slot.as_mut() else {
            GC_BUDGETED_CYCLE_ACTIVE.with(|active| active.set(false));
            return BudgetedStepOutcome::Result(gc_idle_step_result());
        };

        // #7903: the step's own wall duration, not the budget that was asked
        // for. `js_gc_step_us` can only consult its clock BETWEEN units, so the
        // only honest statement about pause is a measured maximum.
        let step_started = std::time::Instant::now();
        let log = super::super::telemetry::gc_log_enabled();
        let cpu_started = if log { thread_cpu_us() } else { 0 };
        let phase = cycle.state.phase();
        let phase_code = phase.ffi_code();
        let in_sweep = phase_code >= GcCyclePhase::Sweep.ffi_code();
        #[cfg(test)]
        if in_sweep && budgeted_test::SWEEP_TERM_PENDING.with(|c| c.replace(false)) {
            // Sabotage: the sweep's units join once the sweep is built.
            cycle.sweep_units = sweep_units_at_open();
        }
        let paced = if automatic { cycle.paced_share() } else { 0 };
        if matches!(start_progress_kind, GcProgressKind::MutatorAssist) {
            cycle.assists += 1;
        }
        let work_units = if automatic {
            work_units.max(cycle.automatic_work_units).max(paced)
        } else {
            work_units
        };
        cycle.note_step_work(work_units, in_sweep);
        #[cfg(test)]
        if matches!(start_progress_kind, GcProgressKind::MutatorAssist) {
            budgeted_test::MAX_ASSIST_UNITS.with(|c| c.set(c.get().max(work_units)));
        }
        // STEP VII-1, rule NP-2: the scan origin of this step.
        crate::pheap::scan::scan_origin!();
        let mut step = cycle.state.step(GcWorkBudget::bounded(work_units));
        // Conditional edges can require several rounds even with an unlimited
        // work budget. An unlimited request finishes this phase through the
        // same stepper, including automatic slices whose budget has saturated
        // and the existing synchronous drain. Finite requests stay sliced.
        while work_units == usize::MAX
            && !step.completed
            && cycle.state.phase().ffi_code() == phase_code
        {
            step = cycle.state.step(GcWorkBudget::unbounded());
        }
        if automatic {
            // A fixed slice lets a large heap keep the mark barrier active for
            // thousands of polls, so the slice grows, but only up to a fixed
            // ceiling (GCCONC slice 3 P4): unbounded doubling made the last
            // automatic step of a 1 GB idle cycle a 0.8 s pause. An assist is
            // capped at the same ceiling, or is a reported synchronous drain
            // (`policy::gc_mutator_assist_work_units`). Explicit step APIs
            // retain exactly the budget their caller asked.
            cycle.automatic_work_units = work_units
                .saturating_mul(2)
                .min(GC_AUTOMATIC_WORK_UNITS_CEILING);
        }
        let step_us = step_started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
        super::instruments::note_budgeted_step_duration(
            step_us,
            phase_code,
            work_units == usize::MAX,
        );
        if phase_code == GcCyclePhase::BuildValidPointerSet.ffi_code() {
            super::instruments::note_snapshot_duration(step_us);
        }
        super::diagnostic_hooks::site_budgeted_step_done(phase_code, step_us, work_units);
        // PERRY_GC_LOG (R-ONE-READING arm-hit): one line per step that paid the
        // open full's pacer (who paid, the share, what stays owed, `R*`).
        if paced > 0 && log {
            let r = full_reading();
            eprintln!(
                "[gc-log] kind=paid via={} phase={} share={paced} units={work_units} owed={} rem={} reading={} old={} promote={} goal={} completed={} slice_us={step_us} cpu_us={}",
                start_progress_kind.as_str(),
                phase.ffi_code(),
                cycle.owed_units,
                cycle.remaining_units(),
                r.total(),
                r.old,
                r.promote,
                cycle.goal_old_bytes,
                step.completed,
                thread_cpu_us().saturating_sub(cpu_started),
            );
        }
        super::instruments::note_incremental_step();
        if step.completed {
            super::instruments::note_incremental_completion();
            BudgetedStepOutcome::Completed(slot.take().expect("active budgeted GC cycle exists"))
        } else {
            BudgetedStepOutcome::Result(gc_cycle_step_result(
                JS_GC_STEP_STATUS_ACTIVE,
                cycle,
                false,
            ))
        }
    });

    match outcome {
        BudgetedStepOutcome::Result(result) => {
            // R-ASSIST-QUANTUM: `q` follows `goal - R*` and `U_rem` after
            // every step (an assist, a park slice, the open).
            crate::arena::refresh_inline_allocation_limit();
            result
        }
        BudgetedStepOutcome::Completed(cycle) => gc_finish_budgeted_cycle(cycle),
    }
}

/// PERRY_GC_LOG only: this thread's CPU time, to tell a long step from a
/// preempted one on a loaded host.
fn thread_cpu_us() -> u64 {
    #[cfg(unix)]
    unsafe {
        let mut ts: libc::timespec = std::mem::zeroed();
        if libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) == 0 {
            return ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1000;
        }
    }
    0
}

/// Allocation-side mutator assist: a debt-scaled, automatically growing
/// slice of GC work performed from the allocator (`gc_check_trigger`) rather
/// than from a host safepoint. Assists drive **every** resumable phase of the
/// active budgeted cycle, exactly like a host safepoint — the only difference
/// is the smaller per-step budget carried in `work_units`. This is what closes
/// the incremental sweep-parking hole (#6180): a pure compute loop that never
/// reaches the event pump still finishes the cycle (and disables the mark
/// barrier / reclaims memory) purely from the allocations it keeps making, so
/// RSS stays bounded. `AtomicFinalizeSubphase::WeakProcessing` snapshots the
/// live-holder registry and consumes at most the supplied number of holders per
/// assist. Under persistent work the budget grows toward completion rather
/// than leaving the incremental barrier active indefinitely.
pub(super) fn gc_mutator_assist_step_work_units_inner_with_progress(
    work_units: usize,
    start_progress_kind: GcProgressKind,
) -> GcStepReport {
    gc_budgeted_step_work_units_inner_with_progress(work_units, start_progress_kind, true)
}

/// A host safepoint that reports what it did, debt included. For callers
/// that read the result: `js_gc_safepoint` and tests.
pub(crate) fn gc_runtime_safepoint() -> JsGcStepResult {
    gc_runtime_safepoint_report().with_debt()
}

/// The runtime's own safepoint poll (regex quanta, the microtask pump, the
/// event loop). With the standalone collector, makes exactly the decisions
/// [`gc_runtime_safepoint`] makes and skips only the debt snapshot, which none
/// of these callers reads. An atomic cppgc host owns collection pressure
/// instead; it validates the mutator phase here and has no Perry incremental
/// work to service. Explicit collection remains a separate host callback, and
/// the public budget/report APIs stay unsupported.
#[inline]
pub(crate) fn gc_runtime_safepoint_poll() {
    #[cfg(feature = "external-gc")]
    if super::external::host_runtime_safepoint_poll() {
        return;
    }
    let _ = gc_runtime_safepoint_report();
}

/// [`gc_runtime_safepoint_poll`] for the outermost microtask-drain boundary:
/// the same step, returning whether it was [`BudgetedPoll::NothingDue`] — no
/// cycle active, the trigger ladder answered "nothing due" repeatably, and
/// no collector state written — so the precise safepoint that follows can
/// act on that answer instead of deriving it again.
pub(crate) fn gc_boundary_safepoint_poll() -> bool {
    let budget = gc_progress_contract().budget_for(GcProgressKind::NormalIncremental);
    let Some(work_units) = budget.work_units else {
        let _ = gc_budgeted_status_result();
        return false;
    };
    matches!(
        gc_budgeted_poll(work_units, GcProgressKind::NormalIncremental, true),
        BudgetedPoll::NothingDue
    )
}

fn gc_runtime_safepoint_report() -> GcStepReport {
    #[cfg(feature = "external-gc")]
    assert!(
        !super::host_active(),
        "external-GC foundation: budgeted safepoint API is not ported"
    );
    let budget = gc_progress_contract().budget_for(GcProgressKind::NormalIncremental);
    let Some(work_units) = budget.work_units else {
        return gc_budgeted_status_result();
    };
    gc_budgeted_step_work_units_inner_with_progress(
        work_units,
        GcProgressKind::NormalIncremental,
        true,
    )
}

fn write_gc_step_result(out: *mut JsGcStepResult, result: JsGcStepResult) -> u32 {
    if !out.is_null() {
        unsafe {
            *out = result;
        }
    }
    result.status
}

#[unsafe(no_mangle)]
pub extern "C" fn js_gc_step_work_units(work_units: u64, out: *mut JsGcStepResult) -> u32 {
    let work_units = usize::try_from(work_units).unwrap_or(usize::MAX);
    let result = gc_budgeted_step_work_units_inner(work_units).with_debt();
    write_gc_step_result(out, result)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_gc_step_us(budget_us: u64, out: *mut JsGcStepResult) -> u32 {
    crate::snap_funnel!(Gc);
    if budget_us == 0 {
        let result = gc_budgeted_status_result().with_debt();
        return write_gc_step_result(out, result);
    }

    let start = Instant::now();
    let mut result = gc_budgeted_step_work_units_inner(1);
    while result.status == JS_GC_STEP_STATUS_ACTIVE
        && start.elapsed().as_micros() < u128::from(budget_us)
    {
        result = gc_budgeted_step_work_units_inner(1);
    }
    write_gc_step_result(out, result.with_debt())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_gc_step_status(out: *mut JsGcStepResult) -> u32 {
    let result = gc_budgeted_status_result().with_debt();
    write_gc_step_result(out, result)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_gc_safepoint(out: *mut JsGcStepResult) -> u32 {
    let result = gc_runtime_safepoint();
    write_gc_step_result(out, result)
}
