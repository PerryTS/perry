//! Issue #553 — `ImageGallery` (swipeable carousel of images).
//!
//! macOS doesn't have a native page-view controller in AppKit (NSPageController
//! comes close but its API requires identifier-based content lookup which
//! makes a flat URL list awkward). Here we build the gallery as a horizontal
//! NSScrollView containing an NSStackView of NSImageViews. The user swipes with two fingers on a trackpad or scrolls with
//! a mouse wheel; programmatic page jumps are supported via `set_index`.
//!
//! Image source: local path or remote URL. Local paths load synchronously
//! via `+[NSImage imageWithContentsOfFile:]`; remote URLs spin up a
//! detached NSURLSession data task.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::NSView;
use objc2_core_foundation::CGPoint;
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui::gallery;
use perry_ui_apple::callbacks::action::on_notification;

use perry_ffi::copy_string_from_raw as str_from_header;

const PAGE_WIDTH: f64 = 320.0;
const PAGE_HEIGHT: f64 = 320.0;

/// Create an empty ImageGallery. Add images with `add_image`.
pub fn create(on_index_change: f64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let scroll_cls = AnyClass::get(c"NSScrollView").unwrap();
        let scroll: Retained<AnyObject> = msg_send![scroll_cls, new];
        let _: () = msg_send![&*scroll, setHasHorizontalScroller: true];
        let _: () = msg_send![&*scroll, setHasVerticalScroller: false];
        // NSScrollerStyleOverlay = 1
        let _: () = msg_send![&*scroll, setScrollerStyle: 1i64];
        let _: () = msg_send![&*scroll, setHorizontalScrollElasticity: 1i64];
        let _: () = msg_send![&*scroll, setTranslatesAutoresizingMaskIntoConstraints: false];

        // Force a default visible size so the gallery has somewhere to live.
        let h_anchor: Retained<AnyObject> = msg_send![&*scroll, heightAnchor];
        let h_constraint: Retained<AnyObject> =
            msg_send![&*h_anchor, constraintEqualToConstant: PAGE_HEIGHT];
        let _: () = msg_send![&*h_constraint, setActive: true];
        let w_anchor: Retained<AnyObject> = msg_send![&*scroll, widthAnchor];
        let w_constraint: Retained<AnyObject> =
            msg_send![&*w_anchor, constraintEqualToConstant: PAGE_WIDTH];
        let _: () = msg_send![&*w_constraint, setActive: true];

        let stack_cls = AnyClass::get(c"NSStackView").unwrap();
        let stack: Retained<AnyObject> = msg_send![stack_cls, new];
        let _: () = msg_send![&*stack, setOrientation: 0i64]; // horizontal
        let _: () = msg_send![&*stack, setSpacing: 0.0f64];
        let _: () = msg_send![&*stack, setDistribution: 1i64]; // fill equally
        let _: () = msg_send![&*stack, setTranslatesAutoresizingMaskIntoConstraints: false];

        let _: () = msg_send![&*scroll, setDocumentView: &*stack];

        let view: Retained<NSView> = Retained::cast_unchecked(scroll);
        let handle = super::register_widget(view.clone());
        gallery::open(handle, on_index_change);
        // Only a scroll of the user: the animation of `set_index` passes over other pages.
        on_notification(&view, "NSScrollViewDidLiveScrollNotification", move |_| {
            turn_to_visible_page(handle);
        });
        handle
    }
}

/// Add an image to the gallery. `url_ptr` may be a local path or http(s) URL;
/// `alt_ptr` is currently used as the accessibilityLabel.
pub fn add_image(handle: i64, url_ptr: *const u8, alt_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    let alt = unsafe { str_from_header(alt_ptr) };
    let Some(stack) = stack(handle) else {
        return;
    };
    if gallery::add(handle).is_none() {
        return;
    }

    unsafe {
        let iv_cls = AnyClass::get(c"NSImageView").unwrap();
        let image_view: Retained<AnyObject> = msg_send![iv_cls, new];
        let _: () = msg_send![&*image_view, setTranslatesAutoresizingMaskIntoConstraints: false];
        // NSImageScaleProportionallyUpOrDown = 0
        let _: () = msg_send![&*image_view, setImageScaling: 0i64];

        if !alt.is_empty() {
            let ns_alt = NSString::from_str(&alt);
            let _: () = msg_send![&*image_view, setAccessibilityLabel: &*ns_alt];
        }

        // Local file path → load synchronously. Remote URL → background
        // dispatch (we leave dispatching to NSURLSession to keep this
        // synchronous-on-the-main-thread loader simple).
        if !url.is_empty() {
            if url.starts_with("http://") || url.starts_with("https://") {
                load_remote(&url, image_view.clone());
            } else {
                let img_cls = AnyClass::get(c"NSImage").unwrap();
                let ns_path = NSString::from_str(&perry_ui_apple::assets::resolve(&url));
                let image: Option<Retained<AnyObject>> =
                    msg_send![msg_send![img_cls, alloc], initWithContentsOfFile: &*ns_path];
                if let Some(image) = image {
                    let _: () = msg_send![&*image_view, setImage: &*image];
                }
            }
        }

        // Each page is exactly PAGE_WIDTH wide so paging snaps cleanly.
        let w_anchor: Retained<AnyObject> = msg_send![&*image_view, widthAnchor];
        let constraint: Retained<AnyObject> =
            msg_send![&*w_anchor, constraintEqualToConstant: PAGE_WIDTH];
        let _: () = msg_send![&*constraint, setActive: true];

        let _: () = msg_send![&*stack, addArrangedSubview: &*image_view];
    }
}

/// The view that holds the pages of a gallery.
fn stack(handle: i64) -> Option<Retained<NSView>> {
    let scroll = super::get_widget(handle)?;
    unsafe { msg_send![&*scroll, documentView] }
}

/// Jump to a page, with an animation.
pub fn set_index(handle: i64, index: i64) {
    let Some(scroll) = super::get_widget(handle) else {
        return;
    };
    gallery::turn(handle, index, || unsafe {
        let clip: Retained<NSView> = msg_send![&*scroll, contentView];
        let animator: Retained<AnyObject> = msg_send![&*clip, animator];
        let page = CGPoint::new(index as f64 * PAGE_WIDTH, 0.0);
        let _: () = msg_send![&*animator, setBoundsOrigin: page];
        let _: () = msg_send![&*scroll, reflectScrolledClipView: &*clip];
    });
}

fn turn_to_visible_page(handle: i64) {
    let Some(scroll) = super::get_widget(handle) else {
        return;
    };
    let clip: Retained<NSView> = unsafe { msg_send![&*scroll, contentView] };
    let visible = clip.bounds();
    let center = visible.origin.x + visible.size.width / 2.0;
    gallery::turn(handle, (center / PAGE_WIDTH).floor() as i64, || ());
}

/// Load a remote image on the shared worker pool and set it on the main thread.
fn load_remote(url: &str, image_view: Retained<AnyObject>) {
    // Only the main thread, where it was created, uses it.
    let view = unsafe { perry_ui_apple::queue::Carried::new(image_view) };
    super::image::fetch::load(url.to_string(), move |img| unsafe {
        let _: () = msg_send![&*view.open(), setImage: img];
    });
}
