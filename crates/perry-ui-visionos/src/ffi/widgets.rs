//! Widgets this system answers in its own way, most of them by doing nothing.

use crate::*;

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

// Issue #478 — Rich text editor — visionOS impl via UITextView.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_create(w: f64, h: f64, cb: f64) -> i64 {
    widgets::rich_text::create(w, h, cb)
}

/// RadioGroup shares Picker's API and index callback; the radio buttons exist on the
/// web target only. This backend shows its wheel picker: its Picker is a label that
/// never calls back.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_create(on_change: f64) -> i64 {
    perry_ui_wheel_picker_create(on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_add_item(handle: i64, title_ptr: i64) {
    perry_ui_wheel_picker_add_item(handle, title_ptr);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_set_selected(handle: i64, index: i64) {
    perry_ui_wheel_picker_set_selected(handle, index);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_get_selected(handle: i64) -> i64 {
    perry_ui_wheel_picker_get_selected(handle)
}
