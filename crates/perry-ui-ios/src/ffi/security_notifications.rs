//! FFI exports: Keychain (SecItem) + notifications
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

use crate::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_send(title_ptr: i64, body_ptr: i64) {
    notifications::send(title_ptr as *const u8, body_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_register_remote(callback: f64) {
    notifications::register_remote(callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_receive(callback: f64) {
    notifications::on_receive(callback);
}

/// Background-delivery handler (#98). The closure registered here fires from
/// `application:didReceiveRemoteNotification:fetchCompletionHandler:`; iOS's
/// completion handler is invoked once the user's returned Promise settles.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_background_receive(callback: f64) {
    notifications::on_background_receive(callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_interval(
    id_ptr: i64,
    title_ptr: i64,
    body_ptr: i64,
    seconds: f64,
    repeats: f64,
) {
    notifications::schedule_interval(
        id_ptr as *const u8,
        title_ptr as *const u8,
        body_ptr as *const u8,
        seconds,
        repeats,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_calendar(
    id_ptr: i64,
    title_ptr: i64,
    body_ptr: i64,
    timestamp_ms: f64,
) {
    notifications::schedule_calendar(
        id_ptr as *const u8,
        title_ptr as *const u8,
        body_ptr as *const u8,
        timestamp_ms,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_location(
    id_ptr: i64,
    title_ptr: i64,
    body_ptr: i64,
    lat: f64,
    lon: f64,
    radius: f64,
) {
    notifications::schedule_location(
        id_ptr as *const u8,
        title_ptr as *const u8,
        body_ptr as *const u8,
        lat,
        lon,
        radius,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_cancel(id_ptr: i64) {
    notifications::cancel(id_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_tap(callback: f64) {
    notifications::set_on_tap(callback);
}
