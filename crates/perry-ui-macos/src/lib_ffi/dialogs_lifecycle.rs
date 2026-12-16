use crate::*;

// =============================================================================
// Save File Dialog
// =============================================================================

/// Open a save file dialog. Calls callback with selected path or undefined.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_save_file_dialog(
    callback: f64,
    default_name_ptr: i64,
    allowed_types_ptr: i64,
) {
    file_dialog::save_dialog(
        callback,
        default_name_ptr as *const u8,
        allowed_types_ptr as *const u8,
    );
}

// =============================================================================
// Alert Dialog
// =============================================================================

/// Show an alert dialog with custom buttons.
/// `buttons` is a NaN-boxed JS array of string labels; the callback is
/// invoked with the 0-based index of the clicked button. Called from
/// `alertWithButtons(title, message, buttons, cb)` in TS.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_alert(title_ptr: i64, message_ptr: i64, buttons: f64, callback: f64) {
    unsafe extern "C" {
        fn js_nanbox_get_pointer(value: f64) -> i64;
    }
    let buttons_ptr = unsafe { js_nanbox_get_pointer(buttons) };
    widgets::alert::show(
        title_ptr as *const u8,
        message_ptr as *const u8,
        buttons_ptr,
        callback,
    );
}

/// Simple 2-arg alert: shows NSAlert with the title/message and a single
/// "OK" button. Called from `alert(title, message)` in TS.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_alert_simple(title_ptr: i64, message_ptr: i64) {
    widgets::alert::show_simple(title_ptr as *const u8, message_ptr as *const u8);
}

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
