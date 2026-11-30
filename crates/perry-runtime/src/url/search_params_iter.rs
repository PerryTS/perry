//! The URLSearchParams iterator (WHATWG URL, "URLSearchParams" interface:
//! `iterable<USVString, USVString>`; WebIDL "default iterator objects").
//!
//! `entries()`, `keys()`, `values()` and `[Symbol.iterator]()` return an
//! object whose [[Prototype]] is `%URLSearchParamsIteratorPrototype%` (its
//! `@@toStringTag` is "URLSearchParams Iterator"). The object holds its
//! target, a kind and an index, and each `next()` reads the target's list as
//! it is at that step, so a pair appended or deleted during iteration is seen
//! by the steps that follow. There is no "done" latch: WebIDL's `next` only
//! compares the index with the list's current size.
//!
//! Representation: an ordinary object with the brand
//! [`URL_SEARCH_PARAMS_ITERATOR_CLASS_ID`] and three reserved fields: the
//! target (the native params; a `class X extends URLSearchParams` instance
//! is resolved to its backing once, when the iterator is made), the index and
//! the kind. All three are traced fields.

use crate::gc::RuntimeHandleScope;
use crate::iter_result::{emit_iter_result, IterResultOrder, IterResultTarget, IteratorStep};
use crate::object::{js_object_alloc, js_object_get_field, js_object_set_field, ObjectHeader};
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer, JSValue};

/// Brand of a URLSearchParams iterator, in the runtime class band.
pub const URL_SEARCH_PARAMS_ITERATOR_CLASS_ID: u32 = 0xFFFF_000D;

const TARGET: u32 = 0;
const INDEX: u32 = 1;
const KIND: u32 = 2;
/// The reserved fields (`object/reserved_floor.rs`).
pub(crate) const FIELD_COUNT: u32 = 3;

/// The iteration kinds of WebIDL's default iterator.
pub(crate) const KIND_KEYS: i32 = 0;
pub(crate) const KIND_VALUES: i32 = 1;
pub(crate) const KIND_ENTRIES: i32 = 2;

/// A new iterator of `kind` over the list of `params`.
pub(crate) fn url_search_params_iterator(params: *mut ObjectHeader, kind: i32) -> f64 {
    let target = super::search_params::resolve_search_params_receiver(params);
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(js_nanbox_pointer(target as i64));
    // The prototype's lazy setup can collect: build it before the iterator.
    crate::object::ensure_url_search_params_iterator_prototype();
    let iter = scope.root_raw_mut_ptr(js_object_alloc(
        URL_SEARCH_PARAMS_ITERATOR_CLASS_ID,
        FIELD_COUNT,
    ));
    let iter_ptr = || iter.with_mut_ptr::<ObjectHeader, _>(|it| it);
    js_object_set_field(
        iter_ptr(),
        TARGET,
        JSValue::from_bits(target.get_nanbox_f64().to_bits()),
    );
    js_object_set_field(iter_ptr(), INDEX, JSValue::number(0.0));
    js_object_set_field(iter_ptr(), KIND, JSValue::number(f64::from(kind)));
    crate::object::attach_iterator_prototype(iter_ptr(), URL_SEARCH_PARAMS_ITERATOR_CLASS_ID);
    js_nanbox_pointer(iter_ptr() as i64)
}

/// `%URLSearchParamsIteratorPrototype%.next` on a branded `iter`.
pub(crate) unsafe fn url_search_params_iterator_next(iter: *mut ObjectHeader) -> f64 {
    advance(iter, IterResultTarget::Object)
}

/// The native step of a for-of whose captured `next` is the intrinsic one.
pub(crate) unsafe fn url_search_params_iterator_step(
    iter: *mut ObjectHeader,
    out: *mut IteratorStep,
) {
    advance(iter, IterResultTarget::Step(out));
}

/// One WebIDL default-iterator step: the pair at the index of the target's
/// current list, or done when the index is past its end.
unsafe fn advance(iter: *mut ObjectHeader, target: IterResultTarget) -> f64 {
    let field = |obj: *mut ObjectHeader, slot: u32| {
        f64::from_bits(js_object_get_field(obj, slot).bits())
    };
    let params = js_nanbox_get_pointer(field(iter, TARGET)) as *mut ObjectHeader;
    let index = field(iter, INDEX) as u32;
    let kind = field(iter, KIND) as i32;
    let Some((name, value)) = super::search_params::stored_pair_at(params, index) else {
        return emit_iter_result(target, IterResultOrder::DoneValue, JSValue::undefined(), true);
    };
    js_object_set_field(iter, INDEX, JSValue::number(f64::from(index + 1)));
    let result = match kind {
        KIND_KEYS => name,
        KIND_VALUES => value,
        _ => super::search_params::fresh_pair(name, value),
    };
    emit_iter_result(
        target,
        IterResultOrder::DoneValue,
        JSValue::from_bits(result.to_bits()),
        false,
    )
}
