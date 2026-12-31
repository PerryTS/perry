//! A JS string as UTF-8. The runtime stores half a surrogate pair as its three
//! bytes of WTF-8, which are not UTF-8: outside the program it is U+FFFD.

use alloc::{borrow::Cow, vec::Vec};

/// Flag of a string header: the payload holds half a surrogate pair.
pub const STRING_FLAG_HAS_LONE_SURROGATES: u32 = 1;
/// Flag of a string header: the payload is canonical WTF-8.
pub const STRING_FLAG_WTF8_VALIDATED: u32 = 1 << 2;

/// The payload `text` of a string header as UTF-8. Its flags and its length in
/// UTF-16 units spare a proven or an ASCII text the scan.
#[inline]
pub fn payload_to_utf8(flags: u32, utf16_len: u32, text: &[u8]) -> Cow<'_, [u8]> {
    let proof = STRING_FLAG_WTF8_VALIDATED | STRING_FLAG_HAS_LONE_SURROGATES;
    if flags & proof == STRING_FLAG_WTF8_VALIDATED || utf16_len as usize == text.len() {
        return Cow::Borrowed(text);
    }
    to_utf8(text)
}

/// [`payload_to_utf8`] of a text without a header.
pub fn to_utf8(text: &[u8]) -> Cow<'_, [u8]> {
    let Some(first) = next_half(text, 0) else {
        return Cow::Borrowed(text);
    };
    let mut out = Vec::with_capacity(text.len());
    let (mut copied, mut at) = (0, Some(first));
    while let Some(half) = at {
        out.extend_from_slice(&text[copied..half]);
        copied = half + 3;
        let lead = text[half + 1] < 0xb0;
        if lead
            && next_half(&text[..text.len().min(copied + 3)], copied) == Some(copied)
            && text[copied + 1] >= 0xb0
        {
            let unit =
                |at: usize| u32::from(text[at + 1] & 0x0f) << 6 | u32::from(text[at + 2] & 0x3f);
            let point = 0x1_0000 + (unit(half) << 10) + (unit(copied) & 0x3ff);
            let mut buffer = [0; 4];
            let pair = char::from_u32(point).unwrap_or(char::REPLACEMENT_CHARACTER);
            out.extend_from_slice(pair.encode_utf8(&mut buffer).as_bytes());
            copied += 3;
        } else {
            out.extend_from_slice("\u{fffd}".as_bytes());
        }
        at = next_half(text, copied);
    }
    out.extend_from_slice(&text[copied..]);
    Cow::Owned(out)
}

/// Where the next half of a pair starts: ED, then A0 or more.
fn next_half(text: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        at += text.get(at..)?.iter().position(|&byte| byte == 0xed)?;
        if text.get(at + 1..at + 3)?[0] >= 0xa0 {
            return Some(at);
        }
        at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_pair_is_the_replacement_character() {
        for (stored, wire) in [
            (&b"a\xed\xa0\xbdb"[..], "a\u{fffd}b"),
            (b"\xed\xb8\x80", "\u{fffd}"),
            (b"\xed\xb8\x80\xed\xa0\xbd", "\u{fffd}\u{fffd}"),
            (b"\xed\xa0\xbd\xed\xa0\xbd\xed\xb8\x80", "\u{fffd}\u{1f600}"),
            (b"\xed\x9f\xbf\xed\xa0\xbd", "\u{d7ff}\u{fffd}"),
        ] {
            assert_eq!(to_utf8(stored), wire.as_bytes());
        }
    }

    #[test]
    fn other_text_is_borrowed() {
        for text in ["", "abc", "\u{e9}\u{d7ff}", "\u{1f600}"] {
            assert!(
                matches!(to_utf8(text.as_bytes()), Cow::Borrowed(_)),
                "{text}"
            );
        }
        // Cut in the middle of a character.
        assert!(matches!(to_utf8(b"a\xed\xa0"), Cow::Borrowed(_)));
    }

    #[test]
    fn a_proven_text_is_not_read() {
        let half = b"\xed\xa0\xbd";
        assert_eq!(
            payload_to_utf8(STRING_FLAG_WTF8_VALIDATED, 1, half),
            &half[..]
        );
        for flags in [0, 1, 1 | STRING_FLAG_WTF8_VALIDATED] {
            assert_eq!(payload_to_utf8(flags, 1, half), "\u{fffd}".as_bytes());
        }
    }
}
