//! Iterables: `for-of`, spread and array patterns.

use std::cell::Cell;

use super::bridge;
use super::interp::Flow;
use super::{interp_restore, interp_savepoint, root_get, root_push, roots_truncate};

/// Run `step` for every value of `iterable` until it answers a flow. An array
/// is read in place, its length anew at each step; every other value goes
/// through its iterator, which an early end closes.
pub(super) fn for_each(iterable: f64, mut step: impl FnMut(f64) -> Option<Flow>) -> Flow {
    let source_idx = root_push(iterable);
    if bridge::is_array_value(iterable) {
        let mut index = 0;
        let mut flow = Flow::Normal;
        while index < bridge::array_length(root_get(source_idx)) {
            if let Some(end) = step(bridge::array_get(root_get(source_idx), index)) {
                flow = end;
                break;
            }
            index += 1;
        }
        roots_truncate(source_idx);
        return flow;
    }
    let iter_idx = root_push(crate::symbol::js_get_iterator(iterable));
    let next_idx = root_push(crate::collection_iter::iterator_next_method(root_get(
        iter_idx,
    )));
    // A throw of the iterator itself does not close it.
    let in_step = Cell::new(false);
    let saved = interp_savepoint();
    let ended = crate::exception::trap(|| {
        loop {
            in_step.set(false);
            let value =
                crate::collection_iter::iterator_next_value(root_get(iter_idx), root_get(next_idx));
            in_step.set(true);
            if let Some(end) = step(value?) {
                return Some(end);
            }
        }
    });
    let flow = match ended {
        Some(None) => Flow::Normal,
        Some(Some(end)) => {
            crate::array::js_iterator_close_if_not_done(root_get(iter_idx), bridge::boolean(false));
            end
        }
        None => {
            interp_restore(saved);
            let thrown = crate::exception::pending_exception();
            crate::exception::js_clear_exception();
            if in_step.get() {
                crate::collection_iter::iterator_close_and_rethrow(root_get(iter_idx), thrown);
            }
            crate::exception::rethrow_caught(thrown)
        }
    };
    roots_truncate(source_idx);
    flow
}

/// The values of `iterable` as an array: itself when it is one.
pub(super) fn values(iterable: f64) -> f64 {
    if bridge::is_array_value(iterable) {
        return iterable;
    }
    crate::value::js_nanbox_pointer(crate::array::spread_values(iterable) as i64)
}

/// An array with at least the first `count` values an array pattern takes.
pub(super) fn first_values(iterable: f64, count: usize) -> f64 {
    if bridge::is_array_value(iterable) {
        return iterable;
    }
    let source_idx = root_push(iterable);
    let taken_idx = root_push(bridge::array_new());
    if count == 0 {
        let iter = crate::symbol::js_get_iterator(root_get(source_idx));
        crate::array::js_iterator_close_if_not_done(iter, bridge::boolean(false));
    } else {
        for_each(root_get(source_idx), |value| {
            bridge::array_push_rooted(taken_idx, value);
            (bridge::array_length(root_get(taken_idx)) as usize == count).then_some(Flow::Normal)
        });
    }
    let taken = root_get(taken_idx);
    roots_truncate(source_idx);
    taken
}
