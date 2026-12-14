use super::*;
use objc2::rc::{autoreleasepool, Weak};
use objc2_app_kit::NSApplication;
use objc2_foundation::MainThreadMarker;
use perry_runtime as _;
use perry_ui::reactive::owner;

#[test]
fn a_widget_dies_with_its_owner_after_the_pool_drains() {
    let mtm = MainThreadMarker::new().expect("panic-abort tests run on the process main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let parent = vstack::create(0.0);
    let kept = spacer::create();
    let row = owner::create(None);
    // Pools around setup too: AppKit factories leave autoreleased references.
    let (child, weak) = autoreleasepool(|_| {
        let child = owner::with_owner(row, spacer::create);
        add_child(parent, child);
        (
            child,
            Weak::from_retained(&get_widget(child).expect("registered")),
        )
    });

    autoreleasepool(|_| {
        remove_child(parent, child);
        owner::dispose(row);
        assert!(
            get_widget(child).is_none(),
            "a released handle reaches nothing"
        );
        assert!(
            weak.load().is_some(),
            "the view outlives the event that released it"
        );
    });
    assert!(
        weak.load().is_none(),
        "the view is deallocated once the pool drains"
    );

    let next = spacer::create();
    assert_ne!(next, child, "a reused slot gets a new handle");
    assert!(get_widget(child).is_none());
    assert!(get_widget(next).is_some());
    assert!(
        get_widget(kept).is_some(),
        "top-level widgets are never released"
    );
}
