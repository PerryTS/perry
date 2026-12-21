//! Charts.

#[macro_export]
macro_rules! export_chart {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_create(kind: i64, w: f64, h: f64) -> i64 {
            $($widgets)::+::chart::create(kind, w, h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_add_data_point(h: i64, l: i64, v: f64) {
            $($widgets)::+::chart::add_data_point(h, l as *const u8, v)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_clear_data(h: i64) {
            $($widgets)::+::chart::clear_data(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_set_title(h: i64, t: i64) {
            $($widgets)::+::chart::set_title(h, t as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_chart_reload(h: i64) {
            $($widgets)::+::chart::reload(h)
        }
    };
}
