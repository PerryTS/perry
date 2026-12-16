//! The windows a program opens beside the main one, which `app` owns.

use crate::app::APPS;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ffi::copy_string_from_raw as str_from_header;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static WINDOWS: RefCell<Vec<WindowEntry>> = const { RefCell::new(Vec::new()) };
    static WINDOW_FOCUS_LOST_CBS: RefCell<HashMap<i64, f64>> = RefCell::new(HashMap::new());
}

struct WindowEntry {
    window: Retained<NSWindow>,
}

static WINDOW_OPS: perry_ui::window::WindowOps = perry_ui::window::WindowOps {
    set_body,
    show,
    hide,
    close,
    set_size,
    on_focus_lost,
};

fn window_entry(windows: &[WindowEntry], window_handle: i64) -> Option<&WindowEntry> {
    windows.get(perry_ui::window::index(window_handle)?)
}

/// The window server's number of the first window, if a program opened one.
pub(crate) fn first_window_number() -> Option<isize> {
    WINDOWS.with(|w| w.borrow().first().map(|entry| entry.window.windowNumber()))
}

/// Create a new window. Returns its handle.
pub fn create(title_ptr: *const u8, width: f64, height: f64) -> i64 {
    let title = if title_ptr.is_null() {
        "Window".to_owned()
    } else {
        unsafe { str_from_header(title_ptr) }
    };
    let w = if width > 0.0 { width } else { 400.0 };
    let h = if height > 0.0 { height } else { 300.0 };

    let mtm = MainThreadMarker::new().expect("perry/ui must run on the main thread");

    unsafe {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;

        let frame = CGRect::new(CGPoint::new(200.0, 200.0), CGSize::new(w, h));

        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );

        let ns_title = NSString::from_str(&title);
        window.setTitle(&ns_title);

        WINDOWS.with(|w| {
            let mut windows = w.borrow_mut();
            windows.push(WindowEntry { window });
        });
        perry_ui::window::next_id(&WINDOW_OPS)
    }
}

/// Set the root widget of a window.
pub extern "C" fn set_body(window_handle: i64, widget_handle: i64) {
    WINDOWS.with(|w| {
        let windows = w.borrow();
        if let Some(entry) = window_entry(&windows, window_handle) {
            if let Some(view) = crate::widgets::get_widget(widget_handle) {
                entry.window.setContentView(Some(&view));
            }
        }
    });
}

/// Show a window (make key and order front).
pub extern "C" fn show(window_handle: i64) {
    WINDOWS.with(|w| {
        let windows = w.borrow();
        if let Some(entry) = window_entry(&windows, window_handle) {
            entry.window.center();
            crate::pointer::follow_moves(&entry.window);
            entry.window.makeKeyAndOrderFront(None);
        }
    });
}

/// Close a window.
pub extern "C" fn close(window_handle: i64) {
    WINDOWS.with(|w| {
        let windows = w.borrow();
        if let Some(entry) = window_entry(&windows, window_handle) {
            entry.window.close();
        }
    });
}

/// Hide a window without destroying it.
pub extern "C" fn hide(window_handle: i64) {
    WINDOWS.with(|w| {
        let windows = w.borrow();
        if let Some(entry) = window_entry(&windows, window_handle) {
            entry.window.orderOut(None);
        }
    });
}

/// Set window size. handle=0 targets the main app window.
pub extern "C" fn set_size(window_handle: i64, width: f64, height: f64) {
    // Handle 0 = main app window
    if window_handle == 0 {
        APPS.with(|a| {
            let apps = a.borrow();
            if !apps.is_empty() {
                let window = &apps[0].window;
                unsafe {
                    let frame: CGRect = objc2::msg_send![window, frame];
                    // Keep top-left anchored: adjust origin.y by height difference
                    let dy = frame.size.height - height;
                    let new_frame = CGRect::new(
                        CGPoint::new(frame.origin.x, frame.origin.y + dy),
                        CGSize::new(width, height),
                    );
                    let _: () =
                        objc2::msg_send![window, setFrame: new_frame, display: true, animate: false];
                }
            }
        });
        return;
    }
    WINDOWS.with(|w| {
        let windows = w.borrow();
        if let Some(entry) = window_entry(&windows, window_handle) {
            let window = &entry.window;
            unsafe {
                let frame: CGRect = objc2::msg_send![window, frame];
                let dy = frame.size.height - height;
                let new_frame = CGRect::new(
                    CGPoint::new(frame.origin.x, frame.origin.y + dy),
                    CGSize::new(width, height),
                );
                let _: () =
                    objc2::msg_send![window, setFrame: new_frame, display: true, animate: true];
            }
        }
    });
}

/// Register a callback for when the window loses focus.
pub extern "C" fn on_focus_lost(window_handle: i64, callback: f64) {
    unsafe extern "C" {
        fn js_nanbox_get_pointer(value: f64) -> i64;
        fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    }
    WINDOWS.with(|w| {
        let windows = w.borrow();
        if let Some(entry) = window_entry(&windows, window_handle) {
            let window = &entry.window;
            WINDOW_FOCUS_LOST_CBS.with(|cbs| {
                cbs.borrow_mut().insert(window_handle, callback);
            });
            unsafe {
                let center: Retained<AnyObject> =
                    objc2::msg_send![objc2::class!(NSNotificationCenter), defaultCenter];
                let name = NSString::from_str("NSWindowDidResignKeyNotification");
                let block = block2::RcBlock::new(move |_notif: *const AnyObject| {
                    let callback = WINDOW_FOCUS_LOST_CBS
                        .with(|callbacks| callbacks.borrow().get(&window_handle).copied());
                    if let Some(callback) = callback {
                        let ptr = js_nanbox_get_pointer(callback) as *const u8;
                        js_closure_call0(ptr, perry_ffi::JsThis::UNDEFINED);
                    }
                });
                let _: Retained<AnyObject> = objc2::msg_send![
                    &*center,
                    addObserverForName: &*name,
                    object: &**window,
                    queue: std::ptr::null::<AnyObject>(),
                    usingBlock: &*block
                ];
                std::mem::forget(block);
            }
        }
    });
}

pub(crate) fn scan_macos_window_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    WINDOW_FOCUS_LOST_CBS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}
