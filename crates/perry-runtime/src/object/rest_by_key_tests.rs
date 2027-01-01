//! Object rest from a source whose properties are not slots of its key list.
use super::*;

fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn boxed(object: *const ObjectHeader) -> f64 {
    crate::value::js_nanbox_pointer(object as i64)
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
        let rest = js_object_rest(boxed(source), excluded(&["5", "b"]));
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
    let rest = js_object_rest(boxed(array.cast()), excluded(&["1"]));
    assert_eq!(names(rest), ["0", "2"]);
    assert_eq!(js_object_get_field_by_name(rest, key("2")).as_number(), 2.5);

    // Text of every length has its characters by index.
    for text in [
        "",
        "a",
        "abc",
        "abcde",
        "abcdef",
        "a longer text",
        "\u{e9}\u{20ac}",
    ] {
        let source = crate::string::js_string_new_sso(text.as_ptr(), text.len() as u32);
        let rest = js_object_rest(source, excluded(&["0"]));
        let count = text.chars().count();
        let wanted: Vec<String> = (1..count).map(|i| i.to_string()).collect();
        assert_eq!(names(rest), wanted, "{text:?}");
        let store = unsafe { crate::array::plain_elements::store_of(rest) };
        assert_eq!(store.is_null(), wanted.is_empty(), "{text:?}");
    }
    for primitive in [5.0, f64::from_bits(crate::value::TAG_TRUE)] {
        assert!(names(js_object_rest(primitive, excluded(&[]))).is_empty());
    }
}

fn element(object: *const ObjectHeader, index: u32) -> Option<Vec<u16>> {
    unsafe {
        let store = crate::array::plain_elements::store_of(object);
        let bits = crate::array::plain_elements::get(store, index)?;
        Some(crate::string::code_units(f64::from_bits(bits)))
    }
}

#[test]
fn rest_of_a_string_holds_each_code_unit_as_an_element() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    // a, a pair, e acute, a lone half, z
    let text = [0x61, 0xd83d, 0xde00, 0xe9, 0xd800, 0x7a];
    let mut bytes = "a\u{1f600}\u{e9}".as_bytes().to_vec();
    bytes.extend_from_slice(&[0xed, 0xa0, 0x80, b'z']);
    let source = crate::string::js_string_from_wtf8_bytes(bytes.as_ptr(), bytes.len() as u32);
    let source = crate::value::js_nanbox_string(source as i64);
    assert_eq!(crate::string::code_units(source), text);
    let rest = js_object_rest(
        source,
        excluded(&["1", "01", "-0", "length", "4294967295", "5"]),
    );
    assert_eq!(names(rest), ["0", "2", "3", "4"]);
    for (i, unit) in text.iter().enumerate() {
        let wanted = (i != 1 && i != 5).then(|| vec![*unit]);
        assert_eq!(element(rest, i as u32), wanted, "{i}");
    }
}

#[test]
fn rest_of_a_string_has_elements_past_the_largest_added_index() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let limit = crate::array::plain_elements::PLAIN_ELEMENTS_MAX_INDEX as usize;
    let text = "x".repeat(limit + 1);
    let source = crate::value::js_nanbox_string(key(&text) as i64);
    let rest = js_object_rest(source, excluded(&["0"]));
    assert_eq!(element(rest, 0), None);
    assert_eq!(element(rest, limit as u32), Some(vec![0x78]));
    assert_eq!(element(rest, limit as u32 + 1), None);
}

#[test]
fn copies_of_a_string_hold_each_code_unit_as_an_element() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    // a, a pair, a lone half
    let text = [0x61, 0xd83d, 0xde00, 0xd800];
    let mut bytes = "a\u{1f600}".as_bytes().to_vec();
    bytes.extend_from_slice(&[0xed, 0xa0, 0x80]);
    let source = crate::string::js_string_from_wtf8_bytes(bytes.as_ptr(), bytes.len() as u32);
    let source = crate::value::js_nanbox_string(source as i64);
    let named = |copy: unsafe extern "C" fn(f64, f64) -> f64| unsafe {
        let target = crate::object::js_object_alloc_plain(0);
        js_object_set_field_by_name(target, key("z"), 1.0);
        copy(boxed(target), source)
    };
    for (copy, wanted) in [
        (
            unsafe { crate::object::js_object_assign_fresh(source) },
            &["0", "1", "2", "3"][..],
        ),
        (
            named(crate::object::js_object_assign_one),
            &["0", "1", "2", "3", "z"],
        ),
        (
            named(crate::object::js_object_literal_spread),
            &["0", "1", "2", "3", "z"],
        ),
    ] {
        let copy = crate::value::js_nanbox_get_pointer(copy) as *const ObjectHeader;
        assert_eq!(names(copy), wanted);
        for (i, unit) in text.iter().enumerate() {
            assert_eq!(element(copy, i as u32), Some(vec![*unit]), "{i}");
        }
    }
}
