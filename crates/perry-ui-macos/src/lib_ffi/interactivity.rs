use crate::*;

/// Set a UTF-16 selection range, including a cursor (start == end).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_selection_range(handle: i64, start: f64, end: f64) {
    widgets::textfield::set_selection_range(handle, start, end);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_start(handle: i64) -> f64 {
    widgets::textfield::selection_start(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_end(handle: i64) -> f64 {
    widgets::textfield::selection_end(handle)
}

/// Scroll a ScrollView to a content offset. Only the vertical one applies.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

/// Set the vertical scroll offset.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

/// Add a menu item with a standard action (nil target → first responder).
/// Used for Edit menu: Copy, Paste, Cut, Undo, Redo, Select All.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_add_standard_action(
    menu_handle: i64,
    title_ptr: i64,
    selector_ptr: i64,
    shortcut_ptr: i64,
) {
    menu::add_standard_action(
        menu_handle,
        title_ptr as *const u8,
        selector_ptr as *const u8,
        shortcut_ptr as *const u8,
    );
}

/// Set an onFocus callback for a text field (fires when editing begins).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_focus(handle: i64, on_focus: f64) {
    widgets::textfield::set_on_focus(handle, on_focus);
}

/// Resign first responder from the key window (blur all text fields).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_blur_all() {
    widgets::textfield::blur_all();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(handle: i64, next_handle: i64) {
    widgets::textfield::set_next_key_view(handle, next_handle);
}

// --- TextArea (multi-line editor) ---
