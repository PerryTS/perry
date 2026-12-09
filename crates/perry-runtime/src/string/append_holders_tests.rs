//! `js_string_append` grows only a refcount-1 string in place. A holder never
//! sees one: the compiled read of the append target that hands the string on
//! marks it held (codegen `demote_extracted_string_binding`), so the runtime
//! stores mark nothing.

use super::{js_string_append, js_string_from_bytes, string_data, StringHeader};

/// The growth arm's result: a fresh refcount-1 accumulator with spare capacity.
fn accumulator() -> *mut StringHeader {
    let a = js_string_from_bytes(b"a".as_ptr(), 1);
    let b = js_string_from_bytes(b"b".as_ptr(), 1);
    let acc = js_string_append(a, b);
    assert_eq!(
        unsafe { (*acc).refcount },
        1,
        "growth arm yields a sole owner"
    );
    assert!(unsafe { (*acc).capacity } > 8, "room to append in place");
    acc
}

fn text(s: *const StringHeader) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(string_data(s), (*s).byte_len as usize).to_vec() }
}

fn grow(acc: *mut StringHeader) -> *mut StringHeader {
    js_string_append(acc, js_string_from_bytes(b"cd".as_ptr(), 2))
}

#[test]
fn a_sole_owner_still_grows_in_place() {
    let acc = accumulator();
    let grown = grow(acc);
    assert_eq!(grown, acc, "no other holder: the fast append is kept");
    assert_eq!(text(grown), b"abcd");
}
