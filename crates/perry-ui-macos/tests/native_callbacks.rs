//! The callbacks of text widgets, tables and windows, from the events of real views.

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send, MainThreadOnly};
    use objc2_app_kit::{
        NSApplication, NSBackingStoreType, NSTextField, NSWindow, NSWindowStyleMask,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{MainThreadMarker, NSRange, NSString};
    use perry_ffi::JsThis;
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_ui_macos::widgets::{self, table, textarea, textfield};
    use perry_ui_macos::window;
    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }
    fn saw(what: &str, text: f64) {
        let text = perry_runtime::value::js_jsvalue_to_string(text);
        let text = unsafe { perry_ffi::copy_string_from_raw(text.cast::<u8>()) };
        SEEN.with_borrow_mut(|seen| seen.push(format!("{what} {text}")));
    }
    fn empty() -> *const u8 {
        perry_runtime::string::js_string_from_bytes(b"".as_ptr(), 0).cast()
    }
    // A program can build widgets inside a callback.
    extern "C" fn changed(_: *const ClosureHeader, _: JsThis, text: f64) -> f64 {
        saw("changed", text);
        textfield::create(empty(), 0.0);
        textarea::create(empty(), 0.0);
        0.0
    }
    extern "C" fn submitted(_: *const ClosureHeader, _: JsThis, text: f64) -> f64 {
        saw("submitted", text);
        0.0
    }
    extern "C" fn selected(_: *const ClosureHeader, _: JsThis, row: f64) -> f64 {
        saw("selected", row);
        0.0
    }
    extern "C" fn sorted(_: *const ClosureHeader, _: JsThis, column: f64, _: f64) -> f64 {
        saw("sorted", column);
        0.0
    }
    extern "C" fn focused(_: *const ClosureHeader, _: JsThis) -> f64 {
        SEEN.with_borrow_mut(|seen| seen.push("focused".into()));
        0.0
    }
    extern "C" fn blurred(_: *const ClosureHeader, _: JsThis) -> f64 {
        SEEN.with_borrow_mut(|seen| seen.push("blurred".into()));
        0.0
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_callbacks: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let closure = |info| {
        let closure = js_closure_alloc(info, 0);
        f64::from_bits(perry_runtime::value::JSValue::pointer(closure.cast()).bits())
    };
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(320.0, 80.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::Buffered,
            false,
        )
    };

    let field = textfield::create(empty(), closure(perry_runtime::fn_info!(changed, 1)));
    textfield::set_on_submit(field, closure(perry_runtime::fn_info!(submitted, 1)));
    textfield::set_on_focus(field, closure(perry_runtime::fn_info!(focused, 0)));
    let view = widgets::get_widget(field).unwrap();
    window.setContentView(Some(&view));
    textfield::focus(field);
    assert_eq!(SEEN.take(), ["focused"]);

    let view = unsafe { Retained::cast_unchecked::<NSTextField>(view) };
    let type_text = |text: &str| unsafe {
        let editor = view.currentEditor().expect("the field has the keyboard");
        let range = NSRange::new(0, editor.string().length());
        let text = NSString::from_str(text);
        let _: () = msg_send![&*editor, insertText: &*text, replacementRange: range];
    };
    type_text("olé");
    assert_eq!(SEEN.take(), ["changed olé"]);
    window.makeFirstResponder(None);
    assert!(SEEN.take().is_empty(), "only Return submits");

    textfield::focus(field);
    type_text("two");
    unsafe {
        let editor = view.currentEditor().unwrap();
        let _: () = msg_send![&*editor, insertNewline: std::ptr::null::<AnyObject>()];
    }
    assert_eq!(
        SEEN.take()[..3],
        ["focused", "changed two", "submitted two"]
    );

    let area = textarea::create(empty(), closure(perry_runtime::fn_info!(changed, 1)));
    unsafe {
        let area = widgets::get_widget(area).unwrap();
        let text_view: Retained<AnyObject> = msg_send![&*area, documentView];
        let range = NSRange::new(0, 0);
        let text = NSString::from_str("a\nb");
        let _: () = msg_send![&*text_view, insertText: &*text, replacementRange: range];
    }
    assert_eq!(SEEN.take(), ["changed a\nb"]);

    let rows = table::create(5.0, 2.0, 0.0);
    table::set_on_row_select(rows, closure(perry_runtime::fn_info!(selected, 1)));
    table::set_on_sort_change(rows, closure(perry_runtime::fn_info!(sorted, 2)));
    table::set_allows_multiple_selection(rows, true);
    unsafe {
        let scroll = widgets::get_widget(rows).unwrap();
        let view: Retained<AnyObject> = msg_send![&*scroll, documentView];
        for (row, extend) in [(1usize, false), (3, true)] {
            let set: Retained<AnyObject> = msg_send![class!(NSIndexSet), indexSetWithIndex: row];
            let _: () = msg_send![&*view, selectRowIndexes: &*set, byExtendingSelection: extend];
        }
        assert_eq!(SEEN.take(), ["selected 1", "selected 3"]);
        assert_eq!(table::get_selected_rows_count(rows), 2);
        let selection = [0, 1, 2, -1].map(|n| table::get_selected_row_at(rows, n));
        assert_eq!(selection, [1, 3, -1, -1]);

        let columns: Retained<AnyObject> = msg_send![&*view, tableColumns];
        let column: Retained<AnyObject> = msg_send![&*columns, objectAtIndex: 1usize];
        let order: Retained<AnyObject> = msg_send![&*column, sortDescriptorPrototype];
        let orders: Retained<AnyObject> = msg_send![class!(NSArray), arrayWithObject: &*order];
        let _: () = msg_send![&*view, setSortDescriptors: &*orders];
    }
    assert_eq!(SEEN.take(), ["sorted 1"]);

    let other = window::create(std::ptr::null(), 100.0, 100.0);
    for _ in 0..2 {
        window::on_focus_lost(other, closure(perry_runtime::fn_info!(blurred, 0)));
    }
    let windows = NSApplication::sharedApplication(mtm).windows();
    let title = NSString::from_str("Window");
    let native = windows.iter().find(|window| window.title() == title);
    let name = NSString::from_str("NSWindowDidResignKeyNotification");
    unsafe {
        let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
        let native = native.expect("the window is listed");
        let _: () = msg_send![&*center, postNotificationName: &*name, object: &*native];
    }
    assert_eq!(
        SEEN.take(),
        ["blurred"],
        "the last callback replaces the first"
    );
    println!("PASS native callbacks");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
