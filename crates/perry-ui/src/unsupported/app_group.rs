//! The store that the programs of an app group share.

/// Takes the reason the system has none. Every key is absent.
#[macro_export]
macro_rules! export_unsupported_app_group {
    ($reason:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_app_group_set(_key_ptr: i64, _value_ptr: i64) {
            $crate::unsupported::warn(c"perry_system_app_group_set", $reason);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_app_group_get(_key_ptr: i64) -> i64 {
            $crate::unsupported::warn(c"perry_system_app_group_get", $reason);
            $crate::empty_string()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_app_group_delete(_key_ptr: i64) {
            $crate::unsupported::warn(c"perry_system_app_group_delete", $reason);
        }
    };
}
