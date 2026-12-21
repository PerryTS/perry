//! Alerts. They run the event loop, and with it the program, until the user answers.

use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ui::callback::Callback;

pub fn alert(title: &str, message: &str, buttons: &[String], callback: f64) {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let callback = Callback::new(callback);
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    for label in buttons {
        alert.addButtonWithTitle(&NSString::from_str(label));
    }
    let index = alert.runModal() - NSAlertFirstButtonReturn;
    callback.call(|| index as f64);
}
