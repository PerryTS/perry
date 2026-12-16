//! UIKit widgets of the iOS, tvOS and visionOS backends, and the registry that
//! maps a widget handle to its `UIView`.
//!
//! A widget tvOS does not have is left out of its build, and the backend
//! exports a stub for it.

pub mod accessibility;
pub mod alert;
pub mod attributed_text;
pub mod bottom_nav;
pub mod button;
#[cfg(not(target_os = "tvos"))]
pub mod camera;
#[cfg(not(target_os = "tvos"))]
pub mod combobox;
pub mod divider;
pub mod form;
pub mod hstack;
pub mod image;
#[cfg(not(target_os = "tvos"))]
pub mod image_gallery;
pub mod lazyvstack;
pub mod padding;
#[cfg_attr(target_os = "visionos", path = "visionos/picker.rs")]
pub mod picker;
pub mod progressview;
mod remote_image;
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

pub use crate::widgets::{
    click::{set_on_click, set_on_double_click},
    layer::{set_border_width, set_corner_radius, set_shadow},
    size::{set_height, set_width},
    view::{set_hugging_priority, set_opacity},
};
#[cfg(not(target_os = "tvos"))]
pub use crate::widgets::{
    date::{calendar, field as date_picker},
    qrcode, rich_text,
};
use crate::widgets::{gradient, layer, size, view};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSObjectProtocol;
use objc2_foundation::NSString;
use objc2_ui_kit::{UIStackView, UIView};
use perry_ui::geisterhand::Frame;
use std::cell::RefCell;

thread_local! {
    /// Widget handle to UIView; a handle dies with the owner it was created under.
    static WIDGETS: RefCell<perry_ui::slots::Slots<Retained<UIView>>> = const { RefCell::new(perry_ui::slots::Slots::new()) };
}

/// Store a UIView and return its handle (1-based i64).
pub fn register_widget(view: Retained<UIView>) -> i64 {
    let handle = WIDGETS.with(|w| w.borrow_mut().insert(view.clone()));
    perry_ui::reactive::owner::on_cleanup(move || release_widget(handle));
    #[cfg(feature = "geisterhand")]
    {
        let id_str = format!("gh-{}", handle);
        let ns_id = NSString::from_str(&id_str);
        unsafe {
            let _: () = objc2::msg_send![&*view, setAccessibilityIdentifier: &*ns_id];
        }
    }
    handle
}

fn is_kind(view: &AnyObject, class: &std::ffi::CStr) -> bool {
    AnyClass::get(class)
        .is_some_and(|class| unsafe { objc2::msg_send![view, isKindOfClass: class] })
}

/// What Geisterhand reads in a widget.
pub(crate) fn read_value(handle: i64) -> Option<String> {
    let view = get_widget(handle)?;
    unsafe {
        if is_kind(&view, c"UITextField") {
            let text: Option<Retained<NSString>> = objc2::msg_send![&*view, text];
            return text.map(|text| text.to_string());
        }
        if is_kind(&view, c"UISlider") {
            let value: f32 = objc2::msg_send![&*view, value];
            return Some(value.to_string());
        }
        if is_kind(&view, c"UISwitch") {
            let on: bool = objc2::msg_send![&*view, isOn];
            return Some(on.to_string());
        }
    }
    None
}

/// Every widget, for Geisterhand.
pub(crate) fn frames() -> Vec<Frame> {
    WIDGETS.with_borrow(|widgets| {
        widgets
            .iter()
            .map(|(handle, widget)| view::geisterhand_frame(handle, widget))
            .collect()
    })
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
    size::release(handle);
    scrollview::release(handle);
    perry_ui::widget::release(handle);
    let _ = Retained::autorelease_ptr(view);
}

/// Set the name VoiceOver announces. A Toggle is a container, so the name goes on its
/// switch; an image view is no accessibility element until it has a name.
pub fn set_accessibility_label(handle: i64, text_ptr: *const u8) {
    let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr) };
    let Some(view) = accessibility::target(handle) else {
        return;
    };
    crate::widgets::accessibility::set_label(&view, &text);
    unsafe {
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

/// Remove the children of a stack or of a `ZStack`, which is a plain view.
pub fn clear_children(handle: i64) {
    let Some(parent) = get_widget(handle) else {
        return;
    };
    let stack = parent.downcast_ref::<UIStackView>();
    let children = match stack {
        Some(stack) => stack.arrangedSubviews(),
        None if parent.class() == objc2::class!(UIView) => parent.subviews(),
        None => return,
    };
    for view in children.iter() {
        // The background of a gradient is not a child.
        if view.downcast_ref::<gradient::GradientView>().is_some() {
            continue;
        }
        if let Some(stack) = stack {
            stack.removeArrangedSubview(&view);
        }
        view.removeFromSuperview();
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

/// Set the border color of a widget's layer.
pub fn set_border_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    layer::set_border_color(handle, [r, g, b, a]);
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

/// Below 0.5 the gradient runs from top to bottom, otherwise from left to right.
#[allow(clippy::too_many_arguments)]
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
    gradient::set_background(handle, [r1, g1, b1, a1], [r2, g2, b2, a2], direction);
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

/// Fill the height of the parent.
pub fn match_parent_height(child_handle: i64) {
    if let Some(child) = get_widget(child_handle) {
        size::match_parent_height(&child);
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

// =============================================================================
// Cross-cutting: Enabled, Hover, DoubleClick, Animations, Tooltip, ControlSize
// =============================================================================

/// A Toggle is a container, so the state goes on the control inside.
pub fn set_enabled(handle: i64, enabled: bool) {
    if let Some(control) = accessibility::target(handle) {
        view::set_enabled(&control, enabled);
    }
}

/// Set a tooltip (no-op on iOS).
pub fn set_tooltip(_handle: i64, _text: &str) {}

/// Set control size variant (no-op on iOS).
pub fn set_control_size(_handle: i64, _size: perry_ui::ControlSize) {}

/// Run `changes` as one animation, during which the views still take touches.
pub(crate) fn animate(duration_secs: f64, changes: impl Fn() + 'static) {
    const ALLOW_USER_INTERACTION: usize = 1 << 1;
    let changes = block2::RcBlock::new(changes);
    let _: () = unsafe {
        objc2::msg_send![
            objc2::class!(UIView),
            animateWithDuration: duration_secs,
            delay: 0.0f64,
            options: ALLOW_USER_INTERACTION,
            animations: &*changes,
            completion: std::ptr::null::<block2::Block<dyn Fn(objc2::runtime::Bool)>>()
        ]
    };
}

/// Animate the opacity of a widget. `duration_secs` is in seconds.
pub fn animate_opacity(handle: i64, target: f64, duration_secs: f64) {
    animate(duration_secs, move || set_opacity(handle, target));
}

/// Animate the position of a widget by delta. `duration_secs` is in seconds.
pub fn animate_position(handle: i64, dx: f64, dy: f64, duration_secs: f64) {
    if let Some(view) = get_widget(handle) {
        animate(duration_secs, move || {
            let mut frame = view.frame();
            frame.origin.x += dx;
            frame.origin.y += dy;
            view.setFrame(frame);
        });
    }
}

/// Set on-hover (no-op on iOS).
pub fn set_on_hover(_handle: i64, _callback: f64) {}
