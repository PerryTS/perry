//! Runs JavaScript while UIKit owns the run loop: the pump that drives timers,
//! promises, frames and I/O.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread};
use objc2_foundation::NSObject;

use crate::crash_log::catch_callback_panic;

unsafe extern "C" {
    fn js_run_stdlib_pump();
    fn js_promise_run_microtasks() -> i32;
    fn js_callback_timer_tick() -> i32;
    fn js_interval_timer_tick() -> i32;
    fn js_frame_pump_default() -> i32;
    fn js_loop_settle_once();
    fn js_loop_turn_nonblocking();
    /// Spends up to `budget_us` on an active collection; `out` may be null.
    fn js_gc_step_us(budget_us: u64, out: *mut u8) -> u32;
}

/// Start the pump: one tick every 8 ms, about 120 Hz.
pub(super) fn start() {
    let target = PerryPumpTarget::new();
    let _: Retained<AnyObject> = unsafe {
        msg_send![
            objc2::class!(NSTimer),
            scheduledTimerWithTimeInterval: 0.008f64,
            target: &*target,
            selector: Sel::register(c"pump:"),
            userInfo: std::ptr::null::<AnyObject>(),
            repeats: true
        ]
    };
}

pub struct PerryPumpTargetIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryPumpTarget"]
    #[ivars = PerryPumpTargetIvars]
    pub struct PerryPumpTarget;

    impl PerryPumpTarget {
        #[unsafe(method(pump:))]
        fn pump(&self, _sender: &AnyObject) {
            catch_callback_panic("pump", std::panic::AssertUnwindSafe(|| {
                // #7763: the default-mode timer resumes while UIScrollView is
                // decelerating. Do not let JS-driven widget mutations overlap
                // UIKit's touch-scroll layout transaction.
                if crate::uikit::scrollview::defer_runtime_pump_for_touch_scroll() {
                    return;
                }
                unsafe {
                    js_callback_timer_tick();
                    js_interval_timer_tick();
                    js_frame_pump_default();
                    js_promise_run_microtasks();
                    // UIKit never returns to the generated event loop, so only
                    // these turns write a fetch, node:net or node:http request
                    // and collect its answer.
                    js_loop_settle_once();
                    js_run_stdlib_pump();
                    js_loop_turn_nonblocking();
                    // No JS frame is on the stack here, so this is a precise-root
                    // safepoint: 2 ms a tick pays the collector's debt in slices.
                    js_gc_step_us(2_000, std::ptr::null_mut());
                    perry_ui::geisterhand::pump();
                }
                #[cfg(target_os = "ios")]
                super::root_health::check();
            }));
        }
    }
);

impl PerryPumpTarget {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryPumpTargetIvars);
        unsafe { msg_send![super(this), init] }
    }
}
