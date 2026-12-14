//! The Promise.all element reaction in the element's own reaction slot
//! (R-ALL-SLOT; ECMA-262 PerformPromiseAll step 4.d-4.r).
//!
//! When `Promise.all` runs on the intrinsic `Promise` with the intrinsic
//! `Promise.resolve` and an element resolves to a native promise whose `then`
//! is the intrinsic one, the element's resolve-element function, its
//! `[[AlreadyCalled]]` record and the derived promise `then` would return are
//! unreachable by program code (`spec_combinators::perform` proves that before
//! it takes the direct arm). The element reaction then needs only its
//! `[[Index]]`, the call's values array, its remaining-elements counter and
//! its result capability. When the pending element's reaction slot is empty
//! (the test the Await reaction uses, `await_reaction::can_attach`), the slot
//! names them itself, as the Await reaction names its activation:
//!
//! - `on_fulfilled` and `on_rejected` stay null,
//! - `next` holds the call's result promise (a traced Promise edge),
//! - the pending reason word, unused while pending, holds the call's state
//!   array `[remaining, reject latch, values]` as a traced JSValue,
//! - the pending fulfillment word holds `index + 1` as a plain number, never
//!   zero, never a pointer box. It is the discriminant: no other reaction form
//!   leaves both handlers null with a non-zero fulfillment word (`then()` with
//!   no handlers and the adoption edge keep it zero; the Await reaction sets
//!   both handlers).
//!
//! Every field is one a collector already traces for a Promise
//! (`gc/layout_slot_visit.rs`, `GcRewriteDescriptorKind::Promise`), and the
//! three stores have no allocation or safepoint between them.
//!
//! Settlement takes the index where `await_reaction::take_token` takes its
//! token, before the fulfillment word is written; the state array moves with
//! the pending completion word (`step_completion`: reason on fulfillment,
//! value on rejection), and the reaction becomes the same
//! `Task::PromiseAll` job the owned-state list would have queued, in the
//! slot reaction's place in the queue.
//!
//! The slot form is first among the promise's slot and overflow reactions,
//! and every owned-state `ALL_STATES` record precedes it. So when a later
//! reaction wants the slot while no overflow reaction exists, the record moves
//! to the end of that list (`yield_slot`) without changing any order. An
//! async generator's step completion needs the reason word: the record then
//! becomes the equivalent ordered closure pair in the same slot (`to_closures`).

use super::combinators::PromiseAllState;
use super::then::{
    store_promise_closure_slot, store_promise_jsvalue_slot, store_promise_next_slot,
};
use super::{owned_state, Promise, PromiseState, Task};
use crate::array::ArrayHeader;

/// The state array's slot holding the call's values array.
pub(crate) const STATE_VALUES: u32 = 2;
/// Slots of the Promise.all state array: remaining, reject latch, values.
pub(crate) const STATE_LEN: u32 = 3;

#[inline]
fn boxed<T>(ptr: *const T) -> f64 {
    crate::value::js_nanbox_pointer(ptr as i64)
}

#[inline]
fn unboxed<T>(word: f64) -> *mut T {
    crate::value::js_nanbox_get_pointer(word) as *mut T
}

/// The slot holds a Promise.all element reaction. Meaningful while pending.
#[inline]
pub(super) unsafe fn holds(promise: *mut Promise) -> bool {
    (*promise).on_fulfilled.is_null()
        && (*promise).on_rejected.is_null()
        && !(*promise).next.is_null()
        && (*promise).value.to_bits() != 0
}

#[inline]
pub(crate) fn holds_pending(promise: *mut Promise) -> bool {
    !promise.is_null() && unsafe { (*promise).state == PromiseState::Pending && holds(promise) }
}

/// Store `state` in the empty slot of the pending `promise`. False, and
/// nothing written, when the slot cannot take it: the caller keeps the
/// owned-state list.
pub(super) fn try_attach(promise: *mut Promise, state: PromiseAllState) -> bool {
    if !super::await_reaction::can_attach(promise)
        || state.result_promise.is_null()
        || state.state_arr.is_null()
    {
        return false;
    }
    unsafe {
        if (*promise).reason.to_bits() != 0
            || (*state.state_arr).length < STATE_LEN
            || crate::array::js_array_get_f64(state.state_arr, STATE_VALUES).to_bits()
                != boxed(state.results_arr).to_bits()
        {
            return false;
        }
        store_promise_jsvalue_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).reason),
            boxed(state.state_arr),
        );
        store_promise_jsvalue_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).value),
            state.index as f64 + 1.0,
        );
        store_promise_next_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).next),
            state.result_promise,
        );
    }
    true
}

/// Called by settlement while `promise` is still pending, after
/// `take_token` found no Await reaction and before the result word is
/// written: take the element index, clearing the fulfillment word.
#[inline]
pub(super) unsafe fn take_index(promise: *mut Promise) -> Option<u32> {
    if !holds(promise) {
        return None;
    }
    let word = (*promise).value;
    store_promise_jsvalue_slot(promise, std::ptr::addr_of_mut!((*promise).value), 0.0);
    Some((word - 1.0) as u32)
}

/// Queue the element job for a settled `promise` whose slot held the reaction
/// of element `index`, and empty the slot. The state array is in the pending
/// completion's word: reason on fulfillment, value on rejection.
pub(super) fn enqueue(
    queue: &mut std::collections::VecDeque<Task>,
    promise: *mut Promise,
    index: u32,
    value: f64,
    fulfilled: bool,
    context: crate::async_context::AsyncContextSnapshot,
) {
    use super::job_queue::EnqueuePromiseJob;
    unsafe {
        let word = if fulfilled {
            std::ptr::addr_of_mut!((*promise).reason)
        } else {
            std::ptr::addr_of_mut!((*promise).value)
        };
        let state_arr: *mut ArrayHeader = unboxed(*word);
        // The queue is a scanned root; the slot stops naming these below.
        queue.enqueue_promise_job(Task::PromiseAll(
            PromiseAllState {
                result_promise: (*promise).next,
                results_arr: unboxed(crate::array::js_array_get_f64(state_arr, STATE_VALUES)),
                state_arr,
                index,
            },
            value,
            fulfilled,
            context,
        ));
        // Load-bearing order: this must clear the completion word before the caller runs
        // complete_step, which treats a non-zero word as a pending completion to run.
        store_promise_jsvalue_slot(promise, word, 0.0);
        store_promise_next_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).next),
            std::ptr::null_mut(),
        );
    }
}

/// Read the record of a slot that `holds` one.
unsafe fn read(promise: *mut Promise) -> PromiseAllState {
    let state_arr: *mut ArrayHeader = unboxed((*promise).reason);
    PromiseAllState {
        result_promise: (*promise).next,
        results_arr: unboxed(crate::array::js_array_get_f64(state_arr, STATE_VALUES)),
        state_arr,
        index: ((*promise).value - 1.0) as u32,
    }
}

unsafe fn clear(promise: *mut Promise) {
    store_promise_jsvalue_slot(promise, std::ptr::addr_of_mut!((*promise).value), 0.0);
    store_promise_jsvalue_slot(promise, std::ptr::addr_of_mut!((*promise).reason), 0.0);
    store_promise_next_slot(
        promise,
        std::ptr::addr_of_mut!((*promise).next),
        std::ptr::null_mut(),
    );
}

/// A later reaction wants the slot. When the slot holds a Promise.all element
/// reaction and no overflow reaction follows it, move the record to the end of
/// the owned-state list (whose records all precede it) and free the slot.
/// True when the slot was freed.
pub(crate) fn yield_slot(promise: *mut Promise) -> bool {
    if !holds_pending(promise) {
        return false;
    }
    unsafe {
        if !owned_state::state_list(promise, owned_state::OVERFLOW).is_null() {
            return false;
        }
        // The record's pointers stay in the traced slot until the list holds
        // them; `push_record` moves nothing while it allocates.
        let _no_move = crate::gc::GcSuppressScope::new();
        super::combinators::park_all_state(promise, read(promise));
        clear(promise);
    }
    true
}

/// The pending completion of an async generator step needs the reason word:
/// turn the slot's element reaction into the equivalent ordered closure pair,
/// in the same slot. Returns the promise's current address.
pub(crate) fn to_closures(promise: *mut Promise) -> *mut Promise {
    use super::combinators::{
        promise_all_ordered_fulfill_handler, promise_all_ordered_reject_handler,
    };
    use crate::closure::{closure_set_capture_ref, js_closure_alloc, js_closure_set_capture_f64};
    let scope = crate::gc::RuntimeHandleScope::new();
    // The slot keeps the record traced across both allocations; it is read
    // after them, from the promise's current address.
    let promise_h = scope.root_raw_mut_ptr(promise);
    let fulfill_h = scope.root_nanbox_f64(boxed(js_closure_alloc(
        crate::fn_info!(promise_all_ordered_fulfill_handler, 1),
        4,
    )));
    let reject_h = scope.root_nanbox_f64(boxed(js_closure_alloc(
        crate::fn_info!(promise_all_ordered_reject_handler, 1),
        2,
    )));
    promise_h.with_mut_ptr::<Promise, _>(|promise| unsafe {
        let state = read(promise);
        let fulfill: *mut crate::closure::ClosureHeader = unboxed(fulfill_h.get_nanbox_f64());
        closure_set_capture_ref(fulfill, 0, state.result_promise as i64);
        closure_set_capture_ref(fulfill, 1, state.results_arr as i64);
        closure_set_capture_ref(fulfill, 2, state.state_arr as i64);
        js_closure_set_capture_f64(fulfill, 3, state.index as f64);
        let reject: *mut crate::closure::ClosureHeader = unboxed(reject_h.get_nanbox_f64());
        closure_set_capture_ref(reject, 0, state.result_promise as i64);
        closure_set_capture_ref(reject, 1, state.state_arr as i64);
        store_promise_closure_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).on_fulfilled),
            fulfill,
        );
        store_promise_closure_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).on_rejected),
            reject,
        );
        clear(promise);
        promise
    })
}

#[cfg(test)]
#[path = "all_slot_tests.rs"]
mod tests;
