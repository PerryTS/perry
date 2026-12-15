//! Notifications through `UNUserNotificationCenter`. Remote ones are on macOS and
//! iOS; watchOS has no API to register for them.
//!
//! `NSUInteger` arguments are `usize`, because the arm64_32 watches have 32-bit
//! pointers.

mod exports;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod remote;
mod tap;
#[cfg(target_os = "macos")]
mod unbundled;

use std::sync::atomic::{AtomicBool, Ordering};

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;
use perry_ffi::copy_string_from_raw as str_from_header;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use remote::{
    dispatch_device_token, dispatch_registration_failure, dispatch_remote_payload, on_receive,
    payload_to_js, register_remote,
};
pub use tap::set_on_tap;

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
}

pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    tap::scan_gc_roots(visitor);
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    remote::scan_gc_roots(visitor);
}

unsafe fn center() -> Option<Retained<AnyObject>> {
    let cls = AnyClass::get(c"UNUserNotificationCenter")?;
    Some(msg_send![cls, currentNotificationCenter])
}

/// Ask once for alert, badge and sound permission.
///
/// The first notification call of the program asks, so an app that sends none
/// never shows the prompt. watchOS also asks when the app is created.
pub fn request_authorization() {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if ASKED.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        let Some(center) = center() else {
            return;
        };
        let _: () = msg_send![
            &*center,
            requestAuthorizationWithOptions: 7usize,
            completionHandler: std::ptr::null::<AnyObject>()
        ];
    }
}

/// A `UNMutableNotificationContent` with a title and a body.
pub unsafe fn build_content(title: &str, body: &str) -> Option<Retained<AnyObject>> {
    let content_cls = AnyClass::get(c"UNMutableNotificationContent")?;
    let content: Retained<AnyObject> = msg_send![content_cls, new];
    let _: () = msg_send![&*content, setTitle: &*NSString::from_str(title)];
    let _: () = msg_send![&*content, setBody: &*NSString::from_str(body)];
    // A watch only taps the wrist for a notification that carries a sound.
    #[cfg(target_os = "watchos")]
    if let Some(sound_cls) = AnyClass::get(c"UNNotificationSound") {
        let sound: Retained<AnyObject> = msg_send![sound_cls, defaultSound];
        let _: () = msg_send![&*content, setSound: &*sound];
    }
    Some(content)
}

/// Add a request to the notification center. `identifier` replaces the pending
/// request of the same name.
pub unsafe fn submit_request(identifier: &str, content: &AnyObject, trigger: &AnyObject) {
    let Some(request_cls) = AnyClass::get(c"UNNotificationRequest") else {
        return;
    };
    let ident = NSString::from_str(identifier);
    let request: Retained<AnyObject> = msg_send![
        request_cls,
        requestWithIdentifier: &*ident,
        content: content,
        trigger: trigger
    ];
    let Some(center) = center() else {
        return;
    };
    let _: () = msg_send![
        &*center,
        addNotificationRequest: &*request,
        withCompletionHandler: std::ptr::null::<AnyObject>()
    ];
}

unsafe fn submit_after(identifier: &str, content: &AnyObject, seconds: f64, repeats: bool) {
    let Some(trigger_cls) = AnyClass::get(c"UNTimeIntervalNotificationTrigger") else {
        return;
    };
    let trigger: Retained<AnyObject> = msg_send![
        trigger_cls,
        triggerWithTimeInterval: seconds,
        repeats: repeats
    ];
    submit_request(identifier, content, &trigger);
}

/// Show a notification now.
pub fn send(title_ptr: *const u8, body_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    let body = unsafe { str_from_header(body_ptr) };
    unsafe {
        let Some(content) = build_content(&title, &body) else {
            #[cfg(target_os = "macos")]
            unbundled::send(&title, &body);
            return;
        };
        request_authorization();
        submit_after("perry_notification", &content, 0.1, false);
    }
}

/// The trigger raises an Objective-C exception, which ends the program, for an
/// interval that is not positive and for a repeating one under 60 seconds.
fn valid_interval(seconds: f64, repeats: bool) -> f64 {
    let seconds = if seconds.is_finite() { seconds } else { 0.0 };
    seconds.max(if repeats { 60.0 } else { 0.1 })
}

/// Schedule a notification firing after `seconds` (#96, interval trigger).
/// `repeats` is a NaN-boxed JS value coerced via `js_is_truthy`.
pub fn schedule_interval(
    id_ptr: *const u8,
    title_ptr: *const u8,
    body_ptr: *const u8,
    seconds: f64,
    repeats: f64,
) {
    request_authorization();
    let id = unsafe { str_from_header(id_ptr) };
    let title = unsafe { str_from_header(title_ptr) };
    let body = unsafe { str_from_header(body_ptr) };
    unsafe {
        let repeats = js_is_truthy(repeats) != 0;
        if let Some(content) = build_content(&title, &body) {
            submit_after(&id, &content, valid_interval(seconds, repeats), repeats);
        }
    }
}

/// Schedule a notification firing once at `timestamp_ms` (#96, calendar
/// trigger). The timestamp is a JS-Date-style millisecond value since the
/// Unix epoch. Decomposed into `NSDateComponents` via `NSCalendar` because
/// `UNCalendarNotificationTrigger` requires components, not an `NSDate`.
pub fn schedule_calendar(
    id_ptr: *const u8,
    title_ptr: *const u8,
    body_ptr: *const u8,
    timestamp_ms: f64,
) {
    request_authorization();
    let id = unsafe { str_from_header(id_ptr) };
    let title = unsafe { str_from_header(title_ptr) };
    let body = unsafe { str_from_header(body_ptr) };

    unsafe {
        let Some(content) = build_content(&title, &body) else {
            return;
        };
        let Some(date_cls) = AnyClass::get(c"NSDate") else {
            return;
        };
        let date: Retained<AnyObject> = msg_send![
            date_cls,
            dateWithTimeIntervalSince1970: timestamp_ms / 1000.0
        ];
        let Some(cal_cls) = AnyClass::get(c"NSCalendar") else {
            return;
        };
        let cal: Retained<AnyObject> = msg_send![cal_cls, currentCalendar];
        // NSCalendarUnit, an NSUInteger: Year(4)|Month(8)|Day(16)|Hour(32)|Minute(64)|Second(128) = 252.
        let units: usize = 4 | 8 | 16 | 32 | 64 | 128;
        let comps: Retained<AnyObject> = msg_send![
            &*cal,
            components: units,
            fromDate: &*date
        ];
        let Some(trigger_cls) = AnyClass::get(c"UNCalendarNotificationTrigger") else {
            return;
        };
        let trigger: Retained<AnyObject> = msg_send![
            trigger_cls,
            triggerWithDateMatchingComponents: &*comps,
            repeats: false
        ];
        submit_request(&id, &*content, &*trigger);
    }
}

/// Cancel a previously scheduled notification by id (#96).
pub fn cancel(id_ptr: *const u8) {
    let id = unsafe { str_from_header(id_ptr) };
    unsafe {
        let Some(center) = center() else {
            return;
        };
        let ident = NSString::from_str(&id);
        let Some(arr_cls) = AnyClass::get(c"NSArray") else {
            return;
        };
        let ident_ref: *const AnyObject = &*ident as *const NSString as *const AnyObject;
        let arr: Retained<AnyObject> = msg_send![
            arr_cls,
            arrayWithObjects: &ident_ref,
            count: 1usize
        ];
        let _: () = msg_send![&*center, removePendingNotificationRequestsWithIdentifiers: &*arr];
        let _: () = msg_send![&*center, removeDeliveredNotificationsWithIdentifiers: &*arr];
    }
}

#[cfg(test)]
mod tests {
    use super::valid_interval;

    #[test]
    fn intervals_the_trigger_rejects_are_raised_to_its_minimum() {
        assert_eq!(valid_interval(5.0, false), 5.0);
        assert_eq!(valid_interval(0.0, false), 0.1);
        assert_eq!(valid_interval(-3.0, false), 0.1);
        assert_eq!(valid_interval(f64::NAN, false), 0.1);
        assert_eq!(valid_interval(f64::INFINITY, true), 60.0);
        assert_eq!(valid_interval(30.0, true), 60.0);
        assert_eq!(valid_interval(90.0, true), 90.0);
    }
}
