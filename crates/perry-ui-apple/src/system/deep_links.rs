//! Deep links (issue #583): the handler of `appOnOpenUrl` and the launch URL. The
//! delegates of each backend extract the URLs and feed them in.

use std::cell::RefCell;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::NSString;
use perry_ffi::TransientRootScope;

use crate::ffi::{
    js_nanbox_get_pointer, js_promise_run_microtasks, js_run_stdlib_pump, js_string, runtime_string,
};

unsafe extern "C" {
    fn js_closure_call2(closure: *const u8, this: perry_ffi::JsThis, arg0: f64, arg1: f64) -> f64;
}

/// Whether the URL launched the app or reached it while it ran.
#[derive(Clone, Copy, PartialEq)]
pub enum Source {
    ColdStart,
    Foreground,
}

thread_local! {
    static HANDLER: RefCell<Option<f64>> = const { RefCell::new(None) };
    /// A launch URL that arrived before the program set its handler.
    static PENDING_COLD_START: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The latest URL, for `appGetLaunchUrl()`.
    static LAUNCH_URL: RefCell<String> = const { RefCell::new(String::new()) };
}

pub(super) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    HANDLER.with(|slot| {
        if let Some(handler) = slot.borrow_mut().as_mut() {
            visitor.visit_nanbox_f64_slot(handler);
        }
    });
}

unsafe fn invoke_handler(url: &str, source: Source) {
    js_run_stdlib_pump();
    js_promise_run_microtasks();
    let Some(handler) = HANDLER.with(|h| *h.borrow()) else {
        return;
    };
    let scope = TransientRootScope::enter();
    let handler = scope.root_nanbox(handler);
    let url = scope.root_nanbox(js_string(url));
    let source = js_string(match source {
        Source::ColdStart => "cold-start",
        Source::Foreground => "foreground",
    });
    let ptr = js_nanbox_get_pointer(handler.get()) as *const u8;
    if !ptr.is_null() {
        js_closure_call2(ptr, perry_ffi::JsThis::UNDEFINED, url.get(), source);
    }
}

/// Deliver a URL to the handler. Without one, a launch URL waits for it and any
/// other is dropped: only `appGetLaunchUrl()` still sees it.
pub fn dispatch(url: &str, source: Source) {
    LAUNCH_URL.with(|u| *u.borrow_mut() = url.to_string());
    if HANDLER.with(|h| h.borrow().is_some()) {
        unsafe { invoke_handler(url, source) };
    } else if source == Source::ColdStart {
        PENDING_COLD_START.with(|p| *p.borrow_mut() = Some(url.to_string()));
    }
}

/// [`dispatch`] an `NSURL`, if it is one and has an absolute string.
pub unsafe fn dispatch_nsurl(url: *const AnyObject, source: Source) {
    if url.is_null() {
        return;
    }
    let absolute: Option<Retained<NSString>> = msg_send![url, absoluteString];
    let absolute = absolute.map_or(String::new(), |s| s.to_string());
    if !absolute.is_empty() {
        dispatch(&absolute, source);
    }
}

/// Replace the handler and hand it the launch URL it missed.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_on_open_url(callback: f64) {
    HANDLER.with(|h| *h.borrow_mut() = Some(callback));
    if let Some(url) = PENDING_COLD_START.with(|p| p.borrow_mut().take()) {
        unsafe { invoke_handler(&url, Source::ColdStart) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_get_launch_url() -> i64 {
    runtime_string(&LAUNCH_URL.with(|u| u.borrow().clone()))
}
