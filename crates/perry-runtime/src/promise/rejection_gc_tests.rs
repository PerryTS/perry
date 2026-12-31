//! The unhandled-rejection bookkeeping of a promise must outlive a collection.
use super::combinators::gc_tests::moving_gc;
use super::*;
use crate::gc::RuntimeHandleScope;

/// The internally-handled mark (Node's `markPromiseAsHandled`, which the
/// stream machinery puts on its `closed` / `ready` promises at creation) must
/// move with the promise: a marked promise that a collection moves and that
/// is rejected afterwards is still handled, so nothing is tracked to report.
#[test]
fn internally_handled_mark_moves_with_the_promise() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_promise_new() as i64));
    let live = || crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut Promise;
    js_promise_mark_internally_handled(live());
    let before = promise.get_nanbox_f64().to_bits();

    crate::gc::gc_collect_minor();

    assert!(
        crate::gc::kept_in_place(before, promise.get_nanbox_f64().to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    js_promise_reject(live(), 7.0);
    assert!(
        !rejection::checkpoint_work_pending(),
        "a promise marked handled before it moved must not be tracked as an unhandled rejection"
    );
}

/// The mark of a promise that an instance of a subclass holds moves with the
/// promise too, and leaves it no more handled than it was.
#[test]
fn of_instance_mark_moves_with_the_promise() {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_promise_new() as i64));
    let live = || crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut Promise;
    // SAFETY: a live promise, read from its root.
    unsafe { (*live()).marks |= MARK_OF_INSTANCE };
    let before = promise.get_nanbox_f64().to_bits();

    crate::gc::gc_collect_minor();

    assert!(
        crate::gc::kept_in_place(before, promise.get_nanbox_f64().to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    // SAFETY: as above.
    assert_eq!(unsafe { (*live()).marks }, MARK_OF_INSTANCE);
    assert!(!rejection::is_internally_handled(live()));
}
