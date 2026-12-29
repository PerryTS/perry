//! Images from a URL, sheets and toolbars.

use crate::widgets;

/// #635 stub: remote URL images aren't fetched on GTK4 yet —
/// register an empty image widget so layout still works.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_url(_url_ptr: i64, _alt_ptr: i64) -> i64 {
    widgets::image::create_symbol(std::ptr::null::<u8>())
}
