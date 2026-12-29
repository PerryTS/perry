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
    /// Sabotage: promoted copies lose their birth colour at `clear_marks`.
    pub(in crate::gc) static RECOLOUR_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Minors that ran inside an open full on this thread (fixtures).
    pub(in crate::gc) static MINORS_IN_CYCLE: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0) };
}
