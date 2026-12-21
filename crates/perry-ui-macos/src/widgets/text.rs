use crate::srgb;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::{define_class, msg_send, ClassType};
use objc2_app_kit::{NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSString};
use std::cell::RefCell;
use std::collections::HashMap;

use super::register_widget;
use perry_ui_apple::widgets::text;

/// Extract a &str from a *const StringHeader pointer.
/// StringHeader is { length: u32, capacity: u32 } followed by UTF-8 data.
use perry_ffi::copy_string_from_raw as str_from_header;

#[derive(Clone, Copy, Default)]
struct TextStyle {
    kern: Option<f64>,
    line_height: Option<f64>,
    decoration: i64,
}

thread_local! {
    // Gives the styling back after textSetString replaces the label's value.
    static TEXT_STYLES: RefCell<HashMap<i64, TextStyle>> = RefCell::new(HashMap::new());
}

/// Give the current label value its font, color, spacing and decoration again. Copying the
/// attributed value keeps every other attribute.
pub(crate) fn refresh_style(handle: i64) {
    use objc2::runtime::{AnyClass, AnyObject};
    let Some(style) = TEXT_STYLES.with(|styles| styles.borrow().get(&handle).copied()) else {
        return;
    };
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        let Some(tf_cls) = AnyClass::get(c"NSTextField") else {
            return;
        };
        let is_tf: bool = objc2::msg_send![&*view, isKindOfClass: tf_cls];
        if !is_tf {
            return;
        }
        let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
        let source: Retained<AnyObject> = objc2::msg_send![tf, attributedStringValue];
        let length: usize = objc2::msg_send![&*source, length];
        if length == 0 {
            return;
        }
        let range = objc2_foundation::NSRange {
            location: 0,
            length,
        };
        let attrs: Retained<AnyObject> = objc2::msg_send![&*source, mutableCopy];

        // Once a label has an attributed value, control-level font and color
        // setters alone no longer update its rendered text.
        if let Some(font) = tf.font() {
            let key = NSString::from_str("NSFont");
            let _: () = objc2::msg_send![&*attrs, addAttribute: &*key, value: &*font, range: range];
        }
        if let Some(color) = tf.textColor() {
            let key = NSString::from_str("NSColor");
            let _: () =
                objc2::msg_send![&*attrs, addAttribute: &*key, value: &*color, range: range];
        }

        let kern_key = NSString::from_str("NSKern");
        if let Some(points) = style.kern {
            let number: Retained<AnyObject> =
                objc2::msg_send![AnyClass::get(c"NSNumber").unwrap(), numberWithDouble: points];
            let _: () =
                objc2::msg_send![&*attrs, addAttribute: &*kern_key, value: &*number, range: range];
        } else {
            let _: () = objc2::msg_send![&*attrs, removeAttribute: &*kern_key, range: range];
        }

        // Attributed text ignores the alignment and the line break of its label.
        let paragraph_key = NSString::from_str("NSParagraphStyle");
        let previous: Option<Retained<AnyObject>> = objc2::msg_send![
            &*source,
            attribute: &*paragraph_key,
            atIndex: 0usize,
            effectiveRange: std::ptr::null_mut::<objc2_foundation::NSRange>()
        ];
        let paragraph: Retained<AnyObject> = match previous {
            Some(previous) => objc2::msg_send![&*previous, mutableCopy],
            None => objc2::msg_send![AnyClass::get(c"NSMutableParagraphStyle").unwrap(), new],
        };
        let alignment: isize = objc2::msg_send![tf, alignment];
        let line_break: usize = objc2::msg_send![tf, lineBreakMode];
        // 0 is the natural height of the font.
        let multiple = style.line_height.unwrap_or(0.0);
        let _: () = objc2::msg_send![&*paragraph, setAlignment: alignment];
        let _: () = objc2::msg_send![&*paragraph, setLineBreakMode: line_break];
        let _: () = objc2::msg_send![&*paragraph, setLineHeightMultiple: multiple];
        let _: () = objc2::msg_send![&*attrs, addAttribute: &*paragraph_key, value: &*paragraph, range: range];
        text::decorate(&attrs, style.decoration);
        let _: () = objc2::msg_send![tf, setAttributedStringValue: &*attrs];
    }
}

pub fn set_letter_spacing(handle: i64, points: f64) {
    if !points.is_finite() || super::get_widget(handle).is_none() {
        return;
    }
    TEXT_STYLES.with(|styles| {
        let mut styles = styles.borrow_mut();
        let style = styles.entry(handle).or_default();
        style.kern = (points != 0.0).then_some(points);
    });
    refresh_style(handle);
}

pub fn set_line_height(handle: i64, multiple: f64) {
    if !multiple.is_finite() || multiple <= 0.0 || super::get_widget(handle).is_none() {
        return;
    }
    TEXT_STYLES.with(|styles| {
        let mut styles = styles.borrow_mut();
        let style = styles.entry(handle).or_default();
        style.line_height = (multiple != 1.0).then_some(multiple);
    });
    refresh_style(handle);
}

define_class!(
    /// A label that shows the line breaks in its value.
    #[unsafe(super(NSTextField))]
    #[name = "PerryLabel"]
    pub struct PerryLabel;

    impl PerryLabel {
        // The frame is the box that Perry sizes and decorates. With AppKit's
        // insets, a label pinned to a width would overhang it by 2pt a side.
        #[unsafe(method(alignmentRectInsets))]
        fn alignment_rect_insets(&self) -> objc2_foundation::NSEdgeInsets {
            objc2_foundation::NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }
        }

        #[unsafe(method(cellClass))]
        fn cell_class() -> &'static AnyClass {
            super::padding::PerryInsetTextFieldCell::class()
        }
    }
);

/// A label, as `labelWithString:` builds it, with an inset cell so
/// `set_edge_insets` can pad it.
pub(crate) fn label(string: &NSString, _mtm: MainThreadMarker) -> Retained<NSTextField> {
    let label: Retained<PerryLabel> =
        unsafe { msg_send![PerryLabel::class(), labelWithString: string] };
    let margins: objc2_foundation::NSEdgeInsets =
        unsafe { msg_send![super(&*label, NSTextField::class()), alignmentRectInsets] };
    let cell: Retained<super::padding::PerryInsetTextFieldCell> =
        unsafe { msg_send![&*label, cell] };
    cell.cover_label_margins(margins);
    label.into_super()
}

/// Create an NSTextField configured as a non-editable label.
pub fn create(text_ptr: *const u8) -> i64 {
    let text = unsafe { str_from_header(text_ptr) };

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let ns_string = NSString::from_str(&text);

    let label = label(&ns_string, mtm);
    unsafe {
        let _: () = objc2::msg_send![&*label, setAccessibilityLabel: &*ns_string];
        // Disable autoresizing mask so Auto Layout can size this view in NSStackView.
        // Without this, NSTextField collapses to zero size when added via addArrangedSubview.
        let _: () = objc2::msg_send![&*label, setTranslatesAutoresizingMaskIntoConstraints: false];
    }
    let view: Retained<NSView> = unsafe { Retained::cast_unchecked(label) };
    register_widget(view)
}

/// Update the text of an existing Text widget (NSTextField).
pub fn set_text_str(handle: i64, text: &str) {
    if let Some(view) = super::get_widget(handle) {
        let ns_string = NSString::from_str(text);
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            // Equal text would still invalidate layout and re-run refresh_style.
            if tf.stringValue().isEqualToString(&ns_string) {
                return;
            }
            tf.setStringValue(&ns_string);
        }
        refresh_style(handle);
    }
}

/// Update the text of an existing Text widget from a StringHeader pointer.
pub fn set_string(handle: i64, text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    set_text_str(handle, &text);
}

/// Set the text color of a Text widget.
///
/// Phase C step 6/7's inline-style codegen dispatches every `color: ...`
/// prop through this entry point, regardless of the actual widget class
/// (`crates/perry-codegen/src/lower_call.rs` ~3231). The codegen comment
/// states "no-op on widgets that ignore it" — so this function probes
/// the widget's runtime class and routes appropriately:
///
/// - NSTextField → setTextColor: (the original path)
/// - NSButton    → forward to button::set_text_color (NSButton has no
///                 `setTextColor:` selector; calling it raises an
///                 unrecognized-selector ObjC exception, which crosses
///                 the FFI boundary as a non-unwinding panic and aborts
///                 the process — exactly the regression seen on
///                 `docs/examples/ui/styling/{hex_gradient,dynamic_color}.ts`
///                 before this fix)
/// - other       → silent no-op (matches the codegen's documented intent)
pub fn set_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    set_ns_color(handle, &srgb::ns_color(r, g, b, a));
}

pub(super) fn set_ns_color(handle: i64, color: &objc2_app_kit::NSColor) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        if let Some(btn_cls) = objc2::runtime::AnyClass::get(c"NSButton") {
            let is_btn: bool = objc2::msg_send![&*view, isKindOfClass: btn_cls];
            if is_btn {
                drop(view);
                super::button::set_ns_text_color(handle, color);
                return;
            }
        }
        if let Some(tf_cls) = objc2::runtime::AnyClass::get(c"NSTextField") {
            let is_tf: bool = objc2::msg_send![&*view, isKindOfClass: tf_cls];
            if !is_tf {
                return;
            }
        }
        let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
        tf.setTextColor(Some(color));
    }
    refresh_style(handle);
}

/// Set whether a Text widget is selectable.
pub fn set_selectable(handle: i64, selectable: bool) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            tf.setSelectable(selectable);
        }
    }
}

pub fn set_font_size(handle: i64, size: f64) {
    text::set_font_size(handle, size);
    refresh_style(handle);
}

pub fn set_font_family(handle: i64, family: &str) {
    text::set_font_family(handle, family);
    refresh_style(handle);
}

pub fn set_font_weight(handle: i64, size: f64, weight: f64) {
    text::set_font_weight(handle, size, weight);
    refresh_style(handle);
}

pub fn set_text_alignment(handle: i64, alignment: i64) {
    text::set_text_alignment(handle, alignment);
    refresh_style(handle);
}

pub fn set_decoration(handle: i64, decoration: i64) {
    if super::get_widget(handle).is_none() {
        return;
    }
    TEXT_STYLES.with(|styles| {
        styles.borrow_mut().entry(handle).or_default().decoration = decoration;
    });
    refresh_style(handle);
}

pub fn set_wraps(handle: i64, max_width: f64) {
    text::set_wraps(handle, max_width);
    refresh_style(handle);
}

pub fn set_number_of_lines(handle: i64, lines: i64) {
    text::set_number_of_lines(handle, lines);
    refresh_style(handle);
}

pub fn set_truncation_mode(handle: i64, mode: i64) {
    text::set_truncation_mode(handle, mode);
    refresh_style(handle);
}

pub(super) fn release(handle: i64) {
    TEXT_STYLES.with(|styles| styles.borrow_mut().remove(&handle));
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_app_kit::NSApplication;

    #[test]
    fn a_label_that_goes_away_leaves_no_style() {
        let mtm = MainThreadMarker::new().expect("tests run on the main thread");
        let _app = NSApplication::sharedApplication(mtm);
        let kept = || TEXT_STYLES.with(|styles| styles.borrow().len());
        let before = kept();
        let label = create(std::ptr::null());
        set_decoration(label, 1);
        assert_eq!(kept(), before + 1);
        super::super::release_widget(label);
        assert_eq!(kept(), before);
    }
}
