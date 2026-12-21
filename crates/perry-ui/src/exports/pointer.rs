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

        /// `callback` gets `(dx, dy, x, y)`: the scroll as the web's `deltaX`/`deltaY`, in
        /// points, and where the pointer is in the widget.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_wheel(handle: i64, callback: f64) {
            $($module)::+::set_on_wheel(handle, callback);
        }

        /// Hide the cursor and hold it over the widget; moves arrive through `onPointerDelta`.
        /// 1 when the pointer is locked, 0 when the platform cannot lock it.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_lock_pointer(handle: i64) -> i64 {
            $($module)::+::lock_pointer(handle) as i64
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_unlock_pointer() {
            $($module)::+::unlock_pointer();
        }

        /// `callback` gets `(dx, dy)`: how far the pointer moved, locked or not.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_pointer_delta(callback: f64) {
            $($module)::+::set_on_pointer_delta(callback);
        }

        /// `callback` runs when the lock ends without `unlockPointer`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_pointer_lock_lost(callback: f64) {
            $crate::pointer::set_on_lock_lost(callback);
        }

        /// `callback` gets `(width, height)` in points: once with the size the widget has, then
        /// each time it changes. Not a pointer event; it lives here because every backend has
        /// this module.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_resize(handle: i64, callback: f64) {
            $($module)::+::set_on_resize(handle, callback);
        }
    };
}
