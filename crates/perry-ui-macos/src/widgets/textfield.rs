use crate::ffi::{js_gc_pin_user_ptr, js_string_from_bytes};
use crate::srgb;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{define_class, msg_send, ClassType, Message};
use objc2_app_kit::{NSTextField, NSTextView, NSView};
use objc2_foundation::{
    MainThreadMarker, NSEdgeInsets, NSNotificationCenter, NSRange, NSRunLoop, NSString,
};
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui_apple::callbacks::{action::on_notification, HeldCallback};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// A selection requested before the field editor exists is applied when editing begins.
    static TEXTFIELD_SELECTIONS: RefCell<HashMap<i64, NSRange>> = RefCell::new(HashMap::new());
}

/// Posted by a text field that gets the keyboard. AppKit has none: a field begins to edit at
/// its first key.
const DID_FOCUS: &str = "PerryTextFieldDidFocus";

/// Tell the observers of a text field that it got the keyboard.
pub(super) fn post_did_focus(field: &AnyObject) {
    unsafe {
        NSNotificationCenter::defaultCenter()
            .postNotificationName_object(&NSString::from_str(DID_FOCUS), Some(field));
    }
}

/// Call `callback` with the text of `field` each time it changes.
///
/// # Safety
/// `field` is an `NSTextField`.
pub(super) unsafe fn on_change(field: &NSView, handle: i64, label: &'static str, callback: f64) {
    let callback = HeldCallback::new(callback);
    on_notification(
        field,
        "NSControlTextDidChangeNotification",
        move |notification| {
            // A `state.set` inside the callback must not write back to the field: that would
            // reset the cursor of the user.
            let binding = perry_ui::reactive::textfield_binding(handle);
            if let Some(binding) = &binding {
                binding.suppress.set(true);
            }
            callback.call(label, Some(text_of(notification)));
            if let Some(binding) = &binding {
                binding.suppress.set(false);
            }
        },
    );
}

/// The text of the field that posted `notification`, for the program.
fn text_of(notification: &AnyObject) -> f64 {
    let text: Retained<NSString> = unsafe {
        let field: Retained<AnyObject> = msg_send![notification, object];
        msg_send![&*field, stringValue]
    };
    perry_ui::js::string(&text.to_string())
}

define_class!(
    #[unsafe(super(NSTextField))]
    #[name = "PerryTextField"]
    pub struct PerryTextField;

    impl PerryTextField {
        // A field with no bezel, border, or cell background gets a label's 2pt
        // side insets from AppKit. The frame would then overhang the width the
        // field is pinned to, and so would the layer border and background.
        #[unsafe(method(alignmentRectInsets))]
        fn alignment_rect_insets(&self) -> NSEdgeInsets {
            NSEdgeInsets { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0 }
        }

        #[unsafe(method(cellClass))]
        fn cell_class() -> &'static AnyClass {
            super::padding::PerryInsetTextFieldCell::class()
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let focused = unsafe { msg_send![super(self), becomeFirstResponder] };
            if focused {
                post_did_focus(self);
            }
            focused
        }

        #[unsafe(method(setStringValue:))]
        fn set_string_value(&self, value: &NSString) {
            let value = strip_line_breaks(value);
            unsafe { msg_send![super(self), setStringValue: &*value] }
        }

        #[unsafe(method(textView:shouldChangeTextInRange:replacementString:))]
        fn should_change_text(
            &self,
            editor: &NSTextView,
            range: NSRange,
            replacement: Option<&NSString>,
        ) -> bool {
            match replacement.and_then(replace_line_breaks_with_spaces) {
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
            is_line_break_command(command)
                || unsafe { msg_send![super(self), textView: editor, doCommandBySelector: command] }
        }
    }
);

/// An editable one-line text field, as `textFieldWithString:` builds it, with
/// an inset cell so `set_edge_insets` can pad it.
pub(crate) fn text_field(string: &NSString, _mtm: MainThreadMarker) -> Retained<NSTextField> {
    let field: Retained<PerryTextField> =
        unsafe { msg_send![PerryTextField::class(), textFieldWithString: string] };
    field.into_super()
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Create an editable NSTextField with a placeholder string and onChange callback.
/// `placeholder_ptr` is a StringHeader pointer, `callback` is a NaN-boxed closure.
pub fn create(placeholder_ptr: *const u8, callback: f64) -> i64 {
    let placeholder = unsafe { str_from_header(placeholder_ptr) };

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let ns_placeholder = NSString::from_str(&placeholder);

    unsafe {
        let text_field = text_field(&NSString::from_str(""), mtm);
        text_field.setPlaceholderString(Some(&ns_placeholder));

        let view: Retained<NSView> = Retained::cast_unchecked(text_field);
        let handle = super::register_widget(view);

        let field = super::get_widget(handle).unwrap();
        on_change(&field, handle, "textfield callback", callback);
        on_notification(
            &field,
            "NSControlTextDidBeginEditingNotification",
            move |_| {
                if let Some(view) = super::get_widget(handle) {
                    let field = unsafe { &*(Retained::as_ptr(&view) as *const NSTextField) };
                    apply_requested_selection(handle, field);
                }
            },
        );

        geisterhand::register(
            handle,
            Widget::TextField,
            Event::Change,
            callback,
            placeholder_ptr,
        );
        handle
    }
}

/// Focus an editable text field (make it first responder).
pub fn focus(handle: i64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            if let Some(window) = tf.window() {
                window.makeFirstResponder(Some(tf));
                apply_requested_selection(handle, tf);
            }
        }
    }
}

fn apply_requested_selection(handle: i64, field: &NSTextField) {
    if let Some(editor) = field.currentEditor() {
        let range = TEXTFIELD_SELECTIONS.with(|selections| selections.borrow_mut().remove(&handle));
        if let Some(range) = range {
            editor.setSelectedRange(range);
        }
    }
}

fn queue_selection_application(handle: i64) {
    let run_loop = NSRunLoop::currentRunLoop();
    let block = block2::RcBlock::new(move || {
        if let Some(view) = super::get_widget(handle) {
            let field = unsafe { &*(Retained::as_ptr(&view) as *const NSTextField) };
            apply_requested_selection(handle, field);
        }
    });
    // AppKit may install and select the initial field editor after the widget
    // is configured. Recheck on the next main-loop turn, once the window exists.
    unsafe { run_loop.performBlock(&block) };
}

fn selection_offset(value: f64, length: usize) -> usize {
    if value.is_nan() || value <= 0.0 {
        0
    } else {
        (value as usize).min(length)
    }
}

/// Set a UTF-16 selection range. A request made before editing starts is
/// applied when AppKit creates the field editor, after its select-all step.
pub fn set_selection_range(handle: i64, start: f64, end: f64) {
    if let Some(view) = super::get_widget(handle) {
        let field = unsafe { &*(Retained::as_ptr(&view) as *const NSTextField) };
        let length = field.stringValue().length();
        let start = selection_offset(start, length);
        let end = selection_offset(end, length);
        let range = NSRange::new(start.min(end), start.max(end) - start.min(end));
        TEXTFIELD_SELECTIONS.with(|selections| {
            selections.borrow_mut().insert(handle, range);
        });
        if field.currentEditor().is_some() {
            apply_requested_selection(handle, field);
        } else {
            queue_selection_application(handle);
        }
    }
}

fn selection_range(handle: i64) -> NSRange {
    let Some(view) = super::get_widget(handle) else {
        return NSRange::default();
    };
    let field = unsafe { &*(Retained::as_ptr(&view) as *const NSTextField) };
    if let Some(editor) = field.currentEditor() {
        editor.selectedRange()
    } else {
        TEXTFIELD_SELECTIONS.with(|selections| {
            selections
                .borrow()
                .get(&handle)
                .copied()
                .unwrap_or_default()
        })
    }
}

pub fn selection_start(handle: i64) -> f64 {
    selection_range(handle).location as f64
}

pub fn selection_end(handle: i64) -> f64 {
    let range = selection_range(handle);
    (range.location + range.length) as f64
}

/// Set the text of an editable text field from a StringHeader pointer.
pub fn set_string_value(handle: i64, text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    if let Some(view) = super::get_widget(handle) {
        let ns_string = NSString::from_str(&text);
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            tf.setStringValue(&ns_string);
        }
    }
}

/// Get the current string value from a textfield, returns a NaN-boxed string pointer.
/// The returned string is pinned (GC_FLAG_PINNED) so it survives garbage collection
/// until the caller has consumed it. Without pinning, the GC can collect the string
/// between the return and the caller's use, causing undefined values.
pub fn get_string(handle: i64) -> *const u8 {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            let value = tf.stringValue();
            let bytes = value.to_string();
            let ptr = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            // Pin the GC allocation so it survives until the caller consumes
            // it. This string is Eden-resident, so the pin also arms the
            // copying minor's young-pin latch — which is exactly why it must
            // go through the runtime helper and not a raw `|= 0x04` on the
            // header byte (#7645).
            js_gc_pin_user_ptr(ptr as *mut u8);
            return ptr as *const u8;
        }
    }
    unsafe { js_string_from_bytes(std::ptr::null(), 0) as *const u8 }
}

/// Call `on_submit` with the text when the user presses Return.
pub fn set_on_submit(handle: i64, on_submit: f64) {
    let Some(field) = super::get_widget(handle) else {
        return;
    };
    let callback = HeldCallback::new(on_submit);
    on_notification(
        &field,
        "NSControlTextDidEndEditingNotification",
        move |notification| {
            // Editing also ends when the field loses the keyboard.
            if ended_with_return(notification) {
                callback.call("textfield submit callback", Some(text_of(notification)));
            }
        },
    );
    geisterhand::register(
        handle,
        Widget::TextField,
        Event::Submit,
        on_submit,
        std::ptr::null(),
    );
}

fn ended_with_return(notification: &AnyObject) -> bool {
    /// `NSReturnTextMovement`
    const RETURN: isize = 0x10;
    unsafe {
        let info: Option<Retained<AnyObject>> = msg_send![notification, userInfo];
        let Some(info) = info else {
            return false;
        };
        let movement: Option<Retained<AnyObject>> =
            msg_send![&*info, objectForKey: &*NSString::from_str("NSTextMovement")];
        movement.is_some_and(|movement| {
            let movement: isize = msg_send![&*movement, integerValue];
            movement == RETURN
        })
    }
}

/// Call `on_focus` when the field gets the keyboard.
pub fn set_on_focus(handle: i64, on_focus: f64) {
    if let Some(field) = super::get_widget(handle) {
        let callback = HeldCallback::new(on_focus);
        on_notification(&field, DID_FOCUS, move |_| {
            callback.call("textfield focus callback", None);
        });
    }
}

/// Resign first responder from the key window (blur all text fields).
pub fn blur_all() {
    unsafe {
        let app_cls = objc2::runtime::AnyClass::get(c"NSApplication").unwrap();
        let app: *mut AnyObject = msg_send![app_cls, sharedApplication];
        let window: *mut AnyObject = msg_send![app, keyWindow];
        if !window.is_null() {
            let _: () = msg_send![window, makeFirstResponder: std::ptr::null::<AnyObject>()];
        }
    }
}

/// Set the text of a textfield from a Rust &str (used by state binding).
pub fn set_text_str(handle: i64, text: &str) {
    if let Some(view) = super::get_widget(handle) {
        let ns_string = NSString::from_str(text);
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            tf.setStringValue(&ns_string);
        }
    }
}

/// Set whether the text field is borderless (0 = bordered, 1 = borderless).
/// When borderless, also disables the macOS blue focus ring.
pub fn set_borderless(handle: i64, borderless: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            if borderless > 0.5 {
                tf.setBezeled(false);
                tf.setBordered(false);
                // NSFocusRingTypeNone = 1
                let _: () = objc2::msg_send![tf, setFocusRingType: 1u64];
            } else {
                tf.setBezeled(true);
                tf.setBordered(true);
                // NSFocusRingTypeDefault = 0
                let _: () = objc2::msg_send![tf, setFocusRingType: 0u64];
            }
        }
    }
}

/// Set the background color of the text field.
pub fn set_background_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = super::get_widget(handle) {
        // If the cell drew the background, it would fill only the text area
        // inside the padding. The layer fills the whole field, as a CSS
        // background does.
        let tf: &NSTextField = unsafe { &*(Retained::as_ptr(&view) as *const NSTextField) };
        tf.setDrawsBackground(false);
        super::set_background_color(handle, r, g, b, a);
    }
}

/// Set the font size of the text field.
pub fn set_font_size(handle: i64, size: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            let font: Retained<objc2_app_kit::NSFont> = objc2::msg_send![
                objc2::runtime::AnyClass::get(c"NSFont").unwrap(),
                systemFontOfSize: size as objc2_core_foundation::CGFloat
            ];
            tf.setFont(Some(&font));
        }
    }
}

/// Set the next key view for tab navigation.
/// When the user presses Tab in `handle`, focus moves to `next_handle`.
pub fn set_next_key_view(handle: i64, next_handle: i64) {
    if let Some(view) = super::get_widget(handle) {
        if let Some(next_view) = super::get_widget(next_handle) {
            unsafe {
                let _: () = msg_send![&*view, setNextKeyView: &*next_view];
            }
        }
    }
}

/// Set the text color of the text field.
pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view) = super::get_widget(handle) {
        unsafe {
            let tf: &NSTextField = &*(Retained::as_ptr(&view) as *const NSTextField);
            let color = srgb::ns_color(r, g, b, a);
            tf.setTextColor(Some(&color));
        }
    }
}

/// The characters that a web `<input>` treats as a line break.
const LINE_BREAKS: [char; 2] = ['\r', '\n'];

/// Removes every line break from `value`, as a web `<input>` does when code
/// sets its value. A TextField and a SecureField each hold one line.
pub(crate) fn strip_line_breaks(value: &NSString) -> Retained<NSString> {
    let text = value.to_string();
    if text.contains(LINE_BREAKS) {
        NSString::from_str(&text.replace(LINE_BREAKS, ""))
    } else {
        value.retain()
    }
}

/// Replaces each line break in typed, pasted or dropped text with one space,
/// as a web `<input>` does. `None` when `text` has no line break.
pub(crate) fn replace_line_breaks_with_spaces(text: &NSString) -> Option<Retained<NSString>> {
    let text = text.to_string();
    text.contains(LINE_BREAKS)
        .then(|| NSString::from_str(&text.replace("\r\n", " ").replace(LINE_BREAKS, " ")))
}

/// The field editor commands that would insert a line break. A web `<input>`
/// ignores Option-Return and Control-Return, so a TextField does too. Return
/// sends `insertNewline:`, which is not in this list, so Return still submits.
pub(crate) fn is_line_break_command(command: Sel) -> bool {
    [
        objc2::sel!(insertNewlineIgnoringFieldEditor:),
        objc2::sel!(insertLineBreak:),
        objc2::sel!(insertParagraphSeparator:),
    ]
    .contains(&command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_breaks_match_a_web_input() {
        for (text, set_in_code, entered) in [
            ("one line", "one line", None),
            ("a\nb\r\nc\rd", "abcd", Some("a b c d")),
            ("trailing\n", "trailing", Some("trailing ")),
            ("a\u{2028}b\u{2029}c\td", "a\u{2028}b\u{2029}c\td", None),
        ] {
            let text = NSString::from_str(text);
            assert_eq!(
                (
                    strip_line_breaks(&text).to_string(),
                    replace_line_breaks_with_spaces(&text).map(|spaced| spaced.to_string())
                ),
                (set_in_code.to_string(), entered.map(str::to_string)),
                "{text:?}"
            );
        }
    }
}
