//! The images `loadImage` decodes for `drawImage`.

use objc2_core_foundation::{CGPoint, CGRect};
use perry_ui::canvas::images::{promise, Images};
use perry_ui::canvas::Area;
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
}

thread_local! {
    static IMAGES: RefCell<Images<*mut c_void>> = const { RefCell::new(Images::new()) };
}

pub fn load(path: String) -> i64 {
    let path = crate::assets::resolve(&path);
    let loaded = IMAGES.with(|images| images.borrow_mut().load(path.clone(), decode));
    promise(&path, loaded)
}

fn decode(path: &str) -> Option<(*mut c_void, f64, f64)> {
    let bytes = std::fs::read(path).ok()?;
    unsafe {
        let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
        if data.is_null() {
            return None;
        }
        let source = CGImageSourceCreateWithData(data, std::ptr::null());
        CFRelease(data);
        if source.is_null() {
            return None;
        }
        let image = CGImageSourceCreateImageAtIndex(source, 0, std::ptr::null());
        CFRelease(source);
        (!image.is_null()).then(|| {
            let (width, height) = (CGImageGetWidth(image), CGImageGetHeight(image));
            (image, width as f64, height as f64)
        })
    }
}

/// Draws the `source` part of an image over `target`.
pub(super) unsafe fn draw(ctx: *mut c_void, handle: i64, source: Area, target: Area) {
    IMAGES.with(|images| {
        let images = images.borrow();
        let Some(image) = images.get(handle) else {
            return;
        };
        let Some((source, target)) = image.placement(source, target) else {
            return;
        };
        // CoreGraphics draws an image bottom up, so its own axis is turned back.
        CGContextTranslateCTM(ctx, target.x, target.y + target.h);
        CGContextScaleCTM(ctx, 1.0, -1.0);
        let part = CGImageCreateWithImageInRect(image.native, super::draw::rect(source));
        if !part.is_null() {
            let size = super::draw::rect(target).size;
            CGContextDrawImage(ctx, CGRect::new(CGPoint::new(0.0, 0.0), size), part);
            CFRelease(part);
        }
    });
}
