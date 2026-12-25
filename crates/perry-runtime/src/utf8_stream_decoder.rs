//! Node's `string_decoder` UTF-8 core: an INCREMENTAL decoder that replaces
//! invalid sequences with U+FFFD and, crucially, holds an incomplete
//! multi-byte sequence across a chunk boundary instead of mangling it.
//!
//! # Why this lives in perry-runtime (#9490)
//!
//! The logic below is not new — it was written for `node:string_decoder` and
//! has always lived in `perry-stdlib/src/string_decoder.rs`. But every stream
//! that honours `setEncoding("utf8")` lives one crate DOWN, in perry-runtime,
//! and perry-stdlib depends on perry-runtime rather than the other way round.
//! So the stream paths could not reach it, and each grew its own one-shot
//! decode instead:
//!
//!   * `process.stdin` passed the raw bytes to `js_string_from_bytes`, which
//!     does no validation at all — high bytes survived into the JS string and
//!     the WTF-8 length walk swallowed continuation bytes, so bytes 0..255
//!     came out as 158 code units with zero U+FFFD (Node: 256 and 128).
//!   * the generic `Readable` decoded each chunk independently, so a
//!     codepoint straddling two chunks became replacement characters.
//!
//! Moving the core down here — rather than copying it — keeps ONE
//! implementation: `perry-stdlib`'s `StringDecoderHandle` now embeds this
//! struct for its utf8 mode, so `node:string_decoder` and the stream decoders
//! cannot drift apart.

use std::borrow::Cow;

/// Incremental UTF-8 decode state: at most one partially-seen code point.
///
/// The fields are public because `node:string_decoder` exposes them verbatim
/// as its `lastNeed` / `lastTotal` / `lastChar` properties.
#[derive(Debug, Clone, Default)]
pub struct Utf8StreamDecoder {
    /// Number of bytes still needed to complete the current code point
    /// (0 when no partial point is buffered).
    pub last_need: u8,
    /// Total byte length of the in-progress code point (2, 3, or 4).
    pub last_total: u8,
    /// Up to 4 bytes of partial code point captured from prior writes.
    pub last_char: [u8; 4],
    /// How many bytes of `last_char` are valid; never larger than 4.
    pub last_char_len: u8,
}

impl Utf8StreamDecoder {
    /// `const` so a decoder can live in a `static Mutex<_>` — `process.stdin`
    /// is a process-global stream and needs exactly one decode state.
    pub const fn new() -> Self {
        Utf8StreamDecoder {
            last_need: 0,
            last_total: 0,
            last_char: [0; 4],
            last_char_len: 0,
        }
    }

    /// The incomplete sequence currently being held, if any. Callers that
    /// cannot keep a decoder alive between chunks (the generic `Readable`
    /// stores its state in a per-stream hidden field) round-trip these bytes
    /// and re-prefix them onto the next chunk, which is equivalent.
    pub fn pending_bytes(&self) -> &[u8] {
        &self.last_char[..self.last_char_len as usize]
    }

    /// True while an incomplete multi-byte sequence is being held.
    pub fn has_pending(&self) -> bool {
        self.last_need > 0
    }

    /// Forget any held partial without emitting a replacement. Used when a
    /// stream is destroyed or re-opened rather than ended.
    pub fn reset(&mut self) {
        self.last_need = 0;
        self.last_total = 0;
        self.last_char_len = 0;
        self.last_char = [0; 4];
    }

    /// Decode `bytes`, holding back any trailing incomplete sequence.
    /// Returns "" when the whole input was consumed into the held partial —
    /// callers must NOT emit a `'data'` event for an empty result, matching
    /// Node.
    pub fn write(&mut self, bytes: &[u8]) -> String {
        String::from_utf8_lossy(&self.take_complete(bytes, Grouping::Utf8)).into_owned()
    }

    /// Flush at end-of-stream: any held partial becomes U+FFFD, exactly as
    /// `StringDecoder.prototype.end` does. Node emits this as its own final
    /// `'data'` event, before `'end'`.
    pub fn end(&mut self, bytes: Option<&[u8]>) -> String {
        let rest = self.take_all(bytes.unwrap_or_default(), Grouping::Utf8);
        String::from_utf8_lossy(&rest).into_owned()
    }
}

/// How an encoding groups bytes, so which trailing ones have to wait.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Grouping {
    Utf8,
    Utf16Le,
    Base64,
}

impl Grouping {
    /// How the encoding with this buffer tag (`js_encoding_tag_from_value`)
    /// groups bytes; `None` when each byte stands alone.
    pub fn of_encoding(tag: i32) -> Option<Self> {
        match tag {
            0 => Some(Grouping::Utf8),
            2 | 3 => Some(Grouping::Base64),
            6 => Some(Grouping::Utf16Le),
            _ => None,
        }
    }

    /// The incomplete group `bytes` ends with: its length here and its total
    /// length, both 0 when there is none.
    fn incomplete_tail(self, bytes: &[u8]) -> (usize, usize) {
        let len = bytes.len();
        match self {
            Grouping::Utf8 => utf8_incomplete_tail(bytes),
            Grouping::Utf16Le if len % 2 == 1 => (1, 2),
            // A high surrogate waits for the unit after it.
            Grouping::Utf16Le if len > 0 && bytes[len - 1] & 0xFC == 0xD8 => (2, 4),
            Grouping::Utf16Le => (0, 0),
            Grouping::Base64 if len % 3 > 0 => (len % 3, 3),
            Grouping::Base64 => (0, 0),
        }
    }
}

impl Utf8StreamDecoder {
    /// A decoder that already holds `held`, the `pending_bytes` of another one.
    /// Bytes that begin no group of this kind are dropped.
    pub fn resume(held: &[u8], grouping: Grouping) -> Self {
        let total = match grouping {
            Grouping::Utf8 => match held.first() {
                Some(0xC0..=0xDF) => 2,
                Some(0xE0..=0xEF) => 3,
                Some(0xF0..=0xF7) => 4,
                _ => 0,
            },
            Grouping::Utf16Le if held.len() == 1 => 2,
            Grouping::Utf16Le => 4,
            Grouping::Base64 => 3,
        };
        let mut decoder = Self::new();
        if !held.is_empty() && held.len() < total {
            decoder.last_char[..held.len()].copy_from_slice(held);
            decoder.last_char_len = held.len() as u8;
            decoder.last_total = total as u8;
            decoder.last_need = (total - held.len()) as u8;
        }
        decoder
    }

    /// The bytes that can be decoded once `bytes` arrives, holding back the
    /// incomplete group at the end. They are `bytes` itself, not a copy, when
    /// nothing was held.
    ///
    /// The held group and the rest are cut apart as Node's `DecodeData` does:
    /// the unit that completes a held UTF-16 byte is decoded even if it is a
    /// high surrogate.
    pub fn take_complete<'a>(&mut self, bytes: &'a [u8], grouping: Grouping) -> Cow<'a, [u8]> {
        if self.last_need == 0 {
            return Cow::Borrowed(self.hold_tail(bytes, grouping));
        }
        let need = self.last_need as usize;
        let taken = match grouping {
            // A byte that is not a continuation ends the held sequence there
            // and starts a character of its own.
            Grouping::Utf8 => bytes
                .iter()
                .take(need)
                .take_while(|&&b| (b & 0xC0) == 0x80)
                .count(),
            Grouping::Utf16Le | Grouping::Base64 => bytes.len().min(need),
        };
        let (more, rest) = bytes.split_at(taken);
        let held = self.last_char_len as usize;
        self.last_char[held..held + taken].copy_from_slice(more);
        self.last_char_len += taken as u8;
        self.last_need -= taken as u8;
        if self.last_need > 0 && rest.is_empty() {
            return Cow::Borrowed(&[]);
        }
        let mut complete = Vec::with_capacity(held + bytes.len());
        self.release_held(&mut complete);
        complete.extend_from_slice(self.hold_tail(rest, grouping));
        Cow::Owned(complete)
    }

    /// Every byte still to decode at the end of the input, `bytes` last;
    /// nothing is held afterwards. An odd UTF-16 byte is dropped.
    pub fn take_all<'a>(&mut self, bytes: &'a [u8], grouping: Grouping) -> Cow<'a, [u8]> {
        let mut all = Cow::Borrowed(bytes);
        if self.last_need > 0 {
            let mut joined = Vec::with_capacity(self.last_char_len as usize + bytes.len());
            self.release_held(&mut joined);
            joined.extend_from_slice(bytes);
            all = Cow::Owned(joined);
        }
        if grouping == Grouping::Utf16Le && all.len() % 2 == 1 {
            match &mut all {
                Cow::Borrowed(all) => *all = &all[..all.len() - 1],
                Cow::Owned(all) => all.truncate(all.len() - 1),
            }
        }
        all
    }

    /// Hold the incomplete group `bytes` ends with; returns what precedes it.
    fn hold_tail<'a>(&mut self, bytes: &'a [u8], grouping: Grouping) -> &'a [u8] {
        let (held, total) = grouping.incomplete_tail(bytes);
        let (complete, tail) = bytes.split_at(bytes.len() - held);
        if held > 0 {
            self.last_char[..held].copy_from_slice(tail);
            self.last_char_len = held as u8;
            self.last_total = total as u8;
            self.last_need = (total - held) as u8;
        }
        complete
    }

    fn release_held(&mut self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.pending_bytes());
        self.last_need = 0;
        self.last_total = 0;
        self.last_char_len = 0;
    }
}

/// [`Grouping::incomplete_tail`] for UTF-8. Mirrors the
/// `utf8CheckIncomplete` function in Node's `lib/string_decoder.js`.
fn utf8_incomplete_tail(bytes: &[u8]) -> (usize, usize) {
    for (i, &b) in bytes.iter().rev().take(3).enumerate() {
        let total = match b {
            0x80..=0xBF => continue,
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF7 => 4,
            _ => return (0, 0),
        };
        let held = i + 1;
        return if held < total { (held, total) } else { (0, 0) };
    }
    (0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_not_copied_when_nothing_is_held() {
        let bytes = [0x41u8; 64];
        for grouping in [Grouping::Utf8, Grouping::Utf16Le, Grouping::Base64] {
            let mut d = Utf8StreamDecoder::new();
            let complete = d.take_complete(&bytes, grouping);
            assert!(matches!(complete, Cow::Borrowed(_)));
            assert_eq!(complete.as_ptr(), bytes.as_ptr());
        }
    }

    #[test]
    fn a_resumed_decoder_goes_on_as_the_one_it_came_from() {
        let utf8 = "a\u{20AC}\u{1F600}b".as_bytes();
        let utf16 = [0x3D, 0xD8, 0x00, 0xDE, 0x3D, 0xD8, 0x41, 0x00, 0x42];
        for (input, grouping) in [
            (utf8, Grouping::Utf8),
            (&[0xE2, 0x82, 0x41, 0xF0, 0x9F], Grouping::Utf8),
            (&utf16, Grouping::Utf16Le),
            (&utf16, Grouping::Base64),
        ] {
            for step in 1..=input.len() {
                let mut one = Utf8StreamDecoder::new();
                let mut held = Vec::new();
                for chunk in input.chunks(step) {
                    let mut next = Utf8StreamDecoder::resume(&held, grouping);
                    assert_eq!(
                        next.take_complete(chunk, grouping),
                        one.take_complete(chunk, grouping),
                        "{input:x?} by {step}"
                    );
                    held = next.pending_bytes().to_vec();
                }
                let mut next = Utf8StreamDecoder::resume(&held, grouping);
                assert_eq!(next.take_all(&[], grouping), one.take_all(&[], grouping));
            }
        }
        assert!(!Utf8StreamDecoder::resume(b"A", Grouping::Utf8).has_pending());
    }

    #[test]
    fn split_euro_sign() {
        // U+20AC EURO SIGN = E2 82 AC in UTF-8.
        let mut d = Utf8StreamDecoder::new();
        assert_eq!(d.write(&[0xE2, 0x82]), "");
        assert_eq!(d.last_need, 1);
        assert_eq!(d.last_total, 3);
        assert!(d.has_pending());
        assert_eq!(d.write(&[0xAC]), "\u{20AC}");
        assert_eq!(d.last_need, 0);
        assert!(!d.has_pending());
    }

    #[test]
    fn emoji_split_at_every_boundary() {
        // U+1F600 = F0 9F 98 80. #9490's fixture splits it 1/3, 2/2 and 3/1;
        // all three must reassemble to the same single code point.
        let emoji = [0xF0u8, 0x9F, 0x98, 0x80];
        for cut in 1..4usize {
            let mut d = Utf8StreamDecoder::new();
            let a = d.write(&emoji[..cut]);
            let b = d.write(&emoji[cut..]);
            assert_eq!(a, "", "cut {cut} must emit nothing yet");
            assert_eq!(b, "\u{1F600}", "cut {cut}");
            assert!(!d.has_pending());
        }
    }

    /// Expected values are Node 26.12.1's.
    #[test]
    fn a_partial_ends_where_its_continuation_bytes_do() {
        let cases: [(&[&[u8]], &str); 6] = [
            (&[&[0xE2], &[0x41, 0x42]], "\u{FFFD}AB"),
            (&[&[0xE2, 0x82], &[0x41]], "\u{FFFD}A"),
            (&[&[0xF0], &[0x41, 0x42, 0x43]], "\u{FFFD}ABC"),
            (&[&[0xF0, 0x9F], &[0xC3], &[0xA9]], "\u{FFFD}\u{E9}"),
            (&[&[0xE0], &[0x80], &[0x80]], "\u{FFFD}\u{FFFD}\u{FFFD}"),
            (&[&[0xE0, 0x80]], "\u{FFFD}\u{FFFD}"),
        ];
        for (chunks, want) in cases {
            let mut d = Utf8StreamDecoder::new();
            let mut out: String = chunks.iter().map(|chunk| d.write(chunk)).collect();
            out.push_str(&d.end(None));
            assert_eq!(out, want, "{chunks:x?}");
        }
    }

    #[test]
    fn end_flushes_partial_as_one_replacement() {
        let mut d = Utf8StreamDecoder::new();
        assert_eq!(d.write(&[0x41, 0xE2, 0x82]), "A");
        assert_eq!(d.end(None), "\u{FFFD}");
        assert!(!d.has_pending());
    }

    #[test]
    fn all_256_bytes_match_node() {
        // Node: 256 code units, 128 of them U+FFFD.
        let bytes: Vec<u8> = (0..=255u8).collect();
        let mut d = Utf8StreamDecoder::new();
        let mut out = d.write(&bytes);
        out.push_str(&d.end(None));
        assert_eq!(out.encode_utf16().count(), 256);
        assert_eq!(out.chars().filter(|c| *c == '\u{FFFD}').count(), 128);
    }

    #[test]
    fn invalid_sequences_replace_per_whatwg() {
        let mut d = Utf8StreamDecoder::new();
        // lone continuation, 2-byte overlong, 3-byte overlong, surrogate.
        assert_eq!(d.write(&[0x80]), "\u{FFFD}");
        assert_eq!(d.write(&[0xC0, 0x80]), "\u{FFFD}\u{FFFD}");
        assert_eq!(d.write(&[0xE0, 0x80, 0xAF]), "\u{FFFD}\u{FFFD}\u{FFFD}");
        assert_eq!(d.write(&[0xED, 0xA0, 0x80]), "\u{FFFD}\u{FFFD}\u{FFFD}");
    }

    #[test]
    fn reset_drops_the_partial_without_emitting() {
        let mut d = Utf8StreamDecoder::new();
        assert_eq!(d.write(&[0xF0, 0x9F]), "");
        d.reset();
        assert!(!d.has_pending());
        assert_eq!(d.end(None), "");
    }

    #[test]
    fn ascii_round_trips() {
        let mut d = Utf8StreamDecoder::new();
        assert_eq!(d.write(b"hello"), "hello");
        assert_eq!(d.last_need, 0);
    }
}
