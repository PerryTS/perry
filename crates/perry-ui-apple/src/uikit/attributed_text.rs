//! `AttributedText`: a label whose text has a style per run.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2_ui_kit::{UILabel, UIView};

use super::register_widget;

pub use crate::widgets::attributed_text::{append, clear};

pub fn create() -> i64 {
    unsafe {
        let label: Retained<UILabel> = msg_send![AnyClass::get(c"UILabel").unwrap(), new];
        let _: () = msg_send![&*label, setTranslatesAutoresizingMaskIntoConstraints: false];
        // Default to multi-line wrap. Apps can override with `textSetNumberOfLines`.
        let _: () = msg_send![&*label, setNumberOfLines: 0i64];
        // NSLineBreakByWordWrapping = 0
        let _: () = msg_send![&*label, setLineBreakMode: 0u64];

        let view: Retained<UIView> = Retained::cast_unchecked(label);
        register_widget(view)
    }
}
