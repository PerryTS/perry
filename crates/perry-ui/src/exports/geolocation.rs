//! Where the device is.

#[macro_export]
macro_rules! export_geolocation {
    ($($geolocation:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_request_permission(callback: f64) {
            $($geolocation)::+::request_permission(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_get_current(on_success: f64, on_error: f64) {
            $($geolocation)::+::get_current(on_success, on_error);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_watch(callback: f64) -> f64 {
            $($geolocation)::+::watch(callback)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_stop_watch(id: f64) {
            $($geolocation)::+::stop_watch(id);
        }
    };
}
