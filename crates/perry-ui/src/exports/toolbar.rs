//! The toolbar.

#[macro_export]
macro_rules! export_toolbar {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_create() -> i64 {
            $($module)::+::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_add_item(toolbar_handle: i64, label_ptr: i64, icon_ptr: i64, callback: f64) {
            $($module)::+::add_item(
                toolbar_handle,
                label_ptr as *const u8,
                icon_ptr as *const u8,
                callback,
            );
        }

        /// The system decides the window, so the one passed is not used.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_attach(toolbar_handle: i64, _window_handle: i64) {
            $($module)::+::attach(toolbar_handle);
        }
    };
}
