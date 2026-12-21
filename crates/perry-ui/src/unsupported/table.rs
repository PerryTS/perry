//! No table.

#[macro_export]
macro_rules! export_unsupported_table {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_create(
            _row_count: f64,
            _col_count: f64,
            _render: f64,
        ) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_column_header(
            _handle: i64,
            _col: i64,
            _title_ptr: i64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_column_width(_handle: i64, _col: i64, _width: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_update_row_count(_handle: i64, _count: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_on_row_select(_handle: i64, _callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_on_sort_change(_h: i64, _cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_allows_multiple_selection(_h: i64, _allow: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_selected_row(_handle: i64) -> i64 {
            -1
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_selected_rows_count(_h: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_selected_row_at(_h: i64, _n: i64) -> i64 {
            -1
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_set_filter_text(_h: i64, _t: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_table_get_filter_text(_h: i64) -> i64 {
            $crate::empty_string()
        }
    };
}
