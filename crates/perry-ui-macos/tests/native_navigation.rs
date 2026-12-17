//! Which page of a `NavStack` shows, through the functions that a program calls.

#[cfg(target_os = "macos")]
fn main() {
    use objc2_app_kit::{NSApplication, NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::MainThreadMarker;
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_macos::widgets::{self, spacer};
    use perry_ui_macos::{
        perry_ui_navstack_create, perry_ui_navstack_pop, perry_ui_navstack_push,
        perry_ui_set_widget_hidden, perry_ui_widget_add_child, perry_ui_widget_clear_children,
        perry_ui_widget_remove_child,
    };

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_navigation: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let size = CGSize::new(300.0, 200.0);
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            CGRect::new(CGPoint::new(300.0, 300.0), size),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };

    let stack = perry_ui_navstack_create();
    let view = widgets::get_widget(stack).unwrap();
    window.setContentView(Some(&view));
    let pages: [i64; 4] = std::array::from_fn(|_| spacer::create());
    let [route, other_route, details, more] = pages;
    let title = 0;
    let assert_shows = |page: i64| {
        window.layoutIfNeeded();
        for other in pages {
            let view = widgets::get_widget(other).unwrap();
            let shows = view.window().is_some() && !view.isHiddenOrHasHiddenAncestor();
            assert_eq!(shows, other == page, "page {other} of {pages:?}");
            if shows {
                assert_eq!(view.frame().size, size, "a page fills the stack");
            }
        }
    };

    perry_ui_widget_add_child(stack, route);
    perry_ui_widget_add_child(stack, other_route);
    perry_ui_set_widget_hidden(other_route, 1);
    assert_shows(route);
    perry_ui_navstack_push(stack, details, title);
    assert_shows(details);
    perry_ui_navstack_push(stack, more, title);
    assert_shows(more);
    perry_ui_navstack_pop(stack);
    assert_shows(details);
    perry_ui_navstack_pop(stack);
    assert_shows(route);
    perry_ui_navstack_pop(stack);
    assert_shows(route);
    perry_ui_navstack_push(stack, details, title);
    assert_shows(details);
    perry_ui_widget_remove_child(stack, details);
    assert_shows(route);
    perry_ui_navstack_push(stack, details, title);
    assert_shows(details);
    perry_ui_widget_clear_children(stack);
    perry_ui_widget_add_child(stack, more);
    assert_shows(more);
    println!("PASS native navigation");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
