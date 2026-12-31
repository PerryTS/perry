//! The window around a lifecycle hook (`async_hooks`, `v8.promiseHooks`).
//!
//! The runtime emits a hook from the middle of an operation: allocating a
//! promise, settling one, entering a timer callback. Its callers can
//! hold values there that no root names (in Rust heap memory, or on wasm in
//! their own locals), so a hook is a place where the heap may not be swept,
//! although the hook itself is a program that polls and allocates.
//!
//! What a hook asked for is owed to the next point that may collect: a precise
//! safepoint or, where compiled code holds no poll, the next evaluated
//! allocation slow path (`safepoint::serve_owed_at_allocation_point`).

use super::super::roots::{enter_gc_root_lock, release_gc_root_lock_depth};
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

crate::perry_thread_local! {
    /// What a hook asked for (`gc()`) and its window refused, owed to the next
    /// point that may collect.
    static OWED_TO_SAFEPOINT: Cell<DeferredGcRequest> = const { Cell::new(DeferredGcRequest::None) };
    /// A closing window armed the safepoint and [`HookWindow::between_callbacks`] has not
    /// answered yet.
    static ARMED_BY_WINDOW: Cell<bool> = const { Cell::new(false) };
}

/// Set for good by the first window that arms the safepoint, on any thread: a
/// program without such a hook pays one load for each callback.
static ANY_WINDOW_ARMED: AtomicBool = AtomicBool::new(false);

/// No collection runs on this thread while one is open; a request made inside
/// waits for the next point that may collect and does not run at the close: the
/// callers the window protects are still running then.
///
/// That safepoint is a loop poll, the end of a drain, or [`HookWindow::between_callbacks`].
/// Synchronous code that calls many hooks and has no loop reaches none, and
/// keeps their garbage until it ends.
pub(crate) struct HookWindow(());

impl HookWindow {
    /// Call `hooks` inside a window, then `finish`, also after a throw, and
    /// raise the throw again once the window is closed: a raise may skip
    /// destructors, and a window left open would stop collection for good.
    pub(crate) fn run(hooks: impl FnOnce(), finish: impl FnOnce()) {
        let window = Self::open();
        let scope = RuntimeHandleScope::new();
        let thrown = crate::exception::catch_thrown(hooks)
            .err()
            .map(|error| error.root(&scope));
        finish();
        drop(window);
        if let Some(error) = thrown {
            crate::exception::rethrow_caught(error.caught());
        }
    }

    pub(in crate::gc) fn open() -> Self {
        enter_gc_root_lock();
        HookWindow(())
    }

    /// Between two jobs or two ticks of a drain: run the collection a hook window
    /// refused. Callbacks without a loop reach no other safepoint until the queue
    /// is empty, and a chain of them would keep the garbage of every hook call.
    ///
    /// Call it only after a callback of the drain has returned, holding no heap
    /// address. The callers further down need nothing new: the callback that
    /// returned could have collected in a loop of its own.
    #[inline(always)]
    pub(crate) fn between_callbacks() {
        if ANY_WINDOW_ARMED.load(Ordering::Relaxed) {
            collect_between_callbacks();
        }
    }
}

impl Drop for HookWindow {
    fn drop(&mut self) {
        if !release_gc_root_lock_depth() {
            return;
        }
        match take_deferred_gc_request() {
            DeferredGcRequest::None => return,
            // The safepoint asks the trigger ladder itself.
            DeferredGcRequest::CheckTrigger => {}
            request => OWED_TO_SAFEPOINT.with(|owed| owed.set(owed.get().merge(request))),
        }
        ARMED_BY_WINDOW.with(|armed| armed.set(true));
        ANY_WINDOW_ARMED.store(true, Ordering::Relaxed);
        arm_precise_safepoint();
    }
}

#[cold]
#[inline(never)]
fn collect_between_callbacks() {
    if !ARMED_BY_WINDOW.with(Cell::get) {
        return;
    }
    if !GC_SAFEPOINT_PENDING.with(Cell::get) {
        // A loop poll or the end of a drain has answered.
        ARMED_BY_WINDOW.with(|armed| armed.set(false));
        return;
    }
    if !gc_moving_loop_polls_enabled() {
        // Loops do not collect in this mode, and neither does this point: it
        // asks what an allocation point asks.
        ARMED_BY_WINDOW.with(|armed| armed.set(false));
        gc_check_trigger();
    } else if gc_safepoint_moving_minor() {
        ARMED_BY_WINDOW.with(|armed| armed.set(false));
    } else {
        // An open budgeted cycle keeps the collection out, and the allocations
        // of a hook do not assist it: step it here.
        gc_runtime_safepoint_poll();
    }
}

/// Run what a hook asked for. Only a precise safepoint and the service of an
/// evaluated allocation slow path may call this.
pub(in crate::gc) fn run_request_owed_to_safepoint() -> bool {
    match OWED_TO_SAFEPOINT.with(|owed| owed.replace(DeferredGcRequest::None)) {
        DeferredGcRequest::None => false,
        request => {
            run_gc_request(request);
            true
        }
    }
}
