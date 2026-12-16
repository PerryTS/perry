//! File dialogs, alerts, keyboard shortcuts and app icons.

use crate::{app, dialog, file_dialog, folder_dialog};

// =============================================================================
// Dialog
// =============================================================================

/// Open a file dialog.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_open_file_dialog(callback: f64) {
    file_dialog::open_dialog(callback);
}

/// Open a folder dialog.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_open_folder_dialog(callback: f64) {
    folder_dialog::open_dialog(callback);
}

/// Open a save file dialog.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_save_file_dialog(
    callback: f64,
    default_name_ptr: i64,
    allowed_types_ptr: i64,
) {
    dialog::save_file_dialog(
        callback,
        default_name_ptr as *const u8,
        allowed_types_ptr as *const u8,
    );
}

/// Show an alert dialog with custom buttons.
/// `buttons` is a NaN-boxed JS array of string labels; callback receives index.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_alert(title_ptr: i64, message_ptr: i64, buttons: f64, callback: f64) {
    unsafe extern "C" {
        fn js_nanbox_get_pointer(value: f64) -> i64;
    }
    let buttons_ptr = unsafe { js_nanbox_get_pointer(buttons) } as *const u8;
    dialog::alert(
        title_ptr as *const u8,
        message_ptr as *const u8,
        buttons_ptr,
        callback,
    );
}

/// Show a simple alert (title, message, OK button). Called from `alert(title, message)`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_alert_simple(title_ptr: i64, message_ptr: i64) {
    dialog::alert_simple(title_ptr as *const u8, message_ptr as *const u8);
}

// Continuous keyboard events (issue #1864) — WM_KEY{DOWN,UP} impl.
// On non-Windows hosts (cross-compile checks from macOS, etc.) the keyboard
// module is `cfg`-gated out, so fall back to perry_ui::key_dispatch directly.

/// Get the icon for an application at the given path. Returns a widget handle or 0.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(path_ptr: i64) -> i64 {
    app::get_app_icon(path_ptr as *const u8)
}
