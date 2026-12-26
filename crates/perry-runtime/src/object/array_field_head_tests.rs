//! Which property the head of a grown Array goes back into.

use super::array_field_head::{js_array_field_head_store, js_own_data_or_undefined};
use super::*;
use crate::array::{js_array_alloc, js_array_push_f64, ArrayHeader};
use crate::value::{js_nanbox_pointer, js_nanbox_string};

fn boxed<T>(pointer: *mut T) -> f64 {
    js_nanbox_pointer(pointer as i64)
}

/// A full Array and the head it has after one more push.
fn grown() -> (f64, f64) {
    let old = js_array_alloc(4);
    let mut head: *mut ArrayHeader = old;
    while head == old {
        head = js_array_push_f64(head, 1.0);
    }
    (boxed(old), boxed(head))
}

fn with_object(run: impl FnOnce(*mut ObjectHeader, *const crate::StringHeader, f64)) {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let key = crate::string::intern_ascii_literal(b"items");
    run(js_object_alloc(0, 0), key, js_nanbox_string(key as i64))
}

#[test]
fn the_head_goes_into_a_property_that_holds_the_old_one() {
    with_object(|object, name, key| {
        let (old, head) = grown();
        js_object_set_field_by_name(object, name, old);
        js_array_field_head_store(boxed(object), key, head);
        let held = js_own_data_or_undefined(boxed(object), key);
        assert_eq!(held.to_bits(), head.to_bits());
    });
}

#[test]
fn another_value_stays() {
    with_object(|object, name, key| {
        let (_, head) = grown();
        let (other_old, _) = grown();
        for other in [boxed(js_array_alloc(2)), other_old, 7.0] {
            js_object_set_field_by_name(object, name, other);
            js_array_field_head_store(boxed(object), key, head);
            let held = js_own_data_or_undefined(boxed(object), key);
            assert_eq!(held.to_bits(), other.to_bits());
        }
    });
}

#[test]
fn an_absent_property_stays_absent() {
    with_object(|object, _, key| {
        let (_, head) = grown();
        js_array_field_head_store(boxed(object), key, head);
        let held = js_own_data_or_undefined(boxed(object), key);
        assert_eq!(held.to_bits(), crate::value::TAG_UNDEFINED);
    });
}

#[test]
fn a_frozen_object_keeps_the_old_head() {
    with_object(|object, name, key| {
        let (old, head) = grown();
        js_object_set_field_by_name(object, name, old);
        js_object_freeze(boxed(object));
        js_array_field_head_store(boxed(object), key, head);
        let held = js_own_data_or_undefined(boxed(object), key);
        assert_eq!(held.to_bits(), old.to_bits());
    });
}

#[test]
fn a_holder_that_is_no_object_is_left_alone() {
    with_object(|_, _, key| {
        let (_, head) = grown();
        for holder in [f64::from_bits(crate::value::TAG_NULL), 3.0, key, head] {
            js_array_field_head_store(holder, key, head);
            let read = js_own_data_or_undefined(holder, key);
            assert_eq!(read.to_bits(), crate::value::TAG_UNDEFINED);
        }
    });
}
