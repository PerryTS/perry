use super::super::heap_budget::gc_trigger_headroom_floor_bytes;
use super::super::*;
use super::support::*;

fn reset_old_reclaim_pressure() {
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
}

fn live_test_string(bytes: &'static [u8]) -> usize {
    crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32) as usize
}

fn make_arena_pressure(trigger_guard: &GcTriggerThresholdTestGuard, live_bytes: &'static [u8]) {
    let live = live_test_string(live_bytes);
    js_shadow_slot_set(0, string_bits(live));
    for _ in 0..6_000 {
        let _ = young_leaf();
    }
    trigger_guard.make_arena_trigger_due();
}

struct SuppressGcGuard;

impl SuppressGcGuard {
    fn enter() -> Self {
        gc_suppress();
        Self
    }
}

impl Drop for SuppressGcGuard {
    fn drop(&mut self) {
        gc_unsuppress();
    }
}

struct UnsafeZoneGuard;

impl UnsafeZoneGuard {
    fn enter() -> Self {
        js_gc_enter_unsafe_zone();
        Self
    }
}

impl Drop for UnsafeZoneGuard {
    fn drop(&mut self) {
        js_gc_exit_unsafe_zone();
    }
}

struct RootLockGuard;

impl RootLockGuard {
    fn enter() -> Self {
        super::super::roots::enter_gc_root_lock();
        Self
    }
}

impl Drop for RootLockGuard {
    fn drop(&mut self) {
        super::super::roots::exit_gc_root_lock();
    }
}

#[test]
fn no_pressure_runtime_safepoint_reports_idle_without_starting_cycle() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();

    let before = gc_collection_count();
    let result = gc_runtime_safepoint();

    assert_eq!(result.status, JS_GC_STEP_STATUS_IDLE);
    assert_eq!(result.active, 0);
    assert_eq!(result.completed, 0);
    assert_eq!(gc_collection_count(), before);
}

#[test]
fn unsafe_suppressed_and_root_locked_safepoints_skip_without_collecting() {
    let _legacy = policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();

    make_arena_pressure(&trigger_guard, b"host_safepoint_unsafe_live");
    let before = gc_collection_count();
    {
        let _unsafe_zone = UnsafeZoneGuard::enter();
        let result = gc_runtime_safepoint();
        assert_eq!(result.status, JS_GC_STEP_STATUS_SKIPPED);
        assert_eq!(result.active, 0);
        assert_eq!(gc_collection_count(), before);
    }

    {
        let _suppressed = SuppressGcGuard::enter();
        let result = gc_runtime_safepoint();
        assert_eq!(result.status, JS_GC_STEP_STATUS_SKIPPED);
        assert_eq!(result.active, 0);
        assert_eq!(gc_collection_count(), before);
    }

    {
        let _root_lock = RootLockGuard::enter();
        let result = gc_runtime_safepoint();
        assert_eq!(result.status, JS_GC_STEP_STATUS_SKIPPED);
        assert_eq!(result.active, 0);
        assert_eq!(gc_collection_count(), before);
    }
}

// ── #11736: the re-arm point must not depend on which collector ran ─────────

/// A rooted young string, garbage around it, and a nursery cap that is due.
fn young_pressure() -> usize {
    let live = live_test_string(b"live across a deferred young collection");
    js_shadow_slot_set(0, string_bits(live));
    for _ in 0..6_000 {
        let _ = young_leaf();
    }
    policy::set_safepoint_pending(false);
    live
}

fn assert_collected_once(before: u64, live: usize, dead: usize, at: &str) {
    assert_eq!(gc_collection_count(), before + 1, "{at}: one collection");
    assert!(collection_reached(live), "{at}: the rooted string");
    assert_eq!(cell_generation(dead), None, "{at}: the garbage");
    assert_eq!(js_shadow_slot_get(0), string_bits(live));
}

/// A host safepoint has no precise roots to offer the nursery cap: it arms the
/// next precise safepoint and collects nothing. Red control: drop the
/// `defer_nursery_cap_to_precise_safepoint()` call of `gc_budgeted_start_or_step`.
#[test]
fn a_host_safepoint_hands_the_nursery_cap_to_the_next_precise_safepoint() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _pacing = policy::force_moving_gc_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    reset_old_reclaim_pressure();
    let live = young_pressure();
    let dead = young_leaf();
    let _cap = policy::ScavengeNurseryCapTestGuard::due_at_bytes(1);
    let before = gc_collection_count();
    let deferrals = instruments::budgeted_step_nursery_cap_deferrals();

    assert_eq!(gc_runtime_safepoint().status, JS_GC_STEP_STATUS_IDLE);
    assert_eq!(gc_collection_count(), before);
    assert!(!gc_budgeted_cycle_active());
    assert!(instruments::budgeted_step_nursery_cap_deferrals() > deferrals);
    assert!(GC_SAFEPOINT_PENDING.with(|pending| pending.get()));

    assert!(gc_safepoint_moving_minor());
    assert_collected_once(before, live, dead, "precise safepoint");
    assert!(!GC_SAFEPOINT_PENDING.with(|pending| pending.get()));
}

/// Both pumps of the event loop end at a boundary that collects what is due,
/// also when no callback was queued. Red control: drop the
/// `finish_gc_boundary()` call of the matching path in `run_microtasks`.
#[test]
fn every_microtask_pump_collects_at_its_boundary() {
    let pumps: [(&str, extern "C" fn() -> i32); 2] = [
        (
            "event loop, nothing queued",
            crate::promise::js_promise_run_microtasks_event_loop,
        ),
        ("full pump", crate::promise::js_promise_run_microtasks),
    ];
    for (name, pump) in pumps {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _pacing = policy::force_moving_gc_pacing();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_old_reclaim_pressure();
        assert!(crate::promise::microtasks::empty_checkpoint_eligible_for_test());
        let live = young_pressure();
        let dead = young_leaf();
        let _cap = policy::ScavengeNurseryCapTestGuard::due_at_bytes(1);
        let before = gc_collection_count();
        assert_eq!(pump(), 0, "{name}: no callback ran");
        assert_collected_once(before, live, dead, name);
    }
}

/// The stdlib pump runs below native frames, so it only arms the precise
/// safepoint; the microtask pump that follows it in the loop collects. Red
/// control: drop the `gc_runtime_safepoint_poll()` call of `js_run_stdlib_pump`.
#[test]
fn the_stdlib_pump_arms_the_safepoint_for_the_next_boundary() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _pacing = policy::force_moving_gc_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    reset_old_reclaim_pressure();
    let live = young_pressure();
    let dead = young_leaf();
    let _cap = policy::ScavengeNurseryCapTestGuard::due_at_bytes(1);
    let before = gc_collection_count();

    crate::stdlib_pump::js_run_stdlib_pump();
    assert_eq!(gc_collection_count(), before);
    assert!(GC_SAFEPOINT_PENDING.with(|pending| pending.get()));

    crate::promise::js_promise_run_microtasks_event_loop();
    assert_collected_once(before, live, dead, "the boundary after the pump");
}
