use crate::srgb;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_app_kit::{NSButton, NSFont, NSFontManager, NSView};
use objc2_foundation::{MainThreadMarker, NSRange, NSString};
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui_apple::callbacks::{action::on_action, HeldCallback};

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create an NSButton with a label and closure callback.
/// `label_ptr` is a StringHeader pointer, `on_press` is a NaN-boxed closure pointer.
pub fn create(label_ptr: *const u8, on_press: f64) -> i64 {
    let label = unsafe { str_from_header(label_ptr) };

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let ns_string = NSString::from_str(&label);

    unsafe {
        let button = NSButton::buttonWithTitle_target_action(&ns_string, None, None, mtm);
        let _: () = msg_send![&*button, setAccessibilityLabel: &*ns_string];

        let pressed = HeldCallback::new(on_press);
        on_action(&button, move |_| pressed.call("button onPress", None));

        let view: Retained<NSView> = Retained::cast_unchecked(button);
        let handle = super::register_widget(view);
        geisterhand::register(handle, Widget::Button, Event::Click, on_press, label_ptr);
        handle
    }
}

/// Set whether a button has a border.
/// When removing the border, re-applies the button's attributed title to preserve text color.
/// Without this, borderless NSButtons render invisible text in dark mode.
pub fn set_bordered(handle: i64, bordered: bool) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let btn: &NSButton = &*(Retained::as_ptr(&view) as *const NSButton);
            // Save attributed title before style change
            let attr_title: *const AnyObject = msg_send![btn, attributedTitle];
            btn.setBordered(bordered);
            if !bordered {
                // Set plain bezel style to avoid visual artifacts
                let _: () = msg_send![btn, setBezelStyle: 0i64]; // NSBezelStyleRounded = 0, avoids shadow
                                                                 // Re-apply attributed title (setBordered resets it)
                if !attr_title.is_null() {
                    let _: () = msg_send![btn, setAttributedTitle: attr_title];
                }
            }
        }
    }
}

/// Set the text color of a button.
/// Uses both NSAttributedString (for bordered buttons) and contentTintColor (for borderless).
pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    set_ns_text_color(handle, &srgb::ns_color(r, g, b, a));
}

pub(super) fn set_ns_text_color(handle: i64, color: &objc2_app_kit::NSColor) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let btn: &NSButton = &*(Retained::as_ptr(&view) as *const NSButton);

            // Set contentTintColor — works for borderless buttons in dark mode
            let _: () = msg_send![btn, setContentTintColor: &*color];

            // Also set attributed string for bordered buttons
            let key = NSString::from_str("NSColor");
            let attrs: Retained<AnyObject> = msg_send![
                AnyClass::get(c"NSDictionary").unwrap(),
                dictionaryWithObject: &*color,
                forKey: &*key
            ];

            let title = btn.title();
            let ns_title: *const AnyObject = Retained::as_ptr(&title) as *const AnyObject;
            let cls = AnyClass::get(c"NSAttributedString").unwrap();
            let alloc: *mut AnyObject = msg_send![cls, alloc];
            let attr_str: *mut AnyObject = msg_send![
                alloc,
                initWithString: ns_title,
                attributes: &*attrs
            ];

            let _: () = msg_send![btn, setAttributedTitle: attr_str];
        }
    }
}

/// Change a button's font family while retaining its current size and traits.
/// Keep the font on the attributed title too: an attributed font overrides the
/// button cell's font, and setting text color can create an attributed title.
pub fn set_font_family(handle: i64, family_ptr: *const u8) {
    if family_ptr.is_null() {
        return;
    }
    let family = unsafe { str_from_header(family_ptr) };
    if family.is_empty() {
        return;
    }
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let is_button: bool = msg_send![&*view, isKindOfClass: AnyClass::get(c"NSButton").unwrap()];
        if !is_button {
            return;
        }
        let button: &NSButton = &*(Retained::as_ptr(&view) as *const NSButton);
        let current = button
            .font()
            .unwrap_or_else(|| NSFont::systemFontOfSize(13.0));
        let font = NSFontManager::sharedFontManager(mtm)
            .convertFont_toFamily(&current, &NSString::from_str(&family));
        button.setFont(Some(&font));

        let title: *mut AnyObject = msg_send![button, attributedTitle];
        if !title.is_null() {
            let length: usize = msg_send![title, length];
            if length > 0 {
                let attributed: Retained<AnyObject> = msg_send![title, mutableCopy];
                let key = NSString::from_str("NSFont");
                let _: () = msg_send![
                    &*attributed,
                    addAttribute: &*key,
                    value: &*font,
                    range: NSRange::new(0, length)
                ];
                let _: () = msg_send![button, setAttributedTitle: &*attributed];
            }
        }
    }
}

/// Set an SF Symbol image on a button. Omitted/invalid point sizes keep the
/// historical large symbol scale; a positive point size controls its height.
pub fn set_image(handle: i64, name_ptr: *const u8, point_size: f64) {
    let name = unsafe { str_from_header(name_ptr) };
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let btn: &NSButton = &*(Retained::as_ptr(&view) as *const NSButton);
            let ns_name = NSString::from_str(&name);
            // NSImage.imageWithSystemSymbolName:accessibilityDescription:
            let img_cls = AnyClass::get(c"NSImage").unwrap();
            let img: *mut AnyObject = msg_send![
                img_cls,
                imageWithSystemSymbolName: &*ns_name,
                accessibilityDescription: std::ptr::null::<AnyObject>()
            ];
            if !img.is_null() {
                let config_cls = AnyClass::get(c"NSImageSymbolConfiguration").unwrap();
                let config: *mut AnyObject = if point_size.is_finite() && point_size > 0.0 {
                    msg_send![
                        config_cls,
                        configurationWithPointSize: point_size as objc2_core_foundation::CGFloat,
                        weight: 0.0 as objc2_core_foundation::CGFloat // NSFontWeightRegular
                    ]
                } else {
                    // NSImageSymbolScaleLarge = 3, preserving two-argument calls.
                    msg_send![config_cls, configurationWithScale: 3_isize]
                };
                if !config.is_null() {
                    let sized_img: *mut AnyObject =
                        msg_send![img, imageWithSymbolConfiguration: config];
                    if !sized_img.is_null() {
                        let _: () = msg_send![btn, setImage: sized_img];
                    } else {
                        let _: () = msg_send![btn, setImage: img];
                    }
                } else {
                    let _: () = msg_send![btn, setImage: img];
                }
                // NSImageLeading = 7 (icon before text, respects layout direction)
                let _: () = msg_send![btn, setImagePosition: 7_isize];
            }
        }
    }
}

/// Set the image position of a button.
/// 0=NSNoImage, 1=NSImageOnly, 2=NSImageLeft, 3=NSImageRight,
/// 4=NSImageBelow, 5=NSImageAbove, 6=NSImageOverlaps, 7=NSImageLeading, 8=NSImageTrailing
pub fn set_image_position(handle: i64, position: i64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let btn: &NSButton = &*(Retained::as_ptr(&view) as *const NSButton);
            let _: () = msg_send![btn, setImagePosition: position as isize];
        }
    }
}

/// Set the content tint color of a button (affects SF Symbol icon color).
pub fn set_content_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let btn: &NSButton = &*(Retained::as_ptr(&view) as *const NSButton);
            let color = srgb::ns_color(r, g, b, a);
            let _: () = msg_send![btn, setContentTintColor: &*color];
        }
    }
}

/// Set the title text of a button.
pub fn set_title(handle: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    if let Some(view) = super::get_widget(handle) {
        let ns_title = NSString::from_str(&title);
        unsafe {
            let btn: &NSButton = &*(Retained::as_ptr(&view) as *const NSButton);
            btn.setTitle(&ns_title);
        }
    }
}
