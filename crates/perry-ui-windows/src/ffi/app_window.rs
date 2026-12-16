// FFI: app + window lifecycle.
use crate::app;

/// Create an app. title_ptr=raw string, width/height as f64.
/// Returns app handle (i64).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    app::app_create(title_ptr as *const u8, width, height)
}

/// Set the root widget of an app.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
    app::app_set_body(app_handle, root_handle);
}

/// Win32 already ends the message loop when its application window closes.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_quit_on_last_window_close(_app_handle: i64, _value: f64) {}

/// Run the app event loop (blocks until window closes).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(app_handle: i64) {
    app::app_run(app_handle);
}

/// Set a repeating timer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_timer(_app_handle: i64, interval_ms: f64, callback: f64) {
    // Dispatch passes the App handle as the first arg (matching TS surface
    // `appSetTimer(app, intervalMs, callback)`). Without consuming it here
    // the f64 args land in the wrong XMM slots on Win64 ABI.
    app::set_timer(interval_ms, callback);
}
