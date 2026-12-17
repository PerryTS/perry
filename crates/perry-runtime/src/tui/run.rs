//! Render loop: `run(component)` enters interactive mode, calls the
//! user's component closure each frame, paints the result, drains
//! input, and advances async work between frames. Exits when `exit()`
//! is called by the component, an input handler or an async callback.
//!
//! ```typescript
//! run(() => Box([Text("count: " + count.get())]));
//! ```

use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::closure::{js_closure_call0, ClosureHeader};
use crate::value::JSValue;

use super::input::{disable_raw_mode, drain_input, enable_raw_mode, EXIT_FLAG};
use super::state::STATE_DIRTY;

/// Pumps async work only between frames, never inside component construction,
/// and checks `EXIT_FLAG` after every phase so an exit requested by a callback
/// builds no further frame. Dirty is cleared before the frame, so a set made
/// during construction or input dispatch skips the idle sleep.
fn run_frames(mut frame: impl FnMut()) {
    let headless = super::headless::size().is_some();
    while !EXIT_FLAG.load(Ordering::Acquire) {
        #[cfg(not(target_arch = "wasm32"))]
        crate::event_pump::js_loop_turn_bounded(0);
        crate::event_pump::perry_poll();
        if EXIT_FLAG.load(Ordering::Acquire) {
            break;
        }
        STATE_DIRTY.store(false, Ordering::Release);
        // Hooks bind to a per-frame index: slot N is the slot the previous
        // frame's Nth hook saw (#679).
        super::hooks::reset_hook_index();
        frame();
        if EXIT_FLAG.load(Ordering::Acquire) {
            break;
        }
        if headless {
            super::headless::feed_next();
        }
        let _ = drain_input();
        if EXIT_FLAG.load(Ordering::Acquire) {
            break;
        }
        if headless && !STATE_DIRTY.load(Ordering::Acquire) && super::headless::script_exhausted() {
            break;
        }
        if !headless && !STATE_DIRTY.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(16));
        }
    }
}

/// `run(component)` — enter the render loop. The component closure is
/// called every frame and must return a Widget handle.
///
/// Lifecycle:
///   0. With `PERRY_TUI_HEADLESS` set, skip the terminal steps (1, 2, 4) and print the final grid; see `headless.rs`.
///   1. Enable raw mode + spawn the byte reader.
///   2. Clear screen + home cursor.
///   3. Loop:
///      - Advance async work outside component construction; stop on exit.
///      - Clear the previous dirty flag and reset the hook index.
///      - Call component → Widget handle.
///      - Paint into back buffer + flush diff.
///      - Drain pending input bytes (dispatching to useInput handler).
///      - If state was set during the frame or dispatch, re-render immediately.
///      - Otherwise sleep ~16 ms (≈60 fps polling cap).
///      - Exit when EXIT_FLAG is set.
///   4. Restore cooked-mode termios, cursor and the primary screen.
#[unsafe(no_mangle)]
pub extern "C" fn js_perry_tui_run(component: i64) -> f64 {
    if component == 0 {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let component_closure = scope.root_raw_const_ptr(component as *const ClosureHeader);

    let headless = super::headless::size().is_some();
    if headless {
        super::headless::load_script();
    } else {
        // Enter alt screen + clear + hide cursor. (Alt screen via DECSET 1049
        // is widely supported and means we don't pollute the user's primary
        // scrollback with our cell-grid output.)
        {
            use std::io::Write;
            let stdout = std::io::stdout();
            let mut h = stdout.lock();
            let _ = h.write_all(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l");
            let _ = h.flush();
        }
        enable_raw_mode();
    }

    run_frames(|| {
        let widget_v = component_closure
            .across_const::<ClosureHeader, _>(|| {
                component_closure.with_const_ptr(|pointer| {
                    js_closure_call0(pointer, crate::closure::plain_call_receiver())
                })
            })
            .0;
        // Resolve through the handle brand: a non-widget return paints nothing
        // rather than addressing whichever node its low bits name (#340/#341).
        let widget_handle = super::handle_object::tui_widget_id_from_bits(widget_v.to_bits());
        super::ffi::paint_root_for_run(widget_handle);
    });

    if headless {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(super::ffi::headless_grid_text().as_bytes());
        let _ = out.flush();
        return f64::from_bits(JSValue::undefined().bits());
    }

    // Restore terminal state.
    disable_raw_mode();
    {
        use std::io::Write;
        let stdout = std::io::stdout();
        let mut h = stdout.lock();
        // Show cursor + leave alt screen.
        let _ = h.write_all(b"\x1b[?25h\x1b[?1049l");
        let _ = h.flush();
    }

    f64::from_bits(JSValue::undefined().bits())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static CALLBACKS: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn update_state(
        _closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        CALLBACKS.fetch_add(1, Ordering::AcqRel);
        STATE_DIRTY.store(true, Ordering::Release);
        f64::from_bits(JSValue::undefined().bits())
    }

    fn reset() {
        crate::gc::initialize_runtime_fixture();
        EXIT_FLAG.store(false, Ordering::Release);
        STATE_DIRTY.store(false, Ordering::Release);
        CALLBACKS.store(0, Ordering::Release);
    }

    #[test]
    fn timers_progress_without_input_between_frames() {
        let _serial = crate::event_pump::tests::serial();
        let _gc = crate::gc::global_side_table_test_lock();
        reset();
        let callback = crate::closure::js_closure_alloc(crate::fn_info!(update_state, 0), 0);
        let timeout = crate::timer::js_set_timeout_callback(callback as i64, 0.0);
        let interval = unsafe {
            crate::timer::js_set_interval_callback_args(callback as i64, 0.0, std::ptr::null(), 0)
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut frames = 0;
        run_frames(|| {
            frames += 1;
            if CALLBACKS.load(Ordering::Acquire) >= 3 || std::time::Instant::now() > deadline {
                super::super::input::js_perry_tui_exit();
            }
        });
        crate::timer::js_clear_timeout_value(crate::value::js_nanbox_pointer(timeout));
        crate::timer::js_clear_interval_value(crate::value::js_nanbox_pointer(interval));
        assert!(CALLBACKS.load(Ordering::Acquire) >= 3);
        assert!(frames > 0);
    }

    #[test]
    fn promise_microtasks_progress_before_building_a_frame() {
        let _serial = crate::event_pump::tests::serial();
        let _gc = crate::gc::global_side_table_test_lock();
        reset();
        extern "C" fn settled(
            _closure: *const ClosureHeader,
            _this: crate::closure::JsThis,
            _value: f64,
        ) -> f64 {
            CALLBACKS.fetch_add(1, Ordering::AcqRel);
            f64::from_bits(JSValue::undefined().bits())
        }
        let callback = crate::closure::js_closure_alloc(crate::fn_info!(settled, 1), 0);
        let promise = crate::promise::js_promise_resolved(1.0);
        crate::promise::js_promise_then(promise, callback, std::ptr::null());
        run_frames(|| {
            assert_eq!(CALLBACKS.load(Ordering::Acquire), 1);
            super::super::input::js_perry_tui_exit();
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_io_completions_progress_without_input() {
        let _serial = crate::event_pump::tests::serial();
        let _gc = crate::gc::global_side_table_test_lock();
        reset();
        struct LoopGuard;
        impl Drop for LoopGuard {
            fn drop(&mut self) {
                crate::event_pump::reset_net_loop_for_test();
            }
        }
        extern "C" fn connected(completion: *const crate::turnloop_net::NetCompletion) {
            if unsafe { (*completion).kind } == crate::turnloop_net::NET_CONNECT {
                CALLBACKS.fetch_add(1, Ordering::AcqRel);
                STATE_DIRTY.store(true, Ordering::Release);
            }
        }
        extern "C" fn allocate_id() -> i64 {
            2
        }
        assert!(crate::event_pump::install_net_loop_for_test());
        let _loop = LoopGuard;
        assert!(crate::turnloop_net::register_sink(
            31,
            connected,
            allocate_id
        ));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        crate::turnloop_net::tcp_connect(1, 31, listener.local_addr().unwrap(), true).unwrap();
        assert_eq!(crate::turnloop_net::live_handles(), 1);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        run_frames(|| {
            if CALLBACKS.load(Ordering::Acquire) > 0 || std::time::Instant::now() > deadline {
                super::super::input::js_perry_tui_exit();
            }
        });
        assert_eq!(CALLBACKS.load(Ordering::Acquire), 1);
    }

    #[test]
    fn pump_exit_does_not_build_another_frame() {
        let _serial = crate::event_pump::tests::serial();
        let _gc = crate::gc::global_side_table_test_lock();
        reset();
        extern "C" fn exit(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
            super::super::input::js_perry_tui_exit()
        }
        let callback = crate::closure::js_closure_alloc(crate::fn_info!(exit, 0), 0);
        crate::timer::js_set_timeout_callback(callback as i64, 0.0);
        std::thread::sleep(Duration::from_millis(10));
        run_frames(|| panic!("pump requested exit before the frame"));
        assert!(EXIT_FLAG.load(Ordering::Acquire));
    }

    #[test]
    fn dirty_updates_during_a_frame_are_not_erased() {
        let _serial = crate::event_pump::tests::serial();
        let _gc = crate::gc::global_side_table_test_lock();
        reset();
        run_frames(|| {
            STATE_DIRTY.store(true, Ordering::Release);
            super::super::input::js_perry_tui_exit();
        });
        assert!(STATE_DIRTY.load(Ordering::Acquire));
    }
}
