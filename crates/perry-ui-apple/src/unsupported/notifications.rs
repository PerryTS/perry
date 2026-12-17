//! tvOS and visionOS show no notifications.

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_send(_title: i64, _body: i64) {}
