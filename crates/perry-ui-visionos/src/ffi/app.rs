//! App lifecycle, window limits and the keyboard.

use crate::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_timer(_app_handle: i64, interval_ms: f64, callback: f64) {
    app::set_timer(interval_ms, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    app::app_create(title_ptr as *const u8, width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
    app::app_set_body(app_handle, root_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(app_handle: i64) {
    app::app_run(app_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_min_size(app_handle: i64, w: f64, h: f64) {
    app::set_min_size(app_handle, w, h);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_max_size(app_handle: i64, w: f64, h: f64) {
    app::set_max_size(app_handle, w, h);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_add_keyboard_shortcut(key_ptr: i64, modifiers: f64, callback: f64) {
    app::add_keyboard_shortcut(key_ptr as *const u8, modifiers, callback);
}

// Keyboard event stubs (issue #1864). visionOS hardware keyboard support can
// be implemented later via `pressesBegan:`/`pressesEnded:` on the root view.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_down(_handle: i64, _cb: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_up(_handle: i64, _cb: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_down(_cb: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_up(_cb: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_focus_widget(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_blur_widget(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_is_key_down(_code: f64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_current_modifiers() -> i32 {
    0
}
