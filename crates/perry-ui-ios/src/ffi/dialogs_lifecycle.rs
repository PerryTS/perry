//! FFI exports: QR code, dialogs, alert/sheet, screen detection, app lifecycle, toolbar
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

/// perry_get_device_idiom() → "phone" | "pad" — the device form-factor
/// string per the perry/system contract. Returns a raw `*mut StringHeader`
/// (i64); the `ReturnKind::Str` dispatch row NaN-boxes it with STRING_TAG.
/// Uses UIDevice.model string comparison (more reliable than userInterfaceIdiom
/// which can return 0 before full UIApplication init on iOS 26 simulator).
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_device_idiom() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe {
        let device_cls = objc2::runtime::AnyClass::get(c"UIDevice").unwrap();
        let current: *mut objc2::runtime::AnyObject = objc2::msg_send![device_cls, currentDevice];

        // Check UIDevice.model — returns @"iPad" on iPad, @"iPhone" on iPhone
        let model: *mut objc2::runtime::AnyObject = objc2::msg_send![current, model];
        let utf8: *const u8 = objc2::msg_send![model, UTF8String];
        if !utf8.is_null() {
            // "iPad" vs "iPhone": check 3rd char, 'a' (iPad) vs 'h' (iPhone).
            let third = *utf8.add(2);
            if third == b'a' {
                return js_string_from_bytes(b"pad".as_ptr(), 3);
            }
        }
        js_string_from_bytes(b"phone".as_ptr(), 5)
    }
}
