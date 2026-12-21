//! Sheets.

#[macro_export]
macro_rules! export_sheet {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_sheet_create(body_handle: i64, width: f64, height: f64) -> i64 {
            $($module)::+::create(body_handle, width, height)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_sheet_present(sheet_handle: i64) {
            $($module)::+::present(sheet_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_sheet_dismiss(sheet_handle: i64) {
            $($module)::+::dismiss(sheet_handle);
        }
    };
}
