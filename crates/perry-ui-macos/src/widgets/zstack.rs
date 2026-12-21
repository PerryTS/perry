use objc2::msg_send;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::NSView;
use objc2_foundation::MainThreadMarker;
use std::cell::RefCell;
use std::collections::HashSet;

thread_local! {
    static ZSTACK_HANDLES: RefCell<HashSet<i64>> = RefCell::new(HashSet::new());
}

/// Check if a widget handle is a ZStack.
pub fn is_zstack(handle: i64) -> bool {
    ZSTACK_HANDLES.with(|h| h.borrow().contains(&handle))
}

/// Create an overlay (ZStack) container — a plain NSView where children are stacked on top.
/// Returns widget handle.
pub fn create() -> i64 {
    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    let handle = unsafe {
        let view: Retained<NSView> = msg_send![
            NSView::alloc(mtm), initWithFrame: objc2_core_foundation::CGRect::new(
                objc2_core_foundation::CGPoint::new(0.0, 0.0),
                objc2_core_foundation::CGSize::new(300.0, 300.0),
            )
        ];

        super::register_widget(view)
    };
    ZSTACK_HANDLES.with(|h| {
        h.borrow_mut().insert(handle);
    });
    handle
}

/// The child fills the ZStack.
pub fn add_child(parent_handle: i64, child_handle: i64) {
    if let (Some(parent), Some(child)) = (
        super::get_widget(parent_handle),
        super::get_layout_widget(child_handle),
    ) {
        parent.addSubview(&child);
        super::size::fill(&child, &parent);
    }
}
