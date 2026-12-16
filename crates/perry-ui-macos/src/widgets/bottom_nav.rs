//! Issue #553 — `BottomNavigation` (5-tab bottom bar with icon + label + badge).
//!
//! macOS has no native bottom-nav primitive (NSTabView is top-aligned and
//! styled differently), so this builds the bar manually as an NSStackView
//! of NSButton tab items. Each item shows an SF Symbol on top of a small
//! label; the currently selected item gets a tinted color and the others
//! show in a muted gray. Optional badge is drawn as a red NSTextField
//! pinned to the top-right of the icon.
//!
//! On iOS the equivalent widget uses UITabBar / UITabBarItem natively
//! (see crates/perry-ui-apple/src/uikit/bottom_nav.rs).

use crate::srgb;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::NSView;
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};
use perry_ui_apple::widgets::text::ALIGN_CENTER;
use std::cell::RefCell;
use std::collections::HashMap;

use perry_ffi::copy_string_from_raw as str_from_header;

struct ItemViews {
    container: Retained<NSView>,
    button: Retained<AnyObject>,
    icon_view: Retained<AnyObject>,
    label_view: Retained<AnyObject>,
    badge_view: Option<Retained<AnyObject>>,
}

struct BottomNavState {
    bar_view: Retained<NSView>,
    items: Vec<ItemViews>,
    on_select: HeldCallback,
    selected_index: i64,
    /// Issue #706 — explicit RGBA tint for the selected tab. None means
    /// keep the iOS-system-blue default that `apply_styling` uses.
    selected_tint: Option<(f64, f64, f64, f64)>,
    /// Issue #706 — explicit RGBA tint for unselected tabs. None falls
    /// back to NSColor.secondaryLabelColor.
    unselected_tint: Option<(f64, f64, f64, f64)>,
}

thread_local! {
    static BOTTOM_NAVS: RefCell<HashMap<i64, BottomNavState>> = RefCell::new(HashMap::new());
}

const ITEM_WIDTH: f64 = 72.0;
const BAR_HEIGHT: f64 = 56.0;
const ICON_SIZE: f64 = 22.0;

/// Create a BottomNavigation bar. Items are added with `add_item`.
pub fn create(on_select: f64) -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let stack_cls = AnyClass::get(c"NSStackView").unwrap();
        let stack: Retained<AnyObject> = msg_send![stack_cls, new];
        // NSUserInterfaceLayoutOrientationHorizontal = 0
        let _: () = msg_send![&*stack, setOrientation: 0i64];
        // NSStackViewDistributionFillEqually = 1
        let _: () = msg_send![&*stack, setDistribution: 1i64];
        let _: () = msg_send![&*stack, setSpacing: 0.0f64];
        let _: () = msg_send![&*stack, setEdgeInsets: objc2_foundation::NSEdgeInsets {
            top: 4.0,
            left: 0.0,
            bottom: 4.0,
            right: 0.0,
        }];
        let _: () = msg_send![&*stack, setTranslatesAutoresizingMaskIntoConstraints: false];

        // Force a fixed bar height so the bottom-nav looks like a bar
        // rather than something that grows with the available space.
        let height_anchor: Retained<AnyObject> = msg_send![&*stack, heightAnchor];
        let constraint: Retained<AnyObject> =
            msg_send![&*height_anchor, constraintEqualToConstant: BAR_HEIGHT];
        let _: () = msg_send![&*constraint, setActive: true];

        let view: Retained<NSView> = Retained::cast_unchecked(stack.clone());
        let handle = super::register_widget(view.clone());

        BOTTOM_NAVS.with(|s| {
            s.borrow_mut().insert(
                handle,
                BottomNavState {
                    bar_view: view,
                    items: Vec::new(),
                    on_select: HeldCallback::new(on_select),
                    selected_index: 0,
                    selected_tint: None,
                    unselected_tint: None,
                },
            );
        });
        handle
    }
}

/// Add a tab item (icon + label) to a BottomNavigation bar.
pub fn add_item(bar_handle: i64, icon_ptr: *const u8, label_ptr: *const u8) {
    let icon = unsafe { str_from_header(icon_ptr) };
    let label = unsafe { str_from_header(label_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        // Build the item container as a transparent NSButton with custom
        // subviews — gives us click handling for free + lets us draw the
        // icon/label/badge ourselves.
        let btn_cls = AnyClass::get(c"NSButton").unwrap();
        let button: Retained<AnyObject> = msg_send![btn_cls, new];
        let _: () = msg_send![&*button, setBordered: false];
        let _: () = msg_send![&*button, setTitle: &*NSString::from_str("")];
        // NSBezelStyleTexturedSquare == 11; we don't want any bezel so
        // setBordered:false is enough, but also set imagePosition to none
        // (the icon is a separate subview, not the button's image).
        let _: () = msg_send![&*button, setImagePosition: 0i64];
        let _: () = msg_send![&*button, setTranslatesAutoresizingMaskIntoConstraints: false];

        let item_index = BOTTOM_NAVS.with(|s| {
            s.borrow()
                .get(&bar_handle)
                .map(|st| st.items.len() as i64)
                .unwrap_or(0)
        });

        on_action(&button, move |_| {
            select_index(bar_handle, item_index);
            let on_select =
                BOTTOM_NAVS.with(|s| s.borrow().get(&bar_handle).map(|bar| bar.on_select.clone()));
            if let Some(on_select) = on_select {
                on_select.call("bottom navigation onSelect", Some(item_index as f64));
            }
        });

        // Icon: NSImageView with SF Symbol if available.
        let iv_cls = AnyClass::get(c"NSImageView").unwrap();
        let icon_view: Retained<AnyObject> = msg_send![iv_cls, new];
        let _: () = msg_send![&*icon_view, setTranslatesAutoresizingMaskIntoConstraints: false];
        if !icon.is_empty() {
            let img_cls = AnyClass::get(c"NSImage").unwrap();
            let ns_icon = NSString::from_str(&icon);
            let nil: *const AnyObject = std::ptr::null();
            let image: *mut AnyObject = msg_send![
                img_cls,
                imageWithSystemSymbolName: &*ns_icon,
                accessibilityDescription: nil
            ];
            if !image.is_null() {
                let _: () = msg_send![&*icon_view, setImage: image];
            }
        }

        // Label: small NSTextField with .controlTextColor.
        let tf_cls = AnyClass::get(c"NSTextField").unwrap();
        let ns_label = NSString::from_str(&label);
        let label_view: Retained<AnyObject> = msg_send![tf_cls, labelWithString: &*ns_label];
        let _: () = msg_send![&*label_view, setTranslatesAutoresizingMaskIntoConstraints: false];
        let _: () = msg_send![&*label_view, setAlignment: ALIGN_CENTER];
        let font_cls = AnyClass::get(c"NSFont").unwrap();
        let font: Retained<AnyObject> = msg_send![font_cls, systemFontOfSize: 10.0f64];
        let _: () = msg_send![&*label_view, setFont: &*font];

        let _: () = msg_send![&*button, addSubview: &*icon_view];
        let _: () = msg_send![&*button, addSubview: &*label_view];

        // Constrain icon/label inside button.
        let btn_top: Retained<AnyObject> = msg_send![&*button, topAnchor];
        let btn_bot: Retained<AnyObject> = msg_send![&*button, bottomAnchor];
        let btn_cx: Retained<AnyObject> = msg_send![&*button, centerXAnchor];

        let icon_top: Retained<AnyObject> = msg_send![&*icon_view, topAnchor];
        let icon_w: Retained<AnyObject> = msg_send![&*icon_view, widthAnchor];
        let icon_h: Retained<AnyObject> = msg_send![&*icon_view, heightAnchor];
        let icon_cx: Retained<AnyObject> = msg_send![&*icon_view, centerXAnchor];

        let label_bot: Retained<AnyObject> = msg_send![&*label_view, bottomAnchor];
        let label_cx: Retained<AnyObject> = msg_send![&*label_view, centerXAnchor];
        let label_top: Retained<AnyObject> = msg_send![&*label_view, topAnchor];
        let icon_bot: Retained<AnyObject> = msg_send![&*icon_view, bottomAnchor];

        let constraints: [Retained<AnyObject>; 8] = [
            msg_send![&*icon_top, constraintEqualToAnchor: &*btn_top, constant: 4.0f64],
            msg_send![&*icon_w, constraintEqualToConstant: ICON_SIZE],
            msg_send![&*icon_h, constraintEqualToConstant: ICON_SIZE],
            msg_send![&*icon_cx, constraintEqualToAnchor: &*btn_cx],
            msg_send![&*label_bot, constraintEqualToAnchor: &*btn_bot, constant: -4.0f64],
            msg_send![&*label_cx, constraintEqualToAnchor: &*btn_cx],
            msg_send![&*label_top, constraintEqualToAnchor: &*icon_bot, constant: 2.0f64],
            msg_send![&*button, widthAnchor],
        ];
        // Activate the first 7; the 8th is the widthAnchor we re-use to set ITEM_WIDTH below.
        for c in &constraints[..7] {
            let _: () = msg_send![&**c, setActive: true];
        }
        let width_constraint: Retained<AnyObject> =
            msg_send![&*constraints[7], constraintGreaterThanOrEqualToConstant: ITEM_WIDTH];
        let _: () = msg_send![&*width_constraint, setActive: true];

        // Add to the stack.
        if let Some(bar_view) = super::get_widget(bar_handle) {
            let _: () = msg_send![&*bar_view, addArrangedSubview: &*button];
        }

        BOTTOM_NAVS.with(|s| {
            if let Some(state) = s.borrow_mut().get_mut(&bar_handle) {
                state.items.push(ItemViews {
                    container: Retained::cast_unchecked(button.clone()),
                    button,
                    icon_view,
                    label_view,
                    badge_view: None,
                });
            }
        });

        // Apply selected styling — first item is selected by default.
        apply_styling(bar_handle);
    }
}

/// Set or clear the badge text on a tab item. Empty string clears the badge.
pub fn set_badge(bar_handle: i64, index: i64, badge_ptr: *const u8) {
    let badge_str = unsafe { str_from_header(badge_ptr) };
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    BOTTOM_NAVS.with(|s| {
        let mut nav = s.borrow_mut();
        let Some(state) = nav.get_mut(&bar_handle) else {
            return;
        };
        let Some(item) = state.items.get_mut(index as usize) else {
            return;
        };
        unsafe {
            // Remove old badge, if any.
            if let Some(old) = item.badge_view.take() {
                let _: () = msg_send![&*old, removeFromSuperview];
            }
            if badge_str.is_empty() {
                return;
            }

            let tf_cls = AnyClass::get(c"NSTextField").unwrap();
            let ns_badge = NSString::from_str(&badge_str);
            let badge: Retained<AnyObject> = msg_send![tf_cls, labelWithString: &*ns_badge];
            let _: () = msg_send![&*badge, setTranslatesAutoresizingMaskIntoConstraints: false];
            let _: () = msg_send![&*badge, setAlignment: ALIGN_CENTER];
            let _: () = msg_send![&*badge, setBordered: false];
            let _: () = msg_send![&*badge, setDrawsBackground: true];

            let red = srgb::ns_color(0.85, 0.20, 0.20, 1.0);
            let white = objc2_app_kit::NSColor::whiteColor();
            let _: () = msg_send![&*badge, setBackgroundColor: &*red];
            let _: () = msg_send![&*badge, setTextColor: &*white];
            let font_cls = AnyClass::get(c"NSFont").unwrap();
            let font: Retained<AnyObject> = msg_send![font_cls, boldSystemFontOfSize: 9.0f64];
            let _: () = msg_send![&*badge, setFont: &*font];

            // NSTextField doesn't draw rounded corners by default; opt-in
            // via the wantsLayer / cornerRadius pair.
            let _: () = msg_send![&*badge, setWantsLayer: true];
            let layer: Retained<AnyObject> = msg_send![&*badge, layer];
            let _: () = msg_send![&*layer, setCornerRadius: 8.0f64];

            let _: () = msg_send![&*item.button, addSubview: &*badge];

            // Pin badge to top-right of the icon.
            let badge_top: Retained<AnyObject> = msg_send![&*badge, topAnchor];
            let badge_left: Retained<AnyObject> = msg_send![&*badge, leadingAnchor];
            let badge_h: Retained<AnyObject> = msg_send![&*badge, heightAnchor];
            let badge_w: Retained<AnyObject> = msg_send![&*badge, widthAnchor];
            let icon_top: Retained<AnyObject> = msg_send![&*item.icon_view, topAnchor];
            let icon_trail: Retained<AnyObject> = msg_send![&*item.icon_view, trailingAnchor];
            let cs: [Retained<AnyObject>; 4] = [
                msg_send![&*badge_top, constraintEqualToAnchor: &*icon_top, constant: -4.0f64],
                msg_send![&*badge_left, constraintEqualToAnchor: &*icon_trail, constant: -4.0f64],
                msg_send![&*badge_h, constraintEqualToConstant: 16.0f64],
                msg_send![&*badge_w, constraintGreaterThanOrEqualToConstant: 16.0f64],
            ];
            for c in &cs {
                let _: () = msg_send![&**c, setActive: true];
            }

            item.badge_view = Some(badge);
        }
    });
}

/// Programmatically select a tab. Does NOT fire the on-select callback.
pub fn set_selected(bar_handle: i64, index: i64) {
    select_index(bar_handle, index);
}

fn select_index(bar_handle: i64, index: i64) {
    BOTTOM_NAVS.with(|s| {
        if let Some(state) = s.borrow_mut().get_mut(&bar_handle) {
            if (index as usize) < state.items.len() {
                state.selected_index = index;
            }
        }
    });
    apply_styling(bar_handle);
}

fn apply_styling(bar_handle: i64) {
    BOTTOM_NAVS.with(|s| {
        let nav = s.borrow();
        let Some(state) = nav.get(&bar_handle) else {
            return;
        };
        unsafe {
            let (r, g, b, a) = state.selected_tint.unwrap_or((0.000, 0.478, 1.000, 1.0));
            let selected = srgb::ns_color(r, g, b, a);
            let muted = match state.unselected_tint {
                Some((r, g, b, a)) => srgb::ns_color(r, g, b, a),
                None => objc2_app_kit::NSColor::secondaryLabelColor(),
            };
            for (i, item) in state.items.iter().enumerate() {
                let is_selected = i as i64 == state.selected_index;
                let color: &objc2_app_kit::NSColor = if is_selected { &selected } else { &muted };
                // Tint the icon symbol.
                let _: () = msg_send![&*item.icon_view, setContentTintColor: color];
                // Tint the label.
                let _: () = msg_send![&*item.label_view, setTextColor: color];
            }
        }
    });
}

/// Issue #706 — set the explicit tint applied to the active tab's icon
/// and label. RGBA values are in 0.0-1.0 range.
pub fn set_tint_color(bar_handle: i64, r: f64, g: f64, b: f64, a: f64) {
    BOTTOM_NAVS.with(|s| {
        if let Some(state) = s.borrow_mut().get_mut(&bar_handle) {
            state.selected_tint = Some((r, g, b, a));
        }
    });
    apply_styling(bar_handle);
}

/// Issue #706 — set the explicit tint applied to inactive tabs.
pub fn set_unselected_tint_color(bar_handle: i64, r: f64, g: f64, b: f64, a: f64) {
    BOTTOM_NAVS.with(|s| {
        if let Some(state) = s.borrow_mut().get_mut(&bar_handle) {
            state.unselected_tint = Some((r, g, b, a));
        }
    });
    apply_styling(bar_handle);
}

// references BottomNavState.bar_view so the field is not reported unread; nothing calls it
#[allow(dead_code)]
fn _touch(state: &BottomNavState) -> *const AnyObject {
    Retained::as_ptr(&state.bar_view) as *const AnyObject
}

// references ItemViews.container so the field is not reported unread; nothing calls it
#[allow(dead_code)]
fn _touch_item(item: &ItemViews) -> *const AnyObject {
    Retained::as_ptr(&item.container) as *const AnyObject
}
