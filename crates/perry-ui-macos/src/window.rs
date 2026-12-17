//! The windows a program opens beside the main one, which `app` owns.

use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{MainThreadMarker, NSString};
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::callback::Callback;
use perry_ui_apple::callbacks::action::on_notification;
use std::cell::RefCell;

thread_local! {
    static WINDOWS: RefCell<Vec<WindowEntry>> = const { RefCell::new(Vec::new()) };
}

struct WindowEntry {
    window: Retained<NSWindow>,
    on_focus_lost: Option<Callback>,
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

/// `None` when `window_handle` is not a window.
pub(crate) fn get(window_handle: i64) -> Option<Retained<NSWindow>> {
    WINDOWS.with_borrow(|windows| Some(window_entry(windows, window_handle)?.window.clone()))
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
            windows.push(WindowEntry {
                window,
                on_focus_lost: None,
            });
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
    if window_handle == 0 {
        if let Some(window) = crate::app::main_window() {
            resize(&window, width, height, false);
        }
        return;
    }
    WINDOWS.with_borrow(|windows| {
        if let Some(entry) = window_entry(windows, window_handle) {
            resize(&entry.window, width, height, true);
        }
    });
}

/// The top left corner stays, although the origin of a window is at its bottom.
pub(crate) fn resize(window: &NSWindow, width: f64, height: f64, animate: bool) {
    let mut frame = window.frame();
    frame.origin.y += frame.size.height - height;
    frame.size = CGSize::new(width, height);
    window.setFrame_display_animate(frame, true, animate);
}

/// Call `callback` when the window loses focus, in place of an earlier one.
pub extern "C" fn on_focus_lost(window_handle: i64, callback: f64) {
    let Some(index) = perry_ui::window::index(window_handle) else {
        return;
    };
    let first = WINDOWS.with_borrow_mut(|windows| {
        let entry = windows.get_mut(index)?;
        let earlier = entry.on_focus_lost.replace(Callback::new(callback));
        earlier.is_none().then(|| entry.window.clone())
    });
    if let Some(window) = first {
        on_notification(&window, "NSWindowDidResignKeyNotification", move |_| {
            let callback = WINDOWS.with_borrow(|windows| windows[index].on_focus_lost.clone());
            if let Some(callback) = callback {
                callback.run();
            }
        });
    }
}
