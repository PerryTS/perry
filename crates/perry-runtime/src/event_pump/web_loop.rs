//! A browser can drive a live guest only after its entry frame has unwound.

/// Run one nonblocking turn and return milliseconds to the next wake, or -1
/// when idle. Only call at a host boundary, never from a suspended JS frame.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_loop_turn() -> f64 {
    use crate::promise::microtasks::js_promise_run_microtasks_event_loop as checkpoint;
    use crate::timer;

    super::js_event_loop_due_phases();
    super::js_event_loop_poll_phases(0);
    checkpoint();

    if timer::js_immediate_has_pending() != 0 {
        0.0
    } else {
        super::perry_next_wake_ms()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::closure::{ClosureHeader, JsThis, js_closure_alloc};
    use crate::timer;
    use std::sync::Mutex;

    per_test_global! {
        static ORDER: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    }

    macro_rules! callback {
        ($phase:ident) => {{
            extern "C" fn $phase(_: *const ClosureHeader, _: JsThis) -> f64 {
                ORDER.lock().unwrap().push(stringify!($phase));
                0.0
            }
            js_closure_alloc(crate::fn_info!($phase, 0), 0) as i64
        }};
    }

    extern "C" fn pump() -> i32 {
        ORDER.lock().unwrap().push("pump");
        0
    }

    fn close(_: turnloop::Completion) {
        ORDER.lock().unwrap().push("close");
    }

    #[test]
    fn web_turn_drains_ready_phases_in_order_then_sleeps() {
        crate::test_support::isolated_test(|| {
            crate::gc::js_gc_init();
            crate::stdlib_pump::js_register_stdlib_pump(pump);
            timer::schedule_native_callback(callback!(poll), &[], "FSREQCALLBACK");
            // Completions staged in one poll become ready in the next.
            timer::js_event_loop_poll_callbacks();
            timer::schedule_native_immediate(callback!(check), &[], "Immediate");
            timer::schedule_native_turn(callback!(timer), "FSREQCALLBACK");
            crate::builtins::js_queue_microtask(callback!(microtask));
            // A handle's close, received by the poll.
            crate::event_pump::loop_hooks::install();
            assert!(crate::event_pump::install_net_loop_for_test());
            crate::event_pump::service_hooks::NET_DISPATCH.set(close);
            crate::event_pump::stage_for_test(turnloop::Completion {
                token: turnloop::Token(1),
                op: None,
                handle: None,
                terminal: true,
                result: turnloop::OpResult::Closed,
            });
            assert_eq!(perry_web_loop_turn(), -1.0);
            assert_eq!(
                *ORDER.lock().unwrap(),
                ["microtask", "timer", "pump", "poll", "check", "close"]
            );
        });
    }

    /// Only a poll that may wait consumes the notification.
    #[test]
    fn a_live_poll_does_not_wait_with_an_immediate_queued() {
        use crate::event_pump::{NOTIFIED, js_event_loop_poll_phases};
        use std::sync::atomic::Ordering;
        crate::test_support::isolated_test(|| {
            crate::gc::js_gc_init();
            timer::schedule_native_immediate(callback!(check), &[], "Immediate");
            NOTIFIED.store(true, Ordering::Release);
            js_event_loop_poll_phases(1);
            assert_eq!(*ORDER.lock().unwrap(), ["check"]);
            assert!(NOTIFIED.load(Ordering::Acquire), "the poll took a wait");
            js_event_loop_poll_phases(1);
            assert!(!NOTIFIED.load(Ordering::Acquire), "an idle poll may wait");
        });
    }
}
