//! Menus, command palette and tray.

use super::*;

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
pub extern "C" fn perry_ui_menu_create() -> i64 {
    menu::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_add_item(menu_handle: i64, title_ptr: i64, callback: f64) {
    menu::add_item(menu_handle, title_ptr as *const u8, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_context_menu(widget_handle: i64, menu_handle: i64) {
    menu::set_context_menu(widget_handle, menu_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_add_item_with_shortcut(
    menu_handle: i64,
    title_ptr: i64,
    shortcut_ptr: i64,
    callback: f64,
) {
    // Arg order matches the TS-side API: `menuAddItemWithShortcut(menu, title, shortcut, callback)`.
    menu::add_item_with_shortcut(
        menu_handle,
        title_ptr as *const u8,
        callback,
        shortcut_ptr as *const u8,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_add_separator(menu_handle: i64) {
    menu::add_separator(menu_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_add_submenu(menu_handle: i64, title_ptr: i64, submenu_handle: i64) {
    menu::add_submenu(menu_handle, title_ptr as *const u8, submenu_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menubar_create() -> i64 {
    menu::menubar_create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menubar_add_menu(bar_handle: i64, title_ptr: i64, menu_handle: i64) {
    menu::menubar_add_menu(bar_handle, title_ptr as *const u8, menu_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menubar_attach(bar_handle: i64) {
    menu::menubar_attach(bar_handle);
}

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

/// Remove all items from a menu.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_menu_clear(menu_handle: i64) {
    menu::clear(menu_handle);
}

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
