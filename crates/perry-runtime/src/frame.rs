//! Display-link frame callbacks for `perry/ui` `onFrame` / `cancelFrame`.
//!
//! One-shot per registration, like `requestAnimationFrame`. The callback fires
//! the next time `js_frame_tick(timestamp_ms)` is invoked by the platform's
//! display-link driver (CADisplayLink on Apple, Choreographer on Android,
//! GTK4 tick callback on Linux, DwmFlush thread on Windows,
//! `requestAnimationFrame` in WASM). Subscribers fire in registration order.
//!
//! Per-subscriber `deltaMs` is computed off the most recent fire time
//! recorded for the same closure pointer — so the idiomatic
//! `function loop(t, dt) { ...; onFrame(loop); }` pattern gets accurate
//! deltas without bookkeeping. The very first call to a closure-pointer
//! gets `deltaMs = 0`.

use crate::closure::ClosureHeader;
use std::collections::HashMap;
use std::sync::Mutex;

struct FrameCallback {
    id: i64,
    callback: i64,
    context: crate::async_context::AsyncContextSnapshot,
    cleared: bool,
}

// SAFETY: `callback` is a heap `ClosureHeader*`, kept live and address-current
// by `scan_frame_callback_roots_mut` (registered in `gc_init`). It is NOT
// "global compiled code", which is what this comment used to claim — that was
// the premise under which the queue went unrooted for its whole existence
// (#7231).
unsafe impl Send for FrameCallback {}

/// Pending `onFrame(cb)` registrations.
///
/// **This is a GC root, and must stay one (#7231).** `js_on_frame_callback`
/// roots the closure with a `RuntimeHandleScope` only for the duration of the
/// registration call; once that scope drops, this queue is the sole reference
/// to it until the next `js_frame_tick`. Before
/// `scan_frame_callback_roots_mut` a collection between registration and the
/// next vsync reclaimed or relocated the closure and `js_closure_call2` then
/// called through a dangling `ClosureHeader*`.
static FRAME_CALLBACKS: Mutex<Vec<FrameCallback>> = Mutex::new(Vec::new());
static NEXT_FRAME_ID: Mutex<i64> = Mutex::new(1);
static LAST_FIRE_BY_CLOSURE: Mutex<Option<HashMap<i64, f64>>> = Mutex::new(None);

fn next_frame_id() -> i64 {
    let mut next = NEXT_FRAME_ID.lock().unwrap();
    let current = *next;
    *next += 1;
    current
}

/// Register a one-shot frame callback. Returns an id usable with
/// `js_cancel_frame`. The callback is invoked as `cb(timestampMs, deltaMs)`
/// from `js_frame_tick`.
#[unsafe(no_mangle)]
pub extern "C" fn js_on_frame_callback(callback: i64) -> i64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cb_handle = scope.root_raw_const_ptr(callback as *const ClosureHeader);

    let id = next_frame_id();
    // `capture_context` can allocate, so it runs BEFORE the queue lock is
    // taken. Evaluating it inside the `push(...)` argument list held the
    // mutex across an allocation, which — now that a root scanner locks the
    // same mutex — would be a self-deadlock the moment that allocation
    // triggered a collection.
    let context = crate::async_context::capture_context();

    register_thread_exit_release();
    FRAME_CALLBACKS.lock().unwrap().push(FrameCallback {
        id,
        // Re-read below the allocation: `capture_context` may have moved it.
        callback: cb_handle.get_raw_const_ptr::<ClosureHeader>() as i64,
        context,
        cleared: false,
    });

    id
}

/// Root + rewrite every pending frame callback closure.
pub(crate) fn scan_frame_callback_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    let mut queue = FRAME_CALLBACKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    for cb in queue.iter_mut() {
        visitor.visit_i64_slot(&mut cb.callback);
    }
}

/// Cancel a previously-registered frame callback. No-op if `id` is unknown
/// or already fired.
#[unsafe(no_mangle)]
pub extern "C" fn js_cancel_frame(id: i64) {
    let mut queue = FRAME_CALLBACKS.lock().unwrap();
    for cb in queue.iter_mut() {
        if cb.id == id {
            cb.cleared = true;
            break;
        }
    }
    queue.retain(|c| !c.cleared);
}

/// Whether any frame callbacks are currently pending. Lets the platform's
/// display-link driver park itself when there's nothing to do.
#[unsafe(no_mangle)]
pub extern "C" fn js_frame_has_pending() -> i32 {
    let q = FRAME_CALLBACKS.lock().unwrap();
    if q.iter().any(|t| !t.cleared) { 1 } else { 0 }
}

/// Fire all pending frame callbacks once with the supplied vsync timestamp
/// (milliseconds, monotonic since app start). Returns the number of
/// callbacks that fired.
#[unsafe(no_mangle)]
pub extern "C" fn js_frame_tick(timestamp_ms: f64) -> i32 {
    use crate::closure::js_closure_call2;

    let pending: Vec<FrameCallback> = {
        let mut queue = FRAME_CALLBACKS.lock().unwrap();
        queue.drain(..).filter(|t| !t.cleared).collect()
    };

    // The drain removes every callback from the (now scanned) queue, so for
    // the length of this loop `pending` is the ONLY reference to all of them
    // — and callback #1 runs arbitrary user code that allocates. Rooting each
    // one individually inside the loop covers the callback being invoked and
    // leaves #2..#N naked, which is the same shape as #7230's staging buffer.
    // One batch scope, entered before the first call, covers the whole set.
    let batch = crate::gc::RuntimeHandleScope::new();
    let batch_handles: crate::gc::RootedSlice<'_> = pending
        .iter()
        .map(|cb| batch.root_raw_const_ptr(cb.callback as *const ClosureHeader))
        .collect();
    // The queue no longer holds the contexts of the later callbacks either.
    let _contexts: Vec<_> = pending
        .iter()
        .map(|cb| crate::async_context::root_snapshot(&batch, &cb.context))
        .collect();

    let mut fired = 0;
    for (cb, batch_handle) in pending.iter().zip(batch_handles.iter()) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let cb_handle = scope.root_raw_const_ptr(batch_handle.get_raw_const_ptr::<ClosureHeader>());

        let delta_ms = {
            let mut slot = LAST_FIRE_BY_CLOSURE.lock().unwrap();
            let map = slot.get_or_insert_with(HashMap::new);
            let prev = map.insert(cb.callback, timestamp_ms);
            match prev {
                Some(p) if timestamp_ms >= p => timestamp_ms - p,
                _ => 0.0,
            }
        };

        let previous = crate::async_context::enter_context(&cb.context);
        let mut previous = previous;
        let previous_roots = crate::async_context::root_snapshot(&scope, &previous);
        let cb_ptr = cb_handle.get_raw_const_ptr::<ClosureHeader>();
        crate::exception::with_uncaught_trap(|| {
            js_closure_call2(
                cb_ptr,
                crate::closure::plain_call_receiver(),
                timestamp_ms,
                delta_ms,
            );
        });
        crate::async_context::refresh_snapshot_from_roots(&mut previous, &previous_roots);
        crate::async_context::restore_context(previous);
        fired += 1;
    }

    fired
}

/// Convenience pump: tick using `js_timer_now()` for the timestamp. Useful
/// for platforms whose driver doesn't supply its own vsync timestamp
/// (Windows DwmFlush, Android Choreographer fallback) and for tests.
#[unsafe(no_mangle)]
pub extern "C" fn js_frame_pump_default() -> i32 {
    js_frame_tick(crate::timer::js_timer_now())
}

/// Register [`release_frame_callbacks_in_freed_ranges`] before the first
/// callback is queued (#11541): named in `arena::thread_exit`'s dispatcher it
/// was linked into every binary, `onFrame` or not. `LAST_FIRE_BY_CLOSURE` is
/// only written for a callback taken from `FRAME_CALLBACKS`, so this one
/// registration covers both tables.
fn register_thread_exit_release() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        crate::arena::thread_exit::register_thread_exit_range_hook(
            release_frame_callbacks_in_freed_ranges,
        );
        PRUNE_DEAD.set(prune_dead);
    });
}

/// Forget the last-fire time of every closure the collection found dead,
/// before its address is reused: a closure born there would get the time since
/// the dead one's last frame as its first `deltaMs`.
///
/// The collector calls this in every program; an empty slot means no frame
/// callback was ever registered.
pub(crate) fn prune_dead_frame_closures(is_dead: &dyn Fn(usize) -> bool) {
    if let Some(prune) = PRUNE_DEAD.peek() {
        prune(is_dead);
    }
}

type PruneDeadFn = fn(&dyn Fn(usize) -> bool);
static PRUNE_DEAD: crate::feature_hooks::Hook<PruneDeadFn> = crate::feature_hooks::Hook::empty();

fn prune_dead(is_dead: &dyn Fn(usize) -> bool) {
    if let Some(map) = LAST_FIRE_BY_CLOSURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        map.retain(|&closure, _| !is_dead(closure as usize));
    }
}

/// Thread-exit release (#11471): drop every pending `onFrame` callback whose
/// closure lives in the exiting thread's freed arena blocks (nothing forces
/// `js_on_frame_callback` onto the UI thread, and `js_frame_tick` would call
/// through the dangling pointer), and every `LAST_FIRE_BY_CLOSURE` entry keyed
/// by such an address (a closure later allocated there would inherit the dead
/// one's last-fire time and get a wrong `deltaMs`). A closure that dies while
/// its thread runs is dropped by [`prune_dead_frame_closures`].
///
/// Runs in the exiting thread's TLS destructor: plain poison-tolerant locks,
/// no thread-locals. Dropping a `FrameCallback` drops its
/// `AsyncContextSnapshot`, a plain `Vec` with no `Drop` side effects.
pub(crate) fn release_frame_callbacks_in_freed_ranges(
    freed: &crate::arena::thread_exit::FreedRanges,
) {
    FRAME_CALLBACKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|cb| !freed.holds_i64(cb.callback));
    if let Some(map) = LAST_FIRE_BY_CLOSURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_mut()
    {
        map.retain(|closure, _| !freed.holds_i64(*closure));
    }
}

/// Test probe (#11471): is the frame callback registered as `id` still
/// pending?
#[doc(hidden)]
pub fn frame_callback_pending_for_test(id: i64) -> bool {
    FRAME_CALLBACKS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .any(|cb| cb.id == id && !cb.cleared)
}

/// Test probe (#11471): does `LAST_FIRE_BY_CLOSURE` hold an entry for the
/// closure address `closure`?
#[doc(hidden)]
pub fn frame_last_fire_recorded_for_test(closure: i64) -> bool {
    LAST_FIRE_BY_CLOSURE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|map| map.contains_key(&closure))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tests share the global FRAME_CALLBACKS queue, so serialize them.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn clear_state() {
        FRAME_CALLBACKS.lock().unwrap().clear();
        if let Some(map) = LAST_FIRE_BY_CLOSURE.lock().unwrap().as_mut() {
            map.clear();
        }
    }

    #[test]
    fn registration_assigns_unique_ids_and_marks_pending() {
        let _guard = TEST_LOCK.lock().unwrap();
        clear_state();
        // Use distinct dummy callback bits — `js_frame_tick` is not invoked
        // here so the pointers never get dereferenced.
        let id_a = js_on_frame_callback(0x1000);
        let id_b = js_on_frame_callback(0x2000);
        assert_ne!(id_a, id_b);
        assert_eq!(js_frame_has_pending(), 1);
        clear_state();
        assert_eq!(js_frame_has_pending(), 0);
    }

    #[test]
    fn cancel_frame_removes_pending_callback() {
        let _guard = TEST_LOCK.lock().unwrap();
        clear_state();
        let id = js_on_frame_callback(0x3000);
        assert_eq!(js_frame_has_pending(), 1);
        js_cancel_frame(id);
        assert_eq!(js_frame_has_pending(), 0);
    }

    extern "C" fn frame_body(
        _closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
        _timestamp: f64,
        _delta: f64,
    ) -> f64 {
        0.0
    }

    /// One callback that ran and died, and one still held: only the held one
    /// keeps its last-fire time, after a young and after a full collection.
    fn check_dead_closures_forgotten(collect: fn()) {
        let _guard = TEST_LOCK.lock().unwrap();
        let _lock = crate::gc::global_side_table_test_lock();
        crate::gc::initialize_runtime_fixture();
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        clear_state();
        let scope = crate::gc::RuntimeHandleScope::new();
        let make = || crate::closure::js_closure_alloc(crate::fn_info!(frame_body, 2), 1);
        let held = scope.root_raw_mut_ptr(make());
        let dead = make() as i64;
        js_on_frame_callback(dead);
        js_on_frame_callback(held.get_raw_mut_ptr::<ClosureHeader>() as i64);
        assert_eq!(js_frame_tick(100.0), 2);
        assert!(frame_last_fire_recorded_for_test(dead));
        // Nothing roots it: a collection that reads no stack word frees it.
        crate::gc::testing::rooted_only(collect);
        assert!(
            !frame_last_fire_recorded_for_test(dead),
            "a dead closure's last-fire time must go before its address is reused"
        );
        assert!(frame_last_fire_recorded_for_test(
            held.get_raw_mut_ptr::<ClosureHeader>() as i64
        ));
        clear_state();
    }

    #[test]
    fn a_young_collection_forgets_dead_frame_closures() {
        check_dead_closures_forgotten(|| {
            let _ = crate::gc::gc_collect_minor();
        });
    }

    #[test]
    fn a_full_collection_forgets_dead_frame_closures() {
        check_dead_closures_forgotten(|| {
            crate::gc::js_gc_collect();
        });
    }

    #[test]
    fn cancel_unknown_id_is_noop() {
        let _guard = TEST_LOCK.lock().unwrap();
        clear_state();
        js_on_frame_callback(0x4000);
        js_cancel_frame(999_999);
        assert_eq!(js_frame_has_pending(), 1);
        clear_state();
    }
}
