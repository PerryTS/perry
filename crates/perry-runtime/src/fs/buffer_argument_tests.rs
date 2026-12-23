//! What the fs calls take for a buffer: a Buffer or a view, by the value's kind.

use super::{buffer_len_from_value, buffer_ptr_from_value};

#[test]
fn only_a_byte_view_is_a_buffer() {
    let buffer = crate::buffer::js_buffer_alloc(8, 0);
    let value = crate::value::js_nanbox_pointer(buffer as i64);
    assert_eq!(buffer_ptr_from_value(value), buffer);
    assert_eq!(buffer_len_from_value(value), 8);

    let object = crate::object::js_object_alloc(0, 1);
    let text = crate::string::js_string_from_bytes(b"a longer string".as_ptr(), 15);
    for other in [
        crate::value::js_nanbox_pointer(object as i64),
        f64::from_bits(crate::value::JSValue::string_ptr(text).bits()),
        f64::from_bits(crate::value::TAG_NULL),
        f64::from_bits(crate::value::TAG_UNDEFINED),
        1e300,
        0.1,
        -7.0,
        f64::NAN,
    ] {
        assert!(buffer_ptr_from_value(other).is_null());
        assert_eq!(buffer_len_from_value(other), 0);
    }
}

#[test]
fn the_length_of_a_view_is_in_bytes() {
    let numbers =
        crate::typedarray::js_typed_array_new_empty(crate::typedarray::KIND_FLOAT64 as i32, 3);
    let value = crate::value::js_nanbox_pointer(numbers as i64);
    assert_eq!(buffer_len_from_value(value), 24);
}
