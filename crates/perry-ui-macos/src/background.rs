//! Background tasks (issue #538) — NSBackgroundActivityScheduler-backed
//! macOS implementation.
//!
//! macOS uses `NSBackgroundActivityScheduler` (Foundation, 10.10+) — a
//! different model from iOS's BGTaskScheduler. NSBackgroundActivityScheduler
//! schedules a block to run periodically (or once) when the system decides
//! conditions are favorable. The system can launch the app from suspend if
//! it has been registered as a `LaunchAgent` / `LaunchDaemon`, but for
//! ordinary GUI apps (Perry's typical case) the scheduler only fires while
//! the app is running.
//!
//! API mapping:
//! - `registerTask(id, handler)` — stores handler in registry.
//! - `schedule(id, kind, earliestStartMs, requiresNetwork, requiresCharging)`:
//!     · `kind == "appRefresh"` → one-shot scheduler, `interval = max(0,
//!        earliestStartMs - now) / 1000`, default 30 min if no earliest.
//!     · `kind == "processing"` → same scheduler with longer tolerance and
//!        `qualityOfService = .utility` (vs .background for appRefresh).
//!     · `requiresNetwork` → `scheduler.requiresNetworkConnectivity = ...`.
//!     · `requiresCharging` → no direct equivalent on NSBackgroundActivityScheduler;
//!        we set `qualityOfService = .background` so the OS prefers idle/charging
//!        windows when scheduling, but it's advisory.
//! - `cancel(id)` — calls `invalidate()` on the stored scheduler and drops it.

use objc2::class;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use perry_ui_apple::queue::{later_on_main, Carried};
use perry_ui_apple::system::background_tasks;

const NSBG_RESULT_FINISHED: i64 = 1;
const QOS_BACKGROUND: i64 = 9;
const QOS_UTILITY: i64 = 17;

thread_local! {
    /// identifier → the number of the schedule and its retained
    /// NSBackgroundActivityScheduler. Kept here so
    /// cancel can call `invalidate()` and so the scheduler outlives this
    /// function call (Foundation drops a non-retained scheduler immediately).
    static SCHEDULERS: RefCell<HashMap<String, (u64, Retained<AnyObject>)>> =
        RefCell::new(HashMap::new());
}

use perry_ffi::copy_string_from_raw as str_from_header;

pub fn register_task(identifier_ptr: *const u8, handler: f64) {
    let id = unsafe { str_from_header(identifier_ptr) };
    if id.is_empty() {
        return;
    }
    background_tasks::register(id, handler);
}

pub fn schedule(
    identifier_ptr: *const u8,
    kind_ptr: *const u8,
    earliest_start_ms: f64,
    requires_network: f64,
    _requires_charging: f64,
) {
    let id = unsafe { str_from_header(identifier_ptr) };
    if id.is_empty() {
        return;
    }
    let kind = unsafe { str_from_header(kind_ptr) };
    let req_net = perry_ui::js::truthy(requires_network);

    // Compute interval (seconds) from earliestStartMs.
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0);
    let interval_secs = if earliest_start_ms > now_ms {
        (earliest_start_ms - now_ms) / 1000.0
    } else if earliest_start_ms > 0.0 && earliest_start_ms < now_ms {
        // earliestStart in the past — fire ASAP (1s nudge).
        1.0
    } else {
        // No earliest specified → 30 min default.
        1800.0
    };
    let tolerance_secs = if kind == "processing" {
        interval_secs / 2.0
    } else {
        interval_secs / 4.0
    };
    let qos = if kind == "processing" {
        QOS_UTILITY
    } else {
        QOS_BACKGROUND
    };

    unsafe {
        let scheduler_cls = class!(NSBackgroundActivityScheduler);
        let id_ns: Retained<NSString> = NSString::from_str(&id);
        let alloc: *mut AnyObject = msg_send![scheduler_cls, alloc];
        let scheduler_raw: *mut AnyObject = msg_send![alloc, initWithIdentifier: &*id_ns];
        if scheduler_raw.is_null() {
            return;
        }
        // Take ownership of the +1 retain returned by alloc/init.
        let scheduler: Retained<AnyObject> = Retained::from_raw(scheduler_raw).unwrap();

        let _: () = msg_send![&*scheduler, setRepeats: false];
        let _: () = msg_send![&*scheduler, setInterval: interval_secs];
        let _: () = msg_send![&*scheduler, setTolerance: tolerance_secs];
        let _: () = msg_send![&*scheduler, setRequiresNetworkConnectivity: req_net];
        let _: () = msg_send![&*scheduler, setQualityOfService: qos];

        static SCHEDULED: AtomicU64 = AtomicU64::new(0);
        let number = SCHEDULED.fetch_add(1, Ordering::Relaxed);
        let id_owned = id.clone();
        // The system calls this on a background queue, and the handlers belong to the main thread.
        let block = block2::RcBlock::new(move |completion: *mut block2::Block<dyn Fn(i64)>| {
            let id = id_owned.clone();
            let completion = Carried::new(block2::RcBlock::copy(completion));
            later_on_main(move || {
                let completion = completion.open();
                // The program can cancel or replace a schedule while this waits for the main thread.
                let current = SCHEDULERS.with_borrow(|schedulers| {
                    schedulers
                        .get(&id)
                        .is_some_and(|(current, _)| *current == number)
                });
                if current {
                    background_tasks::run(&id);
                }
                if let Some(completion) = completion {
                    completion.call((NSBG_RESULT_FINISHED,));
                }
            });
        });
        let _: () = msg_send![&*scheduler, scheduleWithBlock: &*block];

        // Replace any existing scheduler for this id (invalidate the old one).
        let prev = SCHEDULERS.with(|s| s.borrow_mut().insert(id, (number, scheduler)));
        if let Some((_, old)) = prev {
            let _: () = msg_send![&*old, invalidate];
        }
    }
}

pub fn cancel(identifier_ptr: *const u8) {
    let id = unsafe { str_from_header(identifier_ptr) };
    if id.is_empty() {
        return;
    }
    let scheduler = SCHEDULERS.with(|s| s.borrow_mut().remove(&id));
    if let Some((_, s)) = scheduler {
        unsafe {
            let _: () = msg_send![&*s, invalidate];
        }
    }
}
