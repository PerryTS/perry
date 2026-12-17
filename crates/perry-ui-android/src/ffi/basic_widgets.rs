//! The app, text, buttons, stacks and accessibility.

use crate::{app, widgets};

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
