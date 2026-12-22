//! `plain_data_len` / `plain_data_entry` (the CopyDataProperties proof read
//! entry by entry) agree with `Object.keys` + a by-name get on every object
//! they admit, and refuse an object with an accessor.

use super::{plain_data_entry, plain_data_len};

fn boxed(obj: *mut super::ObjectHeader) -> f64 {
    crate::value::js_nanbox_pointer(obj as i64)
}

fn string_value(text: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
}

fn set(obj: *mut super::ObjectHeader, name: &str, value: f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    super::js_object_set_field_by_name(obj, key, value);
}

fn text(value: f64) -> String {
    crate::string::with_string_value_bytes(value, |b| String::from_utf8_lossy(b).into_owned())
        .expect("a string key")
}

/// Every entry the walk yields is the `Object.keys` key at that position and
/// the by-name get of it.
fn assert_walk_agrees(obj: *mut super::ObjectHeader) {
    let value = boxed(obj);
    let count = unsafe { plain_data_len(value) }.expect("a plain literal is admitted");
    let keys = super::js_object_keys(obj);
    assert_eq!(count, crate::array::js_array_length(keys));
    for pos in 0..count {
        let (key, bits) = unsafe { plain_data_entry(value, pos) }.expect("entry in range");
        let expected_key = crate::array::js_array_get_f64(keys, pos);
        assert_eq!(
            text(f64::from_bits(key)),
            text(expected_key),
            "key at {pos}"
        );
        let key_ptr = crate::string::js_string_materialize_to_heap(expected_key);
        let expected = super::js_object_get_field_by_name_f64(obj, key_ptr);
        assert_eq!(bits, expected.to_bits(), "value at {pos}");
    }
    assert_eq!(unsafe { plain_data_entry(value, count) }, None);
}

#[test]
fn plain_walk_agrees_with_keys_and_get() {
    let obj = super::js_object_alloc_plain(0);
    set(obj, "type", string_value("string"));
    set(obj, "short", string_value("v"));
    set(obj, "default", 3.5);
    assert_walk_agrees(obj);
}

#[test]
fn plain_walk_sees_a_late_key() {
    let obj = super::js_object_alloc_plain(0);
    set(obj, "type", string_value("boolean"));
    assert_walk_agrees(obj);
    set(obj, "multiple", f64::from_bits(crate::value::TAG_TRUE));
    set(obj, "type", string_value("string"));
    assert_walk_agrees(obj);
    assert_eq!(unsafe { plain_data_len(boxed(obj)) }, Some(2));
}

extern "C" fn type_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    string_value("string")
}

#[test]
fn plain_walk_refuses_an_accessor_and_a_non_object() {
    let obj = super::js_object_alloc_plain(0);
    set(obj, "short", string_value("v"));
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(type_getter, 0), 0);
    let bag = super::js_object_alloc_plain(0);
    set(bag, "get", crate::value::js_nanbox_pointer(getter as i64));
    super::js_object_define_property(boxed(obj), string_value("type"), boxed(bag));
    assert_eq!(unsafe { plain_data_len(boxed(obj)) }, None);
    assert_eq!(unsafe { plain_data_entry(boxed(obj), 0) }, None);
    assert_eq!(
        unsafe { plain_data_len(string_value("not an object")) },
        None
    );
    assert_eq!(unsafe { plain_data_len(3.0) }, None);
}

/// An array-index key enumerates first: a list holding one is not key order.
#[test]
fn plain_walk_refuses_an_index_key() {
    let obj = super::js_object_alloc_plain(0);
    set(obj, "b", string_value("first added"));
    set(obj, "1", string_value("enumerated first"));
    assert_eq!(unsafe { plain_data_len(boxed(obj)) }, None);
    assert_eq!(unsafe { plain_data_entry(boxed(obj), 0) }, None);
}
