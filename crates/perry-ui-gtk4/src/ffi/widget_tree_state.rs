// FFI: child management, state system, and state bindings.
use crate::widgets;

// =============================================================================
// Child Management
// =============================================================================

/// Add an overlay child on top of a parent. Mirrors macOS
/// `perry_ui_widget_add_overlay`. On GTK4 the parent must be an `Overlay`
/// (i.e. a `ZStack`) for the overlay to truly float above siblings.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_overlay(parent_handle: i64, child_handle: i64) {
    widgets::add_overlay(parent_handle, child_handle);
}

/// Position + size an overlay child. Mirrors macOS
/// `perry_ui_widget_set_overlay_frame` (CGRect on a subview).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_overlay_frame(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    widgets::set_overlay_frame(handle, x, y, w, h);
}

// =============================================================================
// State Bindings
// =============================================================================

/// Set an existing Toggle's on/off state (issue #5076). `on` is 0 for
/// off, non-zero for on.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_set_state(handle: i64, on: i64) {
    widgets::toggle::set_state(handle, on);
}
