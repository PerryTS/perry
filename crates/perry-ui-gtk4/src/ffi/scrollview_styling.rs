//! Scroll offsets and widget styling.

use crate::widgets;

/// Scroll to a content offset. Only the vertical one applies.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

/// Set scroll offset.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

/// Set drop shadow on a widget via CSS `box-shadow` (issue #185 Phase B).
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

/// Rich tooltip (issue #479) — real GTK4 impl via GtkPopover anchored
/// on the host widget, shown after `hover_delay_ms` of hover.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_rich_tooltip(
    handle: i64,
    content_handle: i64,
    hover_delay_ms: f64,
) {
    let delay = if hover_delay_ms.is_nan() || hover_delay_ms < 0.0 {
        500
    } else {
        hover_delay_ms as u32
    };
    widgets::rich_tooltip::set_rich_tooltip(handle, content_handle, delay);
}

/// Set hidden state.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_widget_hidden(handle: i64, hidden: i64) {
    widgets::set_hidden(handle, hidden != 0);
}
