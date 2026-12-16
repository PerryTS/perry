//! Text fields, buttons and other controls.

use super::*;

/// Create a Form container. Returns widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_form_create() -> i64 {
    widgets::form::form_create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_create(label_ptr: i64, on_press: f64) -> i64 {
    widgets::button::create(label_ptr as *const u8, on_press)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textarea_create(placeholder_ptr: i64, on_change: f64) -> i64 {
    widgets::textarea::create(placeholder_ptr as *const u8, on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textarea_set_string(handle: i64, text_ptr: i64) {
    widgets::textarea::set_string(handle, text_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textarea_get_string(handle: i64) -> i64 {
    widgets::textarea::get_string(handle) as i64
}

/// Set an existing Toggle's on/off state (issue #5076). `on` is 0 for
/// off, non-zero for on.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_set_state(handle: i64, on: i64) {
    widgets::toggle::set_state(handle, on);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_font_family(_handle: i64, _family_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::button::set_text_color(handle, r, g, b, a);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_image(handle: i64, name_ptr: i64, point_size: f64) {
    widgets::button::set_image(handle, name_ptr as *const u8, point_size);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_content_tint_color(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    widgets::button::set_content_tint_color(handle, r, g, b, a);
}

// The input type selects a browser keyboard (web only); a native field keeps its own.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_input_type(_handle: i64, _input_type: i64) {}

// Selection control is currently macOS-specific; retain the shared UI ABI.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_selection_range(_handle: i64, _start: f64, _end: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_start(_handle: i64) -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_end(_handle: i64) -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_string(handle: i64) -> i64 {
    widgets::textfield::get_string_value(handle) as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_submit(handle: i64, on_submit: f64) {
    widgets::textfield::set_on_submit(handle, on_submit);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_focus(handle: i64, on_focus: f64) {
    // TODO: implement iOS textfield focus observer
    let _ = (handle, on_focus);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_blur_all() {
    // TODO: implement iOS blur
}

perry_ui::export_inputs!(crate::uikit);
