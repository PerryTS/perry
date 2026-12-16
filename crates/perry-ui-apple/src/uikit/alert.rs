//! Alerts.

use crate::callbacks::{call_later, HeldCallback};
use crate::queue::{later_on_main, Carried};
use crate::uikit::window::topmost_view_controller;
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;

/// UIKit shows it in a later turn of the main queue, from whatever thread the program runs on.
pub fn alert(title: &str, message: &str, buttons: &[String], callback: f64) {
    let (title, message, buttons) = (title.to_string(), message.to_string(), buttons.to_vec());
    let callback = unsafe { Carried::new(HeldCallback::new(callback)) };
    later_on_main(move || unsafe { present_alert(&title, &message, &buttons, &callback.open()) });
}

unsafe fn present_alert(title: &str, message: &str, labels: &[String], callback: &HeldCallback) {
    let alert_cls = match AnyClass::get(c"UIAlertController") {
        Some(c) => c,
        None => return,
    };
    let ns_title = NSString::from_str(title);
    let ns_message = NSString::from_str(message);
    // UIAlertControllerStyleAlert = 1
    let alert: *mut AnyObject = msg_send![
        alert_cls,
        alertControllerWithTitle: &*ns_title,
        message: &*ns_message,
        preferredStyle: 1i64
    ];
    if alert.is_null() {
        return;
    }

    let action_cls = match AnyClass::get(c"UIAlertAction") {
        Some(c) => c,
        None => return,
    };

    for (index, label) in labels.iter().enumerate() {
        let ns_label = NSString::from_str(label);
        // UIAlertActionStyle: 0 default, 1 cancel, 2 destructive. Apps pass
        // plain labels, so pick the native style from well-known verbs.
        let style: i64 = if label == "Cancel" || label == "Abbrechen" {
            1
        } else if [
            "Delete",
            "Remove",
            "Discard",
            "Archive",
            "Sign out",
            "Suspend",
            "Löschen",
            "Entfernen",
            "Verwerfen",
        ]
        .iter()
        .any(|p| label.starts_with(p))
        {
            2
        } else {
            0
        };
        let callback = callback.clone();
        let handler = block2::RcBlock::new(move |_action: *mut AnyObject| {
            call_later("alert onButton", callback.clone(), Some(index as f64));
        });
        let action: *mut AnyObject = msg_send![
            action_cls,
            actionWithTitle: &*ns_label,
            style: style,
            handler: &*handler
        ];
        if !action.is_null() {
            let _: () = msg_send![alert, addAction: action];
        }
    }

    let Some(host_vc) = topmost_view_controller() else {
        return;
    };
    // UIAlertController is autoreleased (Apple convention: factory methods
    // other than alloc/new/copy/mutableCopy return +0). presentViewController
    // synchronously retains the controller for its presented-VC tracking, so
    // we don't need to retain it ourselves.
    let nil: *mut AnyObject = std::ptr::null_mut();
    let _: () = msg_send![&*host_vc, presentViewController: alert, animated: true, completion: nil];
}
