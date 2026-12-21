//! The `perry/system` notification functions.

use super::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_send(title_ptr: i64, body_ptr: i64) {
    send(title_ptr as *const u8, body_ptr as *const u8);
}

/// `callback` gets the device token as a hex string, once APNs issues one.
#[cfg(any(target_os = "macos", target_os = "ios"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_register_remote(callback: f64) {
    register_remote(callback);
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_receive(callback: f64) {
    on_receive(callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_interval(
    id_ptr: i64,
    title_ptr: i64,
    body_ptr: i64,
    seconds: f64,
    repeats: f64,
) {
    schedule_interval(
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
    schedule_calendar(
        id_ptr as *const u8,
        title_ptr as *const u8,
        body_ptr as *const u8,
        timestamp_ms,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_cancel(id_ptr: i64) {
    cancel(id_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_tap(callback: f64) {
    set_on_tap(callback);
}
