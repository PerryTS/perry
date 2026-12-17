//! The kind of device.

/// Takes an expression for its name.
#[macro_export]
macro_rules! export_device_idiom {
    ($idiom:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_get_device_idiom() -> i64 {
            $crate::js::raw_string($idiom)
        }
    };
}
