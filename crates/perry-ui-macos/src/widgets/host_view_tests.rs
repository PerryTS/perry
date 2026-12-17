use super::*;
use objc2_app_kit::NSApplication;
use perry_ui_apple::widgets::{
    perry_ui_adbanner_create, perry_ui_bloomview_create, perry_ui_bloomview_get_hwnd,
};

/// A view without content only has a size in a stack if something gives it one.
#[test]
fn a_view_without_content_takes_its_place_in_a_stack() {
    let mtm = objc2_foundation::MainThreadMarker::new().expect("tests run on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let key = perry_ffi::alloc_string("medium-rectangle").as_raw() as i64;
    let bloom = perry_ui_bloomview_create(120.0, 80.0);
    for (child, width, height) in [
        (bloom, 120.0, 80.0),
        (perry_ui_adbanner_create(0, key), 300.0, 250.0),
    ] {
        let stack = vstack::create(0.0);
        add_child(stack, child);
        let size = get_widget(stack).unwrap().fittingSize();
        assert_eq!((size.width, size.height), (width, height));
    }
    let view = get_widget(bloom).unwrap();
    assert!(view.acceptsFirstResponder());
    assert_eq!(
        perry_ui_bloomview_get_hwnd(bloom),
        Retained::as_ptr(&view) as i64
    );
    assert_eq!(perry_ui_bloomview_get_hwnd(i64::MAX), 0);
}
