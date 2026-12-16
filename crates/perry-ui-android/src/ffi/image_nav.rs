//! Images, styling, events, and animation.

use crate::widgets;

/// Create an AdBanner (#867). `unit_id_ptr` / `size_ptr` are string
/// headers. Default build is a layout placeholder sized to the banner
/// slot; a live `AdView` (play-services-ads) is a follow-up. Returns
/// widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_adbanner_create(unit_id_ptr: i64, size_ptr: i64) -> i64 {
    widgets::adbanner::create(unit_id_ptr as *const u8, size_ptr as *const u8)
}

/// Image(url, alt): an aspect-fill ImageView that PerryBridge fetches and
/// decodes off the UI thread (cached by URL), like the iOS backend.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_url(url_ptr: i64, alt_ptr: i64) -> i64 {
    widgets::image::create_url(url_ptr as *const u8, alt_ptr as *const u8)
}

/// Rich tooltip (issue #479) — long-press on `handle` pops up a
/// `PopupWindow` hosting the subtree at `content_handle`. `hover_delay_ms`
/// is ignored on Android (touch devices have no hover model); the system
/// long-press duration is used instead.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_rich_tooltip(
    handle: i64,
    content_handle: i64,
    hover_delay_ms: f64,
) {
    widgets::rich_tooltip::set_rich_tooltip(handle, content_handle, hover_delay_ms);
}
