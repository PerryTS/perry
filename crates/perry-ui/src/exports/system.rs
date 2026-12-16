//! Opening links, dark mode and notifications.

#[macro_export]
macro_rules! export_system {
    ($($system:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_open_url(url_ptr: i64) {
            $($system)::+::open_url(url_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_is_dark_mode() -> i64 {
            $($system)::+::is_dark_mode()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_send(title_ptr: i64, body_ptr: i64) {
            $($system)::+::notification_send(title_ptr as *const u8, body_ptr as *const u8);
        }
    };
}
