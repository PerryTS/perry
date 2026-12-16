//! Physical keys and the widget that gets them.

#[macro_export]
macro_rules! export_keyboard {
    ($($module:ident)::+) => {
        /// Fires only while the widget has the focus `perry_ui_focus_widget` gives.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_key_down(handle: i64, cb: f64) {
            $($module)::+::set_on_key_down(handle, cb);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_key_up(handle: i64, cb: f64) {
            $($module)::+::set_on_key_up(handle, cb);
        }

        /// Fires when no widget has the focus.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_key_down(cb: f64) {
            $($module)::+::set_on_key_down(0, cb);
        }

        /// Fires when no widget has the focus.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_key_up(cb: f64) {
            $($module)::+::set_on_key_up(0, cb);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_focus_widget(handle: i64) {
            $($module)::+::focus_widget(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_blur_widget(handle: i64) {
            $($module)::+::blur_widget(handle);
        }

        /// A code out of range is a key nobody holds.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_is_key_down(code: f64) -> i64 {
            let raw = code as i32;
            if !(0..=u16::MAX as i32).contains(&raw) {
                return 0;
            }
            if $($module)::+::is_key_down(raw as u16) {
                1
            } else {
                0
            }
        }

        /// 1 is Cmd, 2 Shift, 4 Alt and 8 Ctrl, added together.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_current_modifiers() -> i64 {
            $($module)::+::current_modifiers() as i64
        }
    };
}
