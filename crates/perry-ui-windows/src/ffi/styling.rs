//! Shadow, tooltips and visibility of a widget.

use crate::{app, widgets};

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
