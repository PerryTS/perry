//! The life of the app, its shortcuts and the limits of its main window.

#[macro_export]
macro_rules! export_app_lifecycle {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_on_activate(callback: f64) {
            $($module)::+::on_activate(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_on_terminate(callback: f64) {
            $($module)::+::on_terminate(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_add_keyboard_shortcut(key_ptr: i64, modifiers: f64, callback: f64) {
            $($module)::+::add_keyboard_shortcut(key_ptr as *const u8, modifiers, callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_min_size(app_handle: i64, w: f64, h: f64) {
            $($module)::+::set_min_size(app_handle, w, h);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_max_size(app_handle: i64, w: f64, h: f64) {
            $($module)::+::set_max_size(app_handle, w, h);
        }
    };
}
