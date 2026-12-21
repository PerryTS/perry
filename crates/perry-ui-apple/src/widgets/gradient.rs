//! The gradient behind the content of a widget: a `CAGradientLayer`.

use super::graphics::{CgColor, Color};
use super::{get_widget, NativeView};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_core_foundation::CGPoint;

/// Replace the gradient of the widget. It runs from top to bottom for a `direction` below 0.5,
/// and from left to right for any other.
pub fn set_background(handle: i64, from: Color, to: Color, direction: f64) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    let Some(gradient) = host::add_layer(&view) else {
        return;
    };
    // The unit square of a layer starts at the top only when the view is flipped, as all are in
    // UIKit.
    #[cfg(target_os = "macos")]
    let top = if view.isFlipped() { 0.0 } else { 1.0 };
    #[cfg(not(target_os = "macos"))]
    let top = 0.0;
    let (start, end) = if direction < 0.5 {
        (CGPoint::new(0.5, top), CGPoint::new(0.5, 1.0 - top))
    } else {
        (CGPoint::new(0.0, 0.5), CGPoint::new(1.0, 0.5))
    };
    let colors = [CgColor::new(from), CgColor::new(to)];
    unsafe {
        let array: Retained<AnyObject> = msg_send![class!(NSMutableArray), new];
        for color in &colors {
            let _: () = msg_send![&*array, addObject: color.as_ptr() as *mut AnyObject];
        }
        let _: () = msg_send![&*gradient, setColors: &*array];
        let _: () = msg_send![&*gradient, setStartPoint: start];
        let _: () = msg_send![&*gradient, setEndPoint: end];
    }
}

/// A sublayer follows the size of its layer by its autoresizing mask.
#[cfg(target_os = "macos")]
mod host {
    use super::*;
    use objc2_core_foundation::CGRect;
    use objc2_foundation::{NSArray, NSString};

    const NAME: &str = "PerryGradient";
    const WIDTH_AND_HEIGHT: u32 = 1 << 1 | 1 << 4;

    pub fn add_layer(view: &NativeView) -> Option<Retained<AnyObject>> {
        let name = NSString::from_str(NAME);
        unsafe {
            let _: () = msg_send![view, setWantsLayer: true];
            let layer: Option<Retained<AnyObject>> = msg_send![view, layer];
            let layer = layer?;
            let sublayers: Option<Retained<NSArray<AnyObject>>> = msg_send![&*layer, sublayers];
            for old in sublayers.iter().flatten() {
                let old_name: Option<Retained<NSString>> = msg_send![&*old, name];
                if old_name.is_some_and(|old| old == name) {
                    let _: () = msg_send![&*old, removeFromSuperlayer];
                }
            }
            let gradient: Retained<AnyObject> = msg_send![class!(CAGradientLayer), new];
            let bounds: CGRect = msg_send![&*layer, bounds];
            let _: () = msg_send![&*gradient, setName: &*name];
            let _: () = msg_send![&*gradient, setFrame: bounds];
            let _: () = msg_send![&*gradient, setAutoresizingMask: WIDTH_AND_HEIGHT];
            let _: () = msg_send![&*layer, insertSublayer: &*gradient, atIndex: 0u32];
            Some(gradient)
        }
    }
}

/// UIKit resizes no sublayer, so the gradient is the layer of a view.
#[cfg(not(target_os = "macos"))]
mod host {
    use super::*;
    use crate::widgets::size;
    use objc2::runtime::AnyClass;
    use objc2::{define_class, ClassType};

    define_class!(
        #[unsafe(super(NativeView))]
        #[name = "PerryGradientView"]
        pub struct GradientView;

        impl GradientView {
            #[unsafe(method(layerClass))]
            fn layer_class() -> &'static AnyClass {
                class!(CAGradientLayer)
            }
        }
    );

    pub fn add_layer(view: &NativeView) -> Option<Retained<AnyObject>> {
        for old in view.subviews() {
            if old.downcast_ref::<GradientView>().is_some() {
                old.removeFromSuperview();
            }
        }
        let background: Retained<NativeView> = unsafe { msg_send![GradientView::class(), new] };
        background.setUserInteractionEnabled(false);
        view.insertSubview_atIndex(&background, 0);
        size::fill(&background, view);
        unsafe { msg_send![&*background, layer] }
    }
}
#[cfg(not(target_os = "macos"))]
pub use host::GradientView;
