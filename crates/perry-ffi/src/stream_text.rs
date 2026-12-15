//! Decoding the byte chunks of a stream that has a `setEncoding` encoding.
//! Encodings are the runtime's Buffer tags: 0 utf8, 1 hex, 2 base64,
//! 3 base64url, 4 latin1, 5 ascii, 6 utf16le.

use crate::{BufferHeader, JsValue, StringHeader};
use std::borrow::Cow;

unsafe extern "C" {
    fn js_buffer_to_string(buffer: *const BufferHeader, encoding: i32) -> *mut StringHeader;
}

/// The bytes of `pending` and then `chunk` that decode on their own. Bytes of
/// an unfinished character or base64 group stay in `pending` for the next
/// chunk, unless `end` says there is none. Allocates no JavaScript value.
pub fn take_decodable<'a>(
    pending: &mut Vec<u8>,
    chunk: &'a [u8],
    encoding: i32,
    end: bool,
) -> Cow<'a, [u8]> {
    let mut bytes = if pending.is_empty() {
        Cow::Borrowed(chunk)
    } else {
        pending.extend_from_slice(chunk);
        Cow::Owned(std::mem::take(pending))
    };
    let held = match (encoding, end) {
        // A last odd utf16le byte is no character: Node drops it.
        (6, true) => bytes.len() % 2,
        (_, true) => 0,
        _ => unfinished_len(&bytes, encoding),
    };
    let ready = bytes.len() - held;
    if !end {
        pending.extend_from_slice(&bytes[ready..]);
    }
    match &mut bytes {
        Cow::Borrowed(slice) => *slice = &slice[..ready],
        Cow::Owned(owned) => owned.truncate(ready),
    }
    bytes
}

/// How many trailing bytes wait for the next chunk.
fn unfinished_len(bytes: &[u8], encoding: i32) -> usize {
    match encoding {
        0 => {
            let continuation = bytes.iter().rev().take(3);
            let tail = continuation.take_while(|b| **b & 0xC0 == 0x80).count();
            let Some(lead) = bytes.len().checked_sub(tail + 1).map(|at| bytes[at]) else {
                return 0;
            };
            let width = match lead {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => 0,
            };
            if tail + 1 < width {
                tail + 1
            } else {
                0
            }
        }
        2 | 3 => bytes.len() % 3,
        6 => {
            let odd = bytes.len() % 2;
            let units = &bytes[..bytes.len() - odd];
            let splits_pair = matches!(units, [.., 0xD8..=0xDB]);
            odd + if splits_pair { 2 } else { 0 }
        }
        _ => 0,
    }
}

/// `Buffer.from(bytes).toString(encoding)`.
pub fn decode_bytes(bytes: &[u8], encoding: i32) -> JsValue {
    let buffer = crate::alloc_buffer(bytes);
    // SAFETY: `buffer` is the live Buffer allocated above; the runtime leases
    // its bytes before it allocates the string.
    JsValue::from_string_ptr(unsafe { js_buffer_to_string(buffer, encoding) })
}

#[cfg(test)]
mod tests {
    use super::take_decodable;

    /// Feeds `chunks`, then the end, and returns every non-empty piece.
    fn pieces(encoding: i32, chunks: &[&[u8]]) -> Vec<Vec<u8>> {
        let mut pending = Vec::new();
        let mut out: Vec<Vec<u8>> = chunks
            .iter()
            .map(|chunk| take_decodable(&mut pending, chunk, encoding, false).into_owned())
            .collect();
        out.push(take_decodable(&mut pending, &[], encoding, true).into_owned());
        assert!(pending.is_empty());
        out.retain(|piece| !piece.is_empty());
        out
    }

    #[test]
    fn a_split_utf8_character_waits_for_its_last_byte() {
        let text = "a\u{e9}\u{20ac}\u{1f600}b".as_bytes();
        for cut in 0..=text.len() {
            for piece in pieces(0, &[&text[..cut], &text[cut..]]) {
                assert!(std::str::from_utf8(&piece).is_ok(), "cut {cut}: {piece:?}");
            }
        }
        assert_eq!(
            pieces(0, &[b"a\xe2", b"\x82", b"\xacb"]),
            [&b"a"[..], "\u{20ac}b".as_bytes()]
        );
    }

    #[test]
    fn the_end_releases_an_unfinished_utf8_character() {
        assert_eq!(pieces(0, &[b"a\xe2\x82"]), [&b"a"[..], b"\xe2\x82"]);
        assert_eq!(pieces(0, &[b"\x80\x80\x80\x80"]), [b"\x80\x80\x80\x80"]);
    }

    #[test]
    fn base64_emits_whole_groups_until_the_end() {
        for encoding in [2, 3] {
            assert_eq!(
                pieces(encoding, &[&[1, 2, 3, 4], &[5]]),
                [&[1, 2, 3][..], &[4, 5]]
            );
        }
    }

    #[test]
    fn utf16_keeps_units_and_surrogate_pairs_whole() {
        assert_eq!(pieces(6, &[&[0x61], &[0]]), [[0x61, 0]]);
        assert_eq!(
            pieces(6, &[&[0x3d, 0xd8], &[0x4d, 0xdc]]),
            [[0x3d, 0xd8, 0x4d, 0xdc]]
        );
        assert_eq!(
            pieces(6, &[&[0x61, 0, 0x3d, 0xd8]]),
            [[0x61, 0], [0x3d, 0xd8]]
        );
        assert_eq!(pieces(6, &[&[0x61, 0, 0x62]]), [[0x61, 0]]);
    }

    #[test]
    fn single_byte_encodings_hold_nothing() {
        for encoding in [1, 4, 5] {
            assert_eq!(pieces(encoding, &[&[0xe2], &[0xff]]), [[0xe2], [0xff]]);
        }
    }
}
