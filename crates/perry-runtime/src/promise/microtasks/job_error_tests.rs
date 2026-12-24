//! When the error of a job reaches the `uncaughtException` listeners, relative
//! to the jobs queued beside it.
use super::*;
use crate::closure::{js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64};
use crate::closure::{ClosureHeader, JsThis};

std::thread_local! {
    static LOG: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn note(closure: *const ClosureHeader, _: JsThis) -> f64 {
    LOG.with(|log| {
        log.borrow_mut()
            .push(js_closure_get_capture_f64(closure, 0) as i32)
    });
    0.0
}

extern "C-unwind" fn throws(closure: *const ClosureHeader, _: JsThis) -> f64 {
    crate::exception::test_throw(js_closure_get_capture_f64(closure, 0))
}

/// Notes the error, negated.
extern "C" fn listener(_: *const ClosureHeader, _: JsThis, error: f64) -> f64 {
    LOG.with(|log| log.borrow_mut().push(-(error as i32)));
    0.0
}

fn job(id: i32, fails: bool) -> i64 {
    let closure = if fails {
        js_closure_alloc(crate::fn_info!(unwind throws, 0), 1)
    } else {
        js_closure_alloc(crate::fn_info!(note, 0), 1)
    };
    js_closure_set_capture_f64(closure, 0, f64::from(id));
    closure as i64
}

/// The log of `test`, which runs on a thread with an `uncaughtException`
/// listener.
fn logged(test: impl FnOnce() + Send + 'static) -> Vec<i32> {
    std::thread::spawn(|| {
        crate::gc::js_gc_init();
        let name = b"uncaughtException";
        let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let name = crate::value::js_nanbox_string(name as i64);
        let closure = js_closure_alloc(crate::fn_info!(listener, 1), 0);
        let closure = crate::value::js_nanbox_pointer(closure as i64);
        crate::os::js_process_on(name.to_bits() as i64, closure.to_bits() as i64);
        test();
        LOG.with(|log| log.take())
    })
    .join()
    .unwrap()
}

#[test]
fn a_microtask_error_is_reported_before_the_next_job() {
    crate::test_support::isolated_test(|| {
        let log = logged(|| {
            for (id, fails) in [(1, false), (2, true), (3, false)] {
                crate::builtins::js_queue_microtask(job(id, fails));
            }
            js_promise_run_microtasks_event_loop();
        });
        assert_eq!(log, [1, -2, 3]);
    });
}

#[test]
fn a_tick_error_ends_the_checkpoint_until_the_check_phase() {
    crate::test_support::isolated_test(|| {
        let log = logged(|| {
            for (id, fails) in [(1, false), (2, true), (3, false)] {
                crate::builtins::js_queue_next_tick(job(id, fails));
            }
            crate::builtins::js_queue_microtask(job(4, false));
            js_promise_run_microtasks_event_loop();
            js_promise_run_microtasks_event_loop();
            // The loop must not park before the check phase that ends it.
            assert_eq!(crate::timer::js_immediate_has_pending(), 1);
            LOG.with(|log| log.borrow_mut().push(100));
            crate::timer::js_event_loop_check_phase();
            assert_eq!(crate::timer::js_immediate_has_pending(), 0);
        });
        assert_eq!(log, [1, -2, 100, 3, 4]);
    });
}

#[test]
fn a_tick_error_outside_the_event_loop_leaves_no_job_behind() {
    crate::test_support::isolated_test(|| {
        let log = logged(|| {
            crate::builtins::js_queue_next_tick(job(1, true));
            crate::builtins::js_queue_next_tick(job(2, false));
            js_promise_run_microtasks();
        });
        assert_eq!(log, [-1, 2]);
    });
}

#[test]
fn a_tick_error_in_the_check_phase_waits_for_the_next_one() {
    crate::test_support::isolated_test(|| {
        extern "C" fn queue_ticks(_: *const ClosureHeader, _: JsThis) -> f64 {
            crate::builtins::js_queue_next_tick(job(1, true));
            crate::builtins::js_queue_next_tick(job(2, false));
            0.0
        }
        let log = logged(|| {
            let immediate = js_closure_alloc(crate::fn_info!(queue_ticks, 0), 0);
            crate::timer::schedule_native_immediate(immediate as i64, &[], "Immediate");
            crate::timer::js_event_loop_check_phase();
            LOG.with(|log| log.borrow_mut().push(100));
            assert_eq!(crate::timer::js_immediate_has_pending(), 1);
            crate::timer::js_event_loop_check_phase();
        });
        assert_eq!(log, [-1, 100, 2]);
    });
}

#[test]
fn a_tick_error_after_before_exit_keeps_the_loop_alive() {
    crate::test_support::isolated_test(|| {
        let log = logged(|| {
            crate::builtins::js_queue_next_tick(job(1, true));
            crate::builtins::js_queue_next_tick(job(2, false));
            js_promise_run_before_exit_checkpoint();
            LOG.with(|log| log.borrow_mut().push(100));
            assert_eq!(js_microtasks_pending(), 1);
            crate::timer::js_event_loop_check_phase();
            assert_eq!(js_microtasks_pending(), 0);
        });
        assert_eq!(log, [-1, 100, 2]);
    });
}
