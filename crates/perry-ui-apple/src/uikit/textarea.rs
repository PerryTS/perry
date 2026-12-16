use crate::callbacks::{action::on_notification, HeldCallback};
use crate::widgets::text_input;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_ui_kit::UIView;

use perry_ffi::copy_string_from_raw as str_from_header;

pub use crate::widgets::text_input::{get_string, set_string};

/// Create a UITextView with placeholder text and onChange callback.
/// Returns a widget handle.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let _placeholder = unsafe { str_from_header(placeholder_ptr) };

    unsafe {
        let text_view: Retained<AnyObject> = msg_send![AnyClass::get(c"UITextView").unwrap(), new];
        let _: () = msg_send![&*text_view, setEditable: true];
        let _: () = msg_send![&*text_view, setSelectable: true];
        let _: () = msg_send![&*text_view, setTranslatesAutoresizingMaskIntoConstraints: false];

        // Set default font (system 14pt)
        let font_cls = AnyClass::get(c"UIFont").unwrap();
        let font: Retained<AnyObject> = msg_send![font_cls, systemFontOfSize: 16.0f64];
        let _: () = msg_send![&*text_view, setFont: &*font];
        // Inner padding so text doesn't touch a rounded, filled box.
        let inset = objc2_ui_kit::UIEdgeInsets {
            top: 12.0,
            left: 10.0,
            bottom: 12.0,
            right: 10.0,
        };
        let _: () = msg_send![&*text_view, setTextContainerInset: inset];

        let callback = HeldCallback::new(on_change);
        let name = "UITextViewTextDidChangeNotification";
        on_notification(&text_view, name, move |notification| {
            let view: Retained<AnyObject> = msg_send![notification, object];
            let text = perry_ui::js::string(&text_input::read(&view));
            callback.call("textarea callback", Some(text));
        });

        let view: Retained<UIView> = Retained::cast_unchecked(text_view);
        let handle = super::register_widget(view);
        handle
    }
}
