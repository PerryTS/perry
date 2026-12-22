//! The structured-clone hooks read and rebuild internal slots exactly.
use super::*;

fn string(text: &str) -> u64 {
    JSValue::string_ptr(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ))
    .bits()
}

fn text(bits: u64) -> String {
    String::from_utf8(unsafe { string_bytes(bits) }.expect("a string")).unwrap()
}

#[test]
fn date_value_round_trips_through_a_new_date() {
    let date = perry_host_structured_date_new_v1(1_700_000_000_000.0);
    assert_eq!(perry_host_structured_kind_v1(date), STRUCTURED_DATE);
    assert_eq!(
        perry_host_structured_date_value_v1(date),
        1_700_000_000_000.0
    );
    let invalid = perry_host_structured_date_new_v1(f64::NAN);
    assert!(perry_host_structured_date_value_v1(invalid).is_nan());
}

#[test]
fn map_and_set_entries_skip_deleted_slots_in_insertion_order() {
    let map = perry_host_structured_collection_new_v1(STRUCTURED_MAP);
    assert_eq!(perry_host_structured_kind_v1(map), STRUCTURED_MAP);
    for (k, v) in [(1.0f64, 10.0f64), (2.0, 20.0), (3.0, 30.0)] {
        assert_eq!(
            perry_host_structured_collection_add_v1(map, k.to_bits(), f64::to_bits(v)),
            map
        );
    }
    crate::map::js_map_delete((map & POINTER_MASK) as *mut _, 2.0);
    let entries = perry_host_structured_collection_entries_v1(map);
    let array = (entries & POINTER_MASK) as *const crate::array::ArrayHeader;
    let read = |i: u32| crate::array::js_array_get_f64(array, i);
    assert_eq!(unsafe { (*array).length }, 4);
    assert_eq!((read(0), read(1), read(2), read(3)), (1.0, 10.0, 3.0, 30.0));

    let set = perry_host_structured_collection_new_v1(STRUCTURED_SET);
    assert_eq!(perry_host_structured_kind_v1(set), STRUCTURED_SET);
    perry_host_structured_collection_add_v1(set, 7.0f64.to_bits(), TAG_UNDEFINED);
    perry_host_structured_collection_add_v1(set, 8.0f64.to_bits(), TAG_UNDEFINED);
    let values = perry_host_structured_collection_entries_v1(set);
    let array = (values & POINTER_MASK) as *const crate::array::ArrayHeader;
    assert_eq!(unsafe { (*array).length }, 2);
    assert_eq!(crate::array::js_array_get_f64(array, 1), 8.0);
}

#[test]
fn error_parts_keep_kind_message_and_stack() {
    let error = perry_host_structured_error_new_v1(
        string("TypeError"),
        string("bad thing"),
        string("TypeError: bad thing\n    at x"),
    );
    assert_eq!(perry_host_structured_kind_v1(error), STRUCTURED_ERROR);
    let (mut name, mut message, mut stack) = (0, 0, 0);
    assert!(perry_host_structured_error_parts_v1(
        error,
        &mut name,
        &mut message,
        &mut stack
    ));
    assert_eq!(text(name), "TypeError");
    assert_eq!(text(message), "bad thing");
    assert_eq!(text(stack), "TypeError: bad thing\n    at x");
    // An Error without an own message has none after the clone either.
    let bare = perry_host_structured_error_new_v1(string("NotAKind"), TAG_UNDEFINED, TAG_UNDEFINED);
    assert!(perry_host_structured_error_parts_v1(
        bare,
        &mut name,
        &mut message,
        &mut stack
    ));
    assert_eq!(text(name), "Error");
    assert_eq!(message, TAG_UNDEFINED);
}

#[test]
fn error_new_keeps_an_inline_message_and_stack() {
    // A host passes a short message or stack as an inline (SSO) string; it
    // is still a string, not "no message".
    let inline = |text: &str| JSValue::try_short_string(text.as_bytes()).unwrap().bits();
    let error =
        perry_host_structured_error_new_v1(string("RangeError"), inline("oops"), inline("at x"));
    let (mut name, mut message, mut stack) = (0, 0, 0);
    assert!(perry_host_structured_error_parts_v1(
        error,
        &mut name,
        &mut message,
        &mut stack
    ));
    assert_eq!(text(name), "RangeError");
    assert_ne!(message, TAG_UNDEFINED, "the inline message was dropped");
    assert_eq!(text(message), "oops");
    assert_eq!(text(stack), "at x");

    // A heap stack stays rooted while the inline message is materialized.
    let error = perry_host_structured_error_new_v1(
        string("TypeError"),
        inline("no"),
        string("at a long frame"),
    );
    assert!(perry_host_structured_error_parts_v1(
        error,
        &mut name,
        &mut message,
        &mut stack
    ));
    assert_eq!(text(message), "no");
    assert_eq!(text(stack), "at a long frame");
}

#[test]
fn primitive_wrappers_rewrap_their_primitive() {
    let number = perry_host_structured_wrap_primitive_v1(3.5f64.to_bits());
    assert_eq!(
        perry_host_structured_kind_v1(number),
        STRUCTURED_NUMBER_OBJECT
    );
    assert_eq!(
        f64::from_bits(perry_host_structured_wrapped_primitive_v1(number)),
        3.5
    );
    let boolean = perry_host_structured_wrap_primitive_v1(crate::value::TAG_TRUE);
    assert_eq!(
        perry_host_structured_kind_v1(boolean),
        STRUCTURED_BOOLEAN_OBJECT
    );
    // A plain number is not a wrapper.
    assert_eq!(
        perry_host_structured_kind_v1(3.5f64.to_bits()),
        STRUCTURED_NONE
    );
}

#[test]
fn clone_error_descriptions_match_v8_no_side_effects_to_string() {
    let description = unsafe { crate::symbol::js_symbol_new(f64::from_bits(string("s"))) };
    assert_eq!(
        text(perry_host_structured_value_description_v1(
            description.to_bits()
        )),
        "Symbol(s)"
    );
    let object = crate::object::js_object_alloc(0, 0);
    let object_bits = JSValue::pointer(object as *const u8).bits();
    assert_eq!(
        text(perry_host_structured_value_description_v1(object_bits)),
        "#<Object>"
    );
}

/// V8 serializes an Error's own `cause`; the host codec reads it and sets it
/// on the clone. An Error without a cause has none.
#[test]
fn error_cause_round_trips_through_the_host_codec() {
    let error =
        perry_host_structured_error_new_v1(string("RangeError"), string("r"), TAG_UNDEFINED);
    let mut cause = 0;
    assert!(
        !perry_host_structured_error_cause_v1(error, &mut cause),
        "no own cause yet"
    );
    perry_host_structured_error_set_cause_v1(error, 42.0f64.to_bits());
    assert!(perry_host_structured_error_cause_v1(error, &mut cause));
    assert_eq!(f64::from_bits(cause), 42.0);
    // A string cause comes back as a string the host can own, same contents.
    perry_host_structured_error_set_cause_v1(error, string("why"));
    assert!(perry_host_structured_error_cause_v1(error, &mut cause));
    assert_eq!(text(cause), "why");
    // Not an Error: no cause.
    assert!(!perry_host_structured_error_cause_v1(
        3.0f64.to_bits(),
        &mut cause
    ));
}

#[test]
fn detach_refuses_an_untransferable_array_buffer() {
    crate::gc::ensure_gc_initialized();
    let pooled = crate::buffer::pool::alloc_view(8192, 8);
    let ab = crate::buffer::view::backing_of(pooled as usize);
    let bits = crate::value::js_nanbox_pointer(ab as i64).to_bits();
    assert_eq!(perry_host_structured_detach_array_buffer_v1(bits), 2);
    assert!(!crate::buffer::is_detached_buffer(ab));
}
