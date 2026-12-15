use jni::JValue;
use std::cell::RefCell;

use crate::jni_bridge;
use crate::widgets;

unsafe extern "C" {
    fn __android_log_print(prio: i32, tag: *const u8, fmt: *const u8, ...) -> i32;
    fn js_stdlib_process_pending();
}

thread_local! {
    static PENDING_CONFIG: RefCell<Option<AppConfig>> = RefCell::new(None);
    static PENDING_BODY: RefCell<Option<i64>> = RefCell::new(None);
}

struct AppConfig {
    _title: String,
    _width: f64,
    _height: f64,
}

/// Extract a &str from a *const StringHeader pointer (Perry runtime string format).
pub(crate) use perry_ffi::copy_string_from_raw as str_from_header;

/// Create an app. Stores config for deferred creation. Returns app handle (i64).
pub fn app_create(title_ptr: *const u8, width: f64, height: f64) -> i64 {
    crate::gc::ensure_registered();
    let title = if title_ptr.is_null() {
        "Perry App".to_string()
    } else {
        unsafe { str_from_header(title_ptr) }.to_string()
    };

    let w = if width > 0.0 { width } else { 400.0 };
    let h = if height > 0.0 { height } else { 300.0 };

    PENDING_CONFIG.with(|c| {
        *c.borrow_mut() = Some(AppConfig {
            _title: title,
            _width: w,
            _height: h,
        });
    });

    1 // Single app handle
}

/// Global body handle — set from any thread, read from any thread.
/// Workaround: Perry's App() intrinsic extracts the body handle using
/// js_nanbox_get_pointer, which returns 0 for NaN-boxed integers (widget handles
/// are small integers, not heap pointers). We store the last widget added via
/// widgetAddChild as a fallback.
static GLOBAL_BODY: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Whether app_set_body has been called (initial build complete).
/// Widget handle truncation in clear_children is only safe AFTER the initial build,
/// because during init, clearChildren may be called on non-root containers (e.g.
/// refreshing a list) while sibling widgets haven't been created yet.
static APP_INITIALIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set the root widget (body) of the app.
pub fn app_set_body(_app_handle: i64, root_handle: i64) {
    unsafe {
        __android_log_print(
            3,
            b"PerryApp\0".as_ptr(),
            b"app_set_body: root_handle=%lld\0".as_ptr(),
            root_handle,
        );
    }
    if root_handle > 0 {
        GLOBAL_BODY.store(root_handle, std::sync::atomic::Ordering::Relaxed);
    }
    APP_INITIALIZED.store(true, std::sync::atomic::Ordering::Relaxed);
    PENDING_BODY.with(|b| {
        *b.borrow_mut() = Some(root_handle);
    });
}

/// Called from widgetClearChildren to track which handle is the root.
/// The first widget that has clearChildren called on it is likely the root.
pub fn track_root_candidate(handle: i64) {
    // Only set if not already set by app_set_body
    let current = GLOBAL_BODY.load(std::sync::atomic::Ordering::Relaxed);
    if current == 0 {
        GLOBAL_BODY.store(handle, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Get the current root body handle (used by clear_children to decide whether to truncate).
pub fn get_root_handle() -> i64 {
    GLOBAL_BODY.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the app has completed its initial build (app_set_body called).
pub fn is_initialized() -> bool {
    APP_INITIALIZED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Attach the root widget to the Activity's content view.
/// Called from the native init thread after all widgets are built.
/// Posts to the UI thread to add the root view to the FrameLayout.
fn attach_root_to_activity() {
    unsafe {
        __android_log_print(
            3,
            b"PerryApp\0".as_ptr(),
            b"attach_root_to_activity: called\0".as_ptr(),
        );
    }
    // Get root handle: prefer PENDING_BODY, fall back to GLOBAL_BODY
    let mut root_handle = PENDING_BODY.with(|b| b.borrow().unwrap_or(0));
    // If body handle is invalid (0), use the global fallback
    if root_handle <= 0 {
        root_handle = GLOBAL_BODY.load(std::sync::atomic::Ordering::Relaxed);
    }
    unsafe {
        __android_log_print(
            3,
            b"PerryApp\0".as_ptr(),
            b"attach_root_to_activity: final root_handle=%lld\0".as_ptr(),
            root_handle,
        );
    }
    if root_handle > 0 {
        if let Some(root_ref) = widgets::get_widget(root_handle) {
            jni_bridge::with_env(|env| {
                let root_obj = root_ref.as_obj();
                let bridge_class =
                    jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
                let bridge_cls: &jni::objects::JClass = &bridge_class;
                let _ = env.call_static_method(
                    bridge_cls,
                    jni::jni_str!("setContentView"),
                    jni::jni_sig!("(Landroid/view/View;)V"),
                    &[JValue::Object(root_obj)],
                );
                unsafe {
                    __android_log_print(
                        3,
                        b"PerryApp\0".as_ptr(),
                        b"attach_root_to_activity: setContentView called\0".as_ptr(),
                    );
                }
            })
        }
    }
}

unsafe extern "C" {
    fn js_set_event_loop_host_driven(v: i32);
    fn js_callback_timer_tick() -> i32;
    fn js_interval_timer_tick() -> i32;
    fn js_promise_run_microtasks() -> i32;
    fn js_frame_pump_default() -> i32;
    // perry-runtime's embedder GC stepper: spends up to `budget_us`
    // advancing an ACTIVE budgeted collection in bounded work units; a
    // cheap status probe when no cycle is active (out=null is allowed).
    fn js_gc_step_us(budget_us: u64, out: *mut u8) -> u32;
}

/// Start the timer pump that drives setInterval/setTimeout/Promise callbacks.
/// Uses PerryBridge.startPumpTimer to create a Handler-based repeating timer
/// on the UI thread. Timer state is now global (Mutex-protected, not TLS),
/// so timers registered on the perry-native thread are visible from the UI thread.
fn start_timer_pump() {
    unsafe {
        __android_log_print(
            3,
            b"PerryApp\0".as_ptr(),
            b"start_timer_pump: setting up 8ms pump\0".as_ptr(),
        );
    }

    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 16);

        let bridge_class =
            jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let bridge_cls: &jni::objects::JClass = &bridge_class;

        // Register the pump timer — fires every 8ms, calls nativePumpTick on UI thread
        let _ = env.call_static_method(
            bridge_cls,
            jni::jni_str!("startPumpTimer"),
            jni::jni_sig!("(J)V"),
            &[jni::JValue::Long(8)], // 8ms interval
        );

        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

/// Counter for throttled pump tick logging
static PUMP_TICK_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Called from JNI on every pump tick (8ms). Drives the Perry runtime timers.
/// Timer state is global (Mutex-protected), so this works from the UI thread
/// even though timers were registered on the perry-native thread.
#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryBridge_nativePumpTick(
    _env: jni::EnvUnowned,
    _class: jni::objects::JClass,
) {
    let count = PUMP_TICK_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if count < 5 || count % 500 == 0 {
        unsafe {
            __android_log_print(
                3,
                b"PerryPump\0".as_ptr(),
                b"nativePumpTick count=%llu\0".as_ptr(),
                count,
            );
        }
    }
    unsafe {
        // One non-blocking turn of the native event loop: fetch / net / http
        // complete on turnloop NET completions that only a loop turn
        // collects. CLI programs turn it in `js_wait_for_event`; this pump
        // owns the UI thread instead, so without this no network I/O ever
        // finishes and `await fetch(...)` hangs (same fix as iOS / macOS).
        {
            unsafe extern "C" {
                fn js_loop_settle_once();
            }
            js_loop_settle_once();
        }
        js_stdlib_process_pending();
        crate::ws::js_ws_process_pending();
        // Turn this thread's turnloop: fetch / node:http progress only on a turn.
        {
            unsafe extern "C" {
                fn js_loop_turn_nonblocking();
            }
            js_loop_turn_nonblocking();
        }
        js_callback_timer_tick();
        js_interval_timer_tick();
        // Issue #1865: perry/ui `onFrame` display-link callbacks. Real
        // Choreographer.postFrameCallback wiring is a follow-up; for now
        // the same 8ms pump drives one-shot frame callbacks.
        js_frame_pump_default();
        js_promise_run_microtasks();
        // #6183 (2026-07-09 GC audit): spend a bounded idle budget on any
        // active budgeted GC cycle at the pump boundary — the JS stack is
        // fully unwound here, so this is a precise-root safepoint. A 2 ms
        // slice per 8 ms tick drains collection debt incrementally instead of
        // letting an alloc-point collection land unbounded on this (UI)
        // thread mid-interaction.
        js_gc_step_us(2_000, std::ptr::null_mut());
    }
    // Render each canvas that received draw calls during this tick once —
    // all canvas calls between two pump ticks form one frame.
    crate::widgets::canvas::flush_dirty();
    // perry/media (#351) — drive state polling on the UI thread so the
    // PLAYERS thread_local stays consistent with where create_player
    // stored entries. Internally throttled to ~10 Hz.
    crate::media_playback::pump_tick();
    #[cfg(feature = "geisterhand")]
    {
        unsafe extern "C" {
            fn perry_geisterhand_pump();
        }
        unsafe {
            perry_geisterhand_pump();
        }
    }
}

/// Run the app event loop.
/// On Android, the event loop is the Activity lifecycle managed by the system.
/// This just attaches the root widget to the Activity and starts the timer pump.
/// Unlike macOS/iOS, this does NOT block — the Activity keeps running.
pub fn app_run(_app_handle: i64) {
    unsafe {
        __android_log_print(3, b"PerryApp\0".as_ptr(), b"app_run: called\0".as_ptr());
    }

    // The Activity owns the run loop and the pump (nativePumpTick) turns the
    // event loop, timers and microtasks, as on watchOS. Without this flag the
    // generated entry, once App() returns here, runs the CLI drain loop
    // (parking the UI thread while a timer or fetch is live) and then the
    // process-exit epilogue, which destroys this thread's event loop and frees
    // its Map/Set storage while the app keeps running.
    perry_runtime::event_pump::js_set_event_loop_host_driven(1);

    // Phase 2 v3.3: register cross-platform showToast / setText handlers.
    // Forwards perry_arkts_show_toast → PerryBridge.showToast (UI-thread
    // Toast.makeText) and perry_arkts_set_text → TextView.setText via JNI.
    register_cross_platform_text_handlers();

    // main() runs on the UI thread (PerryActivity.startNative), and the 8 ms
    // pump below drives timers / promise jobs from the Looper. Like watchOS,
    // tell the generated entry to return to the host instead of entering its
    // own event loop: with a live timer that loop would never return and the
    // UI thread would never get back to the Looper (blank, then ANR).
    unsafe { js_set_event_loop_host_driven(1) };

    // Attach the root widget to the Activity
    attach_root_to_activity();

    // Start the timer pump for setInterval/setTimeout/Promise callbacks.
    // Timer state is now global (Mutex), so the UI thread pump can see
    // timers registered by the perry-native thread.
    start_timer_pump();

    // Register UI function pointers for geisterhand dispatch
    #[cfg(feature = "geisterhand")]
    {
        unsafe extern "C" {
            fn perry_geisterhand_register_state_set(f: extern "C" fn(i64, f64));
            fn perry_geisterhand_register_screenshot_capture(
                f: extern "C" fn(*mut usize) -> *mut u8,
            );
            fn perry_geisterhand_register_textfield_set_string(f: extern "C" fn(i64, i64));
            fn perry_geisterhand_register_apply_style(
                f: extern "C" fn(i64, u32, f64, f64, f64, f64),
            );
        }
        unsafe {
            perry_geisterhand_register_state_set(crate::state::perry_ui_state_set);
            perry_geisterhand_register_screenshot_capture(
                crate::screenshot::perry_ui_screenshot_capture,
            );
            perry_geisterhand_register_textfield_set_string(crate::perry_ui_textfield_set_string);
            perry_geisterhand_register_apply_style(crate::geisterhand_style::apply_style);
        }
    }

    // On Android we must NOT block — the Activity lifecycle IS the event loop.
}

// ============================================================================
// Phase 2 v3.3: cross-platform showToast / setText wiring.
// ============================================================================

unsafe extern "C" {
    fn js_register_show_toast_handler(f: extern "C" fn(msg_ptr: *const u8, msg_len: usize));
    fn js_register_set_text_handler(
        f: extern "C" fn(id_ptr: *const u8, id_len: usize, val_ptr: *const u8, val_len: usize),
    );
    fn js_register_text_id_handler(
        f: extern "C" fn(widget_handle: i64, id_ptr: *const u8, id_len: usize),
    );
    /// Issue #535 Layer 2 — `js_state_set` calls this for every NavStack
    /// route bound to the changed state's synth id. Defined in
    /// `perry-runtime/src/ui_text_registry.rs`'s `NAVSTACK_REGISTRY` block.
    fn js_register_widget_hidden_handler(f: extern "C" fn(widget_handle: i64, hidden: i32));
    fn js_register_foreach_render_handler(
        f: extern "C" fn(container_handle: i64, render_closure: f64, count: f64),
    );
    fn js_register_foreach_keyed_handler(
        f: extern "C" fn(container_handle: i64, key_closure: f64, render_closure: f64, items: f64),
    );
}

extern "C" fn foreach_render_handler(container_handle: i64, render_closure: f64, count: f64) {
    crate::state::ready();
    perry_ui::reactive::foreach_render_handler(container_handle, render_closure, count);
}

extern "C" fn foreach_keyed_handler(
    container_handle: i64,
    key_closure: f64,
    render_closure: f64,
    items: f64,
) {
    crate::state::ready();
    perry_ui::reactive::foreach_keyed_handler(container_handle, key_closure, render_closure, items);
}

extern "C" fn navstack_set_widget_hidden(widget_handle: i64, hidden: i32) {
    crate::widgets::set_hidden(widget_handle, hidden != 0);
}

fn register_cross_platform_text_handlers() {
    unsafe {
        js_register_show_toast_handler(widgets::toast::show_toast_handler);
        js_register_set_text_handler(widgets::text_registry::set_text_handler);
        js_register_text_id_handler(widgets::text_registry::register_text_id_handler);
        js_register_widget_hidden_handler(navstack_set_widget_hidden);
        js_register_foreach_render_handler(foreach_render_handler);
        js_register_foreach_keyed_handler(foreach_keyed_handler);
    }
}

/// Called when the Activity is destroyed. No-op since App() doesn't block on Android.
pub fn signal_shutdown() {
    // Nothing to do — App() returns immediately on Android.
}

/// Set minimum window size (no-op on Android).
pub fn set_min_size(_app_handle: i64, _w: f64, _h: f64) {
    // No-op on Android
}

/// Set maximum window size (no-op on Android).
pub fn set_max_size(_app_handle: i64, _w: f64, _h: f64) {
    // No-op on Android
}

/// Add a keyboard shortcut.
/// On Android, this is handled via dispatchKeyEvent in the Activity.
/// For now, store the binding and the Activity will check against it.
pub fn add_keyboard_shortcut(_key_ptr: *const u8, _modifiers: f64, _callback: f64) {
    // Stub — Android hardware keyboard shortcuts are uncommon.
    // Could be implemented via onKeyDown in PerryActivity if needed.
}

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

thread_local! {
    static ON_ACTIVATE_CALLBACK: RefCell<Option<f64>> = RefCell::new(None);
    static ON_TERMINATE_CALLBACK: RefCell<Option<f64>> = RefCell::new(None);
}

/// Set a repeating timer via PerryBridge.setTimer.
pub fn set_timer(interval_ms: f64, callback: f64) {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 16);

        let cb_key = crate::callback::register(callback);
        let bridge_class =
            jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());

        let bridge_cls: &jni::objects::JClass = &bridge_class;
        let _ = env.call_static_method(
            bridge_cls,
            jni::jni_str!("setTimer"),
            jni::jni_sig!("(JJ)V"),
            &[JValue::Long(cb_key), JValue::Long(interval_ms as i64)],
        );

        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

/// Register callback for app activation (resume).
pub fn on_activate(callback: f64) {
    ON_ACTIVATE_CALLBACK.with(|c| {
        *c.borrow_mut() = Some(callback);
    });
}

/// Register callback for app termination (destroy).
pub fn on_terminate(callback: f64) {
    ON_TERMINATE_CALLBACK.with(|c| {
        *c.borrow_mut() = Some(callback);
    });
}

pub(crate) fn scan_android_app_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    ON_ACTIVATE_CALLBACK.with(|slot| {
        if let Some(callback) = slot.borrow_mut().as_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
    ON_TERMINATE_CALLBACK.with(|slot| {
        if let Some(callback) = slot.borrow_mut().as_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

/// Called from JNI when Activity resumes.
pub fn handle_activate() {
    ON_ACTIVATE_CALLBACK.with(|c| {
        if let Some(callback) = *c.borrow() {
            // Unbox NaN-boxed closure (same as callback.rs / iOS/macOS).
            let ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
            if ptr.is_null() {
                return;
            }
            unsafe {
                js_closure_call1(ptr, perry_ffi::JsThis::UNDEFINED, 0.0);
            }
        }
    });
}

/// Called from JNI when Activity is destroyed.
pub fn handle_terminate() {
    ON_TERMINATE_CALLBACK.with(|c| {
        if let Some(callback) = *c.borrow() {
            // Unbox NaN-boxed closure — see invoke0 / callback.rs for details.
            let ptr = unsafe { js_nanbox_get_pointer(callback) } as *const u8;
            if ptr.is_null() {
                return;
            }
            unsafe {
                js_closure_call1(ptr, perry_ffi::JsThis::UNDEFINED, 0.0);
            }
        }
    });
}
