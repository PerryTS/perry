//! Toasts over the window, one at a time, also those that come before the window.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::{class, msg_send};
    use objc2_app_kit::{
        NSApplication, NSBackingStoreType, NSTextField, NSView, NSWindow, NSWindowStyleMask,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{MainThreadMarker, NSDate, NSRunLoop};
    use perry_runtime as _; // links the runtime symbols
    use perry_ui_macos::widgets::toast;

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_toast: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let shown = || -> Vec<(String, CGRect, f64)> {
        let windows = app.windows();
        let panels = windows.iter().filter(|window| unsafe {
            let panel: bool = msg_send![&**window, isKindOfClass: class!(NSPanel)];
            panel && window.isVisible()
        });
        panels
            .map(|panel| {
                let body: Retained<NSView> = panel.contentView().unwrap();
                let label = body.subviews().firstObject().unwrap();
                let label = label.downcast::<NSTextField>().unwrap();
                body.layoutSubtreeIfNeeded();
                let (inside, around) = (label.frame(), body.bounds());
                let center = |r: CGRect| r.origin.x + r.size.width / 2.0;
                assert!((center(inside) - center(around)).abs() <= 1.0);
                let text = label.stringValue().to_string();
                (text, panel.frame(), panel.alphaValue())
            })
            .collect()
    };
    let wait = |seconds| {
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
    };

    toast::show("first".to_owned());
    toast::show("second".to_owned());
    assert!(shown().is_empty(), "the window is not there yet");
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            CGRect::new(CGPoint::new(300.0, 300.0), CGSize::new(500.0, 200.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.orderFront(None);

    let wait_for = |text: &str| {
        for _ in 0..200 {
            wait(0.05);
            match shown().as_slice() {
                [] if text.is_empty() => return,
                [(message, _, alpha)] if message == text && *alpha == 1.0 => return,
                _ => {}
            }
        }
        panic!("{text:?} does not show, but {:?}", shown());
    };
    for text in ["first", "second"] {
        wait_for(text);
        let frame = shown()[0].1;
        let over = window.frame();
        let center = over.origin.x + over.size.width / 2.0;
        assert_eq!(frame.origin.x + frame.size.width / 2.0, center);
        assert!(frame.origin.y + frame.size.height < over.origin.y + over.size.height);
    }
    wait_for("");
    println!("PASS native toast");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
