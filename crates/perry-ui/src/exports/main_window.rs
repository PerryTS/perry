//! What only a desktop app has: a main window it can shape, the hotkeys the whole system sees and
//! the icons of other apps.

#[macro_export]
macro_rules! export_main_window {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_size(app_handle: i64, width: f64, height: f64) {
            $($module)::+::app_set_size(app_handle, width, height);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_frameless(app_handle: i64, value: f64) {
            if $crate::js::truthy(value) {
                $($module)::+::app_set_frameless(app_handle);
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_level(app_handle: i64, value_ptr: i64) {
            if let Some(level) = $crate::main_window::WindowLevel::read(value_ptr) {
                $($module)::+::app_set_level(app_handle, level);
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_transparent(app_handle: i64, value: f64) {
            if $crate::js::truthy(value) {
                $($module)::+::app_set_transparent(app_handle);
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_vibrancy(app_handle: i64, value_ptr: i64) {
            if let Some(material) = $crate::main_window::option(value_ptr) {
                $($module)::+::app_set_vibrancy(app_handle, &material);
            }
        }

        /// It is of the whole app, so it needs no handle. The app may not run yet.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_activation_policy(_app_handle: i64, value_ptr: i64) {
            if let Some(policy) = $crate::main_window::ActivationPolicy::read(value_ptr) {
                policy.set_current();
                $($module)::+::apply_activation_policy(policy);
            }
        }

        /// `normal`, `maximized` or `fullscreen`, from the moment the app runs.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_window_state(app_handle: i64, value_ptr: i64) {
            $($module)::+::set_window_state(app_handle, $crate::main_window::window_state(value_ptr));
        }

        /// The frame is kept between runs under this name.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_frame_autosave_name(app_handle: i64, value_ptr: i64) {
            $($module)::+::set_frame_autosave_name(app_handle, $crate::main_window::option(value_ptr));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_register_global_hotkey(key_ptr: i64, modifiers: f64, callback: f64) {
            $($module)::+::register_global_hotkey(key_ptr as *const u8, modifiers, callback);
        }

        /// An image widget, or 0 when the app at that path has no icon.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_get_app_icon(path_ptr: i64) -> i64 {
            $($module)::+::get_app_icon(path_ptr as *const u8)
        }
    };
}
