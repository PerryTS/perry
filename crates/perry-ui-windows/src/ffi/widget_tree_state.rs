// FFI: parent/child tree management + reactive state cells + state bindings.
use crate::{app, widgets};
use perry_ui::navigation::{self, host};

/// Add a child widget to a parent.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_child(parent_handle: i64, child_handle: i64) {
    widgets::add_child(host(parent_handle), child_handle);
    app::request_layout();
}

/// Remove a child widget from a parent.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_remove_child(parent_handle: i64, child_handle: i64) {
    if !navigation::remove(parent_handle, child_handle) {
        widgets::remove_child(host(parent_handle), child_handle);
    }
    app::request_layout();
}

// =============================================================================
// State Bindings
// =============================================================================

/// Remove all children from a container widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_clear_children(handle: i64) {
    widgets::clear_children(navigation::clear(handle));
    app::request_layout();
}
