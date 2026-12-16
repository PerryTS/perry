use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::MainThreadMarker;
use objc2_ui_kit::UIView;

pub fn create() -> i64 {
    let _mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");
    unsafe {
        let obj: *mut AnyObject = msg_send![AnyClass::get(c"UIView").unwrap(), new];
        let view: Retained<UIView> = Retained::retain(obj as *mut UIView).unwrap();
        super::register_widget(view)
    }
}

/// The child fills the ZStack.
pub fn add_child(parent_handle: i64, child_handle: i64) {
    if let (Some(parent), Some(child)) = (
        super::get_widget(parent_handle),
        super::get_widget(child_handle),
    ) {
        parent.addSubview(&child);
        super::size::fill(&child, &parent);
    }
}
