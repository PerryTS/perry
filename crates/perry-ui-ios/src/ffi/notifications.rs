//! The notification functions only iOS answers.

use crate::notifications;

/// Background-delivery handler (#98). The closure registered here fires from
/// `application:didReceiveRemoteNotification:fetchCompletionHandler:`; iOS's
/// completion handler is invoked once the user's returned Promise settles.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_background_receive(callback: f64) {
    notifications::on_background_receive(callback);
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
