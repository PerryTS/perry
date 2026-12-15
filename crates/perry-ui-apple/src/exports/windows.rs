//! Window functions; an app has a single window here.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_create(_title: i64, _width: f64, _height: f64) -> i64 {
    0 // stub — iOS uses UIScene for multi-window
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_set_body(_window: i64, _widget: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_show(_window: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_close(_window: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_hide(_window: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_set_size(_window: i64, _w: f64, _h: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_on_focus_lost(_window: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_on_terminate(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_on_activate(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_icon(_path_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_size(_app: i64, _w: f64, _h: f64) {}

/// Android-only (system Back); no-op here.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_back(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_frameless(_app_handle: i64, _value: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_level(_app_handle: i64, _value_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_transparent(_app_handle: i64, _value: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_vibrancy(_app_handle: i64, _value_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_activation_policy(_app_handle: i64, _value_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_quit_on_last_window_close(_app_handle: i64, _value: f64) {}

/// Issue #1280 — windowState is a desktop concept; iOS apps always fill the
/// screen. Stub keeps the linker happy.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_window_state(_app_handle: i64, _value_ptr: i64) {}

/// Frame persistence only applies to repositionable desktop windows.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_frame_autosave_name(_app_handle: i64, _value_ptr: i64) {}
