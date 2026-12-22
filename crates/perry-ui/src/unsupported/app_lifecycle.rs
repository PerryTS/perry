//! The system decides when the app runs and how big its window is, and takes no shortcut.

#[macro_export]
macro_rules! export_unsupported_app_lifecycle {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_on_activate(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_on_terminate(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_add_keyboard_shortcut(
            _key_ptr: i64,
            _modifiers: f64,
            _callback: f64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_min_size(_app_handle: i64, _w: f64, _h: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_max_size(_app_handle: i64, _w: f64, _h: f64) {}
    };
}
