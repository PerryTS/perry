//! Notifications beyond showing one now.

/// No remote notifications and no location trigger: the callbacks never fire.
#[macro_export]
macro_rules! export_unsupported_remote_notifications {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_register_remote(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_on_receive(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_on_background_receive(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_schedule_location(
            _id_ptr: i64,
            _title_ptr: i64,
            _body_ptr: i64,
            _lat: f64,
            _lon: f64,
            _radius: f64,
        ) {
        }
    };
}

/// No notification can be scheduled, cancelled or followed by a tap.
#[macro_export]
macro_rules! export_unsupported_scheduled_notifications {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_schedule_interval(
            _id_ptr: i64,
            _title_ptr: i64,
            _body_ptr: i64,
            _seconds: f64,
            _repeats: f64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_schedule_calendar(
            _id_ptr: i64,
            _title_ptr: i64,
            _body_ptr: i64,
            _timestamp_ms: f64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_cancel(_id_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_notification_on_tap(_callback: f64) {}
    };
}
