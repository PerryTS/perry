//! Allocation debt is independent of occupancy: minors, promotion credits,
//! hole reuse and explicit external releases must not erase it. Only a full
//! reclaim pays it. The process total contains numeric debt, never heap roots.
//! Publication is batched by MiB; foreign heaps observe it at safepoints or
//! their next allocation batch. No atomic is added to generated bump code.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

const MIB: usize = 1024 * 1024;
const PUBLISH_BYTES: usize = MIB;
const PROCESS_BYTES: usize = 64 * MIB;
/// Smallest amount of large-birth garbage worth a full. Native buffers are
/// born in the old generation and only a full trace can prove one dead, so a
/// request loop that streams 1-6 MiB bodies owes a full for every band of
/// them. A full costs a trace of the whole live set (about 3 ms per MiB on a
/// WASI host), so the band is the knob that trades resident garbage for
/// collector time; it grows with the live set so a large heap pays
/// proportionally fewer fulls.
const LARGE_BAND_FLOOR: usize = 32 * MIB;
static PROCESS_DEBT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Default)]
struct Debt {
    allocated: usize,
    large: usize,
    /// Large births still owed an opportunity after their producing task. A
    /// mid-task full can find them live and must not erase this signal.
    burst: usize,
    burst_backoff: u32,
    /// The part of `burst` the last full left unpaid. Those births were live
    /// when it traced, so they sit inside `live_after_full` while still owing
    /// the reclaim; growth past the last full is measured without them.
    burst_unpaid_at_full: usize,
    boundary_full: bool,
    burst_at_full_start: usize,
    mature_at_full_start: usize,
    published: usize,
    /// Old, external and registered malloc bytes after the last full.
    live_after_full: usize,
    backoff: u32,
    seen_arena: usize,
    seen_large: usize,
    /// Mature bytes and allocation at the last park (`owed_at_park`), or the
    /// mature live bytes a full left: what the last activity period added is
    /// measured from here.
    park_mature: usize,
    park_allocated: usize,
}

/// What the next activity period is expected to add, when the park asks
/// whether that period would owe a full (`owed_at_park`). Zero everywhere else.
#[derive(Clone, Copy, Default)]
struct Lead {
    mature: usize,
    allocated: usize,
}

impl Debt {
    /// The large-birth debt at which a burst arm may ask for a full.
    fn burst_band(&self) -> usize {
        LARGE_BAND_FLOOR
            .max(self.live_after_full)
            .saturating_mul(1 << self.burst_backoff)
    }

    /// The debt of the burst that total allocation owes. Nursery churn alone is paid
    /// cheaply by minors, so it takes large births too.
    fn burst_allocated_owed(&self) -> bool {
        self.allocated >= self.burst_band() && self.large >= 4 * MIB
    }

    /// Has a burst arm its debt?
    fn burst_owed(&self) -> bool {
        self.burst_allocated_owed() || self.burst >= self.burst_band()
    }
}

#[derive(Default)]
struct Account(Cell<Debt>);

impl Drop for Account {
    fn drop(&mut self) {
        PROCESS_DEBT.fetch_sub(self.0.get().published, Ordering::Relaxed);
    }
}

crate::perry_thread_local! {
    static ACCOUNT: Account = Account::default();
}

/// Called only for successful mutator allocations (including swept holes).
/// Collector relocation and promotion are not new allocation pressure.
#[inline]
pub(crate) fn note_allocation(bytes: usize, large: bool) {
    if bytes == 0 || super::policy::allocation_pacing_collector_active() {
        return;
    }
    ACCOUNT.with(|account| {
        let mut debt = account.0.get();
        let account_published_before = debt.published;
        debt.allocated = debt.allocated.saturating_add(bytes);
        if large {
            debt.large = debt.large.saturating_add(bytes);
            debt.burst = debt.burst.saturating_add(bytes);
        }
        if debt.allocated.saturating_sub(debt.published) >= PUBLISH_BYTES {
            PROCESS_DEBT.fetch_add(debt.allocated - debt.published, Ordering::Relaxed);
            debt.published = debt.allocated;
        }
        account.0.set(debt);
        if debt.published != account_published_before {
            super::trigger_watermark::retire_trigger_watermark();
        }
    });
}

pub(super) fn due(old_pressure: usize, burst_boundary: bool) -> bool {
    due_arm(|| old_pressure, burst_boundary, Lead::default()).is_some()
}

/// R-ARM-OWNS (TRIGFULL1 v2): the byte-pacing arm that owes a full now, with
/// its headroom `H = T - r` (0 when it is past its threshold), asked as at a
/// boundary when `burst_boundary`.
pub(in crate::gc) fn owing_arm(burst_boundary: bool) -> Option<(&'static str, usize)> {
    let pressure = || {
        super::policy::old_gen_reclaimable_pressure_bytes()
            .saturating_add(super::policy::external_side_live_bytes())
    };
    due_arm(pressure, burst_boundary, Lead::default())
}

/// R-OLD-ROOM: how far the old reading may rise from `old_pressure` before the pacing arm
/// can be due. It wants mature growth, of which malloc bytes are a part that moves without
/// the old reading: by less than one batch until their births publish it and retire the
/// watermark ([`note_allocation`]). Where the growth is there already the arm waits for
/// debt, which a birth publishes only when it asks: no room.
pub(super) fn old_room(old_pressure: usize) -> usize {
    let debt = ACCOUNT.with(|account| account.0.get());
    let band = LARGE_BAND_FLOOR.max(debt.live_after_full);
    let threshold = debt
        .live_after_full
        .saturating_add(band.saturating_mul(1 << debt.backoff));
    let mature = old_pressure.saturating_add(super::malloc::malloc_resident_bytes());
    threshold.saturating_sub(mature.saturating_add(PUBLISH_BYTES))
}

/// Which arm of the byte-pacing policy asks for a full, if any.
///
/// `pacing` pays total allocation once the mature heap has also grown. The two
/// burst arms pay a large-allocation burst at a task boundary, and they ask
/// for the same evidence of mature growth: a nursery-resident burst dies in
/// the next minor, while a full costs a trace of the whole live set. Without
/// the growth test a warm request loop whose buffers all die young paid a
/// full (about 50 ms at 25 MB live) every few requests that freed almost
/// nothing, because the volume of large births alone kept crossing the band
/// even at the maximum backoff.
///
/// Every arm needs its debt term over its band, so the mature heap (an
/// occupancy read and a walk of the malloc kind telemetry) is read only once
/// some arm's debt term is: the same comparisons, the cheap ones first.
///
/// `lead` advances the mature and allocation terms by one activity period
/// (`owed_at_park`); every other caller passes zero.
///
/// R-ARM-OWNS (TRIGFULL1 v2): with the arm, its headroom `H = T - r`: the
/// mature growth left to the threshold `T` at which the arm's synchronous full
/// runs, from the reading `r` without the lead (0 at or past `T`).
fn due_arm(
    old_pressure: impl FnOnce() -> usize,
    burst_boundary: bool,
    lead: Lead,
) -> Option<(&'static str, usize)> {
    // The arms read `published`, and at a boundary whether a burst is owed.
    if sample_would_publish() || (burst_boundary && sample_would_owe_a_burst()) {
        sample_arena();
    } else if crate::pheap::verifying() {
        let debt = || ACCOUNT.with(|account| account.0.get());
        let before = debt().published;
        sample_arena();
        assert!(
            debt().published == before,
            "pheap verify: (h) a sample that was left out would have published debt"
        );
        assert!(
            !burst_boundary || !debt().burst_owed(),
            "pheap verify: (h) a sample that was left out would have owed a burst"
        );
    }
    ACCOUNT.with(|account| {
        let mut debt = account.0.get();
        debt.allocated = debt.allocated.saturating_add(lead.allocated);
        debt.published = debt.published.saturating_add(lead.allocated);
        let burst_band = debt.burst_band();
        let scale = 1usize << debt.backoff;
        let pacing_owed = debt.published >= (128 * MIB).saturating_mul(scale);
        let burst_owed = burst_boundary && debt.burst_owed();
        if !pacing_owed && !burst_owed {
            return None;
        }
        let mature = old_pressure()
            .saturating_add(super::malloc::malloc_resident_bytes())
            .saturating_add(lead.mature);
        if mature < 8 * MIB {
            return None;
        }
        let headroom =
            |threshold: usize| threshold.saturating_sub(mature.saturating_sub(lead.mature));
        // The next full is due when the mature heap has grown by the live
        // bytes measured at the last full; the published term (total
        // allocation, young garbage included) stays at twice the live bytes.
        if pacing_owed {
            let band = (128 * MIB).max(debt.live_after_full.saturating_mul(2));
            let pacing_large_band = LARGE_BAND_FLOOR.max(debt.live_after_full);
            let threshold = debt
                .live_after_full
                .saturating_add(pacing_large_band.saturating_mul(scale));
            if debt.published >= band.saturating_mul(scale)
                // Total allocation includes nursery garbage. A full pays mature
                // growth; a stable old heap must leave this debt to minors.
                && mature >= threshold
            {
                return Some(("pacing", headroom(threshold)));
            }
        }
        if !burst_boundary {
            return None;
        }
        let burst_threshold = debt
            .live_after_full
            .saturating_sub(debt.burst_unpaid_at_full)
            .saturating_add(burst_band);
        if mature < burst_threshold {
            return None;
        }
        // Shared pressure selects heaps that also grew substantial backing.
        if debt.burst_allocated_owed()
            && PROCESS_DEBT
                .load(Ordering::Relaxed)
                .saturating_add(lead.allocated)
                >= (PROCESS_BYTES << debt.burst_backoff)
        {
            return Some(("burst-allocated", headroom(burst_threshold)));
        }
        if debt.burst >= burst_band {
            return Some(("burst-large", headroom(burst_threshold)));
        }
        None
    })
}

/// Only a trace begun after the task unwinds can pay that task's burst.
/// Births during a budgeted full remain marked live and need a later trace.
pub(super) fn begin_full() {
    sample_arena();
    ACCOUNT.with(|account| {
        let mut debt = account.0.get();
        debt.boundary_full = BURST_BOUNDARY.with(Cell::get);
        debt.burst_at_full_start = if debt.boundary_full { debt.burst } else { 0 };
        debt.mature_at_full_start = mature_resident_bytes();
        account.0.set(debt);
    });
}

/// `arena_large_live`: the arena bytes this full found live in large objects
/// (the sweep's census), `None` when the cycle took no census.
///
/// A full pays every burst byte it did not find live, whatever started it: the
/// burst left owed is at most the large arena and external bytes still live.
/// Without the cap a full begun outside a pump boundary (a loop poll) kept
/// births it had just proven dead, so every later burst boundary
/// (`readFileSync`) owed another full that again paid nothing.
/// `born_old`: old bytes born since the full's snapshot (R-BASELINE-MARKED);
/// growth toward the next full, not its live set.
pub(super) fn finish_full(
    live: usize,
    freed: usize,
    arena_large_live: Option<usize>,
    born_old: usize,
) {
    sample_arena();
    let live = live.saturating_add(super::malloc::malloc_resident_bytes());
    let mature_live = mature_resident_bytes().saturating_sub(born_old);
    ACCOUNT.with(|account| {
        let previous = account.0.get();
        let mature_reclaimed = previous.mature_at_full_start.saturating_sub(mature_live);
        if super::diagnostic_hooks::enabled() {
            eprintln!("[gc-byte-pacing] thread={:?} allocated={} large={} process_debt={} live={} freed={} mature_live={} mature_reclaimed={} backoff={}",
                std::thread::current().id(), previous.allocated, previous.large,
                PROCESS_DEBT.load(Ordering::Relaxed), live, freed, mature_live, mature_reclaimed, previous.backoff);
        }
        PROCESS_DEBT.fetch_sub(previous.published, Ordering::Relaxed);
        // Cheap nursery garbage must not make a full look productive while
        // the mature live set remains unchanged. Allocate-black births can
        // mask reclaimed old bytes; conservatively credit the net reduction.
        let productive = mature_reclaimed >= 4 * MIB && mature_reclaimed >= mature_live / 4;
        let boundary = previous.boundary_full;
        let next_backoff = |shift: u32| {
            if productive { 0 }
            else if mature_live <= previous.live_after_full.saturating_add(4 * MIB) {
                (shift + 1).min(3)
            } else { shift }
        };
        let mut burst = previous.burst.saturating_sub(previous.burst_at_full_start);
        if let Some(arena_large_live) = arena_large_live {
            burst = burst.min(
                arena_large_live.saturating_add(super::policy::external_side_live_bytes()),
            );
        }
        account.0.set(Debt {
            live_after_full: mature_live,
            backoff: next_backoff(previous.backoff),
            burst,
            burst_unpaid_at_full: burst,
            burst_backoff: if boundary { next_backoff(previous.burst_backoff) }
                else { previous.burst_backoff },
            seen_arena: previous.seen_arena,
            seen_large: previous.seen_large,
            park_mature: mature_live,
            ..Debt::default()
        });
        super::trigger_watermark::retire_trigger_watermark();
    });
}

/// The sweep after a marking cycle released external bytes the full counted live.
pub(super) fn note_swept_external(bytes: usize) {
    ACCOUNT.with(|account| {
        let mut debt = account.0.get();
        debt.live_after_full = debt.live_after_full.saturating_sub(bytes);
        debt.park_mature = debt.park_mature.saturating_sub(bytes);
        account.0.set(debt);
    });
}

/// R-ARM-OWNS (TRIGFULL1 v2): the one reading `R` an open old full is paced
/// and limited by: old reclaimable, live external and malloc-resident bytes.
pub(in crate::gc) fn mature_resident_bytes() -> usize {
    super::policy::old_gen_reclaimable_pressure_bytes()
        .saturating_add(super::policy::external_side_live_bytes())
        .saturating_add(super::malloc::malloc_resident_bytes())
}

/// A burst boundary still uses the normal guarded precise collection path.
pub(crate) fn burst_boundary() -> bool {
    // Bytes a mutator already released are not reclaimable by a full; only
    // old storage and live external bytes can be owed to this boundary.
    let pressure = || {
        super::policy::old_gen_reclaimable_pressure_bytes()
            .saturating_add(super::policy::external_side_live_bytes())
    };
    let Some((arm, _)) = due_arm(pressure, true, Lead::default()) else {
        return false;
    };
    // An unfinished non-moving minor blocks every precise safepoint. A
    // worker about to park might never supply its remaining slices. Finish
    // it through its guarded stepper only when mature reclaim is owed.
    // Keep forced budgeted-old schedules sliced for sweep-window testing.
    let mut arm = arm;
    if super::policy::gc_budgeted_cycle_active() && !super::schedule::budgeted_old_reclaim_forced()
    {
        // An open FULL is the reclaim this boundary would ask for: capped
        // assists and the park's slices are paying it, and the arm is asked
        // again at the first boundary after it finishes (IDLEFULL1). Draining
        // it here was a synchronous full inside the burst.
        if super::policy::gc_budgeted_full_cycle_active() {
            return false;
        }
        super::policy::gc_drain_active_budgeted_cycle("old_reclaim");
        match due_arm(pressure, true, Lead::default()) {
            Some((again, _)) => arm = again,
            None => return false,
        }
    }
    super::diagnostic_hooks::note_reclaim_reason(arm);
    super::diagnostic_hooks::log_burst_boundary(arm);
    super::policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    // A native producer may return to a compiled loop rather than the pump
    // that explicitly invokes a precise poll. Arm the same existing handoff
    // as alloc-point deferral, including the nursery arm's slack base.
    if super::policy::gc_moving_loop_polls_enabled()
        && !crate::pheap::scan::any_point()
        && !super::policy::GC_SAFEPOINT_PENDING.with(Cell::get)
    {
        super::policy::GC_SAFEPOINT_DEFER_ARENA_BASE
            .with(|base| base.set(crate::arena::arena_total_bytes()));
        super::policy::set_safepoint_pending(true);
    }
    true
}

/// The park's question (IDLEFULL1, rule R-PARK-OWED): does a byte-pacing arm
/// owe a full now, or would the next activity period trip it if it adds what
/// the last one did? The last period is measured from the previous park, or
/// from the last full when one ran since. The park is the outermost boundary,
/// so the arms are asked as at a boundary. Records this park as the start of
/// the next period.
pub(super) fn owed_at_park() -> Option<(&'static str, usize)> {
    let pressure = super::policy::old_gen_reclaimable_pressure_bytes()
        .saturating_add(super::policy::external_side_live_bytes());
    let mature = pressure.saturating_add(super::malloc::malloc_resident_bytes());
    sample_arena();
    let lead = ACCOUNT.with(|account| {
        let mut debt = account.0.get();
        let lead = Lead {
            mature: mature.saturating_sub(debt.park_mature),
            allocated: debt.allocated.saturating_sub(debt.park_allocated),
        };
        debt.park_mature = mature;
        debt.park_allocated = debt.allocated;
        account.0.set(debt);
        lead
    });
    #[cfg(test)]
    let lead = if PARK_LEAD_SABOTAGED.with(Cell::get) {
        Lead::default()
    } else {
        lead
    };
    due_arm(|| pressure, true, lead)
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the R-PARK-OWED fixture: the park asks only "owed now".
    pub(super) static PARK_LEAD_SABOTAGED: Cell<bool> = const { Cell::new(false) };
}

thread_local! {
    static BURST_BOUNDARY: Cell<bool> = const { Cell::new(false) };
    static COLLECTOR_STEP: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn collector_step_active() -> bool {
    COLLECTOR_STEP.with(Cell::get)
}

/// The enforced half of the generated GC-effects `throws` premise: a
/// collection never unwinds into the frame that triggered it
/// (`scripts/gc_call_effects/seeds.txt`, kinds `collector` and `poll` are cut
/// in the `throws` solve). Called on the THROW path only, by `js_throw` and by
/// every raise entry (the Itanium and SEH raises, the aarch64 fast transport),
/// so the no-throw path pays nothing. A JS throw raised while a collector step
/// is in progress is a runtime defect, never a catchable exception: it aborts
/// here instead of unwinding through a frame the codegen compiled as a plain
/// `call`.
#[inline]
pub(crate) fn forbid_throw_in_collection() {
    if COLLECTOR_STEP.with(Cell::get) {
        throw_in_collection_abort();
    }
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn throw_in_collection_abort() -> ! {
    eprintln!(
        "perry: FATAL: a JavaScript exception was raised during a garbage collection; \
         the collector never throws, and an unwind here would skip frames the \
         compiler emitted as plain calls"
    );
    std::process::abort();
}

#[cfg(test)]
thread_local! {
    /// Test-only sabotage hook: runs inside the collector step, right after the
    /// step flag is set. Lets a test raise a throw from "inside a collection".
    static TEST_STEP_HOOK: Cell<Option<fn()>> = const { Cell::new(None) };
}

pub(super) struct CollectorStepGuard(bool);

impl CollectorStepGuard {
    pub(super) fn enter() -> Self {
        sample_arena();
        let guard = Self(COLLECTOR_STEP.with(|active| active.replace(true)));
        #[cfg(test)]
        if let Some(hook) = TEST_STEP_HOOK.with(Cell::get) {
            hook();
        }
        guard
    }
}

impl Drop for CollectorStepGuard {
    fn drop(&mut self) {
        // Sample while the guard is active: collector bumps are not debt.
        sample_arena();
        COLLECTOR_STEP.with(|active| active.set(self.0));
    }
}

#[cfg(test)]
pub(super) fn test_debt() -> (usize, usize) {
    sample_arena();
    ACCOUNT.with(|account| (account.0.get().allocated, account.0.get().large))
}

/// Bytes charged or born on this thread that `published` does not have, read
/// without a sample.
#[cfg(test)]
pub(super) fn test_unpublished() -> usize {
    let born = crate::arena::allocation_totals().0;
    ACCOUNT.with(|account| {
        let debt = account.0.get();
        debt.allocated - debt.published + (born - debt.seen_arena)
    })
}

/// `(allocated, large, burst, live_after_full, process debt)`, for fixture messages.
#[cfg(test)]
pub(super) fn test_debt_view() -> (usize, usize, usize, usize, usize) {
    sample_arena();
    ACCOUNT.with(|account| {
        let d = account.0.get();
        (
            d.allocated,
            d.large,
            d.burst,
            d.live_after_full,
            PROCESS_DEBT.load(Ordering::Relaxed),
        )
    })
}

/// `(burst, burst_unpaid_at_full)`.
#[cfg(test)]
pub(super) fn test_burst_debt() -> (usize, usize) {
    sample_arena();
    ACCOUNT.with(|account| {
        let debt = account.0.get();
        (debt.burst, debt.burst_unpaid_at_full)
    })
}

pub(super) fn checkpoint() {
    sample_arena();
}

/// Could [`sample_arena`] now publish debt? Answered from the page heap's
/// running count of the bytes it handed out, which is never below the bytes
/// born: while even that count stays under one batch, neither `published` nor
/// the process total moves, and the births wait in the count for the next sample.
///
/// The bound: after every question that reaches [`due_arm`], and at the entry of a
/// boundary, `published` is less than one batch
/// (`PUBLISH_BYTES`) below all bytes this thread ever charged or gave birth to.
/// It does not add up. External bytes that publish between two questions leave
/// the unsampled births out, but they stay in the difference tested here, so
/// the question that finds a batch of them charges them all.
#[inline]
fn sample_would_publish() -> bool {
    let debt = ACCOUNT.with(|account| account.0.get());
    let owed = debt.allocated.saturating_sub(debt.published);
    owed.saturating_add(unsampled_at_most(&debt)) >= PUBLISH_BYTES
}

/// The same bound for the burst arms: could [`sample_arena`] now bring one of them
/// to its debt? The large births are known exactly.
#[inline]
fn sample_would_owe_a_burst() -> bool {
    let mut debt = ACCOUNT.with(|account| account.0.get());
    let large = crate::pheap::born_large_bytes().saturating_sub(debt.seen_large);
    debt.allocated = debt.allocated.saturating_add(unsampled_at_most(&debt));
    debt.large = debt.large.saturating_add(large);
    debt.burst = debt.burst.saturating_add(large);
    debt.burst_owed()
}

/// The births no sample has charged yet, the open runs whole.
fn unsampled_at_most(debt: &Debt) -> usize {
    if crate::pheap::sabotage_unsampled() {
        return 0;
    }
    crate::pheap::handed_out_bytes().saturating_sub(debt.seen_arena)
}

fn sample_arena() {
    // Runtime helpers and generated code share the Eden offset. Every debt
    // sample must first materialize that offset, including policy questions
    // between checkpoints and the sample before a collector guard drops.
    crate::arena::sync_inline_arena_state();
    let (bytes, large) = crate::arena::allocation_totals();
    let (new_bytes, new_large) = ACCOUNT.with(|account| {
        let mut debt = account.0.get();
        let delta = (
            bytes.saturating_sub(debt.seen_arena),
            large.saturating_sub(debt.seen_large),
        );
        debt.seen_arena = bytes;
        debt.seen_large = large;
        account.0.set(debt);
        delta
    });
    // Charge the large share separately without calling it nursery churn.
    note_allocation(new_large, true);
    note_allocation(new_bytes.saturating_sub(new_large), false);
}

/// Marks the outermost pump checkpoint. A full begun here can pay the burst
/// present at its start; allocation bytes themselves reset on every full.
pub(crate) struct BurstBoundaryGuard(bool);

impl BurstBoundaryGuard {
    pub(crate) fn enter() -> Self {
        // The poll at the boundary may be answered by the trigger watermark, which
        // only published debt retires.
        if sample_would_publish() {
            checkpoint();
        }
        Self(BURST_BOUNDARY.with(|boundary| boundary.replace(true)))
    }
    /// Whether this thread is inside the outermost pump checkpoint.
    pub(crate) fn active() -> bool {
        BURST_BOUNDARY.with(Cell::get)
    }
}

impl Drop for BurstBoundaryGuard {
    fn drop(&mut self) {
        BURST_BOUNDARY.with(|boundary| boundary.set(self.0));
    }
}

/// The legacy JSON output route is justified by a copying nursery's cost.
/// Large non-moving owners count against the young budget, but cannot stand
/// in for the moving tree this staged workaround was written for.
pub(crate) fn moving_young_generation_holds_a_nursery() -> bool {
    super::policy::young_generation_holds_a_nursery()
        && crate::arena::moving_from_space_in_use_bytes() >= super::gc_scavenge_nursery_cap_bytes()
}

/// Installed reporting arm; the collector calls the coarse optional slot.
pub(super) fn report_burst_boundary(arm: &'static str) {
    if super::telemetry::gc_log_enabled() {
        let debt = ACCOUNT.with(|account| account.0.get());
        eprintln!(
            "[gc-log] owed arm={arm} pressure={} allocated={} large={} burst={} live_after_full={} unpaid={} backoff={} burst_backoff={}",
            super::policy::old_gen_reclaimable_pressure_bytes()
                .saturating_add(super::policy::external_side_live_bytes()),
            debt.allocated,
            debt.large,
            debt.burst,
            debt.live_after_full,
            debt.burst_unpaid_at_full,
            debt.backoff,
            debt.burst_backoff
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABORT_CHILD_ENV: &str = "PERRY_TEST_THROW_IN_COLLECTION_CHILD";

    /// A JS throw raised from inside a collection must abort the process with
    /// the fatal message, never unwind (the premise of the generated
    /// `throws` column). The child process installs the sabotage hook, runs a
    /// real collection and throws from inside it; the parent checks it died by
    /// abort and said why.
    #[test]
    fn js_throw_inside_a_collection_aborts() {
        if std::env::var_os(ABORT_CHILD_ENV).is_some() {
            TEST_STEP_HOOK.with(|h| h.set(Some(|| crate::exception::test_throw(1.0))));
            let _ = super::super::gc_collect_minor();
            // Reaching here means the throw returned or unwound: fail loudly.
            std::process::exit(77);
        }
        let out = crate::test_support::this_test_process()
            .env(ABORT_CHILD_ENV, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("exception was raised during a garbage collection"),
            "no fatal message; status {:?}, stderr: {stderr}",
            out.status
        );
        assert_ne!(out.status.code(), Some(77), "the throw returned");
        assert!(!out.status.success());
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(out.status.signal(), Some(6), "expected SIGABRT");
        }
    }

    /// Outside a collection the check is inert.
    #[test]
    fn forbid_throw_is_inert_outside_a_collection() {
        forbid_throw_in_collection();
        let _step = CollectorStepGuard::enter();
        drop(_step);
        forbid_throw_in_collection();
    }
}
