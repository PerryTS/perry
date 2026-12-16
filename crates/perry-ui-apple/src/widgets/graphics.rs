//! What every `drawRect:` needs: the current CoreGraphics context and sRGB colours.

#[cfg(target_os = "macos")]
use objc2::encode::{Encoding, RefEncode};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use std::ffi::c_void;
use std::sync::OnceLock;

/// Red, green, blue and alpha in sRGB, from 0 to 1.
pub type Color = [f64; 4];

unsafe extern "C" {
    #[cfg(not(target_os = "macos"))]
    fn UIGraphicsGetCurrentContext() -> *mut c_void;
    static kCGColorSpaceSRGB: *const c_void;
    fn CGColorSpaceCreateWithName(name: *const c_void) -> *mut c_void;
    fn CGContextSetFillColorSpace(c: *mut c_void, space: *mut c_void);
    fn CGContextSetFillColor(c: *mut c_void, components: *const f64);
    fn CGContextSetStrokeColorSpace(c: *mut c_void, space: *mut c_void);
    fn CGContextSetStrokeColor(c: *mut c_void, components: *const f64);
}

/// The context `drawRect:` draws in, or null outside of it.
#[cfg(not(target_os = "macos"))]
pub(super) unsafe fn current_context() -> *mut c_void {
    UIGraphicsGetCurrentContext()
}

/// CoreGraphics' opaque context, typed so that AppKit's `-CGContext` passes a
/// debug build's message check.
#[cfg(target_os = "macos")]
#[repr(C)]
struct CGContext {
    _private: [u8; 0],
}

#[cfg(target_os = "macos")]
unsafe impl RefEncode for CGContext {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGContext", &[]));
}

/// The context `drawRect:` draws in, or null outside of it.
#[cfg(target_os = "macos")]
pub(super) unsafe fn current_context() -> *mut c_void {
    let current: *mut AnyObject = msg_send![class!(NSGraphicsContext), currentContext];
    if current.is_null() {
        return std::ptr::null_mut();
    }
    let context: *mut CGContext = msg_send![current, CGContext];
    context.cast()
}

/// An sRGB `NSColor` or `UIColor`.
pub(super) fn color([r, g, b, a]: Color) -> Retained<AnyObject> {
    #[cfg(target_os = "macos")]
    return unsafe { msg_send![class!(NSColor), colorWithSRGBRed: r, green: g, blue: b, alpha: a] };
    #[cfg(not(target_os = "macos"))]
    return unsafe { msg_send![class!(UIColor), colorWithRed: r, green: g, blue: b, alpha: a] };
}

/// The sRGB colour space. Created once and held for the life of the process.
pub fn color_space() -> *mut c_void {
    static SPACE: OnceLock<usize> = OnceLock::new();
    *SPACE.get_or_init(|| unsafe { CGColorSpaceCreateWithName(kCGColorSpaceSRGB) as usize })
        as *mut c_void
}

/// Sets the fill colour without allocating a `CGColor`.
///
/// # Safety
/// `ctx` must be a valid `CGContextRef`.
pub unsafe fn set_fill_color(ctx: *mut c_void, color: Color) {
    CGContextSetFillColorSpace(ctx, color_space());
    CGContextSetFillColor(ctx, color.as_ptr());
}

/// Sets the stroke colour without allocating a `CGColor`.
///
/// # Safety
/// `ctx` must be a valid `CGContextRef`.
pub unsafe fn set_stroke_color(ctx: *mut c_void, color: Color) {
    CGContextSetStrokeColorSpace(ctx, color_space());
    CGContextSetStrokeColor(ctx, color.as_ptr());
}

/// Draw `view` again on the next pass.
pub(super) fn redraw(view: &super::NativeView) {
    #[cfg(target_os = "macos")]
    view.setNeedsDisplay(true);
    #[cfg(not(target_os = "macos"))]
    view.setNeedsDisplay();
}
