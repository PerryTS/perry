//! What only a desktop can do to a window.

#[macro_export]
macro_rules! export_window_controls {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_hide(window_handle: i64) {
            $($module)::+::hide(window_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_set_size(window_handle: i64, width: f64, height: f64) {
            $($module)::+::set_size(window_handle, width, height);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_window_on_focus_lost(window_handle: i64, callback: f64) {
            $($module)::+::on_focus_lost(window_handle, callback);
        }
    };
}
