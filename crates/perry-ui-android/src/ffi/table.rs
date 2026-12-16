use crate::widgets::table;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_create(rows: f64, columns: f64, render: f64) -> i64 {
    table::create(rows, columns, render)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_header(handle: i64, col: i64, title: i64) {
    table::set_column_header(handle, col, title)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_width(handle: i64, col: i64, width: f64) {
    table::set_column_width(handle, col, width)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_update_row_count(handle: i64, count: i64) {
    table::update_row_count(handle, count)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_row_select(handle: i64, closure: f64) {
    table::set_on_row_select(handle, closure)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row(handle: i64) -> i64 {
    table::get_selected_row(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_sort_change(handle: i64, closure: f64) {
    table::set_on_sort_change(handle, closure)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_allows_multiple_selection(handle: i64, allow: i64) {
    table::set_allows_multiple_selection(handle, allow)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_rows_count(handle: i64) -> i64 {
    table::get_selected_rows_count(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row_at(handle: i64, index: i64) -> i64 {
    table::get_selected_row_at(handle, index)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_filter_text(handle: i64, title: i64) {
    table::set_filter_text(handle, title)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_filter_text(handle: i64) -> i64 {
    table::get_filter_text(handle)
}
