//! A single window, which the system owns.

#[macro_export]
macro_rules! export_unsupported_windows {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_create(_title: i64, _width: f64, _height: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_set_body(_window: i64, _widget: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_show(_window: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_close(_window: i64) {}
    };
}
