//! A turn of the program, for a backend whose system owns the run loop. The event loop that the
//! compiler generates never runs there, so only these turns run timers and promises, write a
//! request to the network and collect its answer.

unsafe extern "C" {
    safe fn js_loop_settle_once();
    fn js_run_stdlib_pump();
    safe fn js_loop_turn_nonblocking();
    safe fn js_await_loop_tick_timers() -> i32;
    safe fn js_frame_pump_default() -> i32;
    safe fn js_promise_run_microtasks_await_loop() -> i32;
    /// `out` may be null.
    fn js_gc_step_us(budget_us: u64, out: *mut u8) -> u32;
}

/// Time for a collection that is under way, in microseconds. It leaves the rest of a frame free.
const GC_BUDGET_US: u64 = 2_000;

/// How often a backend with a repeating timer calls [`turn`].
pub const INTERVAL: std::time::Duration = std::time::Duration::from_millis(8);

/// Run on the UI thread. A callback suspended in `App` remains visible to
/// the collector through the program's stack maps and runtime handles.
/// `frames` runs the due `onFrame` callbacks (see [`frames`]).
pub fn turn(frames: impl FnOnce()) {
    js_loop_settle_once();
    unsafe { js_run_stdlib_pump() };
    js_loop_turn_nonblocking();
    // Like await, a host turn yields the enclosing callback's dispatch guard.
    // One phase covers timeouts and intervals. The final drain only runs jobs.
    js_await_loop_tick_timers();
    frames();
    // Last, so that what the steps before it resolve does not wait for the next turn.
    js_promise_run_microtasks_await_loop();
    unsafe { js_gc_step_us(GC_BUDGET_US, std::ptr::null_mut()) };
    crate::geisterhand::pump();
}

/// The `onFrame` callbacks, for a backend that does not follow the refresh of the display.
pub fn frames() {
    js_frame_pump_default();
}
