//! QR codes, which CoreImage draws with one pixel for each module.

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, Encoding, RefEncode};
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::NSString;

use super::{get_widget, register_widget, NativeView};

#[repr(C)]
struct CGImage([u8; 0]);

unsafe impl RefEncode for CGImage {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
}

unsafe extern "C" {
    fn CGImageRelease(image: *mut CGImage);
}

/// A square of `size` points with the code of `data`.
pub fn create(data: *const u8, size: f64) -> i64 {
    let data = unsafe { perry_ffi::copy_string_from_raw(data) };
    let size = if size > 0.0 { size } else { 200.0 };
    let view = unsafe { image_view(size) };
    show(&view, &data, size);
    register_widget(view)
}

pub fn set_data(handle: i64, data: *const u8) {
    let data = unsafe { perry_ffi::copy_string_from_raw(data) };
    if let Some(view) = get_widget(handle) {
        let frame: CGRect = unsafe { msg_send![&*view, frame] };
        let width = frame.size.width;
        show(&view, &data, if width > 0.0 { width } else { 200.0 });
    }
}

#[cfg(target_os = "macos")]
unsafe fn image_view(size: f64) -> Retained<NativeView> {
    unsafe {
        let view: Allocated<NativeView> = msg_send![class!(NSImageView), alloc];
        let view: Retained<NativeView> = msg_send![view, initWithFrame: super::frame(size, size)];
        // NSImageScaleProportionallyUpOrDown = 3
        let _: () = msg_send![&*view, setImageScaling: 3usize];
        view
    }
}

#[cfg(not(target_os = "macos"))]
unsafe fn image_view(size: f64) -> Retained<NativeView> {
    unsafe {
        let view: Allocated<NativeView> = msg_send![class!(UIImageView), alloc];
        let view: Retained<NativeView> = msg_send![view, initWithFrame: super::frame(size, size)];
        // UIViewContentModeScaleAspectFit = 1
        let _: () = msg_send![&*view, setContentMode: 1isize];
        let _: () = msg_send![&*view, setTranslatesAutoresizingMaskIntoConstraints: false];
        let width: Retained<AnyObject> = msg_send![&*view, widthAnchor];
        let height: Retained<AnyObject> = msg_send![&*view, heightAnchor];
        for anchor in [width, height] {
            let fixed: Retained<AnyObject> = msg_send![&*anchor, constraintEqualToConstant: size];
            let _: () = msg_send![&*fixed, setActive: true];
        }
        view
    }
}

fn show(view: &NativeView, data: &str, size: f64) {
    if let Some(image) = image(data, size) {
        let _: () = unsafe { msg_send![view, setImage: &*image] };
    }
}

/// The code of `data`, with the largest modules of a whole number of points that fit in `size`.
/// `None` without data, or with more than a code holds.
fn image(data: &str, size: f64) -> Option<Retained<AnyObject>> {
    if data.is_empty() {
        return None;
    }
    unsafe {
        // NSUTF8StringEncoding = 4
        let message: Option<Retained<AnyObject>> =
            msg_send![&*NSString::from_str(data), dataUsingEncoding: 4usize];
        let name = NSString::from_str("CIQRCodeGenerator");
        let filter: Option<Retained<AnyObject>> =
            msg_send![class!(CIFilter), filterWithName: &*name];
        let filter = filter?;
        let key = NSString::from_str("inputMessage");
        let _: () = msg_send![&*filter, setValue: &*message?, forKey: &*key];
        // "M" is readable with 15% of the code damaged.
        let key = NSString::from_str("inputCorrectionLevel");
        let _: () = msg_send![&*filter, setValue: &*NSString::from_str("M"), forKey: &*key];

        let code: Option<Retained<AnyObject>> = msg_send![&*filter, outputImage];
        let code = code?;
        let extent: CGRect = msg_send![&*code, extent];
        let CGSize { width, height } = extent.size;
        if width <= 0.0 {
            return None;
        }
        let context: Retained<AnyObject> = msg_send![class!(CIContext), context];
        let drawn: *mut CGImage = msg_send![&*context, createCGImage: &*code, fromRect: extent];
        if drawn.is_null() {
            return None;
        }
        let scale = (size / width).floor().max(1.0);
        let image = native_image(drawn, CGSize::new(width * scale, height * scale), scale);
        CGImageRelease(drawn);
        image
    }
}

#[cfg(target_os = "macos")]
unsafe fn native_image(
    image: *mut CGImage,
    size: CGSize,
    _scale: f64,
) -> Option<Retained<AnyObject>> {
    unsafe {
        let native: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
        msg_send![native, initWithCGImage: image, size: size]
    }
}

#[cfg(not(target_os = "macos"))]
unsafe fn native_image(
    image: *mut CGImage,
    _size: CGSize,
    scale: f64,
) -> Option<Retained<AnyObject>> {
    unsafe {
        msg_send![class!(UIImage), imageWithCGImage: image, scale: 1.0 / scale, orientation: 0isize]
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_code_fills_its_square_with_whole_modules() {
        let side = |data: &str, size| {
            let size: CGSize = unsafe { msg_send![&*image(data, size)?, size] };
            assert_eq!(size.width, size.height);
            Some(size.width)
        };
        let smallest = side("perry", 1.0).unwrap();
        assert_eq!(side("perry", smallest * 3.5), Some(smallest * 3.0));
        assert_eq!(side("", 200.0), None);
        assert_eq!(side(&"x".repeat(5000), 200.0), None);
    }
}
