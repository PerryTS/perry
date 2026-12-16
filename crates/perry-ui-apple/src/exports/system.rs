//! `perry/system`, `perry/background`, clipboard and screen queries.

use super::*;

unsafe extern "C" {
    fn js_nanbox_string(ptr: i64) -> f64;
}

fn nanbox_static_str(s: &'static [u8]) -> f64 {
    let ptr = unsafe { js_string_from_bytes(s.as_ptr(), s.len() as u32) };
    unsafe { js_nanbox_string(ptr as i64) }
}

/// Check if dark mode is active. Returns 1 if dark, 0 if light.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_is_dark_mode() -> i64 {
    unsafe {
        let tc_cls = objc2::runtime::AnyClass::get(c"UITraitCollection").unwrap();
        let tc: *mut objc2::runtime::AnyObject = objc2::msg_send![tc_cls, currentTraitCollection];
        if tc.is_null() {
            return 0;
        }
        let style: i64 = objc2::msg_send![tc, userInterfaceStyle];
        if style == 2 {
            1
        } else {
            0
        } // 2 = UIUserInterfaceStyleDark
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_poll_open_file() -> i64 {
    unsafe { js_string_from_bytes(std::ptr::null(), 0) as i64 }
}

/// perry_get_screen_width() → logical width in points (e.g. 820 for iPad Air portrait)
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_width() -> f64 {
    unsafe {
        let screen_cls = objc2::runtime::AnyClass::get(c"UIScreen").unwrap();
        let main_screen: *mut objc2::runtime::AnyObject = objc2::msg_send![screen_cls, mainScreen];
        // UIScreen.bounds is orientation-aware since iOS 8
        let bounds: objc2_core_foundation::CGRect = objc2::msg_send![main_screen, bounds];
        bounds.size.width
    }
}

/// perry_get_screen_height() → logical height in points
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_height() -> f64 {
    unsafe {
        let screen_cls = objc2::runtime::AnyClass::get(c"UIScreen").unwrap();
        let main_screen: *mut objc2::runtime::AnyObject = objc2::msg_send![screen_cls, mainScreen];
        let bounds: objc2_core_foundation::CGRect = objc2::msg_send![main_screen, bounds];
        bounds.size.height
    }
}

/// perry_get_scale_factor() → device pixel ratio (e.g. 2.0 for iPad, 3.0 for iPhone Pro)
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_scale_factor() -> f64 {
    unsafe {
        let screen_cls = objc2::runtime::AnyClass::get(c"UIScreen").unwrap();
        let main_screen: *mut objc2::runtime::AnyObject = objc2::msg_send![screen_cls, mainScreen];
        let scale: f64 = objc2::msg_send![main_screen, scale];
        scale
    }
}

/// perry_get_orientation() → "landscape" or "portrait"
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_orientation() -> f64 {
    unsafe {
        let screen_cls = objc2::runtime::AnyClass::get(c"UIScreen").unwrap();
        let main_screen: *mut objc2::runtime::AnyObject = objc2::msg_send![screen_cls, mainScreen];
        let bounds: objc2_core_foundation::CGRect = objc2::msg_send![main_screen, bounds];
        if bounds.size.width > bounds.size.height {
            nanbox_static_str(b"landscape")
        } else {
            nanbox_static_str(b"portrait")
        }
    }
}

/// Open a URL in the default browser/app.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_open_url(url_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    let url_str = unsafe { str_from_header(url_ptr as *const u8) };
    unsafe {
        let ns_url_str = objc2_foundation::NSString::from_str(&url_str);
        let url_cls = objc2::runtime::AnyClass::get(c"NSURL").unwrap();
        let url: *mut objc2::runtime::AnyObject =
            objc2::msg_send![url_cls, URLWithString: &*ns_url_str];
        if !url.is_null() {
            let app_cls = objc2::runtime::AnyClass::get(c"UIApplication").unwrap();
            let app: *mut objc2::runtime::AnyObject = objc2::msg_send![app_cls, sharedApplication];
            // `openURL:` without options returns NO for apps linked against a current SDK.
            let options = objc2_foundation::NSDictionary::<
                objc2::runtime::AnyObject,
                objc2::runtime::AnyObject,
            >::new();
            let _: () = objc2::msg_send![
                app,
                openURL: url,
                options: &*options,
                completionHandler: None::<&block2::DynBlock<dyn Fn(objc2::runtime::Bool)>>
            ];
        }
    }
}

/// Request one-shot location. Callback receives (lat, lon) or (NaN, NaN) on error.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_request_location(callback: f64) {
    location::request_location(callback);
}

/// Capture the key window as a PNG and return a base64-encoded string.
/// Returns an empty string if no key window is available (e.g. before the
/// scene is attached, in tests, or in CLI builds) or capture fails.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_take_screenshot() -> i64 {
    use perry_base64::Engine as _;
    unsafe {
        let mut len: usize = 0;
        let ptr = widgets::screenshot::perry_ui_screenshot_capture(&mut len as *mut usize);
        if ptr.is_null() || len == 0 {
            return js_string_from_bytes(std::ptr::null(), 0) as i64;
        }
        let bytes = std::slice::from_raw_parts(ptr, len);
        let encoded = perry_base64::engine::general_purpose::STANDARD.encode(bytes);
        libc::free(ptr as *mut libc::c_void);
        js_string_from_bytes(encoded.as_ptr(), encoded.len() as u32) as i64
    }
}

/// #1475 — safe-area insets. Reads `UIWindow.safeAreaInsets` from the key
/// window and returns `{ top, right, bottom, left }` (points). Falls back to
/// all-zero when no key window is attached yet (e.g. before the scene
/// connects, in tests, or in headless CLI builds).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_safe_area_insets() -> f64 {
    unsafe extern "C" {
        fn perry_safe_area_insets_make(top: f64, right: f64, bottom: f64, left: f64) -> f64;
    }
    let mut insets = widgets::vstack::UIEdgeInsets {
        top: 0.0,
        left: 0.0,
        bottom: 0.0,
        right: 0.0,
    };
    unsafe {
        if let Some(app_cls) = objc2::runtime::AnyClass::get(c"UIApplication") {
            let app: *mut objc2::runtime::AnyObject = objc2::msg_send![app_cls, sharedApplication];
            if !app.is_null() {
                let key_window: *mut objc2::runtime::AnyObject = objc2::msg_send![app, keyWindow];
                if !key_window.is_null() {
                    insets = objc2::msg_send![key_window, safeAreaInsets];
                }
            }
        }
        perry_safe_area_insets_make(insets.top, insets.right, insets.bottom, insets.left)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(_path: i64) -> i64 {
    0
}

perry_ui::export_clipboard!(super::clipboard);
perry_ui::export_background!(super::background);
