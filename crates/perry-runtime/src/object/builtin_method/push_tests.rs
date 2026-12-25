//! `push` of several values through its direct entries.
use super::*;
use crate::array::{js_array_get_f64, js_array_length, ArrayHeader};

fn push(recv: f64, args: &[f64]) -> f64 {
    let key = TAG_UNDEFINED;
    unsafe {
        match *args {
            [a, b] => js_bm_push2(0, recv, key, 0, a, b, std::ptr::null()),
            [a, b, c] => js_bm_push3(0, recv, key, 0, a, b, c, std::ptr::null()),
            [a, b, c, d] => js_bm_push4(0, recv, key, 0, a, b, c, d, std::ptr::null()),
            [a, b, c, d, e] => js_bm_push5(0, recv, key, 0, a, b, c, d, e, std::ptr::null()),
            _ => unreachable!(),
        }
    }
}

fn elements(recv: f64) -> Vec<f64> {
    let arr = crate::array::clean_arr_ptr(raw(recv) as *const ArrayHeader);
    (0..js_array_length(arr))
        .map(|i| js_array_get_f64(arr, i))
        .collect()
}

/// The values land in argument order behind what the array holds, the answer
/// is the new length, and a reference from before the array grew still names
/// it.
#[test]
fn several_values_are_appended_in_order_through_growth() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let recv = boxed_ptr(crate::array::js_array_alloc(1).cast());
    let mut expected: Vec<f64> = Vec::new();
    for round in 0..60 {
        let next = expected.len();
        let values: Vec<f64> = (next..next + 2 + round % 4).map(|v| v as f64).collect();
        expected.extend(&values);
        assert_eq!(push(recv, &values), expected.len() as f64);
    }
    assert_eq!(elements(recv), expected);
}

/// An array with a named property that is not the site's key is a plain array
/// for the call (`array_recv`), also after the push replaced its head.
#[test]
fn an_array_with_a_named_property_takes_the_values() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    let atom = |name: &'static [u8]| crate::string::static_key_atom(name);
    let key = JSValue::string_ptr(atom(b"push")).bits();
    unsafe {
        let arr = crate::array::js_array_alloc(1);
        let arr = crate::array::named_props::array_named_property_set(arr, atom(b"tag"), 7.0);
        let recv = boxed_ptr(arr.cast());
        assert!(array_recv(recv, key).is_some());
        for at in [0.0, 2.0, 4.0] {
            js_bm_push2(0, recv, key, 0, at, at + 1.0, std::ptr::null());
        }
        assert_eq!(elements(recv), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        let live = crate::array::clean_arr_ptr(raw(recv) as *const ArrayHeader);
        assert_eq!(
            crate::array::array_named_property_get_by_name(live, "tag"),
            Some(7.0)
        );
    }
}

/// The refusal comes before the first value is stored.
#[test]
fn an_array_that_takes_no_element_keeps_its_length() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    for close in [
        crate::object::js_object_freeze as extern "C" fn(f64) -> f64,
        crate::object::js_object_seal,
        crate::object::js_object_prevent_extensions,
    ] {
        let recv = boxed_ptr(crate::array::js_array_alloc(8).cast());
        push(recv, &[1.0, 2.0]);
        close(recv);
        for args in [&[3.0, 4.0][..], &[3.0, 4.0, 5.0, 6.0, 7.0]] {
            crate::exception::catch_js_throw(|| push(recv, args)).expect_err("a TypeError");
        }
        assert_eq!(elements(recv), [1.0, 2.0]);
    }
}
