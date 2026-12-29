//! #2879 / #7574: a %TypedArray% receiver that reaches an `Array.prototype`
//! **in-place mutator** must land on the element-typed `js_typed_array_*`
//! implementation, not fall off the end of the plain-array helper.
//!
//! ## Why this file exists
//!
//! Codegen deliberately routes typed-array receivers through the generic
//! `js_array_*` helpers — `is_array_expr` (perry-codegen
//! `type_analysis/predicates.rs`) answers `true` for `Int32Array` &co. on the
//! #3148 contract that each helper re-dispatches on
//! `lookup_typed_array_kind`. Around forty helpers in this module implement
//! their half of that contract.
//!
//! Those delegations must come BEFORE the shared `clean_arr_ptr` funnel, which since #7574
//! rejects every *tracked non-array* GC object; every typed array is a tracked
//! `GC_TYPE_TYPED_ARRAY` allocation. A delegation after the funnel is unreachable: the
//! in-place mutators return at `arr.is_null()`, so `fill`, `reverse` and `copyWithin` would
//! silently do nothing, with no error and no diagnostic.
//!
//! `clean_arr_ptr`'s rejection is correct and stays — a `TypedArrayHeader`'s
//! raw storage must never be read as boxed f64 `ArrayHeader` slots. The ORDER matters:
//! `typed_array_receiver` answers the "is this a
//! typed array?" question up front, from the raw (possibly NaN-boxed) argument.
//!
//! ## What each test asserts, and how it can fail
//!
//! * `clean_arr_ptr_still_rejects_a_typed_array_receiver` pins the
//!   *precondition*. If it ever goes green-by-accident (clean starts accepting
//!   typed arrays) the fix below is redundant and the type-confusion #7574
//!   closed is back — so this test failing is a signal to re-read the guard,
//!   not to delete the test.
//! * every mutator test asserts a **narrower-than-f64 element width** was
//!   used, by storing a value that only survives per-kind truncation
//!   (`70000 & 0xFFFF == 4464` for `Uint16Array`). A regression that
//!   memcpy'd raw f64 slots, or that no-op'd, fails that assertion — so the
//!   test cannot pass while merely "not throwing" (CLAUDE.md's fourth way a
//!   gate cannot fail).
//! * the plain-`Array` controls prove the typed pre-check did not hijack the
//!   ordinary path.

use super::*;
use crate::array::{
    js_array_alloc, js_array_copy_within, js_array_fill, js_array_fill_range, js_array_push_f64,
    js_array_reverse,
};
use crate::typedarray::{TypedArrayHeader, js_typed_array_get, js_typed_array_set};

fn data_view_receiver() -> *mut crate::buffer::BufferHeader {
    let value = crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::DataView, &[0; 4]);
    crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut()
}

/// `Uint16Array` (kind 4 per `elem_size_for_kind`) — 2-byte elements, so a
/// value above 0xFFFF proves the store went through the per-kind accessor.
const UINT16: u8 = crate::typedarray::KIND_UINT16;
/// `Int32Array` — 4-byte elements, and signed, so 0x8000_0000 reads back
/// negative only if the element width was honoured.
const INT32: u8 = crate::typedarray::KIND_INT32;

fn typed(kind: u8, values: &[f64]) -> *mut TypedArrayHeader {
    let ta = crate::typedarray::typed_array_alloc(kind, values.len() as u32);
    for (i, v) in values.iter().enumerate() {
        js_typed_array_set(ta, i as i32, *v);
    }
    ta
}

fn read_back(ta: *mut TypedArrayHeader, len: usize) -> Vec<f64> {
    (0..len).map(|i| js_typed_array_get(ta, i as i32)).collect()
}

/// A typed array handed to a plain-array helper, exactly as codegen emits it.
fn as_array(ta: *mut TypedArrayHeader) -> *mut ArrayHeader {
    ta as *mut ArrayHeader
}

#[test]
fn clean_arr_ptr_still_rejects_a_typed_array_receiver() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);

    // The registry probe the #3148 delegations key on works fine — so a dead
    // delegation is never "the typed array wasn't registered".
    assert!(
        crate::typedarray::lookup_typed_array_kind(ta as usize).is_some(),
        "a freshly allocated typed array must be registered, or the probe \
         below proves nothing about ordering"
    );

    // ...and yet the shared receiver funnel rejects it, because it is a
    // tracked GC_TYPE_TYPED_ARRAY object rather than a GC_TYPE_ARRAY one.
    // This is WHY every post-clean typed branch was unreachable.
    assert!(
        crate::array::header::clean_arr_ptr_mut(as_array(ta)).is_null(),
        "clean_arr_ptr must keep rejecting a TypedArrayHeader (#7574) — the \
         typed pre-check exists precisely because it does"
    );
}

#[test]
fn js_array_fill_fills_a_typed_array_receiver_element_typed() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_fill(as_array(ta), 70000.0);
    assert!(!out.is_null(), "fill must return its receiver, not null");
    // 70000 truncated to 16 bits == 4464: proof the per-kind store ran.
    assert_eq!(read_back(ta, 4), vec![4464.0, 4464.0, 4464.0, 4464.0]);
}

#[test]
fn js_array_fill_range_fills_only_the_requested_range() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    js_array_fill_range(as_array(ta), 9.0, 0.0, 2.0);
    assert_eq!(
        read_back(ta, 4),
        vec![9.0, 9.0, 3.0, 4.0],
        "a 3-arg fill must respect [start, end) — filling the whole array is \
         the failure mode the range plumbing exists to prevent"
    );

    // Negative indices count from the end, and +Infinity (codegen's absent-end
    // sentinel) clamps to length.
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    js_array_fill_range(as_array(ta), 7.0, -2.0, f64::INFINITY);
    assert_eq!(read_back(ta, 4), vec![1.0, 2.0, 7.0, 7.0]);
}

#[test]
fn js_array_reverse_reverses_a_typed_array_receiver() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(INT32, &[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_reverse(as_array(ta));
    assert!(!out.is_null(), "reverse must return its receiver, not null");
    assert_eq!(read_back(ta, 4), vec![4.0, 3.0, 2.0, 1.0]);

    // Odd length: the middle element stays put.
    let ta = typed(INT32, &[1.0, 2.0, 3.0, 4.0, 5.0]);
    js_array_reverse(as_array(ta));
    assert_eq!(read_back(ta, 5), vec![5.0, 4.0, 3.0, 2.0, 1.0]);
}

#[test]
fn js_array_copy_within_copies_typed_elements() {
    let _serialized = crate::array::test_serialize();
    // `c.copyWithin(0, 2)` — no end argument (has_end == 0 means "to length").
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_copy_within(as_array(ta), 0.0, 2.0, 0, 0.0);
    assert!(
        !out.is_null(),
        "copyWithin must return its receiver, not null"
    );
    assert_eq!(read_back(ta, 4), vec![3.0, 4.0, 3.0, 4.0]);

    // Negative target/start, and an out-of-range end that clamps to length.
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    js_array_copy_within(as_array(ta), -2.0, -4.0, 1, 99.0);
    assert_eq!(read_back(ta, 4), vec![1.0, 2.0, 1.0, 2.0]);
}

#[test]
fn typed_mutators_honour_the_element_width_not_raw_f64_slots() {
    let _serialized = crate::array::test_serialize();
    // 0x8000_0000 into an Int32Array reads back as i32::MIN. A plain-array
    // f64-slot path would return 2147483648, and a no-op would return 0 —
    // both distinguishable, which is what makes this a live-subject check.
    let ta = typed(INT32, &[0.0, 0.0]);
    js_array_fill(as_array(ta), 2147483648.0);
    assert_eq!(read_back(ta, 2), vec![-2147483648.0, -2147483648.0]);
}

// --------------------------------------------------------------------------
// Controls: the ordinary plain-Array path must be untouched.
// --------------------------------------------------------------------------

fn plain(values: &[f64]) -> *mut ArrayHeader {
    let mut arr = js_array_alloc(values.len() as u32);
    for v in values {
        arr = js_array_push_f64(arr, *v);
    }
    arr
}

fn plain_read(arr: *mut ArrayHeader, len: usize) -> Vec<f64> {
    (0..len)
        .map(|i| crate::array::js_array_get_element(arr as i64, i as i64))
        .collect()
}

#[test]
fn plain_array_mutators_are_unchanged_by_the_typed_pre_check() {
    let _serialized = crate::array::test_serialize();

    let arr = plain(&[1.0, 2.0, 3.0, 4.0]);
    js_array_fill(arr, 9.0);
    assert_eq!(plain_read(arr, 4), vec![9.0, 9.0, 9.0, 9.0]);

    let arr = plain(&[1.0, 2.0, 3.0, 4.0]);
    js_array_fill_range(arr, 9.0, 0.0, 2.0);
    assert_eq!(plain_read(arr, 4), vec![9.0, 9.0, 3.0, 4.0]);

    let arr = plain(&[1.0, 2.0, 3.0, 4.0, 5.0]);
    js_array_reverse(arr);
    assert_eq!(plain_read(arr, 5), vec![5.0, 4.0, 3.0, 2.0, 1.0]);

    let arr = plain(&[1.0, 2.0, 3.0, 4.0]);
    js_array_copy_within(arr, 0.0, 2.0, 0, 0.0);
    assert_eq!(plain_read(arr, 4), vec![3.0, 4.0, 3.0, 4.0]);
}

// --------------------------------------------------------------------------
// #8096: the same defect in the IMMUTABLE `Array.prototype` methods and in
// `sort`. #8090 fixed the four in-place mutators above and named these six as
// still-broken; they had the identical post-clean-delegation shape.
//
// Two things make these harder to get right than `fill`/`reverse`:
//
// * a broken `toReversed` / `toSorted` / `with` returns `js_array_alloc(0)` —
//   an EMPTY PLAIN ARRAY, not the unmutated receiver — so a test that only
//   checked "the receiver did not change" would pass while the RESULT was
//   wrong. Every test below reads the RESULT.
// * `%TypedArray%.prototype.sort` / `toSorted` with no comparator sort
//   NUMERICALLY (§23.2.3.29 / §23.2.3.32, CompareTypedArrayElements), where
//   `Array.prototype` sorts by ToString. `[10, 9, 2, 1]` is the discriminating
//   input: numeric order is `1, 2, 9, 10`, string order is `1, 10, 2, 9`, and
//   a no-op leaves `10, 9, 2, 1`. All three are distinguishable, so none of
//   these can pass by accident.
// --------------------------------------------------------------------------

use crate::array::{
    js_array_sort_default, js_array_sort_with_comparator, js_array_to_reversed,
    js_array_to_sorted_default, js_array_to_sorted_with_comparator, js_array_with,
};

/// Read a helper's RESULT (which may be a fresh typed array) back through the
/// per-kind accessor. The broken helpers returned `js_array_alloc(0)`, so a
/// length-0 plain array reads as an empty vec here — never as the expected
/// elements.
fn typed_read_back(ta: *mut ArrayHeader, len: usize) -> Vec<f64> {
    read_back(ta as *mut TypedArrayHeader, len)
}

/// A two-argument comparator closure, built the way `array/tests.rs` builds
/// its `map` callback: a bare `extern "C"` function behind a capture-less
/// `ClosureHeader`, which is what `DirectCall2::resolve` expects.
extern "C" fn descending_cmp(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    b - a
}

fn descending_comparator() -> *const crate::closure::ClosureHeader {
    crate::closure::js_closure_alloc(crate::fn_info!(descending_cmp, 2), 0)
}

#[test]
fn js_array_sort_default_sorts_a_typed_array_numerically() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(INT32, &[10.0, 9.0, 2.0, 1.0]);
    let out = js_array_sort_default(as_array(ta));
    assert!(!out.is_null(), "sort must return its receiver, not null");
    assert_eq!(
        typed_read_back(out, 4),
        vec![1.0, 2.0, 9.0, 10.0],
        "typed sort is NUMERIC (§23.2.3.29). `1,10,2,9` would mean the plain \
         Array ToString order ran; `10,9,2,1` would mean the delegation is \
         still unreachable and the sort was a no-op"
    );
    // Sorted in place: the receiver itself, not a copy.
    assert_eq!(typed_read_back(as_array(ta), 4), vec![1.0, 2.0, 9.0, 10.0]);
}

#[test]
fn js_array_sort_with_comparator_sorts_a_typed_array() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(INT32, &[1.0, 10.0, 2.0, 9.0]);
    // Descending. The input is deliberately NOT already descending — an
    // already-sorted input would let a no-op pass.
    let cmp = descending_comparator();
    let out = js_array_sort_with_comparator(as_array(ta), cmp);
    assert!(!out.is_null());
    assert_eq!(typed_read_back(out, 4), vec![10.0, 9.0, 2.0, 1.0]);
}

#[test]
fn js_array_to_reversed_reverses_a_typed_array_into_a_typed_array() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_to_reversed(as_array(ta));
    assert!(!out.is_null());
    assert_eq!(
        typed_read_back(out, 4),
        vec![4.0, 3.0, 2.0, 1.0],
        "an empty plain array (`js_array_alloc(0)`) is what the broken path \
         returned — reading element-typed values here is the proof it did not"
    );
    // The result is a %TypedArray%, not a plain Array: `dr.constructor.name`
    // was "Array" before the fix.
    assert!(
        crate::typedarray::lookup_typed_array_kind(out as usize).is_some(),
        "toReversed on a typed array must produce a typed array"
    );
    // Immutable: the source is untouched.
    assert_eq!(typed_read_back(as_array(ta), 4), vec![1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn js_array_to_sorted_default_sorts_a_typed_array_numerically() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(INT32, &[10.0, 9.0, 2.0, 1.0]);
    let out = js_array_to_sorted_default(as_array(ta));
    assert!(!out.is_null());
    assert_eq!(typed_read_back(out, 4), vec![1.0, 2.0, 9.0, 10.0]);
    assert!(crate::typedarray::lookup_typed_array_kind(out as usize).is_some());
    assert_eq!(
        typed_read_back(as_array(ta), 4),
        vec![10.0, 9.0, 2.0, 1.0],
        "toSorted is immutable — the receiver must not be sorted in place"
    );
}

#[test]
fn js_array_to_sorted_with_comparator_sorts_a_typed_array() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(INT32, &[1.0, 10.0, 2.0, 9.0]);
    let cmp = descending_comparator();
    let out = js_array_to_sorted_with_comparator(as_array(ta), cmp);
    assert!(!out.is_null());
    assert_eq!(typed_read_back(out, 4), vec![10.0, 9.0, 2.0, 1.0]);
    assert!(crate::typedarray::lookup_typed_array_kind(out as usize).is_some());
    assert_eq!(typed_read_back(as_array(ta), 4), vec![1.0, 10.0, 2.0, 9.0]);
}

#[test]
fn js_array_with_replaces_one_typed_element_and_honours_the_lane_width() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_with(as_array(ta), 1.0, 70000.0);
    assert!(!out.is_null());
    // 70000 & 0xFFFF == 4464: the replacement went through the per-kind
    // store, not a raw f64 slot write.
    assert_eq!(typed_read_back(out, 4), vec![1.0, 4464.0, 3.0, 4.0]);
    assert!(crate::typedarray::lookup_typed_array_kind(out as usize).is_some());
    assert_eq!(typed_read_back(as_array(ta), 4), vec![1.0, 2.0, 3.0, 4.0]);

    // Negative index counts from the end.
    let ta = typed(UINT16, &[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_with(as_array(ta), -1.0, 9.0);
    assert_eq!(typed_read_back(out, 4), vec![1.0, 2.0, 3.0, 9.0]);
}

#[test]
fn plain_array_immutable_methods_and_sort_are_unchanged_by_the_typed_pre_check() {
    let _serialized = crate::array::test_serialize();

    // Plain `Array.prototype.sort` keeps its ToString ordering — the typed
    // pre-check must not have hijacked it into the numeric comparator.
    let arr = plain(&[10.0, 9.0, 2.0, 1.0]);
    js_array_sort_default(arr);
    assert_eq!(plain_read(arr, 4), vec![1.0, 10.0, 2.0, 9.0]);

    let arr = plain(&[10.0, 9.0, 2.0, 1.0]);
    let out = js_array_to_sorted_default(arr);
    assert_eq!(plain_read(out, 4), vec![1.0, 10.0, 2.0, 9.0]);
    assert!(
        crate::typedarray::lookup_typed_array_kind(out as usize).is_none(),
        "toSorted on a plain Array must not produce a typed array"
    );
    assert_eq!(plain_read(arr, 4), vec![10.0, 9.0, 2.0, 1.0]);

    let arr = plain(&[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_to_reversed(arr);
    assert_eq!(plain_read(out, 4), vec![4.0, 3.0, 2.0, 1.0]);
    assert_eq!(plain_read(arr, 4), vec![1.0, 2.0, 3.0, 4.0]);

    let arr = plain(&[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_with(arr, 1.0, 70000.0);
    assert_eq!(
        plain_read(out, 4),
        vec![1.0, 70000.0, 3.0, 4.0],
        "a plain Array slot is a boxed f64 — no 16-bit truncation"
    );
    assert_eq!(plain_read(arr, 4), vec![1.0, 2.0, 3.0, 4.0]);
}

// --------------------------------------------------------------------------
// #8096, the Buffer-backed `Uint8Array` half.
//
// `new Uint8Array([…])` does NOT produce a registry `TypedArrayHeader` in
// perry — `buffer::js_uint8array_new` returns a `BufferHeader`, registered as
// a buffer and marked `mark_as_uint8array`. So `typed_array_receiver` answers
// `None` for the most common typed array in the language, while
// `clean_arr_ptr` still rejects it (a tracked non-`GC_TYPE_ARRAY` allocation),
// and the helper answered an EMPTY plain array.
//
// Measured against node v26.5.1 before this arm existed:
//
//   ann u8 toReversed: 4 9 2 10 1 [object Uint8Array]   <- node
//   ann u8 toReversed: 0 undefined … [object Array]     <- perry
//
// `sort` / `with` / `reverse` / `fill` on this shape were already right — they
// resolve through the dynamic method dispatcher rather than these helpers —
// and `copyWithin` got its own Buffer arm in #8090. Only `toReversed` and
// `toSorted` had no Buffer arm anywhere, on either dispatch path.
// --------------------------------------------------------------------------

/// The real constructor path: a plain array through `js_uint8array_new`,
/// exactly what `new Uint8Array([…])` lowers to.
fn uint8_buffer(values: &[f64]) -> *mut ArrayHeader {
    let arr = crate::array::js_array_from_f64(values.as_ptr(), values.len() as u32);
    let boxed = crate::value::js_nanbox_pointer(arr as i64);
    crate::buffer::js_uint8array_new(boxed) as *mut ArrayHeader
}

#[test]
fn a_new_uint8array_has_the_common_byte_cell_header() {
    let _serialized = crate::array::test_serialize();
    let buf = uint8_buffer(&[1.0, 2.0, 3.0, 4.0]);
    let addr = buf as usize;

    assert!(crate::buffer::is_registered_buffer(addr));
    assert_eq!(
        crate::typedarray::lookup_typed_array_kind(addr),
        Some(crate::typedarray::KIND_UINT8)
    );
    assert!(
        crate::array::header::typed_array_receiver(buf).is_some(),
        "the common header admits Uint8Array without a registry"
    );
    // …and the shared funnel still rejects it, so a post-clean branch would be
    // just as unreachable as it is for a real GC_TYPE_TYPED_ARRAY.
    assert!(
        crate::array::header::clean_arr_ptr_mut(buf).is_null(),
        "clean_arr_ptr must keep rejecting a BufferHeader receiver"
    );
}

#[test]
fn js_array_to_reversed_reverses_a_buffer_backed_uint8array() {
    let _serialized = crate::array::test_serialize();
    let buf = uint8_buffer(&[1.0, 2.0, 3.0, 4.0]);
    let out = js_array_to_reversed(buf);
    assert_eq!(
        typed_read_back(out, 4),
        vec![4.0, 3.0, 2.0, 1.0],
        "the broken path returned js_array_alloc(0) — an EMPTY plain array"
    );
    assert_eq!(
        crate::typedarray::lookup_typed_array_kind(out as usize),
        Some(crate::typedarray::KIND_UINT8),
        "node answers a Uint8Array here, not an Array"
    );
    // Immutable: the source buffer is untouched.
    assert_eq!(crate::buffer::js_buffer_get(buf as *const _, 0), 1);
    assert_eq!(crate::buffer::js_buffer_get(buf as *const _, 3), 4);
}

#[test]
fn js_array_to_sorted_sorts_a_buffer_backed_uint8array_numerically() {
    let _serialized = crate::array::test_serialize();
    // 10 before 9 before 2 before 1: numeric order is 1,2,9,10; the plain
    // Array ToString order would be 1,10,2,9; a no-op would be 10,9,2,1.
    let buf = uint8_buffer(&[10.0, 9.0, 2.0, 1.0]);
    let out = js_array_to_sorted_default(buf);
    assert_eq!(typed_read_back(out, 4), vec![1.0, 2.0, 9.0, 10.0]);
    assert_eq!(
        crate::typedarray::lookup_typed_array_kind(out as usize),
        Some(crate::typedarray::KIND_UINT8)
    );
    assert_eq!(crate::buffer::js_buffer_get(buf as *const _, 0), 10);

    let buf = uint8_buffer(&[1.0, 10.0, 2.0, 9.0]);
    let out = js_array_to_sorted_with_comparator(buf, descending_comparator());
    assert_eq!(typed_read_back(out, 4), vec![10.0, 9.0, 2.0, 1.0]);
}

#[test]
fn js_array_with_replaces_one_byte_of_a_buffer_backed_uint8array() {
    let _serialized = crate::array::test_serialize();
    let buf = uint8_buffer(&[1.0, 2.0, 3.0, 4.0]);
    // 300 must wrap to 44: the replacement went through the 1-byte lane.
    let out = js_array_with(buf, 1.0, 300.0);
    assert_eq!(typed_read_back(out, 4), vec![1.0, 44.0, 3.0, 4.0]);
    assert_eq!(
        crate::typedarray::lookup_typed_array_kind(out as usize),
        Some(crate::typedarray::KIND_UINT8)
    );
    assert_eq!(crate::buffer::js_buffer_get(buf as *const _, 1), 2);
}

#[test]
fn an_array_buffer_receiver_is_not_treated_as_a_uint8array() {
    let _serialized = crate::array::test_serialize();
    // `ArrayBuffer` / `SharedArrayBuffer` / `DataView` have no
    // %TypedArray%.prototype — node throws `TypeError: … is not a function`
    // rather than answering elements, so the Buffer arm must decline them and
    // leave the pre-existing behaviour alone.
    let ab = crate::buffer::js_array_buffer_new(4);
    assert!(
        crate::array::buffer_receiver_as_uint8_typed_array(ab as *mut ArrayHeader).is_none(),
        "an ArrayBuffer receiver must not be served as a Uint8Array"
    );

    let dv = data_view_receiver();
    assert!(
        crate::array::buffer_receiver_as_uint8_typed_array(dv as *mut ArrayHeader).is_none(),
        "a DataView receiver must not be served as a Uint8Array"
    );
}

// ---------------------------------------------------------------------------
// #8140: the `.values()` / `.keys()` / `.entries()` iterator entry points must
// resolve a Buffer-backed `Uint8Array` receiver BEFORE the array-only funnel.
//
// The precondition is already pinned by
// `a_new_uint8array_is_a_buffer_not_a_registry_typed_array` above: perry's
// `new Uint8Array([…])` is a `BufferHeader`, absent from the typed-array
// registry (so the #3148 `lookup_typed_array_kind` delegations never answer for
// it) and nulled by `clean_arr_ptr` (so a post-clean branch is unreachable).
// `buffer_alloc` stamps a real `GC_TYPE_BUFFER` GcHeader through
// `arena_alloc_gc_old`, which is why #8041's "reject every TRACKED non-array" catches it.
//
// `array_iter_obj_raw` opens with that funnel, so EVERY branch below it — the
// fs-dir arm, the Map/Set arm, and the iterator construction itself — is
// unreachable for a Buffer receiver, and all three methods would yield an EMPTY
// iterator. On `new Uint8Array([3,1,2])` node yields `.values()` [3,1,2], `.keys()`
// [0,1,2] and `.entries()` [[0,3],[1,1],[2,2]].
//
// Reachable from BOTH a property-read receiver (`holder.u.values()`, which
// codegen fuses to `js_array_values_iter_obj`) and a fully dynamic one
// (`opaque(u).values()`), so it is not a narrow static-typing corner.
// ---------------------------------------------------------------------------

/// Drive an iterator object returned by `js_array_*_iter_obj` to exhaustion,
/// rendering each yielded value so the expectations below read as the node
/// output they were taken from.
fn drain_iter(iter: i64) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let obj = iter as *mut crate::object::ObjectHeader;
        assert!(!obj.is_null(), "iter_obj must return an iterator object");
        for _ in 0..64 {
            let result = crate::array::dispatch_array_iterator_method(obj, "next");
            let robj =
                crate::value::js_nanbox_get_pointer(result) as *mut crate::object::ObjectHeader;
            assert!(!robj.is_null(), "next() must return a result object");
            let value = crate::object::js_object_get_field(robj, 0);
            let done = crate::object::js_object_get_field(robj, 1);
            if done.bits() == crate::value::TAG_TRUE {
                break;
            }
            out.push(render(f64::from_bits(value.bits())));
        }
    }
    out
}

/// `3` for a number, `[0,3]` for a 2-element pair array — enough to tell the
/// three iterator kinds apart, and to tell a correct element from a raw byte
/// reinterpreted as an f64 (which renders as `1.5e-323`, never as `3`).
fn render(v: f64) -> String {
    let bits = v.to_bits();
    if (bits >> 48) == 0x7FFD {
        let inner = crate::value::js_nanbox_get_pointer(v) as *const ArrayHeader;
        let cleaned = crate::array::header::clean_arr_ptr(inner);
        if !cleaned.is_null() {
            let n = unsafe { (*cleaned).length } as usize;
            let parts: Vec<String> = (0..n)
                .map(|i| render(crate::array::js_array_get_f64(cleaned, i as u32)))
                .collect();
            return format!("[{}]", parts.join(","));
        }
    }
    let n = f64::from_bits(bits);
    if n.is_finite() && n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        format!("{n:?}")
    }
}

#[test]
fn js_array_values_iter_obj_yields_a_buffer_receivers_bytes() {
    let _serialized = crate::array::test_serialize();
    let buf = uint8_buffer(&[3.0, 1.0, 2.0]);
    assert_eq!(
        drain_iter(crate::array::js_array_values_iter_obj(buf)),
        vec!["3", "1", "2"],
        "node yields [3,1,2]; an EMPTY list is #8140 — the funnel nulled the \
         receiver before the Buffer question was ever asked"
    );
}

#[test]
fn js_array_keys_iter_obj_yields_a_buffer_receivers_indices() {
    let _serialized = crate::array::test_serialize();
    let buf = uint8_buffer(&[3.0, 1.0, 2.0]);
    assert_eq!(
        drain_iter(crate::array::js_array_keys_iter_obj(buf)),
        vec!["0", "1", "2"],
        "node yields [0,1,2]. `keys` reads only `length`, so it was CORRECT \
         before #8041 — this case is the proof that #8140 is a regression"
    );
}

#[test]
fn js_array_entries_iter_obj_yields_a_buffer_receivers_pairs() {
    let _serialized = crate::array::test_serialize();
    let buf = uint8_buffer(&[3.0, 1.0, 2.0]);
    assert_eq!(
        drain_iter(crate::array::js_array_entries_iter_obj(buf)),
        vec!["[0,3]", "[1,1]", "[2,2]"],
        "node yields [[0,3],[1,1],[2,2]]"
    );
}

#[test]
fn a_typed_array_receiver_still_yields_element_typed_values() {
    let _serialized = crate::array::test_serialize();
    // The pre-existing #3148 arm must survive the reordering. `70000 & 0xFFFF`
    // is 4464, so a raw-f64 reinterpretation cannot produce this answer.
    let ta = typed(UINT16, &[70000.0, 2.0]);
    assert_eq!(
        drain_iter(crate::array::js_array_values_iter_obj(as_array(ta))),
        vec!["4464", "2"],
        "the typed-array materialization must still run element-typed reads"
    );
}

#[test]
fn a_plain_array_iterator_never_probes_the_typed_array_registry() {
    let _serialized = crate::array::test_serialize();
    let mut arr = js_array_alloc(3);
    for v in [7.0, 8.0, 9.0] {
        arr = js_array_push_f64(arr, v);
    }

    // Prime anything built lazily on first touch, then measure ONLY the
    // receiver-resolution call. `drain_iter`/`render` read elements through
    // `js_array_get_f64`, which runs its own #8109 typed-array probe once per
    // element — measuring across the drain counts those and says nothing about
    // the subject. (Measured: it reports exactly +1 per element, so a naive
    // window would have "failed" here for the wrong reason.)
    let _ = drain_iter(crate::array::js_array_values_iter_obj(arr));
    let before = crate::typedarray::test_typed_array_registry_probe_count();
    let iter = crate::array::js_array_values_iter_obj(arr);
    let after = crate::typedarray::test_typed_array_registry_probe_count();

    assert_eq!(
        drain_iter(iter),
        vec!["7", "8", "9"],
        "the control receiver must keep iterating its own elements"
    );
    assert_eq!(
        after, before,
        "a GC_TYPE_ARRAY receiver must never reach lookup_typed_array_kind — \
         delete the receiver-tag gate at the top of `typed_array_iter_arr` and \
         this is what fails, even though the ANSWER above stays correct"
    );
}

#[test]
fn an_array_buffer_or_data_view_receiver_gets_no_element_iterator() {
    let _serialized = crate::array::test_serialize();
    // `ArrayBuffer` / `SharedArrayBuffer` / `DataView` have no
    // %TypedArray%.prototype, so node throws `… is not a function` rather than
    // answering elements. The Buffer arm must decline them and leave the
    // pre-existing behaviour untouched, exactly as
    // `buffer_receiver_as_uint8_typed_array` does.
    let ab = crate::buffer::js_array_buffer_new(4);
    assert!(
        drain_iter(crate::array::js_array_values_iter_obj(
            ab as *mut ArrayHeader
        ))
        .is_empty(),
        "an ArrayBuffer receiver must not be served a Uint8Array iterator"
    );

    let dv = data_view_receiver();
    assert!(
        drain_iter(crate::array::js_array_values_iter_obj(
            dv as *mut ArrayHeader
        ))
        .is_empty(),
        "a DataView receiver must not be served a Uint8Array iterator"
    );
}

// ---------------------------------------------------------------------------
// #8137: the nine fused `js_array_*` CALLBACK entry points must resolve a
// Buffer-backed `Uint8Array` receiver before reading it as an `ArrayHeader`.
//
// The precondition is pinned by
// `a_new_uint8array_is_a_buffer_not_a_registry_typed_array` above: perry's
// `new Uint8Array([…])` is a `BufferHeader`, absent from the typed-array
// registry, so the `lookup_typed_array_kind` re-dispatch each of these helpers
// performs never answers for it.
//
// Unlike #8140's iterator family, the failure here is NOT an empty result.
// `BufferHeader` and `ArrayHeader` share the `{length, capacity}` prefix, so
// `length` reads CORRECTLY while the elements — decoded as NaN-boxed f64 slots
// at `base + 8 + i*8` over a payload of one byte per element — are raw bytes
// reinterpreted, `length * 7` bytes past the real payload. Measured against
// node v26.5.1 on `{ u: new Uint8Array([3,1,2]) }`:
//
//   entry point            node             perry pre-fix
//   map                    [6,2,4]          [1.297723e-318,0,0]
//   filter                 [3,2]            []
//   find                   1                undefined
//   findIndex              1                -1
//   some(x => x === 2)     true             false
//   every(x => x in {3,1,2}) true           false
//   reduce                 6                6.4886e-319
//   reduceRight            z|2|1|3          z|0|0|6.4886e-319
//   forEach                3;1;2;           6.4886e-319;0;0;
//
// **Every test below asserts the OBSERVED ELEMENT VALUES, never a predicate.**
// The issue names the trap explicitly: `u.every(x => x > 0)` answers `true`
// under node AND under the bug, because `1.297723e-318 > 0`. A probe of that
// shape reports PASS on the broken path, and that exact vacuity has already
// been shipped here once. `OBSERVED` below records what the callback actually
// saw, so a garbage read fails the assertion whatever the predicate says.
// ---------------------------------------------------------------------------

thread_local! {
    /// Every `(value, index, receiver_bits)` triple a test callback observed.
    static OBSERVED: std::cell::RefCell<Vec<(f64, f64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn observed_values() -> Vec<f64> {
    OBSERVED.with(|o| o.borrow().iter().map(|(v, _, _)| *v).collect())
}

fn observed_indices() -> Vec<f64> {
    OBSERVED.with(|o| o.borrow().iter().map(|(_, i, _)| *i).collect())
}

fn observed_receivers() -> Vec<u64> {
    OBSERVED.with(|o| o.borrow().iter().map(|(_, _, r)| *r).collect())
}

fn reset_observed() {
    OBSERVED.with(|o| o.borrow_mut().clear());
}

fn record(value: f64, index: f64, receiver: f64) {
    OBSERVED.with(|o| o.borrow_mut().push((value, index, receiver.to_bits())));
}

/// `(element, index, receiver) -> element * 2` — records, then doubles.
extern "C" fn cb_double(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    index: f64,
    receiver: f64,
) -> f64 {
    record(value, index, receiver);
    value * 2.0
}

/// Truthy for `3` and `2` — a VALUE-IDENTITY predicate. `x > 1` would also
/// answer "true" for the garbage reads, so it must not be used.
extern "C" fn cb_is_three_or_two(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    index: f64,
    receiver: f64,
) -> f64 {
    record(value, index, receiver);
    bool_f64(value == 3.0 || value == 2.0)
}

/// Truthy only for the literal `1`.
extern "C" fn cb_is_one(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    index: f64,
    receiver: f64,
) -> f64 {
    record(value, index, receiver);
    bool_f64(value == 1.0)
}

/// Truthy for every member of `{3, 1, 2}` — the discriminating `every`
/// predicate. A `x > 0` predicate here is VACUOUS (see the header comment).
extern "C" fn cb_is_a_source_byte(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    index: f64,
    receiver: f64,
) -> f64 {
    record(value, index, receiver);
    bool_f64(value == 3.0 || value == 1.0 || value == 2.0)
}

/// `(accumulator, element, index, receiver) -> accumulator + element`.
extern "C" fn cb_sum(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    accumulator: f64,
    value: f64,
    index: f64,
    receiver: f64,
) -> f64 {
    record(value, index, receiver);
    accumulator + value
}

fn bool_f64(b: bool) -> f64 {
    f64::from_bits(crate::value::JSValue::bool(b).bits())
}

fn is_true(v: f64) -> bool {
    v.to_bits() == crate::value::TAG_TRUE
}

fn closure(func: *const crate::closure::JsFunctionInfo) -> *const crate::closure::ClosureHeader {
    crate::closure::js_closure_alloc(func, 0) as *const crate::closure::ClosureHeader
}

/// Read a Buffer-backed result (what `map`/`filter` answer for this receiver,
/// matching node — `u8.map(…)` is a `Uint8Array`, not a plain Array).
fn read_uint8_result(result: *mut ArrayHeader) -> Vec<u8> {
    assert!(!result.is_null(), "the helper must answer a collection");
    let buf = result as *const crate::buffer::BufferHeader;
    let len = unsafe { crate::buffer::store::raw_length(buf as usize) } as usize;
    (0..len)
        .map(|i| crate::buffer::js_buffer_get(buf, i as i32) as u8)
        .collect()
}

/// The receiver every test in this block uses: `new Uint8Array([3, 1, 2])`.
fn subject() -> *mut ArrayHeader {
    reset_observed();
    uint8_buffer(&[3.0, 1.0, 2.0])
}

#[test]
fn js_array_map_maps_a_buffer_receivers_bytes() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let result = crate::array::js_array_map(buf, closure(crate::fn_info!(cb_double, 3)));
    assert_eq!(
        observed_values(),
        vec![3.0, 1.0, 2.0],
        "the callback must see the BYTES. `[1.297723e-318, 0, 0]` is #8137 — \
         the BufferHeader read as an ArrayHeader"
    );
    assert_eq!(
        read_uint8_result(result),
        vec![6, 2, 4],
        "node answers Uint8Array [6,2,4]"
    );
}

#[test]
fn js_array_map_discard_still_runs_the_callbacks_on_a_buffer() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    // `map` whose result is unused: no allocation, but the callback must still
    // observe every real byte in order.
    crate::array::js_array_map_discard(buf, closure(crate::fn_info!(cb_double, 3)));
    assert_eq!(observed_values(), vec![3.0, 1.0, 2.0]);
    assert_eq!(observed_indices(), vec![0.0, 1.0, 2.0]);
}

#[test]
fn js_array_filter_filters_a_buffer_receivers_bytes() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let result =
        crate::array::js_array_filter(buf, closure(crate::fn_info!(cb_is_three_or_two, 3)));
    assert_eq!(observed_values(), vec![3.0, 1.0, 2.0]);
    assert_eq!(
        read_uint8_result(result),
        vec![3, 2],
        "node answers [3,2]; the EMPTY list is #8137"
    );
}

#[test]
fn js_array_find_finds_a_buffer_receivers_byte() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let found = crate::array::js_array_find(buf, closure(crate::fn_info!(cb_is_one, 3)));
    assert_eq!(observed_values(), vec![3.0, 1.0]);
    assert_eq!(found, 1.0, "node answers 1; `undefined` is #8137");
}

#[test]
fn js_array_find_index_finds_a_buffer_receivers_index() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let index = crate::array::js_array_findIndex(buf, closure(crate::fn_info!(cb_is_one, 3)));
    assert_eq!(observed_values(), vec![3.0, 1.0]);
    assert_eq!(index, 1, "node answers 1; `-1` is #8137");
}

#[test]
fn js_array_some_sees_a_buffer_receivers_bytes() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let answer = crate::array::js_array_some(buf, closure(crate::fn_info!(cb_is_one, 3)));
    assert_eq!(
        observed_values(),
        vec![3.0, 1.0],
        "the recorded values are the discriminating measurement — a `some` \
         ANSWER can coincide by luck, the observed bytes cannot"
    );
    assert!(is_true(answer), "node answers true; `false` is #8137");
}

#[test]
fn js_array_every_sees_a_buffer_receivers_bytes() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    // `cb_is_a_source_byte`, NOT `x > 0`: the garbage reads are also `> 0`, so
    // a sign predicate answers `true` on the BROKEN path too (#8137's own
    // "vacuous probe to avoid").
    let answer =
        crate::array::js_array_every(buf, closure(crate::fn_info!(cb_is_a_source_byte, 3)));
    assert_eq!(observed_values(), vec![3.0, 1.0, 2.0]);
    assert!(is_true(answer), "node answers true; `false` is #8137");
}

#[test]
fn js_array_for_each_visits_a_buffer_receivers_bytes() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    crate::array::js_array_forEach(buf, closure(crate::fn_info!(cb_double, 3)));
    assert_eq!(
        observed_values(),
        vec![3.0, 1.0, 2.0],
        "node visits 3;1;2; — `6.4886e-319;0;0;` is #8137"
    );
    assert_eq!(observed_indices(), vec![0.0, 1.0, 2.0]);
}

#[test]
fn js_array_reduce_accumulates_a_buffer_receivers_bytes() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let sum = crate::array::js_array_reduce(buf, closure(crate::fn_info!(cb_sum, 4)), 1, 0.0);
    assert_eq!(observed_values(), vec![3.0, 1.0, 2.0]);
    assert_eq!(sum, 6.0, "node answers 6; `9.12e-313` is #8137");
}

#[test]
fn js_array_reduce_without_a_seed_starts_at_the_first_byte() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    // `has_initial == 0` must stay seedless through the delegation: the
    // dispatcher keys on `args.len() >= 2`, so forwarding `initial`
    // unconditionally would silently seed every reduce with 0.0 — the same
    // answer here, but the WRONG one for a non-additive callback, and it would
    // turn the empty-receiver TypeError into a silent `undefined`.
    let sum = crate::array::js_array_reduce(buf, closure(crate::fn_info!(cb_sum, 4)), 0, 0.0);
    assert_eq!(
        observed_values(),
        vec![1.0, 2.0],
        "the first byte becomes the seed, so only indices 1..n reach the callback"
    );
    assert_eq!(sum, 6.0);
}

#[test]
fn js_array_reduce_right_accumulates_a_buffer_receiver_in_reverse() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let sum = crate::array::js_array_reduce_right(buf, closure(crate::fn_info!(cb_sum, 4)), 1, 0.0);
    assert_eq!(
        observed_indices(),
        vec![2.0, 1.0, 0.0],
        "reduceRight must walk right-to-left"
    );
    assert_eq!(observed_values(), vec![2.0, 1.0, 3.0]);
    assert_eq!(sum, 6.0);
    // `reduceRight` is the widest case in the family: it is wrong for a
    // STATICALLY typed receiver too, because codegen folds that call straight
    // to this helper rather than routing it through `dispatch_buffer_method`.
    // Measured `z|6.36e-314|5.09e-313|6.49e-319` against node's `z|2|1|3`.
}

#[test]
fn the_callbacks_third_argument_is_the_receiver_itself_not_a_copy() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    crate::array::js_array_forEach(buf, closure(crate::fn_info!(cb_double, 3)));

    // Non-vacuity: the receiver-identity assertion below ALSO holds on the
    // broken path (the pre-fix helper passes `rooted.receiver()`, which is the
    // raw buffer, while reading garbage ELEMENTS), so on its own this test
    // reports PASS under the bug. It is here to pin the CHOICE of fix, not the
    // fix itself — so it must carry the element assertion as well.
    assert_eq!(observed_values(), vec![3.0, 1.0, 2.0]);

    let expected = crate::value::JSValue::pointer(buf as *const u8).bits();
    assert_eq!(
        observed_receivers(),
        vec![expected; 3],
        "the spec passes the ORIGINAL receiver as the 3rd argument. This is \
         why the fix delegates to the uint8 dispatcher (which reads through \
         `js_buffer_get`) rather than to `buffer_receiver_as_uint8_typed_array`, \
         whose answer is a COPY: `u.forEach((v, i, arr) => {{ arr[0] = 9 }})` \
         must mutate `u`, and through a copy the write is silently lost"
    );

    // Not just pointer-equal — writable. A copy would swallow this.
    crate::buffer::js_buffer_set(buf as *mut crate::buffer::BufferHeader, 0, 9);
    assert_eq!(
        crate::buffer::js_buffer_get(buf as *const crate::buffer::BufferHeader, 0),
        9
    );
}

#[test]
fn find_last_is_served_for_a_buffer_receiver() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    let cb = closure(crate::fn_info!(cb_is_three_or_two, 3));
    let args = [f64::from_bits(
        crate::value::JSValue::pointer(cb as *const u8).bits(),
    )];
    // `findLast` had NO arm in the uint8 dispatcher, so it fell through to
    // `dispatch_buffer_method`'s catch-all and threw
    // `TypeError: (Buffer).findLast is not a function` — for the STATIC
    // receiver too. Node answers `2`. Its sibling `findLastIndex` was already
    // served, which is why the hole survived: the two are always cited
    // together. `None` here is the pre-fix behaviour.
    let answer = unsafe {
        crate::object::typed_array_proto_thunks::dispatch_uint8_buffer_method(
            buf as usize,
            "findLast",
            crate::gc::RuntimeHandleScope::new().root_args(&args),
        )
    };
    assert_eq!(
        answer,
        Some(2.0),
        "node answers 2; `None` means the arm is gone and the catch-all throws"
    );
    assert_eq!(
        observed_values(),
        vec![2.0],
        "findLast must walk right-to-left and stop at the first match"
    );
}

// ---- controls: the ordinary receivers must be untouched -------------------

#[test]
fn a_plain_array_still_maps_through_the_same_helper() {
    let _serialized = crate::array::test_serialize();
    reset_observed();
    let mut arr = js_array_alloc(3);
    for v in [3.0, 1.0, 2.0] {
        arr = js_array_push_f64(arr, v);
    }
    let result = crate::array::js_array_map(arr, closure(crate::fn_info!(cb_double, 3)));
    assert_eq!(observed_values(), vec![3.0, 1.0, 2.0]);
    let out = crate::array::header::clean_arr_ptr(result);
    assert!(
        !out.is_null(),
        "a plain array must still answer a plain array"
    );
    let values: Vec<f64> = (0..3)
        .map(|i| crate::array::js_array_get_f64(out, i))
        .collect();
    assert_eq!(values, vec![6.0, 2.0, 4.0]);
}

#[test]
fn a_plain_array_never_reaches_the_buffer_gate() {
    let _serialized = crate::array::test_serialize();
    reset_observed();
    let mut arr = js_array_alloc(3);
    for v in [3.0, 1.0, 2.0] {
        arr = js_array_push_f64(arr, v);
    }
    // Prime anything built lazily on first touch, then measure ONLY the
    // receiver-resolution call — the same discipline #8140's probe-count test
    // needed, and for the same reason: reading the result runs its own
    // per-element probes and would swamp the window.
    crate::array::js_array_map_discard(arr, closure(crate::fn_info!(cb_double, 3)));
    let before = crate::object::typed_array_proto_thunks::test_buffer_gate_probe_count();
    crate::array::js_array_map_discard(arr, closure(crate::fn_info!(cb_double, 3)));
    let after = crate::object::typed_array_proto_thunks::test_buffer_gate_probe_count();
    assert_eq!(
        after, before,
        "a provably arena-backed GC_TYPE_ARRAY receiver must be rejected by \
         `arena_payload_has_gc_type` before any registry probe. Delete that \
         gate at the top of `buffer_receiver_dispatch` and this fails, even \
         though every ANSWER above stays correct"
    );
}

#[test]
fn a_generic_array_like_object_receiver_still_materializes() {
    let _serialized = crate::array::test_serialize();
    reset_observed();
    // `Array.prototype.map.call({length: 3, 0: 3, 1: 1, 2: 2}, cb)` — the
    // `normalize_array_receiver` arm below the new gate. The buffer question
    // must decline a GC_TYPE_OBJECT receiver and leave it reachable.
    let obj = crate::object::js_object_alloc(0, 4);
    let key = |k: &str| crate::string::js_string_from_bytes(k.as_ptr(), k.len() as u32);
    crate::object::js_object_set_field_by_name(obj, key("length"), 3.0);
    crate::object::js_object_set_field_by_name(obj, key("0"), 3.0);
    crate::object::js_object_set_field_by_name(obj, key("1"), 1.0);
    crate::object::js_object_set_field_by_name(obj, key("2"), 2.0);
    crate::array::js_array_map_discard(
        obj as *const ArrayHeader,
        closure(crate::fn_info!(cb_double, 3)),
    );
    assert_eq!(
        observed_values(),
        vec![3.0, 1.0, 2.0],
        "an array-like object receiver must still be materialized and iterated"
    );
}

#[test]
fn an_array_buffer_or_data_view_receiver_is_not_given_element_semantics() {
    let _serialized = crate::array::test_serialize();
    // `ArrayBuffer` / `SharedArrayBuffer` / `DataView` have no
    // %TypedArray%.prototype. The gate must decline them so this change cannot
    // INVENT iteration node does not have — exactly as
    // `buffer_receiver_as_uint8_typed_array` and #8140's iterator arm do.
    let ab = crate::buffer::js_array_buffer_new(4);
    assert!(
        crate::array::buffer_receiver_dispatch(ab as *const ArrayHeader, "forEach", &[0.0])
            .is_none(),
        "an ArrayBuffer receiver must not be served Uint8Array iteration"
    );

    let dv = data_view_receiver();
    assert!(
        crate::array::buffer_receiver_dispatch(dv as *const ArrayHeader, "reduce", &[0.0])
            .is_none(),
        "a DataView receiver must not be served Uint8Array iteration"
    );
}

#[test]
fn a_method_the_uint8_dispatcher_does_not_implement_falls_through() {
    let _serialized = crate::array::test_serialize();
    let buf = subject();
    // `flatMap` is not a %TypedArray%.prototype method (node throws
    // `… is not a function`). The gate must answer `None` for it rather than
    // inventing a result, so the caller keeps whatever it does today.
    assert!(
        crate::array::buffer_receiver_dispatch(buf, "flatMap", &[0.0]).is_none(),
        "an unimplemented method must fall through, not answer"
    );
}

// ---------------------------------------------------------------------------
// #10894: `indexOf` / `lastIndexOf` / `includes` on a Buffer-backed
// `Uint8Array` that reaches the ARRAY helpers.
//
// The three search entry points were the members of this family #8137 left
// out: they re-dispatch on `lookup_typed_array_kind`, which never answers for
// a `BufferHeader`, and `normalize_array_receiver` lets a registered Buffer
// through. The generic walk then read a ONE-byte-per-element payload as
// eight-byte NaN-boxed `JSValue`s, so a byte that is present came back -1 /
// false — silently, with `length` still correct.
//
// The receiver that exposed it was annotated `Uint8Array<ArrayBuffer>`: HIR
// kept that as `Type::Generic`, no typed-array recognizer matched, and
// `m.indexOf(44, from)` folded to `Expr::ArrayIndexOf`. Measured against node
// v26.5.1 (perry 0.5.1632, Linux x86_64):
//
//   annotation                 node                     perry pre-fix
//   Uint8Array                 50 90 50 false 100 44    50 90 50 false 100 44
//   Uint8Array<ArrayBuffer>    50 90 50 false 100 44    -1 -1 -1 false 100 44
//
// Every expectation below is a POSITION, never a bare "found something": the
// pre-fix answer is -1 / 0 for all of them, so none can pass by accident.
// ---------------------------------------------------------------------------

use crate::array::{
    js_array_includes_jsvalue, js_array_indexOf_jsvalue, js_array_last_index_of_jsvalue,
};

/// `[10, 44, 7, 44, 9]` — the needle (44, `,`) twice, so forward and backward
/// searches and both `fromIndex` directions have distinct right answers.
fn search_subject() -> *mut ArrayHeader {
    uint8_buffer(&[10.0, 44.0, 7.0, 44.0, 9.0])
}

#[test]
fn js_array_index_of_searches_a_buffer_backed_uint8array_by_byte() {
    let _serialized = crate::array::test_serialize();
    let buf = search_subject();
    assert_eq!(js_array_indexOf_jsvalue(buf, 44.0, 0.0, 0), 1);
    assert_eq!(js_array_indexOf_jsvalue(buf, 9.0, 0.0, 0), 4);
    assert_eq!(js_array_indexOf_jsvalue(buf, 99.0, 0.0, 0), -1);
    // fromIndex: skip the first hit; negative counts from the end; past the
    // end (and +Infinity) finds nothing.
    assert_eq!(js_array_indexOf_jsvalue(buf, 44.0, 2.0, 1), 3);
    assert_eq!(js_array_indexOf_jsvalue(buf, 44.0, -2.0, 1), 3);
    assert_eq!(js_array_indexOf_jsvalue(buf, 44.0, -1.0, 1), -1);
    assert_eq!(js_array_indexOf_jsvalue(buf, 44.0, 5.0, 1), -1);
    assert_eq!(js_array_indexOf_jsvalue(buf, 44.0, f64::INFINITY, 1), -1);
    // Strict equality over BYTES: a needle no byte can equal is absent, it is
    // not reduced mod 256 (300 & 0xFF == 44) or truncated (44.5 -> 44).
    assert_eq!(js_array_indexOf_jsvalue(buf, 300.0, 0.0, 0), -1);
    assert_eq!(js_array_indexOf_jsvalue(buf, 44.5, 0.0, 0), -1);
}

#[test]
fn js_array_last_index_of_searches_a_buffer_backed_uint8array_by_byte() {
    let _serialized = crate::array::test_serialize();
    let buf = search_subject();
    assert_eq!(js_array_last_index_of_jsvalue(buf, 44.0, 0.0, 0), 3);
    assert_eq!(js_array_last_index_of_jsvalue(buf, 10.0, 0.0, 0), 0);
    assert_eq!(js_array_last_index_of_jsvalue(buf, 99.0, 0.0, 0), -1);
    // fromIndex bounds the search from the right.
    assert_eq!(js_array_last_index_of_jsvalue(buf, 44.0, 2.0, 1), 1);
    assert_eq!(js_array_last_index_of_jsvalue(buf, 44.0, -3.0, 1), 1);
    assert_eq!(js_array_last_index_of_jsvalue(buf, 44.0, 0.0, 1), -1);
    // `has_from == 0` must mean "no argument" (default length - 1), NOT a
    // forwarded `fromIndex` of 0 — that would answer -1 here.
    assert_eq!(js_array_last_index_of_jsvalue(buf, 9.0, 0.0, 0), 4);
    // A supplied `undefined` / NaN is ToIntegerOrInfinity: index 0.
    for from in [f64::NAN, f64::from_bits(crate::value::TAG_UNDEFINED)] {
        assert_eq!(js_array_last_index_of_jsvalue(buf, 10.0, from, 1), 0);
        assert_eq!(js_array_last_index_of_jsvalue(buf, 9.0, from, 1), -1);
    }
}

/// A Node Buffer that reaches the array helper keeps `Buffer#lastIndexOf`: a
/// NaN offset searches the whole buffer. The `%TypedArray%` dispatcher, chosen
/// by the caller (`Uint8Array.prototype.lastIndexOf.call(buffer, ..)`), reads
/// the same offset as index 0.
#[test]
fn last_index_of_nan_follows_the_method_the_caller_chose() {
    let _serialized = crate::array::test_serialize();
    let values = [10.0, 44.0, 10.0];
    let source = crate::array::js_array_from_f64(values.as_ptr(), values.len() as u32);
    let buf = crate::buffer::js_buffer_from_array(source);
    let arr = buf as *const ArrayHeader;
    assert!(crate::buffer::is_node_buffer(buf as usize));
    assert_eq!(js_array_last_index_of_jsvalue(arr, 10.0, f64::NAN, 1), 2);
    let typed = |args: &[f64]| unsafe {
        crate::object::typed_array_proto_thunks::dispatch_uint8_buffer_method(
            buf as usize,
            "lastIndexOf",
            crate::gc::RuntimeHandleScope::new().root_args(args),
        )
    };
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    assert_eq!(typed(&[10.0, f64::NAN]), Some(0.0));
    assert_eq!(typed(&[10.0, undefined]), Some(0.0));
    assert_eq!(typed(&[44.0, f64::NAN]), Some(-1.0));
    assert_eq!(typed(&[10.0]), Some(2.0));
}

#[test]
fn js_array_includes_searches_a_buffer_backed_uint8array_by_byte() {
    let _serialized = crate::array::test_serialize();
    let buf = search_subject();
    assert_eq!(js_array_includes_jsvalue(buf, 44.0, 0.0, 0), 1);
    assert_eq!(js_array_includes_jsvalue(buf, 7.0, 2.0, 1), 1);
    assert_eq!(js_array_includes_jsvalue(buf, 7.0, 3.0, 1), 0);
    assert_eq!(js_array_includes_jsvalue(buf, 10.0, -4.0, 1), 0);
    assert_eq!(js_array_includes_jsvalue(buf, 99.0, 0.0, 0), 0);
}

#[test]
fn the_buffer_search_arm_leaves_plain_arrays_and_registry_typed_arrays_alone() {
    let _serialized = crate::array::test_serialize();
    // Plain Array control: same values, ordinary NaN-boxed slots.
    let values = [10.0, 44.0, 7.0, 44.0, 9.0];
    let arr = crate::array::js_array_from_f64(values.as_ptr(), values.len() as u32);
    assert_eq!(js_array_indexOf_jsvalue(arr, 44.0, 2.0, 1), 3);
    assert_eq!(js_array_last_index_of_jsvalue(arr, 44.0, 2.0, 1), 1);
    assert_eq!(js_array_includes_jsvalue(arr, 7.0, 3.0, 1), 0);
    // A plain Array holds any number, so 300 is findable there — the byte
    // rule above must not have leaked into the ordinary path.
    let wide = [300.0, 44.5];
    let wide = crate::array::js_array_from_f64(wide.as_ptr(), wide.len() as u32);
    assert_eq!(js_array_indexOf_jsvalue(wide, 300.0, 0.0, 0), 0);
    assert_eq!(js_array_includes_jsvalue(wide, 44.5, 0.0, 0), 1);

    // Registry typed array control (`Uint16Array`): still answered by the
    // `lookup_typed_array_kind` arm, with its own element width.
    let ta = crate::typedarray::js_typed_array_new_empty(UINT16 as i32, 3);
    for (i, v) in [300.0, 44.0, 300.0].iter().enumerate() {
        js_typed_array_set(ta, i as i32, *v);
    }
    let ta = ta as *const ArrayHeader;
    assert_eq!(js_array_indexOf_jsvalue(ta, 300.0, 1.0, 1), 2);
    assert_eq!(js_array_last_index_of_jsvalue(ta, 300.0, 1.0, 1), 0);
    assert_eq!(js_array_includes_jsvalue(ta, 44.0, 0.0, 0), 1);
}

#[test]
fn the_buffer_search_arm_declines_array_buffer_and_data_view_receivers() {
    let _serialized = crate::array::test_serialize();
    // Neither has `%TypedArray%.prototype`; node throws `… is not a function`
    // rather than answering bytes, so the arm must not invent a hit for them.
    let value =
        crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::ArrayBuffer, &[44, 0, 0, 0]);
    let ab = crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut();
    assert!(
        crate::array::buffer_receiver_dispatch(ab as *const ArrayHeader, "indexOf", &[44.0])
            .is_none(),
        "an ArrayBuffer receiver must not be served a Uint8Array search"
    );
}

#[test]
fn js_array_join_joins_a_buffer_backed_uint8array_by_byte() {
    let _serialized = crate::array::test_serialize();
    // Pre-fix this read the five payload bytes (plus whatever follows them)
    // as f64 slots: `5.09279032885e-313-1.2731974749e-313-…` on the #10894
    // fixture. The expectation is the literal node answer, so a join over
    // reinterpreted storage cannot match it.
    let buf = search_subject();
    let joined = crate::array::js_array_join(buf, std::ptr::null());
    assert_eq!(crate::string::string_as_str(joined), "10,44,7,44,9");

    let buf = search_subject();
    let dash = crate::string::js_string_from_bytes(b"-".as_ptr(), 1);
    let joined = crate::array::js_array_join(buf, dash);
    assert_eq!(crate::string::string_as_str(joined), "10-44-7-44-9");

    // Plain Array control: the arm above must decline it.
    let values = [10.0, 44.0];
    let arr = crate::array::js_array_from_f64(values.as_ptr(), values.len() as u32);
    let joined = crate::array::js_array_join(arr, std::ptr::null());
    assert_eq!(crate::string::string_as_str(joined), "10,44");
}

// THR6: a Number key on a typed array reached through a plain-array site.
// `js_array_set_f64_extend` used to clean the receiver first (null for every
// tracked non-array header) and then allocate a fresh empty array: the store
// was lost. The header now decides before the clean.

fn boxed(ta: *mut TypedArrayHeader) -> f64 {
    f64::from_bits(crate::value::POINTER_TAG | ta as u64)
}

#[test]
fn js_array_set_f64_extend_stores_into_a_typed_array_receiver() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[0.0, 0.0, 0.0]);
    let out = crate::array::js_array_set_f64_extend(as_array(ta), 1, 70000.0);
    assert_eq!(out as usize, ta as usize, "the receiver stays the receiver");
    assert_eq!(read_back(ta, 3), vec![0.0, 4464.0, 0.0]);
    // Out of range: dropped, never grown.
    crate::array::js_array_set_f64_extend(as_array(ta), 9, 5.0);
    assert_eq!(read_back(ta, 3), vec![0.0, 4464.0, 0.0]);
}

#[test]
fn js_put_value_set_number_key_on_a_typed_array_is_its_numeric_index() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[0.0; 4]);
    let t = boxed(ta);
    let int32 = |n: i32| f64::from(n);
    crate::proxy::js_put_value_set(t, 3.0, 70000.0, t, 0);
    crate::proxy::js_put_value_set(t, int32(2), 7.0, t, 0);
    crate::proxy::js_put_value_set(t, 1.5, 9.0, t, 0); // canonical numeric, not an integer: nothing
    crate::proxy::js_put_value_set(t, f64::NAN, 9.0, t, 0);
    crate::proxy::js_put_value_set(t, -1.0, 9.0, t, 0);
    crate::proxy::js_put_value_set(t, 4.0, 9.0, t, 0); // out of range
    crate::proxy::js_put_value_set(t, -0.0, 5.0, t, 0); // element 0
    assert_eq!(read_back(ta, 4), vec![5.0, 0.0, 7.0, 4464.0]);
}

#[test]
fn typed_array_set_number_key_declines_what_is_not_its_to_answer() {
    let _serialized = crate::array::test_serialize();
    let ta = typed(UINT16, &[0.0; 2]);
    let owner = ta as usize;
    assert!(crate::typedarray_props::typed_array_set_number_key(
        owner, 1.0, 3.0
    ));
    // A string key is not a Number key.
    let s = crate::string::js_string_from_bytes(b"1".as_ptr(), 1);
    let skey = f64::from_bits(crate::value::STRING_TAG | s as u64);
    assert!(!crate::typedarray_props::typed_array_set_number_key(
        owner, skey, 4.0
    ));
    // A plain array is not an integer-indexed exotic object.
    let arr = crate::array::js_array_alloc(2);
    assert!(!crate::typedarray_props::typed_array_set_number_key(
        arr as usize,
        0.0,
        1.0
    ));
    assert_eq!(read_back(ta, 2), vec![0.0, 3.0]);
}

/// `join(separator)` runs `ToString(separator)`: a Symbol separator is a
/// TypeError on the buffer-backed Uint8Array path too, also for an empty
/// array, rather than the text "Symbol()" (#15046).
#[test]
fn js_array_join_value_rejects_a_symbol_separator_on_a_uint8array() {
    for values in [&[1.0, 2.0][..], &[][..]] {
        let u8a = uint8_buffer(values);
        let symbol = unsafe { crate::symbol::js_symbol_new_empty() };
        let thrown = crate::exception::catch_thrown(|| js_array_join_value(u8a, symbol));
        let Err(caught) = thrown else {
            panic!(
                "join(Symbol()) on a Uint8Array of {} returned",
                values.len()
            );
        };
        let name = unsafe { crate::iterator_helpers::get(caught.value(), b"name") };
        let name = crate::string::with_string_value_bytes(name, |b| b.to_vec());
        assert_eq!(name.as_deref(), Some(&b"TypeError"[..]));
    }
    let dash = crate::string::js_string_from_bytes(b"-".as_ptr(), 1);
    let joined = js_array_join_value(
        uint8_buffer(&[1.0, 2.0]),
        f64::from_bits(crate::value::STRING_TAG | dash as u64),
    );
    assert_eq!(crate::string::string_as_bytes(joined), b"1-2");
}
