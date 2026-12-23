//! When the pointer shows a rich tooltip, and where.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_app_kit::{NSApplication, NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{MainThreadMarker, NSDate, NSRunLoop};
    use perry_runtime as _; // links the runtime symbols
    use perry_ui::tooltip;
    use perry_ui_macos::widgets::{self, rich_tooltip, spacer};

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_rich_tooltip: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            CGRect::new(CGPoint::new(300.0, 300.0), CGSize::new(200.0, 100.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    let widget = spacer::create();
    let view = widgets::get_widget(widget).unwrap();
    window.setContentView(Some(&view));
    let panels = || -> Vec<CGRect> {
        let windows = app.windows();
        let panels = windows.iter().filter(|window| unsafe {
            let panel: bool = msg_send![&**window, isKindOfClass: class!(NSPanel)];
            panel && window.isVisible()
        });
        panels.map(|panel| panel.frame()).collect()
    };
    let wait = |seconds| {
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
    };

    let contents = [spacer::create(), spacer::create()];
    for content in contents {
        rich_tooltip::watch(widget, tooltip::set(widget, content, 50.0));
    }
    let areas: Retained<AnyObject> = unsafe { msg_send![&*view, trackingAreas] };
    let mine: Vec<Retained<AnyObject>> = unsafe {
        let count: usize = msg_send![&*areas, count];
        (0..count)
            .map(|i| -> Retained<AnyObject> {
                let area: Retained<AnyObject> = msg_send![&*areas, objectAtIndex: i];
                msg_send![&*area, owner]
            })
            .filter(|owner| owner.class().name() == c"PerryRichTooltip")
            .collect()
    };
    assert_eq!(mine.len(), 1, "a second tooltip replaces the first");
    // The tooltip does not read the event.
    let event: Retained<AnyObject> = unsafe { msg_send![class!(NSObject), new] };
    let pointer = |inside: bool| unsafe {
        if inside {
            let _: () = msg_send![&*mine[0], mouseEntered: &*event];
        } else {
            let _: () = msg_send![&*mine[0], mouseExited: &*event];
        }
    };

    pointer(true);
    pointer(false);
    wait(0.2);
    assert!(panels().is_empty(), "the pointer left before the delay");

    for _ in 0..2 {
        pointer(true);
        assert!(panels().is_empty(), "the delay is not over");
        wait(0.2);
        let shown = panels();
        assert_eq!(shown.len(), 1);
        let (panel, host) = (shown[0], window.contentRectForFrameRect(window.frame()));
        assert_eq!(panel.origin.x, host.origin.x);
        assert_eq!(panel.origin.y + panel.size.height, host.origin.y - 4.0);
        let content = widgets::get_widget(contents[1]).unwrap();
        assert!(content.window().is_some(), "the last content shows");
        pointer(false);
        assert!(panels().is_empty());
    }

    pointer(true);
    tooltip::set(widget, contents[0], 300.0);
    wait(0.2);
    assert!(panels().is_empty(), "the new tooltip has its own delay");
    wait(0.3);
    assert_eq!(panels().len(), 1);
    tooltip::set(widget, 0, 50.0);
    pointer(true);
    wait(0.2);
    assert!(
        panels().is_empty(),
        "a tooltip without content shows nothing"
    );
    println!("PASS native rich tooltip");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
