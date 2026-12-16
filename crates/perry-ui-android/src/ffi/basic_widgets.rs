//! The app, text, buttons, stacks and accessibility.

use crate::{app, widgets};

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

/// A caption that also names `field` for a screen reader.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, field: i64) -> i64 {
    let handle = widgets::text::create(text_ptr as *const u8);
    widgets::set_label_for(handle, field);
    handle
}

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    let text = unsafe { app::str_from_header(text_ptr as *const u8) };
    widgets::accessibility::set_label(handle, &text);
}

/// A Link is its text; a tap opens its URL.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
    let href = unsafe { app::str_from_header(href_ptr as *const u8) };
    let handle = widgets::text::create(text_ptr as *const u8);
    let open = perry_ui::link::open_link_callback(href, super::perry_system_open_url);
    widgets::set_on_click(handle, open);
    handle
}
/// Set an existing Toggle's on/off state (issue #5076). `on` is 0 for
/// off, non-zero for on.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_set_state(handle: i64, on: i64) {
    widgets::toggle::set_state(handle, on);
}
