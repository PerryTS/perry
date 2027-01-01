//! cmark: the marking cycle of a parked program (R-IDLE-SLICES).
//!
//! No birth pays for the marker, the end or the sweep while the program sleeps,
//! so the park does, in steps: the young collection that starts the cycle, one
//! page of words marked, the end of the cycle, one page swept. The caller
//! (`idle_reclaim::drive_marker`) asks for a wake between two of them, so an
//! event waits for one step, never for the heap. A cycle the park leaves open
//! goes on with the births of the program, or at the next park.

use super::*;
use crate::pheap::{cmark, sweep};

/// Is there work of an open cycle, or of the sweep after one, that a park can do?
pub(in crate::gc) fn owes_work() -> bool {
    cmark::BUILT
        && cmark::on()
        && (sweep::pending()
            || matches!(cmark::phase(), cmark::Phase::Marking | cmark::Phase::Done))
        && may_run()
}

fn may_run() -> bool {
    !gc_budgeted_cycle_active()
        && !budgeted::gc_start_guards_hold()
        && !crate::pheap::collecting()
        && !crate::pheap::collection_off()
        && !GC_OLD_RECLAIM_IN_PROGRESS.with(Cell::get)
}

/// Start a cycle with a young collection. False: the marker is off or cannot take
/// this reclaim, and the caller runs its full.
pub(in crate::gc) fn open(kind: GcTriggerKind) -> bool {
    if !cmark::BUILT
        || !cmark::on()
        || !may_run()
        || !gen_gc_enabled()
        || !crate::pheap::young_enabled()
        || super::super::oldgen::copied_minor_malloc_sweep_due(kind)
        || super::super::census::census_needs_exact_marks()
        || !cmark::request_start()
    {
        return false;
    }
    let reentry = OldReclaimReentryGuard::enter();
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    super::diagnostic_hooks::site_set_full_site("park_marker_start");
    crate::pheap::scan::from_entry(|| {
        gc_collect_minor_with_trigger_inner(
            GcTriggerSnapshot::capture(kind),
            FullEscalation::Refused,
        )
    })
    .emit_after_current();
    // Not under the guard: `may_run` reads it as a reclaim in progress.
    drop(reentry);
    owes_work()
}

/// One step of [`owes_work`]. The end is asked for as the program's own safepoint
/// asks (`OldGenBytes`), so it leaves the sweep to the steps after it.
pub(in crate::gc) fn step() {
    if cmark::phase() == cmark::Phase::Marking {
        cmark::park_slice();
    } else if cmark::phase() == cmark::Phase::Done {
        let _reentry = OldReclaimReentryGuard::enter();
        GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
        crate::pheap::scan::from_entry(|| {
            gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
                GcTriggerKind::OldGenBytes,
            ))
        })
        .emit_after_current();
    } else {
        super::super::pheap_cycle::sweep_page();
    }
}
