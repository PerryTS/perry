//! R-MINOR-IN-CYCLE (TRIGFULL1 P2): a copying minor runs inside an open
//! budgeted full instead of finishing it first.
//!
//! The budgeted full holds the young space outside itself (R-YOUNG-OUT: every
//! young block's TAMS is its first object, so young reads live to the whole
//! cycle and the full neither marks, traces nor sweeps it). A minor that runs
//! between two of the full's steps therefore owes the full only this:
//!
//! * (b) the SATB log is drained first: no logged young word outlives the copy;
//! * the full's gray seeds (`MARK_SEEDS`, pushed by the SATB drain and the
//!   barrier between steps) are held across the minor and handed back;
//! * the full's weak tables (its queue, and the young ones it already took)
//!   are held across the minor too: the old ones come back, and each table the
//!   minor judged comes back at its new address in place of the young ones. The
//!   full's list of weak holders follows the holders the minor moved;
//! * the young space is lifted for the minor (TAMS and bits dropped) so the
//!   minor judges young objects by its own marks, and put back out of the full
//!   when it ends;
//! * (c) every object that became old during the minor is live for the full:
//!   promoted copies by their birth colour (`copying::OpenFullScan`), and a
//!   whole block that turned old (an Eden block promoted in place, a
//!   young-large extent retagged old) by TAMS at its start;
//! * the longlived arena and the malloc objects stay the full's
//!   (`copying::OpenFullScan`); the minor never sweeps malloc objects;
//! * (f) the full's remembered-set clear runs in one step (`cycle.rs`
//!   reclaim), so no minor sees a half-cleared remembered set.
//!
//! Old objects never move: only the copying minor runs here (the non-copying
//! fallback shares the mark seeds and bitmaps, so a declined copying minor
//! drains the full and falls back, rule (e)).
use super::*;

thread_local! {
    static OPEN_FULL_MINOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

crate::perry_thread_local! {
    static JUDGED: std::cell::RefCell<Judged> = const { std::cell::RefCell::new(Judged::NONE) };
}

type WeakTable = *mut crate::weakref::storage::WeakStorage;

/// What the minor inside the open full did to its weak lists.
struct Judged {
    /// Every table the minor judged, where it is now. `None`: it declined and
    /// moved nothing. A minor that promotes untraced judges none, and never
    /// runs while the full takes tables (the instrument veto of a marking
    /// thread).
    tables: Option<Vec<WeakTable>>,
    /// Weak holders that moved, or died (`None`).
    holders: Vec<(usize, Option<usize>)>,
}

impl Judged {
    const NONE: Self = Self {
        tables: None,
        holders: Vec::new(),
    };
}

pub(super) fn note_judged_tables(tables: &[WeakTable]) {
    if active() {
        JUDGED.with(|j| j.borrow_mut().tables = Some(tables.to_vec()));
    }
}

pub(crate) fn note_weak_holder_moved(from: usize, to: Option<usize>) {
    if active() {
        JUDGED.with(|j| j.borrow_mut().holders.push((from, to)));
    }
}

/// The open full still marks or judges weak tables.
fn full_takes_weak_tables() -> bool {
    !hot_incremental_mark_valid_ptrs().get().is_null()
}

#[cfg(test)]
thread_local! {
    /// Sabotage: a block that turned old in the minor gets no TAMS.
    pub(in crate::gc) static ENTER_OLD_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Sabotage: the minor judges the young space through the full's TAMS.
    pub(in crate::gc) static YOUNG_LIFT_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Sabotage: the minor drops the full's gray seeds.
    pub(in crate::gc) static SEEDS_HOLD_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Sabotage: the minor takes the full's weak tables and holders.
    pub(in crate::gc) static WEAK_HOLD_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Sabotage: promoted copies lose their birth colour at `clear_marks`.
    pub(in crate::gc) static RECOLOUR_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Minors that ran inside an open full on this thread (fixtures).
    pub(in crate::gc) static MINORS_IN_CYCLE: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0) };
}

/// Is a minor running inside an open budgeted full on this thread?
#[inline]
pub(super) fn active() -> bool {
    OPEN_FULL_MINOR.with(std::cell::Cell::get)
}

/// A minor inside the open full. Dropping it hands the young space back.
pub(super) struct OpenFullMinor {
    young_bases: Vec<usize>,
    held_seeds: Vec<*mut GcHeader>,
    held_tables: HeldTables,
}

/// The weak tables of the open full, by where they were when the minor began.
#[derive(Default)]
struct HeldTables {
    young: Vec<WeakTable>,
    old: Vec<WeakTable>,
}

impl HeldTables {
    fn take() -> Self {
        #[cfg(test)]
        if WEAK_HOLD_SABOTAGED.with(std::cell::Cell::get) {
            return Self::default();
        }
        let (mut young, old): (Vec<_>, Vec<_>) = ephemeron::take_seeds()
            .into_iter()
            .partition(|&table| crate::arena::pointer_in_nursery(table as usize));
        young.extend(
            policy::with_open_full(GcCycleState::take_young_weak_tables).unwrap_or_default(),
        );
        Self { young, old }
    }

    /// Hand the tables back. A minor that committed judged every young table
    /// that lives; the full finds an old one without a mark by itself.
    fn return_held_tables(&mut self) {
        let judged = JUDGED.with(|j| std::mem::replace(&mut *j.borrow_mut(), Judged::NONE));
        #[cfg(test)]
        if WEAK_HOLD_SABOTAGED.with(std::cell::Cell::get) {
            return;
        }
        ephemeron::clear_seeds();
        if !judged.holders.is_empty() {
            policy::with_open_full(|full| full.weak_holders_moved(&judged.holders));
        }
        if !full_takes_weak_tables() {
            return;
        }
        ephemeron::queue_seeds(self.old.drain(..));
        match judged.tables {
            Some(tables) => ephemeron::queue_seeds(tables.into_iter().filter(|&table| {
                // SAFETY: the minor judged this table, so it lives at this address.
                unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(table.cast())) }
            })),
            None => ephemeron::queue_seeds(self.young.drain(..)),
        }
    }
}

/// Enter a minor inside the open budgeted full, or `None` when there is none
/// past its snapshot (the caller drains whatever is open). A minor whose
/// malloc sweep is due drains: the malloc objects are the full's.
pub(super) fn enter(trigger_kind: GcTriggerKind) -> Option<OpenFullMinor> {
    if active() || !policy::gc_budgeted_full_holds_young_out() {
        return None;
    }
    // R-LIMIT-COUNTS-PROMOTION: the limit is asked with what this minor can
    // promote; past it the full drains here and the minor runs alone.
    if ask_limit_before_minor() {
        return None;
    }
    if oldgen::copied_minor_malloc_sweep_due(trigger_kind) {
        policy::gc_drain_active_budgeted_cycle("minor_malloc");
        return None;
    }
    Some(enter_open_full())
}

/// R-LIMIT-COUNTS-PROMOTION: before a minor beside an open full, ask its limit
/// with `R + P` (`LimitAsk::PreMinor`). Returns whether the full drained. Every
/// minor that could enter the full asks: [`enter`] itself, and the leaf
/// service before it sets the in-allocation flag (its [`enter_without_malloc_sweep`]
/// then finds no full open).
pub(super) fn ask_limit_before_minor() -> bool {
    !active()
        && policy::gc_budgeted_full_holds_young_out()
        && policy::ask_open_full_limit(policy::LimitAsk::PreMinor)
}

/// [`enter`] for a collection with no malloc sweep (the leaf service).
pub(super) fn enter_without_malloc_sweep() -> Option<OpenFullMinor> {
    if active() || !policy::gc_budgeted_full_holds_young_out() {
        return None;
    }
    Some(enter_open_full())
}

fn enter_open_full() -> OpenFullMinor {
    // (b) R-MINOR-DRAINS-LOG: shade the logged old words, drop the young ones
    // (young reads live to the full) before any young object moves.
    barrier::satb::satb_drain();
    let held_seeds = take_mark_seeds();
    let held_tables = HeldTables::take();
    #[cfg(test)]
    let young_bases = if YOUNG_LIFT_SABOTAGED.with(std::cell::Cell::get) {
        Vec::new()
    } else {
        crate::arena::young_into_minor()
    };
    #[cfg(not(test))]
    let young_bases = crate::arena::young_into_minor();
    OPEN_FULL_MINOR.with(|c| c.set(true));
    #[cfg(test)]
    MINORS_IN_CYCLE.with(|c| c.set(c.get() + 1));
    OpenFullMinor {
        young_bases,
        held_seeds,
        held_tables,
    }
}

impl Drop for OpenFullMinor {
    fn drop(&mut self) {
        OPEN_FULL_MINOR.with(|c| c.set(false));
        // The young space is outside the full again, including every block
        // the minor took (to-space) and every young-large extent born since.
        crate::arena::young_out_of_cycle();
        #[cfg(test)]
        let sabotaged = ENTER_OLD_SABOTAGED.with(std::cell::Cell::get);
        #[cfg(not(test))]
        let sabotaged = false;
        if !sabotaged {
            crate::arena::young_turned_old_live(&self.young_bases);
        }
        self.held_tables.return_held_tables();
        // Words logged while the minor ran (weak tombstones of young targets)
        // name young objects: drained now, while young reads live.
        barrier::satb::satb_drain();
        // The minor leaves no seed of its own; the full's come back.
        let mut minor_seeds = take_mark_seeds();
        #[cfg(test)]
        if SEEDS_HOLD_SABOTAGED.with(std::cell::Cell::get) {
            self.held_seeds.clear();
        }
        minor_seeds.retain(|&h| !crate::arena::pointer_in_nursery(h as usize));
        let mut held = std::mem::take(&mut self.held_seeds);
        held.append(&mut minor_seeds);
        for header in held {
            push_mark_seed(header);
        }
    }
}
