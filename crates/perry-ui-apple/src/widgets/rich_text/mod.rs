//! The editor of text with styles. Its handle names the view that scrolls: on macOS the text view
//! is inside it, and on the other systems it is the text view itself.

mod html;
#[cfg_attr(target_os = "macos", path = "style_appkit.rs")]
#[cfg_attr(not(target_os = "macos"), path = "style_uikit.rs")]
mod style;

pub use style::{toggle_bold, toggle_italic, toggle_underline};

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{NSObject, NSString};
use perry_ui::js;

use super::{get_widget, register_widget, NativeView};
use crate::callbacks::HeldCallback;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryRichTextDelegate"]
    #[ivars = HeldCallback]
    struct RichTextDelegate;

    impl RichTextDelegate {
        #[cfg(target_os = "macos")]
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, notification: &AnyObject) {
            self.changed(unsafe { msg_send![notification, object] });
        }

        #[cfg(not(target_os = "macos"))]
        #[unsafe(method(textViewDidChange:))]
        fn text_view_did_change(&self, view: &NativeView) {
            self.changed(view);
        }
    }
);

impl RichTextDelegate {
    fn changed(&self, view: &NativeView) {
        self.ivars()
            .call("rich text onChange", Some(js::string(&text(view))));
    }
}

pub fn create(width: f64, height: f64, on_change: f64) -> i64 {
    let frame = super::frame(width.max(40.0), height.max(40.0));
    let (outer, view) = unsafe { build(frame) };
    let delegate = RichTextDelegate::alloc().set_ivars(HeldCallback::new(on_change));
    let delegate: Retained<RichTextDelegate> = unsafe { msg_send![super(delegate), init] };
    let _: () = unsafe { msg_send![&*view, setDelegate: &*delegate] };
    super::keep_alive(&view, &delegate);
    register_widget(outer)
}

/// The view that scrolls and the text view.
#[cfg(target_os = "macos")]
unsafe fn build(
    frame: objc2_core_foundation::CGRect,
) -> (Retained<NativeView>, Retained<NativeView>) {
    unsafe {
        let scroll: Allocated<NativeView> = msg_send![class!(NSScrollView), alloc];
        let scroll: Retained<NativeView> = msg_send![scroll, initWithFrame: frame];
        let _: () = msg_send![&*scroll, setHasVerticalScroller: true];
        // NSLineBorder = 1
        let _: () = msg_send![&*scroll, setBorderType: 1usize];

        let view: Allocated<NativeView> = msg_send![class!(NSTextView), alloc];
        let view: Retained<NativeView> = msg_send![view, initWithFrame: frame];
        let _: () = msg_send![&*view, setRichText: true];
        let _: () = msg_send![&*view, setAllowsUndo: true];
        let _: () = msg_send![&*view, setEditable: true];
        let _: () = msg_send![&*view, setSelectable: true];
        let _: () = msg_send![&*view, setAutomaticLinkDetectionEnabled: true];
        let _: () = msg_send![&*view, setAutomaticQuoteSubstitutionEnabled: true];
        let _: () = msg_send![&*scroll, setDocumentView: &*view];
        (scroll, view)
    }
}

#[cfg(not(target_os = "macos"))]
unsafe fn build(
    frame: objc2_core_foundation::CGRect,
) -> (Retained<NativeView>, Retained<NativeView>) {
    unsafe {
        let view: Allocated<NativeView> = msg_send![class!(UITextView), alloc];
        let view: Retained<NativeView> = msg_send![view, initWithFrame: frame];
        let _: () = msg_send![&*view, setEditable: true];
        let _: () = msg_send![&*view, setSelectable: true];
        let _: () = msg_send![&*view, setAllowsEditingTextAttributes: true];
        (view.clone(), view)
    }
}

fn text_view(handle: i64) -> Option<Retained<NativeView>> {
    let outer = get_widget(handle)?;
    #[cfg(target_os = "macos")]
    return unsafe { msg_send![&*outer, documentView] };
    #[cfg(not(target_os = "macos"))]
    return Some(outer);
}

fn text(view: &NativeView) -> String {
    #[cfg(target_os = "macos")]
    let text: Retained<NSString> = unsafe { msg_send![view, string] };
    #[cfg(not(target_os = "macos"))]
    let text: Retained<NSString> = unsafe { msg_send![view, text] };
    text.to_string()
}

pub fn set_string(handle: i64, text: *const u8) {
    let text = NSString::from_str(&unsafe { perry_ffi::copy_string_from_raw(text) });
    let Some(view) = text_view(handle) else {
        return;
    };
    #[cfg(target_os = "macos")]
    let _: () = unsafe { msg_send![&*view, setString: &*text] };
    #[cfg(not(target_os = "macos"))]
    let _: () = unsafe { msg_send![&*view, setText: &*text] };
}

pub fn get_string(handle: i64) -> f64 {
    js::string(&text_view(handle).map_or_else(String::new, |view| text(&view)))
}

/// Replace the text with a document. Returns 1, or 0 when it cannot be read.
pub fn set_html(handle: i64, html: *const u8) -> i64 {
    let html = unsafe { perry_ffi::copy_string_from_raw(html) };
    let (Some(view), Some(text)) = (text_view(handle), html::read(&html)) else {
        return 0;
    };
    #[cfg(target_os = "macos")]
    unsafe {
        let storage: Retained<AnyObject> = msg_send![&*view, textStorage];
        let _: () = msg_send![&*storage, setAttributedString: &*text];
    }
    #[cfg(not(target_os = "macos"))]
    let _: () = unsafe { msg_send![&*view, setAttributedText: &*text] };
    1
}

/// The text as a document, or `undefined` when the system cannot write it.
pub fn get_html(handle: i64) -> f64 {
    let html = text_view(handle).and_then(|view| {
        #[cfg(target_os = "macos")]
        let text: Retained<AnyObject> = unsafe { msg_send![&*view, textStorage] };
        #[cfg(not(target_os = "macos"))]
        let text: Retained<AnyObject> = unsafe { msg_send![&*view, attributedText] };
        html::write(&text)
    });
    js::optional_string(html.as_deref())
}
