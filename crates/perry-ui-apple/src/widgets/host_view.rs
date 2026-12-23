//! Views without content of their own: the surface of a `BloomView` and the slot of an `AdBanner`.

use super::{register_widget, size, NativeView};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_foundation::MainThreadMarker;

define_class!(
    #[unsafe(super(NativeView))]
    #[name = "PerryBloomView"]
    struct PerryBloomView;

    impl PerryBloomView {
        /// AppKit only sends keys to a view that accepts them.
        #[cfg(target_os = "macos")]
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }
    }
);

/// The view that an external renderer draws in. It is 0 away from the main thread.
pub fn create_bloom_view(width: f64, height: f64) -> i64 {
    let Some(mtm) = MainThreadMarker::new() else {
        return 0;
    };
    let view: Retained<PerryBloomView> = unsafe { msg_send![PerryBloomView::alloc(mtm), init] };
    register(view.into_super(), width, height)
}

/// Google has no Mobile Ads SDK for the Mac, and the other Apple backends do not link theirs, so
/// the banner only takes its place in the layout.
pub fn create_ad_banner(size_key: &str) -> i64 {
    let Some(mtm) = MainThreadMarker::new() else {
        return 0;
    };
    let (width, height) = perry_ui::ad_banner::size(size_key);
    let view: Retained<NativeView> = unsafe { msg_send![NativeView::alloc(mtm), init] };
    register(view, width, height)
}

/// A view without content has no size of its own, and a renderer cannot use an empty surface.
fn register(view: Retained<NativeView>, width: f64, height: f64) -> i64 {
    let _: () = unsafe { msg_send![&*view, setTranslatesAutoresizingMaskIntoConstraints: false] };
    let handle = register_widget(view);
    if width.is_finite() && width >= 1.0 {
        size::set_width(handle, width);
    }
    if height.is_finite() && height >= 1.0 {
        size::set_height(handle, height);
    }
    handle
}
