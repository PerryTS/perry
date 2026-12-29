//! Network reachability (issue #582) on `NWPathMonitor`.
//!
//! One process-wide monitor runs on the main dispatch queue. `get_status` calls
//! back with the last path seen, and `on_change` listeners fire on every update.
//! Connection types map onto `"wifi" | "cellular" | "ethernet" | "none" |
//! "unknown"`. Until the monitor delivers its first path, right after `start`,
//! the status is `(false, "unknown")`.

use block2::RcBlock;
use perry_ui::callback::Callback;
use perry_ui::js;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, Ordering};

unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut c_void;
    fn nw_path_monitor_set_update_handler(
        monitor: *mut c_void,
        update_handler: *const block2::Block<dyn Fn(*mut c_void)>,
    );
    fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
    fn nw_path_monitor_start(monitor: *mut c_void);
    fn nw_path_get_status(path: *mut c_void) -> i32;
    fn nw_path_uses_interface_type(path: *mut c_void, kind: i32) -> bool;
}

// nw_path_status_t — Network framework header.
const NW_PATH_STATUS_SATISFIED: i32 = 1;
// nw_interface_type_t — Network framework header.
const NW_INTERFACE_TYPE_WIFI: i32 = 1;
const NW_INTERFACE_TYPE_CELLULAR: i32 = 2;
const NW_INTERFACE_TYPE_WIRED: i32 = 3;

#[derive(Copy, Clone)]
struct Status {
    connected: bool,
    kind: &'static str,
}

impl Status {
    const fn unknown() -> Self {
        Self {
            connected: false,
            kind: "unknown",
        }
    }
}

type PathHandler = RcBlock<dyn Fn(*mut c_void)>;

thread_local! {
    static MONITOR: RefCell<Option<*mut c_void>> = const { RefCell::new(None) };
    static MONITOR_BLOCK: RefCell<Option<PathHandler>> = const { RefCell::new(None) };
    static CACHED: RefCell<Status> = const { RefCell::new(Status::unknown()) };
    static LISTENERS: RefCell<HashMap<i64, Callback>> = RefCell::new(HashMap::new());
}

static NEXT_LISTENER_ID: AtomicI64 = AtomicI64::new(1);

fn call(callback: &Callback, status: Status) {
    callback.call_with(|| [js::boolean(status.connected), js::string(status.kind)]);
}

fn classify(path: *mut c_void) -> Status {
    if path.is_null() {
        return Status {
            connected: false,
            kind: "none",
        };
    }
    let status_code = unsafe { nw_path_get_status(path) };
    if status_code != NW_PATH_STATUS_SATISFIED {
        return Status {
            connected: false,
            kind: "none",
        };
    }
    let kind = if unsafe { nw_path_uses_interface_type(path, NW_INTERFACE_TYPE_WIFI) } {
        "wifi"
    } else if unsafe { nw_path_uses_interface_type(path, NW_INTERFACE_TYPE_CELLULAR) } {
        "cellular"
    } else if unsafe { nw_path_uses_interface_type(path, NW_INTERFACE_TYPE_WIRED) } {
        "ethernet"
    } else {
        "unknown"
    };
    Status {
        connected: true,
        kind,
    }
}

fn ensure_monitor_started() {
    MONITOR.with(|m| {
        if m.borrow().is_some() {
            return;
        }
        unsafe {
            let monitor = nw_path_monitor_create();
            if monitor.is_null() {
                return;
            }
            let block = RcBlock::new(move |path: *mut c_void| {
                let status = classify(path);
                CACHED.with(|c| *c.borrow_mut() = status);
                // A listener that the pump adds has seen this status, and one that it removes
                // wants no more.
                let subscribed: Vec<i64> =
                    LISTENERS.with_borrow(|listeners| listeners.keys().copied().collect());
                js::pump();
                let listeners: Vec<Callback> = LISTENERS.with_borrow(|listeners| {
                    let callback = |id| listeners.get(id).cloned();
                    subscribed.iter().filter_map(callback).collect()
                });
                for listener in &listeners {
                    call(listener, status);
                }
            });
            nw_path_monitor_set_update_handler(monitor, &*block);
            nw_path_monitor_set_queue(monitor, crate::queue::main());
            nw_path_monitor_start(monitor);
            MONITOR_BLOCK.with(|b| *b.borrow_mut() = Some(block));
            *m.borrow_mut() = Some(monitor);
        }
    });
}

pub fn get_status(callback: f64) {
    let callback = Callback::new(callback);
    ensure_monitor_started();
    js::pump();
    call(&callback, CACHED.with(|c| *c.borrow()));
}

pub fn on_change(callback: f64) -> f64 {
    ensure_monitor_started();
    let id = NEXT_LISTENER_ID.fetch_add(1, Ordering::Relaxed);
    LISTENERS.with(|l| {
        l.borrow_mut().insert(id, Callback::new(callback));
    });
    id as f64
}

pub fn stop_on_change(id: f64) {
    let id = id as i64;
    LISTENERS.with(|l| {
        l.borrow_mut().remove(&id);
    });
}
