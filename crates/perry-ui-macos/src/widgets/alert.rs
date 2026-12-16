use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{MainThreadMarker, NSString};

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

use perry_ffi::copy_string_from_raw as str_from_header;

/// Show an alert dialog with title, message, buttons array, and callback.
/// `arr_ptr` is the raw (already-unboxed) pointer to a JS array of strings.
/// callback receives the button index (0-based).
pub fn show(title_ptr: *const u8, message_ptr: *const u8, arr_ptr: i64, callback: f64) {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let title = unsafe { str_from_header(title_ptr) };
    let message = unsafe { str_from_header(message_ptr) };

    unsafe {
        let alert_cls = AnyClass::get(c"NSAlert").unwrap();
        let alert: Retained<AnyObject> = msg_send![alert_cls, new];

        let ns_title = NSString::from_str(&title);
        let _: () = msg_send![&*alert, setMessageText: &*ns_title];

        let ns_message = NSString::from_str(&message);
        let _: () = msg_send![&*alert, setInformativeText: &*ns_message];

        for label in perry_ui::dialog::button_labels(arr_ptr) {
            let ns_label = NSString::from_str(&label);
            let _: Retained<AnyObject> = msg_send![&*alert, addButtonWithTitle: &*ns_label];
        }

        // Run modal
        let response: isize = msg_send![&*alert, runModal];
        // NSAlertFirstButtonReturn = 1000
        let button_index = (response - 1000) as f64;

        let closure_ptr = js_nanbox_get_pointer(callback) as *const u8;
        if !closure_ptr.is_null() {
            js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, button_index);
        }
    }
}

/// Simple OK-only alert (no callback). Called from `alert(title, message)`.
pub fn show_simple(title_ptr: *const u8, message_ptr: *const u8) {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let title = unsafe { str_from_header(title_ptr) };
    let message = unsafe { str_from_header(message_ptr) };

    unsafe {
        let alert_cls = AnyClass::get(c"NSAlert").unwrap();
        let alert: Retained<AnyObject> = msg_send![alert_cls, new];

        let ns_title = NSString::from_str(&title);
        let _: () = msg_send![&*alert, setMessageText: &*ns_title];

        let ns_message = NSString::from_str(&message);
        let _: () = msg_send![&*alert, setInformativeText: &*ns_message];

        let ns_ok = NSString::from_str("OK");
        let _: Retained<AnyObject> = msg_send![&*alert, addButtonWithTitle: &*ns_ok];

        let _response: isize = msg_send![&*alert, runModal];
    }
}
