//! File dialogs, alerts, keyboard shortcuts and widget events.

use crate::{app, dialog, file_dialog, widgets};

// =============================================================================
// Dialog
// =============================================================================

/// Open a file dialog.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_open_file_dialog(callback: f64) {
    file_dialog::open_dialog(callback);
}

/// A file's contents as a `data:` URL is what a browser page needs to upload it; a
/// native program reads the path from `openFileDialog` instead. This backend opens no
/// dialog and reports a cancelled one: `callback("", "")`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_open_file_dialog_data(_accept_ptr: i64, callback: f64) {
    // The inline empty string: nothing allocates between here and the call.
    let empty = f64::from_bits(0x7FF9_0000_0000_0000);
    unsafe { perry_ffi::call_value(callback, perry_ffi::JsThis::UNDEFINED, &[empty, empty]) };
}

/// Open a folder picker. Mirrors macOS `perry_ui_open_folder_dialog`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_open_folder_dialog(callback: f64) {
    file_dialog::open_folder_dialog(callback);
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
/// `buttons` is a NaN-boxed JS array of string labels; the callback is
/// invoked with the 0-based index of the clicked button.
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

// =============================================================================
// Keyboard Shortcut
// =============================================================================

/// Android-only (system Back); no-op here.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_back(_callback: f64) {}

/// Get the icon for an application at the given path. Returns a widget handle or 0.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(path_ptr: i64) -> i64 {
    app::get_app_icon(path_ptr as *const u8)
}

// =============================================================================
// Events
// =============================================================================

/// Set an on-hover callback.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_hover(handle: i64, callback: f64) {
    widgets::set_on_hover(handle, callback);
}

/// Set a single-click callback.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_click(handle: i64, callback: f64) {
    widgets::set_on_click(handle, callback);
}
