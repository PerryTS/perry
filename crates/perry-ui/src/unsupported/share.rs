//! The share sheet.

/// Takes the reason the system has none.
#[macro_export]
macro_rules! export_unsupported_share {
    ($reason:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_share_text(_text_ptr: i64, _title_ptr: i64) {
            $crate::unsupported::warn(c"perry_system_share_text", $reason);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_share_url(_url_ptr: i64, _title_ptr: i64) {
            $crate::unsupported::warn(c"perry_system_share_url", $reason);
        }
    };
}
