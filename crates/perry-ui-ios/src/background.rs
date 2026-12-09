//! Background tasks (issue #538) — BGTaskScheduler-backed UIKit implementation,
//! compiled into the iOS, tvOS and visionOS crates. On tvOS "background" only
//! means another app has focus: there is no locked-device refresh.
//!
//! BGTaskScheduler enforces a "register all handlers during launch" contract:
//! `register(forTaskWithIdentifier:using:launchHandler:)` must be invoked
//! BEFORE `application:didFinishLaunchingWithOptions:` returns. Perry's
//! `registerTask` is callable any time, so we keep a per-process registry
//! and flush it from `PerryAppDelegate.did_finish_launching` via
//! [`flush_pending_registrations`]. visionOS is SwiftUI-hosted and has no such
//! delegate: it flushes from `app_run` before the host enters UIApplicationMain.
//!
//! Identifiers MUST also appear in the bundle's
//! `BGTaskSchedulerPermittedIdentifiers` Info.plist array — the OS rejects
//! unregistered identifiers at submit time.

use objc2::class;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::collections::HashMap;

unsafe extern "C" {
    fn js_run_stdlib_pump();
    fn js_promise_run_microtasks() -> i32;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    fn js_value_is_promise(value: f64) -> i32;
}

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

thread_local! {
    /// identifier → NaN-boxed handler closure. Populated from `register_task`,
    /// drained in `flush_pending_registrations` after launch.
    static HANDLERS: RefCell<HashMap<String, f64>> = RefCell::new(HashMap::new());
    /// Whether `flush_pending_registrations` has run. Once true, any new
    /// `register_task` call is too late for BGTaskScheduler — we still store
    /// the handler (so the user's closure stays alive and reachable for
    /// resubmissions) and best-effort register on the spot.
    static LAUNCH_COMPLETED: RefCell<bool> = const { RefCell::new(false) };
    /// Keep-alive table for the launchHandler blocks we hand to BGTaskScheduler.
    /// `RcBlock` would otherwise drop the moment the local goes out of scope,
    /// leaving the scheduler with a dangling pointer.
    static REGISTERED_BLOCKS: RefCell<Vec<block2::RcBlock<dyn Fn(*mut AnyObject)>>> =
        const { RefCell::new(Vec::new()) };
}

pub(crate) fn scan_background_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    HANDLERS.with(|handlers| {
        for handler in handlers.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(handler);
        }
    });
}

use perry_ffi::copy_string_from_raw as str_from_header;

fn boolean_truthy(v: f64) -> bool {
    let bits = v.to_bits();
    if bits == TAG_TRUE {
        return true;
    }
    if bits == TAG_FALSE || bits == TAG_UNDEFINED {
        return false;
    }
    v != 0.0 && !v.is_nan()
}

unsafe fn invoke_handler(handler: f64, task: *mut AnyObject) {
    if handler.to_bits() == TAG_UNDEFINED {
        let _: () = msg_send![task, setTaskCompletedWithSuccess: true];
        return;
    }
    js_run_stdlib_pump();
    js_promise_run_microtasks();
    let ptr = js_nanbox_get_pointer(handler) as *const u8;
    let result = js_closure_call0(ptr, perry_ffi::JsThis::UNDEFINED);
    js_promise_run_microtasks();

    // If the handler returned a Promise, we'd ideally tie completion to its
    // resolution. For v1, we synchronously drain microtasks (which cover
    // simple `await` chains) and signal success. A full integration with
    // the BGTask expirationHandler is a follow-up.
    let _ = js_value_is_promise(result);
    let _: () = msg_send![task, setTaskCompletedWithSuccess: true];
}

/// Store a handler for `identifier`. The actual `BGTaskScheduler.register`
/// call happens at launch time (see [`flush_pending_registrations`]).
pub fn register_task(identifier_ptr: *const u8, handler: f64) {
    let id = unsafe { str_from_header(identifier_ptr) };
    if id.is_empty() {
        return;
    }
    HANDLERS.with(|h| {
        h.borrow_mut().insert(id.clone(), handler);
    });
    let already_launched = LAUNCH_COMPLETED.with(|b| *b.borrow());
    if already_launched {
        unsafe {
            register_one(&id);
        }
    }
}

/// Submit a `BGAppRefreshTaskRequest` or `BGProcessingTaskRequest`.
pub fn schedule(
    identifier_ptr: *const u8,
    kind_ptr: *const u8,
    earliest_start_ms: f64,
    requires_network: f64,
    requires_charging: f64,
) {
    let id = unsafe { str_from_header(identifier_ptr) };
    if id.is_empty() {
        return;
    }
    let kind = unsafe { str_from_header(kind_ptr) };
    let req_net = boolean_truthy(requires_network);
    let req_charge = boolean_truthy(requires_charging);

    unsafe {
        let scheduler_cls = match AnyClass::get(c"BGTaskScheduler") {
            Some(c) => c,
            None => return,
        };
        let scheduler: *mut AnyObject = msg_send![scheduler_cls, sharedScheduler];

        let request_cls_name = if kind == "processing" {
            c"BGProcessingTaskRequest"
        } else {
            c"BGAppRefreshTaskRequest"
        };
        let request_cls = match AnyClass::get(request_cls_name) {
            Some(c) => c,
            None => return,
        };

        let id_ns: Retained<NSString> = NSString::from_str(&id);
        let request_alloc: *mut AnyObject = msg_send![request_cls, alloc];
        let request: *mut AnyObject = msg_send![request_alloc, initWithIdentifier: &*id_ns];

        if earliest_start_ms > 0.0 && earliest_start_ms.is_finite() {
            let secs = earliest_start_ms / 1000.0;
            let date: *mut AnyObject =
                msg_send![class!(NSDate), dateWithTimeIntervalSince1970: secs];
            let _: () = msg_send![request, setEarliestBeginDate: date];
        }

        if kind == "processing" {
            let _: () = msg_send![request, setRequiresNetworkConnectivity: req_net];
            let _: () = msg_send![request, setRequiresExternalPower: req_charge];
        }

        let mut error: *mut AnyObject = std::ptr::null_mut();
        let _ok: bool = msg_send![scheduler, submitTaskRequest: request, error: &mut error];
    }
}

/// Cancel a previously scheduled request by identifier.
pub fn cancel(identifier_ptr: *const u8) {
    let id = unsafe { str_from_header(identifier_ptr) };
    if id.is_empty() {
        return;
    }
    unsafe {
        let scheduler_cls = match AnyClass::get(c"BGTaskScheduler") {
            Some(c) => c,
            None => return,
        };
        let scheduler: *mut AnyObject = msg_send![scheduler_cls, sharedScheduler];
        let id_ns: Retained<NSString> = NSString::from_str(&id);
        let _: () = msg_send![scheduler, cancelTaskRequestWithIdentifier: &*id_ns];
    }
}

unsafe fn register_one(identifier: &str) {
    let scheduler_cls = match AnyClass::get(c"BGTaskScheduler") {
        Some(c) => c,
        None => return,
    };
    let scheduler: *mut AnyObject = msg_send![scheduler_cls, sharedScheduler];
    let id_ns: Retained<NSString> = NSString::from_str(identifier);
    let id_owned = identifier.to_string();
    let block = block2::RcBlock::new(move |task: *mut AnyObject| {
        let handler = HANDLERS.with(|h| h.borrow().get(&id_owned).copied());
        if let Some(h) = handler {
            unsafe {
                invoke_handler(h, task);
            }
        } else if !task.is_null() {
            unsafe {
                let _: () = msg_send![task, setTaskCompletedWithSuccess: false];
            }
        }
    });
    let _ok: bool = msg_send![
        scheduler,
        registerForTaskWithIdentifier: &*id_ns,
        usingQueue: std::ptr::null_mut::<AnyObject>(),
        launchHandler: &*block
    ];
    REGISTERED_BLOCKS.with(|t| {
        t.borrow_mut().push(block);
    });
}

/// Drain pending registrations into BGTaskScheduler. Called from
/// `PerryAppDelegate.application:didFinishLaunchingWithOptions:` so every
/// identifier known at that point is registered before the OS may
/// dispatch a wake-up.
pub fn flush_pending_registrations() {
    let identifiers: Vec<String> = HANDLERS.with(|h| h.borrow().keys().cloned().collect());
    for id in &identifiers {
        unsafe {
            register_one(id);
        }
    }
    LAUNCH_COMPLETED.with(|b| *b.borrow_mut() = true);
}
