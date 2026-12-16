//! The menu items Windows has no use for.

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
