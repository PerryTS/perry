use crate::callbacks::action::{event, on_event};
use crate::callbacks::HeldCallback;
use crate::widgets::{graphics, text_input};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel};
use objc2_foundation::NSString;
use objc2_ui_kit::UIView;
use perry_ui::geisterhand::{self, Event, Widget};

use perry_ffi::copy_string_from_raw as str_from_header;

pub use crate::widgets::text_input::{
    get_string, set_font_size, set_str as set_text_str, set_string as set_string_value,
    set_text_color,
};

/// Call `callback` with the text of `field` each time one of `events` happens.
///
/// # Safety
/// `field` is a `UITextField`.
pub(super) unsafe fn on_text(field: &AnyObject, events: usize, label: &'static str, callback: f64) {
    let callback = HeldCallback::new(callback);
    let run = move |field: &AnyObject| {
        let text = unsafe { text_input::read(field) };
        callback.call(label, Some(perry_ui::js::string(&text)));
    };
    unsafe { on_event(field, events, run) };
}

/// Create a UITextField with placeholder and onChange callback.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let placeholder = unsafe { str_from_header(placeholder_ptr) };

    unsafe {
        let text_field = super::padding::new_text_field();
        let ns_placeholder = NSString::from_str(&placeholder);
        let _: () = msg_send![&*text_field, setPlaceholder: &*ns_placeholder];
        let _: () = msg_send![&*text_field, setAccessibilityLabel: &*ns_placeholder];
        let _: () = msg_send![&*text_field, setBorderStyle: 3i64]; // UITextBorderStyleRoundedRect = 3
        let _: () = msg_send![&*text_field, setTranslatesAutoresizingMaskIntoConstraints: false];

        on_text(
            &text_field,
            event::EDITING_CHANGED,
            "text field onChange",
            on_change,
        );

        let view: Retained<UIView> = Retained::cast_unchecked(text_field);
        let handle = super::register_widget(view);
        geisterhand::register(
            handle,
            Widget::TextField,
            Event::Change,
            on_change,
            placeholder_ptr,
        );
        handle
    }
}

/// Focus a UITextField (make it first responder).
pub fn focus(handle: i64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let _: () = msg_send![&*view, becomeFirstResponder];
        }
    }
}

/// Set whether the text field is borderless (0 = bordered, 1 = borderless).
pub fn set_borderless(handle: i64, borderless: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            if borderless > 0.5 {
                // UITextBorderStyleNone = 0
                let _: () = msg_send![&*view, setBorderStyle: 0i64];
            } else {
                // UITextBorderStyleRoundedRect = 3
                let _: () = msg_send![&*view, setBorderStyle: 3i64];
            }
        }
    }
}

/// Set the background color of the text field.
pub fn set_background_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let color = graphics::color([r, g, b, a]);
            let _: () = msg_send![&*view, setBackgroundColor: &*color];
        }
    }
}

/// Set an onSubmit callback (fires when user presses Return).
pub fn set_on_submit(handle: i64, on_submit: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            on_text(
                &view,
                event::EDITING_DID_END_ON_EXIT,
                "text field onSubmit",
                on_submit,
            );
        }
    }
}

/// Call `on_focus` when the field gets the keyboard.
pub fn set_on_focus(handle: i64, on_focus: f64) {
    if let Some(view) = super::get_widget(handle) {
        let callback = HeldCallback::new(on_focus);
        let run = move |_: &AnyObject| callback.call("text field onFocus", None);
        unsafe { on_event(&view, event::EDITING_DID_BEGIN, run) };
    }
}

/// Take the keyboard from the field that has it.
pub fn blur_all() {
    let nobody = std::ptr::null::<AnyObject>();
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        // An action without a target goes to the first responder.
        let _: bool = msg_send![
            &*app,
            sendAction: sel!(resignFirstResponder),
            to: nobody,
            from: nobody,
            forEvent: nobody
        ];
    }
}
