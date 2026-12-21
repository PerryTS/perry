//! Tasks the system runs while the app is in the background.

#[macro_export]
macro_rules! export_background {
    ($($background:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_background_register_task(identifier_ptr: i64, handler: f64) {
            $($background)::+::register_task(identifier_ptr as *const u8, handler);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_background_schedule(
            identifier_ptr: i64,
            kind_ptr: i64,
            earliest_start_ms: f64,
            requires_network: f64,
            requires_charging: f64,
        ) {
            $($background)::+::schedule(
                identifier_ptr as *const u8,
                kind_ptr as *const u8,
                earliest_start_ms,
                requires_network,
                requires_charging,
            );
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_background_cancel(identifier_ptr: i64) {
            $($background)::+::cancel(identifier_ptr as *const u8);
        }
    };
}
