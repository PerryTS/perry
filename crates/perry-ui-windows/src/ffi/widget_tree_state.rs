// FFI: parent/child tree management + reactive state cells + state bindings.
use crate::{app, widgets};

/// Add a child widget to a parent.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_child(parent_handle: i64, child_handle: i64) {
    widgets::add_child(parent_handle, child_handle);
    app::request_layout();
}

/// Remove a child widget from a parent.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_remove_child(parent_handle: i64, child_handle: i64) {
    widgets::remove_child(parent_handle, child_handle);
    app::request_layout();
}

// =============================================================================
// State Bindings
// =============================================================================

/// Set an existing Toggle's on/off state (issue #5076). `on` is 0 for
/// off, non-zero for on.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_set_state(handle: i64, on: i64) {
    // Normalize to 0/1 before narrowing: a plain `on as i32` truncates,
    // so a non-zero i64 like 0x1_0000_0000 would wrap to 0 and read as
    // "off", violating the documented non-zero-means-on contract.
    widgets::toggle::set_state(handle, if on != 0 { 1 } else { 0 });
}

/// Remove all children from a container widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_clear_children(handle: i64) {
    widgets::clear_children(handle);
    app::request_layout();
}
