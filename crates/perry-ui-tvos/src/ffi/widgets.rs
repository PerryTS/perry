//! Widgets this system answers in its own way, most of them by doing nothing.

use crate::*;

/// Combobox stub (#475). tvOS focus model + remote-driven picker UI
/// has no native filterable-dropdown; falls back to text field.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_create(initial_ptr: i64, on_change: f64) -> i64 {
    perry_ui_textfield_create(initial_ptr, on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_add_item(_handle: i64, _value_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_set_value(_handle: i64, _value_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_get_value(_handle: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

/// A Link is its text: the focus engine never reaches a label, so nothing can activate it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, _href_ptr: i64) -> i64 {
    perry_ui_text_create(text_ptr)
}

/// Rich tooltip stub (issue #479). tvOS has no hover/long-press
/// presentation primitives — focus model is different. Future
/// iteration could surface as a focused-state overlay.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_rich_tooltip(
    _handle: i64,
    _content_handle: i64,
    _hover_delay_ms: f64,
) {
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_refresh_control(_handle: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_end_refreshing(_handle: i64) {}

// --- WebView (issue #658) — stub on this platform; link-stability shape
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_show_toast(_msg_ptr: i64) {}

perry_ui::export_radio_group!();
perry_ui::export_wheel_picker_as_picker!(perry_ui_apple::uikit::picker);
