//! Geisterhand `apply_style` dispatcher for the Win32 backend (issue
//! #185 Phase D step 2 follow-up — platform sweep). Same shape as the
//! macOS / GTK4 dispatchers; routes by `prop_id` to the matching
//! `widgets::set_*` helper. Called on the main thread by the
//! geisterhand pump.
//!
//! Win32 status: all of these now render, not just store state.
//! `set_opacity` applies via a layered window (`WS_EX_LAYERED` +
//! `SetLayeredWindowAttributes`), `set_border_color` / `set_border_width`
//! draw through a per-handle `WM_PAINT` subclass (`ensure_border_subclass`),
//! `set_corner_radius` clips via `SetWindowRgn`, and drop shadow renders
//! through the parent's shadow-paint subclass (`apply_shadow` /
//! `paint_shadow_for_child`). Border / opacity closed #210; shadow closed
//! #230. So an inspector edit on Windows updates the per-handle state,
//! triggers the layout/paint pipeline, and the effect is visible.

use crate::widgets;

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
        // Windows uses `set_insets` (vs `set_edge_insets` on macOS / GTK4) —
        // same FFI shape, different helper name internal to the crate.
        PADDING_UNIFORM => widgets::set_insets(handle, a0, a0, a0, a0),
        HIDDEN => {
            crate::ffi::styling::perry_ui_set_widget_hidden(handle, if a0 != 0.0 { 1 } else { 0 })
        }
        ENABLED => {
            crate::ffi::styling::perry_ui_widget_set_enabled(handle, if a0 != 0.0 { 1 } else { 0 })
        }
        _ => {}
    }
}
