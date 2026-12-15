//! Images and embedded views.

use super::*;

/// Create an Image from an SF Symbol name. Returns widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_symbol(name_ptr: i64) -> i64 {
    widgets::image::create_symbol(name_ptr as *const u8)
}

/// Create an Image from a file path. Returns widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_file(path_ptr: i64) -> i64 {
    widgets::image::create_file(path_ptr as *const u8)
}

/// Create an Image whose bytes are fetched from a URL (or `data:` URI)
/// asynchronously and applied on the main thread (#635). `alt`, when
/// non-empty, becomes the view's accessibility label.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_url(url_ptr: i64, alt_ptr: i64) -> i64 {
    widgets::image::create_url(url_ptr as *const u8, alt_ptr as *const u8)
}

/// Set the size of an Image widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_set_size(handle: i64, width: f64, height: f64) {
    widgets::image::set_size(handle, width, height);
}

/// Set the tint color of an Image widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_set_tint(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::image::set_tint(handle, r, g, b, a);
}

/// Load an image asset for Canvas.drawImage. Native backends expose the FFI
/// symbol now; platform decoding/drawing support can fill this handle in.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_load_image(url_ptr: i64) -> i64 {
    widgets::canvas::load_image(url_ptr as *const u8)
}

/// Create a BloomView render-surface host (issue #2395).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_bloomview_create(width: f64, height: f64) -> i64 {
    widgets::bloomview::create(width, height)
}

/// Return the BloomView's native view pointer as an integer (issue #2395).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_bloomview_get_hwnd(handle: i64) -> i64 {
    widgets::bloomview::get_native_handle(handle)
}
