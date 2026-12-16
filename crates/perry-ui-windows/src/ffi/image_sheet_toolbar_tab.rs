//! Images from a URL, sheets, toolbars and the tab bar.

use crate::widgets;

/// #635 — Image(url, alt). Fetches the URL on a background thread via
/// WinHTTP, decodes via GDI+ GdipLoadImageFromStream from a
/// SHCreateMemStream-backed IStream, and repaints once the bytes
/// arrive (PostMessage + InvalidateRect from the worker).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_url(url_ptr: i64, alt_ptr: i64) -> i64 {
    widgets::image::create_url(url_ptr as *const u8, alt_ptr as *const u8)
}
