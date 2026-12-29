//! The surface of a `BloomView`, a view without content of its own.

use super::{NativeView, register_widget, size};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send};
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
