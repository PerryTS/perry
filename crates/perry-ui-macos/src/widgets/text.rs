use crate::srgb;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::{define_class, msg_send, ClassType};
use objc2_app_kit::{NSControl, NSFont, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSString};
use std::cell::RefCell;
use std::collections::HashMap;

use super::register_widget;

/// Extract a &str from a *const StringHeader pointer.
/// StringHeader is { length: u32, capacity: u32 } followed by UTF-8 data.
use perry_ffi::copy_string_from_raw as str_from_header;

#[derive(Clone, Copy, Default)]
struct TextSpacing {
    kern: Option<f64>,
    line_height: Option<f64>,
}

thread_local! {
    // Widget handles remain registered for the app lifetime. Keep the styling
    // here so textSetString can restore it after replacing the label's value.
    static TEXT_SPACING: RefCell<HashMap<i64, TextSpacing>> = RefCell::new(HashMap::new());
}

/// Rebuild the full-range spacing attributes from the current label value.
/// Copying the existing attributed value retains unrelated decorations.
pub(crate) fn refresh_spacing(handle: i64) {
    use objc2::runtime::{AnyClass, AnyObject};
    let Some(style) = TEXT_SPACING.with(|styles| styles.borrow().get(&handle).copied()) else {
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

        let paragraph_key = NSString::from_str("NSParagraphStyle");
        if let Some(multiple) = style.line_height {
            let previous: Option<Retained<AnyObject>> = objc2::msg_send![
                &*source,
                attribute: &*paragraph_key,
                atIndex: 0usize,
                effectiveRange: std::ptr::null_mut::<objc2_foundation::NSRange>()
            ];
            let paragraph: Retained<AnyObject> = if let Some(previous) = previous {
                objc2::msg_send![&*previous, mutableCopy]
            } else {
                let paragraph: Retained<AnyObject> =
                    objc2::msg_send![AnyClass::get(c"NSMutableParagraphStyle").unwrap(), new];
                paragraph
            };
            let alignment: i64 = objc2::msg_send![tf, alignment];
            let _: () = objc2::msg_send![&*paragraph, setAlignment: alignment];
            let _: () = objc2::msg_send![&*paragraph, setLineHeightMultiple: multiple as objc2_core_foundation::CGFloat];
            let _: () = objc2::msg_send![&*attrs, addAttribute: &*paragraph_key, value: &*paragraph, range: range];
        } else {
            let _: () = objc2::msg_send![&*attrs, removeAttribute: &*paragraph_key, range: range];
        }
        let _: () = objc2::msg_send![tf, setAttributedStringValue: &*attrs];
    }
}

pub fn set_letter_spacing(handle: i64, points: f64) {
    if !points.is_finite() || super::get_widget(handle).is_none() {
        return;
    }
    TEXT_SPACING.with(|styles| {
        let mut styles = styles.borrow_mut();
        let style = styles.entry(handle).or_default();
        style.kern = (points != 0.0).then_some(points);
    });
    refresh_spacing(handle);
}

pub fn set_line_height(handle: i64, multiple: f64) {
    if !multiple.is_finite() || multiple <= 0.0 || super::get_widget(handle).is_none() {
        return;
    }
    TEXT_SPACING.with(|styles| {
        let mut styles = styles.borrow_mut();
        let style = styles.entry(handle).or_default();
        style.line_height = (multiple != 1.0).then_some(multiple);
    });
    refresh_spacing(handle);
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
            // Equal text would still invalidate layout and re-run refresh_spacing.
            if tf.stringValue().isEqualToString(&ns_string) {
                return;
            }
            tf.setStringValue(&ns_string);
        }
        refresh_spacing(handle);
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
    refresh_spacing(handle);
}

/// Set the font size of a Text widget.
pub fn set_font_size(handle: i64, size: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            let font: Retained<objc2_app_kit::NSFont> = objc2::msg_send![
                objc2::runtime::AnyClass::get(c"NSFont").unwrap(),
                systemFontOfSize: size as objc2_core_foundation::CGFloat
            ];
            tf.setFont(Some(&font));
        }
        refresh_spacing(handle);
    }
}

/// Change the font and keep its size. A name the system does not have gives its own font.
pub fn set_font_family(handle: i64, family: &str) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    // A button and a label are both controls.
    let Ok(control) = view.downcast::<NSControl>() else {
        return;
    };
    let size = control.font().map_or(13.0, |font| font.pointSize());
    let font = if matches!(family, "monospaced" | "monospace") {
        NSFont::monospacedSystemFontOfSize_weight(size, 0.0)
    } else {
        NSFont::fontWithName_size(&NSString::from_str(family), size)
            .unwrap_or_else(|| NSFont::systemFontOfSize(size))
    };
    control.setFont(Some(&font));
    refresh_spacing(handle);
}

/// Set the font weight of a Text widget (0.0 = regular, 1.0 = bold).
pub fn set_font_weight(handle: i64, size: f64, weight: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            let font: Retained<objc2_app_kit::NSFont> = objc2::msg_send![
                objc2::runtime::AnyClass::get(c"NSFont").unwrap(),
                systemFontOfSize: size as objc2_core_foundation::CGFloat,
                weight: weight as objc2_core_foundation::CGFloat
            ];
            tf.setFont(Some(&font));
        }
        refresh_spacing(handle);
    }
}

/// Enable word wrapping on a Text widget.
/// max_width sets the preferred wrapping width (0 = use intrinsic width).
pub fn set_wraps(handle: i64, max_width: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            // Enable wrapping on the cell
            let cell = tf.cell().unwrap();
            let _: () = objc2::msg_send![&*cell, setWraps: true];
            let _: () = objc2::msg_send![&*cell, setLineBreakMode: 0u64]; // NSLineBreakByWordWrapping = 0
                                                                          // Unlimited lines
            let _: () = objc2::msg_send![tf, setMaximumNumberOfLines: 0i64];
            // Set preferred max layout width for Auto Layout wrapping
            if max_width > 0.0 {
                let _: () = objc2::msg_send![tf, setPreferredMaxLayoutWidth: max_width as objc2_core_foundation::CGFloat];
            }
        }
    }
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

/// Issue #707 — cap the maximum number of visible lines. 0 = unlimited.
/// Maps to `NSTextField.setMaximumNumberOfLines:` + cell wrapping. Pair
/// with `set_truncation_mode` to control where the ellipsis appears.
pub fn set_number_of_lines(handle: i64, lines: i64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            if let Some(tf_cls) = objc2::runtime::AnyClass::get(c"NSTextField") {
                let is_tf: bool = objc2::msg_send![&*view, isKindOfClass: tf_cls];
                if !is_tf {
                    return;
                }
            }
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            // Wrapping must be enabled on the cell for setMaximumNumberOfLines
            // to take effect with truncation.
            if let Some(cell) = tf.cell() {
                let _: () = objc2::msg_send![&*cell, setWraps: true];
                if lines > 0 {
                    let current: u64 = objc2::msg_send![&*cell, lineBreakMode];
                    if current == 0 {
                        // NSLineBreakByTruncatingTail = 4
                        let _: () = objc2::msg_send![&*cell, setLineBreakMode: 4u64];
                    }
                }
            }
            let _: () = objc2::msg_send![tf, setMaximumNumberOfLines: lines];
        }
    }
}

/// Issue #707 — control where the ellipsis appears when text overflows.
/// 0=word-wrap (no truncation), 1=head, 2=middle, 3=tail.
pub fn set_truncation_mode(handle: i64, mode: i64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            if let Some(tf_cls) = objc2::runtime::AnyClass::get(c"NSTextField") {
                let is_tf: bool = objc2::msg_send![&*view, isKindOfClass: tf_cls];
                if !is_tf {
                    return;
                }
            }
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            if let Some(cell) = tf.cell() {
                let lbm: u64 = match mode {
                    1 => 3, // head
                    2 => 5, // middle
                    3 => 4, // tail
                    _ => 0, // word-wrap
                };
                let _: () = objc2::msg_send![&*cell, setLineBreakMode: lbm];
            }
        }
    }
}

/// Set horizontal text alignment on a Text widget (issue #3621).
/// `alignment` is the canonical Perry scheme (== macOS NSTextAlignment):
/// 0=left, 1=right, 2=center, 3=justified, 4=natural. AppKit's
/// `NSTextField` uses these values natively, so we pass them straight to
/// `setAlignment:` (clamping anything unknown to left).
pub fn set_text_alignment(handle: i64, alignment: i64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            if let Some(tf_cls) = objc2::runtime::AnyClass::get(c"NSTextField") {
                let is_tf: bool = objc2::msg_send![&*view, isKindOfClass: tf_cls];
                if !is_tf {
                    return;
                }
            }
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            let native: i64 = match alignment {
                1 => 1, // right
                2 => 2, // center
                3 => 3, // justified
                4 => 4, // natural
                _ => 0, // left (default / unknown)
            };
            let _: () = objc2::msg_send![tf, setAlignment: native];
        }
        refresh_spacing(handle);
    }
}

/// Set text decoration on a Text widget via `NSAttributedString` (issue
/// #185 Phase B). `decoration`: 0=none, 1=underline, 2=strikethrough.
/// Reads the current `stringValue`, wraps it with the requested
/// underline / strikethrough attribute (NSUnderlineStyleSingle = 1),
/// and calls `setAttributedStringValue:`. Calling this with `decoration =
/// 0` resets to the plain string. Pattern mirrors `button::set_text_color`.
pub fn set_decoration(handle: i64, decoration: i64) {
    use objc2::runtime::{AnyClass, AnyObject};
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            let current: Retained<NSString> = objc2::msg_send![tf, stringValue];
            if decoration == 0 {
                tf.setStringValue(&current);
                refresh_spacing(handle);
                return;
            }
            let key = if decoration == 1 {
                NSString::from_str("NSUnderline")
            } else {
                NSString::from_str("NSStrikethrough")
            };
            let num_cls = AnyClass::get(c"NSNumber").unwrap();
            let one: Retained<AnyObject> = objc2::msg_send![num_cls, numberWithInt: 1i32];
            let attrs: Retained<AnyObject> = objc2::msg_send![
                AnyClass::get(c"NSDictionary").unwrap(),
                dictionaryWithObject: &*one,
                forKey: &*key
            ];
            let ns_str: *const AnyObject = Retained::as_ptr(&current) as *const AnyObject;
            let cls = AnyClass::get(c"NSAttributedString").unwrap();
            let alloc: *mut AnyObject = objc2::msg_send![cls, alloc];
            let attr_str: *mut AnyObject = objc2::msg_send![
                alloc,
                initWithString: ns_str,
                attributes: &*attrs
            ];
            let _: () = objc2::msg_send![tf, setAttributedStringValue: attr_str];
            refresh_spacing(handle);
        }
    }
}
