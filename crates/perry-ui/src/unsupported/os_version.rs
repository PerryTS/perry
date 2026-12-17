//! The version of the system.

/// Takes the reason it is not known. The version is an empty string.
#[macro_export]
macro_rules! export_unsupported_os_version {
    ($reason:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_get_os_version() -> i64 {
            $crate::unsupported::warn(c"perry_system_get_os_version", $reason);
            $crate::empty_string()
        }
    };
}
