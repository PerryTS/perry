//! `o[i]` on a GC-headed receiver that is no Array, ordinary object, closure,
//! collection, buffer or typed array (a Date, an Error, a Promise): the
//! ordinary [[Get]] / [[Set]] of the key, never a word of the receiver's cell
//! or of the memory behind it.

use super::{POINTER_MASK, js_dyn_index_get, js_dyn_index_set, may_be_index_text};

const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

fn receivers() -> Vec<(&'static str, f64)> {
    vec![
        ("Date", crate::date::js_date_new_from_value(0.0)),
        (
            "Error",
            crate::value::js_nanbox_pointer(crate::error::js_error_new() as i64),
        ),
        (
            "Promise",
            crate::value::js_nanbox_pointer(crate::promise::js_promise_resolved(1.0) as i64),
        ),
    ]
}

#[test]
fn a_fresh_receiver_has_no_indexed_property_at_any_index() {
    for (name, receiver) in receivers() {
        // 0..7 lie inside the cell, 100_000 and i32::MAX far behind it: the
        // old tail loaded `receiver + 8 + 8 * index` for each of them.
        for index in [0.0, 1.0, 2.0, 5.0, 7.0, 100_000.0, f64::from(i32::MAX)] {
            assert_eq!(
                js_dyn_index_get(receiver, index).to_bits(),
                UNDEFINED,
                "{name}[{index}]"
            );
        }
    }
}

#[test]
fn the_polymorphic_reader_answers_undefined_not_nan() {
    for (name, receiver) in receivers() {
        let raw = (receiver.to_bits() & crate::value::POINTER_MASK) as i64;
        for index in [0.0, 1.0, 5.0, -1.0, 1.5, 4_294_967_295.0] {
            assert_eq!(
                crate::object::js_object_get_index_polymorphic(raw, index).to_bits(),
                UNDEFINED,
                "{name}[{index}]"
            );
        }
    }
}

#[test]
fn an_index_store_creates_an_own_property_both_readers_find() {
    for (name, receiver) in receivers() {
        let raw = (receiver.to_bits() & crate::value::POINTER_MASK) as i64;
        js_dyn_index_set(receiver, 1.0, 42.0);
        assert_eq!(js_dyn_index_get(receiver, 1.0), 42.0, "{name}[1]");
        assert_eq!(
            crate::object::js_object_get_index_polymorphic(raw, 1.0),
            42.0,
            "{name}[1] (polymorphic)"
        );
        assert_eq!(
            js_dyn_index_get(receiver, 0.0).to_bits(),
            UNDEFINED,
            "{name}[0]"
        );
        assert_eq!(
            js_dyn_index_get(receiver, 2.0).to_bits(),
            UNDEFINED,
            "{name}[2]"
        );
        // The polymorphic store used to hand the receiver to the array setter,
        // which refused it and dropped the value.
        crate::object::js_object_set_index_polymorphic(raw, 3.0, 7.5);
        assert_eq!(js_dyn_index_get(receiver, 3.0), 7.5, "{name}[3]");
    }
}

#[test]
fn an_array_keeps_its_element_read() {
    let mut array = crate::array::js_array_alloc(2);
    array = crate::array::js_array_push_f64(array, 10.0);
    array = crate::array::js_array_push_f64(array, 20.0);
    let receiver = crate::value::js_nanbox_pointer(array as i64);
    assert_eq!(js_dyn_index_get(receiver, 0.0), 10.0);
    assert_eq!(js_dyn_index_get(receiver, 1.0), 20.0);
    assert_eq!(js_dyn_index_get(receiver, 2.0).to_bits(), UNDEFINED);
    assert_eq!(js_dyn_index_get(receiver, 100_000.0).to_bits(), UNDEFINED);
}

/// Every text that is an array index is left to the complete store, as a
/// short string and as a heap string; an ordinary name is not.
#[test]
fn an_index_text_is_left_to_the_complete_store() {
    let short = |s: &str| {
        crate::value::JSValue::try_short_string(s.as_bytes())
            .unwrap()
            .bits()
    };
    let heap = |s: &str| {
        let p = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
        crate::value::STRING_TAG | (p as u64 & POINTER_MASK)
    };
    for (text, left) in [
        ("0", true),
        ("9", true),
        ("42", true),
        ("", true),
        ("a", false),
        ("-1", false),
        ("id", false),
    ] {
        assert_eq!(may_be_index_text(short(text)), left, "short {text:?}");
        assert_eq!(may_be_index_text(heap(text)), left, "heap {text:?}");
    }
    assert!(may_be_index_text(heap("4294967294")));
    assert!(!may_be_index_text(heap("productId")));
}
