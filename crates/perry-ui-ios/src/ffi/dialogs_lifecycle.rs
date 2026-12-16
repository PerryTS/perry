//! FFI exports: QR code, dialogs, alert/sheet, screen detection, app lifecycle, toolbar
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

/// The model answers before the app has started, when the interface idiom can still be unset.
fn device_idiom() -> &'static str {
    let model: objc2::rc::Retained<objc2_foundation::NSString> = unsafe {
        let device: *mut objc2::runtime::AnyObject =
            objc2::msg_send![objc2::class!(UIDevice), currentDevice];
        objc2::msg_send![device, model]
    };
    if model.to_string().starts_with("iPad") {
        "pad"
    } else {
        "phone"
    }
}

perry_ui::export_device_idiom!(device_idiom());
