//! No pointer.

#[macro_export]
macro_rules! export_unsupported_pointer {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_mouse_down(_h: i64, _cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_mouse_up(_h: i64, _cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_mouse_move(_h: i64, _cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_wheel(_h: i64, _cb: f64) {}

        /// No pointer to lock.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_lock_pointer(_h: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_unlock_pointer() {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_pointer_delta(_cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_pointer_lock_lost(_cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_resize(_h: i64, _cb: f64) {}
    };
}
