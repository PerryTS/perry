//! Precise safepoints: the safepoint-only contract, the moving-minor slack a
//! deferral may grow by, and the moving minor a precise poll
//! (`js_gc_loop_safepoint`) runs.

use super::*;

/// `PERRY_GC_SAFEPOINT_ONLY` — research contract for the native-root modes
/// (`exp/stackmap-viability`): a collection that skips the conservative stack
/// scan consumes only precise roots, and with native stack maps active those
/// roots exist only at mapped PCs — so such a collection may begin only at a
/// declared safepoint; anywhere else it must scan conservatively. Codegen
/// reads the same env to stop emitting statepoints around audited
/// allocate-but-never-reenter helpers; the enforcement in `cycle.rs` is what
/// turns the property from emergent (every possibly-collecting call happens
/// to be mapped) into enforced.
///
/// `1`/`on`/`true` — HEAL: an undeclared precise-root cycle has the
/// conservative scan forced for that cycle (sound: the scan restores
/// liveness, and a conservatively-scanned cycle is non-moving). This is the
/// measuring mode: alloc-point full collections are legitimate today and
/// simply pay the scan.
/// `strict` — PANIC on any undeclared precise-root cycle. This is the gate
/// mode that proves the enforcement is live.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::gc) enum SafepointOnlyContract {
    Off,
    Heal,
    Strict,
}

pub(in crate::gc) fn gc_safepoint_only_contract() -> SafepointOnlyContract {
    use std::sync::OnceLock;
    static CACHED: OnceLock<SafepointOnlyContract> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        safepoint_only_contract_from_value(std::env::var("PERRY_GC_SAFEPOINT_ONLY").ok().as_deref())
    })
}

/// Pure value→contract mapping (#7991), so both directions are testable without
/// touching the process environment. The boolean arm shares the one GC
/// boolean-ish vocabulary; `strict` is this knob's own third state.
pub(in crate::gc) fn safepoint_only_contract_from_value(
    raw: Option<&str>,
) -> SafepointOnlyContract {
    if matches!(
        raw.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("strict")
    ) {
        return SafepointOnlyContract::Strict;
    }
    if super::env_flag_from_value(raw) {
        return SafepointOnlyContract::Heal;
    }
    SafepointOnlyContract::Off
}

/// Contract enforcement chokepoint, called once at every synchronous
/// collection entry. When an undeclared precise-root collection is about to
/// begin, heal mode returns a scan-override guard that must be held for the
/// WHOLE collection: it flips the thread-local override that every consumer
/// of `conservative_stack_scan_decision()` reads — the root-scan subphase,
/// copying-minor eligibility, and the evacuation verifier alike. A previous
/// revision healed by overriding a local variable inside the root-scan
/// subphase only; copying-minor eligibility still read the global decision,
/// concluded there were no conservative roots to pin, and forced evacuation
/// moved objects that raw native-stack words still pointed at.
pub(in crate::gc) fn contract_scan_heal_guard() -> Option<super::roots::ManualGcScanGuard> {
    if gc_safepoint_only_contract() == SafepointOnlyContract::Off {
        return None;
    }
    if !super::roots::native_stack_maps_active() || GC_AT_DECLARED_SAFEPOINT.with(Cell::get) {
        return None;
    }
    if matches!(
        super::roots::conservative_stack_scan_decision(),
        super::roots::ConservativeStackScanDecision::Scan
    ) {
        return None;
    }
    if gc_safepoint_only_contract() == SafepointOnlyContract::Strict {
        panic!(
            "PERRY_GC_SAFEPOINT_ONLY: precise-root collection began outside \
             a declared safepoint"
        );
    }
    Some(super::roots::ManualGcScanGuard::force_full_scan(
        super::ConservativeScanSite::SafepointContractHeal,
    ))
}

/// RAII marker for a declared-safepoint drain. Nesting-safe: restores the
/// previous value so a poll firing inside a manual `gc()` cannot clear it.
pub(in crate::gc) struct DeclaredSafepointGuard {
    prev: bool,
}

impl DeclaredSafepointGuard {
    pub(in crate::gc) fn enter() -> Self {
        let prev = GC_AT_DECLARED_SAFEPOINT.with(|flag| flag.replace(true));
        Self { prev }
    }
}

impl Drop for DeclaredSafepointGuard {
    fn drop(&mut self) {
        let prev = self.prev;
        GC_AT_DECLARED_SAFEPOINT.with(|flag| flag.set(prev));
    }
}

/// Committed arena bytes a deferred nursery trigger may allocate **past the
/// point at which it was deferred** before the alloc-point non-moving minor
/// runs as the safety valve (Phase 2/3). Loop back-edge polls drain the pending
/// flag every iteration, so the arena never grows near this in normal code; the
/// slack bounds RSS for code that reaches no safepoint before the next trigger —
/// a synchronous loop on a specialized lowering path that doesn't yet emit the
/// poll, or a single mega-expression.
///
/// ★ #7024: this is a SLACK (a delta from the deferral point), not an absolute
/// arena size, and that is the whole point. It was an absolute cap derived by
/// `budget_scaled(_, 1, 4, 2 MB)` — **the same formula as
/// `gc_trigger_absolute_ceiling_bytes()`**. `gc_budgeted_due_trigger()` reports
/// `ArenaBytes` due exactly when `arena_total_bytes() >= trigger`, and the
/// deferral required `arena_total_bytes() < cap`; under any explicit
/// `PERRY_GC_HEAP_LIMIT` the two collapsed to the same number, so the two
/// predicates became exact complements and the deferral was *unreachable* — the
/// copying minor could never run under the very pressure setting the stress
/// matrix used to provoke it (`default` arm: 0 copying minors on all 22 corpus
/// rows). A delta cannot collapse into the trigger, at any heap budget: the
/// first deferral of a cycle is always taken and the arena is allowed a bounded
/// amount of growth to reach a poll.
pub(in crate::gc) const GC_MOVING_DEFER_SLACK_BYTES: usize = 64 * 1024 * 1024;

/// Whether an alloc-point nursery trigger may (still) be deferred to the next
/// precise-root safepoint.
///
/// `deferred_at` is `Some(arena_total_at_the_first_deferral)` while a deferral
/// is outstanding, `None` when none is. The first deferral of a cycle is
/// unconditional — deferring is the *sound* path (it collects with precise,
/// rewritable roots at a real safepoint) and the alloc-point fallback exists
/// only to bound growth when nothing drains the deferral. See
/// `GC_MOVING_DEFER_SLACK_BYTES` for why this is a delta and not an absolute
/// cap (#7024).
#[inline]
pub(in crate::gc) fn moving_defer_within_slack(
    arena_total: usize,
    deferred_at: Option<usize>,
    slack: usize,
) -> bool {
    match deferred_at {
        None => true,
        Some(base) => arena_total < base.saturating_add(slack),
    }
}

/// Phase 1 of the moving-GC project: run a copying (moving) minor at a
/// precise-root safepoint — the outermost microtask-pump boundary, where the
/// JS stack has fully unwound so no live heap pointer sits in an unspilled
/// register. Unlike the alloc-point nursery-churn arm, NO `force_full_scan` is
/// taken: `conservative_stack_scan_decision()` stays `SkipDisabled`, so the
/// copying minor is eligible with precise, rewritable roots and actually MOVES
/// (compacting, O(survivors), no sweep) instead of falling back to the
/// non-moving minor. Trigger detection + re-baseline mirror the nursery-churn
/// arm; this is purely additive (the alloc-point fallback is untouched) and
/// gated by `gc_moving_safepoint_enabled` (**default ON**; the kill switch is
/// `PERRY_GC_MOVING_SAFEPOINT=0`).
///
/// Returns whether the safepoint was HANDLED — false when an entry guard
/// blocked it (mid-allocation, suppressed, unsafe FFI zone, non-zero root-lock
/// depth, active budgeted cycle), true otherwise, including when it was handled
/// and nothing was due. A blocked safepoint consumes no schedule slot, so the
/// caller must not charge it a pacing stride either.
#[inline(never)]
pub(crate) fn gc_safepoint_moving_minor() -> bool {
    gc_safepoint_moving_minor_for(safepoint_due_trigger)
}

/// The ladder a precise safepoint asks. R-PACE-OLD (TRIGFULL1): while a
/// budgeted full that holds the young space outside itself is open, only its
/// young rungs (not malloc count): the open full is the old reclaim.
fn safepoint_due_trigger() -> Option<BudgetedGcTrigger> {
    if gc_budgeted_full_holds_young_out() {
        // Malloc-count pressure is the open full's: no minor for it.
        gc_budgeted_young_due_probe()
            .0
            .filter(|due| !matches!(due, BudgetedGcTrigger::MallocCount))
    } else {
        gc_budgeted_due_trigger()
    }
}

/// The entry guards of [`gc_safepoint_moving_minor`] for a host-owned heap:
/// never mid-allocation or suppressed, in an unsafe FFI zone, under a root
/// lock, or during a budgeted cycle.
#[cfg(feature = "external-gc")]
pub(in crate::gc) fn host_precise_safepoint_allowed() -> bool {
    let flags = GC_FLAGS.with(Cell::get);
    flags & (GC_FLAG_IN_ALLOC | GC_FLAG_SUPPRESSED) == 0
        && !gc_blocked_by_unsafe_zone()
        && GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() == 0)
        && !gc_budgeted_cycle_active()
}

/// [`gc_safepoint_moving_minor`] right after a boundary poll that found
/// nothing due ([`gc_boundary_safepoint_poll`]): no mutator code and no
/// collector step ran in between, so the trigger ladder's answer is still
/// "nothing due" and is not derived a second time. The entry guards, the
/// schedule tick, the pending-flag clear and a seed-selected collection run
/// exactly as on the evaluating path.
pub(crate) fn gc_safepoint_moving_minor_nothing_due() -> bool {
    gc_safepoint_moving_minor_for(|| None)
}

#[inline(always)]
fn gc_safepoint_moving_minor_for(due: impl FnOnce() -> Option<BudgetedGcTrigger>) -> bool {
    #[cfg(feature = "external-gc")]
    if super::host_active() {
        return super::external::host_precise_safepoint();
    }
    // The entry of a safepoint collection (poll, microtask and event-loop boundary).
    let handled = crate::pheap::scan::from_entry(|| gc_safepoint_moving_minor_collect(due));
    // The releases collections queued (`native_handle::finalize_native_handle_for_gc`)
    // run here, after this safepoint's own collection: on the owning thread,
    // outside every collection. The host arm above drains at the same point
    // (`host_precise_safepoint`). Only mid-allocation blocks them: an open
    // budgeted cycle, a root lock or an unsafe zone blocks a collection, not
    // the program, and a drop is program work (blocking on the budgeted guard
    // let a long cycle pile up thousands of owed drops). A foreign release
    // also waits for a no-collect region or a root lock above to close: those
    // are runtime frames that hold state (R-RELEASE-FREE).
    if GC_FLAGS.with(Cell::get) & GC_FLAG_IN_ALLOC == 0 {
        if foreign_release_point_is_free() {
            crate::native_handle::drain_deferred_releases();
        } else {
            drain_leaf_releases_and_rearm();
        }
    }
    handled
}

#[inline(always)]
fn gc_safepoint_moving_minor_collect(due: impl FnOnce() -> Option<BudgetedGcTrigger>) -> bool {
    // Same start guards the budgeted collector uses, minus the (here
    // irrelevant) scanner block: never collect mid-allocation, inside a
    // runtime handle scope, in an unsafe FFI zone, or during a budgeted cycle.
    let flags = GC_FLAGS.with(|f| f.get());
    let in_alloc = flags & (GC_FLAG_IN_ALLOC | GC_FLAG_SUPPRESSED) != 0;
    let unsafe_zone = gc_blocked_by_unsafe_zone();
    let root_lock = GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() != 0);
    // R-LIMIT-ASKED (b): the precise point the allocation points and external
    // births deferred their limit ask to. Asked first, in any phase of the
    // open full (one not yet holding the young space out blocks the minor
    // below, not the drain): past the limit, the full is drained here.
    if !in_alloc && !unsafe_zone && !root_lock && gc_budgeted_full_cycle_active() {
        let _declared = DeclaredSafepointGuard::enter();
        super::budgeted::ask_open_full_limit(super::budgeted::LimitAsk::Safepoint);
    }
    // R-PACE-OLD (TRIGFULL1): an open full that holds the young space outside
    // itself does not block: the minor runs beside it (`minor_in_cycle`) and
    // pays it one slice (`budgeted::pace_open_full_after_minor`). Any other
    // open cycle still does.
    let open_full = gc_budgeted_full_holds_young_out();
    #[cfg(test)]
    let open_full = open_full && !budgeted_test::SAFEPOINT_BLOCK_SABOTAGED.with(Cell::get);
    let budgeted = gc_budgeted_cycle_active() && !open_full;
    if in_alloc || unsafe_zone || root_lock || budgeted {
        // Blocked right now — leave GC_SAFEPOINT_PENDING set so the next poll
        // retries; do not clear it here.
        //
        // #7909: `budgeted` is the arm that can be PERMANENT. A budgeted cycle
        // started for nursery pressure that this pump's cadence cannot finish
        // rejects every later safepoint here, forever, so it is counted apart
        // from the transient arms.
        if budgeted {
            super::instruments::note_moving_safepoint_blocked_by_budgeted();
        }
        super::instruments::note_moving_safepoint_blocked(in_alloc, unsafe_zone, root_lock);
        return false;
    }
    // We are handling this safepoint (collect or find nothing due): clear the
    // deferral flag set by the alloc-point arm (Phase 2/3).
    //
    // #7154 tooling: this is also the one place the seeded GC-schedule counter
    // advances — after the entry guards, so a safepoint that could not have
    // collected never consumes a schedule slot, and once per handled safepoint
    // whichever arm reached us (loop back-edge poll or microtask-pump boundary).
    // Inert (one cached-`Option` load) unless `PERRY_GC_SCHEDULE_SEED` is set.
    let scheduled = super::schedule::schedule_tick();
    let due = due();
    if !scheduled
        && matches!(
            due,
            Some(BudgetedGcTrigger::ArenaBytes | BudgetedGcTrigger::YoungScavengeCap)
        )
        && super::json_defer::should_defer(true)
    {
        // Keep the poll armed: an allocation-free loop must still expire the
        // allowance. Seed-selected collections never take this branch.
        return true;
    }
    // `set_safepoint_pending`, not a raw `.set(false)`: since #7735 the pending
    // flag is mirrored into the poll arming word, and clearing it behind the
    // mirror would leave the back-edge poll armed forever.
    set_safepoint_pending(false);
    super::super::pheap_cycle::pay_sweep_debt();
    let _declared = DeclaredSafepointGuard::enter();
    if super::hook_window::run_request_owed_to_safepoint() {
        return true;
    }
    let kind = match due {
        // #7909: the nursery cap and the whole-arena trigger are the same
        // collection here — this IS the evacuating collector the cap is for.
        Some(BudgetedGcTrigger::ArenaBytes | BudgetedGcTrigger::YoungScavengeCap) => {
            GcTriggerKind::ArenaBytes
        }
        Some(BudgetedGcTrigger::MallocCount) => GcTriggerKind::MallocCount,
        // ★ #7148: this is the same precise-root safepoint the nursery minor uses, so old-gen
        // reclaim needs no forced conservative scan (the alloc-point arm does, because at an
        // allocation point that scan is what makes it sound). Run the full mark-sweep with
        // `SkipDisabled` roots. The alloc-point arm keeps only the bounded slack valve.
        Some(BudgetedGcTrigger::OldReclaim) => {
            // An open full is the old reclaim (R-PACE-OLD).
            if open_full
                || GC_OLD_RECLAIM_IN_PROGRESS.with(Cell::get)
                || super::schedule::budgeted_old_reclaim_forced()
            {
                return true;
            }
            // R-ARM-OWNS (TRIGFULL1 v2, rows 1-3): open the budgeted full here
            // for an arm that owes it ahead of its threshold (its opening minor
            // runs at this precise point); else the synchronous full below. At
            // the pump's outermost boundary the burst arms are asked too.
            let mut owed = super::budgeted::FullOwed::now(
                super::super::allocation_pacing::BurstBoundaryGuard::active(),
            );
            // An old reclaim an allocation point (or memory pressure) deferred
            // here is owed NOW: it was due where it was deferred, so its arm
            // is at its threshold (H = 0) and the synchronous full below runs
            // (R-AT-THRESHOLD-IS-SYNC).
            if GC_OLD_RECLAIM_PENDING.with(TriggerInput::get) {
                owed.headroom = 0;
            }
            if super::budgeted::gc_safepoint_try_open_old_reclaim(owed) {
                super::diagnostic_hooks::site_trigger_decision("safepoint", "OldReclaimOpen");
                super::record_safepoint_drain(super::SafepointDrainKind::OldReclaim);
                return true;
            }
            let _reentry = OldReclaimReentryGuard::enter();
            GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
            super::diagnostic_hooks::site_trigger_decision("safepoint", "OldReclaim");
            super::diagnostic_hooks::site_set_full_site("safepoint_old_reclaim");
            // No `force_full_scan`: roots are precise at this safepoint.
            gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes))
                .emit_after_current();
            super::record_safepoint_drain(super::SafepointDrainKind::OldReclaim);
            return true;
        }
        _ => {
            // No nursery-pressure trigger is due — nothing to collect here,
            // unless the seeded schedule (#7154 tooling) selected this
            // safepoint, in which case the point of the mode is to collect
            // anyway so an unrooted value moves on its first exposure (at the
            // default `PERRY_GC_SCHEDULE_RATE` of 5% that is one handled
            // safepoint in twenty, at rate 1 every one of them).
            // `gc_force_evacuate_enabled()` is true whenever a seed resolved,
            // so this minor MOVES survivors rather than sweeping in place.
            if !scheduled {
                return true;
            }
            super::schedule::note_schedule_forced_collection();
            GcTriggerKind::ArenaBytes
        }
    };
    let pre_in_use = crate::arena::arena_in_use_bytes();
    let pre_malloc_count = malloc_object_count();
    super::diagnostic_hooks::site_trigger_decision(
        "safepoint",
        match kind {
            GcTriggerKind::MallocCount => "MallocCount",
            _ => "ArenaBytes",
        },
    );
    // No `force_full_scan`: roots are precise at this safepoint.
    let outcome = super::gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(kind));
    match kind {
        GcTriggerKind::MallocCount => {
            gc_finish_malloc_trigger_collection(pre_malloc_count, pre_in_use, outcome);
        }
        _ => {
            gc_finish_arena_trigger_collection(pre_in_use, outcome);
        }
    }
    // The live-subject counter for every deferral gate: a test that asserts
    // "the conservative valve did not fire" is vacuous unless it can also show
    // the precise collection that replaced it actually ran (CLAUDE.md, four
    // ways a gate cannot fail — #4, the gate runs but its subject never did).
    super::record_safepoint_drain(super::SafepointDrainKind::NurseryMinor);
    if open_full {
        pace_open_full_after_minor();
    }
    true
}

/// Arm the precise-safepoint poll for work owed there (a deferred collection,
/// queued native releases), with the arena base the alloc-point slack valve
/// measures from. A no-op when it is already armed.
pub(crate) fn arm_precise_safepoint() {
    if GC_SAFEPOINT_PENDING.with(Cell::get) {
        return;
    }
    GC_SAFEPOINT_DEFER_ARENA_BASE.with(|base| base.set(crate::arena::arena_total_bytes()));
    set_safepoint_pending(true);
}

crate::perry_thread_local! {
    /// True while [`serve_owed_at_allocation_point`] or
    /// [`compiled_allocation_point`] runs owed releases: a release that
    /// allocates does not start a second drain below the first.
    static SERVING_OWED: Cell<bool> = const { Cell::new(false) };
}

/// The part of R-RELEASE-FREE (`native_handle::drain_foreign_releases`) the
/// runtime can read: not inside an allocation, not inside a no-collect region
/// and not under a root lock, each of which is a runtime frame above that
/// holds state. That no OTHER runtime frame holds a borrow or a lock is not
/// readable; it holds by where the callers of the foreign drain stand.
pub(crate) fn foreign_release_point_is_free() -> bool {
    GC_FLAGS.with(Cell::get) & (GC_FLAG_IN_ALLOC | GC_FLAG_SUPPRESSED) == 0
        && GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() == 0)
}

/// Leaf releases at a point where a foreign release may not run; what is left
/// of either kind stays owed.
pub(crate) fn drain_leaf_releases_and_rearm() {
    crate::native_handle::drain_leaf_releases();
    if crate::native_handle::deferred_releases_pending() {
        arm_precise_safepoint();
    }
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the scan-target fixtures: the runtime's own service points
    /// ([`serve_owed_at_allocation_point`], [`external_birth_point`]) do nothing.
    static SCAN_SERVICE_SABOTAGED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_sabotage_scan_service(on: bool) {
    SCAN_SERVICE_SABOTAGED.with(|sabotaged| sabotaged.set(on));
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the release-kind fixtures: every allocation slow path runs
    /// foreign releases too, whatever frame entered it.
    static RELEASE_KIND_SABOTAGED: Cell<bool> = const { Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_sabotage_release_kind(on: bool) {
    RELEASE_KIND_SABOTAGED.with(|sabotaged| sabotaged.set(on));
}

/// Fixtures: the allocation slow path as compiled code enters it
/// (`js_inline_arena_slow_alloc`): the compiled entry's first statement, then
/// one evaluated slow path.
#[cfg(test)]
pub(crate) fn test_compiled_allocation_slow_path() {
    compiled_allocation_point();
    super::gc_check_trigger_evaluate_from(crate::pheap::scan::from_entry);
}

/// Fixtures: is work owed to the precise safepoint on this thread?
#[cfg(test)]
pub(crate) fn test_safepoint_owed() -> bool {
    GC_SAFEPOINT_PENDING.with(Cell::get)
}

/// Fixtures: a full is owed to the precise safepoint, as memory pressure and
/// the handle registry owe it.
#[cfg(any(test, all(feature = "wasm-image-selftest", target_family = "wasm")))]
pub(crate) fn test_owe_full_to_safepoint() {
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    arm_precise_safepoint();
}

/// Fixtures: one evaluated allocation slow path (no published watermark in
/// the way).
#[cfg(test)]
pub(crate) fn test_allocation_slow_path() {
    super::gc_check_trigger_evaluate_from(crate::pheap::scan::from_entry);
}

/// Scan targets (`pheap::scan::any_point()`: the scan reads every frame whole
/// and compiled code holds no poll; wasm is not one). Work owed to the precise safepoint is
/// served by the runtime, at the end of every evaluated allocation slow path:
/// the collection the request asked for has run above (in scan mode the
/// allocation point collects whatever the trigger ladder finds due, it never
/// defers), so what is left is to retire the request and to run the releases
/// collections queued (`native_handle::finalize_native_handle_for_gc`).
///
/// Only LEAF releases run here (`native_payload::ReleaseKind`): this slow path
/// is entered by any runtime function that allocates (a JSON parse, a Map that
/// grows, the closing brace of a no-collect region), and such a frame may hold
/// a borrow, a lock or a half-updated table. A leaf release frees its own
/// memory and cannot reach any of that; it runs outside the collection's
/// entry, on the owning thread, and never inside an allocation, a no-collect
/// region or under a root lock: then the request stays owed and the next slow
/// path evaluates again. A FOREIGN release stays owed (the request stays
/// armed) until a point with no runtime frame above: the microtask and
/// event-loop boundaries, a runtime loop's safepoint, or the slow path
/// compiled code enters itself ([`compiled_allocation_point`]).
#[cold]
#[inline(never)]
pub(super) fn serve_owed_at_allocation_point(evaluated: bool) {
    #[cfg(test)]
    if SCAN_SERVICE_SABOTAGED.with(Cell::get) {
        return;
    }
    let blocked = !evaluated
        || GC_FLAGS.with(Cell::get) & (GC_FLAG_IN_ALLOC | GC_FLAG_SUPPRESSED) != 0
        || GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() != 0)
        || SERVING_OWED.with(Cell::get);
    if blocked {
        crate::gc::trigger_watermark::retire_trigger_watermark();
        return;
    }
    set_safepoint_pending(false);
    // What a lifecycle hook asked for: a loop that reaches no microtask
    // boundary has no other point for it here.
    crate::pheap::scan::from_entry(super::hook_window::run_request_owed_to_safepoint);
    SERVING_OWED.with(|serving| serving.set(true));
    crate::native_handle::drain_leaf_releases();
    #[cfg(test)]
    if RELEASE_KIND_SABOTAGED.with(Cell::get) {
        crate::native_handle::test_drain_foreign_releases_anywhere();
    }
    SERVING_OWED.with(|serving| serving.set(false));
    // A remainder of the leaf batch, and every foreign release: still owed.
    if crate::native_handle::deferred_releases_pending() {
        arm_precise_safepoint();
    }
}

/// Scan targets: the first statement of the allocation slow path that compiled
/// code calls on an inline miss (`js_inline_arena_slow_alloc`). No runtime
/// function calls that symbol (the runtime's own allocators enter
/// `arena::inline::slow_alloc_shared` and the allocators below it), so the
/// frame above is compiled code: it holds JS values, which the scan reads, and
/// no runtime borrow, lock or half-made update. This is where the FOREIGN
/// releases run for code that reaches no microtask boundary. Compiled code a
/// runtime function called back (an array callback) is the case a compiled
/// loop poll served before scan targets had none.
///
/// Where the scan cannot read the runtime's frames (wasm), this is a point
/// where what is due runs (`gc::policy::owe_to_compiled_code`), as at a loop
/// poll: the caller has stored what it holds, and a runtime function further
/// up has let compiled code run.
/// Precise targets: nothing; their compiled poll serves the request.
#[inline(always)]
pub(crate) fn compiled_allocation_point() {
    if GC_SAFEPOINT_PENDING.with(Cell::get) {
        if crate::pheap::scan::any_point() {
            serve_foreign_at_compiled_allocation();
        } else if crate::pheap::scan::compiled_points_only() {
            js_gc_loop_safepoint();
        }
    }
}

#[cold]
#[inline(never)]
fn serve_foreign_at_compiled_allocation() {
    #[cfg(test)]
    if SCAN_SERVICE_SABOTAGED.with(Cell::get) {
        return;
    }
    if SERVING_OWED.with(Cell::get)
        || !crate::native_handle::foreign_releases_pending()
        || !foreign_release_point_is_free()
    {
        return;
    }
    SERVING_OWED.with(|serving| serving.set(true));
    crate::native_handle::drain_foreign_releases();
    SERVING_OWED.with(|serving| serving.set(false));
    // The request stays armed: the slow path this call opens evaluates (the
    // arming retired the watermark) and retires it when nothing is left.
}

/// Scan targets, R-RELEASE-ENTRY. A loop that creates foreign native handles
/// without an inline allocation and without a microtask boundary owes their
/// releases to no other point: the births are external births entered from
/// runtime frames, which run leaf releases only. Two places therefore run the
/// owed foreign releases before native code that can create a handle:
///
/// - compiled code, directly before it calls such a runtime symbol by name
///   (`Entry::births_native` of the archive's effects table), through
///   [`js_gc_native_entry`];
/// - the runtime's one ladder for a call of a native function VALUE
///   (`closure::dispatch::calln`), through [`value_call_point`]: a callback a
///   built-in runs, a promise reaction, a bound or by-name method.
///
/// Why the first is free: the symbol is called by compiled code alone, so the
/// frame above holds JS values, which the scan reads, and no runtime borrow,
/// lock or half-made update; and the compiled caller already assumes that the
/// call it is about to make runs arbitrary code, so it holds no fact a release
/// could break.
///
/// Why the second is free: whoever calls a function value lets it run
/// anything. Had the callee been a compiled function, the points in its body
/// would have run the same releases under the same frames.
///
/// Both check a no-collect region and a root lock further up
/// ([`foreign_release_point_is_free`]). What is owed here was queued by a
/// collection that found the cell dead: no argument already evaluated for the
/// call can name it. A release that allocates may collect; the arguments are
/// in the frames the scan reads.
///
/// The request stays armed (other work may be owed to the precise safepoint):
/// the next evaluated allocation slow path retires it.
/// Precise targets: nothing; their compiled poll serves the request.
///
/// Where the scan cannot read the runtime's frames (wasm), the second place is
/// also where what is due runs ([`collect_before_value_call`]): a native callee
/// has no poll, and a runtime loop over one (`forEach` with a built-in) reaches
/// no other point. `args` are the values the caller of this function still
/// holds in its own locals, next to `callee` and `this`; it is evaluated only
/// for a collection.
#[inline(always)]
pub(crate) fn value_call_point<A: AsRef<[f64]>>(
    callee: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: impl FnOnce() -> A,
) {
    if GC_SAFEPOINT_PENDING.with(Cell::get) {
        #[cfg(any(target_family = "wasm", test))]
        if crate::pheap::scan::compiled_points_only() {
            collect_before_value_call(callee, this, args().as_ref());
            return;
        }
        let _ = (callee, this, args);
        serve_foreign_at_value_call();
    }
}

/// R-COMPILED-POINT for a callee that is not compiled: the collection a
/// compiled callee would start at its entry, under the same frames. Whoever
/// calls a function value lets it run anything, so each of those frames keeps
/// what it needs in roots; the operands of this call are the callee's to keep,
/// and it does so here. Nothing moves, so the caller's copies stay right.
#[cfg(any(target_family = "wasm", test))]
#[cold]
#[inline(never)]
fn collect_before_value_call(
    callee: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: &[f64],
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let _callee = scope.root_raw_const_ptr(callee);
    let _this = scope.root_nanbox_f64(this.as_f64());
    let _args = scope.root_nanbox_f64_slice(args);
    js_gc_loop_safepoint();
}

/// The out-of-line half of [`value_call_point`]. The effects analyzer finds
/// the call ladder by this name (`perry-gc-effects`, `native_births.rs`).
#[cold]
#[inline(never)]
fn serve_foreign_at_value_call() {
    if crate::pheap::scan::any_point() {
        serve_foreign_at_compiled_allocation();
    }
}

/// See [`value_call_point`]. No runtime, stdlib or extension function calls
/// this symbol: the frame above is compiled code.
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_native_entry() {
    compiled_allocation_point();
}

/// Scan targets: the allocation slow path of an external birth (a byte store's
/// backing, a JSON tape, a native payload's bytes, an addon's external
/// memory). Such a birth bumps no page-heap window, so no cell slow path
/// follows it; when work is owed to the precise safepoint (the external birth
/// step, `external_side::gc_note_external_side_alloc`, owes it every
/// `GC_EXTERNAL_SIDE_ALLOC_STEP` bytes; queued releases; an owed handle trace)
/// the birth evaluates the trigger ladder here as a cell slow path does, and
/// is served like one. Called AFTER the birth is complete and accounted: the
/// newborn is an initialized cell whose address lives in the caller's frame
/// (a spill slot or a callee-saved register), which the conservative scan
/// reads from this entry's origin (`pheap::scan::from_entry`).
/// Precise targets: nothing; their compiled poll serves the request.
#[inline]
pub(crate) fn external_birth_point() {
    if GC_SAFEPOINT_PENDING.with(Cell::get) && crate::pheap::scan::any_point() {
        evaluate_at_external_birth();
    }
}

/// Scan targets: the allocation point of a cell that is old from birth. Its
/// allocator never collects (`pheap::alloc_old`: it is legal inside a
/// collection and under callers that hold unfinished cells), so the creator of
/// such cells calls this AFTER the cell is complete, under the same terms as
/// [`external_birth_point`]. It acts only when the birth took new memory. A
/// program loop that creates nothing else (byte arrays, views) has no other
/// allocation point.
#[inline]
pub(crate) fn old_birth_point() {
    if crate::pheap::trigger_owed() && crate::pheap::scan::any_point() {
        crate::pheap::trigger_asked();
        // The birth counted itself against the published answer (`old_rose`).
        if super::trigger_watermark::nothing_due() {
            #[cfg(test)]
            super::trigger_watermark::verify_nothing_due();
            if crate::pheap::verifying() {
                super::old_reclaim::verify_quiet();
            }
            return;
        }
        evaluate_at_external_birth();
    }
}

/// One evaluated allocation slow path for a birth that has none of its own.
#[cold]
#[inline(never)]
pub(crate) fn evaluate_at_external_birth() {
    #[cfg(test)]
    if SCAN_SERVICE_SABOTAGED.with(Cell::get) {
        return;
    }
    super::gc_check_trigger_evaluate_from(crate::pheap::scan::from_entry);
}

/// The poll of a runtime loop that allocates without returning to compiled
/// code (a native stream pump, the interpreter). Precise targets: the compiled
/// poll's own entry, with this caller's frame. Scan targets: the same body,
/// entered by the runtime (compiled code never enters it there, see
/// [`js_gc_loop_safepoint_armed`]).
pub(crate) fn runtime_loop_safepoint() {
    if !crate::pheap::scan::any_point() {
        js_gc_loop_safepoint();
        return;
    }
    if super::PERRY_GC_POLL_ARMED.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        loop_safepoint_armed(0, 0, 0);
    }
}

/// The ONLY writer of `GC_SAFEPOINT_PENDING`.
///
/// The flag has a process-global shadow, `gc::poll_arm::PERRY_GC_POLL_ARMED`,
/// because the back-edge poll's fast path may not read a thread-local — on
/// Darwin that is a call to `_tlv_get_addr`, and at 20 M back-edges per
/// `churn_alloc.ts` run it cost 3 ns each (see `gc/poll_arm.rs`). Keeping the
/// two in step is this function's whole job: the `Cell` is the truth for THIS
/// thread, the counter is a conservative superset over all of them, and only
/// transitions move it, so the count is threads-with-a-deferral rather than
/// deferral-events.
pub(crate) fn set_safepoint_pending(pending: bool) {
    // Collection off (see `pheap::collection_off`). A
    // deferral that no poll can ever drain would leave the back-edge poll
    // armed for the rest of the run (every iteration takes the armed call).
    if pending && crate::pheap::collection_off() {
        return;
    }
    GC_SAFEPOINT_PENDING.with(|flag| {
        if flag.get() == pending {
            return;
        }
        flag.set(pending);
        if pending {
            super::arm_poll();
            // Scan targets: no compiled poll reads the word. The next
            // allocation slow path serves what is owed
            // ([`serve_owed_at_allocation_point`]), so it evaluates instead of
            // taking the published "nothing is due".
            if crate::pheap::scan::any_point() {
                crate::gc::trigger_watermark::retire_trigger_watermark();
            }
        } else {
            super::disarm_poll();
        }
    });
}

crate::cteval!(pure);
/// Phase 2 of the moving-GC project: codegen emits a call to this at loop
/// back-edges. At a back-edge the loop-body expression has completed, so no
/// heap value lives in an unspilled register (every live value is a named local
/// on the shadow stack): a precise-root safepoint. If moving mode is on and an
/// alloc-point nursery trigger deferred a collection (`GC_SAFEPOINT_PENDING`),
/// drain it here so the copying minor MOVES survivors.
///
/// **The `armed` load is the entire function on the overwhelmingly common
/// path**, and that is a deliberate structure rather than a micro-optimisation.
/// Every allocating loop back-edge in the program lands here — 20 million times
/// in `bench/churn_alloc.ts` — so this is a per-iteration cost of the language,
/// paid whether or not any collection is ever due. #7721 turned the polls on by
/// default (correctly: they are the only precise nursery-collection point a
/// compute-only program reaches) with the body below still doing two `OnceLock`
/// acquire loads, an unconditional atomic increment and a thread-local read,
/// and that cost `churn_alloc` 0.36 s → 0.42, `push_cls` 0.34 → 0.40 and
/// `push_num` 0.13 → 0.17. `gc/poll_arm.rs` carries the measurement and the
/// invariant; `PERRY_GC_POLL_ARMED == 0` is a proof there is nothing to do.
///
/// Codegen normally makes even this call disappear — it loads the same word
/// inline and branches around the call — so reaching this body at all means
/// either the word was armed or the module came from a path that emits the
/// bare call. Both must still work, which is why the check is repeated here
/// rather than delegated to the compiler.
#[cfg(not(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu")))]
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_loop_safepoint() {
    if !super::poll_armed() {
        return;
    }
    js_gc_loop_safepoint_armed(0, 0, 0);
}

crate::cteval!(pure);
/// x86-64 Linux: the same unarmed path written out (load the word through the
/// GOT, compare, return: one instruction fewer than rustc's load, test,
/// branch), so the armed path can hand the body its caller's frame
/// (`roots::walk_origin`) in the argument registers and tail-jump to it. A
/// collection the poll runs then walks from the JS frame that polled instead
/// of stepping the collector's own frames. The shim never owns a frame: both
/// paths leave through `ret` or `jmp` with the stack as the caller made it.
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_loop_safepoint() {
    core::arch::naked_asm!(
        "mov rax, qword ptr [rip + {armed}@GOTPCREL]",
        "cmp dword ptr [rax], 0",
        "jne 2f",
        "ret",
        "2:",
        "mov rdi, qword ptr [rsp]",
        "lea rsi, [rsp + 8]",
        "mov rdx, rbp",
        "jmp {body}",
        armed = sym super::PERRY_GC_POLL_ARMED,
        body = sym js_gc_loop_safepoint_armed,
    );
}

/// The moving minor of an armed poll, walking from the poll's caller when the
/// shim passed one (`pc != 0`). Offered only here, where a collection can
/// start: most armed polls return before it.
#[inline(always)]
fn gc_safepoint_moving_minor_from(pc: usize, sp: usize, fp: usize) -> bool {
    let origin = super::WalkOrigin { pc, sp, fp };
    let _origin = (pc != 0).then(|| super::EntryWalkOrigin::enter(&origin));
    gc_safepoint_moving_minor()
}

/// Out of line so the hot entry point above stays a load, a compare and a
/// return — no frame, no spills. `(pc, sp, fp)` is the poll's caller frame
/// on x86-64 Linux, where the shim tail-jumps here with it in the argument
/// registers, and `(0, 0, 0)` elsewhere.
#[inline(never)]
extern "C" fn js_gc_loop_safepoint_armed(pc: usize, sp: usize, fp: usize) {
    // A scan target's compiled code holds no poll: what is owed to the precise
    // safepoint is served by the runtime (`serve_owed_at_allocation_point`,
    // `external_birth_point`, `runtime_loop_safepoint`, the microtask
    // boundary), never from here.
    debug_assert!(
        !crate::pheap::scan::any_point(),
        "js_gc_loop_safepoint reached on a scan target: its compiled code emits no poll"
    );
    loop_safepoint_armed(pc, sp, fp);
}

#[inline(always)]
fn loop_safepoint_armed(pc: usize, sp: usize, fp: usize) {
    // Releases the startup seed unless a resolved seed wants the poll kept
    // reachable. Must run before the opt-in check below: a build with the polls
    // killed still has to get the word back to zero, or every back-edge keeps
    // paying for the call.
    super::resolve_poll_seed();
    #[cfg(feature = "external-gc")]
    if super::host_active() {
        super::external::host_precise_safepoint();
        return;
    }
    if !gc_moving_loop_polls_enabled() {
        return;
    }
    // #7604: the only reliable answer to "did the compile-time half take
    // effect". Exhaustive exactly under a resolved seed, which is where
    // `schedule_verdict` reads it — see `resolve_poll_seed` and
    // `loop_polls_reached`.
    super::note_loop_poll_reached();
    // The schedule work all sits inside the `!pending` branch on purpose: a
    // default (mode-off) build reaches exactly the same one cached-bool read
    // and return it did before, and the deferral-drain path below is untouched.
    if !GC_SAFEPOINT_PENDING.with(Cell::get) {
        // The seeded schedule (#7154 tooling) considers polls the deferral flag
        // would skip, so it needs this gate bypassed — and needs it here rather
        // than at the decision point: a schedule cannot select a safepoint this
        // gate already returned from. The decision itself, and the ordinal tick
        // it is a function of, happen inside `gc_safepoint_moving_minor`, past
        // the entry guards. A resolved seed cannot conjure a poll codegen never
        // emitted, so the `gc_moving_loop_polls_enabled()` gate above still
        // applies — see `gc/schedule.rs`.
        if !super::schedule::gc_schedule_enabled() {
            return;
        }
        // ★ #7728, ported: "polls", not "EVERY poll". A poll only becomes a
        // candidate the seed can select once `PERRY_GC_SCHEDULE_ALLOC_KB` of
        // new nursery material has accumulated; unpaced, the rate-1 endpoint
        // cost ~511 µs per loop iteration and turned a 19 s program into a
        // 24-minute one. The stride is a bound on candidates, not a heuristic.
        if !super::schedule::schedule_poll_collection_due(
            crate::arena::copying_from_space_in_use_bytes(),
        ) {
            super::schedule::note_schedule_poll_paced();
            return;
        }
        // Rearm ONLY when the safepoint was handled. A blocked safepoint
        // consumes no schedule slot (see `schedule_tick`'s placement past the
        // entry guards), so charging it a full stride would silently drop the
        // realised density below the requested rate — and a loop that polls
        // while a guard is held would lose candidate after candidate with
        // nothing in the exit summary to say so.
        //
        // Rearm from the level measured AFTER the safepoint, so the next
        // candidate costs a full stride of new allocation on top of whatever
        // survived — see `gc/schedule.rs` for why this is a high-water mark and
        // not a delta.
        if gc_safepoint_moving_minor_from(pc, sp, fp) {
            super::schedule::note_schedule_poll_collection(
                crate::arena::copying_from_space_in_use_bytes(),
            );
        }
        return;
    }
    gc_safepoint_moving_minor_from(pc, sp, fp);
}
