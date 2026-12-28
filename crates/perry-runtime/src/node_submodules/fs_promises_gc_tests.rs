//! `fs/promises` settles through `promise_value`, which creates a promise
//! (running `promiseHooks` init hooks, which can collect) while it holds the
//! value. The test makes the hook run a moving minor, asserts that the value
//! moved, and poisons the from-space so a stale address cannot pass.
use super::*;
use crate::closure::ClosureHeader;
use crate::gc::RuntimeHandleScope;
use std::cell::Cell;

thread_local! {
    static HOOK_CALLS: Cell<usize> = const { Cell::new(0) };
}

fn boxed<T>(ptr: *const T) -> f64 {
    crate::value::js_nanbox_pointer(ptr as i64)
}

/// `promiseHooks.onInit`: collects on its first call only.
extern "C" fn collecting_init_hook(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _promise: f64,
    _parent: f64,
) -> f64 {
    if HOOK_CALLS.with(|count| count.replace(count.get() + 1)) == 0 {
        crate::gc::gc_collect_minor();
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
