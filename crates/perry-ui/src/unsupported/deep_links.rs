//! Links that open the app.

/// The launch URL of an app that was not opened by one: an empty runtime string.
pub fn launch_url() -> i64 {
    perry_ffi::alloc_string("").as_raw() as i64
}

/// Nothing hands a URL to the running app, so the handler never fires.
#[macro_export]
macro_rules! export_unsupported_deep_links {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_app_on_open_url(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_app_get_launch_url() -> i64 {
            $crate::unsupported::launch_url()
        }
    };
}
