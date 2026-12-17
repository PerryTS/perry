//! The table.

#[macro_export]
macro_rules! export_table {
    ($($module:ident)::+) => {
        /// `render` gets a row and a column and returns a widget.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_create(row_count: f64, col_count: f64, render: f64) -> i64 {
            $($module)::+::create(row_count, col_count, render)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_column_header(handle: i64, col: i64, title_ptr: i64) {
            $($module)::+::set_column_header(handle, col, title_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_column_width(handle: i64, col: i64, width: f64) {
            $($module)::+::set_column_width(handle, col, width);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_update_row_count(handle: i64, count: i64) {
            $($module)::+::update_row_count(handle, count);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_on_row_select(handle: i64, callback: f64) {
            $($module)::+::set_on_row_select(handle, callback);
        }

        /// `callback` gets the column and whether the order is ascending.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_on_sort_change(h: i64, cb: f64) {
            $($module)::+::set_on_sort_change(h, cb);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_allows_multiple_selection(h: i64, allow: i64) {
            $($module)::+::set_allows_multiple_selection(h, allow != 0);
        }

        /// -1 when no row is selected.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_selected_row(handle: i64) -> i64 {
            $($module)::+::get_selected_row(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_selected_rows_count(h: i64) -> i64 {
            $($module)::+::get_selected_rows_count(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_selected_row_at(h: i64, n: i64) -> i64 {
            $($module)::+::get_selected_row_at(h, n)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_filter_text(h: i64, t: i64) {
            $($module)::+::set_filter_text(h, t as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_filter_text(h: i64) -> i64 {
            $($module)::+::get_filter_text(h) as i64
        }
    };
}
