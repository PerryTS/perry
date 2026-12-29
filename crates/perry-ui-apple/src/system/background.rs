//! Background tasks (issue #538) — BGTaskScheduler-backed UIKit implementation,
//! for iOS, tvOS and visionOS. On tvOS "background" only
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
use std::cell::{Cell, RefCell};

use super::background_tasks;

type LaunchHandler = block2::RcBlock<dyn Fn(*mut AnyObject)>;

thread_local! {
    /// Whether `flush_pending_registrations` has run. The scheduler wants its handlers before
    /// that, so a later `register_task` registers on the spot, which the system can refuse.
    static LAUNCH_COMPLETED: Cell<bool> = const { Cell::new(false) };
    /// Keep-alive table for the launchHandler blocks we hand to BGTaskScheduler.
    static REGISTERED_BLOCKS: RefCell<Vec<LaunchHandler>> =
        const { RefCell::new(Vec::new()) };
}

use perry_ffi::copy_string_from_raw as str_from_header;

/// Store a handler for `identifier`. The actual `BGTaskScheduler.register`
/// call happens at launch time (see [`flush_pending_registrations`]).
pub fn register_task(identifier_ptr: *const u8, handler: f64) {
    let id = unsafe { str_from_header(identifier_ptr) };
    if id.is_empty() {
        return;
    }
    background_tasks::register(id.clone(), handler);
    if LAUNCH_COMPLETED.get() {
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
    let req_net = perry_ui::js::truthy(requires_network);
    let req_charge = perry_ui::js::truthy(requires_charging);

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
        let done = background_tasks::run(&id_owned);
        if !task.is_null() {
            unsafe {
                let _: () = msg_send![task, setTaskCompletedWithSuccess: done];
            }
        }
    });
    let _ok: bool = msg_send![
        scheduler,
        registerForTaskWithIdentifier: &*id_ns,
        // The handlers belong to the main thread.
        usingQueue: crate::queue::main().cast::<AnyObject>(),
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
    for id in background_tasks::identifiers() {
        unsafe {
            register_one(&id);
        }
    }
    LAUNCH_COMPLETED.set(true);
}
