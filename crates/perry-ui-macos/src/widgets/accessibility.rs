//! VoiceOver properties beyond the label: role, value, hint, hidden, identifier, announcements.

use super::*;
use objc2_foundation::NSString;

/// The view VoiceOver reaches for `handle`. A Toggle and a TextArea are containers, which
/// VoiceOver skips, so the properties go on the control inside.
pub(super) fn target(handle: i64) -> Option<Retained<NSView>> {
    let view = toggle::switch(handle).or_else(|| get_widget(handle))?;
    Some(textarea::text_view(&view).unwrap_or(view))
}

/// Roles a program may name; anything else is ignored.
fn role_constant(role: &str) -> Option<&'static NSString> {
    use objc2_app_kit::*;
    unsafe {
        Some(match role {
            "button" => NSAccessibilityButtonRole,
            "link" => NSAccessibilityLinkRole,
            "image" => NSAccessibilityImageRole,
            "text" => NSAccessibilityStaticTextRole,
            "textfield" => NSAccessibilityTextFieldRole,
            "checkbox" => NSAccessibilityCheckBoxRole,
            "radio" => NSAccessibilityRadioButtonRole,
            "slider" => NSAccessibilitySliderRole,
            "list" => NSAccessibilityListRole,
            "group" => NSAccessibilityGroupRole,
            _ => return None,
        })
    }
}

pub fn set_role(handle: i64, role: &str) {
    let (Some(view), Some(role)) = (target(handle), role_constant(role)) else {
        return;
    };
    unsafe {
        let _: () = objc2::msg_send![&*view, setAccessibilityRole: role];
    }
}

pub fn set_value(handle: i64, text: &str) {
    let Some(view) = target(handle) else { return };
    let text = NSString::from_str(text);
    unsafe {
        let _: () = objc2::msg_send![&*view, setAccessibilityValue: &*text];
    }
}

pub fn set_hint(handle: i64, text: &str) {
    let Some(view) = target(handle) else { return };
    let text = NSString::from_str(text);
    unsafe {
        let _: () = objc2::msg_send![&*view, setAccessibilityHelp: &*text];
    }
}

/// Hides the control from VoiceOver only; the widget stays on screen.
pub fn set_hidden(handle: i64, hidden: bool) {
    let Some(view) = target(handle) else { return };
    unsafe {
        let _: () = objc2::msg_send![&*view, setAccessibilityHidden: hidden];
    }
}

pub fn set_identifier(handle: i64, id: &str) {
    let Some(view) = target(handle) else { return };
    let id = NSString::from_str(id);
    unsafe {
        let _: () = objc2::msg_send![&*view, setAccessibilityIdentifier: &*id];
    }
}

/// Speaks `text` through VoiceOver without moving focus.
pub fn announce(text: &str) {
    use objc2_app_kit::*;
    use objc2_foundation::{NSDictionary, NSNumber};
    let Some(mtm) = objc2_foundation::MainThreadMarker::new() else {
        return;
    };
    let text = NSString::from_str(text);
    let priority = NSNumber::new_isize(NSAccessibilityPriorityLevel::Medium.0);
    unsafe {
        let info = NSDictionary::from_slices::<NSString>(
            &[NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey],
            &[&*text as &objc2::runtime::AnyObject, &*priority],
        );
        NSAccessibilityPostNotificationWithUserInfo(
            &NSApplication::sharedApplication(mtm),
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&info),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;

    macro_rules! read {
        ($view:expr, $getter:ident) => {{
            let value: Option<Retained<NSString>> = unsafe { objc2::msg_send![&*$view, $getter] };
            value.map(|v| v.to_string())
        }};
    }

    fn go_button() -> i64 {
        button::create(perry_ffi::alloc_string("Go").as_raw() as *const u8, 0.0)
    }

    #[test]
    fn each_property_lands_on_the_view() {
        let mtm = MainThreadMarker::new().expect("tests run on the main thread");
        let _app = NSApplication::sharedApplication(mtm);
        autoreleasepool(|_| {
            let handle = go_button();
            let view = get_widget(handle).expect("registered");
            set_role(handle, "link");
            set_value(handle, "3 of 5");
            set_hint(handle, "Opens the page");
            set_identifier(handle, "go-button");
            assert_eq!(read!(view, accessibilityRole).as_deref(), Some("AXLink"));
            assert_eq!(read!(view, accessibilityValue).as_deref(), Some("3 of 5"));
            assert_eq!(
                read!(view, accessibilityHelp).as_deref(),
                Some("Opens the page")
            );
            assert_eq!(
                read!(view, accessibilityIdentifier).as_deref(),
                Some("go-button")
            );
            set_hidden(handle, true);
            let hidden: bool = unsafe { objc2::msg_send![&*view, isAccessibilityHidden] };
            assert!(hidden);
            set_hidden(handle, false);
            let hidden: bool = unsafe { objc2::msg_send![&*view, isAccessibilityHidden] };
            assert!(!hidden);
        });
    }

    #[test]
    fn an_unknown_role_keeps_the_previous_one_and_a_dead_handle_is_ignored() {
        let mtm = MainThreadMarker::new().expect("tests run on the main thread");
        let _app = NSApplication::sharedApplication(mtm);
        autoreleasepool(|_| {
            let handle = go_button();
            let view = get_widget(handle).expect("registered");
            set_role(handle, "link");
            set_role(handle, "no-such-role");
            assert_eq!(read!(view, accessibilityRole).as_deref(), Some("AXLink"));
            set_value(i64::MAX, "x");
            set_role(i64::MAX, "button");
            set_hidden(i64::MAX, true);
        });
    }
}
