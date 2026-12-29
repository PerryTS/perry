//! The runs of an `AttributedText`: a label whose text has a style per run.

use super::font::{font_class, styled};
use super::{NativeView, get_widget, graphics};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel};
use objc2_foundation::{NSObjectProtocol, NSString};
use perry_ui::style::TextRun;

const SINGLE_UNDERLINE: isize = 1;

/// Add a run after the text that the label shows. A `font_size` of 0 is the system's, and a
/// color without alpha is the label's.
pub fn append(handle: i64, text_ptr: *const u8, run: TextRun) {
    let TextRun {
        bold,
        italic,
        underline,
        font_size,
        color,
    } = run;
    let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr) };
    let Some(label) = get_widget(handle).filter(|label| !text.is_empty() && is_label(label)) else {
        return;
    };
    unsafe {
        let attributes: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), new];
        let set = |key: &str, value: &AnyObject| {
            let _: () =
                msg_send![&*attributes, setObject: value, forKey: &*NSString::from_str(key)];
        };
        set("NSFont", &font(font_size, bold, italic));
        if underline {
            let style: Retained<AnyObject> =
                msg_send![class!(NSNumber), numberWithInteger: SINGLE_UNDERLINE];
            set("NSUnderline", &style);
        }
        if color[3] > 0.0 {
            set("NSColor", &graphics::color(color));
        }
        let run: Retained<AnyObject> = msg_send![
            msg_send![class!(NSAttributedString), alloc],
            initWithString: &*NSString::from_str(&text),
            attributes: &*attributes
        ];
        let runs: Retained<AnyObject> = msg_send![class!(NSMutableAttributedString), new];
        if let Some(shown) = shown(&label) {
            let _: () = msg_send![&*runs, appendAttributedString: &*shown];
        }
        let _: () = msg_send![&*runs, appendAttributedString: &*run];
        show(&label, &runs);
    }
}

pub fn clear(handle: i64) {
    if let Some(label) = get_widget(handle).filter(|label| is_label(label)) {
        unsafe {
            let empty: Retained<AnyObject> = msg_send![class!(NSAttributedString), new];
            show(&label, &empty);
        }
    }
}

unsafe fn font(size: f64, bold: bool, italic: bool) -> Retained<AnyObject> {
    let class = font_class();
    let size = if size > 0.0 {
        size
    } else {
        msg_send![class, systemFontSize]
    };
    let base: Retained<AnyObject> = if bold {
        msg_send![class, boldSystemFontOfSize: size]
    } else {
        msg_send![class, systemFontOfSize: size]
    };
    if italic {
        styled(base, size, false, true)
    } else {
        base
    }
}

fn is_label(view: &NativeView) -> bool {
    #[cfg(target_os = "macos")]
    return view.respondsToSelector(sel!(setAttributedStringValue:));
    #[cfg(not(target_os = "macos"))]
    return view.respondsToSelector(sel!(setAttributedText:));
}

unsafe fn shown(label: &NativeView) -> Option<Retained<AnyObject>> {
    #[cfg(target_os = "macos")]
    return msg_send![label, attributedStringValue];
    #[cfg(not(target_os = "macos"))]
    return msg_send![label, attributedText];
}

unsafe fn show(label: &NativeView, text: &AnyObject) {
    #[cfg(target_os = "macos")]
    let _: () = msg_send![label, setAttributedStringValue: text];
    #[cfg(not(target_os = "macos"))]
    let _: () = msg_send![label, setAttributedText: text];
}
