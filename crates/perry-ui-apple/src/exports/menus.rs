//! Menus, command palette and tray.

// Issue #477 — Command palette stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_register(_id: i64, _l: i64, _s: i64, _cb: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_unregister(_id: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_clear() {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_show() {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_hide() {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_register_global_hotkey(_key: i64, _mods: f64, _cb: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_create(_icon_path_ptr: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_set_icon(_tray_handle: i64, _icon_path_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_set_tooltip(_tray_handle: i64, _tooltip_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_attach_menu(_tray_handle: i64, _menu_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_on_click(_tray_handle: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tray_destroy(_tray_handle: i64) {}

/// Add a menu item with a standard action (no-op on iOS — macOS responder chain concept).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_add_standard_action(
    _menu_handle: i64,
    _title_ptr: i64,
    _selector_ptr: i64,
    _shortcut_ptr: i64,
) {
    // No-op on iOS — standard Edit menu actions are handled by UIResponder chain natively
}

perry_ui::export_menu!(super::menu);
perry_ui::export_menu_bar!(super::menu);
