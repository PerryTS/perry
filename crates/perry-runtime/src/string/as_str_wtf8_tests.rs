//! `string_as_str` over WTF-8 payloads (#16746), and the callers that must keep
//! a lone surrogate reading the payload as bytes instead.
use super::*;

/// `"\uD800a"` as Perry stores it.
const LONE: &[u8] = b"\xED\xA0\x80a";

fn heap(bytes: &[u8]) -> *mut StringHeader {
    js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn bytes_of<'a>(s: *const StringHeader) -> &'a [u8] {
    string_as_bytes(s)
}

#[test]
fn string_as_str_never_borrows_a_lone_surrogate_as_str() {
    let s = heap(LONE);
    assert_ne!(unsafe { (*s).flags } & STRING_FLAG_HAS_LONE_SURROGATES, 0);
    let text: &str = &string_as_str(s);
    // A `&str` must hold UTF-8: the unchecked borrow of `ED A0 80` did not.
    assert!(std::str::from_utf8(text.as_bytes()).is_ok());
    assert_eq!(text, "\u{FFFD}a");
    assert_eq!(bytes_of(s), LONE);
}

#[test]
fn string_as_str_borrows_proven_and_valid_payloads() {
    let s = heap("héllo".as_bytes());
    assert!(matches!(
        string_as_str(s),
        std::borrow::Cow::Borrowed("héllo")
    ));
}

#[test]
fn string_as_str_replaces_each_ill_formed_sequence_and_keeps_its_neighbours() {
    for (bytes, text) in [
        (&b"\x80x"[..], "\u{FFFD}x"),
        (b"\xE2AB", "\u{FFFD}AB"),
        (b"a\xF0\x9F", "a\u{FFFD}"),
        (b"\xED\xA0\x80\xED\xB0", "\u{FFFD}\u{FFFD}\u{FFFD}"),
        (b"\xED\xA0\x80\xE2\x82\xAC", "\u{FFFD}\u{20AC}"),
    ] {
        assert_eq!(string_as_str(heap(bytes)), text, "{bytes:x?}");
    }
}

#[test]
fn upper_case_search_tells_a_lone_surrogate_from_u_fffd() {
    let find = |s: &[u8], needle: &[u8]| {
        super::slice_ops::js_string_to_upper_case_index_of(heap(s), heap(needle))
    };
    assert_eq!(find(LONE, "\u{FFFD}".as_bytes()), -1);
    assert_eq!(find(LONE, b"A"), 1);
    assert_eq!(find(b"\xC3\xA9\xED\xA0\x80", b"\xED\xA0\x80"), 1);
}

#[test]
fn byte_callers_keep_a_lone_surrogate() {
    let s = heap(LONE);
    let space = heap(b" ");
    assert_eq!(
        bytes_of(js_string_pad_start(s, 4.0, space)),
        b"  \xED\xA0\x80a"
    );
    assert_eq!(
        bytes_of(js_string_pad_end(s, 3.0, space)),
        b"\xED\xA0\x80a "
    );
    assert_eq!(bytes_of(js_string_big(s)), b"<big>\xED\xA0\x80a</big>");

    let a = heap(b"a");
    let b = heap(b"b");
    let subject = heap(b"\xED\xA0\x80a\xED\xA0\x80a");
    assert_eq!(
        bytes_of(crate::regex::js_string_replace_string(subject, a, b)),
        b"\xED\xA0\x80b\xED\xA0\x80a"
    );
    assert_eq!(
        bytes_of(crate::regex::js_string_replace_all_string(subject, a, b)),
        b"\xED\xA0\x80b\xED\xA0\x80b"
    );

    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let upper = heap(b"\xED\xA0\x80A");
    assert_eq!(
        bytes_of(js_string_to_locale_lower_case(upper, undefined)),
        LONE
    );

    let parts = js_string_split(subject, a);
    let part = |i: u32| {
        let bits = crate::array::js_array_get_f64(parts, i).to_bits();
        bytes_of((bits & crate::value::POINTER_MASK) as *const StringHeader)
    };
    assert_eq!(crate::array::js_array_length(parts), 3);
    assert_eq!(part(0), b"\xED\xA0\x80");
    assert_eq!(part(1), b"\xED\xA0\x80");
    assert_eq!(part(2), b"");
}
