//! One turn runs a due timer, the frame that it asks for and the promise job of that frame.

#[cfg(target_os = "macos")]
fn main() {
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }
    fn saw(what: &'static str) -> f64 {
        SEEN.with_borrow_mut(|seen| seen.push(what));
        0.0
    }
    fn closure(info: *const perry_runtime::closure::JsFunctionInfo) -> i64 {
        js_closure_alloc(info, 0) as i64
    }
    extern "C" fn timer(_: *const ClosureHeader, _: JsThis) -> f64 {
        perry_runtime::frame::js_on_frame_callback(closure(perry_runtime::fn_info!(frame, 2)));
        saw("timer")
    }
    extern "C" fn frame(_: *const ClosureHeader, _: JsThis, _time: f64, _delta: f64) -> f64 {
        perry_runtime::builtins::js_queue_microtask(closure(perry_runtime::fn_info!(job, 0)));
        saw("frame")
    }
    extern "C" fn job(_: *const ClosureHeader, _: JsThis) -> f64 {
        saw("job")
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_pump: test");
        return;
    }
    perry_runtime::timer::js_set_timeout_callback(closure(perry_runtime::fn_info!(timer, 0)), 1.0);
    std::thread::sleep(std::time::Duration::from_millis(5));
    perry_ui::pump::turn(perry_ui::pump::frames);
    SEEN.with_borrow(|seen| assert_eq!(*seen, ["timer", "frame", "job"]));
    println!("PASS native pump");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
