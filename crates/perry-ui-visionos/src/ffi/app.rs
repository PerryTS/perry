//! App lifecycle, and the keyboard calls visionOS does not answer.

use crate::app;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, _width: f64, _height: f64) -> i64 {
    perry_ui_apple::app::app_create(title_ptr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(_app_handle: i64) {
    app::app_run();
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
