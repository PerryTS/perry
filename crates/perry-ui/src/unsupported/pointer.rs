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
    };
}
