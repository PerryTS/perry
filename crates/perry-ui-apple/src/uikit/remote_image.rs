//! Images that image views load from a URL.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_core_foundation::CGSize;
use objc2_foundation::NSString;

use crate::queue::{in_background, later_on_main, Carried};

/// Upper bound for the decoded-image cache (bytes of pixel data).
const CACHE_BYTES: usize = 160 * 1024 * 1024;

/// Decoded images. NSCache is thread-safe and evicts under memory pressure; it makes screens
/// that render again show their images at once.
fn cache() -> *mut AnyObject {
    static CACHE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let cache: *mut AnyObject = msg_send![AnyClass::get(c"NSCache").unwrap(), new];
        let _: () = msg_send![cache, setTotalCostLimit: CACHE_BYTES];
        cache as usize
    }) as *mut AnyObject
}

/// Show the image at `url` (a `data:` URI too) in `view`, decoded with its longest side at
/// `max_pixels` at most. A URL that gives no image leaves the view as it is.
pub(super) fn load(url: &str, view: Retained<AnyObject>, max_pixels: f64) {
    let url = url.to_string();
    let key = format!("{max_pixels} {url}");
    unsafe {
        let hit: *mut AnyObject = msg_send![cache(), objectForKey: &*NSString::from_str(&key)];
        if !hit.is_null() {
            let _: () = msg_send![&*view, setImage: hit];
            return;
        }
    }
    let view = unsafe { Carried::new(view) };
    in_background(move || {
        let image = unsafe { fetch(&url, &key, max_pixels).map(|image| Carried::new(image)) };
        // The view can lose its last owner here, so it goes back to the main thread either way.
        later_on_main(move || {
            let view = view.open();
            if let Some(image) = image {
                let _: () = unsafe { msg_send![&*view, setImage: &*image.open()] };
            }
        });
    });
}

unsafe fn fetch(url: &str, key: &str, max_pixels: f64) -> Option<Retained<AnyObject>> {
    let url: Option<Retained<AnyObject>> =
        msg_send![AnyClass::get(c"NSURL")?, URLWithString: &*NSString::from_str(url)];
    let data: Option<Retained<AnyObject>> =
        msg_send![AnyClass::get(c"NSData")?, dataWithContentsOfURL: &*url?];
    let image: Option<Retained<AnyObject>> =
        msg_send![AnyClass::get(c"UIImage")?, imageWithData: &*data?];
    let image = prepare(image?, max_pixels);
    let (width, height) = pixels(&image);
    let cost = (width * height * 4.0) as usize;
    let _: () =
        msg_send![cache(), setObject: &*image, forKey: &*NSString::from_str(key), cost: cost];
    Some(image)
}

/// `image` decoded, so the main thread does not stall on it when it first draws.
unsafe fn prepare(image: Retained<AnyObject>, max_pixels: f64) -> Retained<AnyObject> {
    let (width, height) = pixels(&image);
    let longest = width.max(height);
    let prepared: Option<Retained<AnyObject>> = if longest > max_pixels {
        // The target is in points, at the scale of the image.
        let size: CGSize = msg_send![&*image, size];
        let factor = max_pixels / longest;
        let target = CGSize::new(
            (size.width * factor).floor().max(1.0),
            (size.height * factor).floor().max(1.0),
        );
        msg_send![&*image, imageByPreparingThumbnailOfSize: target]
    } else {
        msg_send![&*image, imageByPreparingForDisplay]
    };
    prepared.unwrap_or(image)
}

unsafe fn pixels(image: &AnyObject) -> (f64, f64) {
    let size: CGSize = msg_send![image, size];
    let scale: f64 = msg_send![image, scale];
    (size.width * scale, size.height * scale)
}
