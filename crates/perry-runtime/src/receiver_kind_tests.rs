//! A writer takes its receiver by the tag of the word: a value whose tag names
//! no object is no receiver, whatever its payload is.

use crate::value::{BIGINT_TAG, INTERNAL_WORD_TAG, POINTER_TAG, SHORT_STRING_TAG, STRING_TAG};

/// The tags of the kinds that are no object.
const OTHER_TAGS: [u64; 4] = [SHORT_STRING_TAG, STRING_TAG, BIGINT_TAG, INTERNAL_WORD_TAG];

#[test]
fn a_receiver_word_names_an_address_only_as_a_pointer_or_raw() {
    use crate::value::addr_class::receiver_addr;
    assert_eq!(receiver_addr(0x1234_5678), 0x1234_5678);
    assert_eq!(receiver_addr(POINTER_TAG | 0x1234_5678), 0x1234_5678);
    for tag in OTHER_TAGS {
        assert_eq!(receiver_addr(tag | 0x1234_5678), 0);
    }
    for number in [1.5f64, -1.5, 2.5, 1e300, f64::NAN] {
        assert_eq!(receiver_addr(number.to_bits()), 0);
    }
}

#[test]
fn map_and_set_writers_take_no_other_kind() {
    let map = crate::map::js_map_alloc(4);
    let set = crate::set::js_set_alloc(4);
    crate::map::js_map_set(map, 1.0, 1.0);
    crate::set::js_set_add(set, 1.0);
    for tag in OTHER_TAGS {
        crate::map::js_map_set((tag | map as u64) as *mut _, 2.0, 2.0);
        crate::set::js_set_add((tag | set as u64) as *mut _, 2.0);
        assert_eq!(
            crate::map::js_map_delete((tag | map as u64) as *mut _, 1.0),
            0
        );
        assert_eq!(
            crate::set::js_set_delete((tag | set as u64) as *mut _, 1.0),
            0
        );
    }
    assert_eq!(crate::map::js_map_size(map), 1);
    assert_eq!(crate::set::js_set_size(set), 1);
    crate::map::js_map_set((POINTER_TAG | map as u64) as *mut _, 2.0, 2.0);
    crate::set::js_set_add((POINTER_TAG | set as u64) as *mut _, 2.0);
    assert_eq!(crate::map::js_map_size(map), 2);
    assert_eq!(crate::set::js_set_size(set), 2);
}

#[test]
fn array_writers_take_no_other_kind() {
    let arr = crate::array::js_array_push_f64(crate::array::js_array_alloc(4), 1.0);
    for tag in OTHER_TAGS {
        let word = (tag | arr as u64) as *mut crate::array::ArrayHeader;
        crate::array::js_array_push_f64(word, 2.0);
        crate::array::js_array_fill(word, 3.0);
    }
    assert_eq!(crate::array::js_array_length(arr), 1);
    assert_eq!(crate::array::js_array_get_f64(arr, 0), 1.0);
}

#[test]
fn an_index_store_on_a_primitive_is_the_ordinary_set() {
    let text = crate::string::js_string_from_bytes(b"a longer text".as_ptr(), 13);
    let primitives = [
        f64::from_bits(STRING_TAG | text as u64),
        f64::from_bits(crate::value::TAG_TRUE),
        1.5,
        1e300,
    ];
    for value in primitives {
        crate::object::js_object_set_index_polymorphic(value.to_bits() as i64, 0.0, 4.0);
    }
    let first = unsafe { *crate::string::string_data(text) };
    assert_eq!(first, b'a');
    let arr = crate::array::js_array_push_f64(crate::array::js_array_alloc(4), 1.0);
    crate::object::js_object_set_index_polymorphic(arr as i64, 0.0, 3.0);
    assert_eq!(crate::array::js_array_get_f64(arr, 0), 3.0);
    crate::object::js_object_set_index_polymorphic((POINTER_TAG | arr as u64) as i64, 0.0, 4.0);
    assert_eq!(crate::array::js_array_get_f64(arr, 0), 4.0);
}

#[test]
fn byte_writers_take_no_other_kind() {
    let buf = crate::buffer::js_buffer_alloc(4, 7);
    let source = crate::buffer::js_buffer_alloc(4, 9);
    let source_value = f64::from_bits(POINTER_TAG | source as u64);
    for tag in OTHER_TAGS {
        let word = (tag | buf as u64) as *mut crate::buffer::BufferHeader;
        crate::buffer::js_buffer_fill_range(word, 1, 0, 4);
        crate::buffer::js_buffer_fill_value_range(word, 1.0, 0, 4, 0);
        crate::buffer::js_buffer_set_from(word, source, 0);
        crate::buffer::js_buffer_set_from_value(word, source_value, 0.0);
    }
    assert_eq!(crate::buffer::js_buffer_get(buf, 0), 7);
    // An array is no byte buffer either.
    let arr = crate::array::js_array_push_f64(crate::array::js_array_alloc(4), 1.0);
    crate::buffer::js_buffer_fill_range(arr.cast(), 1, 0, 4);
    assert_eq!(crate::array::js_array_get_f64(arr, 0), 1.0);
    crate::buffer::js_buffer_set_from_value(
        (POINTER_TAG | buf as u64) as *mut _,
        source_value,
        0.0,
    );
    assert_eq!(crate::buffer::js_buffer_get(buf, 0), 9);
}

#[test]
fn copied_fields_go_to_an_object() {
    unsafe {
        let null = f64::from_bits(crate::value::TAG_NULL);
        let source = crate::object::js_object_create(null);
        let key = crate::string::js_string_from_bytes(b"a".as_ptr(), 1);
        let source_ptr = (source.to_bits() & crate::value::POINTER_MASK) as *mut _;
        crate::object::js_object_set_field_by_name(source_ptr, key, 5.0);
        let target = crate::object::js_object_create(null).to_bits() & crate::value::POINTER_MASK;
        for tag in OTHER_TAGS {
            crate::object::js_object_copy_own_fields((tag | target) as i64, source);
        }
        let read = || crate::object::js_object_get_field_by_name_f64(target as *const _, key);
        assert_eq!(read().to_bits(), crate::value::TAG_UNDEFINED);
        crate::object::js_object_copy_own_fields((POINTER_TAG | target) as i64, source);
        assert_eq!(read(), 5.0);
    }
}

#[test]
fn the_store_sites_give_a_primitive_no_property() {
    use crate::typed_feedback::{
        js_typed_feedback_array_set_index_or_string, js_typed_feedback_array_set_string_key,
        js_typed_feedback_object_set_index_polymorphic,
    };
    let text = crate::string::js_string_from_bytes(b"a longer text".as_ptr(), 13);
    let key = crate::string::js_string_from_bytes(b"0".as_ptr(), 1);
    let object = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let receivers = [
        f64::from_bits(STRING_TAG | text as u64),
        crate::string::js_string_new_sso(b"ab".as_ptr(), 2),
        f64::from_bits(crate::value::TAG_TRUE),
        2.5,
        1e300,
    ];
    for receiver in receivers {
        for value in [4.0, object] {
            js_typed_feedback_array_set_string_key(0, receiver, key, value);
            js_typed_feedback_object_set_index_polymorphic(0, receiver, 0.0, value);
            let bound = js_typed_feedback_array_set_index_or_string(0, receiver, 0.0, value, 0);
            assert_eq!(bound.to_bits(), receiver.to_bits());
        }
    }
    let data = unsafe { std::slice::from_raw_parts(crate::string::string_data(text), 13) };
    assert_eq!(data, b"a longer text");
}
