//! Trace-and-rollback promotion for the first copying minor and parent probe.
//!
//! The steady-state in-place promotion policy (`gc::promote_in_place`) reads
//! the PREVIOUS cycle's measured young-survival ratio, so it always declines on
//! the first copying minor of a thread — and on the fully-live workloads that
//! one cycle was 58–81% of all GC pause.
//!
//! Cycle 0 instead ATTEMPTS the promotion and decides afterwards, from the
//! ratio its own trace just measured. That is possible because a promoting
//! cycle's trace IS a mark pass over the blocks it would keep:
//! `retag_young_for_in_place_promotion` runs before the trace, after which no
//! address in the heap classifies as `Nursery`, so `move_young` is unreachable
//! and the Cheney pass degenerates into marking.
//!
//! If the ratio disagrees, `gc::copying`'s decision point rolls the attempt
//! back — restoring the retag and clearing the marks, which is the whole of the
//! commitment — and this wrapper re-runs the cycle as an ordinary copying
//! minor.

use super::copying::{run_copied_minor_attempt, CopiedMinorEligibility};
use super::*;

/// How a copied-minor attempt ended. `RolledBack` is only ever produced by the
/// speculative first-cycle or parent-probe promotion: the heap is in exactly the
/// state it was in when the attempt began.
pub(super) enum CopiedMinorAttempt {
    Done(Option<CopiedMinorFastPathOutcome>),
    RolledBack,
    /// R-PROBE-BOUNDED: the bounded probe reached its cap and rolled back like
    /// `RolledBack`; nothing was measured, so the retry, which cannot
    /// speculate, promotes untraced on the reading that admitted the probe.
    ProbeCapped,
}

pub(super) fn gc_collect_minor_copying_fast_path_with_eligibility<const DIAGNOSTICS: bool>(
    trace: &mut Option<GcCycleTrace>,
    start: Instant,
    eligibility: CopiedMinorEligibility,
    trigger_kind: GcTriggerKind,
    opens_full: bool,
) -> Option<CopiedMinorFastPathOutcome> {
    match run_copied_minor_attempt::<DIAGNOSTICS>(
        trace,
        start,
        eligibility,
        trigger_kind,
        true,
        opens_full,
    ) {
        CopiedMinorAttempt::Done(outcome) => outcome,
        // The speculative attempt read its own trace and the ratio said
        // evacuate. The rollback restored the pre-cycle heap, so re-deriving
        // eligibility observes what the first attempt did and this is an
        // ordinary copying minor. Re-derived rather than reused because
        // `CopiedMinorEligibility` owns the pointer classifier the first
        // attempt consumed; the cost is one more preflight, on a cycle that by
        // construction did not meet its current-survival criterion.
        CopiedMinorAttempt::RolledBack | CopiedMinorAttempt::ProbeCapped => {
            let eligibility = CopiedMinorEligibility::evaluate::<DIAGNOSTICS>(trigger_kind);
            match run_copied_minor_attempt::<DIAGNOSTICS>(
                trace,
                start,
                eligibility,
                trigger_kind,
                false,
                opens_full,
            ) {
                CopiedMinorAttempt::Done(outcome) => outcome,
                CopiedMinorAttempt::RolledBack | CopiedMinorAttempt::ProbeCapped => {
                    unreachable!("a non-speculative copied-minor attempt cannot roll back")
                }
            }
        }
    }
}
