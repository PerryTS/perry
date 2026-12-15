//! Remote notifications that arrive in the background (#98). iOS waits for a
//! completion block, which runs once the program's promise settles.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};

use block2::{Block, RcBlock};
use objc2::runtime::AnyObject;
use perry_ffi::TransientRootScope;
use perry_ui_apple::system::notifications::payload_to_js;

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

// UIBackgroundFetchResult, the argument of the completion block.
const UI_BG_FETCH_NEW_DATA: u64 = 0;
const UI_BG_FETCH_NO_DATA: u64 = 1;
const UI_BG_FETCH_FAILED: u64 = 2;

thread_local! {
    static ON_BACKGROUND_RECEIVE_CALLBACK: RefCell<Option<f64>> = const { RefCell::new(None) };
    /// In-flight completion blocks, taken out when the user's promise settles.
    static PENDING_COMPLETIONS: RefCell<HashMap<i64, RcBlock<dyn Fn(u64)>>> =
        RefCell::new(HashMap::new());
}

/// Names a stored completion block in a promise callback's capture.
static NEXT_COMPLETION_HANDLE: AtomicI64 = AtomicI64::new(1);

unsafe extern "C" {
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg0: f64) -> f64;
    fn js_run_stdlib_pump();
    fn js_promise_run_microtasks() -> i32;
    fn js_value_is_promise(value: f64) -> i32;
}

pub(crate) fn scan_background_push_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    ON_BACKGROUND_RECEIVE_CALLBACK.with(|slot| {
        if let Some(callback) = slot.borrow_mut().as_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

/// Store the background-receive callback (#98). Invoked from
/// `application:didReceiveRemoteNotification:fetchCompletionHandler:` with
/// the same NSDictionary→JSON→object shape as the foreground path. The
/// returned Promise gates when iOS is told the background fetch finished.
pub fn on_background_receive(callback: f64) {
    ON_BACKGROUND_RECEIVE_CALLBACK.with(|c| *c.borrow_mut() = Some(callback));
}

/// Promise.then trampoline: looks up the stored completion block by the
/// handle stashed in capture[0], invokes it with the result code stashed in
/// capture[1], and lets the RcBlock's Drop release the underlying Block_copy.
///
/// Called by the runtime's microtask pump when the user's background
/// callback's Promise settles. Idempotent — second-fire (e.g., a Promise
/// fulfilled then later rejected via a downstream chain) finds an empty
/// slot and exits cleanly.
#[unsafe(no_mangle)]
unsafe extern "C" fn perry_ios_notification_completion_trampoline(
    closure: *const perry_runtime::closure::ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _arg: f64,
) -> f64 {
    let handle = perry_runtime::closure::js_closure_get_capture_ptr(closure, 0);
    let result_code = perry_runtime::closure::js_closure_get_capture_ptr(closure, 1) as u64;
    invoke_pending_completion(handle, result_code);
    f64::from_bits(TAG_UNDEFINED)
}

/// Pop the stored completion block for `handle` (if any) and call it with
/// `result_code`. The RcBlock drop runs `_Block_release` so the heap-copied
/// block doesn't leak.
fn invoke_pending_completion(handle: i64, result_code: u64) {
    let block = PENDING_COMPLETIONS.with(|m| m.borrow_mut().remove(&handle));
    if let Some(block) = block {
        block.call((result_code,));
    }
}

/// Allocate a Perry closure running the trampoline above, whose
/// captures are `(handle, result_code)`. The returned pointer is what
/// `js_promise_then` expects (a `*const ClosureHeader`).
unsafe fn make_completion_closure(handle: i64, result_code: u64) -> *const u8 {
    let closure = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(perry_ios_notification_completion_trampoline, 1),
        2,
    );
    perry_runtime::closure::js_closure_set_capture_ptr(closure, 0, handle);
    perry_runtime::closure::js_closure_set_capture_ptr(closure, 1, result_code as i64);
    closure as *const u8
}

/// Background-delivery dispatch (#98). Same NSDictionary→JSON→object shape
/// as `dispatch_remote_payload`, but routes through the background callback
/// registered via `notificationOnBackgroundReceive` and gates the iOS
/// completion handler on the user's returned Promise.
///
/// Three terminal cases:
/// 1. No callback registered → call completion with `.NoData` immediately
///    so iOS doesn't think we hung.
/// 2. Callback returned a Promise → register `.then`/`.catch` trampolines
///    that fire the completion handler with `.NewData`/`.Failed` once the
///    Promise settles. The RcBlock holding the handler lives in
///    `PENDING_COMPLETIONS` until then.
/// 3. Callback returned anything else (or no value) → treat as "synchronous
///    work done" and fire `.NewData` immediately. iOS still gets a
///    completion signal within the delegate's stack frame.
///
/// `completion` is the raw `void(^)(UIBackgroundFetchResult)` block iOS
/// hands the delegate. We `Block_copy` it (via `RcBlock::copy`) so it
/// outlives the delegate stack frame.
pub unsafe fn dispatch_remote_payload_with_completion(
    user_info: *mut AnyObject,
    completion: *mut AnyObject,
) {
    let cb = ON_BACKGROUND_RECEIVE_CALLBACK.with(|c| *c.borrow());
    let completion_block = if completion.is_null() {
        None
    } else {
        let block_ptr = completion as *mut Block<dyn Fn(u64)>;
        RcBlock::copy(block_ptr)
    };

    let Some(callback) = cb else {
        // No background handler — tell iOS we found nothing so it doesn't
        // wait for the full 30-second budget before suspending us.
        if let Some(block) = completion_block {
            block.call((UI_BG_FETCH_NO_DATA,));
        }
        return;
    };

    let scope = TransientRootScope::enter();
    let callback = scope.root_nanbox(callback);

    js_run_stdlib_pump();
    js_promise_run_microtasks();

    let Some(payload_value) = payload_to_js(user_info) else {
        if let Some(block) = completion_block {
            block.call((UI_BG_FETCH_NO_DATA,));
        }
        return;
    };

    let cb_ptr = js_nanbox_get_pointer(callback.get()) as *const u8;
    if cb_ptr.is_null() {
        if let Some(block) = completion_block {
            block.call((UI_BG_FETCH_NO_DATA,));
        }
        return;
    }
    let result = js_closure_call1(cb_ptr, perry_ffi::JsThis::UNDEFINED, payload_value);

    let Some(block) = completion_block else {
        // Caller passed a null completion (e.g., direct invocation from a
        // test harness). Drain any microtasks the callback queued so the
        // Promise it returned still resolves; iOS-side this branch never
        // hits because UIKit always passes a real block.
        js_promise_run_microtasks();
        return;
    };

    if js_value_is_promise(result) == 0 {
        // Synchronous return (or undefined) — the user's work is done.
        block.call((UI_BG_FETCH_NEW_DATA,));
        return;
    }

    let promise_ptr = js_nanbox_get_pointer(result) as *mut perry_runtime::promise::Promise;
    if promise_ptr.is_null() {
        block.call((UI_BG_FETCH_NEW_DATA,));
        return;
    }

    let handle = NEXT_COMPLETION_HANDLE.fetch_add(1, Ordering::Relaxed);
    PENDING_COMPLETIONS.with(|m| m.borrow_mut().insert(handle, block));

    let on_fulfilled = make_completion_closure(handle, UI_BG_FETCH_NEW_DATA)
        as *const perry_runtime::closure::ClosureHeader;
    let on_rejected = make_completion_closure(handle, UI_BG_FETCH_FAILED)
        as *const perry_runtime::closure::ClosureHeader;
    perry_runtime::promise::js_promise_then(promise_ptr, on_fulfilled, on_rejected);

    // Kick the pump once so an already-resolved Promise (e.g., user wrote
    // an async fn that returned without awaiting anything) fires the
    // completion handler before we hand control back to UIKit.
    js_promise_run_microtasks();
}
