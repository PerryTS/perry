//! The tray icon, and the menu items Windows has no use for.

use crate::tray;

// =============================================================================
// Tray icon (issue #490)
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_create(icon_path_ptr: i64) -> i64 {
    tray::create(icon_path_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_set_icon(tray_handle: i64, icon_path_ptr: i64) {
    tray::set_icon(tray_handle, icon_path_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_set_tooltip(tray_handle: i64, tooltip_ptr: i64) {
    tray::set_tooltip(tray_handle, tooltip_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_attach_menu(tray_handle: i64, menu_handle: i64) {
    tray::attach_menu(tray_handle, menu_handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_on_click(tray_handle: i64, callback: f64) {
    tray::on_click(tray_handle, callback);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_destroy(tray_handle: i64) {
    tray::destroy(tray_handle);
}

/// Add a menu item with a standard action (no-op on Windows — macOS responder chain concept).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_add_standard_action(
    _menu_handle: i64,
    _title_ptr: i64,
    _selector_ptr: i64,
    _shortcut_ptr: i64,
) {
    // No-op on Windows — standard actions (copy/paste/undo) are handled by
    // the system via WM_COMMAND and accelerator tables, not ObjC selectors.
}
