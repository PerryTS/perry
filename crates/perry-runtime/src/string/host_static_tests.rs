//! `perry_host_string_is_static_v1`: image strings and the empty singleton
//! answer 1; heap strings, other tags and unowned words answer 0.
use super::*;
use crate::value::{POINTER_MASK, POINTER_TAG, STRING_TAG};

#[test]
fn image_and_empty_strings_are_static_everything_else_is_not() {
    let _scope = crate::gc::GcSuppressScope::new();
    let image = crate::value::addr_class::image_string_for_tests() as u64;
    assert_eq!(perry_host_string_is_static_v1(STRING_TAG | image), 1);
    let empty = crate::string::js_get_empty_string() as u64;
    assert_eq!(perry_host_string_is_static_v1(STRING_TAG | empty), 1);

    let heap = crate::string::js_string_from_bytes(b"a heap string, not short".as_ptr(), 24);
    assert_eq!(perry_host_string_is_static_v1(STRING_TAG | heap as u64), 0);
    // The image address under another tag is not a string word.
    assert_eq!(perry_host_string_is_static_v1(POINTER_TAG | image), 0);
    assert_eq!(perry_host_string_is_static_v1(1.5f64.to_bits()), 0);
    let sym = crate::symbol::js_symbol_well_known_iterator().to_bits();
    assert_eq!(perry_host_string_is_static_v1(sym), 0);
    assert_eq!(
        perry_host_string_is_static_v1(STRING_TAG | (0x1234_5678_9abc & POINTER_MASK)),
        0
    );
    assert_eq!(perry_host_string_is_static_v1(STRING_TAG), 0);
}
