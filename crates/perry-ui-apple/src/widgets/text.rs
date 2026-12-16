//! The styles of a `Text` that `NSTextField` and `UILabel` share.
//!
//! The font setters also take a button, whose label has the font.

use super::font::font_class;
use super::{get_widget, NativeView};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel};
#[cfg(target_os = "macos")]
use objc2_app_kit::NSTextField as NativeLabel;
use objc2_foundation::{NSObjectProtocol, NSRange, NSString};
#[cfg(not(target_os = "macos"))]
use objc2_ui_kit::UILabel as NativeLabel;

#[cfg(target_os = "macos")]
type LineBreakMode = usize;
#[cfg(not(target_os = "macos"))]
type LineBreakMode = isize;

const WORD_WRAP: LineBreakMode = 0;
const TRUNCATE_HEAD: LineBreakMode = 3;
const TRUNCATE_TAIL: LineBreakMode = 4;
const TRUNCATE_MIDDLE: LineBreakMode = 5;

/// `NSTextAlignment`. Only AppKit on Intel has the two the other way round.
pub const ALIGN_CENTER: isize = if INTEL_MAC { 2 } else { 1 };
const ALIGN_RIGHT: isize = if INTEL_MAC { 1 } else { 2 };
const INTEL_MAC: bool = cfg!(all(target_os = "macos", target_arch = "x86_64"));

const REGULAR: f64 = 0.0;
const SINGLE_LINE: isize = 1;

pub fn set_font_size(handle: i64, size: f64) {
    set_font(handle, |_| unsafe {
        msg_send![font_class(), systemFontOfSize: size]
    });
}

/// `weight` follows Apple's scale: 0 is regular and 0.4 bold.
pub fn set_font_weight(handle: i64, size: f64, weight: f64) {
    set_font(handle, |_| unsafe {
        msg_send![font_class(), systemFontOfSize: size, weight: weight]
    });
}

/// Keeps the size. A name that the system does not have gives its own font.
pub fn set_font_family(handle: i64, family: &str) {
    set_font(handle, |size| unsafe {
        let fonts = font_class();
        if matches!(family, "monospaced" | "monospace") {
            return msg_send![fonts, monospacedSystemFontOfSize: size, weight: REGULAR];
        }
        let named: Option<Retained<AnyObject>> =
            msg_send![fonts, fontWithName: &*NSString::from_str(family), size: size];
        named.unwrap_or_else(|| msg_send![fonts, systemFontOfSize: size])
    });
}

/// `font` receives the size that the widget has now.
fn set_font(handle: i64, font: impl FnOnce(f64) -> Retained<AnyObject>) {
    let Some(view) = get_widget(handle)
        .map(super::text_input::editor)
        .and_then(with_font)
    else {
        return;
    };
    unsafe {
        let current: Option<Retained<AnyObject>> = msg_send![&*view, font];
        let size = current.map_or(13.0, |font| msg_send![&*font, pointSize]);
        let _: () = msg_send![&*view, setFont: &*font(size)];
    }
}

fn with_font(view: Retained<NativeView>) -> Option<Retained<NativeView>> {
    #[cfg(not(target_os = "macos"))]
    if view.isKindOfClass(class!(UIButton)) {
        return unsafe { msg_send![&*view, titleLabel] };
    }
    view.respondsToSelector(sel!(setFont:)).then_some(view)
}

/// Show every line. A `max_width` of 0 leaves the width to the layout.
pub fn set_wraps(handle: i64, max_width: f64) {
    let Some(label) = label(handle) else {
        return;
    };
    unsafe {
        set_line_limit(&label, 0);
        set_line_break(&label, WORD_WRAP);
        if max_width > 0.0 {
            let _: () = msg_send![&*label, setPreferredMaxLayoutWidth: max_width];
        }
    }
}

/// 0 shows every line. A limit cuts the end of the text unless a truncation mode says otherwise.
pub fn set_number_of_lines(handle: i64, lines: i64) {
    let Some(label) = label(handle) else {
        return;
    };
    unsafe {
        let current = line_break(&label);
        set_line_limit(&label, lines as isize);
        let mode = match current {
            // An AppKit label that truncates has one line, whatever the limit is.
            _ if lines <= 0 && cfg!(target_os = "macos") => WORD_WRAP,
            TRUNCATE_HEAD | TRUNCATE_MIDDLE => current,
            _ if lines <= 0 => current,
            _ => TRUNCATE_TAIL,
        };
        set_line_break(&label, mode);
    }
}

/// 0 wraps by words; 1 cuts the start, 2 the middle and 3 the end.
pub fn set_truncation_mode(handle: i64, mode: i64) {
    let mode = match mode {
        1 => TRUNCATE_HEAD,
        2 => TRUNCATE_MIDDLE,
        3 => TRUNCATE_TAIL,
        _ => WORD_WRAP,
    };
    if let Some(label) = label(handle) {
        unsafe { set_line_break(&label, mode) }
    }
}

unsafe fn set_line_limit(label: &NativeLabel, lines: isize) {
    #[cfg(target_os = "macos")]
    let _: () = msg_send![label, setMaximumNumberOfLines: lines];
    #[cfg(not(target_os = "macos"))]
    let _: () = msg_send![label, setNumberOfLines: lines];
}

unsafe fn line_break(label: &NativeLabel) -> LineBreakMode {
    msg_send![label, lineBreakMode]
}

/// A truncation mode leaves an AppKit label with one line, so a limit of several wraps by words
/// and cuts the last one. AppKit has no such cut for the start and the middle.
unsafe fn set_line_break(label: &NativeLabel, mode: LineBreakMode) {
    #[cfg(target_os = "macos")]
    let mode = {
        let limit: isize = msg_send![label, maximumNumberOfLines];
        let cuts_last = mode == TRUNCATE_TAIL && limit > 1;
        let cell: Option<Retained<AnyObject>> = msg_send![label, cell];
        if let Some(cell) = cell {
            let _: () = msg_send![&*cell, setTruncatesLastVisibleLine: cuts_last];
        }
        if cuts_last {
            WORD_WRAP
        } else {
            mode
        }
    };
    let _: () = msg_send![label, setLineBreakMode: mode];
}

/// 0 is left, 1 right, 2 center, 3 justified and 4 natural.
pub fn set_text_alignment(handle: i64, alignment: i64) {
    let Some(label) = label(handle) else {
        return;
    };
    let alignment = match alignment {
        1 => ALIGN_RIGHT,
        2 => ALIGN_CENTER,
        3 | 4 => alignment as isize,
        _ => 0,
    };
    unsafe {
        #[cfg(target_os = "macos")]
        let _: () = msg_send![&*label, setAlignment: alignment];
        #[cfg(not(target_os = "macos"))]
        let _: () = msg_send![&*label, setTextAlignment: alignment];
    }
}

/// 0 is none, 1 underline and 2 strikethrough. The text keeps its other attributes.
#[cfg(not(target_os = "macos"))]
pub fn set_decoration(handle: i64, decoration: i64) {
    let Some(label) = label(handle) else {
        return;
    };
    unsafe {
        let shown: Option<Retained<AnyObject>> = msg_send![&*label, attributedText];
        if let Some(shown) = shown {
            let text: Retained<AnyObject> = msg_send![&*shown, mutableCopy];
            decorate(&text, decoration);
            let _: () = msg_send![&*label, setAttributedText: &*text];
        }
    }
}

/// # Safety
///
/// `text` is an `NSMutableAttributedString`.
pub unsafe fn decorate(text: &AnyObject, decoration: i64) {
    let all = NSRange::new(0, msg_send![text, length]);
    let single: Retained<AnyObject> = msg_send![class!(NSNumber), numberWithInteger: SINGLE_LINE];
    for (kind, key) in [(1, "NSUnderline"), (2, "NSStrikethrough")] {
        let key = NSString::from_str(key);
        if decoration == kind {
            let _: () = msg_send![text, addAttribute: &*key, value: &*single, range: all];
        } else {
            let _: () = msg_send![text, removeAttribute: &*key, range: all];
        }
    }
}

fn label(handle: i64) -> Option<Retained<NativeLabel>> {
    get_widget(handle)?.downcast().ok()
}
