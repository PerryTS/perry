// FFI: clipboard, dialog (open/save/alert), keyboard shortcuts, app icon.
use crate::{app, clipboard, dialog, file_dialog, folder_dialog};

// =============================================================================
// Clipboard
// =============================================================================

/// Read from clipboard.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_clipboard_read() -> f64 {
    clipboard::read()
}

/// Write to clipboard.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_clipboard_write(text_ptr: i64) {
    clipboard::write(text_ptr as *const u8);
}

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

// =============================================================================
// Keyboard Shortcut
// =============================================================================

/// Add a keyboard shortcut.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_add_keyboard_shortcut(key_ptr: i64, modifiers: f64, callback: f64) {
    app::add_keyboard_shortcut(key_ptr as *const u8, modifiers, callback);
}

/// Register a system-wide global hotkey (Win32 RegisterHotKey).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_register_global_hotkey(key_ptr: i64, modifiers: f64, callback: f64) {
    app::register_global_hotkey(key_ptr as *const u8, modifiers, callback);
}

// Continuous keyboard events (issue #1864) — WM_KEY{DOWN,UP} impl.
// On non-Windows hosts (cross-compile checks from macOS, etc.) the keyboard
// module is `cfg`-gated out, so fall back to perry_ui::key_dispatch directly.

#[cfg(target_os = "windows")]
use crate::keyboard as kb;
#[cfg(not(target_os = "windows"))]
use perry_ui::key_dispatch as kb;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_down(handle: i64, cb: f64) {
    kb::set_on_key_down(handle, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_up(handle: i64, cb: f64) {
    kb::set_on_key_up(handle, cb);
}
/// Android-only (system Back); no-op here.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_back(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_down(cb: f64) {
    kb::set_on_key_down(0, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_up(cb: f64) {
    kb::set_on_key_up(0, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_focus_widget(handle: i64) {
    kb::focus_widget(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_blur_widget(handle: i64) {
    kb::blur_widget(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_is_key_down(code: f64) -> i64 {
    let raw = code as i32;
    if !(0..=u16::MAX as i32).contains(&raw) {
        return 0;
    }
    if kb::is_key_down(raw as u16) {
        1
    } else {
        0
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_current_modifiers() -> i64 {
    kb::current_modifiers() as i64
}

/// Get the icon for an application at the given path. Returns a widget handle or 0.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(path_ptr: i64) -> i64 {
    app::get_app_icon(path_ptr as *const u8)
}
