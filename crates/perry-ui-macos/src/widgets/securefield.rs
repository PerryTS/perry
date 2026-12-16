use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Sel};
use objc2::{define_class, msg_send, ClassType};
use objc2_app_kit::{NSSecureTextField, NSTextView, NSView};
use objc2_foundation::{MainThreadMarker, NSEdgeInsets, NSRange, NSString};
use perry_ui::geisterhand::{self, Event, Widget};

define_class!(
    #[unsafe(super(NSSecureTextField))]
    #[name = "PerrySecureTextField"]
    pub struct PerrySecureTextField;

    impl PerrySecureTextField {
        // A field with no bezel, border, or cell background gets a label's 2pt
        // side insets from AppKit. The frame would then overhang the width the
        // field is pinned to, and so would the layer border and background.
        #[unsafe(method(alignmentRectInsets))]
        fn alignment_rect_insets(&self) -> NSEdgeInsets {
            NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }
        }

        #[unsafe(method(cellClass))]
        fn cell_class() -> &'static AnyClass {
            super::padding::PerryInsetSecureTextFieldCell::class()
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let focused = unsafe { msg_send![super(self), becomeFirstResponder] };
            if focused {
                super::textfield::post_did_focus(self);
            }
            focused
        }

        #[unsafe(method(setStringValue:))]
        fn set_string_value(&self, value: &NSString) {
            let value = super::textfield::strip_line_breaks(value);
            unsafe { msg_send![super(self), setStringValue: &*value] }
        }

        #[unsafe(method(textView:shouldChangeTextInRange:replacementString:))]
        fn should_change_text(
            &self,
            editor: &NSTextView,
            range: NSRange,
            replacement: Option<&NSString>,
        ) -> bool {
            match replacement.and_then(super::textfield::replace_line_breaks_with_spaces) {
                // Inserting the spaced text asks this method again, now with no
                // line break, so the edit still passes through super.
                Some(spaced) => {
                    let _: () = unsafe { msg_send![editor, insertText: &*spaced, replacementRange: range] };
                    false
                }
                None => unsafe {
                    msg_send![super(self), textView: editor, shouldChangeTextInRange: range, replacementString: replacement]
                },
            }
        }

        #[unsafe(method(textView:doCommandBySelector:))]
        fn do_command(&self, editor: &NSTextView, command: Sel) -> bool {
            super::textfield::is_line_break_command(command)
                || unsafe { msg_send![super(self), textView: editor, doCommandBySelector: command] }
        }
    }
);

/// A one-line secure text field, as `textFieldWithString:` builds it, with an
/// inset cell so `set_edge_insets` can pad it.
pub(crate) fn secure_text_field(
    string: &NSString,
    _mtm: MainThreadMarker,
) -> Retained<NSSecureTextField> {
    let field: Retained<PerrySecureTextField> =
        unsafe { msg_send![PerrySecureTextField::class(), textFieldWithString: string] };
    field.into_super()
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a secure (password) NSSecureTextField with a placeholder string and onChange callback.
/// `placeholder_ptr` is a StringHeader pointer, `on_change` is a NaN-boxed closure.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let placeholder = unsafe { str_from_header(placeholder_ptr) };

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let ns_placeholder = NSString::from_str(&placeholder);

    unsafe {
        let text_field = secure_text_field(&NSString::from_str(""), mtm);
        text_field.setPlaceholderString(Some(&ns_placeholder));

        let view: Retained<NSView> = Retained::cast_unchecked(text_field);
        let handle = super::register_widget(view);

        let field = super::get_widget(handle).unwrap();
        super::textfield::on_change(&field, handle, "securefield callback", on_change);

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
