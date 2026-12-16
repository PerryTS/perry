//! Tables, and the pickers that show a list.

use crate::widgets;

// Issue #473 — table sort / filter / multi-select. Real LVS_REPORT impl
// lives in `widgets::table`; the bare ABI shape mirrors macOS so dispatch
// signatures match across platforms (#7 — ListView with column headers).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_sort_change(h: i64, cb: f64) {
    widgets::table::set_on_sort_change(h, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_allows_multiple_selection(h: i64, allow: i64) {
    widgets::table::set_allows_multiple_selection(h, allow);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_rows_count(h: i64) -> i64 {
    widgets::table::get_selected_rows_count(h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row_at(h: i64, n: i64) -> i64 {
    widgets::table::get_selected_row_at(h, n)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_filter_text(h: i64, t: i64) {
    widgets::table::set_filter_text(h, t as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_filter_text(h: i64) -> i64 {
    widgets::table::get_filter_text(h)
}

// The Win32 ComboBox already uses WS_VSCROLL and is the native desktop
// fallback for WheelPicker.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_create(on_change: f64) -> i64 {
    widgets::picker::create(std::ptr::null(), on_change, 0)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_add_item(handle: i64, title_ptr: i64) {
    widgets::picker::add_item(handle, title_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_set_selected(handle: i64, index: i64) {
    widgets::picker::set_selected(handle, index);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_get_selected(handle: i64) -> i64 {
    widgets::picker::get_selected(handle)
}
