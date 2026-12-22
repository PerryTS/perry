//! No calendar and no date picker.

#[macro_export]
macro_rules! export_unsupported_dates {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_calendar_create(
            _year: i64,
            _month: i64,
            _on_change: f64,
        ) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_calendar_get_selected_date(_h: i64) -> f64 {
            f64::from_bits(0x7FFC_0000_0000_0001)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_calendar_set_date(_h: i64, _y: i64, _m: i64, _d: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_date_picker_create(
            _year: i64,
            _month: i64,
            _on_change: f64,
        ) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_date_picker_get_selected_date(_h: i64) -> f64 {
            f64::from_bits(0x7FFC_0000_0000_0001)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_date_picker_set_date(_h: i64, _y: i64, _m: i64, _d: i64) {}
    };
}
