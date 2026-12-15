//! The images `loadImage` decodes for `drawImage`.

use super::command::Area;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use std::cell::RefCell;
use std::ffi::c_void;

unsafe extern "C" {
    fn CGContextTranslateCTM(c: *mut c_void, x: f64, y: f64);
    fn CGContextScaleCTM(c: *mut c_void, x: f64, y: f64);
    fn CGContextDrawImage(c: *mut c_void, rect: CGRect, image: *mut c_void);
    fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
    fn CFRelease(obj: *const c_void);
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *mut c_void;
    fn CGImageSourceCreateImageAtIndex(
        source: *mut c_void,
        index: usize,
        options: *const c_void,
    ) -> *mut c_void;
    fn CGImageCreateWithImageInRect(image: *mut c_void, rect: CGRect) -> *mut c_void;
    fn CGImageGetWidth(image: *mut c_void) -> usize;
    fn CGImageGetHeight(image: *mut c_void) -> usize;

    fn js_object_get_field_by_name_f64(obj: *mut c_void, key: *const c_void) -> f64;
    fn js_string_from_bytes(data: *const u8, len: u32) -> *mut c_void;
    fn js_nanbox_string(ptr: i64) -> f64;
    fn js_promise_rejected(reason: f64) -> *mut c_void;
}

struct CanvasImage {
    path: String,
    image: *mut c_void,
    width: f64,
    height: f64,
}

thread_local! {
    /// Every image loaded, each once. A handle is a position here plus one.
    static IMAGES: RefCell<Vec<CanvasImage>> = const { RefCell::new(Vec::new()) };
}

/// A promise of `{ width, height }` with the handle `draw` takes.
pub fn load(path: *const u8) -> i64 {
    let path = crate::assets::resolve(&unsafe { perry_ffi::copy_string_from_raw(path) });
    let loaded = IMAGES.with(|images| {
        let mut images = images.borrow_mut();
        let index = match images.iter().position(|image| image.path == path) {
            Some(index) => index,
            None => {
                images.push(decode(path)?);
                images.len() - 1
            }
        };
        Ok((index as i64 + 1, images[index].width, images[index].height))
    });
    match loaded {
        Ok((handle, width, height)) => {
            perry_ffi::runtime_layouts::image_result(handle, width, height)
        }
        Err(message) => rejected(message),
    }
}

fn decode(path: String) -> Result<CanvasImage, String> {
    let bytes = std::fs::read(&path).unwrap_or_default();
    if bytes.is_empty() {
        return Err(format!("Failed to load image: {path}"));
    }
    unsafe {
        let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
        if data.is_null() {
            return Err(format!("Failed to allocate image data: {path}"));
        }
        let source = CGImageSourceCreateWithData(data, std::ptr::null());
        CFRelease(data);
        if source.is_null() {
            return Err(format!("Failed to decode image: {path}"));
        }
        let image = CGImageSourceCreateImageAtIndex(source, 0, std::ptr::null());
        CFRelease(source);
        if image.is_null() {
            return Err(format!("Failed to decode image: {path}"));
        }
        Ok(CanvasImage {
            path,
            image,
            width: CGImageGetWidth(image) as f64,
            height: CGImageGetHeight(image) as f64,
        })
    }
}

unsafe fn js_string(text: &str) -> *mut c_void {
    js_string_from_bytes(text.as_ptr(), text.len() as u32)
}

fn rejected(message: String) -> i64 {
    unsafe { js_promise_rejected(js_nanbox_string(js_string(&message) as i64)) as i64 }
}

/// The handle behind the object `load` resolved to, or `image` itself when it is a handle.
pub(super) fn handle_from_arg(image: i64) -> i64 {
    if image <= 0 {
        return image;
    }
    let value = unsafe {
        js_object_get_field_by_name_f64(image as *mut c_void, js_string("__perryImageHandle"))
    };
    if value.is_finite() && value > 0.0 {
        value as i64
    } else {
        image
    }
}

/// Draws the `source` part of an image over `target`. A width or height that is not positive
/// means the image's own for the source, and the source's for the target.
pub(super) unsafe fn draw(ctx: *mut c_void, handle: i64, source: Area, target: Area) {
    let or = |size: f64, own: f64| if size > 0.0 { size } else { own };
    IMAGES.with(|images| {
        let images = images.borrow();
        let Some(image) = images.get((handle as usize).wrapping_sub(1)) else {
            return;
        };
        let source_size = CGSize::new(or(source.w, image.width), or(source.h, image.height));
        let size = CGSize::new(
            or(target.w, source_size.width),
            or(target.h, source_size.height),
        );
        // CoreGraphics draws an image bottom up, so its own axis is turned back.
        CGContextTranslateCTM(ctx, target.x, target.y + size.height);
        CGContextScaleCTM(ctx, 1.0, -1.0);
        let rect = CGRect::new(CGPoint::new(0.0, 0.0), size);
        if source.x == 0.0 && source.y == 0.0 && source.w <= 0.0 && source.h <= 0.0 {
            CGContextDrawImage(ctx, rect, image.image);
            return;
        }
        let part = CGImageCreateWithImageInRect(
            image.image,
            CGRect::new(CGPoint::new(source.x, source.y), source_size),
        );
        if !part.is_null() {
            CGContextDrawImage(ctx, rect, part);
            CFRelease(part);
        }
    });
}
