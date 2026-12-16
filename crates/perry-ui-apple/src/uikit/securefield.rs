use crate::callbacks::action::event;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2_foundation::NSString;
use objc2_ui_kit::UIView;
use perry_ui::geisterhand::{self, Event, Widget};

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a UITextField with secureTextEntry enabled (password field).
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let placeholder = unsafe { str_from_header(placeholder_ptr) };

    unsafe {
        let text_field = super::padding::new_text_field();
        let ns_placeholder = NSString::from_str(&placeholder);
        let _: () = msg_send![&*text_field, setPlaceholder: &*ns_placeholder];
        let _: () = msg_send![&*text_field, setBorderStyle: 3i64]; // UITextBorderStyleRoundedRect = 3
        let _: () = msg_send![&*text_field, setSecureTextEntry: true];
        let _: () = msg_send![&*text_field, setTranslatesAutoresizingMaskIntoConstraints: false];

        super::textfield::on_text(
            &text_field,
            event::EDITING_CHANGED,
            "secure field onChange",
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
