//! Opt-in native jobs in the existing Promise/queueMicrotask FIFO.
//!
//! The host owns and roots `data`. Neither callback may unwind across Rust.
//! `release` runs exactly once when the last queue snapshot drops the job,
//! including cancellation by clearing the queue. It must not reenter the queue.
use super::{TASK_QUEUE, Task};
use std::rc::Rc;

pub(super) fn active() -> bool {
    crate::gc::host_active()
}

pub(crate) struct HostJob {
    data: usize,
    run: extern "C" fn(usize),
    release: extern "C" fn(usize),
}

impl HostJob {
    pub(crate) fn run(&self) {
        (self.run)(self.data);
    }
}

impl Drop for HostJob {
    fn drop(&mut self) {
        (self.release)(self.data);
    }
}

/// Transfers ownership only on success. Calls are renderer-thread confined.
#[unsafe(no_mangle)]
pub extern "C" fn perry_enqueue_host_microtask_v1(
    data: usize,
    run: Option<extern "C" fn(usize)>,
    release: Option<extern "C" fn(usize)>,
) -> bool {
    if !active() || DISCARDING.with(|state| state.get()) {
        return false;
    }
    let (Some(run), Some(release)) = (run, release) else {
        return false;
    };
    TASK_QUEUE.with(|queue| {
        queue
            .borrow_mut()
            .push_back(Task::Host(Rc::new(HostJob { data, run, release })))
    });
    true
}

/// Resolve a promise already rooted by the native caller. The existing
/// algorithm reads `then` synchronously and queues its invocation. Unlike
/// js_promise_resolved, this does not allocate an unrooted promise before a
/// getter can reenter the native collector. No collector policy changes.
#[unsafe(no_mangle)]
pub extern "C" fn perry_promise_resolve_value_v1(promise: *mut super::Promise, value: f64) {
    assert!(active() && !promise.is_null());
    let promise =
        super::native_promise_from_raw(promise as usize, "perry_promise_resolve_value_v1");
    super::assimilate::promise_resolve_assimilating(promise, value);
}

type ExceptionReporter = extern "C" fn(u64, u64);
crate::perry_thread_local! {
    // Code and lifecycle bits only; no managed values are retained here.
    static EXCEPTION_REPORTER: std::cell::Cell<Option<ExceptionReporter>> = const { std::cell::Cell::new(None) };
    static DISCARDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_install_host_job_exception_reporter_v1(
    callback: Option<ExceptionReporter>,
) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    EXCEPTION_REPORTER.with(|slot| {
        if let Some(old) = slot.get() {
            return old as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

pub(super) fn report_exception(callback: super::ClosurePtr, reason: f64) {
    let reporter = EXCEPTION_REPORTER
        .with(|slot| slot.get())
        .expect("native uncaught microtask requires a host exception reporter");
    assert!(
        !callback.is_null(),
        "uncaught microtask must retain its actual callback realm"
    );
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_raw_const_ptr(callback);
    let reason = scope.root_nanbox_f64(reason);
    callback.with_const_ptr(|p: *const crate::closure::ClosureHeader| {
        reporter(
            crate::value::POINTER_TAG | p as u64,
            reason.get_nanbox_u64(),
        )
    });
}

/// Cancel this owning thread's pending FIFO before native heap shutdown.
/// No author code runs. Native releases must not enqueue or reenter this API.
#[unsafe(no_mangle)]
pub extern "C" fn perry_discard_pending_promise_jobs_v1() -> bool {
    if !active()
        || super::microtasks::native_checkpoint_active()
        || DISCARDING.with(|state| state.replace(true))
    {
        return false;
    }
    let pending = TASK_QUEUE.with(|queue| std::mem::take(&mut *queue.borrow_mut()));
    let scope = crate::gc::RuntimeHandleScope::new();
    let _roots = super::scanners::root_pending_tasks(&scope, &pending);
    for task in pending {
        if let Task::AsyncStep(_, _, _, _, _, activation, _, _) = &task {
            crate::r#box::release_async_box_activation(*activation);
        }
        drop(task);
    }
    DISCARDING.with(|state| state.set(false));
    true
}
