// =============================================================================
// Notifications (perry/system)
// =============================================================================

/// Background-receive (#98) — no-op on macOS. Desktop apps don't have an
/// equivalent of `application:didReceiveRemoteNotification:fetchCompletionHandler:`;
/// the foreground delegate fires for both foregrounded and background app
/// states (NSApplication doesn't suspend background processes the way iOS
/// does), so user code targeting macOS should register `notificationOnReceive`
/// instead. Stub kept so cross-platform user code linking in macOS doesn't
/// fail to resolve the symbol.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_background_receive(_callback: f64) {}

/// `UNLocationNotificationTrigger` is iOS-only.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_location(
    _id_ptr: i64,
    _title_ptr: i64,
    _body_ptr: i64,
    _lat: f64,
    _lon: f64,
    _radius: f64,
) {
    eprintln!(
        "[perry] notificationSchedule: trigger.type=\"location\" is iOS-only; \
         macOS has no UNLocationNotificationTrigger equivalent."
    );
}
