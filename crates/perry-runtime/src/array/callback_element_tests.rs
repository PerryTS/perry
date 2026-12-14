//! `js_array_callback_element`: the element a generated callback loop reads
//! when the array's own slot cannot answer.

use super::*;

fn array_of(values: &[f64]) -> *mut ArrayHeader {
    let mut arr = js_array_alloc(values.len() as u32);
    for &value in values {
        arr = js_array_push_f64(arr, value);
    }
    arr
}

fn boxed(addr: usize) -> f64 {
    crate::value::js_nanbox_pointer(addr as i64)
}

fn element(arr: *const ArrayHeader, index: u32) -> f64 {
    js_array_callback_element(arr as i64, index)
}

fn is_absent(value: f64) -> bool {
    value.to_bits() == crate::value::TAG_HOLE
}

#[test]
fn an_own_element_is_its_value_and_undefined_is_present() {
    let _serialized = test_serialize();
    let arr = array_of(&[1.0, f64::from_bits(crate::value::TAG_UNDEFINED)]);
    assert_eq!(element(arr, 0), 1.0);
    assert_eq!(element(arr, 1).to_bits(), crate::value::TAG_UNDEFINED);
}

#[test]
fn a_hole_and_an_index_past_the_length_are_absent() {
    let _serialized = test_serialize();
    let arr = js_array_push_hole(array_of(&[1.0]));
    assert!(is_absent(element(arr, 1)));
    assert!(is_absent(element(arr, 2)));
    assert!(is_absent(element(std::ptr::null(), 0)));
}

#[test]
fn a_grown_arrays_stale_head_answers_from_the_live_one() {
    let _serialized = test_serialize();
    let stale = array_of(&[1.0, 2.0]);
    let live = unsafe { js_array_grow(stale, (*stale).capacity + 1) };
    assert_ne!(stale, live, "premise: the growth moved the array");
    js_array_set_f64(live, 1, 20.0);
    assert_eq!(element(stale, 1), 20.0);
}

#[test]
fn an_index_past_a_short_store_is_not_read_from_it() {
    let _serialized = test_serialize();
    let arr = array_of(&[1.0]);
    js_array_set_length(arr, 4_000_000.0);
    assert_eq!(element(arr, 0), 1.0);
    assert!(is_absent(element(arr, 3_999_999)));
}

#[test]
fn a_hole_reads_the_arrays_own_prototype() {
    let _serialized = test_serialize();
    let arr = js_array_push_hole(array_of(&[1.0]));
    let proto = crate::object::js_object_alloc(0, 1);
    crate::object::js_object_set_field_by_name(
        proto,
        crate::string::intern_ascii_literal(b"1"),
        7.0,
    );
    crate::object::js_object_set_prototype_of(boxed(arr as usize), boxed(proto as usize));
    assert_eq!(element(arr, 1), 7.0);
}
