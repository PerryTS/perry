//! Mark-sweep garbage collector for Perry
//!
//! Design:
//! - 8-byte GcHeader prepended to every heap allocation (invisible to callers)
//! - Arena objects (arrays/objects): discovered by walking arena blocks linearly (zero per-alloc tracking cost)
//! - Explicit malloc objects (promises/maps/errors, large closures, and compatibility residents): tracked in MALLOC_STATE
//! - Mark phase: precise thread-local roots + optional conservative stack scan + type-specific tracing
//! - Sweep phase: free malloc objects; arena objects added to free list for reuse
//! - Trigger: only checked on new arena block allocation or explicit gc() call
//!
//! Low-pause contract:
//! - Normal automatic GC work and mutator assists must eventually advance in
//!   bounded work-unit steps, independent of heap size.
//! - Explicit `gc()` calls may synchronously run the configured collection
//!   because the caller requested that pause; traces distinguish manual minor
//!   work from explicit full collection.
//! - Emergency full collections are reserved for allocation failure recovery,
//!   only outside suppressed, reentrant, or unsafe regions, and must be
//!   reported separately.
//!
//! Threshold-triggered work in `gc_check_trigger()` is debt-paced: heap goals
//! start or resume a budgeted cycle and allocation-side checks spend bounded
//! mutator-assist work instead of running a whole automatic collection.

pub(crate) mod allocation_pacing;

use std::alloc::{alloc, dealloc, realloc, Layout};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex, MutexGuard, OnceLock,
};
use std::time::{Duration, Instant};

pub(crate) mod mark_state;
mod types;
pub use types::*;
mod byte_store_placement;
#[cfg(feature = "external-gc")]
mod external;
#[cfg(feature = "external-gc")]
#[cfg(test)]
pub(crate) use external::test_host::{
    enter_test_realm, forget_test_payloads, install_test_host, test_creation_realm, test_host_owns,
    test_host_payloads,
};
#[cfg(feature = "external-gc")]
pub(crate) use external::{
    host_active, host_allocate, host_array_growth_prepare, host_array_growth_transfer,
    host_classify, host_collect, host_header, host_liveness, host_note_external_bytes,
    host_owns_payload, host_reallocate, host_weak_collections_enabled, host_weak_key_is_valid,
    immortal_weak_key, HostClass,
};
mod json_defer;
mod policy;
pub(crate) use json_defer::JsonParseAllocation;
/// Arms the precise-safepoint poll for owed work (queued native releases).
pub(crate) use policy::arm_precise_safepoint;
#[cfg(test)]
pub(crate) use policy::gc_runtime_safepoint;
pub(crate) use policy::note_young_leaf_born_old;
/// The one writer of `GC_SAFEPOINT_PENDING` — it also keeps the poll's global
/// arming shadow in step. See `gc/poll_arm.rs`.
pub(crate) use policy::set_safepoint_pending;
#[cfg(test)]
pub(crate) use policy::young_generation_holds_a_nursery;
pub use policy::*;
pub(crate) use policy::{gc_boundary_safepoint_poll, gc_runtime_safepoint_poll};
mod progress;
pub use progress::*;
mod collection_points;
pub(crate) use collection_points::collection_point;
#[cfg(test)]
pub(crate) use collection_points::{arm_collection_point, arm_collection_point_after};
mod heap_budget;
pub(crate) use heap_budget::*;
mod pressure;
pub use pressure::*;
mod arena_right_size;
pub use arena_right_size::{
    arena_right_size_episodes, arena_right_size_released_capacity_bytes, arena_right_size_starts,
};
mod idle_compact;
mod idle_reclaim;
pub use idle_compact::{
    idle_compact_attempts, idle_compact_backoff_shift, idle_compact_enabled_from_value,
    idle_compact_pause_us_max, idle_compact_pause_us_total, idle_compact_productive,
    idle_compact_released_bytes, idle_compact_wake_declined,
};
pub use idle_reclaim::{
    idle_reclaim_attempts, idle_reclaim_backoff_shift, idle_reclaim_completions,
    idle_reclaim_elapsed_starts, idle_reclaim_enabled_from_value, idle_reclaim_freed_bytes,
    idle_reclaim_old_reclaimed_bytes, idle_reclaim_park_owed_starts, idle_reclaim_post_purges,
    idle_reclaim_productive, idle_reclaim_slices, idle_reclaim_start_blocked, idle_reclaim_yields,
    IDLE_RECLAIM_MAX_BACKOFF_SHIFT, IDLE_RECLAIM_MIN_INTERVAL_MS,
    IDLE_RECLAIM_PRODUCTIVE_MIN_BYTES, IDLE_RECLAIM_PRODUCTIVE_PCT, IDLE_RECLAIM_QUIET_MS,
    IDLE_RECLAIM_REARM_MS, IDLE_RECLAIM_SLICE_US,
};
pub(crate) use idle_reclaim::{park_hook as idle_reclaim_park_hook, ParkVerdict};
pub(crate) mod diagnostic_hooks;
mod telemetry;
pub use telemetry::*;
mod malloc;
pub use malloc::*;
/// #7469: the `gc` half of the hot-thread-local address cache. Split out of
/// `barrier.rs` / `layout.rs` / `malloc.rs` so each stays under the repo's
/// 2000-line-per-file cap.
mod hot_tls;
pub(crate) use hot_tls::*;
mod roots;
pub use roots::*;
mod full_trace;
pub(crate) use full_trace::*;
#[cfg(test)]
/// Rewrite runtime-handle roots only; this deliberately does not rewrite the
/// installed `INLINE_TRAP`, whose scanner is exercised separately.
pub(crate) fn test_rewrite_runtime_handles_for_forwarded_objects() {
    let valid_ptrs = build_valid_pointer_set();
    let mut visitor = RuntimeRootVisitor::for_rewrite(&valid_ptrs);
    scan_runtime_handle_roots_mut(&mut visitor);
}
/// #7148: the census of conservative-scan fallbacks and the precise-safepoint
/// drains that replace them. Declared next to `roots` because
/// `ManualGcScanGuard` is what records into it.
mod scan_fallback;
pub(crate) use scan_fallback::*;
// The one decoder shared by the mark, rewrite and incremental-barrier paths
// for words that may hold a heap reference (#6910). Declared before its
// consumers for readability only — Rust module order is irrelevant.
mod root_words;
use root_words::*;
pub(crate) use root_words::{mark_precise_root, PreciseRoot};
mod layout;
mod layout_slot_visit;
pub use layout::*;
use layout_slot_visit::*;
mod mark;
pub(crate) use mark::*;
mod barrier;
pub use barrier::*;
/// #7630: the runtime slot-store helpers, split from `barrier.rs` (2000-line cap).
mod barrier_store;
pub(crate) use barrier_store::*;
mod barrier_arming;
// #7277: every item in `barrier_arming` is `pub(super)` (i.e. `pub(in gc)`),
// which is narrower than `pub(crate)` — so the glob re-exported nothing and
// rustc warned. A plain `use` brings them into `gc`'s namespace, which is all
// the in-module callers (`telemetry.rs`, `cycle.rs`) actually need.
use barrier_arming::*;
/// #7645: `GC_FLAG_PINNED` custody + the young-pin latch the copying minor's
/// eligibility preflight is skipped on. Every write of the bit goes through
/// `pin::pin_object`; `scripts/gc_pin_sites.py` enforces that in `lint`.
pub(crate) mod never_move;
mod pin;
#[cfg(test)]
pub(crate) use pin::scan_pinned_object_roots_mut;
#[cfg(test)]
pub(crate) use pin::test_reset_young_pin_latch;

/// Test-only: pin the copying minor's promotion age for the guard's life.
#[cfg(test)]
pub(crate) fn pin_tenuring_survivals_for_test(survivals: u8) -> impl Drop {
    tenuring::set_survivals_for_test(survivals)
}

/// Test-only: is the old slot `slot_addr` recorded in the remembered set?
#[cfg(test)]
pub(crate) fn old_slot_page_is_remembered_for_test(slot_addr: usize) -> bool {
    crate::arena::remembered_slot_is_set(slot_addr)
}
pub use pin::{
    copied_minor_preflight_skips, copied_minor_preflight_walks, pin_object, pin_object_non_young,
    pin_user_ptr_non_young, unpin_object, unpin_user_ptr,
};
use pin::{note_preflight_skipped, note_preflight_walked, young_pin_latch_armed};
/// Software prefetch helpers for the collector's pointer-chasing loops
/// (drain, `clear_marks`, the remembered-set dirty scan).
// `regex` prefetches its owner-table walks through this too.
pub(crate) mod prefetch;

mod copy_place;
mod copying;
mod leaf_escape;
mod leaf_service;
mod minor_in_cycle;
pub(crate) use leaf_service::{remember_promoted_large_container, repair_promoted_leaf_edges};
/// A store of `child_addr` into the old/malloc parent `parent_addr` that the
/// page-granular remembering skipped: record young-leaf escape only.
pub(crate) fn probe_leaf_escape_store(parent_addr: usize, child_addr: usize) {
    leaf_escape::probe_store(parent_addr, child_addr);
}
mod copying_array_scan;
mod copying_first_cycle;
mod copying_object_scan;
mod copying_parent_facts;
mod copying_phase;
mod copying_pointer_set;
mod diag_sites;
mod static_scan;
pub(crate) use diagnostic_hooks::site_primitive_dispatch as diag_primitive_dispatch;
/// #8174: shared validation for the TARGET of a forwarding pointer.
mod forwarding;
/// Per-scanner root attribution for the copied-minor root scan (#7915).
mod scanner_profile;
mod sticky_remembered;
mod survival_diag;
/// #9754: per-side-table young-entry logs (remembered sets for the runtime
/// side tables), so a minor-scoped root scan visits only the entries that
/// can hold a pointer a minor acts on.
pub(crate) mod young_log;
use copying::*;
use copying_first_cycle::*;
// Named rather than glob-imported: a glob does not propagate through the
// transitive re-exports the gc submodules reach these through.
use copying_pointer_set::{plausible_gc_header, CopyingPointer, CopyingPointerKind};
#[cfg(any(
    test,
    debug_assertions,
    feature = "field-rep-assert",
    perry_gc_instruments
))]
pub(crate) use forwarding::field_rep_live_address;
use forwarding::*;
use sticky_remembered::*;
// The copied-minor pointer classifier is consumed by the weak-holder registry
// pass in `crate::weakref` (#6182), which lives outside the gc module.
pub(crate) use copying_pointer_set::CopyingPointerSet;
pub(crate) use oldgen::malloc_sweep_frees;
// The hard ceiling every birth-generation threshold in `gc::types` must stay
// under; asserted by `arena::tests::pointer_bearing_large_object_threshold_is_movable`.
#[cfg(test)]
pub(crate) use copying::MAX_YOUNG_MOVE_BYTES;
mod dead_owner;
pub(crate) use dead_owner::{
    minor_side_owner_is_dead, owner_is_dead_copied_minor_from_space_of_type,
};
mod old_free;
use old_free::*;
pub(crate) use old_free::{
    old_free_bytes, old_free_filter_range, old_free_take, old_free_take_collecting_holder,
    old_free_take_promoted,
};
mod tenuring;
use tenuring::*;
mod oldgen;
pub(crate) use oldgen::finalize_dead_arena_payload;
use oldgen::*;
pub(crate) mod heap_generation;
/// #10698: `gc_check_trigger`'s "nothing is due" watermark and the
/// `TriggerInput` cell type whose writes retire it.
pub(crate) mod trigger_watermark;
pub(crate) use trigger_watermark::TriggerInput;
mod oldgen_defrag;
use oldgen_defrag::*;
mod cycle;
/// `malloc_trim` maintenance, split out of `cycle.rs` for the 2000-line cap.
mod cycle_malloc_trim;
use cycle::*;
pub(crate) use cycle_malloc_trim::owe_purge_after_restart;
#[cfg(any(target_vendor = "apple", windows, target_os = "linux"))]
pub(crate) use cycle_malloc_trim::purge_allocator_on_region_growth;
#[cfg(all(test, feature = "native-host-objects"))]
pub(crate) use cycle_malloc_trim::restart_purge_owed;
#[cfg(test)]
pub(crate) use cycle_malloc_trim::{
    reset_test_malloc_trim_call_count, test_malloc_trim_call_count,
};
// The *executed* counters only exist where `malloc_trim` itself does, so the
// import has to carry the same gate as the declaration. Importing them under a
// bare `#[cfg(test)]` made `perry-runtime`'s test build fail to compile on
// Windows MSVC (E0432) — a target the PR tier never builds, so only the full
// tier's `windows-build`/`windows-arm64-build` saw it.
#[cfg(all(test, any(target_env = "gnu", target_os = "macos")))]
pub(crate) use cycle_malloc_trim::{
    reset_test_malloc_trim_executed_count, test_malloc_trim_executed_count,
};
/// WRT: the realm image's remembered set and the worker-realm evacuation.
pub(crate) mod image_cells;
mod remembered;
use remembered::*;
mod restore_walk;
mod rewrite;
pub use rewrite::*;
mod verify;
mod verify_diag;
#[cfg(test)]
pub(crate) use verify_diag::evacuation_verify_cycles_for_test;
// Step 3 (worker realms) is the production caller; until then the tests are.
#[cfg(test)]
pub(crate) mod image_evacuate;
#[cfg(any(test, perry_check_contracts))]
mod verify_honest;
use verify_diag::*;

/// #7035: whole-heap from-space scan — verification that does NOT depend on
/// the rewrite pass own root enumeration. Debug-only
/// (`PERRY_GC_FROMSPACE_SCAN=1`).
mod fromspace_scan;
/// #8220 diagnostic: native-stack scan for stale from-space pointers after a
/// copying minor. Debug-only (`PERRY_GC_SCAN_NATIVE_STACK=1`).
mod native_stack_scan;
/// #7742: the measured policy behind whole-block in-place promotion. The
/// mechanism is `arena/promote.rs`; this decides when to use it.
mod promote_in_place;
use promote_in_place::*;
/// #10182: full collections paced by the bytes promoted since the last full.
mod promoted_cohort;
#[cfg(test)]
pub(crate) use promote_in_place::{
    clear_young_survival_for_tests, last_young_survival_permille, seed_young_survival_for_tests,
};
pub use promote_in_place::{
    first_cycle_promotion_attempts, first_cycle_promotion_rollbacks, in_place_promoted_objects,
    in_place_promotion_cycles, untraced_promoted_objects, untraced_promotion_cycles,
};
pub(crate) use promote_in_place::{
    young_generation_measured_dying, young_generation_measured_retained,
};
/// Instrument-liveness counters (#7604): copying minors completed, objects
/// relocated, loop back-edge polls reached. Mode-independent — they count what
/// the COLLECTOR did, not what forced it, so they outlive any one stress knob.
pub(crate) mod instruments;
/// The loop back-edge poll's arming word: the one load that decides whether
/// `js_gc_loop_safepoint` is worth calling at all. Not debug-only — it is on
/// the hot path of every allocating loop.
pub(crate) mod poll_arm;
/// #7154 tooling: collect on a deterministic pseudo-random schedule derived from
/// a seed, at a density `PERRY_GC_SCHEDULE_RATE` tunes from "never" up to every
/// handled safepoint, so a failing seed is a reproducer. Debug-only
/// (`PERRY_GC_SCHEDULE_SEED=<u64>`).
pub(crate) mod schedule;
pub(crate) use instruments::note_loop_poll_reached;
pub use instruments::{copying_minor_cycles, loop_polls_reached, moved_objects_total};
#[cfg(not(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu")))]
pub(crate) use poll_arm::poll_armed;
pub use poll_arm::PERRY_GC_POLL_ARMED;
pub(crate) use poll_arm::{arm_poll, disarm_poll, resolve_poll_seed};
pub use schedule::{
    gc_schedule_forced_collections, gc_schedule_safepoints, schedule_liveness_report,
    schedule_polls_paced,
};
pub(crate) use verify::*;
/// Env-gated heap census (`PERRY_GC_CENSUS`); off by default.
pub(crate) mod census;
mod census_field_repr;
mod heap_snapshot;
mod heap_stats;
#[cfg(perry_gc_instruments)]
pub(crate) mod life_why;
mod regex_census;
pub use census::{census_poll_signal, gc_census_enabled};
pub use heap_snapshot::gc_build_v8_heap_snapshot_json;
pub(crate) use heap_snapshot::{gc_build_v8_heap_snapshot_json_with_format, HeapSnapshotFormat};
pub(crate) use heap_stats::{heap_stats, memory_usage_external};

pub fn gc_collect_minor() -> u64 {
    if defer_gc_request(DeferredGcRequest::DirectMinor) {
        return 0;
    }
    gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct))
        .emit_after_current()
}

/// Synchronous full collection for the default-off native payload acceptance census.
#[cfg(feature = "native-payload-test-census")]
pub fn native_payload_test_collect_full() {
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
}

pub(super) fn gc_collect_minor_with_trigger(trigger: GcTriggerSnapshot) -> GcCollectOutcome {
    #[cfg(feature = "external-gc")]
    if let Some(outcome) = host_collect() {
        return outcome;
    }

    // Build the stack-map index if it is still owed. This is the chokepoint:
    // every collection funnels through one of these three entries, and here
    // allocation is still legal — the root scan itself must stay
    // allocation-free once the collector owns the heap, which is why the build
    // cannot be deferred any further than this.
    roots::ensure_stack_maps_built();
    diagnostic_hooks::before_collection();

    gc_collect_minor_with_trigger_inner(
        trigger,
        FullEscalation::Allowed,
        CopyingFastPath::Allowed,
        FallbackMoves::Allowed,
    )
}

/// May the copying nursery fast path consume this minor?
///
/// `Skipped` exists for one caller: the idle compaction, which needs the
/// non-copying fallback because that is the only path old-page defrag is
/// selected on (`gc/idle_compact.rs`). The fast path is not "wrong" there —
/// on a TUI workload it is eligible every time, which is exactly why a
/// compaction that let it run would never compact anything.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyingFastPath {
    Allowed,
    Skipped,
}

/// May the non-copying fallback of this minor move objects (old-page defrag,
/// tenured-nursery evacuation and the heap rewrite they need)?
///
/// `LowPause` exists for one caller: the minor that opens a budgeted full
/// cycle (GCCONC slice 3, `policy/budgeted.rs`). It is a pause inside a
/// low-pause cycle, so its fallback takes the low-pause veto
/// (`evacuation_veto(true)`): it collects and promotes in place and moves
/// nothing. The copying fast path, which empties Eden, is unchanged.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FallbackMoves {
    Allowed,
    LowPause,
}

/// The synchronous moving minor the idle compaction runs: old-page defrag
/// armed, the copying fast path declined so the selection has a consumer, and
/// no escalation to a full mark-sweep (which moves nothing, so it would hand
/// the caller a collection that cannot compact — the #6946 argument).
pub(super) fn gc_collect_compacting_minor(trigger: GcTriggerSnapshot) -> GcCollectOutcome {
    #[cfg(feature = "external-gc")]
    if let Some(outcome) = host_collect() {
        return outcome;
    }

    roots::ensure_stack_maps_built();
    diagnostic_hooks::before_collection();
    let _armed = oldgen_defrag::IdleCompactDefragArm::new();
    gc_collect_minor_with_trigger_inner(
        trigger,
        FullEscalation::Refused,
        CopyingFastPath::Skipped,
        FallbackMoves::Allowed,
    )
}

/// May this minor be escalated to a full mark-sweep by the two THROUGHPUT
/// PACING predicates (`copied_minor_promotion_handoff_due`,
/// `arena_growth_full_escalation_due`)?
///
/// Both exist so a long-running mutator does not accumulate array-growth stubs
/// the non-moving minor cannot reclaim, and on every automatic path the answer
/// is `Allowed`. `Refused` exists for exactly one caller: the explicit `gc()`
/// under `PERRY_GC_FORCE_EVACUATE`, which asked for a *moving* collection and
/// is followed immediately by a full mark-sweep anyway (#6946). A full sweep
/// moves nothing, so an escalation there hands the caller a non-moving
/// collection under a knob whose whole name is about relocation — which is
/// precisely how that knob came to be inert for every `gc()`-driven test.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FullEscalation {
    Allowed,
    Refused,
}

/// The minor an explicit `gc()` runs first when forced evacuation is on
/// (#6946). Refuses the pacing escalation, so the caller gets the moving
/// collection the knob promises rather than a full sweep that moves nothing.
pub(super) fn gc_collect_forced_evacuating_minor(trigger: GcTriggerSnapshot) -> GcCollectOutcome {
    #[cfg(feature = "external-gc")]
    if let Some(outcome) = host_collect() {
        return outcome;
    }

    // Build the stack-map index if it is still owed. This is the chokepoint:
    // every collection funnels through one of these three entries, and here
    // allocation is still legal — the root scan itself must stay
    // allocation-free once the collector owns the heap, which is why the build
    // cannot be deferred any further than this.
    roots::ensure_stack_maps_built();
    diagnostic_hooks::before_collection();

    gc_collect_minor_with_trigger_inner(
        trigger,
        FullEscalation::Refused,
        CopyingFastPath::Allowed,
        FallbackMoves::Allowed,
    )
}

fn gc_collect_minor_with_trigger_inner(
    trigger: GcTriggerSnapshot,
    escalation: FullEscalation,
    copying: CopyingFastPath,
    moves: FallbackMoves,
) -> GcCollectOutcome {
    if let Some(run) = diagnostic_hooks::MINOR_COLLECTION.get() {
        run(trigger, escalation, copying, moves)
    } else {
        gc_collect_minor_with_diagnostics::<false>(trigger, escalation, copying, moves)
    }
}

fn gc_collect_minor_with_diagnostics<const DIAGNOSTICS: bool>(
    trigger: GcTriggerSnapshot,
    escalation: FullEscalation,
    copying: CopyingFastPath,
    moves: FallbackMoves,
) -> GcCollectOutcome {
    crate::snap_funnel!(Gc);
    // PERRY_GC_SAFEPOINT_ONLY: held for the whole collection so every
    // consumer of the scan decision (root scan, copying eligibility,
    // evacuation pinning, verifier) sees the same healed answer.
    let _allocation_guard = allocation_pacing::CollectorStepGuard::enter();
    let _contract_heal = policy::contract_scan_heal_guard();
    // R-MINOR-IN-CYCLE (TRIGFULL1): a copying minor runs beside an open
    // budgeted full that holds the young space outside itself
    // (`minor_in_cycle`); every other open cycle is finished first. Only the
    // copying minor may run inside: the non-copying fallback shares the mark
    // seeds and bitmaps (a declined copying minor drains below).
    let mut open_full = if copying == CopyingFastPath::Allowed && gen_gc_enabled() {
        minor_in_cycle::enter(trigger.kind)
    } else {
        None
    };
    if open_full.is_none() {
        gc_drain_active_budgeted_cycle("minor");
    }
    // Barriers-off ⇒ the remembered set is not being maintained, and a
    // minor's black-leafed old parents would hide live children. Route
    // every caller (direct arm, moving-safepoint arm, public FFI) to the
    // full collection instead of trusting an empty RS.
    if !gen_gc_enabled() {
        return gc_collect_full_mark_sweep_with_trigger(trigger);
    }
    // Phase C4b-γ-3: re-entrancy guard. Without this, the evacuation
    // pass's `arena_alloc_gc_old` can trigger `gc_check_trigger` (via
    // `arena.alloc`'s slow-path block-fill) DURING the outer collection
    // cycle. The outer cycle's MARK_SEEDS, CONS_PINNED, and valid_ptrs
    // are all in indeterminate states mid-evac; a recursive
    // `gc_collect_minor` clears them, runs its own mark phase from a
    // mostly-empty C-stack snapshot (we're deep inside the runtime,
    // very few user pointers reachable), evacuates whatever it can find,
    // then returns to the outer cycle which proceeds with corrupt
    // pinning + corrupt seed list. Symptom: bench_evac_heavy's `cache`
    // local gets evacuated by the inner cycle (un-pinned because the
    // inner mark_stack_roots can't see it through the deep-runtime
    // stack), and the outer rewrite walk doesn't update the user's
    // shadow stack slot to point at the new copy → cache.length reads
    // garbage from the FORWARDED slot's first 8 bytes thereafter.
    //
    // Fix: set GC_FLAG_IN_ALLOC for the entire duration of
    // gc_collect_minor. `gc_check_trigger` already early-returns when
    // this bit is set. Any recursive `gc_check_trigger` call from
    // arena_alloc_gc_old / arena_alloc_gc / gc_malloc inside the
    // collection sees the bit and bails. The outer cycle's bookkeeping
    // stays intact.
    let prev_in_alloc = GC_FLAGS.with(|f| {
        let prev = f.get();
        f.set(prev | GC_FLAG_IN_ALLOC);
        prev & GC_FLAG_IN_ALLOC
    });
    // Inside an open full the pacing escalations are moot: the full they would
    // run is already under way.
    let may_escalate = escalation == FullEscalation::Allowed && open_full.is_none();
    if may_escalate && copied_minor_promotion_handoff_due(trigger.kind) {
        // #7592: latch before running it. This full is non-moving and promotes
        // nothing, so it cannot relieve the survivor pressure that scheduled
        // it; without the latch the predicate is still true at the next minor
        // and the collector livelocks on fulls that free nothing.
        note_survivor_promotion_handoff_full();
        // R-ESCALATION-IS-SYNC: the handoff is due only with the band at its
        // threshold, so the arm's headroom is 0 (R-AT-THRESHOLD-IS-SYNC).
        let outcome = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
            GcTriggerKind::SurvivorPromotionBytes,
        ));
        restore_minor_in_alloc(prev_in_alloc);
        return outcome;
    }
    // #6893-followup: major-GC pacing. A non-moving minor can't free array-growth
    // forwarding stubs, so reallocation-heavy churn grows the arena unbounded —
    // only a full mark-sweep reclaims stubs. Escalate to a full once the arena's
    // live bytes exceed K× the last full's live set (belt-and-suspenders for
    // callers that reach a minor outside the budgeted pressure path).
    // R-ESCALATION-IS-SYNC: the growth arm is asked only here, where it is due,
    // so its headroom is 0 (R-AT-THRESHOLD-IS-SYNC): the synchronous full. A
    // budgeted full opened here would promote into fresh blocks until its sweep
    // ends, on top of the dead bytes it was started to reclaim.
    if may_escalate && arena_growth_full_escalation_due() {
        #[cfg(test)]
        if policy::budgeted_test::ESCALATION_OPENS_SABOTAGED.with(std::cell::Cell::get) {
            return policy::test_open_escalated_full(prev_in_alloc);
        }
        let outcome =
            gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(trigger.kind));
        restore_minor_in_alloc(prev_in_alloc);
        return outcome;
    }
    let mut trace = if DIAGNOSTICS {
        GcCycleTrace::new(GcCollectionKind::Minor, trigger)
    } else {
        None
    };
    let start = Instant::now();
    tenuring::fixed_cost_minor_begin();
    if crate::arena::discard_previously_idle_eden_pages() != 0 {
        tenuring::fixed_cost_note_page_return();
    }
    if open_full.is_some() {
        // The open full's sweep owns this cycle's reclaim counters.
        crate::arena::old_pages_begin_minor_in_open_full();
    } else {
        crate::arena::old_pages_begin_gc_cycle();
    }
    let previous_pause_us = gc_last_pause_us();
    // Not budgeted, so the low-pause veto does not apply here (#7611 deleted
    // the env veto that used to sit in this slot), except for the minor that
    // opens a budgeted cycle (`FallbackMoves::LowPause`); an imprecise point
    // still vetoes every move. The allowance is recorded in the cycle trace
    // and read back by the evacuation-policy tests.
    let move_veto = evacuation_veto(moves == FallbackMoves::LowPause);
    let evacuation_policy_allowed = move_veto.is_none();
    let force_evacuation = evacuation_policy_allowed && gc_force_evacuate_enabled();
    // MARK_SEEDS persists across GC cycles. Clear before any try_mark
    // call so trace sees only this cycle's freshly-marked headers. Inside an
    // open full they are the full's and `open_full` holds them.
    if open_full.is_none() {
        clear_mark_seeds();
    }
    let copying_outcome = match copying {
        CopyingFastPath::Allowed => {
            #[cfg(perry_gc_instruments)]
            if DIAGNOSTICS {
                diagnostic_hooks::life_before_copied_minor();
            }
            gc_collect_minor_copying_fast_path::<DIAGNOSTICS>(
                &mut trace,
                start,
                trigger.kind,
                moves == FallbackMoves::LowPause,
            )
        }
        // Run the ordinary eligibility preflight — it carries the one-shot
        // remembered-set reconstruction every declined cycle depends on — and
        // then decline, the way any other fallback reason would.
        CopyingFastPath::Skipped => {
            let malloc_sweep_due =
                CopiedMinorEligibility::evaluate::<DIAGNOSTICS>(trigger.kind).malloc_sweep_due;
            gc_collect_minor_copying_fast_path_with_eligibility::<DIAGNOSTICS>(
                &mut trace,
                start,
                CopiedMinorEligibility::fallback(
                    CopiedMinorFallbackReason::IdleCompaction,
                    malloc_sweep_due,
                ),
                trigger.kind,
                moves == FallbackMoves::LowPause,
            )
        }
    };
    if copying_outcome.is_none() && open_full.is_some() {
        // Rule (e): the copying minor declined, so the fallback runs, and it
        // never runs beside a full: hand the young space back, finish the full.
        drop(open_full.take());
        gc_drain_active_budgeted_cycle("minor");
    }
    if let Some(fast_path) = copying_outcome {
        let freed_bytes = fast_path.freed_bytes;
        if crate::arena::advance_block_pool_reuse_window() != 0 {
            tenuring::fixed_cost_restart_mutator();
        }
        let elapsed_us = start.elapsed().as_micros() as u64;
        GC_STATS.with(|stats| {
            stats
                .borrow_mut()
                .record_collection(freed_bytes, elapsed_us);
        });
        diagnostic_hooks::collection_log(
            false,
            trigger.kind,
            freed_bytes,
            elapsed_us,
            &fast_path.counts,
        );
        #[cfg(any(test, debug_assertions))]
        verify::verify_remembered_set_after_collection(true);
        #[cfg(perry_gc_instruments)]
        if DIAGNOSTICS {
            diagnostic_hooks::life_after_copied_minor();
        }
        restore_minor_in_alloc(prev_in_alloc);
        if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
            trace.pause_us = elapsed_us;
            trace.capture_layout_scans();
        }
        return GcCollectOutcome {
            freed_bytes,
            malloc_swept: fast_path.malloc_swept,
            trace,
        };
    }
    clear_mark_seeds();
    // Only the non-copying evacuation policy consumes RSS. A successful
    // copied minor has already returned, so it owes no process-memory query.
    let current_rss_bytes = crate::process::get_rss_bytes();
    // Old-page defrag belongs to the non-copying fallback below. Snapshotting
    // and sorting all old-page metadata before trying the copying fast path
    // charged every ordinary minor an O(old pages) cost even though that path
    // cannot consume the selection. Defer both selection and source-block
    // expansion until the fast path has declined the collection.
    let old_page_selection = if evacuation_policy_allowed && old_to_young_tracking_complete() {
        select_old_page_defrag_pages(force_evacuation)
    } else {
        OldPageDefragSelection::default()
    };
    let old_page_source_blocks =
        crate::arena::old_arena_source_blocks_for_pages(&old_page_selection.pages);
    let mut cycle = GcCycleState::new_minor_fallback(
        trigger,
        trace,
        start,
        trigger.kind.progress_kind(GcCollectionKind::Minor),
        prev_in_alloc,
        previous_pause_us,
        current_rss_bytes,
        evacuation_policy_allowed,
        force_evacuation,
        move_veto.unwrap_or(EVACUATION_POLICY_DISABLED_REASON),
        old_page_selection,
        old_page_source_blocks,
    );
    cycle.continue_with_diagnostics::<DIAGNOSTICS>();
    cycle.run_to_completion()
}

#[inline]

pub fn gen_gc_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        // Generational minors are only sound with runtime write barriers:
        // minors black-leaf old parents and trust the remembered set for
        // every old→young/old→malloc edge. `PERRY_WRITE_BARRIERS=0` used
        // to disable only evacuation gating while minors kept running —
        // the remembered set stayed empty, so a born-old (>16 KB) parent's
        // nursery children were swept on the first minor and the
        // "bisection" mode crashed for reasons unrelated to what was being
        // bisected. Barriers off now means full mark-sweep only.
        if !write_barriers_enabled() {
            return false;
        }
        env_default_on_enabled("PERRY_GEN_GC")
    })
}

// ★ `PERRY_GEN_GC_EVACUATE` was DELETED here (#7611). Read this before adding
// an "escape hatch" back.
//
// It used to gate `evacuation_policy_allowed` — the C4b tenured→old-gen policy
// evacuation and the old-page defrag selection — and to veto
// `gc_force_evacuate_enabled()` below.
//
// **It was measured inert where anyone was looking.** On the pinned quiet host,
// identical binaries and protocol, the only difference being the knob, a
// cell-by-cell diff over all 12 gc-ratchet probes × 8 counters
// (`minor_cycles`, `step_cycles`, `copied_objects`, `copied_bytes`,
// `promoted_objects`, `promoted_bytes`, `freed_bytes`, `heap_used_bytes`)
// reported **0 of 96 cells moved** — bit-identical medians, and
// `gc_ratchet.py check` exit 0 with the knob set. For contrast the same
// procedure with `PERRY_GEN_GC=0` moved 79 cells and returned 90 findings, so
// the harness was sensitive and this knob specifically was not. The mechanism:
// the counters the ratchet reads come from the COPYING minor
// (`gc_collect_minor_copying_fast_path`), which this knob never gated; what it
// gated is the non-copying fallback's policy evacuation, which those probes do
// not reach.
//
// **Its one unique live effect was a footgun.** Vetoing
// `gc_force_evacuate_enabled()` meant an ambient `PERRY_GEN_GC_EVACUATE=0`
// silently disarmed the #7154 stress instrument (`PERRY_GC_SCHEDULE_SEED`),
// so a stress run could report "clean" having moved nothing. CLAUDE.md documented that as a
// caveat rather than treating it as the defect it is. Deleting the knob deletes
// the way to disarm the instrument by accident.
//
// **The branch it gated is NOT deleted with it, because the branch has other
// controllers that ARE exercised.** `evacuation_policy_allowed` is still false on
// every budgeted low-pause cycle (`low_pause_non_moving` in
// `gc_start_budgeted_minor_fallback_cycle_with_snapshot`), and
// `budgeted_low_pause_minor_does_not_evacuate` asserts that arm behaviourally —
// nothing moved, no forwarding stub, old-page selection skipped, and
// `trace.evacuation_policy.reason == "low_pause_non_moving"`; an imprecise point
// vetoes it too (`an_imprecise_point_moves_no_object`). So the losing
// mode still compiles and still has a test; what stopped existing is the
// untested *configuration*.
//
// Per CLAUDE.md's binding GC knob kill-policy: "a mode that still exists is a
// decision that hasn't been made".

fn gc_force_evacuate_enabled() -> bool {
    if let Some(forced) = knob_overrides::FORCE_EVACUATE_TEST_OVERRIDE.with(std::cell::Cell::get) {
        return forced;
    }
    // `PERRY_GC_SCHEDULE_SEED` implies forced evacuation (#7154 tooling): a
    // scheduled minor that leaves survivors in place would move nothing, and
    // "an unrooted value moves on its first exposure" is the entire contract of
    // the mode — without this it would be a knob whose name promises relocation
    // stress and whose effect is sweep pressure. Unconditional, per #7611's
    // deletion note above.
    schedule::gc_schedule_enabled() || env_flag_enabled("PERRY_GC_FORCE_EVACUATE")
}

fn gc_verify_evacuation_enabled() -> bool {
    if let Some(forced) = knob_overrides::VERIFY_EVACUATION_TEST_OVERRIDE.with(std::cell::Cell::get)
    {
        return forced;
    }
    env_flag_enabled("PERRY_GC_VERIFY_EVACUATION")
}

/// Per-thread test overrides for the two collector knobs the unit suite needs
/// to turn ON mid-run (#7946).
///
/// **A test may not reach for the process environment to do this.** `set_var`
/// is process-wide, so a `PERRY_GC_FORCE_EVACUATE=1` held for one test's
/// duration is read by every other libtest thread — and `gc_force_evacuate_
/// enabled()` is an input to `should_promote_young_in_place()`, so it silently
/// turned in-place promotion OFF underneath `gc::tests::promote_in_place`'s
/// policy cases. Measured at 5 failed runs in 100 across three of them
/// (`a_promoting_cycle_still_measures_so_the_predictor_cannot_go_stale`,
/// `dead_byte_budget_stops_promotion_until_a_full_reclaims`,
/// `untraced_budget_forces_a_measuring_cycle_and_a_measurement_clears_it`); the
/// arm that skipped the env-setting tests dropped that family to zero.
///
/// The old `gc::tests::support::EnvVarGuard` took a mutex, which serialized the
/// *setters* against each other and did nothing at all for the ~2 200 readers.
/// That is the opt-in-defence shape `per_test_global!`'s module docs argue
/// against; per-thread storage is the same answer in a different place.
///
/// `ScheduleGuard` (thread-local) was already doing this for forced evacuation
/// via `PERRY_GC_SCHEDULE_SEED` — see
/// `gc::tests::evacuation::explicit_gc_under_forced_evacuation_runs_a_moving_minor`,
/// whose comment says in as many words that "an `EnvVarGuard` would set a
/// process-global every other test in this crate shares".
pub(super) mod knob_overrides {
    use std::cell::Cell;

    crate::perry_thread_local! {
        pub(super) static FORCE_EVACUATE_TEST_OVERRIDE: Cell<Option<bool>> =
            const { Cell::new(None) };
        pub(super) static VERIFY_EVACUATION_TEST_OVERRIDE: Cell<Option<bool>> =
            const { Cell::new(None) };
    }

    /// Pin `gc_force_evacuate_enabled()` for this thread only.
    #[cfg(test)]
    pub(crate) struct ForcedEvacuationTestGuard(Option<bool>);

    #[cfg(test)]
    impl ForcedEvacuationTestGuard {
        pub(crate) fn on() -> Self {
            Self(FORCE_EVACUATE_TEST_OVERRIDE.with(|c| c.replace(Some(true))))
        }
    }

    #[cfg(test)]
    impl Drop for ForcedEvacuationTestGuard {
        fn drop(&mut self) {
            FORCE_EVACUATE_TEST_OVERRIDE.with(|c| c.set(self.0));
        }
    }

    /// Pin `gc_verify_evacuation_enabled()` for this thread only.
    #[cfg(test)]
    pub(crate) struct VerifyEvacuationTestGuard(Option<bool>);

    #[cfg(test)]
    impl VerifyEvacuationTestGuard {
        pub(crate) fn on() -> Self {
            Self(VERIFY_EVACUATION_TEST_OVERRIDE.with(|c| c.replace(Some(true))))
        }
    }

    #[cfg(test)]
    impl Drop for VerifyEvacuationTestGuard {
        fn drop(&mut self) {
            VERIFY_EVACUATION_TEST_OVERRIDE.with(|c| c.set(self.0));
        }
    }
}

/// Test-only control surface used by separately compiled extension-crate
/// tests. The override is thread-local, so it cannot race unrelated tests the
/// way mutating `PERRY_GC_FORCE_EVACUATE` did. `enabled`: `1` = on, `0` = off,
/// any negative value = clear. Returns the previous state using the same
/// encoding.
#[doc(hidden)]
pub fn js_gc_force_evacuation_test_override(enabled: i32) -> i32 {
    let next = match enabled {
        1.. => Some(true),
        0 => Some(false),
        _ => None,
    };
    knob_overrides::FORCE_EVACUATE_TEST_OVERRIDE.with(|cell| match cell.replace(next) {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    })
}

#[cfg(test)]
thread_local! {
/// `PERRY_GC_SCAVENGE` — **ON by default since #7056**, kill switch
/// `PERRY_GC_SCAVENGE=0`/`off`/`false`. It is a PACING knob: it routes
/// nursery-churn triggers to the direct minor in `gc_check_trigger` instead of
/// the budgeted non-moving stepper, which on a reallocation-heavy loop frees
/// nothing. Paired with the nursery cap in `policy::effective_next_arena_trigger`
/// that is the -69% RSS result quoted on the getter below.
///
/// It does **not** decide whether the alloc-point minor may move, and #7682 is
/// what that confusion cost. The flag used to gate the `force_full_scan()` on
/// that arm off, so the shipped default ran an EVACUATING minor at an arbitrary
/// allocation point — a program point neither root lowering describes — and
/// values held only in registers were relocated behind their holders' backs.
/// The guard is now unconditional; see the comment at its site in
/// `policy::gc_check_trigger` for why no pacing knob can answer the question it
/// asks.
///
/// This doc comment previously read "Phase-1 de-risking flag (OFF by default)
/// … NOT sound as a production default yet". Both halves were false for two
/// hundred releases, eight lines above a body comment saying "ON BY DEFAULT" —
/// the #6987 shape CLAUDE.md warns about, and this time the stale half was the
/// one carrying the soundness argument.
///
/// **Kill-policy disposition, stated rather than left implicit — and stated
/// for the configuration that now ships.** The flag's only production reader is
/// the arm condition in `gc_check_trigger`, a three-way disjunction:
/// `gc_scavenge_enabled() || gc_moving_loop_polls_enabled() ||
/// registered_root_scanners_block_budgeted_gc()`.
///
///  * **With polls ON (the default since #7682's follow-up)** the second
///    disjunct carries the arm, and this flag decides nothing. It is redundant,
///    not load-bearing.
///  * **With `PERRY_GC_MOVING_LOOP_POLLS=0`** it is the only thing holding the
///    arm open, and dropping it would route nursery pressure to the budgeted
///    stepper, which is non-moving *and* reclaims almost nothing on a
///    reallocation loop. The third disjunct does NOT rescue that case: under
///    `gc_incremental_enabled()` (the default) it reduces to "any COPY-ONLY
///    scanner", and a compiled program has none — the reasoning
///    `tests/parity/gc_matrix_inert_arms.txt` recorded for the `cons_scan_off`
///    arm, and the thing that made a first attempt at repairing
///    `generator_attach_prototype` fail for a third distinct reason.
///
/// So the honest summary is: this knob is now a modifier on the kill switch,
/// not a mode of its own. By CLAUDE.md's rule that is a candidate for deletion —
/// fold its behaviour into the polls-off path and stop having two flags whose
/// interaction nobody exercises. Deliberately NOT done here: this PR already
/// changes two defaults, and a third would make one bisect answer three
/// questions. The decision wants the arm condition's three disjuncts measured
/// on real programs, which is a separate change with a separate A/B.
///
/// An earlier draft of this comment claimed the knob was "very close to inert
/// for a compiled binary" on the strength of the third disjunct holding for
/// every compiled program. That is wrong under the default incremental stepper,
/// for the reason above. It is recorded rather than quietly deleted because
/// this whole PR exists because a stale half of a doc comment kept carrying a
/// soundness argument after it stopped being true.
    /// Test-only override, consulted BEFORE the process-wide OnceLock so a
    /// single test can pin a pacing mode even though the process default is on.
    /// Same discipline as `GC_MOVING_LOOP_POLLS_TEST_OVERRIDE`.
    pub(super) static GC_SCAVENGE_TEST_OVERRIDE: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

pub(super) fn gc_scavenge_enabled() -> bool {
    #[cfg(test)]
    if let Some(forced) = GC_SCAVENGE_TEST_OVERRIDE.with(std::cell::Cell::get) {
        return forced;
    }
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        // ON BY DEFAULT (#7056). `PERRY_GC_SCAVENGE=0`/`off`/`false` reverts.
        //
        // This pairs with the nursery cap in `policy::effective_next_arena_trigger`
        // and the two are only worth anything TOGETHER. Measured as a 2x2 over
        // the 8 gc_ratchet probes, RSS and wall:
        //
        //     arm                        RSS      wall
        //     no cap, no scavenge     (base)    (base)
        //     cap only                 -33%      +23%
        //     CAP + SCAVENGE           -69%       +3%
        //     scavenge only             +0%       +2%
        //
        // Scavenge alone moves nothing, and the cap alone trades a third of the
        // footprint for a quarter of the wall time. Together they are -69% RSS
        // for +3%, because the cap makes collections frequent and scavenge makes
        // them evacuating (O(live) copying) rather than O(heap) sweeps — so the
        // frequency is cheap instead of expensive.
        //
        // What this does NOT do, despite what this comment used to claim: it
        // does not defer alloc-point collections to a precise safepoint. That
        // deferral is gated on `gc_moving_loop_polls_enabled()`, a DIFFERENT
        // flag, and for the whole #7161 stopgap the two disagreed — the
        // deferral was dead and the alloc-point minor ran right there, moving
        // objects at a register-imprecise point. That is #7682.
        //
        // The deferral is live again now that polls default ON, so the shipped
        // default does reach a precise safepoint — but not because of THIS
        // flag, and the alloc-point minor is sound on its own terms either way,
        // by being non-moving (`force_full_scan`).
        !matches!(
            std::env::var("PERRY_GC_SCAVENGE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

#[cfg(test)]
fn gc_collect_inner() -> u64 {
    if defer_gc_request(DeferredGcRequest::Collect(GcTriggerKind::Direct)) {
        return 0;
    }
    gc_collect_inner_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct))
        .emit_after_current()
}

fn gc_collect_inner_with_trigger(trigger: GcTriggerSnapshot) -> GcCollectOutcome {
    // Issue #745: clear the per-cycle bytes-bump flag so the next
    // gc-suppressed parse can rebaseline the trigger again. Done at
    // the top so all entry points — full GC, minor GC, manual
    // `gc()`, the malloc-count trigger path — keep the flag in sync.
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    if gen_gc_enabled() {
        return gc_collect_minor_with_trigger(trigger);
    }
    gc_collect_full_mark_sweep_with_trigger(trigger)
}

#[cfg(test)]
pub(crate) fn test_collect_synchronous_full_trace() {
    gc_collect_minor();
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

fn gc_collect_full_mark_sweep_with_trigger(trigger: GcTriggerSnapshot) -> GcCollectOutcome {
    #[cfg(feature = "external-gc")]
    if let Some(outcome) = host_collect() {
        return outcome;
    }

    crate::snap_funnel!(Gc);
    // Build the stack-map index if it is still owed. This is the chokepoint:
    // every collection funnels through one of these three entries, and here
    // allocation is still legal — the root scan itself must stay
    // allocation-free once the collector owns the heap, which is why the build
    // cannot be deferred any further than this.
    roots::ensure_stack_maps_built();
    diagnostic_hooks::before_collection();

    // PERRY_GC_SAFEPOINT_ONLY: see gc_collect_minor_with_trigger. Manual
    // gc() engages its own force_full_scan first, which this detects as
    // already-Scan and no-ops.
    let _allocation_guard = allocation_pacing::CollectorStepGuard::enter();
    let _contract_heal = policy::contract_scan_heal_guard();
    gc_drain_active_budgeted_cycle("full");
    GC_TRIGGER_BUMPED.with(|c| c.set(false));
    diagnostic_hooks::site_full_started(diagnostic_hooks::site_take_full_site(), trigger.kind);
    let outcome = GcCycleState::new_full(trigger).run_to_completion();
    // An embedded agent's soft heap limit (`agent_state`), checked on the
    // heap a full collection left.
    if crate::agent_state::active() {
        let (mut used, mut total) = (0u64, 0u64);
        crate::arena::js_arena_stats(&mut used, &mut total);
        crate::agent_state::check_heap_limit(used);
    }
    outcome
}

fn gc_collect_emergency_full() -> GcCollectOutcome {
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Emergency))
}

/// Last-ditch recovery for a failed heap allocation (2026-07-09 audit):
/// run one synchronous full mark-sweep and let the caller retry the
/// allocation once. Returns false (caller proceeds straight to its panic)
/// when collecting here would be unsound: re-entrant emergency, inside a
/// collection/allocation bookkeeping window, or mid-budgeted-cycle.
///
/// The workspace builds with `panic = "unwind"`, and these OOM panics
/// cross `extern "C"` frames into aborts — on a memory-limited process
/// (cgroup `memory.max`, jetsam) dying without even attempting a
/// collection wasted the one chance to shed a heap full of garbage.
///
/// The conservative stack scan is forced for the same reason the
/// alloc-point direct arm forces it: this runs at an arbitrary allocation
/// site where locals of the current call chain may not be spilled to
/// shadow slots.
///
/// ★ #7148 disposition: **keep, justified, observable.** This is the one site
/// that provably cannot defer to a precise safepoint. Deferral trades a
/// collection now for a collection at the next safepoint, and this path is
/// entered only after a heap allocation has *already failed*: the caller's
/// next act is to panic, so there is no "next safepoint" to defer to — the
/// program does not survive to reach one. The pressure-spike question the
/// other sites must answer is therefore vacuous here; the spike has already
/// happened and this is the response to it.
///
/// It is instead made *measurable* (`ConservativeScanSite::EmergencyReclaim`
/// + a `PERRY_GC_DIAG` line), so "emergency reclaim never fires in practice"
/// stops being an assumption. The long-term plan for this site is the
/// statepoint work (`docs/statepoint-gc-experiment.md` on branch
/// `exp/stackmap-viability`, not on `main`): with native stack
/// maps a precise root set exists at *any* mapped PC, so an OOM-time
/// collection would not need the scan at all. That is the only mechanism that
/// removes this site, and it is not a deferral.
pub(crate) fn gc_try_emergency_reclaim() -> bool {
    thread_local! {
        static IN_EMERGENCY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if IN_EMERGENCY.with(|c| c.get()) {
        return false;
    }
    // Holder publication uses the existing no-move scope while its raw
    // fields are incomplete. An OOM retry must respect that scope too.
    if GC_FLAGS.with(|f| f.get()) & (GC_FLAG_IN_ALLOC | policy::GC_FLAG_SUPPRESSED) != 0
        || gc_budgeted_cycle_active()
    {
        return false;
    }
    IN_EMERGENCY.with(|c| c.set(true));
    // A failed reservation can coexist with differently-sized pooled blocks.
    // Make the emergency full return those mappings before the one retry.
    crate::arena::request_block_pool_drain();
    let _scan = roots::ManualGcScanGuard::force_full_scan(ConservativeScanSite::EmergencyReclaim);
    let _ = gc_collect_emergency_full();
    IN_EMERGENCY.with(|c| c.set(false));
    true
}

#[cfg(test)]
pub(super) fn test_gc_collect_emergency_full_trace_json() -> serde_json::Value {
    let outcome = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Emergency,
        steps_before: Some(GcStepSnapshot::current()),
    });
    outcome
        .trace
        .expect("test requested emergency full GC trace capture")
        .into_json(GcStepSnapshot::current())
}

thread_local! {
    /// Whether `gc_init` has registered this thread's root scanners yet. The
    /// scanner list (`MUTABLE_ROOT_SCANNERS`) is thread-local, so soundness
    /// requires every thread that can trigger a collection to register
    /// independently — not just the main thread that runs `js_gc_init()`.
    static GC_INIT_DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// When set, `ensure_gc_initialized` is a no-op. The GC unit tests take
    /// manual control of the thread's scanner registry (see
    /// `ScopedRootScannerRegistryGuard`) and must collect with exactly the
    /// roots they install — lazy auto-init would pollute that controlled set.
    static AUTO_GC_INIT_SUPPRESSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Suppress (or re-enable) lazy `ensure_gc_initialized` on this thread, returning
/// the previous value. Used by the GC tests' `ScopedRootScannerRegistryGuard` to
/// run collections against a hand-controlled root set.
#[cfg(test)] // test scaffolding: used only by ScopedRootScannerRegistryGuard under cfg(test)
pub(crate) fn set_auto_gc_init_suppressed(suppressed: bool) -> bool {
    AUTO_GC_INIT_SUPPRESSED.with(|c| c.replace(suppressed))
}

/// Register the runtime root scanners on the current thread if they haven't been
/// registered yet. Idempotent per thread; a no-op while auto-init is suppressed.
///
/// `js_gc_init()` runs this at the production entrypoint, but spawned worker
/// threads and the unit-test harness never call it — so without this a collection
/// on those threads runs with an empty scanner set and reclaims live objects
/// reachable only through a registered root (most importantly the realm global at
/// `GLOBAL_THIS_PTR` and the `Array`/`Object` intrinsics it holds). Called from
/// `js_get_global_this` before the global is created, so the global is born under
/// a registered scanner and survives later collections on this thread.
pub(crate) fn ensure_gc_initialized() {
    if AUTO_GC_INIT_SUPPRESSED.with(|c| c.get()) {
        return;
    }
    if !GC_INIT_DONE.with(|c| c.get()) {
        gc_init();
    }
}

/// Register a mutable root scanner, tagging it with its own path as the
/// attribution name (`gc/scanner_profile.rs`, #7915). Root-scan cost on
/// promise-heavy workloads is per registered root, so "which registry" is the
/// first question any investigation asks; deriving the name from the
/// registration site keeps the answer from drifting away from the list.
macro_rules! reg_scanner {
    ($scanner:expr_2021 $(,)?) => {
        gc_register_named_mutable_root_scanner(stringify!($scanner), $scanner)
    };
}

macro_rules! reg_budgeted_scanner {
    ($scanner:expr_2021, $step:expr_2021, $state:expr_2021, $source:expr_2021 $(,)?) => {
        gc_register_budgeted_named_mutable_root_scanner_with_source(
            stringify!($scanner),
            $scanner,
            $step,
            $state,
            $source,
        )
    };
}

/// The memoized intrinsic prototype addresses (`array::prototype_addr`) are
/// runtime state, filled by the lazy realm build whenever it first runs. Every
/// heap that can move them must rewrite them: `gc_init` registers this for a
/// program, and a GC test window that starts from an empty scanner registry
/// registers it too (`ScopedRootScannerRegistryGuard`), because the realm
/// build can run inside that window.
pub(crate) fn register_prototype_addr_cache_scanner() {
    reg_scanner!(crate::array::scan_prototype_addr_cache_roots_mut);
    reg_scanner!(crate::agent_ptrs::scan_intrinsic_proto_roots_mut);
}

/// The agent's property atom table (`string::intern`, §3.5) is weak runtime
/// state keyed by atom address: every heap that can move an atom must rewrite
/// its entry, or a data key stops meeting its atom after the move (an
/// object's overflow keys then answer no lookup). `gc_init` registers this
/// for a program, and a GC test window that starts from an empty scanner
/// registry registers it too (`ScopedRootScannerRegistryGuard`).
pub(crate) fn register_property_atom_scanner() {
    reg_scanner!(crate::string::scan_property_atoms);
}

/// The realm's prototypes are born old (I1, `gc::never_move`), and a minor
/// never traces an old object: the young parts of a realm prototype a test
/// window builds (its identity words and key lists) are rooted only by the
/// shape table's scanner. `gc_init` registers it for a program; a test window
/// that starts from an empty scanner registry, builds the realm and runs a
/// minor registers it with this.
#[cfg(test)]
pub(crate) fn register_realm_prototype_scanners_for_tests() {
    reg_scanner!(crate::object::shapes::scan_shape_table_rekey_mut);
}

/// This thread ran [`gc_init`]: it owns a heap and runs its own collections.
pub(crate) fn thread_gc_initialized() -> bool {
    GC_INIT_DONE.try_with(std::cell::Cell::get).unwrap_or(false)
}

pub fn gc_init() {
    // Idempotent per thread: production calls this at startup, and
    // `ensure_gc_initialized` calls it lazily on threads that don't. Latch the
    // flag before any registration so a re-entrant call can't double-register
    // the thread-local scanner list.
    if GC_INIT_DONE.with(|c| c.replace(true)) {
        return;
    }
    // Publish this agent's intrinsic function layouts before any JS birth.
    let _ = crate::state::state();
    crate::perf_clock::init_time_origin();
    #[cfg(not(perry_gc_instruments))]
    instruments::refuse_instrument_knobs_without_instruments();
    crate::entry_contracts::require_check_build_if_requested();
    #[cfg(not(perry_hot_diag))]
    crate::hot_diag::refuse_knobs_without_hot_diag();
    // `PERRY_GC_CENSUS`: remember the main thread and install the SIGUSR2
    // trigger. No-op (one OnceLock read) when the env var is unset.
    census::census_on_gc_init();
    #[cfg(feature = "alloc-census")]
    crate::alloc_census::alloc_census_init();
    crate::arena::alloc_sample::init_from_env();
    reg_budgeted_scanner!(
        scan_runtime_handle_roots_mut,
        scan_runtime_handle_roots_mut_step,
        new_runtime_handle_root_scan_state,
        MutableRootScannerSource::RuntimeHandles,
    );
    // #6951: expression temporaries generated code is holding in SSA registers
    // across a collection point. Same standing as the shadow stack — a precise
    // mutable root that is marked AND rewritten — and, like the shadow stack,
    // load-bearing the moment the conservative native-stack scan is off.
    reg_budgeted_scanner!(
        scan_temp_roots_mut,
        scan_temp_roots_mut_step,
        new_temp_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner,
    );
    reg_scanner!(crate::promise::scan_native_async_completion_roots_mut);
    // Runtime path-module exports and cached initialization errors live in a
    // per-heap Rust registry, so moving GC must mark and rewrite them.
    reg_scanner!(crate::module_require::scan_module_path_roots_mut);
    // #10735: the shared CJS "main module" (`require.main` / Node's
    // `process.mainModule`) is a raw heap pointer cached in a thread-local
    // outside any shadow frame — a moving collection must mark and rewrite
    // it like any other mutable root.
    reg_scanner!(crate::module_require::scan_cjs_main_module_root_mut);
    reg_budgeted_scanner!(
        promise_mutable_root_scanner,
        crate::promise::scan_promise_roots_mut_step,
        crate::promise::new_promise_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner,
    );
    reg_budgeted_scanner!(
        timer_mutable_root_scanner,
        crate::timer::scan_timer_roots_mut_step,
        crate::timer::new_timer_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner,
    );
    // 2026-07-02 audit P0 (ported from be73b4f8d): string-keyed descriptor
    // tables (defineProperty accessors/attrs) and the proxy registry +
    // reflect-metadata store were invisible to GC — values swept/moved under
    // live references, owner keys stale after evacuation.
    // #8067: the descriptor table is weak. Live-object layout scans trace its
    // ordered-keys slot; this scanner only follows existing forwarding records
    // for descriptors and the pointer-keyed slot accelerator after evacuation.
    // The same scanner visits the records' [[Prototype]] identity words
    // (object::shapes_prototype): one registration for every heap word a
    // shape record holds (#12313).
    reg_scanner!(crate::object::shapes::scan_shape_table_rekey_mut);
    // Object/string-valued `err.<prop> = v` user props live as raw bits in
    reg_scanner!(exception_mutable_root_scanner);
    reg_scanner!(async_context_mutable_root_scanner);
    crate::async_hook_slots::register_installed_roots();
    reg_scanner!(shape_cache_mutable_root_scanner);
    reg_scanner!(crate::regex::scan_last_exec_groups_root_mut);
    // #7211: the eight interned `typeof` result strings, and JSON.rawJSON's
    // interned `"rawJSON"` key. Both are thread-local caches of a RAW
    // `StringHeader*` allocated in the nursery and referenced by nothing else,
    // so before this registration the FIRST minor collection sweeps or
    // evacuates them and the cached pointer names abandoned memory forever
    // after. Not a timing-dependent stale register: a permanently wrong cache,
    // which is why `sfw-registry --help` under a
    // `PERRY_GC_MOVING_LOOP_POLLS=1` build failed 10/10 rather than
    // intermittently, and why the from-space reporter blamed
    // `retired_by_minor=#0`.
    reg_scanner!(crate::builtins::arithmetic::scan_typeof_string_roots_mut);
    // #6981: the memoized `Array.prototype` / `Object.prototype` addresses in
    // `array::indexing`. Raw addresses of movable objects — a relocating cycle
    // that does not rewrite them leaves the hole/OOB read fallback comparing a
    // stale address against a forwarding-resolved receiver, which defeats its
    // own self-recursion guard and drives the mutator into unbounded recursion.
    register_prototype_addr_cache_scanner();
    // #6763: inherited-property resolution retains an owner while an accessor
    // or Proxy trap can re-enter after moving GC. Rewrite that temporary
    // identity so malformed prototype cycles remain bounded.
    reg_scanner!(crate::object::prototype_chain::scan_prototype_resolution_stack_roots_mut,);

    reg_scanner!(crate::v8::scan_v8_promise_hook_roots_mut);
    reg_scanner!(transition_cache_mutable_root_scanner);
    reg_scanner!(crate::object::scan_object_cache_roots_mut);
    // bun:ffi (#6562): the cached FFIType enum object.
    reg_scanner!(crate::bun_ffi::scan_bun_ffi_roots_mut);
    // Optional features' scanners, on every thread after the feature's
    // install filled the slot (`feature_hooks`).
    if let Some(scanner) = crate::feature_hooks::NODE_API_ROOT_SCANNER.peek() {
        gc_register_named_mutable_root_scanner(crate::node_api_host::ROOT_SCANNER_NAME, scanner);
    }
    if let Some(scanner) = crate::feature_hooks::WASM_ROOT_SCANNER.peek() {
        gc_register_named_mutable_root_scanner(crate::webassembly::ROOT_SCANNER_NAME, scanner);
    }
    // #4911: a bound node:dgram socket is reachable only from the dgram
    // reactor's registry while its recv thread runs; scan + rewrite it so a GC
    // between ticks doesn't reclaim the object whose `message` handlers fire.
    if let Some(scanner) = crate::feature_hooks::DGRAM_ROOT_SCANNER.peek() {
        gc_register_named_mutable_root_scanner(
            crate::module_hooks::DGRAM_ROOT_SCANNER_NAME,
            scanner,
        );
    }
    // `node:test` runner state (the `mod-node-test` install).
    if let Some(scanner) = crate::feature_hooks::NODE_TEST_ROOT_SCANNER.peek() {
        gc_register_named_mutable_root_scanner(
            crate::node_submodules::NODE_TEST_ROOT_SCANNER_NAME,
            scanner,
        );
    }
    // Unit tests reach the Node-API host without perry's installer: install it
    // with the first initialized thread (which registers its scanner there;
    // later threads take it from the slot above), as a build with the old
    // `node-api-host` feature did for every thread.
    #[cfg(test)]
    crate::feature_hooks::js_runtime_install_node_api_host();
    reg_budgeted_scanner!(
        crate::object::scan_class_side_table_roots_mut,
        crate::object::scan_class_side_table_roots_mut_step,
        crate::object::new_class_side_table_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner,
    );
    // Issue #1813: the dispatch-binding cells (`new.target`, the one-shot
    // static-`this` override, the static private-owner stack) hold a live heap
    // value across a call body. A moving GC triggered from inside that body
    // (e.g. @perryts/mysql Pool.acquire → handshake → nativeScramble under
    // concurrent load, when the implicit-`this` cell still existed) must
    // rewrite them, or the body's next read derefs a relocated value.
    reg_scanner!(crate::object::scan_dispatch_binding_roots_mut);
    // Fresh class evaluations are lexical environments, not merely template
    // class ids. Method dispatch keeps the active evaluation here so private
    // accesses remain exact across `.call`/`.apply`; root and rewrite those
    // class objects while a moving collection runs inside the method body.
    reg_scanner!(crate::object::scan_private_lexical_brand_roots_mut);
    // Connected inspector sessions are retained only by the inspector's
    // thread-local registry while they receive protocol notifications.
    reg_scanner!(crate::node_inspector::scan_inspector_roots_mut);
    // Issue #1790 (epic #1785 class-object dispatch / design #1772): the class
    // static-inheritance side-tables CLASS_PROTOTYPE_OBJECTS and
    // CLASS_PARENT_CLOSURES hold the heap parent (`class Sub extends make(...)`
    // / `extends Context.Tag(..)()`) as a raw `usize` pointer. Root + rewrite
    // them so a parent reachable only through the table survives collection and
    // its address is fixed up after a copying-nursery / evacuation move,
    // keeping `Sub.ast` and inherited static methods resolvable.
    reg_scanner!(crate::object::scan_class_inheritance_roots_mut);
    // #1934: live `child_process.spawn` ChildProcess objects are reachable only
    // from the reactor's registry (the event loop holds no JSValue root for a
    // fire-and-forget spawn). Scan + rewrite them so a GC between ticks doesn't
    // reclaim the object whose `data`/`exit` handlers are still pending.
    reg_scanner!(crate::child_process::reactor::cp_reactor_scan_roots_mut);
    // #6563: live node-pty IPty objects are likewise reachable only from the
    // pty reactor's registry while their onData/onExit handlers are pending.
    #[cfg(any(unix, windows))]
    reg_scanner!(crate::pty::reactor::pty_reactor_scan_roots_mut);
    // #4911: a bound node:dgram socket is reachable only from the dgram
    // reactor's registry while its recv thread runs; scan + rewrite it so a GC
    // between ticks doesn't reclaim the object whose `message` handlers fire.
    reg_scanner!(crate::string::scan_utf16_index_roots_mut);
    // #7564: the per-thread `{ value, done }` / `{ done, value }` keys arrays
    // shared by every iterator result the runtime builds. Nothing else in the
    // heap references them — the result objects that use them are short-lived
    // while the cache outlives them — so without this scanner they would be
    // swept and the next `.next()` would install a freed keys array. It also
    // REWRITES: an evacuating collection moves them like any other array, and
    // the thread-local slot is the only place the new address can be recorded.
    // Same shape as the line above: the shared keys arrays behind
    // `Intl.Segmenter`'s segment records are referenced only by this cache.
    crate::segmenter_hook_roots::register_installed_roots();
    reg_scanner!(small_int_cache_mutable_root_scanner);
    reg_scanner!(concat_memo_mutable_root_scanner);
    // A pinned object is a root: its holder is an external reference the
    // collector cannot see. Found through the block / malloc-registry pin
    // summaries the pin setters maintain (gc/pin.rs, arena/pinned.rs).
    reg_scanner!(pin::scan_pinned_object_roots_mut);
    reg_scanner!(crate::buffer::pool::scan_pool_roots_mut);
    reg_scanner!(crate::string::trim_cache::scan_trim_cache_roots_mut);
    reg_scanner!(crate::builtins::scan_console_log_singleton_roots_mut);
    // #8282/#8294: process EventEmitter listener closures live as raw
    // `*const ClosureHeader` in a TLS map. The scanner existed but was never
    // called, so the table stayed invisible to the collector.
    crate::os_hook_slots::register_installed_roots();
    crate::event_target_hook_slots::register_installed_roots();
    reg_scanner!(crate::weakref::scan_pending_finalization_jobs_roots_mut);
    // #6182: keep the weak-holder registry's stored holder ADDRESSES current
    // across evacuation. Metadata-only (non-rooting) — it rewrites forwarded
    // addresses in rewrite phases and emits nothing during mark, so it never
    // keeps a dead holder alive. Copied-minor liveness/prune is driven by
    // `process_weak_targets_from_registry`; this covers full-cycle currency.
    reg_scanner!(crate::weakref::scan_weak_holders_roots_mut);
    register_property_atom_scanner();
    reg_scanner!(ephemeron::scan_ephemeron_seeds_roots_mut);
    // Issue #841: GC roots for the per-(submodule, export) function
    // singletons + per-submodule namespace stub objects allocated by
    // `node_submodules.rs`. Without this scanner the next GC cycle
    // after first import-binding use would reclaim the singletons
    // (nothing else holds them — they live for the program's lifetime
    // via codegen `getter` calls, not via a user-visible JSValue root).
    reg_scanner!(crate::node_submodules::scan_node_submodule_singleton_roots_mut,);
    // Iter-result scratch slot — the async-step fast path stows the
    // generator's most recent yield value here; it stays live until
    // the step driver reads it back.
    reg_scanner!(crate::promise::scan_iter_result_root_mut);
    // Async-step thunk single-slot cache (build_async_step_thunks).
    reg_scanner!(crate::promise::scan_async_step_thunk_cache_mut);
    // Closure singleton caches. Captured-closure cache keys mirror closure
    // capture heap words, so copied-minor must rewrite them after moving
    // captured young values or future cache hits miss on stale addresses.
    reg_scanner!(crate::closure::scan_singleton_closure_roots_mut);
    // #8393: built-in prototype methods carry per-closure identity metadata
    // keyed by their raw heap address. Copying minor GC moves those closures;
    // keep the weak metadata keys aligned with the forwarded addresses so
    // value-called methods still reach the prototype dispatch tower.
    // Native-module callable export singletons and process stdio stream
    // singletons store heap pointers in TLS caches; keep them live and rewrite
    // them if a copying collection moves their backing allocations.
    reg_scanner!(crate::object::scan_native_callable_export_roots_mut);
    reg_scanner!(crate::object::scan_class_capture_value_roots_mut);
    reg_scanner!(crate::object::scan_class_env_roots_mut);
    reg_scanner!(crate::node_vm::scan_vm_roots_mut);
    // #6559: the dyn-eval interpreter's rooted value stack (environments,
    // temporaries, arguments of in-flight interpreted frames). Mark +
    // REWRITE — interpreter state must survive moving collections triggered
    // from inside interpreted code.
    // Registered unconditionally; it scans once the `dyn-eval` install has
    // connected the interpreter (see `crate::dyn_eval_hooks`).
    crate::dyn_eval_hook_roots::register_installed_roots();
    reg_scanner!(crate::tls::scan_tls_roots_mut);
    reg_scanner!(crate::process::scan_process_finalization_roots_mut);
    reg_scanner!(crate::process::scan_process_module_loader_roots_mut);
    // #7231: the materialize-once `process.*` caches. Each is a thread-local
    // cell holding a NURSERY-allocated object that nothing else refers to —
    // `process.env` / `.permission` / `.report` are getter CALLS, not fields
    // of the `process` object, so the cache is the whole reference graph.
    // `scan_process_finalization_roots_mut` above is the identical idiom and
    // was already registered; these three were an omission, not a design.
    // `CACHED_ENV` is the load-bearing one: `process.env` is touched by nearly
    // every real Node program, and every `process.env.X = v` after the first
    // collection wrote through a dangling pointer.
    reg_scanner!(crate::process::scan_process_env_cache_roots_mut);
    reg_scanner!(crate::process::argv_once::scan_process_argv_roots_mut);
    reg_scanner!(crate::process::scan_permission_cache_roots_mut);
    crate::diagnostic_report_roots::register_installed_roots();
    // #8220: process EventEmitter listener closures are held as raw
    // `*const ClosureHeader` in a TLS `HashMap` — invisible to the precise
    // root map. Without this scanner a copying minor that evacuates a
    // listener closure leaves the raw pointer stale.

    // #7231: the raw `Error` constructor address behind
    // `Error.prepareStackTrace`. The closure is reachable through `globalThis`
    // so it is not swept, but this duplicate lives outside the object graph
    // and goes stale on a move.
    reg_scanner!(crate::object::scan_error_constructor_root_mut);
    // #7231: native callback slots that bypass their rooted sibling
    // structures. `RESIZE_CALLBACK` bypasses the EventEmitter listener array;
    // `FRAME_CALLBACKS` is rooted only transiently by a `RuntimeHandleScope`
    // during registration; `INPUT_HANDLER` holds the `useInput` arrow, which
    // in idiomatic inline form has no other reference at all.
    reg_scanner!(crate::tty::scan_tty_resize_callback_root_mut);
    reg_scanner!(crate::frame::scan_frame_callback_roots_mut);
    reg_scanner!(crate::tui::input::scan_tui_input_handler_root_mut);
    // #7231: three in-flight cells that hold a NaN-boxed heap value across a
    // window in which user code can run. Each is a second copy of a value
    // whose original is rooted elsewhere, or the only copy for the length of
    // the window; both shapes are the #7226 `prev_this` family. Rooting the
    // CELL is the half a scanner can close — the displaced value each
    // save/restore idiom parks in a bare Rust local is noted at each
    // declaration and needs `RuntimeHandleScope` plumbing, not a scanner.
    reg_scanner!(crate::object::scan_current_new_target_root_mut);
    reg_scanner!(crate::object::scan_accessor_receiver_override_root_mut);
    reg_scanner!(crate::object::scan_pending_fetch_signal_root_mut);

    // #6077: keep promises tracked for an unhandled rejection alive + address-
    // stable until reported, so the program-end report is not a stale/UAF read.
    reg_scanner!(crate::promise::scan_unhandled_rejection_roots_mut);

    crate::perf_hook_slots::register_installed_roots();
    if let Some(register) = crate::feature_hooks::FS_REGISTER_ROOTS.peek() {
        register();
    }

    #[cfg(feature = "full")]
    reg_scanner!(crate::plugin::scan_plugin_roots_mut);
    reg_scanner!(crate::geisterhand_registry::scan_geisterhand_roots_mut);
    reg_scanner!(crate::ui_text_registry::scan_ui_text_registry_roots_mut);
    // perry/tui hook + state slot pools — they store raw NaN-boxed
    // value bits but the GC has no other way to know which slots hold
    // heap pointers (arrays/objects/strings stashed via setState /
    // useState / useRef). #679 follow-up: pre-fix, an Enter-press in
    // the perry-code demo stored a freshly-concat'd messages array,
    // the next allocation triggered minor GC, and the array was
    // reclaimed because nothing else held it — `messages.map(…)` on
    // the stale pointer produced an empty render.
    reg_budgeted_scanner!(
        crate::tui::hooks::scan_hook_slot_roots_mut,
        crate::tui::hooks::scan_hook_slot_roots_mut_step,
        crate::tui::hooks::new_hook_slot_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner,
    );
    reg_budgeted_scanner!(
        crate::tui::state::scan_state_slot_roots_mut,
        crate::tui::state::scan_state_slot_roots_mut_step,
        crate::tui::state::new_state_slot_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner,
    );
    #[cfg(feature = "ohos-napi")]
    reg_scanner!(crate::arkts_callbacks::arkts_callbacks_root_scanner_mut);
    // All scanner registration above is shared with host heaps. Their typed
    // allocation callbacks do not use the standalone inline allocator cursor.
    #[cfg(feature = "external-gc")]
    if host_active() {
        return;
    }
    // Establish ThreadHeap before generated code on this thread can read its
    // exported allocator cursor. Worker agents enter through gc_init too.
    crate::arena::js_inline_arena_state();
}

/// #10399: see `js_gc_init`. Default floor for `std::thread` stacks in a
/// compiled program, chosen to leave usable stack after a multi-megabyte
/// static TLS block. Overridable by setting RUST_MIN_STACK in the environment.
fn raise_default_thread_stack_floor() {
    const FLOOR: usize = 32 * 1024 * 1024;
    if std::env::var_os("RUST_MIN_STACK").is_some() {
        return;
    }
    unsafe { std::env::set_var("RUST_MIN_STACK", FLOOR.to_string()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn js_gc_init() {
    unsafe { js_gc_init_with_layouts(&crate::object::class_image::runtime_layout_image()) };
}
/// The image header must be bound before any runtime state / ShapeTable exists.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_gc_init_with_layouts(
    image: *const crate::codegen_abi::PerryLayoutImageV1,
) {
    assert!(!image.is_null(), "null layout image");
    // An embedded run of a program image that already ran ends here.
    crate::agent_state::enter_program_image();

    // #8546: this is the first runtime call of every `main` / `perry_module_init`,
    // on the thread about to run that image's module init — so it is where the
    // thread claims its own class-registry image before any `js_register_class_*`
    // call lands. A host that loads several application images on several
    // threads gets one image per thread; a plain executable gets one.
    crate::object::class_image::enter_current_thread_image();
    crate::object::class_image::bind_layout_image(*image);
    // #10399: raise the floor for every thread this process will spawn, before
    // it spawns one.
    //
    // glibc carves a thread's static TLS block out of the same mapping as its
    // stack. Per-thread module state makes that block large — OpenCode's binary
    // carries 5.79 MB of PT_TLS — so against Rust's 2 MB default a spawned
    // thread has almost no usable stack and faults on its FIRST frame. The TUI
    // died exactly there: `si_addr` equal to `rsp` on instruction +27 of
    // `ensure_stdin_reader`'s closure, a guard-page hit at thread start.
    //
    // `std::thread` reads RUST_MIN_STACK once and caches it, and every
    // `std::thread::spawn` in the runtime and stdlib honors it, so setting it
    // here covers all of them without touching each spawn site. An explicit
    // RUST_MIN_STACK from the environment still wins.
    raise_default_thread_stack_floor();
    // #9402: a compiled program has its own `main` and never runs Rust's
    // `std::rt` startup, so SIGPIPE arrives with its DEFAULT disposition and
    // any truncating consumer (`| head`, `| grep -q`, a closed socket) kills
    // the writer mid-write. Node ignores the signal and surfaces `EPIPE` to
    // the writer instead; do the same before a single byte can be written.
    crate::process_startup::ignore_sigpipe_at_startup();
    // Prime the process wall-clock epoch NOW: it lazily initializes on first
    // read, and the first read is otherwise whatever GC event happens to
    // consult it — which would make the exit-time GC-share denominator start
    // at that event instead of at program start.
    let _ = instruments::wall_us_since_epoch();
    // Parse LLVM stack-map metadata before the first collection. The parser
    // allocates its immutable index once; root scans themselves must remain
    // allocation-free while the collector owns the heap.
    initialize_stack_maps();
    #[cfg(feature = "external-gc")]
    if host_active() {
        // Host installation prepares the linked image before bootstrap. Module
        // initialization re-arms the lazy index, so rebuild now while native
        // allocation is legal: Blink may collect before another Perry poll.
        roots::ensure_stack_maps_built();
    }
    // Windows: opt console stdout/stderr into VT/ANSI escape processing
    // once at program start so runtime-emitted escapes (console.clear, tty
    // cursor ops, color output keyed off isTTY) render instead of printing
    // literally. No-op for piped/redirected streams; a failing
    // SetConsoleMode is ignored — this never fails startup. Idempotent, so
    // a second js_gc_init on another thread is harmless.
    #[cfg(windows)]
    crate::win_console::enable_vt_output();
    // #6882/#7450: macOS decodes mimalloc's default VM tag (100) as
    // `IOAccelerator`, so the whole JS heap renders as GPU-driver memory in
    // vmmap/Instruments/`footprint`. The retag to tag 240 that fixes this
    // cannot live here — mimalloc reserves its 1 GiB arena during Rust's
    // pre-`main` startup and every later allocation just commits pages inside
    // that already-tagged mapping, so a retag at `js_gc_init` time reaches
    // nothing (#7450). It now runs from a `__DATA,__mod_init_func`
    // constructor; this call keeps that constructor in the link and re-applies
    // the option idempotently. See `crate::mimalloc_os_tag`.
    crate::mimalloc_os_tag::ensure_mimalloc_os_tag_applied();
    crate::startup_memory_profile::retain_constructor();
    crate::node_submodules::diagnostics_channel_init_main_thread();
    crate::node_submodules::init_trace_events_runtime();
    gc_init();
    #[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
    crate::value::addr_class::wasm_image_selftest();
    // Optional runtime features install from the program's generated
    // installer (see `crate::feature_hooks`), before any user code runs.
    crate::feature_hooks::run_feature_installer();
}

/// Release external Map/Set/JSON-tape storage owned by the current thread.
///
/// This is intentionally narrower than a general heap teardown: the arena
/// headers remain owned by the arena, while the side-allocation registries own
/// the separately allocated buffers. The operation is idempotent and is called
/// only once no more JavaScript work can run on this thread.
///
/// ★ It is also where the **schedule liveness verdict** is emitted (#7604).
/// Codegen calls this exactly once, at the real process-exit boundary after
/// every exit callback (`codegen/entry.rs`), which is the one point in a
/// compiled program where "what did this run actually exercise" is answerable.
/// See `emit_schedule_liveness_verdict`.
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_release_current_thread_collection_side_allocations() {
    // A UI host that runs `main()` on its UI thread and keeps dispatching
    // callbacks there afterwards (Android) is not exiting: keep the thread's
    // loop and tapes, which those callbacks still use.
    if crate::event_pump::host_keeps_thread_after_main() {
        return;
    }
    crate::json_tape_store::release_current_thread_lazy_tapes();
    // Every process-exit path funnels through here — the generated exit
    // epilogue, `js_process_exit`, and the fatal-path teardown — and perry's own
    // exits call `_exit`, so `atexit` alone would not see them. Print the seeded
    // GC-schedule summary here so a *passing* run still reports how many
    // safepoints the schedule actually saw. Inert (one cached-`Option` load) and
    // once-only when the mode is off.
    schedule::report_exit_summary();
    // turnloop P0: destroy this thread's agent loop and print the
    // `PERRY_LOOP_STATS=1` line on the same all-exits funnel.
    crate::event_pump::shutdown_wait_driver();
    crate::arena::alloc_sample::report("exit");
    diagnostic_hooks::site_report_charges("exit");
    diagnostic_hooks::site_report_primitive_dispatch("exit");
    emit_incremental_liveness_diag();
    emit_schedule_liveness_verdict();
}

/// `PERRY_GC_DIAG=1`: what the INCREMENTAL collector charged this run, whether
/// or not any cycle completed (#7909).
///
/// Every other GC diagnostic is emitted per completed cycle, so a run that
/// starts a budgeted cycle and never finishes it prints nothing at all — the
/// `asyncpipe` shape, where the collector's own output is empty while a third
/// of the leaf profile is collector machinery. `cycle_starts > completions`
/// with a large `steps` is exactly that state, and it is only visible here.
fn emit_incremental_liveness_diag() {
    if !diagnostic_hooks::enabled() {
        return;
    }
    if !crate::native_handle::is_main_thread_or_unrecorded() {
        return;
    }
    static EMITTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if EMITTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let (edges, published, payload_bytes) = crate::object::canonical_keys::canonical_trie_stats();
    let (_, backings, slots, _) = crate::object::canonical_keys::canonical_storage_stats();
    eprintln!(
        "[gc-canonical-trie] edges={edges} published={published} reserved_payload_bytes={payload_bytes} backings={backings} backing_bytes={}",
        slots * 8
    );
    let (reentrant, no_trigger, start_blocked, resume_blocked) = instruments::budgeted_step_skips();
    let (blocked_alloc, blocked_unsafe_zone, blocked_root_lock) =
        instruments::moving_safepoints_blocked_by_other_guards();
    eprintln!(
        "[gc-incremental] cycle_starts={} steps={} completions={} active_at_exit={} \
         mark_barrier_arms={} mark_barrier_armed_us={} \
         skips(reentrant={reentrant} no_trigger={no_trigger} start_blocked={start_blocked} \
         resume_blocked={resume_blocked} nursery_cap_deferred={}) \
         safepoints_blocked_by_budgeted={} \
         safepoints_blocked(in_alloc={blocked_alloc} unsafe_zone={blocked_unsafe_zone} \
         root_lock={blocked_root_lock}) \
         copying_minors={} loop_polls={} poll_arm_events={} \
         poll_armed_at_exit={} forwarded_stub_recoveries={}",
        instruments::incremental_cycle_starts(),
        instruments::incremental_steps(),
        instruments::incremental_completions(),
        policy::gc_budgeted_cycle_active(),
        instruments::mark_barrier_arm_events(),
        instruments::mark_barrier_armed_us(),
        instruments::budgeted_step_nursery_cap_deferrals(),
        instruments::moving_safepoints_blocked_by_budgeted(),
        instruments::copying_minor_cycles(),
        instruments::loop_polls_reached(),
        poll_arm::poll_arm_events(),
        poll_arm::poll_armed_count(),
        mark::forwarded_stub_membership_recoveries(),
    );
    idle_reclaim::emit_diag();
    idle_compact::emit_diag();
    arena_right_size::emit_diag();
    emit_step_bounds_diag();
    emit_gc_time_share_diag();
}

/// `PERRY_GC_DIAG=1`: cumulative mutator-visible collection time and its
/// share of the wall clock — the measurement the concurrent-GC decision
/// gates on. Buckets are reported separately (a forced synchronous full can
/// internally drive budgeted steps, so summing all four may double-count
/// that rare path); `share` sums steps+remarks+minors, the buckets that are
/// disjoint by construction.
fn emit_gc_time_share_diag() {
    let (step_us, remark_us, minor_us, full_us) = instruments::gc_time_totals_us();
    let wall_us = instruments::wall_us_since_epoch().max(1);
    let pause_us = step_us + remark_us + minor_us;
    eprintln!(
        "[gc-time] wall_us={wall_us} step_us={step_us} remark_us={remark_us} minor_us={minor_us} full_sync_us={full_us} share_permille={}",
        pause_us.saturating_mul(1000) / wall_us,
    );
}

/// What the "time-budgeted" collector actually cost, as opposed to what it was
/// asked to cost (#7903).
///
/// `js_gc_step_us` and mutator assist can only consult the clock BETWEEN work
/// units, so a budget is only as good as the largest single unit. These are the
/// measured maxima plus the liveness counters for the sliced weak path:
///
/// * `step_max_us` / `step_max_phase` — longest single sliced budgeted step
///   and the phase it began in (`GcCyclePhase::ffi_code`).
/// * `drain_step_max_us` / `drain_step_max_phase` — longest unbounded step: a
///   phase finished in one go because a synchronous collection (the next
///   minor included) drains the open cycle first.
/// * `start_minor_max_us` — longest minor that opened a budgeted full.
/// * `final_remark_max_us` / `final_remarks` — the deliberately ATOMIC phase,
///   reported separately so a heap-sized pause cannot hide inside the general
///   maximum.
/// * `weak_records` / `weak_max_records_per_step` — FinalizationRegistry
///   records scanned, and the worst single step's share of them. Before #7903
///   one registry was one work unit, so this maximum was the whole registry.
/// * `weak_steps_sliced` — steps that ended PARTWAY THROUGH a registry. **This
///   is the subject-was-live counter**: a run reporting zero has not exercised
///   the sliced path, whatever else it reports. A NONZERO value proves less
///   than it looks — a step can end mid-registry at the entry park, before any
///   record is scanned — so pair it with `weak_max_records_per_step`, which is
///   what actually distinguishes a sliced array from a swallowed one.
/// * `weak_registry_restarts` / `weak_registry_atomic_finishes` — cursors
///   invalidated by mutator restructuring, and the bounded fallback taken when
///   one registry exhausted its restart budget.
fn emit_step_bounds_diag() {
    eprintln!(
        "[gc-step-bounds] step_max_us={} step_max_phase={} drain_step_max_us={} \
         drain_step_max_phase={} start_minor_max_us={} snapshot_max_us={} \
         final_remark_max_us={} final_remarks={} \
         weak_records={} weak_max_records_per_step={} weak_steps_sliced={} \
         weak_registry_restarts={} weak_registry_atomic_finishes={}",
        instruments::step_max_us(),
        instruments::step_max_phase(),
        instruments::drain_step_max_us(),
        instruments::drain_step_max_phase(),
        instruments::start_minor_max_us(),
        instruments::snapshot_max_us(),
        instruments::final_remark_max_us(),
        instruments::final_remark_count(),
        instruments::weak_records_scanned(),
        instruments::weak_max_records_per_step(),
        instruments::weak_steps_sliced(),
        instruments::weak_registry_restarts(),
        instruments::weak_registry_atomic_finishes(),
    );
}

/// Print what the rate-1 schedule endpoint actually did, and **fail the
/// process** when the answer is "nothing" (#7604).
///
/// This is the "assert the subject was live" rule turned on the instrument
/// itself. A rate-1 run that forced zero collections, or whose every forced
/// collection was escalated to a non-moving full mark-sweep, has exercised
/// nothing — and before #7604 it exited 0 and looked exactly like a run that
/// had. That is the fourth way a gate cannot fail, applied to a debug knob
/// whose entire purpose is to make a class of bug reproducible.
///
/// Exiting non-zero rather than warning is deliberate. The schedule is never on
/// in production — the whole knob is debug-only, off by default, and set by
/// hand or by a CI stress arm. In both of those contexts a vacuous run is a
/// result the operator must not be allowed to read as a pass. Sub-endpoint
/// rates get no verdict (a sparse sample legitimately forcing nothing is not a
/// broken instrument); their liveness counters are in the exit-summary line
/// above.
///
/// Known limitation, stated rather than hidden: `process.exit()` terminates via
/// `libc::_exit` and never reaches this boundary, so a run that ends that way
/// gets no verdict. An uncaught throw is the same. Both already bypass every
/// other exit callback.
fn emit_schedule_liveness_verdict() {
    // Same discipline as `report_exit_summary`, for the same reason: every
    // thread routes through the teardown funnel, the counters are
    // process-global, and a worker tearing down first would judge — and at
    // rate 1 `exit(70)` on — counts that are not yet final. Main-thread-only
    // (via the TLS-free OS-id compare) and once-only.
    if !crate::native_handle::is_main_thread_or_unrecorded() {
        return;
    }
    static VERDICT_EMITTED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    if VERDICT_EMITTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    match schedule_liveness_report() {
        None => {}
        Some(Ok(summary)) => eprintln!("{summary}"),
        Some(Err(complaint)) => {
            eprintln!("{complaint}");
            std::process::exit(70);
        }
    }
}

/// #5093 semantics as a **pure** function of the raw value, so both directions
/// can be pinned by a test without touching the process environment (the live
/// readers cache in a `OnceLock`; a test that called `set_var` would be at the
/// mercy of which test ran first, and `set_var` is process-wide — see the
/// `knob_overrides` note above for what that cost us once already).
///
/// True for `1`/`true`/`on`/`yes` (case-insensitive, surrounding whitespace
/// ignored). False for unset, `0`/`false`/`off`/`no`, the empty string, **and
/// anything unrecognised** — a typo must not silently arm an instrument.
///
/// #7991: this is the single definition of "boolean-ish GC knob". Every GC knob
/// that is a boolean must route through it. `scripts/check_gc_env_knobs.py`
/// enforces that by rejecting presence-only reads (`var_os(..).is_some()`) of
/// GC-family names in production code.
pub(crate) fn env_flag_from_value(raw: Option<&str>) -> bool {
    match raw {
        Some(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        ),
        None => false,
    }
}

/// #5093: parse a boolean-ish env var by value (not mere presence).
/// See [`env_flag_from_value`] for the exact contract.
pub(crate) fn env_flag_enabled(name: &str) -> bool {
    env_flag_from_value(std::env::var(name).ok().as_deref())
}

/// The mirror of [`env_flag_from_value`] for a **default-ON kill switch**:
/// the feature is ON for unset, for the empty string, and for anything
/// unrecognised; OFF only for an explicit `0`/`off`/`false`/`no`
/// (case-insensitive, surrounding whitespace ignored).
///
/// This is deliberately **not** `!env_flag_from_value(..)`. Both helpers fail
/// toward their knob's documented default, which is the opposite direction in
/// each case: a typo must neither arm an instrument that is off by default nor
/// disable a collector feature that ships on.
pub(crate) fn env_default_on_from_value(raw: Option<&str>) -> bool {
    match raw {
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        ),
        None => true,
    }
}

/// Read a default-ON kill switch from the environment.
/// See [`env_default_on_from_value`] for the exact contract.
pub(crate) fn env_default_on_enabled(name: &str) -> bool {
    env_default_on_from_value(std::env::var(name).ok().as_deref())
}

/// FFI: get GC stats
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_stats(
    out_collections: *mut u64,
    out_freed: *mut u64,
    out_pause_us: *mut u64,
) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    crate::snap_census::clock_input("clock.gc_stats", 0);
    GC_STATS.with(|stats| {
        let stats = stats.borrow();
        unsafe {
            if !out_collections.is_null() {
                *out_collections = stats.collection_count;
            }
            if !out_freed.is_null() {
                *out_freed = stats.total_freed_bytes;
            }
            if !out_pause_us.is_null() {
                *out_pause_us = stats.last_pause_us;
            }
        }
    });
}

/// FFI: always-on pause observability (#6187, 2026-07-09 audit). Fills the
/// max pause since thread start, the max and mean over the recent-pause
/// ring (`GC_RECENT_PAUSE_WINDOW` samples), and how many samples the ring
/// currently holds. Cheap enough for a UI frame scheduler to poll per tick.
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_pause_stats(
    out_max_us: *mut u64,
    out_recent_max_us: *mut u64,
    out_recent_avg_us: *mut u64,
    out_recent_count: *mut u64,
) {
    GC_STATS.with(
        #[inline(never)]
        |stats| {
            let stats = stats.borrow();
            let n = stats.recent_len as usize;
            let window = &stats.recent_pauses_us[..n.min(GC_RECENT_PAUSE_WINDOW)];
            let recent_max = window.iter().copied().max().unwrap_or(0);
            let recent_avg = if window.is_empty() {
                0
            } else {
                window.iter().copied().sum::<u64>() / window.len() as u64
            };
            unsafe {
                if !out_max_us.is_null() {
                    *out_max_us = stats.max_pause_us;
                }
                if !out_recent_max_us.is_null() {
                    *out_recent_max_us = recent_max;
                }
                if !out_recent_avg_us.is_null() {
                    *out_recent_avg_us = recent_avg;
                }
                if !out_recent_count.is_null() {
                    *out_recent_count = n as u64;
                }
            }
        },
    );
}

/// Stamp a freshly built, runtime-owned keys array as copy-on-write shared.
///
/// The `*mut GcHeader` cast lives HERE, in `gc/`, rather than at the call site.
/// `scripts/addr_class_inventory.py` refuses a bare `as *mut GcHeader` outside
/// `gc/` and `value/addr_class.rs`, and every one of the ~126 grandfathered
/// entries in `scripts/addr_class_allowlist.txt` carries the same promise —
/// "migrate to a helper in a follow-up". This is that helper for the one thing
/// those call sites actually do: set a flag.
///
/// `addr_class::try_read_gc_header` cannot serve them, and that is not an
/// oversight — it returns `&'static GcHeader`, a SHARED reference, precisely so
/// that a probe of an untrusted address can never write through it. A flag
/// write needs `*mut`, so it needs a separate, narrower entry point with a
/// stronger precondition, which is what this is.
///
/// # Safety
/// `user_ptr` must be the user pointer of a live GC object this thread has just
/// allocated — never an address decoded from a NaN-box payload. That is the
/// same discipline the arena walkers are allowlisted under: an address obtained
/// from allocation or block iteration cannot be in the handle band, so there is
/// nothing for `try_read_gc_header`'s band check to reject.
#[inline]
pub(crate) unsafe fn mark_shape_shared(user_ptr: *mut u8) {
    let header = layout::header_from_user_ptr(user_ptr);
    (*header).gc_flags |= GC_FLAG_SHAPE_SHARED;
}

/// Return the header for a user pointer whose GC provenance was already
/// established by the caller. Keeping the layout cast inside `gc` makes that
/// proof explicit at hot runtime call sites without repeating address-map
/// classification during a callback-free operation.
///
/// # Safety
/// `user_ptr` must point at the live payload of a Perry GC allocation, or at a
/// payload [`host_owns_payload`] accepts: host allocations carry the same
/// `GcHeader` prefix.
#[inline(always)]
pub(crate) unsafe fn header_from_trusted_user_ptr(user_ptr: *const u8) -> *const GcHeader {
    layout::header_from_user_ptr(user_ptr)
}

#[cfg(test)]
mod tests;

/// Crate-wide handle on the GC test-isolation lock — see
/// `tests::support::copying_nursery_isolation_lock`. Any test OUTSIDE the gc
/// module that populates-then-asserts a process-global side table (e.g.
/// `CLOSURE_PROPS`) must hold this, or the gc test guards' global state reset
/// on a parallel test thread can wipe its entries mid-test.
#[cfg(test)]
pub(crate) use tests::support::global_side_table_test_lock;
#[cfg(test)]
pub(crate) use tests::support::{
    register_runtime_handle_root_scanner_for_tests, CopyingNurseryTestGuard,
    GcTriggerThresholdTestGuard,
};

#[cfg(test)]
pub(crate) fn test_external_side_live_bytes() -> usize {
    policy::external_side_live_bytes()
}

mod ephemeron;
pub(crate) use ephemeron::weak_collection_store_barrier;

/// Shared startup for standalone Rust fixtures, which have no emitted main.
/// Run before a fixture allocates JS objects or enters a destructive GC window.
#[doc(hidden)]
pub fn initialize_runtime_fixture() {
    std::thread_local! {
        static FIXTURE_BORN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    // Idempotent per thread, like gc_init: the birth allocates, and a test
    // thread reaches it from its first allocation as well as from the fixture.
    // The latch is taken first so the allocations of the birth do not re-enter.
    if FIXTURE_BORN.with(|c| c.replace(true)) {
        return;
    }
    gc_init();
    crate::object::static_shapes::js_shape_run_static_seed();
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GC_INIT_WITH_LAYOUTS: unsafe extern "C" fn(
    *const crate::codegen_abi::PerryLayoutImageV1,
) = js_gc_init_with_layouts;

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) use roots::for_each_global_root_slot;

/// LIFE I1: the synchronous full cycle the lifetime measurement runs at the
/// end of a turn that has old samples (`wpfacts_check/life_measure.rs`).
#[cfg(perry_gc_instruments)]
pub(crate) fn life_collect_full() {
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) use layout_slot_visit::visit_traced_slots;

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) use roots::census_visit_roots;
