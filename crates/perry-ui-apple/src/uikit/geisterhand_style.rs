//! Applies the style edits of Geisterhand's `POST /style/:h`, on the main thread.

use crate::uikit as widgets;

/// Ids of `perry-runtime/src/geisterhand_registry.rs::STYLE_*`.
const BACKGROUND_COLOR: u32 = 1;
const COLOR: u32 = 2;
const BORDER_COLOR: u32 = 3;
const BORDER_WIDTH: u32 = 4;
const BORDER_RADIUS: u32 = 5;
const OPACITY: u32 = 6;
const PADDING_UNIFORM: u32 = 7;
const HIDDEN: u32 = 8;
const ENABLED: u32 = 9;

#[unsafe(no_mangle)]
pub extern "C" fn apply_style(handle: i64, prop_id: u32, a0: f64, a1: f64, a2: f64, a3: f64) {
    match prop_id {
        BACKGROUND_COLOR => widgets::set_background_color(handle, a0, a1, a2, a3),
        COLOR => widgets::text::set_color(handle, a0, a1, a2, a3),
        BORDER_COLOR => widgets::set_border_color(handle, a0, a1, a2, a3),
        BORDER_WIDTH => widgets::set_border_width(handle, a0),
        BORDER_RADIUS => widgets::set_corner_radius(handle, a0),
        OPACITY => widgets::set_opacity(handle, a0),
        PADDING_UNIFORM => widgets::set_edge_insets(handle, a0, a0, a0, a0),
        HIDDEN => widgets::set_hidden(handle, a0 != 0.0),
        ENABLED => widgets::set_enabled(handle, a0 != 0.0),
        _ => {}
    }
}
