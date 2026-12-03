//! A string another holder names is never grown in place: `js_string_append`
//! mutates only a refcount-1 string, and every store of a string into a heap
//! slot (Map/Set key and value, overflow Table, spill buffer, Promise value,
//! WeakMap value, arguments slot) ends that state.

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

fn boxed(s: *mut StringHeader) -> f64 {
    f64::from_bits(crate::value::JSValue::string_ptr(s).bits())
}

fn text(s: *const StringHeader) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(string_data(s), (*s).byte_len as usize).to_vec() }
}

fn grow(acc: *mut StringHeader) -> *mut StringHeader {
    js_string_append(acc, js_string_from_bytes(b"cd".as_ptr(), 2))
}

#[test]
fn a_map_key_is_not_grown_in_place() {
    let acc = accumulator();
    let map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(map, boxed(acc), 1.0);
    let grown = grow(acc);
    assert_ne!(grown, acc, "the stored key is shared, so append copies");
    assert_eq!(text(acc), b"ab");
    assert_eq!(text(grown), b"abcd");
}

#[test]
fn a_map_value_is_not_grown_in_place() {
    let acc = accumulator();
    let map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(map, 1.0, boxed(acc));
    let grown = grow(acc);
    assert_ne!(grown, acc);
    assert_eq!(text(acc), b"ab");
}

#[test]
fn a_set_member_is_not_grown_in_place() {
    let acc = accumulator();
    let set = crate::set::js_set_alloc(4);
    crate::set::js_set_add(set, boxed(acc));
    let grown = grow(acc);
    assert_ne!(grown, acc);
    assert_eq!(text(acc), b"ab");
}

#[test]
fn a_sole_owner_still_grows_in_place() {
    let acc = accumulator();
    let grown = grow(acc);
    assert_eq!(grown, acc, "no other holder: the fast append is kept");
    assert_eq!(text(grown), b"abcd");
}
