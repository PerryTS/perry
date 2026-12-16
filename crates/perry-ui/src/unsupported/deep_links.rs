//! Links that open the app.

/// Nothing hands a URL to the app, so the handler never fires and the launch URL is empty.
#[macro_export]
macro_rules! export_unsupported_deep_links {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_app_on_open_url(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_app_get_launch_url() -> i64 {
            $crate::empty_string()
        }
    };
}
