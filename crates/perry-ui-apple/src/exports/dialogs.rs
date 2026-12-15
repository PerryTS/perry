//! File dialogs, alerts and sheets.

use super::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_open_folder_dialog(callback: f64) {
    // iOS: UIDocumentPickerViewController for directories — stub for now
    file_dialog::open_dialog(callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_save_file_dialog(
    _callback: f64,
    _default_name: i64,
    _allowed_types: i64,
) {
    // iOS: UIDocumentPickerViewController needed — stub for now
}

/// Show a UIAlertController with custom buttons. `buttons` is a NaN-boxed
/// JS array of string labels; `callback` (also NaN-boxed) fires with the
/// 0-based index of the tapped button. Issue #708.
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

/// Simple 2-arg alert — single "OK" button, no callback. Issue #708.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_alert_simple(title_ptr: i64, message_ptr: i64) {
    widgets::alert::show_simple(title_ptr as *const u8, message_ptr as *const u8);
}

// #1033: signature aligned with the perry-dispatch row
// `[Widget, F64, F64]` and the TS surface `sheetCreate(body, w, h)`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_sheet_create(_body: i64, _width: f64, _height: f64) -> i64 {
    0 // stub
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_sheet_present(_sheet: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_sheet_dismiss(_sheet: i64) {}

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
