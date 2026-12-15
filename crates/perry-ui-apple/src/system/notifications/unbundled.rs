//! `NSUserNotification`, the deprecated API that also works for a program that is
//! not inside an app bundle.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;

pub(super) unsafe fn send(title: &str, body: &str) {
    let notif_cls = AnyClass::get(c"NSUserNotification");
    if notif_cls.is_none() {
        return;
    }
    let notif: Retained<AnyObject> = msg_send![notif_cls.unwrap(), new];

    let ns_title = NSString::from_str(title);
    let _: () = msg_send![&*notif, setTitle: &*ns_title];

    let ns_body = NSString::from_str(body);
    let _: () = msg_send![&*notif, setInformativeText: &*ns_body];

    let center_cls = AnyClass::get(c"NSUserNotificationCenter");
    if center_cls.is_none() {
        return;
    }
    let center: *mut AnyObject = msg_send![center_cls.unwrap(), defaultUserNotificationCenter];
    if !center.is_null() {
        let _: () = msg_send![center, deliverNotification: &*notif];
    }
}
