use crate::ffi::js_string_from_bytes;
use crate::*;

// =============================================================================
// Location (perry/system) — stub on macOS, iOS only
// =============================================================================

/// Request one-shot location.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_request_location(callback: f64) {
    location::request_location(callback);
}

// ---- Geolocation + image picker (issue #552) ----
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_image_picker_pick(
    max_count: f64,
    allow_multiple: f64,
    callback: f64,
) {
    image_picker::pick(max_count, allow_multiple, callback);
}

// ---- In-app screen capture (issue #918) ----
/// Capture the key window as a PNG and return a base64-encoded string.
/// Returns an empty string (interned via `js_string_from_bytes`) if no key
/// window is available (e.g. headless CLI builds) or capture fails.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_take_screenshot() -> i64 {
    use perry_base64::Engine as _;
    unsafe {
        let mut len: usize = 0;
        let ptr = crate::screenshot::perry_ui_screenshot_capture(&mut len as *mut usize);
        if ptr.is_null() || len == 0 {
            return js_string_from_bytes(std::ptr::null(), 0) as i64;
        }
        let bytes = std::slice::from_raw_parts(ptr, len);
        let encoded = perry_base64::engine::general_purpose::STANDARD.encode(bytes);
        // perry_ui_screenshot_capture allocates with libc::malloc; release it.
        libc::free(ptr as *mut libc::c_void);
        js_string_from_bytes(encoded.as_ptr(), encoded.len() as u32) as i64
    }
}

/// Get the icon for a file/application at the given path. Returns a widget handle (NSImageView).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(path_ptr: i64) -> i64 {
    app::get_app_icon(path_ptr as *const u8)
}
