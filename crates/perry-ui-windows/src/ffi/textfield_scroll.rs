// FFI: TextField + ScrollView property setters.
use crate::widgets;

/// Scroll to a content offset. Windows ScrollView is vertical-only.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

/// Set scroll offset.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_wraps(_handle: i64, _max_width: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // Win32 handles tab navigation via WS_TABSTOP style (set by default)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_focus(_handle: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_blur_all() {}
