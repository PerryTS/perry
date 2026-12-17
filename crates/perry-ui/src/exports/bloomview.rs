//! The view a Bloom engine draws in.

#[macro_export]
macro_rules! export_bloomview {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bloomview_create(width: f64, height: f64) -> i64 {
            $($module)::+::create(width, height)
        }

        /// The window or view of the system, for the engine to attach to.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bloomview_get_hwnd(handle: i64) -> i64 {
            $($module)::+::get_native_handle(handle)
        }
    };
}
