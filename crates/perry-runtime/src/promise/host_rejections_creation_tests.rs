//! A native-host-rejections host learns of every Promise perry creates before
//! any later event names it: creation (0) precedes rejection (1), handler
//! added (2) and internally handled (4) for the same promise, whichever
//! allocation arm made it.
use super::host_rejections::{perry_install_promise_tracker_v1, HostPromiseTrackerV1};
use super::Promise;
use std::cell::RefCell;

crate::perry_thread_local! {
    static EVENTS: RefCell<Vec<(u32, usize)>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn record(_: usize, event: u32, promise: *mut Promise, _: f64) {
    EVENTS.with(|events| events.borrow_mut().push((event, promise as usize)));
}
extern "C" fn not_handled(_: usize, _: *mut Promise) -> bool {
    false
}

fn on_tracked_host_thread(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            crate::gc::install_test_host();
            let tracker = HostPromiseTrackerV1::for_tests(1, record, not_handled);
            assert!(unsafe { perry_install_promise_tracker_v1(&tracker) });
            f();
            assert_every_event_follows_creation();
        })
        .unwrap()
        .join()
        .unwrap();
}

fn events() -> Vec<(u32, usize)> {
    EVENTS.with(|events| events.borrow().clone())
}
fn created(promise: *mut Promise) -> bool {
    events().contains(&(0, promise as usize))
}
fn saw(event: u32, promise: *mut Promise) -> bool {
    events().contains(&(event, promise as usize))
}

/// The host's own check: an event for a promise it has no route for aborts.
fn assert_every_event_follows_creation() {
    let mut known = std::collections::HashSet::new();
    for (event, promise) in events() {
        if event == 0 {
            assert!(
                known.insert(promise),
                "second creation event for {promise:#x}"
            );
        } else if promise != 0 {
            assert!(
                known.contains(&promise),
                "event {event} names {promise:#x} before its creation"
            );
        }
    }
}

fn boxed(promise: *mut Promise) -> f64 {
    crate::value::js_nanbox_pointer(promise as i64)
}
fn reason() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn a_parentless_promise_from_the_leaf_arm_is_announced() {
    on_tracked_host_thread(|| {
        assert!(!crate::v8::promise_hooks_active());
        assert!(!crate::async_hook_slots::promise_hooks_active());
        let promise = super::js_promise_new();
        assert_eq!(events(), vec![(0, promise as usize)]);
        super::js_promise_reject(promise, reason());
        assert!(saw(1, promise));
    });
}

#[test]
fn a_cross_thread_promise_is_announced() {
    on_tracked_host_thread(|| {
        let promise = super::js_promise_new_cross_thread();
        assert!(created(promise));
        super::js_promise_resolve(promise, 1.0);
    });
}

#[test]
fn resolve_and_reject_fast_paths_are_announced() {
    on_tracked_host_thread(|| {
        let resolved = super::js_promise_resolved(1.0);
        let rejected = super::js_promise_rejected(reason());
        assert!(created(resolved));
        assert!(created(rejected));
        assert!(saw(1, rejected));
    });
}

#[test]
fn then_children_and_their_parents_are_announced() {
    on_tracked_host_thread(|| {
        let root = super::js_promise_rejected(reason());
        let child = super::js_promise_then(root, std::ptr::null(), std::ptr::null());
        let grandchild = super::js_promise_then(child, std::ptr::null(), std::ptr::null());
        assert!(saw(2, root));
        assert!(saw(2, child));
        assert!(created(child));
        assert!(created(grandchild));
    });
}

#[test]
fn an_async_function_returning_a_promise_announces_both() {
    on_tracked_host_thread(|| {
        // The Feather abort: the returned inner promise came from the leaf
        // arm, and the adoption job's handler-added event named it first.
        let rejected_inner = super::js_promise_new();
        super::js_promise_reject(rejected_inner, reason());
        let outer = super::async_step::js_async_fn_result(boxed(rejected_inner));
        assert!(saw(2, rejected_inner));
        assert!(created(outer));

        let resolved_inner = super::js_promise_resolved(2.0);
        let outer = super::async_step::js_async_fn_result(boxed(resolved_inner));
        assert!(saw(2, resolved_inner));
        assert!(created(outer));

        let plain = super::async_step::js_async_fn_result(3.0);
        assert!(created(plain));
    });
}
