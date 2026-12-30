//! UTF-16 boundaries over the runtime's UTF-8/WTF-8 payloads.

use super::*;

/// A boundary can lie between the two code units of one four-byte scalar.
/// In that case `byte` still names the scalar's lead byte.
#[derive(Clone, Copy, Default)]
pub(super) struct Boundary {
    pub byte: usize,
    pub low: bool,
}

impl Boundary {
    /// The first whole-scalar byte at or after this boundary: where a byte
    /// search starts, past the pair when the boundary is at its low half.
    pub(super) fn past_split(self, bytes: &[u8]) -> usize {
        if self.low {
            (self.byte + wtf8_step(bytes, self.byte).0).min(bytes.len())
        } else {
            self.byte
        }
    }
}

/// The boundary at UTF-16 index `idx <= utf16_len` of `s`, whose payload is
/// `bytes`. Every position argument resolves here: a walk from byte 0 on each
/// call makes a scan over a non-ASCII string quadratic.
pub(super) fn boundary_at(s: *const StringHeader, bytes: &[u8], idx: usize) -> Boundary {
    if idx == unsafe { (*s).utf16_len } as usize {
        return Boundary {
            byte: bytes.len(),
            low: false,
        };
    }
    match char_ops::utf16_boundary_at(s, idx) {
        Some((byte, low)) => Boundary { byte, low },
        None => advance(bytes, Boundary::default(), idx),
    }
}

pub(super) fn advance(bytes: &[u8], mut at: Boundary, mut units: usize) -> Boundary {
    while units > 0 && at.byte < bytes.len() {
        count_work(1);
        let (width, count, _) = wtf8_step(bytes, at.byte);
        let count = count.saturating_sub(usize::from(at.low));
        if units < count {
            at.low = true;
            break;
        }
        units -= count;
        at.byte = (at.byte + width).min(bytes.len());
        at.low = false;
    }
    at
}

/// UTF-16 length of a part of a string, for turning a byte match into a position.
pub(super) fn units_in(part: &str) -> usize {
    count_work(part.len());
    utf16_count::count(part)
}

#[cfg(test)]
thread_local! {
    /// Code points walked plus bytes counted to resolve positions.
    static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[inline]
pub(super) fn count_work(_n: usize) {
    #[cfg(test)]
    WORK.with(|work| work.set(work.get() + _n));
}

/// `copy_utf16_range` as a boxed JS value. A result of at most
/// `SHORT_STRING_MAX_LEN` units of an ASCII receiver is the inline short-string
/// value (what `charAt` returns), with no allocation; every other result is the
/// heap string `copy_utf16_range` builds. Only the boxed (`f64`) builtin entries
/// use this: the `*mut StringHeader` entries always hand back a heap string.
pub(super) fn copy_utf16_range_value(s: *const StringHeader, start: u32, end: u32) -> f64 {
    range_value(s, start, end, None)
}

/// Units `start..end` of a growing string, a nonempty range within its length.
pub(super) fn growing_range_value(value: f64, start: u32, end: u32) -> f64 {
    let bits = value.to_bits();
    if start == 0 && end == super::growing::utf16_len(bits) {
        return value;
    }
    let read_by_units = super::growing::read::mostly_by_units(bits);
    let (s, skip) = super::growing::lend_from(bits);
    if read_by_units && end - start > crate::value::SHORT_STRING_MAX_LEN as u32 {
        return crate::value::js_nanbox_string(copy_utf16_range(s, skip + start, skip + end) as i64);
    }
    range_value(s, skip + start, skip + end, Some(skip))
}

#[inline(always)]
fn range_value(s: *const StringHeader, start: u32, end: u32, cell_skip: Option<u32>) -> f64 {
    let len = (end - start) as usize;
    if len <= crate::value::SHORT_STRING_MAX_LEN && is_ascii_string(s) {
        let bytes = unsafe { slice::from_raw_parts(string_data(s).add(start as usize), len) };
        return f64::from_bits(crate::value::JSValue::short_string_unchecked(bytes).bits());
    }
    if end == unsafe { (*s).utf16_len }
        && let Some(rest) = super::growing::rest(s, start, cell_skip)
    {
        return rest;
    }
    super::growing::switched(crate::value::js_nanbox_string(
        copy_utf16_range(s, start, end) as i64,
    ))
}

/// Copy a normalized nonempty UTF-16 range, preserving split surrogate halves.
/// Complete scalar ranges use the rooted copy helper. Split boundaries are
/// staged in Rust-owned bytes before the destination allocation can collect.
pub(super) fn copy_utf16_range(s: *const StringHeader, start: u32, end: u32) -> *mut StringHeader {
    if is_ascii_string(s) {
        return string_copy_range(
            s,
            start as usize,
            end - start,
            end - start,
            STRING_FLAG_WTF8_VALIDATED,
        );
    }
    let bytes = unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) };
    let first = boundary_at(s, bytes, start as usize);
    // A suffix's end is already known: do not scan the entire remaining string.
    let last = if end == unsafe { (*s).utf16_len } {
        Boundary {
            byte: bytes.len(),
            low: false,
        }
    } else {
        advance(bytes, first, (end - start) as usize)
    };
    if !first.low && !last.low {
        let part = &bytes[first.byte..last.byte];
        let flags = (unsafe { (*s).flags } & STRING_FLAG_WTF8_VALIDATED)
            | if unsafe { (*s).flags } & STRING_FLAG_HAS_LONE_SURROGATES != 0
                && bytes_have_lone_surrogate(part)
            {
                STRING_FLAG_HAS_LONE_SURROGATES
            } else {
                0
            };
        return string_copy_range(s, first.byte, part.len() as u32, end - start, flags);
    }

    let mut out = Vec::with_capacity(last.byte - first.byte + 6);
    let mut byte_start = first.byte;
    if first.low {
        let (width, _, cp) = wtf8_step(bytes, first.byte);
        let low = 0xDC00 + (cp.wrapping_sub(0x10000) & 0x3FF) as u16;
        char_ops::push_code_unit_wtf8(&mut out, low);
        byte_start = (byte_start + width).min(bytes.len());
    }
    out.extend_from_slice(&bytes[byte_start..last.byte]);
    if last.low {
        let (_, _, cp) = wtf8_step(bytes, last.byte);
        let high = 0xD800 + ((cp.wrapping_sub(0x10000) >> 10) & 0x3FF) as u16;
        char_ops::push_code_unit_wtf8(&mut out, high);
    }
    js_string_from_bytes_known_utf16(
        out.as_ptr(),
        out.len() as u32,
        end - start,
        STRING_FLAG_HAS_LONE_SURROGATES | (unsafe { (*s).flags } & STRING_FLAG_WTF8_VALIDATED),
    )
}

#[cfg(test)]
#[path = "slice_value_tests.rs"]
mod value_tests;

#[cfg(test)]
#[path = "slice_position_tests.rs"]
mod position_tests;
