//! No charts.

#[macro_export]
macro_rules! export_unsupported_chart {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_add_data_point(_h: i64, _l: i64, _v: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_clear_data(_h: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_create(_kind: i64, _w: f64, _h: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_reload(_h: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_set_title(_h: i64, _t: i64) {}
    };
}
