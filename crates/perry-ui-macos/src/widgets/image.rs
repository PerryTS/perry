pub(super) mod fetch;

use crate::srgb;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSImage, NSImageView, NSView};
use objc2_foundation::{MainThreadMarker, NSString};

/// Extract a &str from a *const StringHeader pointer.
pub(crate) use perry_ffi::copy_string_from_raw as str_from_header;

/// Create an NSImageView displaying an SF Symbol by name. Returns widget handle.
pub fn create_symbol(name_ptr: *const u8) -> i64 {
    let name = unsafe { str_from_header(name_ptr) };
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        let ns_name = NSString::from_str(&name);
        let image: Option<Retained<NSImage>> = msg_send![
            objc2::runtime::AnyClass::get(c"NSImage").unwrap(),
            imageWithSystemSymbolName: &*ns_name,
            accessibilityDescription: std::ptr::null::<NSString>()
        ];

        let image_view: Retained<NSImageView> = msg_send![
            NSImageView::alloc(mtm), initWithFrame: objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(0.0, 0.0),
                objc2_core_foundation::CGSize::new(24.0, 24.0),
            )
        ];

        if let Some(img) = image {
            let _: () = msg_send![&*image_view, setImage: &*img];
        }

        let view: Retained<NSView> = Retained::cast_unchecked(image_view);
        super::register_widget(view)
    }
}

/// Create an NSImageView displaying an image loaded from a file path. Returns widget handle.
pub fn create_file(path_ptr: *const u8) -> i64 {
    let path = unsafe { str_from_header(path_ptr) };
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    // Resolve relative paths against the .app bundle.
    // Try multiple locations: bundle resource dir (Contents/Resources/),
    // executable dir (Contents/MacOS/ or flat bundle), and cwd.
    let resolved = if !path.starts_with('/') {
        let mut found = None;
        // 1. Try NSBundle.mainBundle.resourcePath (Contents/Resources/)
        if found.is_none() {
            let bundle_class = objc2::runtime::AnyClass::get(c"NSBundle").unwrap();
            let bundle: *mut objc2::runtime::AnyObject =
                unsafe { msg_send![bundle_class, mainBundle] };
            if !bundle.is_null() {
                let res_path: Option<Retained<NSString>> =
                    unsafe { msg_send![bundle, resourcePath] };
                if let Some(rp) = res_path {
                    let rp_str = rp.to_string();
                    let candidate = std::path::PathBuf::from(&rp_str).join(&path);
                    if candidate.exists() {
                        found = Some(candidate.to_string_lossy().to_string());
                    }
                }
            }
        }
        // 2. Try executable's directory (flat .app bundles or dev mode)
        if found.is_none() {
            if let Ok(exe) = std::env::current_exe() {
                if let Some(exe_dir) = exe.parent() {
                    let candidate = exe_dir.join(&path);
                    if candidate.exists() {
                        found = Some(candidate.to_string_lossy().to_string());
                    }
                }
            }
        }
        found.unwrap_or_else(|| path.to_string())
    } else {
        path.to_string()
    };

    unsafe {
        // Read file bytes with Rust, then create NSImage from NSData
        let image_obj: *mut objc2::runtime::AnyObject = match std::fs::read(&resolved) {
            Ok(bytes) if !bytes.is_empty() => {
                let ns_data_cls = objc2::runtime::AnyClass::get(c"NSData").unwrap();
                let ns_data: *mut objc2::runtime::AnyObject = msg_send![
                    ns_data_cls, dataWithBytes: bytes.as_ptr() as *const std::ffi::c_void, length: bytes.len()
                ];
                if ns_data.is_null() {
                    std::ptr::null_mut()
                } else {
                    let image_cls = objc2::runtime::AnyClass::get(c"NSImage").unwrap();
                    let img: *mut objc2::runtime::AnyObject = msg_send![image_cls, alloc];
                    msg_send![img, initWithData: ns_data]
                }
            }
            _ => std::ptr::null_mut(),
        };

        let image_view: Retained<NSImageView> = msg_send![
            NSImageView::alloc(mtm), initWithFrame: objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(0.0, 0.0),
                objc2_core_foundation::CGSize::new(64.0, 64.0),
            )
        ];

        if !image_obj.is_null() {
            let _: () = msg_send![&*image_view, setImage: image_obj];
        }

        let view: Retained<NSView> = Retained::cast_unchecked(image_view);
        super::register_widget(view)
    }
}

/// Create an NSImageView whose bytes are fetched from a URL (or `data:`
/// URI) asynchronously and applied on the main thread (#635). `alt`,
/// when non-empty, becomes the view's accessibility description.
/// Returns the widget handle immediately; the image appears once the
/// fetch resolves.
pub fn create_url(url_ptr: *const u8, alt_ptr: *const u8) -> i64 {
    let url = unsafe { str_from_header(url_ptr) }.to_string();
    let alt = unsafe { str_from_header(alt_ptr) };
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        let image_view: Retained<NSImageView> = msg_send![
            NSImageView::alloc(mtm), initWithFrame: objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(0.0, 0.0),
                objc2_core_foundation::CGSize::new(64.0, 64.0),
            )
        ];

        // ScaleAxesIndependently lets the contained NSImage stretch to
        // the view's bounds. Callers can override with `imageSetSize`.
        let _: () = msg_send![&*image_view, setImageScaling: 0i64];

        if !alt.is_empty() {
            let ns_alt = NSString::from_str(&alt);
            let _: () = msg_send![&*image_view, setAccessibilityLabel: &*ns_alt];
        }

        let view: Retained<NSView> = Retained::cast_unchecked(image_view);
        let handle = super::register_widget(view);

        if !url.is_empty() {
            load_remote(handle, url);
        }

        handle
    }
}

/// Fetch on the shared worker pool, decode there, and set the image on the
/// main thread. The handle is looked up at completion, so a widget released
/// meanwhile is skipped.
fn load_remote(handle: i64, url: String) {
    fetch::load(url, move |img| unsafe {
        let Some(view) = super::get_widget(handle) else {
            return;
        };
        // #3073: `setImage:` is NSImageView-only.
        if is_image_view(&view) {
            let _: () = msg_send![&*view, setImage: img];
        }
    });
}

/// True when `view` is an `NSImageView` (or a subclass). Used to gate
/// the NSImageView-only selectors below so a handle that resolves to a
/// non-image view becomes a safe no-op instead of an objc
/// "method not found" abort. Mirrors the `isKindOfClass:` guards used
/// for `NSStackView` selectors in `widgets/mod.rs`.
fn is_image_view(view: &NSView) -> bool {
    match objc2::runtime::AnyClass::get(c"NSImageView") {
        Some(cls) => unsafe { msg_send![view, isKindOfClass: cls] },
        None => false,
    }
}

/// Set the frame size of an image widget.
pub fn set_size(handle: i64, width: f64, height: f64) {
    if let Some(view) = super::get_widget(handle) {
        // #3073: inside a virtualized `LazyVStack` row the handle can
        // resolve to the list's backing `NSScrollView` rather than the
        // row's `NSImageView`. Sending the NSImageView-only `-image`
        // selector to that view aborts the process. Skip safely when the
        // handle is not an image view — sizing a non-image view here
        // (e.g. `setFrameSize` on the scroll view) would be wrong anyway.
        if !is_image_view(&view) {
            return;
        }
        unsafe {
            // Resize the NSImage itself so intrinsic content size matches the desired display size
            let image: *mut objc2::runtime::AnyObject = msg_send![&*view, image];
            if !image.is_null() {
                let img_size = objc2_core_foundation::CGSize::new(width, height);
                let _: () = msg_send![image, setSize: img_size];
            }
            let size = objc2_core_foundation::CGSize::new(width, height);
            let _: () = msg_send![&*view, setFrameSize: size];
        }
    }
}

/// Set the content tint color of an image widget (for SF Symbols).
pub fn set_tint(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = super::get_widget(handle) {
        // #3073: `setContentTintColor:` is NSImageView-only; guard against
        // a handle that resolved to a non-image view (see `set_size`).
        if !is_image_view(&view) {
            return;
        }
        unsafe {
            let color = srgb::ns_color(r, g, b, a);
            let _: () = msg_send![&*view, setContentTintColor: &*color];
        }
    }
}
