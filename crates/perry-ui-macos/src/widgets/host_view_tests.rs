use super::*;
use objc2_app_kit::NSApplication;
use perry_ui_apple::widgets::{perry_ui_bloomview_create, perry_ui_bloomview_get_hwnd};

/// A view without content only has a size in a stack if something gives it one.
#[test]
fn a_view_without_content_takes_its_place_in_a_stack() {
    let mtm = objc2_foundation::MainThreadMarker::new().expect("tests run on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let bloom = perry_ui_bloomview_create(120.0, 80.0);
    let stack = vstack::create(0.0);
    add_child(stack, bloom);
    let size = get_widget(stack).unwrap().fittingSize();
    assert_eq!((size.width, size.height), (120.0, 80.0));
    let view = get_widget(bloom).unwrap();
    assert!(view.acceptsFirstResponder());
    assert_eq!(
        perry_ui_bloomview_get_hwnd(bloom),
        Retained::as_ptr(&view) as i64
    );
    assert_eq!(perry_ui_bloomview_get_hwnd(i64::MAX), 0);
}
