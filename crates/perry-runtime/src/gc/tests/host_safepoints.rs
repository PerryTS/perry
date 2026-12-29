use super::super::heap_budget::{
    gc_trigger_absolute_ceiling_bytes, gc_trigger_headroom_floor_bytes,
};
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

fn complete_host_safepoint_cycle() -> JsGcStepResult {
    for _ in 0..500_000 {
        let result = gc_runtime_safepoint();
        match result.status {
            JS_GC_STEP_STATUS_ACTIVE => continue,
            JS_GC_STEP_STATUS_COMPLETED => return result,
            other => panic!("host safepoint cycle stopped before completion: status {other}"),
        }
    }
    panic!("host safepoint cycle did not complete within step limit");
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
fn js_gc_safepoint_null_and_output_pointer_are_safe() {
    let _legacy = policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();

    assert_eq!(
        js_gc_safepoint(std::ptr::null_mut()),
        JS_GC_STEP_STATUS_IDLE
    );

    make_arena_pressure(&trigger_guard, b"host_safepoint_ffi_live");
    let mut result = JsGcStepResult::default();
    let status = js_gc_safepoint(&mut result);

    assert_eq!(status, result.status);
    assert_eq!(result.status, JS_GC_STEP_STATUS_ACTIVE);
    assert_eq!(result.active, 1);
    assert_eq!(result.completed, 0);
    assert!(result.arena_debt_bytes > 0);
    assert_eq!(result.trigger_kind, GcTriggerKind::ArenaBytes.ffi_code());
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

/// Which collector discharges the arena trigger in the parity fixture.
#[derive(Clone, Copy, Debug)]
enum Discharge {
    /// Host safepoints drive a budgeted, non-moving minor to completion.
    Budgeted,
    /// The precise safepoint runs a copying (moving) minor.
    Moving,
}

/// What a discharge leaves behind for the pacer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rearm {
    arena_total: usize,
    next_trigger: usize,
    step: usize,
}

/// Allocate unrooted garbage until the arena has grown by `blocks` blocks.
fn grow_eden_with_garbage(blocks: usize) {
    let target = crate::arena::arena_total_bytes() + blocks * crate::arena::BLOCK_SIZE;
    while crate::arena::arena_total_bytes() < target {
        let _ = young_leaf();
    }
}

/// Bytes of Eden that are mapped (tombstoned slots excluded).
fn eden_mapped_bytes() -> usize {
    crate::arena::ARENA.with(|arena| unsafe {
        (*arena.get())
            .blocks
            .iter()
            .filter(|block| !block.data.is_null())
            .map(|block| block.size)
            .sum()
    })
}

/// Allocate unrooted garbage until the young generation holds `bytes`.
fn fill_young_with_garbage(bytes: usize) {
    while crate::arena::copying_from_space_in_use_bytes() < bytes {
        let _ = young_leaf();
    }
}

fn run_moving_minor(trigger_guard: &GcTriggerThresholdTestGuard) {
    trigger_guard.make_arena_trigger_due();
    let collections = gc_collection_count();
    let copying = super::super::instruments::copying_minor_cycles();
    assert!(super::super::gc_safepoint_moving_minor());
    // ★ Live subject: a moving minor really ran.
    assert_eq!(gc_collection_count(), collections + 1);
    assert!(super::super::instruments::copying_minor_cycles() > copying);
}

/// The TypeScript sequence from #11736, on a fresh thread: Eden holds blocks
/// that a non-moving collection has already found empty once, the whole-arena
/// trigger goes due without the mutator touching them, and `discharge` takes it.
fn rearm_after_idle_eden(discharge: Discharge) -> (Rearm, usize) {
    std::thread::spawn(move || {
        let _guard = CopyingNurseryTestGuard::new(1);
        let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        reset_old_reclaim_pressure();

        // Ten blocks of garbage, then a non-moving minor: it resets the dead
        // blocks outside its keep window and counts each of them idle once.
        grow_eden_with_garbage(10);
        trigger_guard.make_arena_trigger_due();
        let _ = {
            let _legacy = policy::force_legacy_gc_pacing();
            complete_host_safepoint_cycle()
        };
        let before = crate::arena::arena_total_bytes();

        // A small heap re-arms at the absolute ceiling whatever its total, which
        // would hide the very difference this measures. The floor step keeps
        // the re-arm at `total + step`, where the total shows.
        GC_STEP_BYTES.with(|s| s.set(gc_trigger_headroom_floor_bytes()));
        trigger_guard.make_arena_trigger_due();
        // ★ Live subject: the trigger is due, and nothing in Eden was touched.
        assert!(before >= super::super::policy::next_arena_trigger_base());
        let collections = gc_collection_count();
        match discharge {
            Discharge::Budgeted => {
                let _legacy = policy::force_legacy_gc_pacing();
                let completed = complete_host_safepoint_cycle();
                assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
                assert_eq!(gc_collection_count(), collections + 1);
            }
            Discharge::Moving => run_moving_minor(&trigger_guard),
        }
        let rearm = Rearm {
            arena_total: crate::arena::arena_total_bytes(),
            next_trigger: GC_NEXT_TRIGGER_BYTES.with(|t| t.get()),
            step: GC_STEP_BYTES.with(|s| s.get()),
        };
        (rearm, before)
    })
    .join()
    .unwrap()
}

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
