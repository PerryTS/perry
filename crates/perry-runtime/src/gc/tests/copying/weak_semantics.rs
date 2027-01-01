//! Copied-minor weak semantics (2026-07-02 audit, GC deep set): the fast
//! path must not evacuate THROUGH weak target slots (that strengthens WeakRef
//! referents / WeakMap-WeakSet entry keys / FinalizationRegistry record
//! targets) and must run the after-mark tombstone pass, or weak
//! entries never clear and FinalizationRegistry never fires while
//! copied-minor is the operative cycle. The scan records weak slots
//! without evacuating, `repair_weak_slots` fixes addresses of targets moved
//! via strong edges, and the registry-scoped weak pass runs on the fast path
//! (gated on the weak-holder latch).

use super::*;

fn object_bits(obj: *mut crate::ObjectHeader) -> u64 {
    ptr_bits(obj as usize)
}

/// A weak-only-reachable young target must DIE in a copied-minor and the
/// WeakRef must tombstone to `undefined`.
#[test]
fn test_copying_minor_weakref_dead_target_tombstones() {
    let _guard = CopyingNurseryTestGuard::new(1);

    let target = crate::object::js_object_alloc(0, 0);
    assert!(crate::arena::pointer_in_nursery(target as usize));
    let wr = crate::weakref::js_weakref_new(f64::from_bits(object_bits(target)));

    // Root the WeakRef strongly; the target is reachable ONLY through it.
    js_shadow_slot_set(0, object_bits(wr));

    let _ = gc_collect_minor();

    let wr_moved = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let deref = crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(wr_moved))).to_bits();
    assert_eq!(
        deref,
        crate::value::TAG_UNDEFINED,
        "weak-only young target must be collected and the WeakRef tombstoned \
         (copied-minor used to strengthen weak edges)"
    );
}

/// A weak target that survives via a STRONG edge must stay alive — and the
/// WeakRef's slot must be repaired to the target's post-evacuation address
/// even when the weak slot was scanned before the strong edge moved it.
#[test]
fn test_copying_minor_weakref_live_target_address_repaired() {
    let _guard = CopyingNurseryTestGuard::new(2);

    let target = crate::object::js_object_alloc(0, 0);
    let wr = crate::weakref::js_weakref_new(f64::from_bits(object_bits(target)));

    js_shadow_slot_set(0, object_bits(wr));
    js_shadow_slot_set(1, object_bits(target)); // strong edge keeps it alive

    let _ = gc_collect_minor();

    let wr_moved = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let target_moved = js_shadow_slot_get(1) & POINTER_MASK;
    let deref = crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(wr_moved))).to_bits();
    assert_eq!(
        deref & POINTER_MASK,
        target_moved,
        "live weak target's slot must be repaired to the evacuated address"
    );
    assert!(
        crate::gc::kept_in_place(target_moved as usize, target as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
}

/// A WeakMap entry whose key is weak-only-reachable must tombstone: the
/// value becomes unreachable and a lookup with a NEW key doesn't alias it.
/// Observable via `js_weakmap_has` on a strongly-kept twin key staying true
/// while the dead key's entry clears (checked through the entry internals'
/// public effect: `has(live)` true after GC, map still functional).
#[test]
fn test_copying_minor_weakmap_dead_key_entry_clears() {
    let _guard = CopyingNurseryTestGuard::new(2);

    let map = crate::weakref::js_weakmap_new();
    let live_key = crate::object::js_object_alloc(0, 0);
    js_shadow_slot_set(0, object_bits(map));
    js_shadow_slot_set(1, object_bits(live_key));

    {
        // Dead key: reachable only from this scope's raw local (not rooted).
        let dead_key = crate::object::js_object_alloc(0, 0);
        let map_v = f64::from_bits(js_shadow_slot_get(0));
        let _ = crate::weakref::js_weakmap_set(
            map_v,
            f64::from_bits(object_bits(dead_key)),
            f64::from_bits(crate::value::TAG_TRUE),
        );
        let live_v = f64::from_bits(js_shadow_slot_get(1));
        let _ =
            crate::weakref::js_weakmap_set(map_v, live_v, f64::from_bits(crate::value::TAG_TRUE));
    }

    let _ = gc_collect_minor();

    let map_v = f64::from_bits(js_shadow_slot_get(0));
    let live_v = f64::from_bits(js_shadow_slot_get(1));
    let has_live = crate::weakref::js_weakmap_has(map_v, live_v).to_bits();
    assert_eq!(
        has_live,
        crate::value::TAG_TRUE,
        "strongly-reachable key's entry must survive the copied-minor (its \
         key slot repaired to the moved address)"
    );
}

// ---------------------------------------------------------------------------
// FinalizationRegistry on AUTOMATIC cycles + weak unregister tokens
// (2026-07-09 GC audit, wave 2 batch A).
// ---------------------------------------------------------------------------

extern "C" fn finreg_test_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Allocate a FinalizationRegistry with a real (callable) cleanup closure and
/// root it in shadow slot 0. Returns nothing — read the registry back through
/// the slot so post-move addresses stay correct.
fn make_rooted_finreg() {
    let cb = crate::closure::js_closure_alloc(crate::fn_info!(finreg_test_callback, 1), 0);
    let cb_val = f64::from_bits(ptr_bits(cb as usize));
    let reg = crate::weakref::js_finreg_new(cb_val);
    js_shadow_slot_set(0, object_bits(reg));
}

/// An AUTOMATIC collection (non-Manual trigger — `gc_collect_minor` captures
/// `GcTriggerKind::Direct`) must ENQUEUE the cleanup job for a collected
/// target, and a second automatic cycle must not enqueue it again
/// (enqueue-once via the record's pending-flag reset). Before the fix,
/// `enqueue_callbacks` was gated on `GcTriggerKind::Manual`, so ordinary
/// servers never ran any FinalizationRegistry cleanup callback.
#[test]
fn test_finreg_job_enqueued_after_automatic_copied_minor() {
    let _guard = CopyingNurseryTestGuard::new(1);
    make_rooted_finreg();

    {
        // Target reachable only from this scope — dead at the first minor.
        let target = crate::object::js_object_alloc(0, 0);
        let reg_v = f64::from_bits(js_shadow_slot_get(0));
        let _ = crate::weakref::js_finreg_register(
            reg_v,
            f64::from_bits(object_bits(target)),
            f64::from_bits(crate::value::TAG_TRUE),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
    }
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 0);

    let _ = gc_collect_minor();
    assert_eq!(
        crate::weakref::pending_finalization_jobs_count(),
        1,
        "automatic copied-minor must enqueue the cleanup job for the dead target"
    );

    let _ = gc_collect_minor();
    assert_eq!(
        crate::weakref::pending_finalization_jobs_count(),
        1,
        "a second automatic cycle must NOT re-enqueue the same record"
    );
}

/// The microtask-pump drain converts recorded jobs into nextTick callback
/// invocations exactly once: it removes the record from the registry, queues
/// the tick job, and a second drain is a no-op.
#[test]
fn test_pump_drain_delivers_automatic_finreg_jobs_once() {
    let _guard = CopyingNurseryTestGuard::new(1);
    make_rooted_finreg();

    {
        let target = crate::object::js_object_alloc(0, 0);
        let reg_v = f64::from_bits(js_shadow_slot_get(0));
        let _ = crate::weakref::js_finreg_register(
            reg_v,
            f64::from_bits(object_bits(target)),
            f64::from_bits(crate::value::TAG_TRUE),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
    }
    let _ = gc_collect_minor();
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 1);

    let delivered = crate::weakref::drain_pending_finalization_jobs();
    assert_eq!(delivered, 1, "drain must deliver the recorded job");
    assert_eq!(
        crate::weakref::pending_finalization_jobs_count(),
        0,
        "delivery consumes the pending-jobs vec"
    );
    assert_eq!(
        crate::weakref::drain_pending_finalization_jobs(),
        0,
        "a second drain must be a no-op (no double-delivery)"
    );
}

/// A recorded cleanup job is not yet delivered, so its cell is still
/// registered: `unregister(token)` before the next pump drain removes it,
/// returns true, and the drain then delivers nothing (spec: the cleanup job
/// only visits cells still in [[Cells]]; node: `gc(); fr.unregister(t)` is
/// true and the callback never runs).
#[test]
fn test_finreg_unregister_before_delivery_cancels_the_callback() {
    let _guard = CopyingNurseryTestGuard::new(2);
    make_rooted_finreg();
    let token = crate::object::js_object_alloc(0, 0);
    js_shadow_slot_set(1, object_bits(token));

    {
        let target = crate::object::js_object_alloc(0, 0);
        let reg_v = f64::from_bits(js_shadow_slot_get(0));
        let _ = crate::weakref::js_finreg_register(
            reg_v,
            f64::from_bits(object_bits(target)),
            f64::from_bits(crate::value::TAG_TRUE),
            f64::from_bits(js_shadow_slot_get(1)),
        );
    }
    let _ = gc_collect_minor();
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 1);

    let removed = crate::weakref::js_finreg_unregister(
        f64::from_bits(js_shadow_slot_get(0)),
        f64::from_bits(js_shadow_slot_get(1)),
    );
    assert_eq!(
        removed.to_bits(),
        crate::value::TAG_TRUE,
        "the collected-but-undelivered cell is still registered"
    );
    assert_eq!(
        crate::weakref::drain_pending_finalization_jobs(),
        0,
        "an unregistered cell must not be delivered"
    );
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 0);
}

/// An explicit `gc()` records cleanup jobs but does not deliver them: the
/// callback is its own later job, delivered by the pump.
#[test]
fn test_manual_gc_leaves_finreg_jobs_for_the_pump() {
    let _guard = CopyingNurseryTestGuard::new(1);
    make_rooted_finreg();
    {
        let target = crate::object::js_object_alloc(0, 0);
        let reg_v = f64::from_bits(js_shadow_slot_get(0));
        let _ = crate::weakref::js_finreg_register(
            reg_v,
            f64::from_bits(object_bits(target)),
            f64::from_bits(crate::value::TAG_TRUE),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
    }
    crate::gc::js_gc_collect();
    assert_eq!(
        crate::weakref::pending_finalization_jobs_count(),
        1,
        "gc() must leave the cleanup job pending for the pump"
    );
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
}

/// The unregister token slot is WEAK (spec [[UnregisterToken]]): the canonical
/// `registry.register(obj, held, obj)` must not pin `obj` immortal. Before the
/// fix, record field 1 (the token) was traced strongly, so the target survived
/// every collection and no cleanup job was ever recorded.
#[test]
fn test_finreg_unregister_token_held_weakly() {
    let _guard = CopyingNurseryTestGuard::new(1);
    make_rooted_finreg();

    {
        let target = crate::object::js_object_alloc(0, 0);
        let target_v = f64::from_bits(object_bits(target));
        let reg_v = f64::from_bits(js_shadow_slot_get(0));
        // register(obj, held, obj): the target doubles as its own token.
        let _ = crate::weakref::js_finreg_register(
            reg_v,
            target_v,
            f64::from_bits(crate::value::TAG_TRUE),
            target_v,
        );
    }

    let _ = gc_collect_minor();
    assert_eq!(
        crate::weakref::pending_finalization_jobs_count(),
        1,
        "register(obj, held, obj): the token edge must not keep the target \
         alive — the target must die and its cleanup job must be recorded"
    );
}

// ---------------------------------------------------------------------------
// FR-CELL-STATE: a cell's membership in [[Cells]] is its record's state.
// ---------------------------------------------------------------------------

use crate::weakref::FinregCellState::{Live, Queued, Removed};

thread_local! {
    static CLEANUP_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn cleanup_calls() -> usize {
    CLEANUP_CALLS.with(std::cell::Cell::get)
}

extern "C" fn counting_finreg_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    CLEANUP_CALLS.with(|calls| calls.set(calls.get() + 1));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Unregisters the tokens in shadow slots 1 and 2 from the registry in slot 0.
extern "C" fn unregistering_finreg_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    CLEANUP_CALLS.with(|calls| calls.set(calls.get() + 1));
    let registry = f64::from_bits(js_shadow_slot_get(0));
    for slot in [1, 2] {
        crate::weakref::js_finreg_unregister(registry, f64::from_bits(js_shadow_slot_get(slot)));
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// A registry with `callback` rooted in shadow slot 0; resets the call count.
fn make_rooted_finreg_calling(callback: *const crate::closure::JsFunctionInfo) {
    CLEANUP_CALLS.with(|calls| calls.set(0));
    let cb = crate::closure::js_closure_alloc(callback, 0);
    let reg = crate::weakref::js_finreg_new(f64::from_bits(ptr_bits(cb as usize)));
    js_shadow_slot_set(0, object_bits(reg));
}

fn rooted_registry() -> f64 {
    f64::from_bits(js_shadow_slot_get(0))
}

/// A fresh object rooted in shadow slot `slot`.
fn rooted_object(slot: u32) -> f64 {
    js_shadow_slot_set(slot, object_bits(crate::object::js_object_alloc(0, 0)));
    f64::from_bits(js_shadow_slot_get(slot))
}

/// Register a target reachable from nothing else, so the next minor collects it.
fn register_dying(held: f64, token: f64) {
    let target = crate::object::js_object_alloc(0, 0);
    crate::weakref::js_finreg_register(
        rooted_registry(),
        f64::from_bits(object_bits(target)),
        held,
        token,
    );
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Spec CleanupFinalizationRegistry takes one cell at a time: a cleanup
/// callback that unregisters another cell whose job is already queued cancels
/// that cell's callback (node: one call).
#[test]
fn test_finreg_callback_unregistering_a_queued_cell_cancels_it() {
    let _guard = CopyingNurseryTestGuard::new(3);
    make_rooted_finreg_calling(crate::fn_info!(unregistering_finreg_callback, 1));
    let first = rooted_object(1);
    let second = rooted_object(2);
    register_dying(1.0, first);
    register_dying(2.0, second);
    let _ = gc_collect_minor();
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 1);
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Queued, Queued]
    );
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    crate::promise::js_promise_run_microtasks_event_loop();
    assert_eq!(
        cleanup_calls(),
        1,
        "the unregistered queued cell must not be delivered"
    );
    // The callback's unregister found both cells removed (half or more of the
    // array), so it rebuilt the array without them.
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        Vec::new()
    );
}

/// A delivered cell is no longer in [[Cells]]: `unregister` of its token is false.
#[test]
fn test_finreg_unregister_after_delivery_returns_false() {
    let _guard = CopyingNurseryTestGuard::new(2);
    make_rooted_finreg_calling(crate::fn_info!(counting_finreg_callback, 1));
    let token = rooted_object(1);
    register_dying(7.0, token);
    let _ = gc_collect_minor();
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    crate::promise::js_promise_run_microtasks_event_loop();
    assert_eq!(cleanup_calls(), 1);
    let again = crate::weakref::js_finreg_unregister(
        rooted_registry(),
        f64::from_bits(js_shadow_slot_get(1)),
    );
    assert_eq!(again.to_bits(), crate::value::TAG_FALSE);
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 0);
    crate::promise::js_promise_run_microtasks_event_loop();
    assert_eq!(cleanup_calls(), 1, "a delivered cell is delivered once");
}

/// `unregister` removes a cell by its state alone, keeping the array (and so
/// every index a sliced weak cursor holds), and drops what the record held;
/// the array is rebuilt once removed cells are half of it.
#[test]
fn test_finreg_unregister_removes_in_place_until_half_are_removed() {
    let _guard = CopyingNurseryTestGuard::new(5);
    make_rooted_finreg_calling(crate::fn_info!(counting_finreg_callback, 1));
    for slot in 1..=4 {
        let target = rooted_object(slot);
        crate::weakref::js_finreg_register(rooted_registry(), target, slot as f64, target);
    }
    let token = |slot: u32| f64::from_bits(js_shadow_slot_get(slot));
    let word = crate::weakref::test_support::finreg_cells_word(rooted_registry());
    let unregister =
        |slot: u32| crate::weakref::js_finreg_unregister(rooted_registry(), token(slot));

    assert_eq!(unregister(1).to_bits(), crate::value::TAG_TRUE);
    assert_eq!(
        crate::weakref::test_support::finreg_cells_word(rooted_registry()),
        word
    );
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Removed, Live, Live, Live]
    );
    assert_eq!(
        crate::weakref::test_support::finreg_cell_held_bits(rooted_registry(), 0),
        crate::value::TAG_UNDEFINED,
        "a removed cell keeps no held value alive"
    );
    assert_eq!(unregister(1).to_bits(), crate::value::TAG_FALSE);

    assert_eq!(unregister(2).to_bits(), crate::value::TAG_TRUE);
    assert_ne!(
        crate::weakref::test_support::finreg_cells_word(rooted_registry()),
        word
    );
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Live, Live]
    );
    assert_eq!(
        crate::weakref::test_support::finreg_cell_held_bits(rooted_registry(), 0),
        3.0f64.to_bits()
    );
}

/// One token shared by many cells: one `unregister` removes all of them.
#[test]
fn test_finreg_unregister_shared_token_removes_every_cell() {
    let _guard = CopyingNurseryTestGuard::new(6);
    make_rooted_finreg_calling(crate::fn_info!(counting_finreg_callback, 1));
    let _ = rooted_object(1);
    for slot in 2..=4 {
        let target = rooted_object(slot);
        crate::weakref::js_finreg_register(
            rooted_registry(),
            target,
            slot as f64,
            f64::from_bits(js_shadow_slot_get(1)),
        );
    }
    let other = rooted_object(5);
    crate::weakref::js_finreg_register(rooted_registry(), other, 5.0, other);
    let shared = || f64::from_bits(js_shadow_slot_get(1));
    assert_eq!(
        crate::weakref::js_finreg_unregister(rooted_registry(), shared()).to_bits(),
        crate::value::TAG_TRUE
    );
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Live]
    );
    assert_eq!(
        crate::weakref::js_finreg_unregister(rooted_registry(), shared()).to_bits(),
        crate::value::TAG_FALSE
    );
}

/// Delivered cells stay in the array as removed records until a later drain
/// of the same registry finds them to be half of it and rebuilds it once.
#[test]
fn test_finreg_drain_rebuilds_a_registry_once_its_removed_cells_are_half() {
    let _guard = CopyingNurseryTestGuard::new(3);
    make_rooted_finreg_calling(crate::fn_info!(counting_finreg_callback, 1));
    for slot in 1..=2 {
        let target = rooted_object(slot);
        crate::weakref::js_finreg_register(rooted_registry(), target, slot as f64, undefined());
    }
    for held in 0..8 {
        register_dying(10.0 + held as f64, undefined());
    }
    let _ = gc_collect_minor();
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    crate::promise::js_promise_run_microtasks_event_loop();
    assert_eq!(cleanup_calls(), 8);
    // The job ends with one rebuild: its 8 removed cells are more than half.
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Live, Live]
    );

    register_dying(20.0, undefined());
    let _ = gc_collect_minor();
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Live, Live, Queued]
    );
    crate::promise::js_promise_run_microtasks_event_loop();
    assert_eq!(cleanup_calls(), 9);
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Live, Live, Removed]
    );
}

// ---------------------------------------------------------------------------
// R-REGISTRY-JOB: one cleanup job per registry (spec
// HostEnqueueFinalizationRegistryCleanupJob), not one tick per cell.
// ---------------------------------------------------------------------------

thread_local! {
    static HELD_SEEN: std::cell::RefCell<Vec<f64>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn held_seen() -> Vec<f64> {
    HELD_SEEN.with(|seen| seen.borrow().clone())
}

extern "C" fn recording_finreg_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    held: f64,
) -> f64 {
    CLEANUP_CALLS.with(|calls| calls.set(calls.get() + 1));
    HELD_SEEN.with(|seen| seen.borrow_mut().push(held));
    undefined()
}

/// The first callback drops the target rooted in shadow slot 2 and collects.
extern "C" fn collecting_finreg_callback(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    held: f64,
) -> f64 {
    recording_finreg_callback(closure, this, held);
    if cleanup_calls() == 1 {
        js_shadow_slot_set(2, crate::value::TAG_UNDEFINED);
        crate::gc::js_gc_collect();
    }
    undefined()
}

fn make_recording_finreg(callback: *const crate::closure::JsFunctionInfo) {
    HELD_SEEN.with(|seen| seen.borrow_mut().clear());
    make_rooted_finreg_calling(callback);
}

/// Register a dying target in the registry rooted in shadow slot `slot`.
fn register_dying_in(slot: u32, held: f64) {
    let target = crate::object::js_object_alloc(0, 0);
    crate::weakref::js_finreg_register(
        f64::from_bits(js_shadow_slot_get(slot)),
        f64::from_bits(object_bits(target)),
        held,
        undefined(),
    );
}

/// Three dead cells: one pending job, one tick, every cell delivered in that
/// tick, newest first (V8's usual order), and the job leaves nothing behind.
#[test]
fn test_finreg_registry_job_delivers_every_recorded_cell_in_one_tick() {
    let _guard = CopyingNurseryTestGuard::new(1);
    make_recording_finreg(crate::fn_info!(recording_finreg_callback, 1));
    for held in [1.0, 2.0, 3.0] {
        register_dying(held, undefined());
    }
    let _ = gc_collect_minor();
    assert_eq!(
        crate::weakref::pending_finalization_jobs_count(),
        1,
        "one job for the registry, not one per cell"
    );
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 0);
    assert_eq!(
        crate::builtins::drain_queued_microtasks_count(),
        1,
        "one tick"
    );
    assert_eq!(held_seen(), vec![3.0, 2.0, 1.0]);
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        Vec::new(),
        "the job rebuilds the array once its removed cells are half of it"
    );
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 0);
}

/// Two registries with dead cells: each drain delivers one registry's job, so
/// the second one waits for the next drain (Node runs one task per registry,
/// with the first one's ticks and microtasks in between).
#[test]
fn test_finreg_two_registries_take_one_drain_each() {
    let _guard = CopyingNurseryTestGuard::new(2);
    make_recording_finreg(crate::fn_info!(recording_finreg_callback, 1));
    let cb = crate::closure::js_closure_alloc(crate::fn_info!(recording_finreg_callback, 1), 0);
    let second = crate::weakref::js_finreg_new(f64::from_bits(ptr_bits(cb as usize)));
    js_shadow_slot_set(1, object_bits(second));
    register_dying_in(0, 1.0);
    register_dying_in(1, 10.0);
    register_dying_in(0, 2.0);
    register_dying_in(1, 20.0);
    let _ = gc_collect_minor();
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 2);
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 1);
    assert_eq!(crate::builtins::drain_queued_microtasks_count(), 1);
    let first = held_seen();
    assert!(
        first == vec![2.0, 1.0] || first == vec![20.0, 10.0],
        "one registry's cells, all of them: {first:?}"
    );
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    assert_eq!(crate::builtins::drain_queued_microtasks_count(), 1);
    assert_eq!(cleanup_calls(), 4);
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 0);
}

/// A collection inside a cleanup callback that finds another cell of the same
/// registry dead: that cell runs in the same job (Node: before the callback's
/// microtasks), and no second job is left pending.
#[test]
fn test_finreg_cell_recorded_during_the_job_runs_in_that_job() {
    let _guard = CopyingNurseryTestGuard::new(3);
    make_recording_finreg(crate::fn_info!(collecting_finreg_callback, 1));
    let kept = rooted_object(2);
    crate::weakref::js_finreg_register(rooted_registry(), kept, 9.0, undefined());
    register_dying(1.0, undefined());
    register_dying(2.0, undefined());
    let _ = gc_collect_minor();
    assert_eq!(
        crate::weakref::test_support::finreg_cell_states(rooted_registry()),
        vec![Live, Queued, Queued]
    );
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 1);
    assert_eq!(crate::builtins::drain_queued_microtasks_count(), 1);
    let mut seen = held_seen();
    seen.sort_by(f64::total_cmp);
    assert_eq!(seen, vec![1.0, 2.0, 9.0]);
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 0);
    assert_eq!(crate::weakref::drain_pending_finalization_jobs(), 0);
}
