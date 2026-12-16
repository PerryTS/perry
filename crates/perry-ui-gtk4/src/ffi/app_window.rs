// FFI: app + window lifecycle (multi-window).
use crate::app;

// =============================================================================
// FFI exports — these are the functions called from codegen-generated code
// =============================================================================

/// Create an app. title_ptr=raw string, width/height as f64.
/// Returns app handle (i64).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    let result = app::app_create(title_ptr as *const u8, width, height);
    result
}

/// Set the root widget of an app.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
    app::app_set_body(app_handle, root_handle);
}

/// GTK applications already quit when their final window closes.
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
    app::set_timer(interval_ms, callback);
}
