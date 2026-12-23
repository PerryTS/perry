//! Which rows a `LazyVStack` in a real window renders, and when it asks for more.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplication, NSBackingStoreType, NSScrollView, NSWindow};
    use objc2_app_kit::{NSView, NSWindowStyleMask};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{MainThreadMarker, NSDate, NSRunLoop};
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_runtime::value::JSValue;
    use perry_ui::reactive::owner;
    use perry_ui_macos::widgets::{self, lazyvstack, spacer};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;

    thread_local! {
        static LIVE: RefCell<BTreeSet<i64>> = const { RefCell::new(BTreeSet::new()) };
        static ENDS: Cell<u32> = const { Cell::new(0) };
    }
    extern "C" fn row(_: *const ClosureHeader, _: JsThis, index: f64) -> f64 {
        let index = index as i64;
        LIVE.with_borrow_mut(|live| live.insert(index));
        owner::on_cleanup(move || {
            LIVE.with_borrow_mut(|live| live.remove(&index));
        });
        let widget = spacer::create() as *const u8;
        f64::from_bits(JSValue::pointer(widget).bits())
    }
    extern "C" fn end(_: *const ClosureHeader, _: JsThis) -> f64 {
        ENDS.set(ENDS.get() + 1);
        0.0
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_lazy_list: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let closure = |info| {
        let closure = js_closure_alloc(info, 0);
        f64::from_bits(JSValue::pointer(closure.cast()).bits())
    };
    let turn = || {
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.1));
    };

    let list = lazyvstack::create(1000, closure(perry_runtime::fn_info!(row, 1)));
    for _ in 0..2 {
        let callback = closure(perry_runtime::fn_info!(end, 0));
        lazyvstack::set_scroll_end_callback(list, callback, 3);
    }
    lazyvstack::set_row_height(list, 20.0);
    let view = widgets::get_widget(list).unwrap();
    let scroll = unsafe { Retained::cast_unchecked::<NSScrollView>(view.clone()) };
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(200.0, 200.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setContentView(Some(&view));
    let show = || {
        window.layoutIfNeeded();
        window.displayIfNeeded();
        turn();
    };
    show();
    let table: Retained<NSView> = scroll.documentView().unwrap();
    let bottom = |row: i64| -> f64 {
        let rect: CGRect = unsafe { msg_send![&*table, rectOfRow: row] };
        rect.origin.y + rect.size.height
    };
    let height: f64 = unsafe { msg_send![&*table, rowHeight] };
    assert_eq!(height, 20.0);
    let live = LIVE.with_borrow(|live| live.clone());
    assert!(live.contains(&0) && live.len() < 100, "rendered {live:?}");
    assert_eq!(ENDS.get(), 0);

    scroll
        .contentView()
        .scrollToPoint(CGPoint::new(0.0, bottom(999) - 200.0));
    scroll.reflectScrolledClipView(&scroll.contentView());
    show();
    let live = LIVE.with_borrow(|live| live.clone());
    assert!(
        live.contains(&999) && !live.contains(&0) && live.len() < 100,
        "rendered {live:?}"
    );
    assert_eq!(ENDS.get(), 1, "the last callback, once");

    // A list shorter than its window asks again each time it grows.
    lazyvstack::update_count(list, 2);
    show();
    assert_eq!(ENDS.get(), 1);
    for (count, ends) in [(3, 2), (4, 3), (4, 3)] {
        lazyvstack::update_count(list, count);
        show();
        assert_eq!(ENDS.get(), ends, "at {count} rows");
    }
    LIVE.with_borrow(|live| assert!(live.iter().eq(&[0, 1, 2, 3]), "rendered {live:?}"));
    println!("PASS native lazy list");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
