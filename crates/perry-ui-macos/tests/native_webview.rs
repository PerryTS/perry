//! Where a page may go, and what the program hears about it, with a real web view.

#[cfg(target_os = "macos")]
#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "macos")]
fn main() {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{MainThreadMarker, NSDate, NSRunLoop, NSString};
    use perry_runtime::array::{js_array_alloc, js_array_push_f64};
    use perry_runtime::closure::{js_closure_alloc, ClosureHeader};
    use perry_runtime::JSValue;
    use perry_ui_apple::widgets::{
        perry_ui_webview_create, perry_ui_webview_load_url, perry_ui_webview_set_allowed_domains,
        perry_ui_webview_set_on_error, perry_ui_webview_set_on_loaded,
        perry_ui_webview_set_on_should_navigate,
    };
    use perry_ui_macos::widgets;
    use std::cell::{Cell, RefCell};
    use std::time::{Duration, Instant};

    thread_local! {
        static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static REFUSE: Cell<bool> = const { Cell::new(false) };
    }
    fn record(event: &str, text: f64) {
        let text = JSValue::from_bits(text.to_bits()).as_string_ptr();
        let text = unsafe { perry_ffi::copy_string_from_raw(text as *const u8) };
        EVENTS.with_borrow_mut(|events| events.push(format!("{event} {text}")));
    }
    extern "C" fn asks(_: *const ClosureHeader, _: perry_ffi::JsThis, url: f64) -> f64 {
        record("asks", url);
        f64::from_bits(JSValue::bool(!REFUSE.get()).bits())
    }
    extern "C" fn loaded(_: *const ClosureHeader, _: perry_ffi::JsThis, url: f64) -> f64 {
        record("loaded", url);
        0.0
    }
    extern "C" fn failed(_: *const ClosureHeader, _: perry_ffi::JsThis, _: f64, text: f64) -> f64 {
        record("failed", text);
        0.0
    }

    if std::env::args().any(|arg| arg == "--list") {
        println!("native_webview: test");
        return;
    }
    let mtm = MainThreadMarker::new().expect("native widget test runs on the main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let closure = |info| {
        let closure = js_closure_alloc(info, 0);
        f64::from_bits(JSValue::pointer(closure.cast()).bits())
    };
    let string = |text: &str| perry_ffi::alloc_string(text).as_raw() as i64;
    let events_until = |last: &str| {
        let start = Instant::now();
        while !EVENTS.with_borrow(|events| events.iter().any(|event| event.starts_with(last))) {
            let waited = start.elapsed();
            assert!(
                waited < Duration::from_secs(20),
                "no {last:?}: {:?}",
                EVENTS.take()
            );
            NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.02));
        }
        EVENTS.take()
    };

    const FIRST: &str = "data:text/html,first";
    const SECOND: &str = "data:text/html,second";
    const CLOSED_PORT: &str = "http://127.0.0.1:1/";
    let view = perry_ui_webview_create(string(FIRST), 300.0, 200.0, 1.0);
    perry_ui_webview_set_on_should_navigate(view, closure(perry_runtime::fn_info!(asks, 1)));
    perry_ui_webview_set_on_loaded(view, closure(perry_runtime::fn_info!(loaded, 1)));
    perry_ui_webview_set_on_error(view, closure(perry_runtime::fn_info!(failed, 2)));
    let asked_and_loaded = |url: &str| [format!("asks {url}"), format!("loaded {url}")];
    assert_eq!(events_until("loaded"), asked_and_loaded(FIRST));

    REFUSE.set(true);
    perry_ui_webview_load_url(view, string(SECOND));
    assert_eq!(events_until("asks"), [format!("asks {SECOND}")]);
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.5));
    let web_view = widgets::get_widget(view).unwrap();
    let shown: Retained<NSString> = unsafe {
        let url: Retained<AnyObject> = msg_send![&*web_view, URL];
        msg_send![&*url, absoluteString]
    };
    assert_eq!((shown.to_string().as_str(), EVENTS.take()), (FIRST, vec![]));
    REFUSE.set(false);
    perry_ui_webview_load_url(view, string(CLOSED_PORT));
    let events = events_until(&format!("asks {CLOSED_PORT}"));
    assert!(
        events.iter().all(|event| !event.starts_with("loaded")),
        "{events:?}"
    );
    if !events.iter().any(|event| event.starts_with("failed")) {
        events_until("failed");
    }

    let host = JSValue::string_ptr(string("example.com") as *mut _);
    let hosts = js_array_push_f64(js_array_alloc(1), f64::from_bits(host.bits()));
    perry_ui_webview_set_allowed_domains(view, hosts as i64);
    perry_ui_webview_load_url(view, string(CLOSED_PORT));
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.5));
    let events = EVENTS.take();
    assert!(events.is_empty(), "the host is not in the list: {events:?}");
    println!("PASS native web view");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
