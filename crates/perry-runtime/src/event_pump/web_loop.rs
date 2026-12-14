//! A browser can drive a live guest only after its entry frame has unwound.

/// Run one nonblocking turn and return milliseconds to the next wake, or -1
/// when idle. Only call at a host boundary, never from a suspended JS frame.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_loop_turn() -> f64 {
    use crate::promise::microtasks::js_promise_run_microtasks_event_loop as checkpoint;
    use crate::timer;

    checkpoint();
    timer::js_event_loop_timers_phase();
    crate::stdlib_pump::js_run_stdlib_pump();
    super::js_event_loop_poll_nowait();
    timer::js_event_loop_poll_callbacks();
    timer::js_event_loop_check_phase();
    super::js_event_loop_close_phase();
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
    use crate::closure::{js_closure_alloc, ClosureHeader, JsThis};
    use crate::timer;
    use std::sync::Mutex;

    static ORDER: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

    macro_rules! callback {
        ($phase:ident) => {{
            extern "C" fn $phase(_: *const ClosureHeader, _: JsThis) -> f64 {
                ORDER.lock().unwrap().push(stringify!($phase));
                0.0
            }
            js_closure_alloc(crate::fn_info!($phase, 0), 0) as i64
        }};
    }

    #[test]
    fn web_turn_drains_ready_phases_in_order_then_sleeps() {
        crate::test_support::isolated_test(|| {
            crate::gc::js_gc_init();
            timer::schedule_native_callback(callback!(poll), &[], "FSREQCALLBACK");
            // Completions staged in one poll become ready in the next.
            timer::js_event_loop_poll_callbacks();
            timer::schedule_native_immediate(callback!(check), &[], "Immediate");
            timer::schedule_native_turn(callback!(timer), "FSREQCALLBACK");
            crate::builtins::js_queue_microtask(callback!(microtask));
            assert_eq!(perry_web_loop_turn(), -1.0);
            assert_eq!(
                *ORDER.lock().unwrap(),
                ["microtask", "timer", "poll", "check"]
            );
        });
    }
}
