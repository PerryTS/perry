//! UIKit widgets of the iOS, tvOS and visionOS backends, and the registry that
//! maps a widget handle to its `UIView`.
//!
//! A widget tvOS does not have is left out of its build, and the backend
//! exports a stub for it.

pub mod accessibility;
#[cfg(not(target_os = "tvos"))]
pub mod adbanner;
pub mod alert;
pub mod attributed_text;
pub mod bloomview;
pub mod bottom_nav;
pub mod button;
#[cfg(not(target_os = "tvos"))]
pub mod camera;
#[cfg(not(target_os = "tvos"))]
pub mod combobox;
pub mod divider;
pub mod form;
#[cfg(feature = "geisterhand")]
pub mod geisterhand_style;
pub mod hstack;
pub mod image;
#[cfg(not(target_os = "tvos"))]
pub mod image_gallery;
pub mod lazyvstack;
pub mod navstack;
pub mod padding;
#[cfg_attr(target_os = "visionos", path = "visionos/picker.rs")]
pub mod picker;
pub mod progressview;
#[cfg(not(target_os = "tvos"))]
pub mod rich_tooltip;
pub mod screenshot;
mod scroll_mutation_gate;
pub mod scrollview;
pub mod securefield;
pub mod slider;
pub mod spacer;
pub mod splitview;
pub mod tabbar;
pub mod text;
pub mod textarea;
pub mod textfield;
pub mod toast;
#[cfg_attr(target_os = "visionos", path = "visionos/toggle.rs")]
pub mod toggle;
#[cfg(not(target_os = "tvos"))]
pub mod tree_view;
pub mod vstack;
#[cfg(not(target_os = "tvos"))]
pub mod wheel_picker;
pub mod window;
pub mod zstack;

#[cfg(not(target_os = "tvos"))]
pub use crate::widgets::{
    date::{calendar, field as date_picker},
    qrcode, rich_text,
};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSObjectProtocol;
use objc2_ui_kit::{UIStackView, UIView};
use std::cell::RefCell;
use std::ffi::c_void;

thread_local! {
    /// Widget handle to UIView; a handle dies with the owner it was created under.
    static WIDGETS: RefCell<perry_ui::slots::Slots<Retained<UIView>>> = const { RefCell::new(perry_ui::slots::Slots::new()) };
    /// Stored height constraints per widget handle, so set_height can update instead of duplicate.
    static HEIGHT_CONSTRAINTS: RefCell<std::collections::HashMap<i64, Retained<AnyObject>>> = RefCell::new(std::collections::HashMap::new());
}

/// Store a UIView and return its handle (1-based i64).
pub fn register_widget(view: Retained<UIView>) -> i64 {
    let handle = WIDGETS.with(|w| w.borrow_mut().insert(view.clone()));
    perry_ui::reactive::owner::on_cleanup(move || release_widget(handle));
    #[cfg(feature = "geisterhand")]
    {
        use objc2_foundation::NSString;
        let id_str = format!("gh-{}", handle);
        let ns_id = NSString::from_str(&id_str);
        unsafe {
            let _: () = objc2::msg_send![&*view, setAccessibilityIdentifier: &*ns_id];
        }
    }
    handle
}

#[cfg(feature = "geisterhand")]
fn alloc_string_result(s: &str, out_len: *mut usize) -> *mut u8 {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let buf = unsafe { libc::malloc(len) as *mut u8 };
    if buf.is_null() {
        return std::ptr::null_mut();
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, len);
        *out_len = len;
    }
    buf
}

/// Read the current value of a widget by handle (UITextField → text, UISlider → value, UISwitch → isOn).
#[cfg(feature = "geisterhand")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_read_widget_value(handle: i64, out_len: *mut usize) -> *mut u8 {
    unsafe {
        *out_len = 0;
    }
    if let Some(view) = get_widget(handle) {
        unsafe {
            if let Some(tf_cls) = objc2::runtime::AnyClass::get(c"UITextField") {
                let is_tf: bool = objc2::msg_send![&*view, isKindOfClass: tf_cls];
                if is_tf {
                    let val: *const objc2::runtime::AnyObject = objc2::msg_send![&*view, text];
                    if !val.is_null() {
                        let ns: &objc2_foundation::NSString =
                            &*(val as *const objc2_foundation::NSString);
                        return alloc_string_result(&ns.to_string(), out_len);
                    }
                }
            }
            if let Some(slider_cls) = objc2::runtime::AnyClass::get(c"UISlider") {
                let is_slider: bool = objc2::msg_send![&*view, isKindOfClass: slider_cls];
                if is_slider {
                    let val: f32 = objc2::msg_send![&*view, value];
                    return alloc_string_result(&format!("{}", val), out_len);
                }
            }
            if let Some(switch_cls) = objc2::runtime::AnyClass::get(c"UISwitch") {
                let is_switch: bool = objc2::msg_send![&*view, isKindOfClass: switch_cls];
                if is_switch {
                    let on: bool = objc2::msg_send![&*view, isOn];
                    return alloc_string_result(if on { "true" } else { "false" }, out_len);
                }
            }
        }
    }
    std::ptr::null_mut()
}

/// Query all widgets and return JSON with handle, visible, and frame data.
#[cfg(feature = "geisterhand")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_query_widget_tree(out_len: *mut usize) -> *mut u8 {
    use objc2_core_foundation::CGRect;
    let json = WIDGETS.with(|w| {
        let widgets = w.borrow();
        let mut s = String::from("[");
        for (i, (handle, view)) in widgets.iter().enumerate() {
            if i > 0 { s.push(','); }
            unsafe {
                let hidden: bool = objc2::msg_send![&**view, isHidden];
                let visible = !hidden;
                let frame: CGRect = objc2::msg_send![&**view, frame];
                s.push_str(&format!(
                    r#"{{"handle":{},"visible":{},"frame":{{"x":{:.0},"y":{:.0},"width":{:.0},"height":{:.0}}}}}"#,
                    handle, visible, frame.origin.x, frame.origin.y, frame.size.width, frame.size.height
                ));
            }
        }
        s.push(']');
        s
    });
    let bytes = json.into_bytes();
    let len = bytes.len();
    let buf = unsafe { libc::malloc(len) as *mut u8 };
    if buf.is_null() {
        unsafe {
            *out_len = 0;
        }
        return std::ptr::null_mut();
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, len);
        *out_len = len;
    }
    buf
}

/// Retrieve the UIView for a given handle.
pub fn get_widget(handle: i64) -> Option<Retained<UIView>> {
    WIDGETS.with(|w| w.borrow().get(handle).cloned())
}

/// Retire `handle` and drop its view at the end of the current event: the
/// release may run inside an action of the view itself.
fn release_widget(handle: i64) {
    let Some(view) = WIDGETS.with(|w| w.borrow_mut().remove(handle)) else {
        return;
    };
    HEIGHT_CONSTRAINTS.with(|hc| {
        if let Some(old) = hc.borrow_mut().remove(&handle) {
            unsafe {
                let _: () = objc2::msg_send![&*old, setActive: false];
            }
        }
    });
    DOUBLE_CLICK_CALLBACKS.with(|c| c.borrow_mut().remove(&handle));
    scrollview::release(handle);
    let _ = Retained::autorelease_ptr(view);
}

/// Set the name VoiceOver announces. A Toggle is a container, so the name goes on its
/// switch; an image view is no accessibility element until it has a name.
pub fn set_accessibility_label(handle: i64, text_ptr: *const u8) {
    let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr) };
    let Some(view) = accessibility::target(handle) else {
        return;
    };
    let label = objc2_foundation::NSString::from_str(&text);
    unsafe {
        let _: () = objc2::msg_send![&*view, setAccessibilityLabel: &*label];
        let image_view = objc2::runtime::AnyClass::get(c"UIImageView").unwrap();
        if objc2::msg_send![&*view, isKindOfClass: image_view] {
            let _: () = objc2::msg_send![&*view, setIsAccessibilityElement: true];
        }
    }
}

/// Set the hidden state of a widget.
pub fn set_hidden(handle: i64, hidden: bool) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let _: () = objc2::msg_send![&*view, setHidden: hidden];
        }
    }
}

/// Remove all arranged subviews from a container (UIStackView).
/// Safe implementation: snapshots subviews before mutation, removes in reverse
/// order, and cleans up HEIGHT_CONSTRAINTS for removed widgets.
pub fn clear_children(handle: i64) {
    if let Some(parent) = get_widget(handle) {
        let is_stack = if let Some(cls) = AnyClass::get(c"UIStackView") {
            parent.isKindOfClass(cls)
        } else {
            false
        };
        if is_stack {
            let stack: &UIStackView =
                unsafe { &*(Retained::as_ptr(&parent) as *const UIStackView) };

            // Phase 1: Snapshot subviews into a Vec (avoid iterator invalidation)
            let subviews = stack.arrangedSubviews();
            let count = subviews.len();
            let mut views: Vec<Retained<UIView>> = Vec::with_capacity(count);
            for i in 0..count {
                let sv: *const UIView = unsafe { objc2::msg_send![&subviews, objectAtIndex: i] };
                if !sv.is_null() {
                    if let Some(retained) = unsafe { Retained::retain(sv as *mut UIView) } {
                        views.push(retained);
                    }
                }
            }

            // Phase 2: Collect handles for cleanup
            let handles: Vec<i64> = views
                .iter()
                .filter_map(|sv| {
                    WIDGETS.with(|w| {
                        w.borrow()
                            .iter()
                            .find(|(_, widget)| {
                                std::ptr::eq(Retained::as_ptr(widget), &**sv as *const UIView)
                            })
                            .map(|(handle, _)| handle)
                    })
                })
                .collect();

            // Phase 3: Remove views in reverse order
            for sv in views.iter().rev() {
                unsafe {
                    let _: () = objc2::msg_send![stack, removeArrangedSubview: &**sv];
                    sv.removeFromSuperview();
                }
            }

            // Phase 4: Clean up HEIGHT_CONSTRAINTS for removed widgets
            for h in &handles {
                HEIGHT_CONSTRAINTS.with(|hc| {
                    if let Some(old) = hc.borrow_mut().remove(h) {
                        unsafe {
                            let _: () = objc2::msg_send![&*old, setActive: false];
                        }
                    }
                });
            }
        }
    }
}

/// Add a child view to a parent view at a specific index.
pub fn add_child_at(parent_handle: i64, child_handle: i64, index: i64) {
    if let (Some(parent), Some(child)) = (get_widget(parent_handle), get_widget(child_handle)) {
        let is_stack = if let Some(cls) = AnyClass::get(c"UIStackView") {
            parent.isKindOfClass(cls)
        } else {
            false
        };

        if is_stack {
            let stack: &UIStackView =
                unsafe { &*(Retained::as_ptr(&parent) as *const UIStackView) };
            unsafe {
                let _: () = objc2::msg_send![stack, insertArrangedSubview: &*child, atIndex: index as usize];
            }
        } else {
            parent.addSubview(&child);
        }
    }
}

/// Put a child at a final index of its parent, moving it when it is already
/// an arranged subview; a move keeps the child's layout metadata.
pub fn insert_child(parent_handle: i64, child_handle: i64, index: usize) {
    if let (Some(parent), Some(child)) = (get_widget(parent_handle), get_widget(child_handle)) {
        if let Some(cls) = AnyClass::get(c"UIStackView") {
            if parent.isKindOfClass(cls) {
                unsafe {
                    let _: () = objc2::msg_send![&*parent, removeArrangedSubview: &*child];
                }
            }
        }
    }
    add_child_at(parent_handle, child_handle, index as i64);
}

/// Add a child view to a parent view.
/// If the parent is a UIStackView, uses addArrangedSubview for proper layout.
pub fn add_child(parent_handle: i64, child_handle: i64) {
    if let (Some(parent), Some(child)) = (get_widget(parent_handle), get_widget(child_handle)) {
        let is_stack = if let Some(cls) = AnyClass::get(c"UIStackView") {
            parent.isKindOfClass(cls)
        } else {
            false
        };

        if is_stack {
            let stack: &UIStackView =
                unsafe { &*(Retained::as_ptr(&parent) as *const UIStackView) };
            stack.addArrangedSubview(&child);
        } else {
            // Non-stack parent (e.g. ZStack/plain UIView): pin child to fill parent
            zstack::add_child(parent_handle, child_handle);
        }
    }
}

// =============================================================================
// Widget Styling (Background, Gradient, Corner Radius)
// =============================================================================

type CGFloat = f64;

unsafe extern "C" {
    fn CGColorRelease(color: *mut c_void);
    fn CGColorCreateSRGB(
        red: CGFloat,
        green: CGFloat,
        blue: CGFloat,
        alpha: CGFloat,
    ) -> *mut c_void;
}

/// Create a retained CGColor from RGBA using CGColorCreateSRGB (iOS 14+).
/// Returns a +1 retained CGColorRef that must be released with CGColorRelease.
pub unsafe fn create_cg_color(r: f64, g: f64, b: f64, a: f64) -> *mut c_void {
    CGColorCreateSRGB(r, g, b, a)
}

/// Set the border color of a widget's layer.
pub fn set_border_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let layer: *mut AnyObject = objc2::msg_send![&*view, layer];
            if !layer.is_null() {
                let color = create_cg_color(r, g, b, a);
                let _: () = objc2::msg_send![layer, setBorderColor: color];
                CGColorRelease(color);
            }
        }
    }
}

/// Set the border width of a widget's layer.
pub fn set_border_width(handle: i64, width: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let layer: *mut AnyObject = objc2::msg_send![&*view, layer];
            if !layer.is_null() {
                let _: () = objc2::msg_send![layer, setBorderWidth: width];
            }
        }
    }
}

/// Set the opacity of a widget.
pub fn set_opacity(handle: i64, alpha: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let _: () = objc2::msg_send![&*view, setAlpha: alpha];
        }
    }
}

/// Set the inner padding of a widget.
pub fn set_edge_insets(handle: i64, top: f64, left: f64, bottom: f64, right: f64) {
    if let Some(view) = get_widget(handle) {
        padding::set_edge_insets(&view, top, left, bottom, right);
    }
}

/// Set a solid background color on any widget.
///
/// Issue #1122 — on iOS 26 device, certain UIKit views silently drop
/// `setBackgroundColor:` even though the call returns normally. Two
/// confirmed cases so far:
///
/// 1. **Nested `UIStackView`** — the outer/root stack paints, but inner
///    stacks render transparent. UIStackView's iOS 14+ backgroundColor
///    routes through a hidden backing layer that the iOS 26 compositor
///    sometimes skips for non-root stacks.
/// 2. **`UIButton`** — the reported "no red rectangle at all" symptom
///    on the Wishare button. PR #1127 worked around it by switching to
///    `UIButtonTypeCustom` (avoiding the Liquid Glass tint override),
///    and we keep a `layer.backgroundColor` belt-and-suspenders here in
///    case a future iOS UIKit version intercepts `setBackgroundColor:`
///    on UIButton again.
///
/// For both we write `setBackgroundColor:` (so non-buggy paths and iOS
/// 17 simulator keep working unchanged) **and** push the same color
/// down to `layer.backgroundColor` as a CGColor. CALayer's own
/// `backgroundColor` paints reliably on iOS 26 regardless of UIKit-side
/// interception. For ordinary UIViews `setBackgroundColor:` already
/// routes to `layer.backgroundColor`, so this is a no-op there.
pub fn set_background_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let ui_color: Retained<AnyObject> = objc2::msg_send![
                AnyClass::get(c"UIColor").unwrap(),
                colorWithRed: r,
                green: g,
                blue: b,
                alpha: a
            ];
            let _: () = objc2::msg_send![&*view, setBackgroundColor: &*ui_color];

            // Layer-level fallback for views known to drop or override
            // `setBackgroundColor:` on iOS 26 device (#1122):
            //   * UIStackView — nested stacks paint transparent
            //   * UIButton    — Liquid Glass renderer may override
            // Set CALayer.backgroundColor with CGColor directly so the
            // pixels paint regardless of UIKit-side interception. For
            // ordinary UIViews this is a no-op (setBackgroundColor:
            // already updates layer.backgroundColor).
            let is_stack = AnyClass::get(c"UIStackView")
                .map(|cls| {
                    let r: bool = objc2::msg_send![&*view, isKindOfClass: cls];
                    r
                })
                .unwrap_or(false);
            let is_button = AnyClass::get(c"UIButton")
                .map(|cls| {
                    let r: bool = objc2::msg_send![&*view, isKindOfClass: cls];
                    r
                })
                .unwrap_or(false);
            if is_stack || is_button {
                let layer: *mut AnyObject = objc2::msg_send![&*view, layer];
                if !layer.is_null() {
                    let cg_color: *const std::ffi::c_void = objc2::msg_send![&*ui_color, CGColor];
                    let _: () = objc2::msg_send![layer, setBackgroundColor: cg_color];
                }
            }
        }
    }
}

/// Register a dynamic UIView subclass whose `layoutSubviews` keeps all sublayers
/// sized to the view's layer bounds. Created once via ObjC runtime.
fn gradient_bg_class() -> &'static AnyClass {
    use std::sync::Once;
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        unsafe {
            unsafe extern "C" {
                fn objc_allocateClassPair(
                    superclass: *const AnyClass,
                    name: *const std::ffi::c_char,
                    extra: usize,
                ) -> *mut AnyClass;
                fn objc_registerClassPair(cls: *mut AnyClass);
                fn class_addMethod(
                    cls: *mut AnyClass,
                    sel: objc2::runtime::Sel,
                    imp: *const std::ffi::c_void,
                    types: *const std::ffi::c_char,
                ) -> bool;
            }
            let superclass = AnyClass::get(c"UIView").unwrap();
            let cls = objc_allocateClassPair(superclass, c"PerryGradientBGView".as_ptr(), 0);
            assert!(
                !cls.is_null(),
                "Failed to allocate PerryGradientBGView class"
            );

            // Override layoutSubviews to resize all sublayers to layer.bounds
            extern "C" fn layout_subviews(this: &AnyObject, _cmd: objc2::runtime::Sel) {
                unsafe {
                    // Call [super layoutSubviews]
                    let sup = AnyClass::get(c"UIView").unwrap();
                    let _: () = objc2::msg_send![super(this, sup), layoutSubviews];
                    // Resize all sublayers to match layer bounds
                    let layer: *mut AnyObject = objc2::msg_send![this, layer];
                    if layer.is_null() {
                        return;
                    }
                    let bounds: objc2_core_foundation::CGRect = objc2::msg_send![layer, bounds];
                    let sublayers: *mut AnyObject = objc2::msg_send![layer, sublayers];
                    if !sublayers.is_null() {
                        let count: usize = objc2::msg_send![sublayers, count];
                        for i in 0..count {
                            let sub: *mut AnyObject = objc2::msg_send![sublayers, objectAtIndex: i];
                            let _: () = objc2::msg_send![sub, setFrame: bounds];
                        }
                    }
                }
            }
            class_addMethod(
                cls,
                objc2::sel!(layoutSubviews),
                layout_subviews as *const std::ffi::c_void,
                c"v@:".as_ptr(),
            );
            objc_registerClassPair(cls);
        }
    });
    AnyClass::get(c"PerryGradientBGView").unwrap()
}

/// Set a linear gradient background on any widget.
/// Uses a background UIView subclass (with layoutSubviews override) pinned via Auto Layout.
/// This ensures the CAGradientLayer always matches the view bounds, even when the
/// parent starts at zero size (common during init before Auto Layout resolves).
pub fn set_background_gradient(
    handle: i64,
    r1: f64,
    g1: f64,
    b1: f64,
    a1: f64,
    r2: f64,
    g2: f64,
    b2: f64,
    a2: f64,
    direction: f64,
) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            // Remove any existing gradient background view (tagged 9999)
            let subviews: Retained<AnyObject> = objc2::msg_send![&*view, subviews];
            let count: usize = objc2::msg_send![&*subviews, count];
            let mut i = count;
            while i > 0 {
                i -= 1;
                let sub: *mut AnyObject = objc2::msg_send![&*subviews, objectAtIndex: i];
                let tag: isize = objc2::msg_send![sub, tag];
                if tag == 9999 {
                    let _: () = objc2::msg_send![sub, removeFromSuperview];
                }
            }

            // Create PerryGradientBGView (overrides layoutSubviews to resize sublayers)
            let bg_cls = gradient_bg_class();
            let bg_view: *mut AnyObject = objc2::msg_send![bg_cls, new];
            let _: () = objc2::msg_send![bg_view, setTag: 9999isize];
            let _: () =
                objc2::msg_send![bg_view, setTranslatesAutoresizingMaskIntoConstraints: false];
            let _: () = objc2::msg_send![bg_view, setUserInteractionEnabled: false];

            // Insert as subview at index 0 (behind arranged subviews / content)
            let _: () = objc2::msg_send![&*view, insertSubview: bg_view, atIndex: 0isize];

            // Pin bg_view to parent edges via Auto Layout
            let bg_leading: *mut AnyObject = objc2::msg_send![bg_view, leadingAnchor];
            let bg_trailing: *mut AnyObject = objc2::msg_send![bg_view, trailingAnchor];
            let bg_top: *mut AnyObject = objc2::msg_send![bg_view, topAnchor];
            let bg_bottom: *mut AnyObject = objc2::msg_send![bg_view, bottomAnchor];

            let p_leading: *mut AnyObject = objc2::msg_send![&*view, leadingAnchor];
            let p_trailing: *mut AnyObject = objc2::msg_send![&*view, trailingAnchor];
            let p_top: *mut AnyObject = objc2::msg_send![&*view, topAnchor];
            let p_bottom: *mut AnyObject = objc2::msg_send![&*view, bottomAnchor];

            let c1: *mut AnyObject =
                objc2::msg_send![bg_leading, constraintEqualToAnchor: p_leading];
            let c2: *mut AnyObject =
                objc2::msg_send![bg_trailing, constraintEqualToAnchor: p_trailing];
            let c3: *mut AnyObject = objc2::msg_send![bg_top, constraintEqualToAnchor: p_top];
            let c4: *mut AnyObject = objc2::msg_send![bg_bottom, constraintEqualToAnchor: p_bottom];

            let _: () = objc2::msg_send![c1, setActive: true];
            let _: () = objc2::msg_send![c2, setActive: true];
            let _: () = objc2::msg_send![c3, setActive: true];
            let _: () = objc2::msg_send![c4, setActive: true];

            // Create CAGradientLayer on the background view
            let bg_layer: *mut AnyObject = objc2::msg_send![bg_view, layer];
            let gradient_cls =
                AnyClass::get(c"CAGradientLayer").expect("CAGradientLayer class not found");
            let gradient: *mut AnyObject = objc2::msg_send![gradient_cls, layer];

            // Create colors
            let color1 = create_cg_color(r1, g1, b1, a1);
            let color2 = create_cg_color(r2, g2, b2, a2);

            let colors: Retained<AnyObject> = {
                let arr_cls = AnyClass::get(c"NSMutableArray").unwrap();
                let arr: *mut AnyObject = objc2::msg_send![arr_cls, arrayWithCapacity: 2usize];
                let _: () = objc2::msg_send![arr, addObject: color1 as *mut AnyObject];
                let _: () = objc2::msg_send![arr, addObject: color2 as *mut AnyObject];
                Retained::retain(arr).unwrap()
            };
            let _: () = objc2::msg_send![gradient, setColors: &*colors];
            CGColorRelease(color1);
            CGColorRelease(color2);

            // Set direction
            if direction < 0.5 {
                let start = objc2_core_foundation::CGPoint::new(0.5, 0.0);
                let end = objc2_core_foundation::CGPoint::new(0.5, 1.0);
                let _: () = objc2::msg_send![gradient, setStartPoint: start];
                let _: () = objc2::msg_send![gradient, setEndPoint: end];
            } else {
                let start = objc2_core_foundation::CGPoint::new(0.0, 0.5);
                let end = objc2_core_foundation::CGPoint::new(1.0, 0.5);
                let _: () = objc2::msg_send![gradient, setStartPoint: start];
                let _: () = objc2::msg_send![gradient, setEndPoint: end];
            }

            // Add gradient to the background view's layer
            let _: () = objc2::msg_send![bg_layer, addSublayer: gradient];
        }
    }
}

/// Set corner radius on any widget via its layer.
pub fn set_corner_radius(handle: i64, radius: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let layer: *mut AnyObject = objc2::msg_send![&*view, layer];
            if !layer.is_null() {
                let _: () = objc2::msg_send![layer, setCornerRadius: radius];
            }
            let _: () = objc2::msg_send![&*view, setClipsToBounds: true];
        }
    }
}

/// Set a fixed width constraint on a widget.
pub fn set_width(handle: i64, width: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let width_anchor: Retained<AnyObject> = objc2::msg_send![&*view, widthAnchor];
            let constraint: Retained<AnyObject> = objc2::msg_send![
                &*width_anchor, constraintEqualToConstant: width
            ];
            let _: () = objc2::msg_send![&*constraint, setActive: true];
        }
    }
}

/// Set a fixed height constraint on a widget.
/// Idempotent: deactivates any previous height constraint before creating a new one.
pub fn set_height(handle: i64, height: f64) {
    if let Some(view) = get_widget(handle) {
        // Deactivate old height constraint if any
        HEIGHT_CONSTRAINTS.with(|hc| {
            let mut map = hc.borrow_mut();
            if let Some(old) = map.remove(&handle) {
                unsafe {
                    let _: () = objc2::msg_send![&*old, setActive: false];
                }
            }
        });
        unsafe {
            let height_anchor: Retained<AnyObject> = objc2::msg_send![&*view, heightAnchor];
            let constraint: Retained<AnyObject> = objc2::msg_send![
                &*height_anchor, constraintEqualToConstant: height
            ];
            let _: () = objc2::msg_send![&*constraint, setActive: true];
            HEIGHT_CONSTRAINTS.with(|hc| {
                hc.borrow_mut().insert(handle, constraint);
            });
        }
    }
}

/// Remove a child view from a parent view.
/// If the parent is a UIStackView, removes from arranged subviews first.
pub fn remove_child(parent_handle: i64, child_handle: i64) {
    if let (Some(parent), Some(child)) = (get_widget(parent_handle), get_widget(child_handle)) {
        let is_stack = if let Some(cls) = AnyClass::get(c"UIStackView") {
            parent.isKindOfClass(cls)
        } else {
            false
        };

        if is_stack {
            let stack: &UIStackView =
                unsafe { &*(Retained::as_ptr(&parent) as *const UIStackView) };
            unsafe {
                let _: () = objc2::msg_send![stack, removeArrangedSubview: &*child];
            }
        }
        child.removeFromSuperview();
    }
}

/// Reorder a child widget within a parent (UIStackView) by index.
pub fn reorder_child(parent_handle: i64, from_index: i64, to_index: i64) {
    if let Some(parent) = get_widget(parent_handle) {
        let is_stack = if let Some(cls) = AnyClass::get(c"UIStackView") {
            parent.isKindOfClass(cls)
        } else {
            false
        };
        if is_stack {
            let stack: &UIStackView =
                unsafe { &*(Retained::as_ptr(&parent) as *const UIStackView) };
            let subviews = stack.arrangedSubviews();
            let from = from_index as usize;
            if from < subviews.len() {
                // Get child at index via objectAtIndex:
                unsafe {
                    let child: *mut AnyObject = objc2::msg_send![&*subviews, objectAtIndex: from];
                    if !child.is_null() {
                        let _: () = objc2::msg_send![stack, removeArrangedSubview: child];
                        let _: () = objc2::msg_send![stack, insertArrangedSubview: child, atIndex: to_index as usize];
                    }
                }
            }
        }
    }
}

/// Pin a child view's width to match its containing UIStackView.
pub fn match_parent_width(child_handle: i64) {
    if let Some(child) = get_widget(child_handle) {
        unsafe {
            let stack_cls = AnyClass::get(c"UIStackView");
            if stack_cls.is_none() {
                return;
            }
            let stack_cls = stack_cls.unwrap();
            let mut sv: *const UIView = objc2::msg_send![&*child, superview];
            let mut found_stack: *const UIView = std::ptr::null();
            let mut depth = 0;
            while !sv.is_null() && depth < 10 {
                let is_stack: bool = objc2::msg_send![sv, isKindOfClass: stack_cls];
                if is_stack {
                    found_stack = sv;
                    break;
                }
                sv = objc2::msg_send![sv, superview];
                depth += 1;
            }
            if found_stack.is_null() {
                return;
            }
            let child_width: Retained<AnyObject> = objc2::msg_send![&*child, widthAnchor];
            // Use layoutMarginsGuide so the constraint respects the parent's padding/edge insets
            let margins_guide: Retained<AnyObject> =
                objc2::msg_send![found_stack, layoutMarginsGuide];
            let stack_width: Retained<AnyObject> = objc2::msg_send![&*margins_guide, widthAnchor];
            let c: Retained<AnyObject> =
                objc2::msg_send![&*child_width, constraintEqualToAnchor: &*stack_width];
            let _: () = objc2::msg_send![&*c, setActive: true];
        }
    }
}

/// Pin a child view's top and bottom anchors to its superview, forcing it to
/// fill the parent's height.
pub fn match_parent_height(child_handle: i64) {
    if let Some(child) = get_widget(child_handle) {
        unsafe {
            let superview_ptr: *const UIView = objc2::msg_send![&*child, superview];
            if superview_ptr.is_null() {
                return;
            }
            let child_top: Retained<AnyObject> = objc2::msg_send![&*child, topAnchor];
            let child_bottom: Retained<AnyObject> = objc2::msg_send![&*child, bottomAnchor];
            let parent_top: Retained<AnyObject> = objc2::msg_send![superview_ptr, topAnchor];
            let parent_bottom: Retained<AnyObject> = objc2::msg_send![superview_ptr, bottomAnchor];
            let top_c: Retained<AnyObject> =
                objc2::msg_send![&*child_top, constraintEqualToAnchor: &*parent_top];
            let bot_c: Retained<AnyObject> =
                objc2::msg_send![&*child_bottom, constraintEqualToAnchor: &*parent_bottom];
            let _: () = objc2::msg_send![&*top_c, setActive: true];
            let _: () = objc2::msg_send![&*bot_c, setActive: true];
        }
    }
}

/// Nothing to set: a `UIStackView` always gives the space of a hidden child to the others.
pub fn set_detaches_hidden(_handle: i64, _detaches: bool) {}

fn stack(handle: i64) -> Option<Retained<UIView>> {
    use objc2_foundation::NSObjectProtocol;
    let class = AnyClass::get(c"UIStackView")?;
    get_widget(handle).filter(|view| view.isKindOfClass(class))
}

pub fn set_distribution(handle: i64, distribution: i64) {
    if let Some(stack) = stack(handle) {
        let _: () = unsafe { objc2::msg_send![&*stack, setDistribution: distribution.max(0)] };
    }
}

/// `alignment` is a value of `NSLayoutAttribute`, and `setAlignment:` raises for any other than
/// its own 0 to 5.
pub fn set_alignment(handle: i64, alignment: i64) {
    let alignment: i64 = match alignment {
        0 | 7 | 8 => 0, // Width and height fill.
        1 | 3 | 5 => 1, // Left, top and leading.
        2 | 4 | 6 => 4, // Right, bottom and trailing.
        9 | 10 => 3,    // Both centers.
        11 => 5,        // Last baseline.
        12 => 2,        // First baseline.
        _ => return,
    };
    if let Some(stack) = stack(handle) {
        let _: () = unsafe { objc2::msg_send![&*stack, setAlignment: alignment] };
    }
}

/// A layer ignores the alpha of the color, so it goes in the opacity of the shadow.
pub fn set_shadow(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
    blur: f64,
    offset_x: f64,
    offset_y: f64,
) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    unsafe {
        let layer: *mut AnyObject = objc2::msg_send![&*view, layer];
        if layer.is_null() {
            return;
        }
        let color = create_cg_color(r, g, b, 1.0);
        let _: () = objc2::msg_send![layer, setShadowColor: color];
        CGColorRelease(color);
        let _: () = objc2::msg_send![layer, setShadowOpacity: a as f32];
        let _: () = objc2::msg_send![layer, setShadowRadius: blur];
        let offset = objc2_core_foundation::CGSize::new(offset_x, offset_y);
        let _: () = objc2::msg_send![layer, setShadowOffset: offset];
        // A layer that clips also clips its shadow.
        let _: () = objc2::msg_send![layer, setMasksToBounds: false];
    }
}

/// Set the content hugging priority for both axes.
pub fn set_hugging_priority(handle: i64, priority: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let p = priority as f32;
            // UILayoutConstraintAxis: 0 = Horizontal, 1 = Vertical
            let _: () = objc2::msg_send![&*view, setContentHuggingPriority: p, forAxis: 0isize];
            let _: () = objc2::msg_send![&*view, setContentHuggingPriority: p, forAxis: 1isize];
        }
    }
}

// =============================================================================
// Cross-cutting: Enabled, Hover, DoubleClick, Animations, Tooltip, ControlSize
// =============================================================================

use std::collections::HashMap;

thread_local! {
    static DOUBLE_CLICK_CALLBACKS: RefCell<HashMap<i64, f64>> = RefCell::new(HashMap::new());
}

pub fn scan_widgets_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    DOUBLE_CLICK_CALLBACKS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

/// Set the enabled state of any UIControl-based widget.
pub fn set_enabled(handle: i64, enabled: bool) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let _: () = objc2::msg_send![&*view, setEnabled: enabled];
        }
    }
}

/// Set a tooltip (no-op on iOS).
pub fn set_tooltip(_handle: i64, _text: &str) {}

/// Set control size variant (no-op on iOS).
pub fn set_control_size(_handle: i64, _size: i64) {}

/// Animate the opacity of a widget. `duration_secs` is in seconds.
pub fn animate_opacity(handle: i64, target: f64, duration_secs: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let layer: *mut AnyObject = objc2::msg_send![&*view, layer];
            let anim_cls = AnyClass::get(c"CABasicAnimation").unwrap();
            let key = objc2_foundation::NSString::from_str("opacity");
            let anim: *mut AnyObject = objc2::msg_send![anim_cls, animationWithKeyPath: &*key];
            let target_ns: Retained<AnyObject> = objc2::msg_send![
                AnyClass::get(c"NSNumber").unwrap(), numberWithDouble: target
            ];
            let _: () = objc2::msg_send![anim, setToValue: &*target_ns];
            let _: () = objc2::msg_send![anim, setDuration: duration_secs];
            let _: () = objc2::msg_send![anim, setFillMode:
                &*objc2_foundation::NSString::from_str("forwards")];
            let _: () = objc2::msg_send![anim, setRemovedOnCompletion: false];
            let _: () = objc2::msg_send![layer, addAnimation: anim, forKey: &*key];
            let _: () = objc2::msg_send![&*view, setAlpha: target];
        }
    }
}

/// Animate the position of a widget by delta. `duration_secs` is in seconds.
pub fn animate_position(handle: i64, dx: f64, dy: f64, duration_secs: f64) {
    if let Some(view) = get_widget(handle) {
        unsafe {
            let frame: objc2_core_foundation::CGRect = objc2::msg_send![&*view, frame];
            let new_frame = objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(frame.origin.x + dx, frame.origin.y + dy),
                frame.size,
            );
            let layer: *mut AnyObject = objc2::msg_send![&*view, layer];
            let anim_cls = AnyClass::get(c"CABasicAnimation").unwrap();
            let key = objc2_foundation::NSString::from_str("position");
            let anim: *mut AnyObject = objc2::msg_send![anim_cls, animationWithKeyPath: &*key];
            let _: () = objc2::msg_send![anim, setDuration: duration_secs];
            let _: () = objc2::msg_send![layer, addAnimation: anim, forKey: &*key];
            let _: () = objc2::msg_send![&*view, setFrame: new_frame];
        }
    }
}

/// Set on-hover (no-op on iOS).
pub fn set_on_hover(_handle: i64, _callback: f64) {}

/// Set a single-tap handler for any widget.
pub fn set_on_click(handle: i64, callback: f64) {
    button::set_on_tap(handle, callback);
}

/// Set a double-tap handler.
pub fn set_on_double_click(handle: i64, callback: f64) {
    DOUBLE_CLICK_CALLBACKS.with(|cbs| {
        cbs.borrow_mut().insert(handle, callback);
    });
    if let Some(view) = get_widget(handle) {
        unsafe {
            let gr_cls = AnyClass::get(c"UITapGestureRecognizer").unwrap();
            let recognizer: *mut AnyObject = objc2::msg_send![gr_cls, alloc];
            let recognizer: *mut AnyObject = objc2::msg_send![recognizer, init];
            let _: () = objc2::msg_send![recognizer, setNumberOfTapsRequired: 2i64];
            let _: () = objc2::msg_send![&*view, addGestureRecognizer: recognizer];
        }
    }
}

/// Visit the callbacks held by live widgets.
pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    bottom_nav::scan_bottom_nav_gc_roots(visitor);
    button::scan_button_gc_roots(visitor);
    lazyvstack::scan_lazyvstack_gc_roots(visitor);
    scan_widgets_gc_roots(visitor);
    #[cfg(not(target_os = "visionos"))]
    picker::scan_picker_gc_roots(visitor);
    scrollview::scan_scrollview_gc_roots(visitor);
    securefield::scan_securefield_gc_roots(visitor);
    slider::scan_slider_gc_roots(visitor);
    tabbar::scan_tabbar_gc_roots(visitor);
    textarea::scan_textarea_gc_roots(visitor);
    textfield::scan_textfield_gc_roots(visitor);
    #[cfg(not(target_os = "visionos"))]
    toggle::scan_toggle_gc_roots(visitor);
    #[cfg(not(target_os = "tvos"))]
    {
        camera::scan_camera_gc_roots(visitor);
        combobox::scan_combobox_gc_roots(visitor);
        image_gallery::scan_image_gallery_gc_roots(visitor);
        wheel_picker::scan_wheel_picker_gc_roots(visitor);
    }
}
