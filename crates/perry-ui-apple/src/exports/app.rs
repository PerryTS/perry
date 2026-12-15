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

/// The system sizes the window.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_min_size(_app_handle: i64, _w: f64, _h: f64) {}

/// The system sizes the window.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_max_size(_app_handle: i64, _w: f64, _h: f64) {}

/// Not implemented: it needs a `UIKeyCommand` per shortcut.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_add_keyboard_shortcut(_key_ptr: i64, _modifiers: f64, _callback: f64) {}
