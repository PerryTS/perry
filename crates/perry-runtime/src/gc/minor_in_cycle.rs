//! Switches and counters of the ignored open-full fixtures (`gc/tests/trigfull.rs`,
//! `function_birth_satb.rs`): a minor no longer runs inside an open budgeted full.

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
