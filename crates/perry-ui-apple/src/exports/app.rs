//! The app: its root widget, its timers and its window limits.

use crate::app;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(_app_handle: i64, root_handle: i64) {
    app::app_set_body(root_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_timer(_app_handle: i64, interval_ms: f64, callback: f64) {
    app::set_timer(interval_ms, callback);
}
