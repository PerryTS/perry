//! Issue #553 — `ImageGallery` on iOS using a horizontal paging UIScrollView.
//!
//! UIPageViewController would be the more "native" choice but its
//! data-source-driven model is painful to bridge to a flat URL list.
//! A horizontal paging UIScrollView containing UIImageViews gives the
//! right swipe behavior with much simpler bookkeeping; pinch-to-zoom
//! is left as a follow-up (each page would need its own inner zoomable
//! UIScrollView with delegate-driven viewForZooming).

use crate::widgets::keep_alive;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};
use objc2_ui_kit::UIView;
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::gallery;
use std::cell::Cell;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryGalleryDelegate"]
    #[ivars = Cell<i64>]
    struct PerryGalleryDelegate;

    impl PerryGalleryDelegate {
        #[unsafe(method(scrollViewDidEndDecelerating:))]
        fn did_end_decelerating(&self, scroll: &AnyObject) {
            let offset: CGPoint = unsafe { msg_send![scroll, contentOffset] };
            gallery::turn(self.ivars().get(), (offset.x / PAGE_WIDTH).round() as i64, || ());
        }
    }
);

const PAGE_WIDTH: f64 = 320.0;
const PAGE_HEIGHT: f64 = 320.0;

fn page_frame(index: i64) -> CGRect {
    CGRect::new(
        CGPoint::new(index as f64 * PAGE_WIDTH, 0.0),
        CGSize::new(PAGE_WIDTH, PAGE_HEIGHT),
    )
}

pub fn create(on_index_change: f64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let scroll: Retained<UIView> =
            msg_send![msg_send![class!(UIScrollView), alloc], initWithFrame: page_frame(0)];
        let _: () = msg_send![&*scroll, setPagingEnabled: true];
        let _: () = msg_send![&*scroll, setShowsHorizontalScrollIndicator: false];
        let _: () = msg_send![&*scroll, setShowsVerticalScrollIndicator: false];
        let _: () = msg_send![&*scroll, setBounces: true];

        let delegate: Retained<PerryGalleryDelegate> = msg_send![
            super(PerryGalleryDelegate::alloc().set_ivars(Cell::new(0))),
            init
        ];
        let _: () = msg_send![&*scroll, setDelegate: &*delegate];
        keep_alive(&scroll, &delegate);

        let handle = super::register_widget(scroll);
        delegate.ivars().set(handle);
        gallery::open(handle, on_index_change);
        handle
    }
}

pub fn add_image(handle: i64, url_ptr: *const u8, alt_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    let alt = unsafe { str_from_header(alt_ptr) };
    let Some(scroll) = super::get_widget(handle) else {
        return;
    };
    let Some(index) = gallery::add(handle) else {
        return;
    };
    unsafe {
        let view: Retained<AnyObject> =
            msg_send![msg_send![class!(UIImageView), alloc], initWithFrame: page_frame(index)];
        // UIViewContentModeScaleAspectFit = 1
        let _: () = msg_send![&*view, setContentMode: 1i64];
        if !alt.is_empty() {
            let _: () = msg_send![&*view, setAccessibilityLabel: &*NSString::from_str(&alt)];
        }
        let _: () = msg_send![&*scroll, addSubview: &*view];
        let content = CGSize::new((index + 1) as f64 * PAGE_WIDTH, PAGE_HEIGHT);
        let _: () = msg_send![&*scroll, setContentSize: content];

        if url.starts_with("http://") || url.starts_with("https://") {
            // A page can fill the screen of an iPad, so it keeps every pixel.
            super::remote_image::load(&url, view, f64::INFINITY);
        } else if !url.is_empty() {
            let path = NSString::from_str(&crate::assets::resolve(&url));
            let image: Option<Retained<AnyObject>> =
                msg_send![class!(UIImage), imageWithContentsOfFile: &*path];
            if let Some(image) = image {
                let _: () = msg_send![&*view, setImage: &*image];
            }
        }
    }
}

/// Jump to a page, with an animation.
pub fn set_index(handle: i64, index: i64) {
    let Some(scroll) = super::get_widget(handle) else {
        return;
    };
    gallery::turn(handle, index, || {
        let page = page_frame(index).origin;
        let _: () = unsafe { msg_send![&*scroll, setContentOffset: page, animated: true] };
    });
}
