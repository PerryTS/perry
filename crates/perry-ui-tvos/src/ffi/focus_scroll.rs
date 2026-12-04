//! Auto-split from `crates/perry-ui-tvos/src/lib.rs`. See `ffi/mod.rs`.

#![allow(clippy::missing_safety_doc)]

use crate::*;

// =============================================================================
// Phase A.4: Focus & Scroll-To
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_focus(handle: i64) {
    widgets::textfield::focus(handle);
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
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, child_handle: i64) {
    widgets::scrollview::scroll_to(scroll_handle, child_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_get_offset(scroll_handle: i64) -> f64 {
    widgets::scrollview::get_offset(scroll_handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, offset: f64) {
    widgets::scrollview::set_offset(scroll_handle, offset);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_refresh_control(scroll_handle: i64, callback: f64) {
    widgets::scrollview::set_refresh_control(scroll_handle, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_end_refreshing(scroll_handle: i64) {
    widgets::scrollview::end_refreshing(scroll_handle);
}
