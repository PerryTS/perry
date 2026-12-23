//! Object rest from a source whose properties are not slots of its key list.
use super::*;

fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn names(object: *const ObjectHeader) -> Vec<String> {
    let keys = crate::object::js_object_keys(object);
    let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    (0..crate::array::js_array_length(keys))
        .map(|i| {
            let name = crate::array::js_array_get(keys, i);
            let bytes = unsafe { crate::string::js_string_key_bytes(name, &mut short) }.unwrap();
            String::from_utf8(bytes.to_vec()).unwrap()
        })
        .collect()
}

fn excluded(names: &[&str]) -> *mut ArrayHeader {
    let list = crate::array::js_array_alloc_with_length(names.len() as u32);
    for (i, name) in names.iter().enumerate() {
        crate::array::js_array_set(list, i as u32, crate::JSValue::string_ptr(key(name)));
    }
    list
}

#[test]
fn rest_copies_the_elements_of_a_plain_object_and_keeps_its_store() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = crate::object::js_object_alloc_plain(0);
        for (name, value) in [("9", 9.0), ("b", 1.0), ("2", 2.0), ("5", 5.0), ("a", 3.0)] {
            if name.as_bytes()[0].is_ascii_digit() {
                assert!(crate::array::plain_elements::set_by_name_admitting(
                    source,
                    key(name),
                    value
                ));
            } else {
                js_object_set_field_by_name(source, key(name), value);
            }
        }
        assert!(!crate::array::plain_elements::store_of(source).is_null());
        let rest = js_object_rest(source, excluded(&["5", "b"]));
        assert_eq!(names(rest), ["2", "9", "a"]);
        assert_eq!(js_object_get_field_by_name(rest, key("9")).as_number(), 9.0);
        assert!(!crate::array::plain_elements::store_of(source).is_null());
        assert_eq!(names(source), ["2", "5", "9", "b", "a"]);
    }
}

#[test]
fn rest_copies_an_array_and_a_primitive_string_by_index() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let array = crate::array::js_array_alloc_with_length(3);
    for i in 0..3 {
        crate::array::js_array_set(array, i, crate::JSValue::number(f64::from(i) + 0.5));
    }
    let rest = js_object_rest(array.cast(), excluded(&["1"]));
    assert_eq!(names(rest), ["0", "2"]);
    assert_eq!(js_object_get_field_by_name(rest, key("2")).as_number(), 2.5);

    let rest = js_object_rest(key("a longer text").cast_const().cast(), excluded(&["0"]));
    assert_eq!(names(rest).len(), 12);
    assert_eq!(names(rest)[0], "1");
}
