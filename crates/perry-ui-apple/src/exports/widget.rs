//! Setters every widget accepts.

use super::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_overlay(_parent_handle: i64, _child_handle: i64) {
    // Stub — iOS would use addSubview directly
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_overlay_frame(
    _handle: i64,
    _x: f64,
    _y: f64,
    _w: f64,
    _h: f64,
) {
    // Stub
}

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    widgets::set_accessibility_label(handle, text_ptr as *const u8);
}

#[cfg(not(target_os = "tvos"))]
perry_ui::export_rich_tooltip!(crate::uikit);
perry_ui::export_styling!(crate::uikit);
perry_ui::export_pointer!(crate::input::pointer);
perry_ui::export_accessibility!(crate::uikit::accessibility);
