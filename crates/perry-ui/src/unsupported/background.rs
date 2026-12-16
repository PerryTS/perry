//! Background tasks.

/// The system cannot wake an app that is not running. While it runs, `setInterval` does
/// the periodic work.
#[macro_export]
macro_rules! export_unsupported_background {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_background_register_task(_identifier_ptr: i64, _handler: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_background_schedule(
            _identifier_ptr: i64,
            _kind_ptr: i64,
            _earliest_start_ms: f64,
            _requires_network: f64,
            _requires_charging: f64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_background_cancel(_identifier_ptr: i64) {}
    };
}
