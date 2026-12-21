//! No window to hide, resize or lose the focus.

#[macro_export]
macro_rules! export_unsupported_window_controls {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_hide(_window: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_set_size(_window: i64, _w: f64, _h: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_on_focus_lost(_window: i64, _callback: f64) {}
    };
}
