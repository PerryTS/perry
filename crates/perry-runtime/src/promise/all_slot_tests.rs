//! Unit tests for `all_slot.rs`: the Promise.all element reaction held in the
//! element's own reaction slot.
use super::*;
use crate::array::{js_array_alloc, js_array_get_f64, js_array_set_f64};
use crate::gc::RuntimeHandleScope;
use crate::promise::combinators::js_promise_all;
use crate::promise::then::{
    js_promise_new, js_promise_reject, js_promise_resolve, js_promise_then,
};
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer};
use std::cell::Cell;

thread_local! {
    static COMPLETIONS: Cell<u32> = const { Cell::new(0) };
}

fn reset() {
    super::super::TASK_QUEUE.with(|q| q.borrow_mut().clear());
    COMPLETIONS.with(|c| c.set(0));
}

fn run_microtasks() {
    for _ in 0..100 {
        if crate::promise::js_promise_run_microtasks() == 0 {
            break;
        }
    }
}

fn inputs(values: &[f64]) -> *mut ArrayHeader {
    let arr = js_array_alloc(values.len() as u32);
    unsafe {
        (*arr).length = values.len() as u32;
    }
    for (i, v) in values.iter().enumerate() {
        js_array_set_f64(arr, i as u32, *v);
    }
    arr
}

fn boxed_promise(p: *mut Promise) -> f64 {
    js_nanbox_pointer(p as i64)
}

fn values_of(all: *mut Promise) -> Vec<f64> {
    let arr = js_nanbox_get_pointer(crate::promise::js_promise_value(all)) as *const ArrayHeader;
    (0..crate::array::js_array_length(arr))
        .map(|i| js_array_get_f64(arr, i))
        .collect()
}

extern "C" fn noop(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    0.0
}

extern "C" fn count_completion(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
    _fulfilled: f64,
) -> f64 {
    COMPLETIONS.with(|c| c.set(c.get() + 1));
    0.0
}

fn noop_closure() -> crate::promise::ClosurePtr {
    crate::closure::js_closure_alloc(crate::fn_info!(noop, 1), 0)
}

#[test]
fn pending_element_takes_the_empty_slot_and_parks_no_list() {
    reset();
    let p = js_promise_new();
    let all = js_promise_all(inputs(&[boxed_promise(p), 2.0]));
    unsafe {
        assert!(holds_pending(p), "the element reaction is in the slot");
        assert_eq!((*p).next, all);
        assert!(
            crate::object::cell_meta::promise_cell_meta(p).is_null(),
            "no metadata edge, no owned-state bag"
        );
        assert_eq!(owned_state::record_count(p, owned_state::ALL_STATES, 4), 0);
        // The Await reaction's reader does not see an activation token here.
        assert!(super::super::await_reaction::take_token(p).is_none());
        assert!(!super::super::await_reaction::can_attach(p));
    }
    js_promise_resolve(p, 5.0);
    unsafe {
        assert!((*p).next.is_null(), "settlement empties the slot");
        assert_eq!(
            (*p).reason.to_bits(),
            0,
            "the state word is cleared before completion"
        );
    }
    run_microtasks();
    assert_eq!(crate::promise::js_promise_state(all), 1);
    assert_eq!(values_of(all), vec![5.0, 2.0]);
}

#[test]
fn rejected_element_rejects_the_result_and_leaves_no_word_behind() {
    reset();
    let p = js_promise_new();
    let q = js_promise_new();
    let all = js_promise_all(inputs(&[boxed_promise(p), boxed_promise(q)]));
    js_promise_reject(p, 7.0);
    unsafe {
        assert_eq!(
            (*p).value.to_bits(),
            0,
            "the moved state word is consumed by the job"
        );
        assert!((*p).next.is_null());
    }
    run_microtasks();
    assert_eq!(crate::promise::js_promise_state(all), 2);
    assert_eq!(crate::promise::js_promise_reason(all), 7.0);
    // The other element still settles through its slot; the result ignores it.
    js_promise_resolve(q, 1.0);
    run_microtasks();
    assert_eq!(crate::promise::js_promise_reason(all), 7.0);
}

#[test]
fn later_then_takes_the_slot_after_the_record_moves_to_the_list() {
    reset();
    let p = js_promise_new();
    let all = js_promise_all(inputs(&[boxed_promise(p)]));
    let f = noop_closure();
    js_promise_then(p, f, std::ptr::null());
    unsafe {
        assert!(!holds_pending(p));
        assert_eq!((*p).on_fulfilled, f as crate::promise::ClosurePtr);
        assert_eq!(owned_state::record_count(p, owned_state::ALL_STATES, 4), 1);
    }
    js_promise_resolve(p, 3.0);
    run_microtasks();
    assert_eq!(values_of(all), vec![3.0]);
}

#[test]
fn shared_pending_element_keeps_every_call() {
    reset();
    let p = js_promise_new();
    let a = js_promise_all(inputs(&[boxed_promise(p), 1.0]));
    let b = js_promise_all(inputs(&[boxed_promise(p), boxed_promise(p)]));
    unsafe {
        // `a` moved to the list when `b`'s first element wanted the slot; the
        // last element is in the slot.
        assert_eq!(owned_state::record_count(p, owned_state::ALL_STATES, 4), 2);
        assert!(holds_pending(p));
    }
    js_promise_resolve(p, 9.0);
    run_microtasks();
    assert_eq!(values_of(a), vec![9.0, 1.0]);
    assert_eq!(values_of(b), vec![9.0, 9.0]);
}

#[test]
fn slot_stays_when_an_overflow_reaction_follows_it() {
    reset();
    let p = js_promise_new();
    let all = js_promise_all(inputs(&[boxed_promise(p)]));
    // Adoption of a pending promise whose slot is taken adds an overflow
    // reaction without touching the slot.
    let outer = js_promise_new();
    crate::promise::then::js_promise_resolve_with_promise(outer, p);
    js_promise_then(p, noop_closure(), std::ptr::null());
    unsafe {
        assert!(
            holds_pending(p),
            "moving the record would reorder it after overflow"
        );
        assert_eq!(owned_state::record_count(p, owned_state::ALL_STATES, 4), 0);
        assert_eq!(owned_state::record_count(p, owned_state::OVERFLOW, 4), 2);
    }
    js_promise_resolve(p, 4.0);
    run_microtasks();
    assert_eq!(values_of(all), vec![4.0]);
    assert_eq!(crate::promise::js_promise_value(outer), 4.0);
}

#[test]
fn step_completion_turns_the_slot_into_the_ordered_closure_pair() {
    reset();
    let p = js_promise_new();
    let all = js_promise_all(inputs(&[boxed_promise(p), 1.0]));
    let completion = crate::closure::js_closure_alloc(crate::fn_info!(count_completion, 2), 0);
    crate::promise::step_completion::attach_step_completion(p, completion);
    unsafe {
        assert!(!holds_pending(p));
        assert!(!(*p).on_fulfilled.is_null() && !(*p).on_rejected.is_null());
        assert_ne!((*p).on_fulfilled, (*p).on_rejected);
        assert!((*p).next.is_null());
        assert_eq!((*p).value.to_bits(), 0);
    }
    js_promise_resolve(p, 6.0);
    run_microtasks();
    assert_eq!(COMPLETIONS.with(Cell::get), 1);
    assert_eq!(values_of(all), vec![6.0, 1.0]);
}

#[test]
fn moving_collections_between_attach_settle_and_job() {
    let _gc = crate::promise::combinators::gc_tests::moving_gc();
    // The job queue is a scanned root of the runtime; register it here.
    crate::gc::gc_register_mutable_root_scanner(crate::promise::scan_promise_roots_mut);
    reset();
    let scope = RuntimeHandleScope::new();
    let p = scope.root_nanbox_f64(boxed_promise(js_promise_new()));
    let q = scope.root_nanbox_f64(boxed_promise(js_promise_new()));
    let arr = inputs(&[p.get_nanbox_f64(), q.get_nanbox_f64(), 8.0]);
    let all = scope.root_nanbox_f64(boxed_promise(js_promise_all(arr)));
    let before = [p.get_nanbox_f64().to_bits(), all.get_nanbox_f64().to_bits()];

    // Between attach and settle: the slot's result edge and state word move.
    crate::gc::gc_collect_minor();
    assert!(
        crate::gc::kept_in_place(p.get_nanbox_f64().to_bits(), before[0]),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(all.get_nanbox_f64().to_bits(), before[1]),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let live = |h: &crate::gc::RuntimeHandle<'_>| {
        js_nanbox_get_pointer(h.get_nanbox_f64()) as *mut Promise
    };
    assert!(holds_pending(live(&p)));
    assert_eq!(
        unsafe { (*live(&p)).next },
        live(&all),
        "the result edge was rewritten"
    );

    js_promise_resolve(live(&p), 1.0);
    js_promise_resolve(live(&q), 2.0);
    // Between settle and the element jobs: the queued state moves.
    crate::gc::gc_collect_minor();
    run_microtasks();
    assert_eq!(crate::promise::js_promise_state(live(&all)), 1);
    assert_eq!(values_of(live(&all)), vec![1.0, 2.0, 8.0]);
}
