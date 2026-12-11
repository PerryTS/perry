//! Real String iterator objects.
//!
//! Node's `''[Symbol.iterator]()` returns a String Iterator OBJECT exposing a
//! `.next()` returning `{ value, done }`, iterable via `Symbol.iterator`, whose
//! `[[Prototype]]` is `%StringIteratorPrototype%` (chaining to the shared
//! `%IteratorPrototype%`). test262's built-ins/StringIteratorPrototype suite
//! checks this shape.
//!
//! Representation mirrors `array/iter_object.rs`: a regular `ObjectHeader` with
//! a dedicated class id. Iteration is over Unicode CODE POINTS (surrogate pairs
//! collapse to one element, per ECMA-262 §22.1.5), so we materialize the source
//! string into a codepoint array once (field 0, NaN-boxed pointer so the GC
//! scanner keeps it alive) and advance a cursor (field 1).
//!
//! Dispatch lives in `object/native_call_method.rs` via the class-id check next
//! to the array iterator one.

use crate::array::ArrayHeader;
use crate::object::{js_object_alloc, js_object_get_field, js_object_set_field, ObjectHeader};
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer, JSValue, TAG_UNDEFINED};
use crate::StringHeader;

/// Class id reserved for String iterators, in the 0xFFFF prefix reserved for
/// runtime-defined classes.
///
/// #7576: "sits just past the Set iterator id (0xFFFF0008)" was this comment's
/// original wording, and it was copied verbatim onto
/// [`ITERATOR_HELPER_CLASS_ID`], which then claimed the same value. Every
/// dispatch tower matches these ids in a fixed order, so the later arm went
/// unreachable and the whole iterator-helper surface died silently. **The next
/// free id is not "one past the id in the comment above" — check the family**:
/// `iterator_helpers::tests::iterator_class_ids_are_pairwise_distinct`
/// enumerates every one of them and fails on a duplicate.
///
/// [`ITERATOR_HELPER_CLASS_ID`]: crate::iterator_helpers::ITERATOR_HELPER_CLASS_ID
pub const STRING_ITERATOR_CLASS_ID: u32 = 0xFFFF_0009;

unsafe fn alloc_iterator(cp_array: *mut ArrayHeader, prototype: Option<f64>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp_h = scope.root_raw_mut_ptr(cp_array);
    let prototype = prototype.map(|value| scope.root_nanbox_f64(value));
    let obj_h = scope.root_raw_mut_ptr(js_object_alloc(STRING_ITERATOR_CLASS_ID, 2));
    // Field 0: backing codepoint array (NaN-boxed pointer for the GC scanner).
    obj_h.with_mut_ptr(|obj| {
        cp_h.with_mut_ptr::<ArrayHeader, _>(|cp| {
            js_object_set_field(
                obj,
                0,
                JSValue::from_bits(js_nanbox_pointer(cp as i64).to_bits()),
            )
        })
    });
    // Field 1: cursor index, starts at 0.
    obj_h.with_mut_ptr(|obj| js_object_set_field(obj, 1, JSValue::number(0.0)));
    if let Some(prototype) = prototype {
        obj_h.with_mut_ptr(|obj: *mut ObjectHeader| {
            crate::object::prototype_chain::object_set_static_prototype(
                obj as usize,
                prototype.get_nanbox_u64(),
            )
        });
    } else {
        obj_h.with_mut_ptr(|obj| {
            crate::object::attach_iterator_prototype(obj, STRING_ITERATOR_CLASS_ID)
        });
    }
    obj_h.with_mut_ptr::<ObjectHeader, _>(|obj| js_nanbox_pointer(obj as i64))
}

/// `''[Symbol.iterator]()` — build a String iterator over `s`'s code points.
/// Returns a NaN-boxed pointer to the iterator object (or undefined on null).
pub fn string_values_iter(s: *const StringHeader) -> f64 {
    if s.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    unsafe {
        // Use the bounded WTF-8 iterator shared with string spread. A JS
        // string may contain lone surrogates, so `str::chars()`-based
        // materialization would reject the entire payload and produce an
        // empty iterator.
        let cp_array = crate::string::js_string_to_char_array(s as i64) as *mut ArrayHeader;
        alloc_iterator(cp_array, None)
    }
}

/// Native method creation realm selects the actual prototype before allocation.
#[cfg(feature = "native-host-objects")]
pub(crate) fn string_values_iter_with_prototype(s: *const StringHeader, prototype: f64) -> f64 {
    assert!(!s.is_null());
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_string_ptr(s);
    let prototype = scope.root_nanbox_f64(prototype);
    let array = source.with_const_ptr(|s: *const StringHeader| {
        crate::string::js_string_to_char_array(s as i64) as *mut ArrayHeader
    });
    unsafe { alloc_iterator(array, Some(prototype.get_nanbox_f64())) }
}

/// Build the `{ value, done }` iterator-result object. Mirrors
/// `array/iter_object.rs::make_iter_result`.
// #7564: was a local five-allocation copy with unrooted intermediates.
use crate::iter_result::make_iter_result;

/// Dispatch `.next()` / `[Symbol.iterator]()` on a String iterator object.
pub unsafe fn dispatch_string_iterator_method(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
) -> f64 {
    dispatch_string_iterator_method_inner(
        iter_obj,
        method_name,
        true,
        crate::iter_result::IterResultTarget::Object,
    )
}

/// Builtin advance only — the canonical prototype thunk's entry (#9019);
/// see `dispatch_array_iterator_method_builtin` for the recursion rationale.
pub(crate) unsafe fn dispatch_string_iterator_method_builtin(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
) -> f64 {
    dispatch_string_iterator_method_inner(
        iter_obj,
        method_name,
        false,
        crate::iter_result::IterResultTarget::Object,
    )
}

unsafe fn dispatch_string_iterator_method_inner(
    iter_obj: *mut ObjectHeader,
    method_name: &str,
    honor_override: bool,
    target: crate::iter_result::IterResultTarget,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter_h = scope.root_nanbox_f64(js_nanbox_pointer(iter_obj as i64));
    let iter_obj = || js_nanbox_get_pointer(iter_h.get_nanbox_f64()) as *mut ObjectHeader;
    match method_name {
        "next" => {
            if honor_override {
                if let Some(result) = crate::object::call_overridden_iterator_next(
                    iter_obj(),
                    STRING_ITERATOR_CLASS_ID,
                ) {
                    return result;
                }
            }
            let backing = f64::from_bits(js_object_get_field(iter_obj(), 0).bits());
            let arr_h = scope.root_nanbox_f64(backing);
            let arr = || js_nanbox_get_pointer(arr_h.get_nanbox_f64()) as *const ArrayHeader;
            let idx = f64::from_bits(js_object_get_field(iter_obj(), 1).bits()) as u32;
            let len = if arr_h.get_nanbox_u64() == TAG_UNDEFINED || arr().is_null() {
                0
            } else {
                crate::array::js_array_length(arr())
            };
            if idx >= len {
                // Completed iterators keep their brand/cursor, not the backing.
                js_object_set_field(iter_obj(), 0, JSValue::undefined());
                return crate::iter_result::emit_iter_result(
                    target,
                    crate::iter_result::IterResultOrder::ValueDone,
                    JSValue::undefined(),
                    true,
                );
            }
            js_object_set_field(iter_obj(), 1, JSValue::number((idx + 1) as f64));
            let elem = crate::array::js_array_get_f64(arr(), idx);
            crate::iter_result::emit_iter_result(
                target,
                crate::iter_result::IterResultOrder::ValueDone,
                JSValue::from_bits(elem.to_bits()),
                false,
            )
        }
        "Symbol.iterator" | "@@iterator" => js_nanbox_pointer(iter_obj() as i64),
        "return" | "throw" => make_iter_result(JSValue::undefined(), true),
        _ => f64::from_bits(TAG_UNDEFINED),
    }
}

pub(crate) unsafe fn dispatch_string_iterator_step(
    obj: *mut ObjectHeader,
    out: *mut crate::iter_result::IteratorStep,
) {
    dispatch_string_iterator_method_inner(
        obj,
        "next",
        false,
        crate::iter_result::IterResultTarget::Step(out),
    );
}
