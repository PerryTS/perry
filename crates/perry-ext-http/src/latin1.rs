//! The text of a header field: one character for each byte on the wire.

/// The bytes of a checked field, which has no character above 0xff.
pub(crate) fn encode(text: String) -> Vec<u8> {
    match text.is_ascii() {
        true => text.into_bytes(),
        false => text.chars().map(|c| c as u8).collect(),
    }
}

pub(crate) fn decode(bytes: Vec<u8>) -> String {
    match String::from_utf8(bytes) {
        Ok(text) if text.is_ascii() => text,
        Ok(text) => text.bytes().map(char::from).collect(),
        Err(error) => error.into_bytes().into_iter().map(char::from).collect(),
    }
}

#[test]
fn a_byte_is_a_character() {
    for (text, bytes) in [
        ("caf\u{e9}", &b"caf\xe9"[..]),
        ("caf\u{c3}\u{a9}", b"caf\xc3\xa9"),
        ("a", b"a"),
    ] {
        assert_eq!(encode(text.to_string()), bytes);
        assert_eq!(decode(bytes.to_vec()), text);
    }
}
