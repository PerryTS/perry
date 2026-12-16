//! Widgets whose framework is the same in AppKit and UIKit.
//!
//! They keep no registry: a handle belongs to the backend's own, which also
//! ends the life of its view.

pub mod accessibility;
pub mod attributed_text;
pub mod canvas;
#[cfg(not(target_os = "tvos"))]
pub mod chart;
pub mod click;
#[cfg(not(target_os = "tvos"))]
pub mod date;
mod exports;
mod font;
pub mod gradient;
pub mod graphics;
pub mod host_view;
pub mod layer;
pub mod map_view;
#[cfg(not(target_os = "tvos"))]
pub mod pdf_view;
#[cfg(not(target_os = "visionos"))]
pub mod picker;
#[cfg(not(target_os = "tvos"))]
pub mod qrcode;
#[cfg(not(target_os = "tvos"))]
pub mod rich_text;
pub mod size;
pub mod text;
pub mod toast;
pub mod view;
#[cfg(not(target_os = "tvos"))]
pub mod webview;

pub use exports::*;

#[cfg(target_os = "macos")]
pub(crate) use objc2_app_kit::NSView as NativeView;
#[cfg(not(target_os = "macos"))]
pub(crate) use objc2_ui_kit::UIView as NativeView;

#[cfg(not(target_os = "macos"))]
use crate::uikit::{get_widget, register_widget};
#[cfg(target_os = "macos")]
use appkit_registry::{
    perry_ui_macos_get_widget as get_widget, perry_ui_macos_register_widget as register_widget,
};

/// `perry-ui-macos` defines these: its registry also tracks AppKit layout slots.
#[cfg(target_os = "macos")]
mod appkit_registry {
    use super::NativeView;
    use objc2::rc::Retained;

    unsafe extern "Rust" {
        pub safe fn perry_ui_macos_register_widget(view: Retained<NativeView>) -> i64;
        pub safe fn perry_ui_macos_get_widget(handle: i64) -> Option<Retained<NativeView>>;
    }
}

/// A frame at the origin, for a view its container lays out.
fn frame(width: f64, height: f64) -> objc2_core_foundation::CGRect {
    objc2_core_foundation::CGRect::new(
        objc2_core_foundation::CGPoint::new(0.0, 0.0),
        objc2_core_foundation::CGSize::new(width, height),
    )
}

/// Keep `delegate`, which `view` holds weakly, until the view goes away or gets another one of
/// the same class.
pub fn keep_alive(view: &NativeView, delegate: &objc2_foundation::NSObject) {
    unsafe {
        objc2::ffi::objc_setAssociatedObject(
            (view as *const NativeView as *mut NativeView).cast(),
            std::ptr::from_ref(delegate.class()).cast(),
            (delegate as *const objc2_foundation::NSObject as *mut objc2_foundation::NSObject)
                .cast(),
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
}
