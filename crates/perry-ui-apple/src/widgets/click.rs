//! `onClick` and `onDoubleClick` of any widget, through a gesture recognizer.

use super::get_widget;
#[cfg(target_os = "macos")]
use crate::callbacks::action::on_action;
use crate::callbacks::HeldCallback;
#[cfg(not(target_os = "macos"))]
use crate::callbacks::{action::on_gesture, call_later};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use perry_ui::geisterhand::{self, Event, Widget};

pub fn set_on_click(handle: i64, callback: f64) {
    set(handle, 1, "onClick", Event::Click, callback);
}

pub fn set_on_double_click(handle: i64, callback: f64) {
    set(handle, 2, "onDoubleClick", Event::DoubleClick, callback);
}

/// Call `callback` each time the user clicks or taps the widget `count` times in a row.
fn set(handle: i64, count: isize, label: &'static str, event: Event, callback: f64) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    geisterhand::register(handle, Widget::Button, event, callback, std::ptr::null());
    let callback = HeldCallback::new(callback);
    #[cfg(target_os = "macos")]
    unsafe {
        let recognizer: Retained<AnyObject> = msg_send![class!(NSClickGestureRecognizer), new];
        let _: () = msg_send![&*recognizer, setNumberOfClicksRequired: count];
        on_action(&recognizer, move |_| callback.call(label, None));
        let _: () = msg_send![&*view, addGestureRecognizer: &*recognizer];
    }
    #[cfg(not(target_os = "macos"))]
    unsafe {
        let recognizer: Retained<AnyObject> = msg_send![class!(UITapGestureRecognizer), new];
        let _: () = msg_send![&*recognizer, setNumberOfTapsRequired: count as usize];
        on_gesture(&recognizer, move |_| {
            call_later(label, callback.clone(), None)
        });
        let _: () = msg_send![&*view, setUserInteractionEnabled: true];
        let _: () = msg_send![&*view, addGestureRecognizer: &*recognizer];
    }
}
