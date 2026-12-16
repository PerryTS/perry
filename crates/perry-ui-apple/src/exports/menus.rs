//! Menus, command palette and tray.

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
