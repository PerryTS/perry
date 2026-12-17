//! What a scroll of real views tells the program.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_app_kit::{NSApplication, NSScrollView, NSView};
    use objc2_core_foundation::{CGPoint, CGSize};
    use objc2_foundation::{MainThreadMarker, NSDate, NSRunLoop, NSString};
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_ui_macos::widgets::{self, image_gallery, scrollview};
    use std::cell::{Cell, RefCell};

    thread_local! {
        static PAGES: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
        /// The gallery whose next page is refused.
        static GO_BACK: Cell<Option<i64>> = const { Cell::new(None) };
        static ENDS: Cell<u32> = const { Cell::new(0) };
    }
    extern "C" fn page(_: *const ClosureHeader, _: JsThis, index: f64) -> f64 {
        PAGES.with_borrow_mut(|pages| pages.push(index));
        if let Some(gallery) = GO_BACK.take() {
            image_gallery::set_index(gallery, 0);
        }
        0.0
    }
    extern "C" fn end(_: *const ClosureHeader, _: JsThis) -> f64 {
        ENDS.set(ENDS.get() + 1);
        0.0
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_scroll: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let closure = |info| {
        let closure = js_closure_alloc(info, 0);
        f64::from_bits(perry_runtime::value::JSValue::pointer(closure.cast()).bits())
    };
    let scroll_view = |handle| unsafe {
        Retained::cast_unchecked::<NSScrollView>(widgets::get_widget(handle).unwrap())
    };

    let gallery = image_gallery::create(closure(perry_runtime::fn_info!(page, 1)));
    let empty = perry_runtime::string::js_string_from_bytes(b"".as_ptr(), 0);
    for _ in 0..3 {
        image_gallery::add_image(gallery, empty.cast(), empty.cast());
    }
    let view = scroll_view(gallery);
    view.setFrameSize(CGSize::new(320.0, 320.0));
    view.layoutSubtreeIfNeeded();

    image_gallery::set_index(gallery, 2);
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.5));
    image_gallery::set_index(gallery, 2);
    image_gallery::set_index(gallery, 3);
    assert_eq!(
        PAGES.take(),
        [2.0],
        "a jump reports the page it ends on, once"
    );

    view.contentView().setBoundsOrigin(CGPoint::new(320.0, 0.0));
    let name = NSString::from_str("NSScrollViewDidLiveScrollNotification");
    unsafe {
        let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
        let _: () = msg_send![&*center, postNotificationName: &*name, object: &*view];
    }
    assert_eq!(PAGES.take(), [1.0], "the user turned a page");

    GO_BACK.set(Some(gallery));
    image_gallery::set_index(gallery, 2);
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.5));
    assert_eq!(PAGES.take(), [2.0, 0.0]);
    assert_eq!(
        view.contentView().bounds().origin.x,
        0.0,
        "the last page stays"
    );

    let scroll = scrollview::create();
    for _ in 0..2 {
        let callback = closure(perry_runtime::fn_info!(end, 0));
        scrollview::set_scroll_end_callback(scroll, callback, 50.0);
    }
    let view = scroll_view(scroll);
    view.setFrameSize(CGSize::new(100.0, 100.0));
    let document = NSView::new(mtm);
    document.setFrameSize(CGSize::new(100.0, 1000.0));
    view.setDocumentView(Some(&document));
    ENDS.set(0);
    for (y, ends) in [(800.0, 0), (850.0, 1), (900.0, 1), (0.0, 1), (900.0, 2)] {
        view.contentView().setBoundsOrigin(CGPoint::new(0.0, y));
        assert_eq!(ENDS.get(), ends, "at {y}");
    }
    println!("PASS native scroll");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
