//! Shadow, tooltips and visibility of a widget.

use crate::{app, widgets};

/// Set drop shadow on a widget (issue #185 Phase B / #210 closure).
///
/// Wired via a parent-window WM_PAINT subclass that renders the shadow
/// onto the parent's surface using `AlphaBlend` against a 32bpp DIB
/// section. Per-pixel falloff is a quadratic Gaussian approximation —
/// see `widgets::paint_shadow_for_child` for the rendering math.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_shadow(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
    blur: f64,
    offset_x: f64,
    offset_y: f64,
) {
    widgets::set_shadow(handle, r, g, b, a, blur, offset_x, offset_y);
}

/// Set tooltip.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_tooltip(handle: i64, text_ptr: i64) {
    widgets::set_tooltip(handle, text_ptr as *const u8);
}

/// Rich tooltip — popup HWND hosting an arbitrary widget tree, shown
/// after the configured hover delay. Win32 ToolTip class is text-only,
/// so we roll our own popup that re-parents the content widget on show
/// and detaches it on hide. See `widgets::rich_tooltip` (#479 / #11).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_rich_tooltip(
    handle: i64,
    content_handle: i64,
    hover_delay_ms: f64,
) {
    widgets::rich_tooltip::set_rich_tooltip(handle, content_handle, hover_delay_ms);
}

/// Set hidden state. Triggers a layout pass so newly visible widgets get sized.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_widget_hidden(handle: i64, hidden: i64) {
    widgets::set_hidden(handle, hidden != 0);
    app::request_layout();
}
