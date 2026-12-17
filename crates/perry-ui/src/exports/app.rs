//! The app and its timer.

#[macro_export]
macro_rules! export_app {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
            $($module)::+::app_create(title_ptr as *const u8, width, height)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
            $($module)::+::app_set_body(app_handle, root_handle);
        }

        /// It returns when the app ends.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_run(app_handle: i64) {
            $($module)::+::app_run(app_handle);
        }

        /// The timer fires every `interval_ms` until the app ends.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_timer(_app_handle: i64, interval_ms: f64, callback: f64) {
            $($module)::+::set_timer(interval_ms, callback);
        }
    };
}
