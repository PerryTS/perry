//! Haptics and screenshots.

/// perry/system hapticPlay — documented no-op: desktop Windows has no
/// haptic engine (the API contract is "no-op on platforms without
/// one", so no stub warning).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(_type_ptr: i64) {}

// ---- In-app screen capture (issue #918) ----
/// Capture the active window as a PNG and return a base64-encoded string.
/// Returns an empty string if no window is available or capture fails.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_take_screenshot() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i64) -> *const u8;
    }
    use perry_base64::Engine as _;
    unsafe {
        let mut len: usize = 0;
        let ptr = crate::screenshot::perry_ui_screenshot_capture(&mut len as *mut usize);
        if ptr.is_null() || len == 0 {
            return js_string_from_bytes(std::ptr::null(), 0) as i64;
        }
        let bytes = std::slice::from_raw_parts(ptr, len);
        let encoded = perry_base64::engine::general_purpose::STANDARD.encode(bytes);
        libc::free(ptr as *mut libc::c_void);
        js_string_from_bytes(encoded.as_ptr(), encoded.len() as i64) as i64
    }
}
