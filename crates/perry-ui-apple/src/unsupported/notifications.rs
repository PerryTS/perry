//! Notifications. tvOS and visionOS have none wired. watchOS shows local ones,
//! but has no API to register for remote ones and no location trigger.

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

#[cfg(not(target_os = "watchos"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_send(_title: i64, _body: i64) {}

#[cfg(not(target_os = "watchos"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_interval(
    _id_ptr: i64,
    _title_ptr: i64,
    _body_ptr: i64,
    _seconds: f64,
    _repeats: f64,
) {
}

#[cfg(not(target_os = "watchos"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_calendar(
    _id_ptr: i64,
    _title_ptr: i64,
    _body_ptr: i64,
    _timestamp_ms: f64,
) {
}

#[cfg(not(target_os = "watchos"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_cancel(_id_ptr: i64) {}

#[cfg(not(target_os = "watchos"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_tap(_callback: f64) {}
