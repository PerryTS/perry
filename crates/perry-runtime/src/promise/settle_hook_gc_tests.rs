//! Settlement runs the `promiseResolve` / `settled` hooks between storing the
//! result and queuing the reactions. A hook is user code and can ask for a
//! collection, but its callers hold raw addresses: the window around it
//! (`gc::HookWindow`) refuses the collection and owes it to the next precise
//! safepoint.
//!
//! A promise created before the hooks were enabled lives in the arena, so the
//! owed minor moves it. A promise created while hooks are active is
//! malloc-resident: a full collection in the hook would free it when only the
//! native caller holds it. Each test makes the hook ask once, asserts that
//! nothing moved, runs the owed collection and asserts that it was real.
use super::combinators::gc_tests::{MovingGc, moving_gc};
use super::*;
use crate::closure::ClosureHeader;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq)]
enum Collect {
    Minor,
    Full,
}

thread_local! {
    static PENDING: Cell<Option<Collect>> = const { Cell::new(None) };
    static SEEN: Cell<u64> = const { Cell::new(0) };
    static SEEN_ERROR: Cell<u64> = const { Cell::new(0) };
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn boxed<T>(ptr: *const T) -> f64 {
    crate::value::js_nanbox_pointer(ptr as i64)
}

fn unboxed<T>(handle: &RuntimeHandle<'_>) -> *mut T {
    crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64()) as *mut T
}

fn object(scope: &RuntimeHandleScope) -> RuntimeHandle<'_> {
    scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 1)))
}

extern "C" fn collecting_hook(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _async_id: f64,
) -> f64 {
    match PENDING.with(Cell::take) {
        Some(Collect::Minor) => {
            crate::gc::gc_collect_minor();
        }
        Some(Collect::Full) => crate::gc::js_gc_collect(),
        None => {}
    }
    undefined()
}

/// The reaction under test: records the value it was handed.
extern "C" fn record(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    SEEN.with(|seen| seen.set(value.to_bits()));
    undefined()
}

fn setup() -> MovingGc {
    let gc = moving_gc();
    crate::async_hooks::reset_for_tests();
    crate::gc::gc_register_mutable_root_scanner(crate::async_hooks::scan_async_hooks_roots_mut);
    crate::gc::gc_register_mutable_root_scanner(scanners::scan_promise_roots_mut);
    TASK_QUEUE.with(|queue| queue.borrow_mut().clear());
    PENDING.with(|pending| pending.set(None));
    SEEN.with(|seen| seen.set(0));
    gc
}

/// `createHook({ promiseResolve: collecting_hook }).enable()`.
fn enable_hook(scope: &RuntimeHandleScope) {
    let options = object(scope);
    let callback = scope.root_nanbox_f64(boxed(crate::closure::js_closure_alloc(
        crate::fn_info!(collecting_hook, 1),
        0,
    )));
    let key = b"promiseResolve";
    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::object::js_object_set_field_by_name(unboxed(&options), key, callback.get_nanbox_f64());
    let hook = scope.root_nanbox_f64(crate::async_hooks::js_async_hooks_create_hook(
        options.get_nanbox_f64(),
    ));
    crate::async_hooks::js_async_hook_enable(crate::value::js_nanbox_get_pointer(
        hook.get_nanbox_f64(),
    ));
    assert!(crate::async_hook_slots::promise_hooks_active());
}

fn settle(promise: *mut Promise, value: f64, fulfil: bool) {
    if fulfil {
        js_promise_resolve(promise, value);
    } else {
        js_promise_reject(promise, value);
    }
}

/// The collection the hook asked for did not run; run it now.
fn run_owed_collection(collections_before: u64) {
    assert!(PENDING.with(Cell::get).is_none(), "the hook must ask");
    assert_eq!(
        crate::gc::gc_total_collection_count(),
        collections_before,
        "no collection may run inside the hook"
    );
    crate::gc::gc_safepoint_moving_minor();
    assert_ne!(
        crate::gc::gc_total_collection_count(),
        collections_before,
        "the next safepoint must run what the hook asked for"
    );
}

fn run_microtasks() {
    for _ in 0..100 {
        if js_promise_run_microtasks() == 0 {
            break;
        }
    }
}

fn attach_record(promise: *mut Promise) {
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(boxed(promise));
    let reaction = crate::closure::js_closure_alloc(crate::fn_info!(record, 1), 0);
    js_promise_then(unboxed(&promise), reaction, reaction);
}

/// Born before `enable()`: the owed minor moves the promise and, when it is an
/// object, its result. The reaction must run once with the result's
/// live address.
fn born_before_enable(fulfil: bool, object_result: bool) {
    let _gc = setup();
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(boxed(js_promise_new()));
    attach_record(unboxed(&promise));
    let result = if object_result {
        object(&scope)
    } else {
        scope.root_nanbox_f64(41.0)
    };
    enable_hook(&scope);
    let promise_before = promise.get_nanbox_f64().to_bits();
    let result_before = result.get_nanbox_f64().to_bits();

    let collections = crate::gc::gc_total_collection_count();
    PENDING.with(|pending| pending.set(Some(Collect::Minor)));
    settle(unboxed(&promise), result.get_nanbox_f64(), fulfil);

    run_owed_collection(collections);
    assert!(
        crate::gc::kept_in_place(promise.get_nanbox_f64().to_bits(), promise_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    if object_result {
        assert!(
            crate::gc::kept_in_place(result.get_nanbox_f64().to_bits(), result_before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
    }
    run_microtasks();
    assert_eq!(
        SEEN.with(Cell::get),
        result.get_nanbox_f64().to_bits(),
        "the reaction must get the result's live address"
    );
    crate::async_hooks::reset_for_tests();
}

/// Born after `enable()`, held only by the native caller: the full collection
/// the hook asks for must not free it.
fn born_after_enable(fulfil: bool) {
    let _gc = setup();
    let scope = RuntimeHandleScope::new();
    enable_hook(&scope);
    let result = object(&scope);
    let promise = js_promise_new();
    attach_record(promise);

    let collections = crate::gc::gc_total_collection_count();
    PENDING.with(|pending| pending.set(Some(Collect::Full)));
    settle(promise, result.get_nanbox_f64(), fulfil);

    assert_eq!(
        classify_native_promise_addr(promise as usize),
        NativePromiseAddr::Live(promise),
        "the promise must survive its own settle hook"
    );
    let _promise = scope.root_nanbox_f64(boxed(promise));
    run_owed_collection(collections);
    run_microtasks();
    assert_eq!(
        SEEN.with(Cell::get),
        result.get_nanbox_f64().to_bits(),
        "the reaction must get the result's live address"
    );
    crate::async_hooks::reset_for_tests();
}

#[test]
fn resolve_rereads_a_moved_promise_after_the_hook() {
    born_before_enable(true, false);
}

#[test]
fn resolve_rereads_a_moved_value_after_the_hook() {
    born_before_enable(true, true);
}

#[test]
fn reject_rereads_a_moved_promise_after_the_hook() {
    born_before_enable(false, false);
}

#[test]
fn reject_rereads_a_moved_reason_after_the_hook() {
    born_before_enable(false, true);
}

#[test]
fn resolve_keeps_a_promise_only_the_caller_holds_across_the_hook() {
    crate::pheap::scan::test_force_scan();
    born_after_enable(true);
}

#[test]
fn reject_keeps_a_promise_only_the_caller_holds_across_the_hook() {
    crate::pheap::scan::test_force_scan();
    born_after_enable(false);
}

/// `js_promise_rejected` holds its new promise raw while the hook runs.
#[test]
fn rejected_returns_a_live_promise_when_the_hook_asks_for_a_full_collection() {
    crate::pheap::scan::test_force_scan();
    let _gc = setup();
    let scope = RuntimeHandleScope::new();
    enable_hook(&scope);
    let reason = object(&scope);

    let collections = crate::gc::gc_total_collection_count();
    PENDING.with(|pending| pending.set(Some(Collect::Full)));
    let promise = js_promise_rejected(reason.get_nanbox_f64());

    assert_eq!(
        classify_native_promise_addr(promise as usize),
        NativePromiseAddr::Live(promise),
        "the returned promise must be live"
    );
    let _promise = scope.root_nanbox_f64(boxed(promise));
    run_owed_collection(collections);
    assert_eq!(
        js_promise_reason(promise).to_bits(),
        reason.get_nanbox_f64().to_bits()
    );
    rejection::mark_rejection_handled(promise);
    crate::async_hooks::reset_for_tests();
}

/// A `Promise.all` element reaction attached before `enable()` sits in the
/// element's own slot; its index is taken before the hook runs and its state
/// array is read from the element after it.
fn all_element(fulfil: bool) {
    let _gc = setup();
    let scope = RuntimeHandleScope::new();
    let element = scope.root_nanbox_f64(boxed(js_promise_new()));
    let inputs = scope.root_nanbox_f64(boxed(crate::array::js_array_alloc(1)));
    let grown = crate::array::js_array_push_f64(unboxed(&inputs), element.get_nanbox_f64());
    let all = scope.root_nanbox_f64(boxed(js_promise_all(grown)));
    assert!(all_slot::holds_pending(unboxed(&element)));
    attach_record(unboxed(&all));
    let result = object(&scope);
    enable_hook(&scope);
    let element_before = element.get_nanbox_f64().to_bits();

    let collections = crate::gc::gc_total_collection_count();
    PENDING.with(|pending| pending.set(Some(Collect::Minor)));
    settle(unboxed(&element), result.get_nanbox_f64(), fulfil);
    run_owed_collection(collections);
    assert!(
        crate::gc::kept_in_place(element.get_nanbox_f64().to_bits(), element_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    run_microtasks();

    let all = unboxed::<Promise>(&all);
    let seen = if fulfil {
        assert_eq!(js_promise_state(all), 1);
        let values = crate::value::js_nanbox_get_pointer(js_promise_value(all));
        crate::array::js_array_get_f64(values as *const _, 0)
    } else {
        assert_eq!(js_promise_state(all), 2);
        js_promise_reason(all)
    };
    assert_eq!(seen.to_bits(), result.get_nanbox_f64().to_bits());
    crate::async_hooks::reset_for_tests();
}

#[test]
fn resolve_queues_a_moved_promise_all_element_after_the_hook() {
    all_element(true);
}

#[test]
fn reject_queues_a_moved_promise_all_element_after_the_hook() {
    all_element(false);
}

/// The resume job of the Await reaction under test: records what it was handed.
extern "C" fn record_step(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    is_error: f64,
) -> f64 {
    SEEN.with(|seen| seen.set(value.to_bits()));
    SEEN_ERROR.with(|seen| seen.set(is_error.to_bits()));
    undefined()
}

/// An `await` suspended before `enable()`: the promise's slot names the
/// activation (see `await_reaction`). The token is taken before the hook runs
/// and the resume job is queued from the promise after it.
fn awaited_before_enable(fulfil: bool) {
    let _gc = setup();
    SEEN_ERROR.with(|seen| seen.set(0));
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(boxed(js_promise_new()));
    let step = scope.root_nanbox_f64(boxed(crate::closure::js_closure_alloc(
        crate::fn_info!(record_step, 2),
        0,
    )));
    let token = crate::r#box::new_async_box_activation();
    assert!(await_reaction::can_attach(unboxed(&promise)));
    await_reaction::suspend(
        unboxed::<ClosureHeader>(&step),
        std::ptr::null_mut(),
        token,
        unboxed(&promise),
    );
    let result = object(&scope);
    enable_hook(&scope);
    let promise_before = promise.get_nanbox_f64().to_bits();
    let result_before = result.get_nanbox_f64().to_bits();

    let collections = crate::gc::gc_total_collection_count();
    PENDING.with(|pending| pending.set(Some(Collect::Minor)));
    settle(unboxed(&promise), result.get_nanbox_f64(), fulfil);

    run_owed_collection(collections);
    assert!(
        crate::gc::kept_in_place(promise.get_nanbox_f64().to_bits(), promise_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(result.get_nanbox_f64().to_bits(), result_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    unsafe {
        let live = unboxed::<Promise>(&promise);
        assert!(
            (*live).on_fulfilled.is_null() && (*live).next.is_null(),
            "queuing the resume job must empty the live promise's slot"
        );
    }
    run_microtasks();
    assert_eq!(
        SEEN.with(Cell::get),
        result.get_nanbox_f64().to_bits(),
        "the resume job must get the result's live address"
    );
    let is_error = if fulfil {
        crate::value::TAG_FALSE
    } else {
        crate::value::TAG_TRUE
    };
    assert_eq!(SEEN_ERROR.with(Cell::get), is_error);
    crate::r#box::finish_async_box_activation(token);
    crate::async_hooks::reset_for_tests();
}

#[test]
fn resolve_resumes_an_await_suspended_before_enable() {
    awaited_before_enable(true);
}

#[test]
fn reject_resumes_an_await_suspended_before_enable() {
    awaited_before_enable(false);
}
