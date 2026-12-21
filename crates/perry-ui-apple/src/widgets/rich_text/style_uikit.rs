//! `UITextView` toggles the styles of its selection itself.

use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, sel};

fn toggle(handle: i64, action: Sel) {
    if let Some(view) = super::text_view(handle) {
        let _: () =
            unsafe { msg_send![&*view, performSelector: action, withObject: None::<&AnyObject>] };
    }
}

pub fn toggle_bold(handle: i64) {
    toggle(handle, sel!(toggleBoldface:));
}

pub fn toggle_italic(handle: i64) {
    toggle(handle, sel!(toggleItalics:));
}

pub fn toggle_underline(handle: i64) {
    toggle(handle, sel!(toggleUnderline:));
}
