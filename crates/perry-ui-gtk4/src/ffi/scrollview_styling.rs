//! Scroll offsets and widget styling.

use crate::widgets;

/// Scroll to a content offset. Only the vertical one applies.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

/// Set scroll offset.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}
