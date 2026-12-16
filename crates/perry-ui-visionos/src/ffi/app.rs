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
