//! `AttributedText`: a label whose text has a style per run.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_foundation::{MainThreadMarker, NSString};

use super::register_widget;

pub use perry_ui_apple::widgets::attributed_text::{append, clear};

/// An empty label that wraps, the usual case of text with a style per run.
pub fn create() -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    let empty = NSString::from_str("");
    let label = super::text::label(&empty, mtm);
    unsafe {
        let _: () = msg_send![&*label, setTranslatesAutoresizingMaskIntoConstraints: false];
        if let Some(cell) = label.cell() {
            let _: () = msg_send![&*cell, setWraps: true];
            // NSLineBreakByWordWrapping = 0
            let _: () = msg_send![&*cell, setLineBreakMode: 0u64];
        }
        let _: () = msg_send![&*label, setMaximumNumberOfLines: 0i64];
    }
    let view: Retained<NSView> = unsafe { Retained::cast_unchecked(label) };
    register_widget(view)
}
