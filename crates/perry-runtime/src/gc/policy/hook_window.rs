//! The window around a lifecycle hook (`async_hooks`, `v8.promiseHooks`).
//!
//! The runtime emits a hook from the middle of an operation: allocating a
//! promise, settling one, entering a timer callback. Its callers hold raw
//! addresses there and no root names them, so a hook is a place where the
//! heap may not move or be swept, although the hook itself is a program that
//! polls and allocates.

use super::super::roots::{enter_gc_root_lock, release_gc_root_lock_depth};
use super::*;

crate::perry_thread_local! {
    /// What a hook asked for (`gc()`) and its window refused, owed to the next
    /// precise safepoint.
    static OWED_TO_SAFEPOINT: Cell<DeferredGcRequest> = const { Cell::new(DeferredGcRequest::None) };
}

/// No collection runs on this thread while one is open; a request made inside
/// waits for the next precise safepoint, never for the close: the callers the
/// window protects are still running then.
///
/// The garbage of one hook call stays until the call returns.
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
        arm_precise_safepoint();
    }
}

/// Run what a hook asked for. Only a precise safepoint may call this.
pub(in crate::gc) fn run_request_owed_to_safepoint() -> bool {
    match OWED_TO_SAFEPOINT.with(|owed| owed.replace(DeferredGcRequest::None)) {
        DeferredGcRequest::None => false,
        request => {
            run_gc_request(request);
            true
        }
    }
}
