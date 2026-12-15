//! App lifecycle and the widgets only iOS answers.

use crate::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, _width: f64, _height: f64) -> i64 {
    crate::gc::ensure_registered();
    perry_ui_apple::app::app_create(title_ptr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(_app_handle: i64) {
    app::app_run();
}

/// A Link is its text; a click opens its URL.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
    let href = unsafe { perry_ffi::copy_string_from_raw(href_ptr as *const u8) };
    let handle = perry_ui_text_create(text_ptr);
    let open = perry_ui::link::open_link_callback(href, perry_system_open_url);
    widgets::set_on_click(handle, open);
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // iOS handles tab navigation automatically
}
