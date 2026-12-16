//! FFI exports: timer/canvas, new widgets (SecureField/ProgressView/Image/Picker/Form/NavStack/ZStack), cross-cutting (enabled/hover/tooltip)
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

use crate::*;

/// Create an AdBanner (#867). `unit_id_ptr` / `size_ptr` are string
/// headers. Default build is a layout placeholder sized to the banner
/// slot; a live `GADBannerView` is a feature-gated follow-up. Returns
/// widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_adbanner_create(unit_id_ptr: i64, size_ptr: i64) -> i64 {
    widgets::adbanner::create(unit_id_ptr as *const u8, size_ptr as *const u8)
}

/// Create a Picker (dropdown). style: 0=dropdown, 1=segmented. Returns widget handle.
#[unsafe(no_mangle)]
// Issue #478 — Rich text editor — real iOS impl via UITextView.
pub extern "C" fn perry_ui_rich_text_create(w: f64, h: f64, cb: f64) -> i64 {
    widgets::rich_text::create(w, h, cb)
}

perry_ui::export_radio_group!();
