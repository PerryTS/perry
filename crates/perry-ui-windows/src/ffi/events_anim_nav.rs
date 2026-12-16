//! Hover, pointer events and animation.

use crate::widgets;

/// Set an on-hover callback. As of issue #1868 the callback receives
/// `(isHovering: boolean)` — fires on both enter and leave.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_hover(handle: i64, callback: f64) {
    widgets::set_on_hover(handle, callback);
    crate::pointer::set_on_hover(handle, callback);
}

/// Continuous pointer events (issue #1868). Backed by a per-HWND
/// `SetWindowSubclass` that intercepts the WM_* mouse messages.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_down(handle: i64, callback: f64) {
    crate::pointer::set_on_mouse_down(handle, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_up(handle: i64, callback: f64) {
    crate::pointer::set_on_mouse_up(handle, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_move(handle: i64, callback: f64) {
    crate::pointer::set_on_mouse_move(handle, callback);
}
