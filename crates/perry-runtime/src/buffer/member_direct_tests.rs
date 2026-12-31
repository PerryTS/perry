use super::*;
use crate::value::TAG_HOLE;

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

fn buffer(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::buffer_from_slice(bytes)
}

fn name(text: &str) -> f64 {
    let text = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(JSValue::string_ptr(text).bits())
}

fn text(value: f64) -> Option<Vec<u8>> {
    if value.to_bits() == TAG_HOLE {
        return None;
    }
    let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let value = JSValue::from_bits(value.to_bits());
    Some(
        unsafe { crate::string::js_string_key_bytes(value, &mut short) }
            .unwrap()
            .to_vec(),
    )
}

const TO_STRING: i32 = abi::BUFFER_MEMBER_TO_STRING;

#[test]
fn a_decode_agrees_with_the_builtin_body() {
    let buf = buffer("plain text, \u{e9}\u{4e2d}\u{1f600} and \u{0}more".as_bytes());
    let mut answered = 0;
    for encoding in [
        "utf8",
        "utf-8",
        "hex",
        "base64",
        "base64url",
        "latin1",
        "binary",
        "ascii",
        "utf16le",
        "ucs2",
        "ucs-2",
        "utf-16le",
    ] {
        let encoding = name(encoding);
        for (start, end) in [
            (0.0, 5.0),
            (3.0, 14.0),
            (12.0, 15.0),
            (13.0, 1e9),
            (5.0, 5.0),
            (9.0, 2.0),
            (1e12, 1e13),
            (UNDEFINED, UNDEFINED),
        ] {
            let direct = js_buffer_text_direct(buf, encoding, start, end, TO_STRING);
            let body = js_buffer_member_builtin(buf, encoding, start, end, TO_STRING, 3);
            assert_eq!(text(direct), text(body), "{start} {end}");
            answered += usize::from(text(direct).is_some());
        }
    }
    assert_eq!(answered, 96);
    for tag in 0..=6 {
        let direct = js_buffer_text_direct(buf, UNDEFINED, 2.0, 16.0, tag);
        let body = js_buffer_member_builtin(buf, 2.0, 16.0, UNDEFINED, tag, 2);
        assert!(text(direct).is_some());
        assert_eq!(text(direct), text(body), "{tag}");
    }
}

#[test]
fn a_view_shares_the_store_and_its_offset() {
    let buf = buffer(b"0123456789");
    let view = js_buffer_view_direct(buf, 2.0, 8.0);
    let inner = js_buffer_view_direct(view, 1.0, UNDEFINED);
    assert_eq!(
        text(js_buffer_text_direct(inner, UNDEFINED, 0.0, 3.0, 4)).unwrap(),
        b"345"
    );
    let empty = js_buffer_view_direct(view, 5.0, 1.0);
    assert_eq!(
        text(js_buffer_text_direct(empty, UNDEFINED, 0.0, 3.0, 0)).unwrap(),
        b""
    );
}

#[test]
fn what_is_converted_or_refused_misses() {
    let buf = buffer(b"0123456789");
    let missed = |r: f64| r.to_bits() == TAG_HOLE;
    for odd in [-1.0, 0.5, f64::NAN, f64::INFINITY, name("1")] {
        assert!(missed(js_buffer_view_direct(buf, odd, 4.0)), "{odd}");
        assert!(missed(js_buffer_view_direct(buf, 0.0, odd)), "{odd}");
        assert!(missed(js_buffer_text_direct(buf, UNDEFINED, odd, 4.0, 0)));
    }
    for encoding in [name("UTF8"), name("nope"), name(""), 5.0] {
        assert!(missed(js_buffer_text_direct(
            buf, encoding, 0.0, 4.0, TO_STRING
        )));
    }
    let bytes = crate::value::js_nanbox_pointer(crate::buffer::js_uint8array_alloc(4) as i64);
    for other in [bytes, name("text"), UNDEFINED, 5.0] {
        assert!(missed(js_buffer_view_direct(other, 0.0, 1.0)));
        assert!(missed(js_buffer_text_direct(other, UNDEFINED, 0.0, 1.0, 0)));
    }
}
