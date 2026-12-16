//! Continuous pointer events.

#[macro_export]
macro_rules! export_pointer {
    ($($module:ident)::+) => {
        /// `callback` gets a `PointerEvent`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_mouse_down(handle: i64, callback: f64) {
            $($module)::+::set_on_mouse_down(handle, callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_mouse_up(handle: i64, callback: f64) {
            $($module)::+::set_on_mouse_up(handle, callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_mouse_move(handle: i64, callback: f64) {
            $($module)::+::set_on_mouse_move(handle, callback);
        }
    };
}
