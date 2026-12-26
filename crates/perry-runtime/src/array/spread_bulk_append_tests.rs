//! `js_array_concat`'s bulk append: a dense source at least as long as the
//! destination is copied in one pass. The layout-note counter is the subject;
//! the element checks hold for both paths.

use super::header::{array_has_raw_f64_layout_flag, clear_array_numeric_layout};
use super::header_gc_slots::{
    test_dense_move_layout_classified_slots, test_reset_dense_move_layout_classified_slots,
};
use super::*;
use crate::value::{TAG_HOLE, TAG_UNDEFINED};

fn of(values: &[f64]) -> *mut ArrayHeader {
    values
        .iter()
        .fold(js_array_alloc(values.len() as u32), |a, v| {
            js_array_push_f64(a, *v)
        })
}

fn bits(arr: *const ArrayHeader) -> Vec<u64> {
    let arr = clean_arr_ptr(arr);
    unsafe {
        let slots = array_elements_ptr(arr) as *const u64;
        (0..(*arr).length as usize).map(|i| *slots.add(i)).collect()
    }
}

fn string(text: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

fn pointer() -> f64 {
    crate::value::js_nanbox_pointer(js_array_alloc(0) as i64)
}

fn notes() -> usize {
    crate::object::TEST_LAYOUT_NOTE_SLOT_CALLS.with(std::cell::Cell::get)
}

/// Concatenate and return the result with the layout notes the call made.
fn concat(dest: *mut ArrayHeader, src: *mut ArrayHeader) -> (*mut ArrayHeader, usize) {
    let before = notes();
    let out = js_array_concat(dest, src);
    (out, notes() - before)
}

fn assert_bulk(dest: &[f64], src: &[f64]) -> *mut ArrayHeader {
    let (dest_arr, src_arr) = (of(dest), of(src));
    let mut expected = bits(dest_arr);
    expected.extend(bits(src_arr).into_iter().map(
        |b| {
            if b == TAG_HOLE {
                TAG_UNDEFINED
            } else {
                b
            }
        },
    ));
    let source_before = bits(src_arr);
    let (out, noted) = concat(dest_arr, src_arr);
    assert_eq!(noted, 0, "expected one bulk copy, not per-element stores");
    assert_eq!(bits(out), expected);
    assert_eq!(
        bits(src_arr),
        source_before,
        "the source must not be written"
    );
    out
}

fn numbers(n: usize) -> Vec<f64> {
    (0..n).map(|i| i as f64 + 0.5).collect()
}

#[test]
fn numeric_pointer_string_and_mixed_sources_copy_in_bulk() {
    let out = assert_bulk(&[], &numbers(40));
    assert!(unsafe { array_has_raw_f64_layout_flag(out) });
    assert_bulk(&[], &(0..40).map(|_| pointer()).collect::<Vec<_>>());
    assert_bulk(&[], &(0..40).map(|_| string("element")).collect::<Vec<_>>());
    let out = assert_bulk(&numbers(2), &[1.0, pointer(), string("s"), 2.0]);
    assert!(!unsafe { array_has_raw_f64_layout_flag(out) });
    let out = assert_bulk(&[pointer()], &numbers(8));
    assert!(!unsafe { array_has_raw_f64_layout_flag(out) });
}

#[test]
fn holes_become_undefined() {
    let hole = f64::from_bits(TAG_HOLE);
    assert_bulk(&[1.0], &[hole, 2.0, hole, pointer(), hole]);
}

#[test]
fn empty_source_and_empty_destination() {
    assert_bulk(&[], &[]);
    assert_bulk(&[7.0], &[]);
    assert_bulk(&[], &[7.0]);
}

#[test]
fn a_frozen_source_copies_and_stays_unwritten() {
    let src = of(&numbers(8));
    crate::object::js_object_freeze(crate::value::js_nanbox_pointer(src as i64));
    let (out, noted) = concat(js_array_alloc(0), src);
    assert_eq!(noted, 0);
    assert_eq!(bits(out), bits(src));
}

#[test]
fn an_int32_boxed_element_is_stored_as_a_double_under_a_numeric_layout() {
    let src = of(&[1.0, 2.0, 3.0]);
    unsafe {
        let slots = array_elements_ptr(src) as *mut u64;
        clear_array_numeric_layout(src);
        *slots.add(1) = 0x7FFE_0000_0000_0009;
    }
    let (out, _) = concat(of(&[0.5]), src);
    assert!(unsafe { array_has_raw_f64_layout_flag(out) });
    assert_eq!(bits(out)[2], 9.0_f64.to_bits());
}

#[test]
fn a_destination_that_must_grow_takes_one_bulk_copy() {
    let src = numbers(10_000);
    let out = assert_bulk(&[-1.0], &src);
    unsafe { assert!((*out).capacity >= 10_001) };
}

#[test]
fn a_source_shorter_than_the_destination_stores_only_its_own_elements() {
    // Many small spreads into one literal must cost the appended range, not the
    // whole destination each time.
    let mut out = of(&[pointer(), pointer(), pointer()]);
    let chunk = of(&[pointer(), pointer()]);
    test_reset_dense_move_layout_classified_slots();
    let before = notes();
    for _ in 0..1000 {
        out = js_array_concat(out, chunk);
    }
    assert_eq!(notes() - before, 2000);
    assert_eq!(test_dense_move_layout_classified_slots(), 0);
    assert_eq!(bits(out).len(), 2003);
}

#[test]
fn doubling_self_appends_and_middle_spreads_keep_order() {
    let a = of(&numbers(3));
    let out = js_array_concat(a, a);
    assert_eq!(bits(out).len(), 6);
    assert_eq!(bits(out)[..3], bits(out)[3..]);
    // `[x, ...a, y]`
    let mut middle = of(&[1.0]);
    middle = js_array_concat(middle, of(&numbers(20)));
    middle = js_array_push_f64(middle, 2.0);
    assert_eq!(bits(middle).len(), 22);
    assert_eq!(bits(middle)[0], 1.0_f64.to_bits());
    assert_eq!(bits(middle)[21], 2.0_f64.to_bits());
}
