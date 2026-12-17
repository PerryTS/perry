//! `BottomNavigation` on macOS, which has no such control: a stack view of borderless buttons,
//! each one an SF Symbol over its label. UIKit has `UITabBar`.

use crate::srgb;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::NSColor;
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::bottom_nav::{Bars, Tab};
use perry_ui::color::Color;
use perry_ui_apple::callbacks::action::on_action;
use perry_ui_apple::widgets::text::ALIGN_CENTER;

#[derive(Clone)]
struct Item {
    button: Retained<AnyObject>,
    icon: Retained<AnyObject>,
    label: Retained<AnyObject>,
    badge: Retained<AnyObject>,
}

thread_local! {
    static BARS: Bars<Item> = const { Bars::new() };
}

perry_ui::bottom_nav!(BARS);

const ITEM_WIDTH: f64 = 72.0;
const BAR_HEIGHT: f64 = 56.0;
const ICON_SIZE: f64 = 22.0;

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

        let handle = super::register_widget(Retained::cast_unchecked(stack));
        BARS.with(|bars| bars.insert(handle, on_select));
        handle
    }
}

pub fn add_item(handle: i64, icon: *const u8, label: *const u8) {
    let (icon, label) = unsafe { (str_from_header(icon), str_from_header(label)) };
    let Some(bar) = super::get_widget(handle) else {
        return;
    };
    BARS.with(|bars| {
        bars.add(handle, |index| {
            let item = unsafe { Item::new(&icon, &label) };
            unsafe {
                on_action(&item.button, move |_| {
                    BARS.with(|bars| bars.tapped(handle, index));
                });
                let _: () = msg_send![&*bar, addArrangedSubview: &*item.button];
            }
            Some(item)
        })
    });
}

impl Item {
    unsafe fn new(icon: &str, label: &str) -> Self {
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

        // Icon: NSImageView with SF Symbol if available.
        let iv_cls = AnyClass::get(c"NSImageView").unwrap();
        let icon_view: Retained<AnyObject> = msg_send![iv_cls, new];
        let _: () = msg_send![&*icon_view, setTranslatesAutoresizingMaskIntoConstraints: false];
        if !icon.is_empty() {
            let img_cls = AnyClass::get(c"NSImage").unwrap();
            let ns_icon = NSString::from_str(icon);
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
        let ns_label = NSString::from_str(label);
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

        let badge: Retained<AnyObject> =
            msg_send![tf_cls, labelWithString: &*NSString::from_str("")];
        let _: () = msg_send![&*badge, setTranslatesAutoresizingMaskIntoConstraints: false];
        let _: () = msg_send![&*badge, setAlignment: ALIGN_CENTER];
        let _: () = msg_send![&*badge, setBordered: false];
        let _: () = msg_send![&*badge, setDrawsBackground: true];

        let red = srgb::ns_color(0.85, 0.20, 0.20, 1.0);
        let white = NSColor::whiteColor();
        let _: () = msg_send![&*badge, setBackgroundColor: &*red];
        let _: () = msg_send![&*badge, setTextColor: &*white];
        let font: Retained<AnyObject> = msg_send![font_cls, boldSystemFontOfSize: 9.0f64];
        let _: () = msg_send![&*badge, setFont: &*font];

        // NSTextField doesn't draw rounded corners by default; opt-in
        // via the wantsLayer / cornerRadius pair.
        let _: () = msg_send![&*badge, setWantsLayer: true];
        let layer: Retained<AnyObject> = msg_send![&*badge, layer];
        let _: () = msg_send![&*layer, setCornerRadius: 8.0f64];

        let _: () = msg_send![&*button, addSubview: &*badge];

        // Pin badge to top-right of the icon.
        let badge_top: Retained<AnyObject> = msg_send![&*badge, topAnchor];
        let badge_left: Retained<AnyObject> = msg_send![&*badge, leadingAnchor];
        let badge_h: Retained<AnyObject> = msg_send![&*badge, heightAnchor];
        let badge_w: Retained<AnyObject> = msg_send![&*badge, widthAnchor];
        let icon_trail: Retained<AnyObject> = msg_send![&*icon_view, trailingAnchor];
        let cs: [Retained<AnyObject>; 4] = [
            msg_send![&*badge_top, constraintEqualToAnchor: &*icon_top, constant: -4.0f64],
            msg_send![&*badge_left, constraintEqualToAnchor: &*icon_trail, constant: -4.0f64],
            msg_send![&*badge_h, constraintEqualToConstant: 16.0f64],
            msg_send![&*badge_w, constraintGreaterThanOrEqualToConstant: 16.0f64],
        ];
        for c in &cs {
            let _: () = msg_send![&**c, setActive: true];
        }
        let _: () = msg_send![&*badge, setHidden: true];

        Self {
            button,
            icon: icon_view,
            label: label_view,
            badge,
        }
    }
}

impl Tab for Item {
    fn style(&self, selected: bool, tint: Option<Color>) {
        let color = match tint {
            Some([r, g, b, a]) => srgb::ns_color(r, g, b, a),
            None if selected => NSColor::systemBlueColor(),
            None => NSColor::secondaryLabelColor(),
        };
        unsafe {
            let _: () = msg_send![&*self.icon, setContentTintColor: &*color];
            let _: () = msg_send![&*self.label, setTextColor: &*color];
        }
    }

    fn set_badge(&self, text: &str) {
        unsafe {
            let _: () = msg_send![&*self.badge, setStringValue: &*NSString::from_str(text)];
            let _: () = msg_send![&*self.badge, setHidden: text.is_empty()];
        }
    }
}
