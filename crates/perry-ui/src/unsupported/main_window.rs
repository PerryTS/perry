//! The main window always fills the screen, and no hotkey reaches the app.

#[macro_export]
macro_rules! export_unsupported_main_window {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_size(_app: i64, _w: f64, _h: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_frameless(_app_handle: i64, _value: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_level(_app_handle: i64, _value_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_transparent(_app_handle: i64, _value: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_vibrancy(_app_handle: i64, _value_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_activation_policy(_app_handle: i64, _value_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_window_state(_app_handle: i64, _value_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_frame_autosave_name(_app_handle: i64, _value_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_register_global_hotkey(_key: i64, _mods: f64, _cb: f64) {}
    };
}
