//! Widgets this system answers in its own way, most of them by doing nothing.

use crate::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // iOS handles tab navigation automatically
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
