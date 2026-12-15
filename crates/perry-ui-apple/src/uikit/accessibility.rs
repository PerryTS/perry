//! VoiceOver properties: role, value, hint, hidden, identifier, announcements.

use super::*;
use objc2::msg_send;
use objc2::rc::Weak;
use objc2_foundation::NSString;

// UIAccessibilityTraits bits (UIAccessibilityConstants.h).
const BUTTON: u64 = 1 << 0;
const LINK: u64 = 1 << 1;
const IMAGE: u64 = 1 << 2;
const SELECTED: u64 = 1 << 3;
const STATIC_TEXT: u64 = 1 << 6;
const NOT_ENABLED: u64 = 1 << 8;
const TOGGLE_BUTTON: u64 = 1 << 53;

// UIAccessibilityContainerType.
const LIST: isize = 2;
const SEMANTIC_GROUP: isize = 4;

enum Role {
    Traits(u64),
    Container(isize),
}

/// What UIKit reports for a role. It has no radio trait, and no trait at all for a text
/// field or a slider: the native controls carry theirs, and `Adjustable` on another view
/// would offer a swipe that does nothing.
fn role_of(role: &str) -> Option<Role> {
    Some(match role {
        "button" | "radio" => Role::Traits(BUTTON),
        "link" => Role::Traits(LINK),
        "image" => Role::Traits(IMAGE),
        "text" => Role::Traits(STATIC_TEXT),
        "checkbox" => Role::Traits(BUTTON | TOGGLE_BUTTON),
        "list" => Role::Container(LIST),
        "group" => Role::Container(SEMANTIC_GROUP),
        _ => return None,
    })
}

/// The view VoiceOver reaches for `handle`: a Toggle is a container, so its switch.
pub(super) fn target(handle: i64) -> Option<Retained<UIView>> {
    toggle::switch(handle).or_else(|| get_widget(handle))
}

pub fn set_role(handle: i64, role: &str) {
    let (Some(view), Some(role)) = (target(handle), role_of(role)) else {
        return;
    };
    match role {
        Role::Container(kind) => unsafe {
            let _: () = msg_send![&*view, setAccessibilityContainerType: kind];
        },
        // A fixed trait value would stop a control from reporting that it is disabled
        // or selected, so the state is read each time.
        Role::Traits(traits) => {
            let weak = Weak::from_retained(&view);
            let is_control = view.isKindOfClass(AnyClass::get(c"UIControl").unwrap());
            let block = block2::RcBlock::new(move || -> u64 {
                let Some(view) = weak.load().filter(|_| is_control) else {
                    return traits;
                };
                let (enabled, selected): (bool, bool) =
                    unsafe { (msg_send![&*view, isEnabled], msg_send![&*view, isSelected]) };
                traits | if enabled { 0 } else { NOT_ENABLED } | if selected { SELECTED } else { 0 }
            });
            unsafe {
                let _: () = msg_send![&*view, setAccessibilityTraitsBlock: &*block];
            }
        }
    }
}

pub fn set_value(handle: i64, text: &str) {
    let Some(view) = target(handle) else { return };
    let text = NSString::from_str(text);
    unsafe {
        let _: () = msg_send![&*view, setAccessibilityValue: &*text];
    }
}

pub fn set_hint(handle: i64, text: &str) {
    let Some(view) = target(handle) else { return };
    let text = NSString::from_str(text);
    unsafe {
        let _: () = msg_send![&*view, setAccessibilityHint: &*text];
    }
}

/// Hides the widget and what it contains from VoiceOver only; it stays on screen.
pub fn set_hidden(handle: i64, hidden: bool) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*view, setAccessibilityElementsHidden: hidden];
    }
}

pub fn set_identifier(handle: i64, id: &str) {
    let Some(view) = target(handle) else { return };
    let id = NSString::from_str(id);
    unsafe {
        let _: () = msg_send![&*view, setAccessibilityIdentifier: &*id];
    }
}

/// Speaks `text` through VoiceOver without moving focus.
pub fn announce(text: &str) {
    #[link(name = "UIKit", kind = "framework")]
    unsafe extern "C" {
        static UIAccessibilityAnnouncementNotification: u32;
        fn UIAccessibilityPostNotification(notification: u32, argument: *const AnyObject);
    }
    let text = NSString::from_str(text);
    unsafe {
        UIAccessibilityPostNotification(
            UIAccessibilityAnnouncementNotification,
            Retained::as_ptr(&text).cast(),
        );
    }
}
