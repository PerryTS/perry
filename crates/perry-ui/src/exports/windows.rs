//! Windows beside the main one.

#[macro_export]
macro_rules! export_windows {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_create(title_ptr: i64, width: f64, height: f64) -> i64 {
            $($module)::+::create(title_ptr as *const u8, width, height)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_set_body(window_handle: i64, widget_handle: i64) {
            $($module)::+::set_body(window_handle, widget_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_show(window_handle: i64) {
            $($module)::+::show(window_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_close(window_handle: i64) {
            $($module)::+::close(window_handle);
        }
    };
}
