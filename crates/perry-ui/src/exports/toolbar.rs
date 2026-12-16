//! The toolbar.

#[macro_export]
macro_rules! export_toolbar {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_create() -> i64 {
            $($module)::+::create()
        }

        /// A toolbar has one item for each identifier: a later one with the same is ignored.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_add_item(toolbar_handle: i64, identifier_ptr: i64, label_ptr: i64, callback: f64) {
            let identifier = unsafe { perry_ffi::copy_string_from_raw(identifier_ptr as *const u8) };
            if $crate::toolbar::claim(toolbar_handle, identifier) {
                $($module)::+::add_item(toolbar_handle, label_ptr as *const u8, callback);
            }
        }

        /// A handle that is not of a window means the window of the app.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_attach(toolbar_handle: i64, window_handle: i64) {
            let window = $crate::window::index(window_handle).map(|_| window_handle);
            $($module)::+::attach(toolbar_handle, window);
        }
    };
}
