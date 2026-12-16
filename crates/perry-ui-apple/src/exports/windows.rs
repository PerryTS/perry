//! Window functions; an app has a single window here.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_icon(_path_ptr: i64) {}

/// Android-only (system Back); no-op here.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_back(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_quit_on_last_window_close(_app_handle: i64, _value: f64) {}
