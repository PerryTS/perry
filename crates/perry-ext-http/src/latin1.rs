//! The text of a header field: one character for each byte on the wire.

/// The bytes of a checked field, which has no character above 0xff.
pub(crate) fn encode(text: String) -> Vec<u8> {
    match text.is_ascii() {
        true => text.into_bytes(),
        false => text.chars().map(|c| c as u8).collect(),
    }
}

/// An encoded head, its text as bytes.
pub(crate) fn encode_head(head: Vec<u8>) -> Vec<u8> {
    match std::str::from_utf8(&head) {
        Ok(text) if !text.is_ascii() => encode_field(text),
        _ => head,
    }
}

/// The bytes of a field. One with a character that is no byte keeps its
/// UTF-8: cut to bytes, it could become a line break.
pub(crate) fn encode_field(text: &str) -> Vec<u8> {
    match !text.is_ascii() && text.chars().all(|c| c <= '\u{ff}') {
        true => encode(text.to_string()),
        false => text.as_bytes().to_vec(),
    }
}

/// The bytes of an HTTP/2 field, which Node writes as the low byte of each
/// UTF-16 unit. `None` for one that nghttp2 leaves out of the block.
pub(crate) fn encode_h2_field(name: &str, text: &str) -> Option<Vec<u8>> {
    let bytes: Vec<u8> = match text.is_ascii() {
        true => text.as_bytes().to_vec(),
        false => text.encode_utf16().map(|unit| unit as u8).collect(),
    };
    keeps_h2_field(name, &bytes).then_some(bytes)
}

/// Whether nghttp2 keeps a field of a header block. A pseudo-header and a
/// value with a NUL are not left out: they are an error of the whole block.
pub(crate) fn keeps_h2_field(name: &str, value: &[u8]) -> bool {
    let blank = |b: Option<&u8>| matches!(b, Some(b' ' | b'\t'));
    name.starts_with(':')
        || !blank(value.first())
            && !blank(value.last())
            && value
                .iter()
                .all(|b| matches!(b, 0 | b'\t' | b' '..=b'~' | 0x80..))
}

pub(crate) fn decode(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) if text.is_ascii() => text,
        Ok(text) => text.bytes().map(char::from).collect(),
        Err(error) => error.into_bytes().into_iter().map(char::from).collect(),
    }
}

#[test]
fn http2_drops_a_field_that_could_split() {
    let field = |text| encode_h2_field("x", text);
    for text in ["a\rb", "a\nb", "\u{10a}Z", "\u{7f}", " a", "a\t"] {
        assert_eq!(field(text), None, "{text:?}");
    }
    assert_eq!(field("a\tb").as_deref(), Some(&b"a\tb"[..]));
    assert_eq!(field("\u{e9}\u{20ac}").as_deref(), Some(&b"\xe9\xac"[..]));
    assert_eq!(field("").as_deref(), Some(&b""[..]));
    assert!(encode_h2_field(":path", "a\nb").is_some());
}

#[test]
fn a_byte_is_a_character() {
    for (text, bytes) in [
        ("caf\u{e9}", &b"caf\xe9"[..]),
        ("caf\u{c3}\u{a9}", b"caf\xc3\xa9"),
        ("a", b"a"),
    ] {
        assert_eq!(encode(text.to_string()), bytes);
        assert_eq!(encode_field(text), bytes);
        assert_eq!(decode(bytes.to_vec()), text);
    }
    assert_eq!(encode_field("\u{10a}"), "\u{10a}".as_bytes());
    assert_eq!(encode_head("a: \u{e9}\r\n".into()), b"a: \xe9\r\n");
}
