//! The main window of a desktop app, and the hotkeys the whole system sees.

#[macro_export]
macro_rules! export_main_window {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_size(app_handle: i64, width: f64, height: f64) {
            $($module)::+::app_set_size(app_handle, width, height);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_frameless(app_handle: i64, value: f64) {
            $($module)::+::app_set_frameless(app_handle, value);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_level(app_handle: i64, value_ptr: i64) {
            $($module)::+::app_set_level(app_handle, value_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_transparent(app_handle: i64, value: f64) {
            $($module)::+::app_set_transparent(app_handle, value);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_vibrancy(app_handle: i64, value_ptr: i64) {
            $($module)::+::app_set_vibrancy(app_handle, value_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_activation_policy(app_handle: i64, value_ptr: i64) {
            $($module)::+::app_set_activation_policy(app_handle, value_ptr as *const u8);
        }

        /// `normal`, `maximized` or `fullscreen`, from the moment the app runs.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_window_state(app_handle: i64, value_ptr: i64) {
            $($module)::+::set_window_state(app_handle, value_ptr as *const u8);
        }

        /// The frame is kept between runs under this name.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_frame_autosave_name(app_handle: i64, value_ptr: i64) {
            $($module)::+::set_frame_autosave_name(app_handle, value_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_register_global_hotkey(key_ptr: i64, modifiers: f64, callback: f64) {
            $($module)::+::register_global_hotkey(key_ptr as *const u8, modifiers, callback);
        }
    };
}
