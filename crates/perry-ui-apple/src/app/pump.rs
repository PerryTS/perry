//! Runs JavaScript while UIKit owns the run loop: the pump that drives timers,
//! promises, frames and I/O, and the timers of `appSetTimer`.

use std::cell::RefCell;
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::NSObject;

use crate::crash_log::catch_callback_panic;
use crate::ffi::{js_nanbox_get_pointer, js_promise_run_microtasks, js_run_stdlib_pump};

thread_local! {
    static TIMER_CALLBACKS: RefCell<HashMap<usize, f64>> = RefCell::new(HashMap::new());
}

unsafe extern "C" {
    fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    fn js_callback_timer_tick() -> i32;
    fn js_interval_timer_tick() -> i32;
    fn js_frame_pump_default() -> i32;
    fn js_loop_settle_once();
    fn js_loop_turn_nonblocking();
    /// Spends up to `budget_us` on an active collection; `out` may be null.
    fn js_gc_step_us(budget_us: u64, out: *mut u8) -> u32;
}

pub(super) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    TIMER_CALLBACKS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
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
                    #[cfg(feature = "geisterhand")]
                    {
                        unsafe extern "C" { fn perry_geisterhand_pump(); }
                        perry_geisterhand_pump();
                    }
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

pub struct PerryTimerTargetIvars {
    callback_key: std::cell::Cell<usize>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryTimerTarget"]
    #[ivars = PerryTimerTargetIvars]
    pub struct PerryTimerTarget;

    impl PerryTimerTarget {
        #[unsafe(method(timerFired:))]
        fn timer_fired(&self, _sender: &AnyObject) {
            // Drain resolved promises, then run microtasks (.then callbacks)
            unsafe {
                js_run_stdlib_pump();
                js_promise_run_microtasks();
            }

            let key = self.ivars().callback_key.get();
            let closure_f64 = TIMER_CALLBACKS.with(|cbs| {
                cbs.borrow().get(&key).copied()
            });
            if let Some(closure_f64) = closure_f64 {
                let closure_ptr = unsafe { js_nanbox_get_pointer(closure_f64) };
                unsafe {
                    js_closure_call0(closure_ptr as *const u8, perry_ffi::JsThis::UNDEFINED);
                }
            }
        }
    }
);

impl PerryTimerTarget {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(PerryTimerTargetIvars {
            callback_key: std::cell::Cell::new(0),
        });
        unsafe { msg_send![super(this), init] }
    }
}

/// Set a recurring timer. interval_ms is in milliseconds.
/// The timer calls js_run_stdlib_pump() then invokes the callback.
pub fn set_timer(interval_ms: f64, callback: f64) {
    let interval_secs = interval_ms / 1000.0;

    unsafe {
        let target = PerryTimerTarget::new();
        let target_addr = Retained::as_ptr(&target) as usize;
        target.ivars().callback_key.set(target_addr);

        TIMER_CALLBACKS.with(|cbs| {
            cbs.borrow_mut().insert(target_addr, callback);
        });

        // NSTimer.scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:
        let sel = Sel::register(c"timerFired:");
        let _: Retained<AnyObject> = msg_send![
            objc2::class!(NSTimer),
            scheduledTimerWithTimeInterval: interval_secs,
            target: &*target,
            selector: sel,
            userInfo: std::ptr::null::<AnyObject>(),
            repeats: true
        ];

        // Keep the target alive
        std::mem::forget(target);
    }
}
