//! Thread-confined Promise lifecycle notifications for an external-heap host.
//! The host owns realm association, pending strong roots, reported weak roots
//! and HTML task scheduling. Callbacks must contain language exceptions and
//! never unwind into Rust. No runtime side table roots host-owned promises.
use super::Promise;
use std::cell::Cell;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostPromiseTrackerV1 {
    version: u32,
    size: u32,
    data: usize,
    notify: Option<extern "C" fn(usize, u32, *mut Promise, f64)>,
    internally_handled: Option<extern "C" fn(usize, *mut Promise) -> bool>,
}
#[cfg(test)]
impl HostPromiseTrackerV1 {
    pub(super) fn for_tests(
        data: usize,
        notify: extern "C" fn(usize, u32, *mut Promise, f64),
        internally_handled: extern "C" fn(usize, *mut Promise) -> bool,
    ) -> Self {
        Self {
            version: 1,
            size: std::mem::size_of::<Self>() as u32,
            data,
            notify: Some(notify),
            internally_handled: Some(internally_handled),
        }
    }
}
crate::perry_thread_local! {
    static HOST: Cell<Option<HostPromiseTrackerV1>> = const { Cell::new(None) };
    static CALLBACK_DEPTH: Cell<u32> = const { Cell::new(0) };
}
struct CallbackScope;
impl CallbackScope {
    fn enter() -> Self {
        CALLBACK_DEPTH
            .with(|depth| depth.set(depth.get().checked_add(1).expect("host callback depth")));
        Self
    }
}
impl Drop for CallbackScope {
    fn drop(&mut self) {
        CALLBACK_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}
/// Installs one tracker per runtime thread before any rejection state exists.
/// The descriptor is copied; `data` must remain alive until successful detach.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_install_promise_tracker_v1(
    tracker: *const HostPromiseTrackerV1,
) -> bool {
    if tracker.is_null()
        || !crate::gc::host_active()
        || HOST.with(|host| host.get().is_some())
        || !super::rejection::host_registration_ready()
    {
        return false;
    }
    let tracker = unsafe { *tracker };
    if tracker.version != 1
        || tracker.size as usize != std::mem::size_of::<HostPromiseTrackerV1>()
        || tracker.data == 0
        || tracker.notify.is_none()
        || tracker.internally_handled.is_none()
    {
        return false;
    }
    HOST.with(|host| host.set(Some(tracker)));
    true
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_remove_promise_tracker_v1(data: usize) -> bool {
    if CALLBACK_DEPTH.with(|depth| depth.get() != 0) {
        return false;
    }
    HOST.with(|host| match host.get() {
        Some(tracker) if tracker.data == data => {
            host.set(None);
            true
        }
        _ => false,
    })
}
// 0: creation; 1: rejected with no handler; 2: handler added;
// 3: checkpoint request; 4: mark internally handled.
pub(super) fn notify(event: u32, promise: *mut Promise) -> bool {
    notify_with_payload(event, promise, None)
}
/// Creation payload is the rooted parent promise's tagged identity, or null.
/// This permits internal continuations to inherit their actual owner's realm
/// when no author realm is entered. An entered realm takes precedence in Blink.
pub(super) fn notify_creation(promise: *mut Promise, parent: *mut Promise) -> bool {
    let payload = if parent.is_null() {
        0x7FFC_0000_0000_0002
    } else {
        0x7FFD_0000_0000_0000 | parent as u64
    };
    notify_with_payload(0, promise, Some(f64::from_bits(payload)))
}
fn notify_with_payload(event: u32, promise: *mut Promise, payload: Option<f64>) -> bool {
    let Some(tracker) = HOST.with(|host| host.get()) else {
        return false;
    };
    let _callback = CallbackScope::enter();
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_raw_mut_ptr(promise);
    let promise = rooted.get_raw_mut_ptr::<Promise>();
    let reason = payload.unwrap_or_else(|| {
        if event == 1 {
            unsafe { (*promise).reason }
        } else {
            f64::from_bits(0x7FFC_0000_0000_0001)
        }
    });
    let reason = scope.root_nanbox_f64(reason);
    (tracker.notify.unwrap())(
        tracker.data,
        event,
        rooted.get_raw_mut_ptr::<Promise>(),
        reason.get_nanbox_f64(),
    );
    true
}
pub(super) fn internally_handled(promise: *mut Promise) -> Option<bool> {
    let tracker = HOST.with(|host| host.get())?;
    let _callback = CallbackScope::enter();
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_raw_mut_ptr(promise);
    Some((tracker.internally_handled.unwrap())(
        tracker.data,
        rooted.get_raw_mut_ptr::<Promise>(),
    ))
}
/// Rechecks direct-field reaction paths before a deferred HTML report runs.
/// Caller must root the supplied live promise for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_promise_has_handler_v1(promise: *mut Promise) -> bool {
    if promise.is_null() {
        return false;
    }
    if !crate::gc::host_owns_payload(promise as usize) {
        return false;
    }
    if !matches!(
        super::classify_native_promise_addr(promise as usize),
        super::NativePromiseAddr::Live(_)
    ) {
        return false;
    }
    unsafe {
        !(*promise).on_fulfilled.is_null()
            || !(*promise).on_rejected.is_null()
            || !(*promise).next.is_null()
    }
}
