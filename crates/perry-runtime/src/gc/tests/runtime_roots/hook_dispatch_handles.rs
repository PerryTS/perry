use super::*;

extern "C" fn test_current_async_id(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::async_hooks::js_async_hooks_execution_async_id()
}

/// A `setTimeout(f, 0)` is a 1 ms timer (node's `Timeout` floor), due once
/// the loop clock has moved past the millisecond it was scheduled in.
fn wait_for_zero_delay_timers() {
    std::thread::sleep(std::time::Duration::from_millis(2));
}
