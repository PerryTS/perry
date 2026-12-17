//! No hook for physical keys: no key is ever down.

#[macro_export]
macro_rules! export_unsupported_keyboard {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_key_down(_handle: i64, _cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_key_up(_handle: i64, _cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_key_down(_cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_key_up(_cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_focus_widget(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_blur_widget(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_is_key_down(_code: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_current_modifiers() -> i64 {
            0
        }
    };
}
