use super::*;

/// Retire drains bypassed by a termination at the outermost worker base.
/// The caller has left every JS drain on this thread.
pub fn abandon_drains_after_termination() -> bool {
    let depths =
        MICROTASK_RUN_DEPTH.with(|depth| depth.replace(MicrotaskRunDepths { pump: 0, jobs: 0 }));
    let base = RUNNER_BASES.with(|stack| {
        let mut stack = stack.borrow_mut();
        let base = stack.first().copied();
        stack.clear();
        base
    });
    if let Some(base) = base {
        let left_active = RUNNING_JOBS.with(|jobs| {
            let mut jobs = jobs.borrow_mut();
            let left_active = jobs[base.jobs as usize..]
                .iter()
                .any(|frame| !frame.entered_context);
            jobs.truncate(base.jobs as usize);
            left_active
        });
        if left_active {
            crate::async_context::clear_entries_left_by_job();
            crate::snap_census::job_exit();
        }
        unwind_async_box_execution_refs(base.box_refs as usize);
    }
    restore_all_microtask_contexts();
    crate::builtins::restore_queued_microtask_contexts();
    INLINE_TRAP.with(|trap| trap.set(InlineTrap::empty()));
    depths.pump != 0 || depths.jobs != 0
}

#[cfg(test)]
mod termination_tests {
    use super::*;

    extern "C" fn spinning_job(
        _: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        // A loop back-edge poll of compiled code, inside a microtask job.
        crate::loop_interrupt::js_loop_interrupt();
        unreachable!("a requested agent's poll does not return under a worker base");
    }

    /// A termination that ends a job unwinds out of the running drain; the
    /// drain's depth bookkeeping stays "inside a drain" until the outermost
    /// base retires it, after which the thread can drain (and discard) again.
    #[test]
    #[cfg(not(target_os = "wasi"))]
    fn a_termination_inside_a_job_leaves_a_drain_to_retire() {
        let Some(_isolated) = crate::test_support::isolated_process_guard() else {
            return;
        };
        let handle = crate::loop_interrupt::TerminationHandle::new();
        crate::loop_interrupt::install_current(handle.clone());
        let job = crate::closure::js_closure_alloc(crate::fn_info!(spinning_job, 0), 0);
        crate::builtins::js_queue_microtask(job as i64);
        assert!(handle.request());
        let outcome = crate::exception::run_worker_body(|| js_promise_run_promise_jobs());
        assert!(
            outcome.is_err(),
            "the job's poll ended the body at the base"
        );
        assert!(crate::loop_interrupt::take_terminated());
        assert!(
            microtask_drain_active(),
            "the abandoned drain is still counted"
        );
        assert!(abandon_drains_after_termination());
        assert!(!microtask_drain_active());
        assert!(!microtask_job_drain_active());
        assert!(
            !abandon_drains_after_termination(),
            "nothing left to retire"
        );
        crate::loop_interrupt::clear_current();
        TASK_QUEUE.with(|q| q.borrow_mut().clear());
    }
}
