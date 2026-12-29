//! Borders, corners and shadows: the `CALayer` behind a widget.

use super::graphics::{CgColor, Color};
use super::{NativeView, get_widget};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::CGSize;
use perry_ui::style::Shadow;

/// The layer of `view`, which AppKit creates on demand.
fn layer(view: &NativeView) -> Option<Retained<AnyObject>> {
    unsafe {
        #[cfg(target_os = "macos")]
        let _: () = msg_send![view, setWantsLayer: true];
        msg_send![view, layer]
    }
}

fn with_layer(handle: i64, change: impl FnOnce(&AnyObject)) {
    if let Some(layer) = get_widget(handle).and_then(|view| layer(&view)) {
        change(&layer);
    }
}

pub fn set_border_color(handle: i64, color: Color) {
    with_layer(handle, |layer| {
        let color = CgColor::new(color);
        let _: () = unsafe { msg_send![layer, setBorderColor: color.as_ptr()] };
    });
}

pub fn set_border_width(handle: i64, width: f64) {
    with_layer(handle, |layer| {
        let _: () = unsafe { msg_send![layer, setBorderWidth: width] };
    });
}

/// Round the corners and clip the content to them.
pub fn set_corner_radius(handle: i64, radius: f64) {
    with_layer(handle, |layer| unsafe {
        let _: () = msg_send![layer, setCornerRadius: radius];
        let _: () = msg_send![layer, setMasksToBounds: true];
    });
}

/// A layer ignores the alpha of the color, so it goes in the opacity of the shadow.
pub fn set_shadow(handle: i64, shadow: Shadow) {
    let Shadow {
        color: [r, g, b, a],
        blur,
        offset_x,
        offset_y,
    } = shadow;
    with_layer(handle, |layer| unsafe {
        let color = CgColor::new([r, g, b, 1.0]);
        let _: () = msg_send![layer, setShadowColor: color.as_ptr()];
        let _: () = msg_send![layer, setShadowOpacity: a as f32];
        let _: () = msg_send![layer, setShadowRadius: blur];
        let _: () = msg_send![layer, setShadowOffset: CGSize::new(offset_x, offset_y)];
        // A layer that clips also clips its shadow.
        let _: () = msg_send![layer, setMasksToBounds: false];
    });
}
