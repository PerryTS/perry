//! The text of the widgets that the user types in: fields, text areas and comboboxes.

use super::graphics::color;
use super::{get_widget, NativeView};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
#[cfg(target_os = "macos")]
use objc2::ClassType;
use objc2::{msg_send, sel};
use objc2_foundation::{NSObjectProtocol, NSString};
use perry_ui::js;

pub use super::text::set_font_size;

/// The view that has the text, for a widget that wraps it: a text area of AppKit is a scroll view.
pub fn editor(widget: Retained<NativeView>) -> Retained<NativeView> {
    #[cfg(target_os = "macos")]
    if let Some(scroll) = widget.downcast_ref::<objc2_app_kit::NSScrollView>() {
        let text = scroll.documentView();
        return text
            .filter(|view| view.isKindOfClass(objc2_app_kit::NSTextView::class()))
            .unwrap_or(widget);
    }
    widget
}

/// What is written in `editor`.
///
/// # Safety
/// It is a text field or a text view.
pub unsafe fn read(editor: &AnyObject) -> String {
    #[cfg(target_os = "macos")]
    let text: Retained<NSString> = if msg_send![editor, respondsToSelector: sel!(stringValue)] {
        msg_send![editor, stringValue]
    } else {
        msg_send![editor, string]
    };
    #[cfg(not(target_os = "macos"))]
    let text: Retained<NSString> = msg_send![editor, text];
    text.to_string()
}

fn text(handle: i64) -> Option<String> {
    let editor = editor(get_widget(handle)?);
    #[cfg(target_os = "macos")]
    let has_text =
        editor.respondsToSelector(sel!(stringValue)) || editor.respondsToSelector(sel!(string));
    #[cfg(not(target_os = "macos"))]
    let has_text = editor.respondsToSelector(sel!(text));
    has_text.then(|| unsafe { read(&editor) })
}

/// Does not run the callback of the widget.
pub fn set_str(handle: i64, text: &str) {
    let Some(editor) = get_widget(handle).map(editor) else {
        return;
    };
    let text = NSString::from_str(text);
    #[cfg(target_os = "macos")]
    unsafe {
        if editor.respondsToSelector(sel!(setStringValue:)) {
            let _: () = msg_send![&*editor, setStringValue: &*text];
        } else if editor.respondsToSelector(sel!(setString:)) {
            let _: () = msg_send![&*editor, setString: &*text];
        }
    }
    #[cfg(not(target_os = "macos"))]
    if editor.respondsToSelector(sel!(setText:)) {
        let _: () = unsafe { msg_send![&*editor, setText: &*text] };
    }
}

pub fn set_string(handle: i64, text: *const u8) {
    set_str(handle, &unsafe { perry_ffi::copy_string_from_raw(text) });
}

/// Empty for a widget without text.
pub fn get_string(handle: i64) -> *const u8 {
    js::raw_string(&text(handle).unwrap_or_default()) as *const u8
}

/// `undefined` for a widget without text.
pub fn get_value(handle: i64) -> f64 {
    js::optional_string(text(handle).as_deref())
}

pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    let Some(editor) = get_widget(handle).map(editor) else {
        return;
    };
    if editor.respondsToSelector(sel!(setTextColor:)) {
        let _: () = unsafe { msg_send![&*editor, setTextColor: &*color([r, g, b, a])] };
    }
}
