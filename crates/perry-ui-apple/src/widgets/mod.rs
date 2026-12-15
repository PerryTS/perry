//! Widgets whose framework is the same in AppKit and UIKit.
//!
//! They keep no registry: a handle belongs to the backend's own, which also
//! ends the life of its view.

pub mod canvas;
#[cfg(not(target_os = "tvos"))]
pub mod chart;
mod exports;
pub mod graphics;
pub mod map_view;
#[cfg(not(target_os = "tvos"))]
pub mod pdf_view;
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

#[cfg(not(target_os = "tvos"))]
pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    webview::scan_gc_roots(visitor);
}
