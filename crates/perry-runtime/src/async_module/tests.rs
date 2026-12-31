use super::*;
use std::sync::Mutex;
static TRACE: Mutex<Vec<u8>> = Mutex::new(Vec::new());

#[repr(C)]
struct Fixture {
    record: AsyncModule,
    /// The requests; 1 marks an `import defer`.
    deps: Vec<(*mut AsyncModule, i32)>,
}
extern "C" fn visit(module: i64, requests: i64) {
    unsafe {
        for &(dep, deferred) in &(*(module as *mut Fixture)).deps {
            js_async_module_request(requests, dep as i64, deferred);
        }
    }
}
unsafe fn request(module: *mut AsyncModule, dep: *mut AsyncModule, deferred: i32) {
    (*(module as *mut Fixture)).deps.push((dep, deferred));
}
unsafe fn module(
    body: extern "C" fn() -> f64,
    flags: u64,
    deps: Vec<*mut AsyncModule>,
) -> *mut AsyncModule {
    let fixture = Box::leak(Box::new(Fixture {
        record: std::mem::zeroed(),
        deps: deps.into_iter().map(|dep| (dep, 0)).collect(),
    }));
    let record = &mut fixture.record as *mut AsyncModule;
    js_async_module_configure(
        record as i64,
        body as usize as i64,
        visit as *const () as usize as i64,
        0,
        flags,
    );
    record
}
extern "C" fn after_await(_c: *const ClosureHeader, _this: JsThis, _v: f64) -> f64 {
    TRACE.lock().unwrap().push(3);
    UNDEFINED
}
callback_info!(AFTER_AWAIT, after_await);
extern "C" fn suspended() -> f64 {
    TRACE.lock().unwrap().push(1);
    let scope = crate::gc::RuntimeHandleScope::new();
    let p = scope.root_nanbox_f64(js_nanbox_pointer(
        promise::js_promise_resolved(UNDEFINED) as i64
    ));
    let callback = js_closure_alloc(&AFTER_AWAIT, 0);
    js_nanbox_pointer(promise::js_promise_then(
        promise_ptr(p.get_nanbox_f64()),
        callback,
        ptr::null(),
    ) as i64)
}
extern "C" fn rejected_body() -> f64 {
    TRACE.lock().unwrap().push(1);
    js_nanbox_pointer(promise::js_promise_rejected(13.0) as i64)
}
extern "C" fn sibling() -> f64 {
    TRACE.lock().unwrap().push(2);
    UNDEFINED
}
extern "C" fn left() -> f64 {
    TRACE.lock().unwrap().push(4);
    UNDEFINED
}
extern "C" fn right() -> f64 {
    TRACE.lock().unwrap().push(5);
    UNDEFINED
}
extern "C" fn entry() -> f64 {
    TRACE.lock().unwrap().push(9);
    UNDEFINED
}
extern "C" fn throws() -> f64 {
    crate::exception::throw_program_value(17.0)
}
fn reset() {
    crate::gc::js_gc_init();
    TRACE.lock().unwrap().clear();
}
fn trace() -> Vec<u8> {
    TRACE.lock().unwrap().clone()
}

#[test]
fn siblings_start_before_async_continuation_and_dependent_body() {
    reset();
    unsafe {
        let m = module(suspended, 3, vec![]);
        let dependent = module(left, 2, vec![m]);
        let n = module(sibling, 0, vec![]);
        let root = module(entry, 2, vec![m, dependent, n]);
        evaluate(root);
        assert_eq!(trace(), [1, 2]);
        assert_eq!((*dependent).pending, 1);
        assert_eq!((*root).pending, 2);
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 2, 3, 4, 9]);
        assert_eq!((*root).status, EVALUATED);
    }
}

#[test]
fn diamond_gathers_ancestors_in_async_evaluation_order() {
    reset();
    unsafe {
        let shared = module(suspended, 3, vec![]);
        let l = module(left, 2, vec![shared]);
        let n = module(sibling, 0, vec![]);
        let r = module(right, 2, vec![shared, n]);
        let root = module(entry, 2, vec![l, r]);
        evaluate(root);
        assert!((*l).async_order < (*r).async_order);
        assert_eq!(trace(), [1, 2]);
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 2, 3, 4, 5, 9]);
    }
}

#[test]
fn cycle_back_edge_does_not_wait_for_its_own_root() {
    reset();
    unsafe {
        let a = module(left, 2, vec![]);
        let b = module(suspended, 3, vec![a]);
        request(a, b, 0);
        let n = module(sibling, 0, vec![]);
        let root = module(entry, 2, vec![a, n]);
        evaluate(root);
        assert_eq!((*a).cycle_root, a);
        assert_eq!((*b).cycle_root, a);
        assert_eq!((*b).pending, 0);
        assert_eq!(trace(), [1, 2]);
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 2, 3, 4, 9]);
    }
}

#[test]
fn rejected_tla_rejects_parents_without_running_their_bodies() {
    reset();
    unsafe {
        let m = module(rejected_body, 3, vec![]);
        let dependent = module(left, 2, vec![m]);
        let n = module(sibling, 0, vec![]);
        let root = module(entry, 2, vec![m, dependent, n]);
        evaluate(root);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*root).capability),
            ptr::null(),
            ptr::null(),
        );
        assert_eq!(trace(), [1, 2]);
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 2]);
        assert_eq!((*dependent).status, FAILED);
        assert_eq!((*root).status, FAILED);
        assert_eq!((*root).error, 13.0);
    }
}

#[test]
fn a_ready_synchronous_ancestors_throw_suppresses_later_ancestors() {
    reset();
    unsafe {
        let m = module(suspended, 3, vec![]);
        let bad = module(throws, 2, vec![m]);
        let root = module(entry, 2, vec![bad]);
        evaluate(root);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*root).capability),
            ptr::null(),
            ptr::null(),
        );
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 3]);
        assert_eq!((*root).status, FAILED);
        assert_eq!((*root).error, 17.0);
    }
}

extern "C" fn observe_rejection(c: *const ClosureHeader, _this: JsThis, _v: f64) -> f64 {
    TRACE
        .lock()
        .unwrap()
        .push(js_closure_get_capture_f64(c, 1) as u8);
    UNDEFINED
}
callback_info!(OBSERVE_REJECTION, observe_rejection);

#[test]
fn rejection_settles_independent_parent_capabilities_in_evaluation_order() {
    reset();
    unsafe {
        let m = module(rejected_body, 3, vec![]);
        let first = module(left, 2, vec![m]);
        let second = module(right, 2, vec![m]);
        evaluate(first);
        let one = handler(&OBSERVE_REJECTION, ptr::null_mut(), 4.0);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*first).capability),
            ptr::null(),
            one,
        );
        evaluate(second);
        let two = handler(&OBSERVE_REJECTION, ptr::null_mut(), 5.0);
        promise::then::js_promise_attach_handlers(
            promise_ptr((*second).capability),
            ptr::null(),
            two,
        );
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 4, 5]);
        assert_eq!((*first).status, FAILED);
        assert_eq!((*second).status, FAILED);
    }
}

/// Gives the record a namespace slot, as a module with exports has.
unsafe fn with_namespace(m: *mut AsyncModule, value: f64) {
    (*m).namespace = Box::leak(Box::new(value));
}
fn throws_type_error(m: *mut AsyncModule) -> bool {
    let read = || unsafe { js_async_module_deferred_evaluate(m as i64) };
    match crate::exception::catch_thrown(read) {
        Ok(_) => false,
        Err(error) => {
            crate::error::js_error_is_error(error.value()).to_bits() == crate::value::TAG_TRUE
        }
    }
}

#[test]
fn a_deferred_request_evaluates_only_the_asynchronous_dependencies() {
    reset();
    unsafe {
        let awaits = module(suspended, 3, vec![]);
        let target = module(left, 2, vec![awaits]);
        with_namespace(target, 8.0);
        let root = module(entry, 2, vec![]);
        request(root, target, 1);
        let n = module(sibling, 0, vec![]);
        request(root, n, 0);
        evaluate(root);
        assert_eq!(trace(), [1, 2]);
        assert!(
            throws_type_error(target),
            "its dependency is still awaiting"
        );
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 2, 3, 9], "the target itself is not evaluated");
        assert_eq!(js_async_module_deferred_evaluate(target as i64), 8.0);
        assert_eq!(js_async_module_deferred_evaluate(target as i64), 8.0);
        assert_eq!(trace(), [1, 2, 3, 9, 4], "one read evaluates it once");
    }
}

#[test]
fn a_module_requested_in_both_phases_runs_at_its_eager_request() {
    reset();
    unsafe {
        let both = module(left, 0, vec![]);
        let n = module(sibling, 0, vec![]);
        let root = module(entry, 0, vec![]);
        request(root, both, 1);
        request(root, n, 0);
        request(root, both, 0);
        evaluate(root);
        assert_eq!(trace(), [2, 4, 9]);
    }
}

#[test]
fn a_module_with_top_level_await_is_not_ready_before_it_is_evaluated() {
    reset();
    unsafe {
        let awaits = module(suspended, 3, vec![]);
        with_namespace(awaits, 8.0);
        assert!(throws_type_error(awaits), "linked, with a top-level await");
        assert!(trace().is_empty());
        evaluate(awaits);
        assert!(throws_type_error(awaits), "evaluating-async");
        promise::js_promise_run_microtasks();
        assert_eq!(js_async_module_deferred_evaluate(awaits as i64), 8.0);
        assert_eq!(trace(), [1, 3]);
    }
}

#[test]
fn a_deferred_read_throws_the_evaluation_error_each_time() {
    reset();
    unsafe {
        let bad = module(throws, 0, vec![]);
        with_namespace(bad, 8.0);
        for _ in 0..2 {
            let read = || js_async_module_deferred_evaluate(bad as i64);
            let error = crate::exception::catch_thrown(read).err().unwrap();
            assert_eq!(error.value(), 17.0);
        }
    }
}

#[test]
fn import_defer_settles_after_every_asynchronous_dependency() {
    reset();
    unsafe {
        let one = module(suspended, 3, vec![]);
        let two = module(suspended, 3, vec![]);
        let target = module(left, 2, vec![one, two]);
        let result = promise_ptr(js_async_module_import_defer(target as i64, 8.0));
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [1, 1, 3, 3]);
        assert_eq!(promise::js_promise_state(result), 1);
        assert_eq!(promise::js_promise_value(result), 8.0);

        let failing = module(rejected_body, 3, vec![]);
        let target = module(left, 2, vec![failing]);
        let result = promise_ptr(js_async_module_import_defer(target as i64, 8.0));
        promise::js_promise_mark_internally_handled(result);
        promise::js_promise_run_microtasks();
        assert_eq!(promise::js_promise_state(result), 2);
        assert_eq!(promise::js_promise_reason(result), 13.0);
    }
}

#[test]
fn a_deferred_request_waits_for_the_running_cycle_of_its_target() {
    reset();
    unsafe {
        let member = module(left, 2, vec![]);
        let awaits = module(suspended, 3, vec![]);
        let cycle = module(entry, 2, vec![member, awaits]);
        request(member, cycle, 0);
        evaluate(cycle);
        assert_eq!((*member).status, EVALUATED);
        assert_ne!((*cycle).status, EVALUATED);
        let late = module(sibling, 2, vec![]);
        request(late, member, 1);
        evaluate(late);
        promise::js_promise_run_microtasks();
        assert_eq!(trace(), [4, 1, 3, 9, 2]);
    }
}

#[test]
fn import_defer_rejects_again_after_a_failed_top_level_await() {
    reset();
    unsafe {
        let failing = module(rejected_body, 3, vec![]);
        let target = module(left, 2, vec![failing]);
        for _ in 0..2 {
            let result = promise_ptr(js_async_module_import_defer(target as i64, 8.0));
            promise::js_promise_mark_internally_handled(result);
            promise::js_promise_run_microtasks();
            assert_eq!(promise::js_promise_state(result), 2);
            assert_eq!(promise::js_promise_reason(result), 13.0);
        }
    }
}

#[test]
fn import_defer_takes_the_error_of_a_target_that_already_waits() {
    reset();
    unsafe {
        let awaits = module(suspended, 3, vec![]);
        let target = module(throws, 2, vec![awaits]);
        evaluate(target);
        let result = promise_ptr(js_async_module_import_defer(target as i64, 8.0));
        promise::js_promise_mark_internally_handled(result);
        promise::js_promise_run_microtasks();
        assert_eq!(promise::js_promise_state(result), 2);
        assert_eq!(promise::js_promise_reason(result), 17.0);
    }
}
