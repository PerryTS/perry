//! Moving-GC regression for the generic array-like callback loops (#8082).
//!
//! The forced-moving Next production gate caught `js_arraylike_map` writing a
//! mapped element through a pre-collection pointer into mprotect-poisoned
//! retired from-space: the callback allocated, a copying minor moved the
//! result array, and the loop kept the element pointer it had derived before
//! the call. This test plants that exact collection point — a callback that
//! runs a copying minor on every invocation — and asserts the loop observes
//! the relocated receiver and still assembles the correct result.

use super::super::super::*;
use super::super::support::*;

extern "C" fn collect_then_double(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    _index: f64,
    _recv: f64,
) -> f64 {
    crate::gc::gc_collect_minor();
    value * 2.0
}
