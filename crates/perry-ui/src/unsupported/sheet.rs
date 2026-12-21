//! No sheets.

#[macro_export]
macro_rules! export_unsupported_sheet {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_sheet_create(_body: i64, _width: f64, _height: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_sheet_present(_sheet: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_sheet_dismiss(_sheet: i64) {}
    };
}
