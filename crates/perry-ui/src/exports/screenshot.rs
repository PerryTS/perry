//! The picture of the window, as a PNG in base64.

#[macro_export]
macro_rules! export_screenshot {
    ($($capture:ident)::+) => {
        /// Empty when there is no window.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_take_screenshot() -> i64 {
            $crate::screenshot::base64($($capture)::+)
        }
    };
}
