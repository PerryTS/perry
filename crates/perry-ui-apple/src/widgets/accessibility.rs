//! The VoiceOver properties with the same setter in AppKit and UIKit. `view` is the control that
//! VoiceOver reaches, which each backend finds for its containers.

use super::NativeView;
use objc2::msg_send;
use objc2_foundation::NSString;

pub fn set_label(view: &NativeView, text: &str) {
    let _: () = unsafe { msg_send![view, setAccessibilityLabel: &*NSString::from_str(text)] };
}

pub fn set_value(view: &NativeView, text: &str) {
    let _: () = unsafe { msg_send![view, setAccessibilityValue: &*NSString::from_str(text)] };
}

pub fn set_hint(view: &NativeView, text: &str) {
    let text = NSString::from_str(text);
    #[cfg(target_os = "macos")]
    let _: () = unsafe { msg_send![view, setAccessibilityHelp: &*text] };
    #[cfg(not(target_os = "macos"))]
    let _: () = unsafe { msg_send![view, setAccessibilityHint: &*text] };
}

pub fn set_identifier(view: &NativeView, id: &str) {
    let _: () = unsafe { msg_send![view, setAccessibilityIdentifier: &*NSString::from_str(id)] };
}
