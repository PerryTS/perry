//! Remote notifications (APNs): the device token and the payloads that arrive
//! while the app runs. The application delegate of each backend feeds them in.

use std::cell::RefCell;
use std::ffi::{c_void, CStr};

use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;
use perry_ffi::TransientRootScope;

use super::request_authorization;
use crate::ffi::{
    js_nanbox_get_pointer, js_promise_run_microtasks, js_run_stdlib_pump, js_string,
    js_string_from_bytes,
};

#[cfg(target_os = "macos")]
const APPLICATION_CLASS: &CStr = c"NSApplication";
#[cfg(target_os = "ios")]
const APPLICATION_CLASS: &CStr = c"UIApplication";

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg0: f64) -> f64;
    fn js_json_parse(text: *const c_void) -> u64;
}

thread_local! {
    static ON_REMOTE_TOKEN_CALLBACK: RefCell<Option<f64>> = const { RefCell::new(None) };
    static ON_REMOTE_RECEIVE_CALLBACK: RefCell<Option<f64>> = const { RefCell::new(None) };
}

pub(super) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    for slot in [&ON_REMOTE_TOKEN_CALLBACK, &ON_REMOTE_RECEIVE_CALLBACK] {
        slot.with(|slot| {
            if let Some(callback) = slot.borrow_mut().as_mut() {
                visitor.visit_nanbox_f64_slot(callback);
            }
        });
    }
}

/// Call `callback` with the value `make_arg` allocates, if there is one.
unsafe fn call_with(callback: f64, make_arg: impl FnOnce() -> Option<f64>) {
    let scope = TransientRootScope::enter();
    let callback = scope.root_nanbox(callback);
    let Some(arg) = make_arg() else {
        return;
    };
    let ptr = js_nanbox_get_pointer(callback.get()) as *const u8;
    if !ptr.is_null() {
        js_closure_call1(ptr, perry_ffi::JsThis::UNDEFINED, arg);
    }
}

/// Store the token callback and ask the application object to negotiate an APNs
/// device token, which reaches [`dispatch_device_token`].
/// Requires the app to be signed with the `aps-environment` entitlement and a
/// matching provisioning profile; without it the fail-to-register delegate
/// fires (logged to stderr).
pub fn register_remote(callback: f64) {
    request_authorization();
    ON_REMOTE_TOKEN_CALLBACK.with(|c| *c.borrow_mut() = Some(callback));
    unsafe {
        let Some(app_cls) = AnyClass::get(APPLICATION_CLASS) else {
            return;
        };
        let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
        if app.is_null() {
            return;
        }
        let _: () = msg_send![app, registerForRemoteNotifications];
    }
}

/// Store the receive callback. Invoked from
/// `application:didReceiveRemoteNotification:` with the payload converted
/// from NSDictionary → JSON → Perry object.
pub fn on_receive(callback: f64) {
    ON_REMOTE_RECEIVE_CALLBACK.with(|c| *c.borrow_mut() = Some(callback));
}

/// Hex-format an APNs device token and invoke the stored closure.
pub unsafe fn dispatch_device_token(device_token: *mut AnyObject) {
    if device_token.is_null() {
        return;
    }

    let bytes: *const u8 = msg_send![device_token, bytes];
    let length: usize = msg_send![device_token, length];
    if bytes.is_null() || length == 0 {
        return;
    }

    let slice = std::slice::from_raw_parts(bytes, length);
    let mut hex = String::with_capacity(length * 2);
    for b in slice {
        hex.push_str(&format!("{:02X}", b));
    }

    js_run_stdlib_pump();
    js_promise_run_microtasks();

    let Some(callback) = ON_REMOTE_TOKEN_CALLBACK.with(|c| *c.borrow()) else {
        return;
    };
    call_with(callback, || Some(js_string(&hex)));
}

/// Log an APNs registration failure.
pub unsafe fn dispatch_registration_failure(error: *mut AnyObject) {
    let description: *const NSString = if error.is_null() {
        std::ptr::null()
    } else {
        msg_send![error, localizedDescription]
    };
    match description.as_ref() {
        Some(d) => eprintln!("[perry] registerForRemoteNotifications failed: {d}"),
        None => eprintln!("[perry] registerForRemoteNotifications failed"),
    }
}

/// Convert an NSDictionary userInfo to a Perry object via
/// NSJSONSerialization + js_json_parse. Returns None if any step fails.
pub unsafe fn payload_to_js(user_info: *mut AnyObject) -> Option<f64> {
    if user_info.is_null() {
        return None;
    }
    let json_cls = AnyClass::get(c"NSJSONSerialization")?;
    let mut err: *mut AnyObject = std::ptr::null_mut();
    let data: *mut AnyObject = msg_send![
        json_cls,
        dataWithJSONObject: user_info,
        options: 0u64,
        error: &mut err
    ];
    if data.is_null() {
        return None;
    }
    let bytes: *const u8 = msg_send![data, bytes];
    let length: usize = msg_send![data, length];
    if bytes.is_null() || length == 0 {
        return None;
    }
    let text = js_string_from_bytes(bytes, length as u32);
    Some(f64::from_bits(js_json_parse(text)))
}

/// Call the `notificationOnReceive` callback with a payload.
pub unsafe fn dispatch_remote_payload(user_info: *mut AnyObject) {
    js_run_stdlib_pump();
    js_promise_run_microtasks();
    let Some(callback) = ON_REMOTE_RECEIVE_CALLBACK.with(|c| *c.borrow()) else {
        return;
    };
    call_with(callback, || payload_to_js(user_info));
}
