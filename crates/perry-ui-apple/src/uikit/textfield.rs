use crate::callbacks::action::{event, on_event};
use crate::callbacks::HeldCallback;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send, sel};
use objc2_foundation::NSString;
use objc2_ui_kit::UIView;
use perry_ui::geisterhand::{self, Event, Widget};

use perry_ffi::copy_string_from_raw as str_from_header;

/// Call `callback` with the text of `field` each time one of `events` happens.
///
/// # Safety
/// `field` is a `UITextField`.
pub(super) unsafe fn on_text(field: &AnyObject, events: usize, label: &'static str, callback: f64) {
    let callback = HeldCallback::new(callback);
    let run = move |field: &AnyObject| {
        let text: Retained<NSString> = unsafe { msg_send![field, text] };
        callback.call(label, Some(perry_ui::js::string(&text.to_string())));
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

/// Set the text of a UITextField from a StringHeader pointer.
pub fn set_string_value(handle: i64, text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    if let Some(view) = super::get_widget(handle) {
        let ns_string = NSString::from_str(&text);
        unsafe {
            let _: () = msg_send![&*view, setText: &*ns_string];
        }
    }
}

/// Set the text of a UITextField from a Rust string slice.
pub fn set_text_str(handle: i64, text: &str) {
    if let Some(view) = super::get_widget(handle) {
        let ns_string = NSString::from_str(text);
        unsafe {
            let _: () = msg_send![&*view, setText: &*ns_string];
        }
    }
}

/// Get the current string value from a UITextField, returns a StringHeader pointer.
pub fn get_string(handle: i64) -> *const u8 {
    let text = super::get_widget(handle).map_or_else(String::new, |view| {
        let text: Retained<NSString> = unsafe { msg_send![&*view, text] };
        text.to_string()
    });
    perry_ui::js::raw_string(&text) as *const u8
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
            let cls = objc2::runtime::AnyClass::get(c"UIColor").unwrap();
            let color: Retained<AnyObject> = msg_send![
                cls,
                colorWithRed: r as f64,
                green: g as f64,
                blue: b as f64,
                alpha: a as f64
            ];
            let _: () = msg_send![&*view, setBackgroundColor: &*color];
        }
    }
}

/// Set the font size of the text field.
pub fn set_font_size(handle: i64, size: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let cls = objc2::runtime::AnyClass::get(c"UIFont").unwrap();
            let font: Retained<AnyObject> = msg_send![cls, systemFontOfSize: size as f64];
            let _: () = msg_send![&*view, setFont: &*font];
        }
    }
}

/// Set the text color of the text field.
pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let cls = objc2::runtime::AnyClass::get(c"UIColor").unwrap();
            let color: Retained<AnyObject> = msg_send![
                cls,
                colorWithRed: r as f64,
                green: g as f64,
                blue: b as f64,
                alpha: a as f64
            ];
            let _: () = msg_send![&*view, setTextColor: &*color];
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
