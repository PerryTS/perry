use super::heap_budget::*;
use super::trigger_watermark::TriggerWatermark;
use super::*;

mod budgeted;
#[cfg(test)]
use budgeted::GC_BUDGETED_CYCLE_ACTIVE;
#[cfg(test)]
pub(crate) use budgeted::gc_runtime_safepoint;
#[cfg(test)]
pub(in crate::gc) use budgeted::test_start_budgeted_minor_fallback_state_with_trace;
pub(in crate::gc) use budgeted::{
    BudgetedGcTrigger, gc_budgeted_full_cycle_active, gc_budgeted_full_holds_young_out,
    gc_drain_active_budgeted_cycle, gc_idle_reclaim_step, gc_idle_reclaim_sync_full,
    gc_idle_reclaim_sync_may_start, gc_idle_reclaim_try_start, gc_park_try_start_old_reclaim,
    pace_open_full_after_minor,
};
use budgeted::{
    GC_BUDGETED_STEP_ACTIVE, defer_nursery_cap_to_precise_safepoint,
    gc_mutator_assist_step_work_units_inner_with_progress,
};
pub use budgeted::{
    JS_GC_STEP_STATUS_ACTIVE, JS_GC_STEP_STATUS_COMPLETED, JS_GC_STEP_STATUS_IDLE,
    JS_GC_STEP_STATUS_SKIPPED, JsGcStepResult, js_gc_safepoint, js_gc_step_status, js_gc_step_us,
    js_gc_step_work_units,
};
#[cfg(test)]
pub(in crate::gc) use budgeted::{budgeted_test, test_open_escalated_full};
pub(crate) use budgeted::{
    gc_boundary_safepoint_poll, gc_budgeted_cycle_active, gc_runtime_safepoint_poll,
    open_full_assist_quantum,
};

mod due_trigger;
#[cfg(test)]
pub(in crate::gc) use due_trigger::gc_budgeted_due_trigger_eval;
pub(crate) use due_trigger::note_young_leaf_born_old;
#[cfg(test)]
pub(crate) use due_trigger::trigger_path_hot_slot_indices;
pub(in crate::gc) use due_trigger::{
    DueTriggerMemo, gc_budgeted_due_trigger, gc_old_reclaim_debt_bytes,
};
use due_trigger::{gc_budgeted_due_trigger_probe, gc_budgeted_young_due_probe};

mod external_side;
#[cfg(test)]
use external_side::GC_EXTERNAL_SIDE_LIVE_BYTES;
#[cfg(test)]
pub(in crate::gc) use external_side::external_side_parse_pressure_due_with;
#[cfg(test)]
pub(in crate::gc) use external_side::test_set_external_side_live_bytes;
pub(in crate::gc) use external_side::{
    GC_EXTERNAL_SIDE_DRAINED_SINCE_FULL, GC_LAST_COLLECTION_EXTERNAL_SIDE_BYTES,
    external_side_live_bytes, external_side_old_reclaim_pressure_bytes,
    external_side_parse_band_bytes, external_side_parse_pressure_due,
};
pub(crate) use external_side::{gc_note_external_side_alloc, gc_note_external_side_free};

mod knobs;
#[cfg(test)]
pub(crate) use knobs::moving_loop_polls_enabled_from_env;
#[cfg(test)]
pub(in crate::gc) use knobs::{
    LegacyGcPacingGuard, TestGcTraceCaptureGuard, force_alloc_point_minor_pacing,
    force_legacy_gc_pacing, force_moving_gc_pacing,
};
pub(crate) use knobs::{
    gc_incremental_enabled, gc_moving_loop_polls_enabled, gc_moving_safepoint_enabled,
};
pub(in crate::gc) use knobs::{gc_trace_enabled, gc_trace_known_off};

mod major_pacing;
use major_pacing::{
    MAJOR_PACING_PRODUCTIVE_YIELD_PCT, pacing_old_in_use_bytes, update_major_pacing_backoff,
};
pub(in crate::gc) use major_pacing::{
    arena_growth_full_escalation_due, note_collection_finished_arena_occupancy,
    old_gen_growth_since_last_full_bytes, pacing_arena_in_use_bytes,
};
#[cfg(test)]
pub(in crate::gc) use major_pacing::{
    arena_growth_full_escalation_due_inner, major_pacing_backoff_shift, major_pacing_config,
    major_pacing_escalation_threshold_for,
};
#[cfg(any(perry_diagnostics, test))]
pub(in crate::gc) use major_pacing::{major_pacing_snapshot, pacing_escalation_reading_bytes};
#[cfg(test)]
pub(in crate::gc) use major_pacing::{
    test_major_pacing_pre_in_use_bytes, test_note_full_cycle_reclaimed,
    test_reset_major_pacing_backoff, test_set_collection_post_in_use_bytes,
    test_set_major_pacing_baseline, test_set_pacing_arena_in_use,
};

mod malloc_trigger;
pub use malloc_trigger::gc_bump_malloc_trigger;
pub(in crate::gc) use malloc_trigger::{
    GC_MALLOC_COUNT_STEP, GC_MALLOC_COUNT_STEP_MAX, GC_MALLOC_COUNT_STEP_MIN,
};
pub(crate) use malloc_trigger::{
    JsonOutputSweep, gc_bump_json_malloc_trigger_deferred,
    gc_schedule_malloc_sweep_after_json_output, gc_service_json_output_sweep,
};

mod manual_collect;
#[cfg(test)]
pub(in crate::gc) use manual_collect::GC_UNSAFE_WARNED;
use manual_collect::manual_gc_collect_now;
#[cfg(test)]
pub(in crate::gc) use manual_collect::unsafe_zone_test_override;
pub use manual_collect::{
    GC_UNSAFE_ZONES, js_gc_collect, js_gc_enter_unsafe_zone, js_gc_exit_unsafe_zone,
    js_gc_module_collect, js_gc_module_idle_hint, js_gc_module_minor,
};
pub(in crate::gc) use manual_collect::{
    gc_blocked_by_unsafe_zone, manual_gc_blocked_by_unsafe_zone,
};

mod nursery_cap;
#[cfg(test)]
use nursery_cap::GC_NURSERY_CAP_TEST_SUPPRESSED;
#[cfg(test)]
pub(in crate::gc) use nursery_cap::ScavengeNurseryCapTestGuard;
#[cfg(test)]
pub(in crate::gc) use nursery_cap::dueness_limit;
pub(in crate::gc) use nursery_cap::scavenge_nursery_cap_dueness_bytes;
pub(crate) use nursery_cap::young_generation_holds_a_nursery;
use nursery_cap::young_scavenge_cap_probe;
pub(in crate::gc) use nursery_cap::{
    committed_trigger_base, effective_next_arena_trigger, gc_scavenge_nursery_cap_bytes,
    next_arena_trigger_base, set_arena_trigger, young_scavenge_cap_due,
};

mod old_reclaim;
pub(in crate::gc) mod park_marker;
#[cfg(test)]
pub(crate) use old_reclaim::cmark_old_bytes;
pub use old_reclaim::js_gc_old_reclaim_valve_test_override;
pub(in crate::gc) use old_reclaim::{
    GC_OLD_GEN_RECLAIM_GROWTH_BYTES, GC_OLD_GEN_RECLAIM_THRESHOLD_BYTES,
    finish_full_old_reclaim_baseline, gc_old_reclaim_growth_band_bytes,
    maybe_schedule_old_reclaim_after_copied_minor, old_gen_reclaimable_pressure_bytes,
    old_reclaim_pressure_due, promotions_make_start_due, survivors_make_full_due,
};
use old_reclaim::{OldReclaimReentryGuard, old_reclaim_at_allocation_point};
pub(crate) use old_reclaim::{cmark_band, cmark_external_bytes, survivors_alone_make_full_due};
pub(in crate::gc) use old_reclaim::{note_cycle_swept, note_swept_external};
#[cfg(test)]
pub(in crate::gc) use old_reclaim::{
    old_reclaim_defer_within_slack, old_reclaim_open_bytes, old_reclaim_pressure_due_inner,
};
#[cfg(test)]
pub(in crate::gc) use old_reclaim::{
    test_clear_old_reclaim_pre_in_use_bytes, test_old_reclaim_backoff_shift,
    test_old_reclaim_pre_in_use_bytes, test_price_finished_old_reclaim_full,
    test_price_old_reclaim_full, test_set_old_reclaim_backoff_shift,
    test_set_old_reclaim_last_post_in_use,
};

mod parse_pressure;
#[cfg(test)]
pub(in crate::gc) use parse_pressure::force_tiny_parse_pressure_due_for_test;
#[cfg(test)]
pub(in crate::gc) use parse_pressure::{
    GC_SUPPRESSED_TINY_PARSE_BYTES, tiny_parse_boundary_poll_next, tiny_parse_pressure_due_with,
    tiny_parse_pressure_headroom_bytes,
};
pub(in crate::gc) use parse_pressure::{
    GC_SUPPRESSED_TINY_PARSE_FULL_GC_IN_USE_TRIGGER_BYTES,
    GC_SUPPRESSED_TINY_PARSE_IN_USE_TRIGGER_BYTES, GC_TINY_PARSE_BOUNDARY_POLL_INTERVAL,
    gc_bump_arena_trigger_target, gc_schedule_json_construction_grace, gc_suppressed_parse_is_tiny,
    tiny_parse_generational_collection_due, tiny_parse_pressure_due,
};
use parse_pressure::{diag_tiny_parse_forced_collection, tiny_parse_in_use_trigger_for_mode};
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
pub(crate) use parse_pressure::{gc_collect_before_parse_of, gc_due_before_parse};
pub use parse_pressure::{
    gc_collect_pending_suppressed_parse, gc_schedule_parse_boundary_collection_if_pressure,
    gc_schedule_tiny_parse_boundary_collection_if_pressure,
};

mod rebaseline;
#[cfg(test)]
pub(in crate::gc) use rebaseline::ArenaRebaselineAllTestGuard;
pub(in crate::gc) use rebaseline::gc_bump_malloc_trigger_with_snapshot;
use rebaseline::{gc_finish_arena_trigger_collection, gc_finish_malloc_trigger_collection};

mod safepoint;
pub use safepoint::js_gc_loop_safepoint;
pub use safepoint::js_gc_native_entry;
#[cfg(any(test, all(feature = "wasm-image-selftest", target_family = "wasm")))]
pub(crate) use safepoint::test_owe_full_to_safepoint;
pub(in crate::gc) use safepoint::{
    GC_MOVING_DEFER_SLACK_BYTES, contract_scan_heal_guard, moving_defer_within_slack,
};
#[cfg(test)]
pub(in crate::gc) use safepoint::{SafepointOnlyContract, safepoint_only_contract_from_value};
pub(crate) use safepoint::{
    arm_precise_safepoint, compiled_allocation_point, evaluate_at_external_birth,
    external_birth_point, foreign_release_point_is_free, gc_safepoint_moving_minor,
    gc_safepoint_moving_minor_nothing_due, old_birth_point, runtime_loop_safepoint,
    set_safepoint_pending, value_call_point,
};
#[cfg(test)]
pub(crate) use safepoint::{
    test_allocation_slow_path, test_compiled_allocation_slow_path, test_sabotage_release_kind,
    test_sabotage_scan_service, test_safepoint_owed,
};

#[cfg(feature = "external-gc")]
pub(in crate::gc) use safepoint::host_precise_safepoint_allowed;

mod hook_window;
pub(crate) use hook_window::HookWindow;
#[cfg(feature = "external-gc")]
pub(in crate::gc) use hook_window::run_request_owed_to_safepoint;

mod suppress;
#[cfg(test)]
pub(crate) use suppress::window_exit_probe;
pub(crate) use suppress::{GcSuppressScope, gc_is_suppressed};
pub use suppress::{gc_suppress, gc_unsuppress};

pub(super) const GC_FLAG_IN_ALLOC: u8 = 0b01;
/// Bit 1 of GC_FLAGS — suppression flag (JSON.parse).
pub(super) const GC_FLAG_SUPPRESSED: u8 = 0b10;
/// Bit 2 of GC_FLAGS: an allocation-point trigger check reached
/// [`gc_check_trigger_evaluate`] while [`GC_FLAG_SUPPRESSED`] was set and was
/// turned away. The check is owed, not answered: the outermost
/// [`GcSuppressScope`] runs it when it drops. A `gc_suppress` window
/// ([`gc_unsuppress`]) clears it instead, because that window's owner prices
/// its whole growth itself at the window's end (JSON.parse's
/// `finish_parse_gc_accounting`, `gc_bump_malloc_trigger`).
pub(super) const GC_FLAG_TRIGGER_OWED: u8 = 0b100;

crate::perry_thread_local! {
    pub(super) static GC_FLAGS: Cell<u8> = const { Cell::new(0) };
}

/// Threshold: run GC when total arena bytes exceed this.
///
/// Current app-pattern tuning: 128 MB. The earlier 64 MB setting reduced
/// peak RSS on JSON round-trip style workloads, but it also forced a
/// collection in `buffer_transcode` while the benchmark still held a large
/// live set of rows/strings/buffers. That collection could not reclaim enough
/// and pushed the benchmark past the 30s smoke timeout. Returning the initial
/// trigger to 128 MB keeps allocation-heavy transcode and ECS-style bursts out
/// of mid-run GC while JSON parse/stringify remain below the 1.5x Bun gap in
/// the app-pattern matrix. The absolute ceiling below still bounds later
/// adaptive trigger growth at 128 MB after collections have started.
pub(super) const GC_THRESHOLD_INITIAL_BYTES: usize = 128 * 1024 * 1024; // 128 MB
/// Sanity bound on the adaptive step itself. Step growth past 1 GB is
/// only theoretically possible on multi-day services where GC fires
/// rarely; we keep the cap loose here since the *real* peak-RSS
/// guardrail is `GC_TRIGGER_ABSOLUTE_CEILING` below.
pub(super) const GC_THRESHOLD_MAX_BYTES: usize = 1024 * 1024 * 1024; // 1 GB

/// Hard ceiling on the next-GC trigger (arena_total bytes), independent
/// of how productive recent sweeps have been. Without this, the
/// >90%-freed branch doubles the step on every productive collection,
/// > and `next_trigger = new_total + step` lets peak nursery occupancy
/// > grow unboundedly even when most of what we collected was garbage.
/// > On `bench_json_roundtrip` direct (50 iters × ~5 MB / iter, GC fires
/// > 3 times), the step doubled from 64 MB → 67 MB → 134 MB and the
/// > trigger followed it, so peak nursery hit 115 MB at GC #3 — the
/// > dealloc pass from C4b-δ then returned 91 MB to the OS, but the
/// > peak-RSS damage was already done. Capping the trigger at the
/// > initial threshold prevents that runaway: after GC, trigger ≤ 128 MB
/// > regardless of how much step adapted, so peak nursery stays bounded
/// > to roughly initial + one iter's allocation buffer + headroom for
/// > non-arena overhead.
///
/// Floor: even if `arena_total` is already near or past the ceiling
/// (large old-gen + longlived combined live set), keep at least the
/// 16 MB step floor as headroom — `next_trigger = max(new_total + 16 MB,
/// min(new_total + step, ceiling))`. This avoids GC thrash when the
/// non-nursery component of arena_total alone exceeds the ceiling.
///
/// The ceiling is 128 MB, not 64 MB: with a 64 MB cap, ECS perf-comprehensive's
/// allocation-heavy benches (10k two-comp + sync, 5k × 3 cmds) hit the cap mid-round,
/// the >25%-freed branch halves the step to 16 MB, and the next trigger lands ~16 MB
/// above the post-GC working set. At 128 MB productive sweeps accumulate full `step`
/// headroom before the next trigger. `bench_json_roundtrip`-class workloads stay
/// bounded: they finish under 128 MB peak and fire ≤2 GCs total.
pub(super) const GC_TRIGGER_ABSOLUTE_CEILING: usize = 128 * 1024 * 1024;

// Device-derived heap budget: see gc/heap_budget.rs (split out for the
// 2000-line file lint).

crate::perry_thread_local! {
    /// Lower bound for the next GC trigger. Bumped after each
    /// `gc_collect_inner` based on collection effectiveness (see the
    /// adaptive logic in `gc_check_trigger`).
    ///
    /// The initial value is `GC_THRESHOLD_INITIAL_BYTES` (128MB —
    /// chosen so that the 96MB working set of a 1M-iter object_create
    /// or binary_trees benchmark fits under the threshold and pays
    /// zero GC cost). After every collection, if the sweep freed >75%
    /// of arena bytes, the per-program "step" is doubled (capped at
    /// 1GB) so subsequent allocation bursts don't pay GC overhead just
    /// because they re-cross the same line. For hot `new ClassName()`
    /// loops where every object dies between GC cycles, this means
    /// the FIRST burst pays for at most one collection and the rest
    /// run GC-free.
    ///
    /// If a sweep frees <25%, the step is halved (down to a 16MB
    /// floor) so live-set-bound programs don't grow their working
    /// set unboundedly between collections.
    pub(super) static GC_NEXT_TRIGGER_BYTES: TriggerInput<usize> =
        const { TriggerInput::new(GC_THRESHOLD_INITIAL_BYTES) };

    /// Whether GC_NEXT_TRIGGER_BYTES has been explicitly set on this thread
    /// (re-arm after a collection, parse bump, tiny-parse lowering). While
    /// false the cell still holds the desktop-default const initializer and
    /// `effective_next_arena_trigger` substitutes the device-derived ceiling
    /// instead — an ARMED trigger above the ceiling is legitimate (big live
    /// set headroom floor, medium-parse bumps) and must not be clamped.
    pub(super) static GC_TRIGGER_ARMED: TriggerInput<bool> =
        const { TriggerInput::new(false) };

    /// Per-program adaptive GC step. Doubles (up to MAX) when sweeps
    /// are mostly-garbage; halves (down to 16MB) when sweeps reclaim
    /// little. Used to compute the next trigger after each GC as
    /// `post_total + step`.
    pub(super) static GC_STEP_BYTES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(GC_THRESHOLD_INITIAL_BYTES) };

    /// Lower bound for the next malloc-count-based GC trigger. After each
    /// collection, this is reset to `survivor_count + GC_MALLOC_COUNT_STEP`
    /// so that programs with large legitimate live sets (>10k tracked
    /// malloc objects) don't GC-thrash on every subsequent allocation.
    /// See `gc_check_trigger` for the update rule.
    pub(super) static GC_NEXT_MALLOC_TRIGGER: TriggerInput<usize> =
        const { TriggerInput::new(100_000) };

    /// Issue #745: track whether a medium-or-larger parse already
    /// raised `GC_NEXT_TRIGGER_BYTES` this GC cycle. Cleared in
    /// `gc_collect_inner` whenever a real collection runs.
    pub(super) static GC_TRIGGER_BUMPED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };

    /// Issue #745: snapshot of `arena_total_bytes()` at the most
    /// recent `gc_suppress` call. Used by `gc_bump_malloc_trigger`
    /// to compute the suppressed window's arena growth.
    pub(super) static GC_PRE_SUPPRESS_BYTES: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };

    /// Non-generational full GC cannot compact a block that still contains
    /// the just-returned parse result. When tiny parse churn crosses the
    /// in-use pressure guard, collect at the next parse boundary instead of
    /// immediately after the current parse, so the previous result has had a
    /// chance to fall out of the shadow roots.
    pub(super) static GC_SUPPRESSED_TINY_PARSE_COLLECTION_PENDING: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };

    /// Tiny final-object births are bounded, so polling the whole arena after
    /// every one spends more time measuring pressure than allocating. Keep a
    /// strict call-count bound on that polling delay instead.
    #[cfg(not(test))]
    static GC_TINY_PARSE_BOUNDARY_POLL_REMAINING: std::cell::Cell<u8> =
        const { std::cell::Cell::new(GC_TINY_PARSE_BOUNDARY_POLL_INTERVAL - 1) };
}

#[derive(Clone, Copy)]
pub(super) enum GcCollectionKind {
    Minor,
    Full,
}

impl GcCollectionKind {
    #[cfg(any(perry_diagnostics, test))]
    #[inline]
    pub(super) fn as_str(self) -> &'static str {
        match self {
            GcCollectionKind::Minor => "minor",
            GcCollectionKind::Full => "full",
        }
    }

    #[inline]
    pub(super) const fn ffi_code(self) -> u32 {
        match self {
            GcCollectionKind::Minor => 1,
            GcCollectionKind::Full => 2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum GcTriggerKind {
    ArenaBytes,
    MallocCount,
    OldGenBytes,
    Emergency,
    Manual,
    Direct,
    /// The idle-time reclaim (`gc/idle_reclaim.rs`): a full started at the
    /// event loop's park site because the mutator went quiet, not because any
    /// allocation threshold was crossed.
    IdleReclaim,
}

impl GcTriggerKind {
    #[cfg(any(perry_diagnostics, test))]
    #[inline]
    pub(super) fn as_str(self) -> &'static str {
        match self {
            GcTriggerKind::ArenaBytes => "arena_bytes",
            GcTriggerKind::MallocCount => "malloc_count",
            GcTriggerKind::OldGenBytes => "old_gen_bytes",
            GcTriggerKind::Emergency => "emergency",
            GcTriggerKind::Manual => "manual",
            GcTriggerKind::Direct => "direct",
            GcTriggerKind::IdleReclaim => "idle_reclaim",
        }
    }

    #[inline]
    pub(super) const fn ffi_code(self) -> u32 {
        match self {
            GcTriggerKind::ArenaBytes => 1,
            GcTriggerKind::MallocCount => 2,
            GcTriggerKind::OldGenBytes => 3,
            GcTriggerKind::Manual => 5,
            GcTriggerKind::Direct => 6,
            GcTriggerKind::Emergency => 7,
            GcTriggerKind::IdleReclaim => 8,
        }
    }

    #[inline]
    pub(super) const fn progress_kind(self, collection_kind: GcCollectionKind) -> GcProgressKind {
        match (self, collection_kind) {
            (GcTriggerKind::Emergency, GcCollectionKind::Full) => GcProgressKind::EmergencyFull,
            (GcTriggerKind::Manual, GcCollectionKind::Full) => GcProgressKind::ExplicitFull,
            (GcTriggerKind::Manual, GcCollectionKind::Minor) => GcProgressKind::ExplicitSynchronous,
            (
                GcTriggerKind::ArenaBytes
                | GcTriggerKind::MallocCount
                | GcTriggerKind::OldGenBytes
                | GcTriggerKind::Emergency
                | GcTriggerKind::Direct
                | GcTriggerKind::IdleReclaim,
                _,
            ) => GcProgressKind::LegacySynchronous,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum DeferredGcRequest {
    None,
    CheckTrigger,
    DirectMinor,
    Collect(GcTriggerKind),
}

impl DeferredGcRequest {
    #[inline]
    pub(super) fn merge(self, next: DeferredGcRequest) -> DeferredGcRequest {
        use DeferredGcRequest::*;
        match (self, next) {
            (None, request) => request,
            (request, None) => request,
            (Collect(GcTriggerKind::Manual), _) | (_, Collect(GcTriggerKind::Manual)) => {
                Collect(GcTriggerKind::Manual)
            }
            (Collect(kind), _) => Collect(kind),
            (_, Collect(kind)) => Collect(kind),
            (DirectMinor, _) | (_, DirectMinor) => DirectMinor,
            (CheckTrigger, CheckTrigger) => CheckTrigger,
        }
    }
}

#[derive(Clone, Copy)]
// diagnostics: built and read only under perry_diagnostics (the GC cycle-JSON trace)
#[cfg_attr(not(perry_diagnostics), allow(dead_code))]
pub(super) struct GcStepSnapshot {
    pub(super) arena_step_bytes: usize,
    pub(super) next_arena_trigger_bytes: usize,
    pub(super) malloc_step: usize,
    pub(super) next_malloc_trigger: usize,
    pub(super) trigger_bumped: bool,
}

impl GcStepSnapshot {
    #[inline]
    pub(super) fn current() -> Self {
        Self {
            arena_step_bytes: GC_STEP_BYTES.with(|c| c.get()),
            next_arena_trigger_bytes: GC_NEXT_TRIGGER_BYTES.with(|c| c.get()),
            malloc_step: GC_MALLOC_COUNT_STEP.with(|c| c.get()),
            next_malloc_trigger: GC_NEXT_MALLOC_TRIGGER.with(|c| c.get()),
            trigger_bumped: GC_TRIGGER_BUMPED.with(|c| c.get()),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct GcTriggerSnapshot {
    pub(super) kind: GcTriggerKind,
    pub(super) steps_before: Option<GcStepSnapshot>,
}

impl GcTriggerSnapshot {
    #[inline]
    pub(super) fn capture(kind: GcTriggerKind) -> Self {
        Self {
            kind,
            steps_before: gc_trace_enabled().then(GcStepSnapshot::current),
        }
    }
}

crate::perry_thread_local! {
    pub(super) static GC_DEFERRED_REQUEST: Cell<DeferredGcRequest> =
        const { Cell::new(DeferredGcRequest::None) };
    pub(super) static GC_OLD_RECLAIM_PENDING: TriggerInput<bool> = const { TriggerInput::new(false) };
    /// #10169: a document-sized JSON leaf was born old under young pressure
    /// since the last trigger decision (`note_young_leaf_born_old`).
    pub(super) static GC_YOUNG_LEAF_BORN_OLD: TriggerInput<bool> = const { TriggerInput::new(false) };
    pub(super) static GC_LAST_OLD_RECLAIM_IN_USE_BYTES: TriggerInput<usize> = const { TriggerInput::new(0) };
    /// The priced reading a marking cycle left, until its sweep is over: what
    /// the sweep gives back of it is not known before (`note_cycle_swept`).
    pub(super) static GC_UNSWEPT_POST_BYTES: Cell<Option<usize>> = const { Cell::new(None) };
    /// Reclaimable old bytes measured right after the last FULL
    /// mark-sweep — the baseline for major-GC pacing
    /// (`arena_growth_full_escalation_due`).
    pub(super) static GC_LAST_FULL_OLD_IN_USE_BYTES: Cell<usize> = const { Cell::new(0) };
    /// Reclaimable old bytes measured when the last FULL mark-sweep STARTED.
    /// Paired with `GC_LAST_FULL_OLD_IN_USE_BYTES` to price what that full
    /// actually reclaimed — see `GC_MAJOR_PACING_BACKOFF_SHIFT`.
    pub(super) static GC_FULL_CYCLE_PRE_OLD_IN_USE_BYTES: Cell<usize> = const { Cell::new(0) };
    /// Reclaimable old bytes at the end of the most recent collection.
    /// Retained nursery cohorts still belong to minors; neither their live
    /// census nor their block-rounded capacity can escalate an old trace.
    pub(super) static GC_LAST_COLLECTION_POST_OLD_IN_USE_BYTES: Cell<usize> =
        const { Cell::new(0) };
    /// #9831: `arena_in_use_bytes()` as the most recent collection of ANY kind
    /// ended — the base the tiny-parse pressure guard measures growth from.
    /// The bump-offset reading rather than the live census above, because the
    /// guard compares against `arena_in_use_bytes()` at every parse boundary,
    /// and mixing the two would count every swept hole as growth.
    pub(super) static GC_TINY_PARSE_PRESSURE_BASE_BYTES: Cell<usize> = const { Cell::new(0) };
    #[cfg(test)]
    static GC_TINY_PARSE_PRESSURE_TEST_FORCE: Cell<bool> = const { Cell::new(false) };
    /// Yield-adaptive backoff for major-GC pacing (#7726).
    ///
    /// `arena_growth_full_escalation_due` escalates a minor to a full once the
    /// arena's live bytes pass K× the last full's live set. On a workload whose
    /// live set genuinely GROWS — every record retained, nothing to reclaim —
    /// that gate fires on the growth itself and buys nothing: measured on
    /// `gc-handoff/bench/retain.ts`, the two escalated fulls cost 644 ms of a
    /// 1.31 s run and moved arena in-use by 4 MB total, the second one by zero.
    ///
    /// So price each full by what it reclaimed and shift K left when the answer
    /// is "almost nothing". A churn workload's fulls reclaim most of the heap,
    /// keep the shift at 0, and pace exactly as before. The shift is capped and
    /// resets on the first productive full, and it does not touch the
    /// `OldReclaim` escalation — old-gen garbage still forces a full through
    /// `old_reclaim_pressure_due` regardless of this backoff.
    pub(super) static GC_MAJOR_PACING_BACKOFF_SHIFT: Cell<u32> = const { Cell::new(0) };
    /// #10928: pre-full LIVE reading for the old-reclaim full that is about to
    /// run, recorded by `old_reclaim_pressure_due` itself so a future call site
    /// cannot forget to. Zero means "no start reading was taken", exactly as
    /// `GC_FULL_CYCLE_PRE_OLD_IN_USE_BYTES` uses it.
    pub(super) static GC_OLD_RECLAIM_PRE_IN_USE_BYTES: Cell<usize> = const { Cell::new(0) };
    /// #10928: how far left to shift the old-reclaim growth band because the
    /// preceding old-reclaim fulls were unproductive. Reset to 0 by the first
    /// productive one. Capped at `OLD_RECLAIM_BACKOFF_SHIFT_MAX`.
    pub(super) static GC_OLD_RECLAIM_BACKOFF_SHIFT: TriggerInput<u32> = const { TriggerInput::new(0) };
    /// #10960: live bytes the PREVIOUS priced full left behind, so
    /// `update_old_reclaim_backoff` can tell a futile full (it re-traced the
    /// same live set) from one that found the live set GROWING. Zero before
    /// the first full, which reads as "everything this full found is new".
    pub(super) static GC_OLD_RECLAIM_LAST_POST_IN_USE_BYTES: Cell<usize> = const { Cell::new(0) };
    /// Re-entrancy guard for the #5476 direct old-gen reclaim driven from
    /// `gc_check_trigger`: the full collection must not recursively trigger
    /// another reclaim if a hook it runs allocates.
    pub(super) static GC_OLD_RECLAIM_IN_PROGRESS: Cell<bool> = const { Cell::new(false) };
    /// Phase 2/3 of the moving-GC project: set when an alloc-point nursery
    /// trigger fires while moving mode is on, deferring the collection to the
    /// next precise-root safepoint (event-loop boundary or a codegen loop
    /// back-edge poll) so the copying minor can MOVE survivors instead of the
    /// conservative non-moving minor running mid-expression.
    ///
    /// **Write it only through [`super::set_safepoint_pending`].** The poll's
    /// fast path cannot afford to read a thread-local (on Darwin that is a call
    /// to `_tlv_get_addr`), so this `Cell` has a process-global shadow —
    /// `gc::poll_arm::PERRY_GC_POLL_ARMED` — that codegen loads inline to decide
    /// whether the poll is worth calling. A `set` that bypasses the helper
    /// leaves the shadow reading zero, and a deferred collection whose drain
    /// point has been optimised away is stranded until the next event-loop
    /// boundary.
    pub(super) static GC_SAFEPOINT_PENDING: Cell<bool> = const { Cell::new(false) };
    /// `arena_total_bytes()` sampled at the moment `GC_SAFEPOINT_PENDING` was
    /// last set — the baseline the deferral slack is measured from (#7024).
    /// Meaningless while `GC_SAFEPOINT_PENDING` is false.
    pub(super) static GC_SAFEPOINT_DEFER_ARENA_BASE: Cell<usize> = const { Cell::new(0) };
    /// #11873: the old-reclaim pressure (`old_reclaim_in_use_bytes`) at the
    /// allocation point that deferred an owed old-generation reclaim to the next
    /// precise safepoint, or `None` when no such deferral is outstanding. The
    /// slack the allocation point grants before it collects itself is measured
    /// from here. Cleared by every completed full (`finish_full_old_reclaim_baseline`).
    pub(super) static GC_OLD_RECLAIM_DEFER_BASE: Cell<Option<usize>> = const { Cell::new(None) };
    /// Set by [`js_gc_old_reclaim_valve_test_override`]: the next allocation
    /// point that finds an old reclaim owed takes the valve. Consumed there.
    static GC_OLD_RECLAIM_VALVE_TEST_OVERRIDE: Cell<bool> = const { Cell::new(false) };
    /// True while a DECLARED safepoint drain is running: a loop back-edge
    /// poll, the outermost microtask-pump moving minor, or an explicit
    /// `gc()`. Consumed by the `PERRY_GC_SAFEPOINT_ONLY` contract assert in
    /// the root-scan subphase.
    pub(super) static GC_AT_DECLARED_SAFEPOINT: Cell<bool> = const { Cell::new(false) };
}

#[inline]
pub(super) fn defer_gc_request(request: DeferredGcRequest) -> bool {
    let locked = GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() != 0);
    if locked {
        GC_DEFERRED_REQUEST.with(|pending| {
            pending.set(pending.get().merge(request));
        });
    }
    locked
}

/// Whether a root lock is held on this thread, i.e. a collection started now
/// would have to be deferred. The idle compaction asks before it runs one: it
/// is synchronous and moving, so there is no deferral path for it to take.
pub(super) fn gc_root_lock_held() -> bool {
    GC_ROOT_LOCK_DEPTH.with(|depth| depth.get() != 0)
}

pub(super) fn take_deferred_gc_request() -> DeferredGcRequest {
    GC_DEFERRED_REQUEST.with(|pending| {
        let request = pending.get();
        pending.set(DeferredGcRequest::None);
        request
    })
}

pub(super) fn flush_deferred_gc_request() {
    if std::thread::panicking() {
        let _ = take_deferred_gc_request();
        return;
    }
    let request = take_deferred_gc_request();
    if crate::pheap::scan::compiled_points_only() && !matches!(request, DeferredGcRequest::None) {
        // The lock is closed by a runtime function (R-COMPILED-POINT).
        if matches!(request, DeferredGcRequest::Collect(_)) {
            GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        }
        arm_precise_safepoint();
        return;
    }
    run_gc_request(request);
}

fn run_gc_request(request: DeferredGcRequest) {
    match request {
        DeferredGcRequest::None => {}
        DeferredGcRequest::CheckTrigger => gc_check_trigger(),
        DeferredGcRequest::DirectMinor => {
            if gc_blocked_by_unsafe_zone() {
                return;
            }
            gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct))
                .emit_after_current();
        }
        DeferredGcRequest::Collect(GcTriggerKind::Manual) => {
            if manual_gc_blocked_by_unsafe_zone() {
                return;
            }
            manual_gc_collect_now();
        }
        DeferredGcRequest::Collect(kind) => {
            if gc_blocked_by_unsafe_zone() {
                return;
            }
            gc_collect_inner_with_trigger(GcTriggerSnapshot::capture(kind)).emit_after_current();
        }
    }
}

/// Check if automatic GC pressure should pay a bounded assist step.
///
/// Arena and malloc thresholds are heap goals. Crossing them starts or resumes
/// a budgeted cycle. Allocation-side assists start from a base allowance of
/// `GC_MUTATOR_ASSIST_WORK_UNITS`, scaled up by the current debt
/// ([`gc_mutator_assist_scaled_work_units`]), and only enter phases that
/// consume a work budget; unsliced phases stay active for host-driven budgeted steps.
///
/// #10698: this runs on every `gc_malloc`, and nearly every call finds
/// nothing due. When the last full evaluation found nothing due and none of
/// its inputs has changed since, two loads against the watermark it
/// published answer the question; see `gc/trigger_watermark.rs` for why that
/// answer is the ladder's own.
///
/// Out of line, as it always was in practice: the arena slow path calls it
/// from `arena_cell_alloc`, which is inlined into every arena allocation, and
/// the fast path buys nothing there. `gc_malloc` inlines
/// [`gc_check_trigger_inlined`] instead.
#[inline(never)]
pub fn gc_check_trigger() {
    gc_check_trigger_inlined();
}

/// Does the published "nothing is due" hold? Asked by
/// the refill entry of generated code before it opens a run without a
/// runtime birth.
#[inline]
pub(crate) fn birth_trigger_quiet() -> bool {
    super::trigger_watermark::nothing_due()
}

/// A budgeted minor holds IN_ALLOC for the whole cycle, including mutator
/// windows. Exclude only actual collector work from allocation debt.
#[inline(always)]
pub(super) fn allocation_pacing_collector_active() -> bool {
    GC_BUDGETED_STEP_ACTIVE.with(Cell::get) || super::allocation_pacing::collector_step_active()
}

/// [`gc_check_trigger`] with its fast path inlined into the caller, for
/// `gc_malloc` — the one caller that runs it once per allocation.
#[inline(always)]
pub(super) fn gc_check_trigger_inlined() {
    if super::trigger_watermark::nothing_due() {
        #[cfg(test)]
        super::trigger_watermark::verify_nothing_due();
        return;
    }
    gc_check_trigger_due();
}

/// The rest of [`gc_check_trigger_inlined`], out of line: a request of an allocation is one
/// call by this name wherever the check in front of it is inlined, and so the collection is
/// a collection for the table of runtime effects (`scripts/gc_call_effects/seeds.txt`).
#[cold]
#[inline(never)]
fn gc_check_trigger_due() {
    gc_check_trigger_evaluate_from(crate::pheap::scan::from_entry);
}

/// [`gc_check_trigger`] for an entry only compiled code calls: `origin` is what it saw
/// there (`pheap::scan::from_compiled`).
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
#[cold]
#[inline(never)]
pub(crate) fn gc_check_trigger_of(origin: &crate::pheap::scan::ScanOrigin) {
    if super::trigger_watermark::nothing_due() {
        if crate::pheap::verifying() {
            old_reclaim::verify_quiet();
        }
        return;
    }
    gc_check_trigger_evaluate_from(|f| crate::pheap::scan::from_compiled(origin, f));
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the in-cycle minor's fixture: an allocation made by the
    /// collector may step the open full, unless a budgeted step is running.
    pub(in crate::gc) static ASSIST_IN_COLLECTOR_SABOTAGED: Cell<bool> =
        const { Cell::new(false) };
}

#[inline(always)]
fn assist_in_collector_sabotaged() -> bool {
    #[cfg(test)]
    return ASSIST_IN_COLLECTOR_SABOTAGED.with(Cell::get)
        && !GC_BUDGETED_STEP_ACTIVE.with(Cell::get);
    #[cfg(not(test))]
    false
}

/// Whether an allocation point may collect now (the guards every allocation
/// collection point answers first).
fn allocation_point_may_collect() -> bool {
    #[cfg(feature = "external-gc")]
    if super::host_active() {
        return false;
    }
    // R-MINOR-IN-CYCLE: a collector allocates too (a promoted copy refills an
    // old block, a survivor copy a to-space block) and never collects from
    // there. `GC_FLAG_IN_ALLOC` cannot say so while a cycle is open: a budgeted
    // minor holds it across its mutator windows, where an assist is owed. A
    // copying minor beside an open full that assisted from its own refill ran
    // the full's slices over a half-evacuated heap; the slice that ended the
    // full dropped the young marks the minor had set, and the minor then freed
    // live young-large containers.
    if allocation_pacing_collector_active() && !assist_in_collector_sabotaged() {
        return false;
    }
    // Issue #62: single TLS access covers both `in_alloc` and `suppressed`.
    let flags = GC_FLAGS.with(|f| f.get());
    if flags & GC_FLAG_SUPPRESSED != 0 {
        // Owed, not answered: the outermost `GcSuppressScope` runs it on drop.
        GC_FLAGS.with(|f| f.set(flags | GC_FLAG_TRIGGER_OWED));
        return false;
    }
    if !gc_budgeted_cycle_active() && flags & GC_FLAG_IN_ALLOC != 0 {
        return false;
    }
    if gc_blocked_by_unsafe_zone() {
        return false;
    }
    !defer_gc_request(DeferredGcRequest::CheckTrigger)
}

/// The entry of every allocation-point request (arena
/// and page-heap slow paths, `gc_malloc`, JSON, the suppress scope's owed
/// trigger, the idle hint). The frames of the trigger evaluation and of the
/// collection lie below the scan origin.
#[inline(always)]
fn gc_check_trigger_evaluate_from(enter: impl FnOnce(fn() -> bool) -> bool) {
    let evaluated = enter(gc_check_trigger_evaluate);
    // Scan targets: this slow path is where the runtime serves what is owed to
    // the precise safepoint (no compiled poll will), after and outside the
    // evaluation's own collection.
    if GC_SAFEPOINT_PENDING.with(Cell::get) && crate::pheap::scan::any_point() {
        safepoint::serve_owed_at_allocation_point(evaluated);
    }
}

/// False: the guards of an allocation point declined, nothing was evaluated.
#[inline(never)]
fn gc_check_trigger_evaluate() -> bool {
    if !allocation_point_may_collect() {
        return false;
    }
    if crate::pheap::scan::compiled_points_only() {
        owe_to_compiled_code();
    } else {
        // A program that grows by large births alone may reach no other point.
        super::pheap_cycle::pay_sweep_debt();
        gc_check_trigger_ladder(scheduled_at_allocation_point());
    }
    true
}

/// One full trace for a handle registry that has no id left
/// (`full_trace::perry_ffi_gc_free_handle_ids`). The end of a cycle that is open
/// already is no answer: its snapshot is older than the question.
pub(super) fn collect_for_handle_ids() -> bool {
    if !allocation_point_may_collect() || GC_OLD_RECLAIM_IN_PROGRESS.with(Cell::get) {
        return false;
    }
    let _reentry = OldReclaimReentryGuard::enter();
    let older = crate::pheap::cmark::marking();
    for _ in 0..1 + older as usize {
        super::gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
            GcTriggerKind::Emergency,
        ))
        .emit_after_current();
    }
    true
}

/// R-COMPILED-POINT: where the scan cannot read a runtime function's locals
/// (wasm), no collection starts inside an allocation, whatever is due: a
/// helper may hold the only reference to a cell there. What is due is owed to
/// the next point in compiled code, which has stored what it holds: a loop
/// poll, the refill of its own allocation window
/// ([`compiled_allocation_point`]) or the entry of a function that calls the
/// runtime (`stack_stores/entry_poll.rs` in the compiler). No slack ends the
/// wait: every loop, recursion and callback of compiled code passes such a
/// point. A callee that is not compiled holds none, so the runtime polls for
/// it: before it calls a native function value ([`value_call_point`]), and in
/// the interpreter (`dyn_eval::interp_safepoint`).
#[inline(never)]
fn owe_to_compiled_code() {
    let (due, _, watermark) = gc_budgeted_due_trigger_probe();
    match due {
        None => {
            if !super::schedule::gc_schedule_enabled() {
                super::trigger_watermark::publish_trigger_watermark(watermark);
            }
        }
        Some(due) => {
            if matches!(due, BudgetedGcTrigger::OldReclaim) {
                GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
            }
            arm_precise_safepoint();
        }
    }
}

/// Scan targets: the seeded schedule (`gc::schedule`) considers every evaluated
/// allocation slow path, because their compiled code holds no poll. An open
/// budgeted cycle owns the point (the assist below pays it), and a point that
/// cannot start a collection consumes no schedule slot.
#[inline(always)]
fn scheduled_at_allocation_point() -> bool {
    super::schedule::gc_schedule_enabled()
        && crate::pheap::scan::any_point()
        && !gc_budgeted_cycle_active()
        && super::schedule::schedule_allocation_point_tick()
}

/// `scheduled`: the seeded schedule selected this point, which collects even if
/// nothing is due.
#[inline(always)]
fn gc_check_trigger_ladder(scheduled: bool) {
    // This function asks "what is due?" up to three times on the path where
    // nothing is (the old-reclaim arm, the nursery arm, the assist gate). Every
    // arm that acts returns, so the state each later question sees is the
    // state the first one saw, and a repeatable answer can be reused. An
    // answer from the #10169 flag branch is re-evaluated, exactly as before.
    //
    // #10698: an evaluation that finds nothing due also says how long that
    // answer holds. It is published only on the path below that returns
    // without acting, which is where the next call's fast path stands in.
    let nothing_due_watermark = Cell::new(TriggerWatermark::RETIRED);
    let mut due_memo = DueTriggerMemo::new();
    let mut due = || {
        due_memo.get(|| {
            let (due, repeatable, watermark) = gc_budgeted_due_trigger_probe();
            nothing_due_watermark.set(watermark);
            (due, repeatable)
        })
    };

    // #5476: a workload that churns *large* temporaries (>16 KB, born directly
    // in the old arena) grows the old generation without ever exercising the
    // nursery, and a compute-only loop never reaches the event loop. So when
    // old-gen reclaim pressure is due at an allocation point, the reclaim must
    // complete without waiting for event-loop IO.
    //
    // #11873: it no longer runs HERE. An allocation point is not a precise
    // point: native runtime frames between the compiled caller and the
    // allocation hold GC values in Rust locals (a half-built error object, a
    // stream's options, the arguments the compiled caller passed), and nothing
    // roots them. Running the full here was sound only because it forced a
    // conservative scan of the whole native stack, which cost ~1.7% of tsc's
    // instructions (235 of 236 fulls came through here) and made the number
    // of fulls depend on stack layout and ASLR. Measured with the poisoning
    // audit (#11873): collecting here without the scan reclaims objects still
    // named by native frames in 39 of 496 gap tests.
    //
    // So the reclaim is deferred to the next precise safepoint, exactly as the
    // nursery arm below defers its minor: `GC_OLD_RECLAIM_PENDING` stays set,
    // the poll is armed, and `gc_safepoint_moving_minor` runs the full with
    // precise roots at the next loop back-edge poll or microtask-pump
    // boundary. A compute-only loop reaches a back-edge poll, so its reclaim
    // still completes without the event loop. Native frames live at that
    // point are the ones that called user code, which already must keep their
    // values in handles across it (a moving minor runs at the same points).
    //
    // The allocation point collects itself only as a bounded valve: once old
    // pressure has grown another growth band past the deferral point without
    // a safepoint (a synchronous recursion or a single mega-call that reaches
    // no poll). There is no precise point to defer to then, and the native
    // frames are exactly as described above, so the valve keeps the
    // conservative scan; `ConservativeScanSite::OldReclaimAllocPoint` counts
    // it. With loop polls off (`PERRY_GC_MOVING_LOOP_POLLS=0`) nothing drains
    // a deferral, and every reclaim takes the valve, as before.
    if !gc_budgeted_cycle_active()
        && matches!(due(), Some(BudgetedGcTrigger::OldReclaim))
        && !GC_OLD_RECLAIM_IN_PROGRESS.with(Cell::get)
        && !super::schedule::budgeted_old_reclaim_forced()
    {
        old_reclaim_at_allocation_point();
        return;
    }

    // The NURSERY-churn triggers (ArenaBytes / MallocCount) have the same
    // hole as OldReclaim (#5476): whenever synchronous-only root
    // scanners are registered — every compiled program, since codegen
    // registers sync scanners at startup — `gc_budgeted_start_blocked()`
    // holds for the life of the process, the mutator-assist step below can
    // never START a cycle, and allocation pressure accumulates without
    // bound (probe: 4M small allocations → 1.9 GB RSS with ZERO collection
    // cycles; the 64 MB arena trigger was due after the first ~64 blocks
    // and simply never fired). When the budgeted machinery is structurally
    // unavailable, run the direct synchronous minor, then re-baseline the arming trigger
    // below (the budgeted finisher never runs on this arm).
    // `gc_collect_minor_with_trigger` carries its own re-entrancy guard
    // (GC_FLAG_IN_ALLOC). `force_full_scan` mirrors the OldReclaim
    // arm: at an arbitrary allocation point a value mid-construction may
    // live only in registers, so the conservative native scan retains it —
    // which also makes copied-minor ineligible for THIS cycle, so the
    // non-moving minor runs (no relocation hazards at alloc points).
    // PERRY_GC_SCAVENGE (ON by default since #7056): when the budgeted
    // stepper is NOT blocked (all scanners budgeted), the nursery-churn triggers
    // fall through to the budgeted mutator-assist step below, which is
    // deliberately non-moving (`low_pause_non_moving = is_budgeted()`), so a
    // reallocation-heavy loop's minors free nothing. Route those triggers to the
    // direct (non-budgeted, atomic) minor here instead, so the collection is an
    // atomic minor that actually reclaims rather than a budgeted step that
    // does not. It is NOT an evacuating one: the guard below is unconditional (#7682),
    // so a collection that happens here is always non-moving.
    // Scavenge is a PACING knob and nothing more: it must not skip that guard.
    // `gc_moving_loop_polls_enabled()`: the SOUND moving-nursery path. When loop
    // polls are on, entering this block routes nursery pressure AWAY from the
    // budgeted non-moving stepper (which would otherwise own it and free nothing
    // on reallocation loops) and into the defer arm below, which sets
    // GC_SAFEPOINT_PENDING and returns — the collection then runs as an
    // evacuating MOVING minor at the next precise loop back-edge safepoint
    // (`js_gc_loop_safepoint` → `gc_safepoint_moving_minor`), NOT here at the
    // register-imprecise alloc point. That deferral is the ONLY route by which
    // nursery pressure becomes a moving collection, and it is why the polls
    // flag and the scavenge flag are not interchangeable.
    //
    // Deferring to `js_gc_loop_safepoint` is NOT sound by construction (#7280). It buys
    // precise *codegen* roots — the loop body has completed, so every live value the COMPILED
    // frame holds is a named local on the shadow stack. It buys nothing for a value parked in a
    // RUNTIME (Rust) frame, which the precise walk does not visit at all: no
    // shadow slot, no temp root, no registered scanner. A back-edge poll that
    // fires while `js_new_function_construct` is midway through a user
    // constructor body relocates the instance that helper is holding in a plain
    // `let`, and no safepoint's root set covers it. That was measured, not
    // argued — four reproducers in
    // `tests/parity/language/class/gc/dynamic-construct-receiver-rooting.ts`, 200/200
    // iterations wrong per route without the `RuntimeHandleScope` routing in
    // `object/class_registry/construct.rs`. The correct statement is: the
    // loop-polls route makes the COLLECTION POINT precise; keeping runtime
    // frames rooted across it is a separate obligation, discharged by
    // `RuntimeHandleScope`, and every runtime helper that calls back into user
    // JS owes it.
    if !gc_budgeted_cycle_active()
        && (super::gc_scavenge_enabled()
            || gc_moving_loop_polls_enabled()
            || super::roots::registered_root_scanners_block_budgeted_gc())
    {
        let direct_kind = match due() {
            // #7909: `YoungScavengeCap` is a nursery-churn trigger exactly like
            // `ArenaBytes` here — this arm's whole job is to route nursery
            // pressure to a collection that can actually reclaim it, so the two
            // must not diverge at THIS site. They diverge only at the budgeted
            // stepper's start decision.
            Some(BudgetedGcTrigger::ArenaBytes | BudgetedGcTrigger::YoungScavengeCap) => {
                Some(GcTriggerKind::ArenaBytes)
            }
            Some(BudgetedGcTrigger::MallocCount) => Some(GcTriggerKind::MallocCount),
            None if scheduled => {
                super::schedule::note_schedule_forced_collection();
                Some(GcTriggerKind::ArenaBytes)
            }
            _ => None,
        };
        if let Some(kind) = direct_kind {
            if !scheduled
                && matches!(kind, GcTriggerKind::ArenaBytes)
                && super::json_defer::should_defer(false)
            {
                defer_nursery_cap_to_precise_safepoint();
                return;
            }
            // Phase 2/3: with moving mode on, DEFER this alloc-point collection
            // to the next precise-root safepoint (event-loop boundary or a
            // codegen loop back-edge poll) so the copying minor MOVES survivors
            // instead of the conservative non-moving minor running here at a
            // register-imprecise point. Safety valve: once the arena has grown
            // `gc_moving_defer_slack_dyn_bytes()` PAST the point at which the
            // collection was deferred (a mega-expression that reached no poll),
            // fall through and collect non-moving here so growth stays bounded.
            //
            // #7024: the allowance is measured from the deferral point, not
            // against an absolute arena size. The absolute cap shared
            // `budget_scaled(_, 1, 4, 2 MB)` with the trigger ceiling, so under
            // an explicit PERRY_GC_HEAP_LIMIT "a trigger is due" and "the
            // deferral is allowed" became exact complements and this branch was
            // dead — see `GC_MOVING_DEFER_SLACK_BYTES`.
            if gc_moving_loop_polls_enabled() && !crate::pheap::scan::any_point() {
                let arena_total = crate::arena::arena_total_bytes();
                let already_deferred = GC_SAFEPOINT_PENDING.with(Cell::get);
                let deferred_at =
                    already_deferred.then(|| GC_SAFEPOINT_DEFER_ARENA_BASE.with(Cell::get));
                if moving_defer_within_slack(
                    arena_total,
                    deferred_at,
                    gc_moving_defer_slack_dyn_bytes(),
                ) {
                    if !already_deferred {
                        GC_SAFEPOINT_DEFER_ARENA_BASE.with(|base| base.set(arena_total));
                        set_safepoint_pending(true);
                    }
                    return;
                }
                // The deferral never drained. The direct minor below IS the
                // collection that was owed, so retire the request — leaving it
                // pending would pin `GC_SAFEPOINT_DEFER_ARENA_BASE` at a stale,
                // already-exceeded baseline and disable deferral for the rest of
                // the process (the same "the branch is dead" shape as #7024).
                set_safepoint_pending(false);
            }
            let pre_in_use = crate::arena::arena_in_use_bytes();
            let pre_malloc_count = malloc_object_count();
            super::diagnostic_hooks::site_trigger_decision("alloc_point_slack", "nursery");
            let probe = super::diagnostic_hooks::CollectionCharge::begin();
            // THE ALLOC POINT IS REGISTER-IMPRECISE, SO THIS MINOR MUST NOT
            // MOVE. Unconditional (#7682).
            //
            // Reaching this line means the collection is happening HERE, at an
            // arbitrary allocation point inside a half-built expression — not
            // at a declared safepoint. Neither root lowering describes that
            // point: the shadow stack only names values codegen has already
            // stored to a slot, and RS4GC only relocates values it can type as
            // `ptr addrspace(1)`, which a NaN-boxed `double` operand in an SSA
            // register is not. A value that exists ONLY in a register here is
            // therefore invisible to both, so an evacuating minor relocates the
            // object and leaves the register naming the pre-move address. The
            // conservative native-stack scan is what covers exactly that gap:
            // it retains such values AND makes the copying minor ineligible
            // (`CopiedMinorFallbackReason::ConservativeStack`), so the
            // non-moving in-place minor runs and nothing relocates.
            //
            // ★ #7148 disposition: **keep as the bounded valve, counted.**
            // The deferral above is the primary path and makes the collection
            // point precise; reaching here means the slack expired without the
            // program touching a single loop back-edge poll or microtask-pump
            // boundary — a mega-expression, or a synchronous recursion, that
            // allocated `gc_moving_defer_slack_dyn_bytes()` past the deferral
            // point. There is no safepoint to defer to in that state, so the
            // answer to "what if pressure spikes before a safepoint is
            // reached" is: this arm runs, and it is the reason RSS stays
            // bounded. Making it *imprecise* instead (collecting without the
            // scan) is the one thing #7148 rules out — it would trade a cost
            // problem for a soundness problem.
            //
            // The scan must not be skipped by asking "is scavenge on?":
            // that question is about pacing, and the precondition being
            // asserted here is about the PRECISION OF THIS PROGRAM POINT,
            // which no pacing knob can change. Scavenge keeps its other job —
            // routing nursery-churn triggers to this direct minor instead of
            // the budgeted non-moving stepper — and the moving minor keeps
            // running at the precise safepoints, where the root set is real.
            let _scan = super::roots::ManualGcScanGuard::force_full_scan(
                super::ConservativeScanSite::NurseryChurnSlackValve,
            );
            let outcome = super::gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(kind));
            // Re-baseline the arming trigger after the direct minor, mirroring
            // `gc_finish_budgeted_cycle`. This arm is taken whenever
            // synchronous-only root scanners block the budgeted stepper — i.e.
            // every compiled program — so it, not the budgeted finisher, is the
            // completion path for nursery collections there. Emitting the
            // outcome without re-baselining left `GC_NEXT_TRIGGER_BYTES` /
            // `GC_NEXT_MALLOC_TRIGGER` at the value that armed THIS collection.
            // The non-moving minor reclaims dead objects into per-block free
            // lists but does not lower `arena_total` (committed blocks), so a
            // workload holding a large live set above the trigger — e.g.
            // building an object graph that stays reachable while churning
            // transient allocations — keeps `gc_budgeted_due_trigger` reporting
            // the same trigger as due, and every fresh block re-arms a whole-
            // arena mark/sweep. That is one O(arena) collection per block
            // allocated: O(n^2) in the graph size, a ~100% CPU stall with a
            // bounded live set that never makes progress. The finish helpers
            // raise the trigger past the retained set (adapting the step),
            // exactly as the budgeted and full-GC paths do on completion.
            match kind {
                GcTriggerKind::MallocCount => {
                    gc_finish_malloc_trigger_collection(pre_malloc_count, pre_in_use, outcome);
                }
                _ => {
                    gc_finish_arena_trigger_collection(pre_in_use, outcome);
                }
            }
            probe.end(0, super::diag_sites::ChargeKind::DirectMinor);
            return;
        }
    }

    // R-PACE-OLD (TRIGFULL1): beside an open full that holds the young space
    // outside itself, nursery pressure arms the precise safepoint, where the
    // copying minor runs inside the full and pays it a slice. The allocation
    // point itself only assists: a minor here would scan conservatively,
    // decline the copy and finish the full.
    if gc_moving_loop_polls_enabled()
        && !crate::pheap::scan::any_point()
        && !GC_SAFEPOINT_PENDING.with(Cell::get)
        && gc_budgeted_full_holds_young_out()
        && young_pressure_beside_open_full()
    {
        GC_SAFEPOINT_DEFER_ARENA_BASE.with(|base| base.set(crate::arena::arena_total_bytes()));
        set_safepoint_pending(true);
    }

    if !gc_budgeted_cycle_active() && due().is_none() {
        // Under a seeded schedule every slow path is evaluated.
        if !super::schedule::gc_schedule_enabled() {
            super::trigger_watermark::publish_trigger_watermark(nothing_due_watermark.get());
        }
        return;
    }

    open_cycle_assist();
}

/// R-LIMIT-ASKED (b): old grows at allocation too (block refill, large and
/// malloc births); the allocation point asks the open full's limit (deferred
/// to the precise safepoint, or the valve), then pays one assist slice.
fn open_cycle_assist() {
    if budgeted::ask_open_full_limit(budgeted::LimitAsk::Alloc) {
        return;
    }
    let units = gc_mutator_assist_work_units();
    let probe = super::diagnostic_hooks::CollectionCharge::begin();
    let _ =
        gc_mutator_assist_step_work_units_inner_with_progress(units, GcProgressKind::MutatorAssist);
    probe.end(units, super::diag_sites::ChargeKind::Assist);
}

/// Debt-proportional assist pacing (#6180 Stage 2, measured 2026-07-10).
///
/// A FIXED per-assist budget lets a tight allocation loop outrun the
/// collector: on a 10M-allocation ring benchmark the budgeted cycle NEVER
/// completed (0 collections vs the synchronous default's 7) and RSS grew
/// unbounded (6-22× the synchronous collector's) — the cycle crawled at 256
/// units per arena-block allocation against a heap growing by ~16k objects
/// per block.
///
/// Scale the budget linearly with the measured debt instead. Debt is how far
/// allocation has run past the armed triggers, so between two block-alloc
/// assists it grows by ~one block while the budget grows with total debt —
/// the controller self-stabilizes at the equilibrium where collection keeps
/// pace with allocation, instead of falling behind forever.
///
/// No explicit cap is needed: the budget is a CEILING on work, not a pause
/// floor — `GcCycleState::step` stops the moment the cycle completes, and a
/// cycle's remaining work is bounded by the heap. The worst case is therefore
/// finishing the whole cycle in one assist: exactly the pause the synchronous
/// collector takes on every collection. Under extreme allocation
/// pressure incremental degrades gracefully toward synchronous behavior
/// rather than toward unbounded memory.
pub(super) fn gc_mutator_assist_scaled_work_units() -> usize {
    let debt = GcDebtSnapshot::current();
    let arena_units = (debt.arena_debt_bytes / GC_ASSIST_DEBT_BYTES_PER_WORK_UNIT) as usize;
    // Malloc-registry work is per-object (mark/sweep touches each header
    // once), so malloc debt converts 1:1.
    let malloc_units = debt.malloc_debt_objects as usize;
    GC_MUTATOR_ASSIST_WORK_UNITS
        .saturating_add(arena_units)
        .saturating_add(malloc_units)
}

/// The work one allocation assist does (GCCONC slice 3, phase 4 (x)): one
/// slice, so at most the automatic slice ceiling
/// (`budgeted::GC_AUTOMATIC_WORK_UNITS_CEILING`) of the debt-scaled request.
/// R-ONE-LIMIT (TRIGFULL1 v2): an open old full has one limit, its goal
/// (`budgeted::ask_open_full_limit`, asked before every assist); the
/// arena-debt drain below is for minor-fallback cycles only.
/// The pacer's headroom is one trigger step: the cycle opened when the heap
/// crossed its trigger, and capped assists have until the heap grows by one
/// more step (`GC_STEP_BYTES`; malloc: `GC_MALLOC_COUNT_STEP`) to finish it.
/// Past that the assist is a synchronous drain of the current phase
/// (`usize::MAX`), which the stepper reports as a drain, never as a long
/// sliced step; RSS stays bounded as before.
pub(super) fn gc_mutator_assist_work_units() -> usize {
    let scaled = gc_mutator_assist_scaled_work_units();
    let ceiling = budgeted::GC_AUTOMATIC_WORK_UNITS_CEILING;
    if scaled <= ceiling {
        return scaled;
    }
    #[cfg(test)]
    let one_limit = !budgeted::budgeted_test::ONE_LIMIT_SABOTAGED.with(Cell::get);
    #[cfg(not(test))]
    let one_limit = true;
    if one_limit && gc_budgeted_full_cycle_active() {
        return ceiling;
    }
    let debt = GcDebtSnapshot::current();
    let arena_headroom = GC_STEP_BYTES.with(|c| c.get()) as u64;
    let malloc_headroom = malloc_trigger::GC_MALLOC_COUNT_STEP.with(|c| c.get()) as u64;
    if debt.arena_debt_bytes > arena_headroom || debt.malloc_debt_objects > malloc_headroom {
        usize::MAX
    } else {
        ceiling
    }
}

/// R-PACE-OLD (TRIGFULL1): nursery pressure beside an open full that holds the
/// young space outside itself: the young rungs of the ladder that a copying
/// minor answers. Malloc-count pressure is the open full's (its sweep frees
/// malloc objects), so it asks for no minor.
fn young_pressure_beside_open_full() -> bool {
    matches!(
        gc_budgeted_young_due_probe().0,
        Some(BudgetedGcTrigger::ArenaBytes | BudgetedGcTrigger::YoungScavengeCap)
    )
}

/// Threshold-based GC trigger (safe for use from the event loop).
/// Only runs collection if arena or malloc thresholds are exceeded.
#[unsafe(no_mangle)]
pub extern "C" fn gc_check_trigger_export() {
    gc_check_trigger();
}

pub(crate) use super::byte_store_placement::{ByteStorePlacement, byte_store_placement};
#[cfg(test)]
pub(crate) use super::byte_store_placement::{
    ByteStorePolicyTestGuard, byte_store_test_collection_count, byte_store_test_external_live_bytes,
};
