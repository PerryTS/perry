use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::{MainThreadMarker, NSString};
use objc2_ui_kit::UIView;

use perry_ffi::copy_string_from_raw as str_from_header;

pub fn create_symbol(name_ptr: *const u8) -> i64 {
    let name = unsafe { str_from_header(name_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let ns_name = NSString::from_str(&name);
        let image_cls = objc2::runtime::AnyClass::get(c"UIImage").unwrap();
        let image: *mut objc2::runtime::AnyObject =
            msg_send![image_cls, systemImageNamed: &*ns_name];
        let iv_cls = objc2::runtime::AnyClass::get(c"UIImageView").unwrap();
        let obj: *mut AnyObject = msg_send![iv_cls, alloc];
        let obj: *mut AnyObject = msg_send![obj, initWithImage: image];
        let image_view: Retained<UIView> = Retained::retain(obj as *mut UIView).unwrap();
        super::register_widget(image_view)
    }
}

pub fn create_file(path_ptr: *const u8) -> i64 {
    let path = unsafe { str_from_header(path_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let resolved = crate::assets::resolve(&path);
        let ns_path = NSString::from_str(&resolved);
        let image_cls = objc2::runtime::AnyClass::get(c"UIImage").unwrap();
        let image: *mut AnyObject = msg_send![image_cls, imageWithContentsOfFile: &*ns_path];
        if image.is_null() {
            eprintln!(
                "[perry-ui-ios] ImageFile: failed to load image at path: {}",
                resolved
            );
        }
        let iv_cls = objc2::runtime::AnyClass::get(c"UIImageView").unwrap();
        let obj: *mut AnyObject = msg_send![iv_cls, alloc];
        let obj: *mut AnyObject = msg_send![obj, initWithImage: image];
        if obj.is_null() {
            // Image not found — create an empty UIImageView instead of crashing
            eprintln!(
                "[perry-ui-ios] ImageFile: initWithImage returned nil for path: {}",
                resolved
            );
            let obj: *mut AnyObject = msg_send![iv_cls, new];
            let image_view: Retained<UIView> = Retained::retain(obj as *mut UIView).unwrap();
            return super::register_widget(image_view);
        }
        // Set content mode to ScaleAspectFit so the image scales properly with constraints
        let _: () = msg_send![obj, setContentMode: 1i64]; // UIViewContentModeScaleAspectFit
        let image_view: Retained<UIView> = Retained::retain(obj as *mut UIView).unwrap();
        super::register_widget(image_view)
    }
}

/// Create a UIImageView whose image is loaded from a URL (or data: URI) on
/// a background queue and applied on the main thread (#635). `alt`, when
/// non-empty, becomes the view's `accessibilityLabel`. Returns the widget
/// handle immediately; the image appears once the fetch resolves.
/// Local file paths are not handled here: use `ImageFile(path)` for those.
pub fn create_url(url_ptr: *const u8, alt_ptr: *const u8) -> i64 {
    let url = unsafe { str_from_header(url_ptr) }.to_string();
    let alt = unsafe { str_from_header(alt_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let iv_cls = objc2::runtime::AnyClass::get(c"UIImageView").unwrap();
        let obj: *mut AnyObject = msg_send![iv_cls, alloc];
        let obj: *mut AnyObject = msg_send![obj, init];
        // UIViewContentModeScaleAspectFill = 2 — defaults to a "cover"
        // shape, which is what avatars/thumbnails want by default. Caller
        // can override via `imageSetSize(...)` + custom `setContentMode`.
        let _: () = msg_send![obj, setContentMode: 2i64];
        let _: () = msg_send![obj, setClipsToBounds: true];
        if !alt.is_empty() {
            let ns_alt = NSString::from_str(&alt);
            let _: () = msg_send![obj, setAccessibilityLabel: &*ns_alt];
        }
        let image_view: Retained<UIView> = Retained::retain(obj as *mut UIView).unwrap();
        let handle = super::register_widget(image_view);
        if !url.is_empty() {
            if let Some(view) = Retained::retain(obj) {
                super::remote_image::load(&url, view, REMOTE_MAX_PIXELS);
            }
        }
        handle
    }
}

/// Longest side, in pixels, that a remote image is decoded at. Phones show
/// images at most ~1200 px wide; decoding a 4000 px upload at full size
/// costs ~64 MB per image and stalls the main thread.
const REMOTE_MAX_PIXELS: f64 = 1400.0;

pub fn set_size(handle: i64, width: f64, height: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let frame = objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(0.0, 0.0),
                objc2_core_foundation::CGSize::new(width, height),
            );
            let _: () = msg_send![&*view, setFrame: frame];
        }
    }
}

pub fn set_tint(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let color_cls = objc2::runtime::AnyClass::get(c"UIColor").unwrap();
            let color: *mut objc2::runtime::AnyObject = msg_send![
                color_cls, colorWithRed: r as f64, green: g as f64, blue: b as f64, alpha: a as f64
            ];
            let _: () = msg_send![&*view, setTintColor: color];
        }
    }
}
