//! The events of the mouse reach the program for a real view in a real window.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::MainThreadOnly;
    use objc2_app_kit::{
        NSApplication, NSBackingStoreType, NSEvent, NSEventModifierFlags, NSEventType, NSWindow,
        NSWindowStyleMask,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::MainThreadMarker;
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_ui_macos::{pointer, widgets};
    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn hovered(_: *const ClosureHeader, _: JsThis, inside: f64) -> f64 {
        SEEN.with_borrow_mut(|seen| seen.push(format!("hover {}", perry_ui::js::truthy(inside))));
        0.0
    }
    extern "C" fn pressed(_: *const ClosureHeader, _: JsThis, event: f64) -> f64 {
        let object = (event.to_bits() & 0xFFFF_FFFF_FFFF) as *mut _;
        let field = |index| {
            f64::from_bits(perry_runtime::object::js_object_get_field(object, index).bits())
        };
        let seen = format!("press {} {} {}", field(0), field(1), field(2));
        SEEN.with_borrow_mut(|all| all.push(seen));
        0.0
    }
    let closure = |info| {
        let closure = js_closure_alloc(info, 0);
        f64::from_bits(perry_runtime::value::JSValue::pointer(closure.cast()).bits())
    };

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_pointer: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let frame = |x: f64, y: f64, width: f64, height: f64| {
        CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
    };
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame(0.0, 0.0, 200.0, 200.0),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };

    let widget = widgets::spacer::create();
    let button = widgets::button::create(std::ptr::null(), 0.0);
    let content = window.contentView().unwrap();
    for (handle, x) in [(widget, 20.0), (button, 120.0)] {
        let view = widgets::get_widget(handle).unwrap();
        view.setTranslatesAutoresizingMaskIntoConstraints(true);
        content.addSubview(&view);
        view.setFrame(frame(x, 20.0, 60.0, 40.0));
    }
    // Only hover: no widget listens to moves.
    pointer::set_on_hover(widget, closure(perry_runtime::fn_info!(hovered, 1)));
    assert!(window.acceptsMouseMovedEvents());
    pointer::set_on_mouse_down(widget, closure(perry_runtime::fn_info!(pressed, 1)));
    pointer::set_on_mouse_down(button, closure(perry_runtime::fn_info!(pressed, 1)));

    let send = |kind: NSEventType, x: f64, y: f64| {
        let event: Retained<NSEvent> =
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                CGPoint::new(x, y),
                NSEventModifierFlags::empty(),
                0.0,
                window.windowNumber(),
                None,
                0,
                1,
                0.0,
            )
            .unwrap();
        app.sendEvent(&event);
        SEEN.take()
    };
    assert_eq!(send(NSEventType::MouseMoved, 30.0, 30.0), ["hover true"]);
    assert!(send(NSEventType::MouseMoved, 31.0, 31.0).is_empty());
    assert_eq!(send(NSEventType::MouseMoved, 5.0, 5.0), ["hover false"]);
    // From the top left, in a plain view and in a button, whose own origin is at the top.
    let press = NSEventType::RightMouseDown;
    assert_eq!(send(press, 25.0, 50.0), ["press 5 10 2"]);
    assert_eq!(send(press, 125.0, 50.0), ["press 5 10 2"]);
    println!("PASS native pointer events");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
