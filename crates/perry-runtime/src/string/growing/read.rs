//! The methods that read a growing string where it is, in its buffer: a
//! position in the string is a position in the buffer ([`lend_from`]). The
//! ordinary entries repeat themselves here, so theirs hold no test for it.
//! None of these runs user code.

use super::*;

/// The unit at `index` of an ASCII string, read without a call for the header.
/// `None`: another text, or no such unit.
#[inline(always)]
pub(crate) fn ascii_unit(value: f64, index: u32) -> Option<u8> {
    unsafe {
        let c = cell_of(value.to_bits());
        note_unit_read(c);
        if index >= (*c).utf16_len
            || (*c).utf16_len != (*c).byte_len
            || (*c).flags & STRING_FLAG_WTF8_VALIDATED == 0
        {
            return None;
        }
        Some(*string_data((*c).buffer).add(((*c).start + index) as usize))
    }
}

#[inline(always)]
unsafe fn note_unit_read(c: *mut GrowingString) {
    (*c).flags = (*c).flags.checked_add(UNIT_READ).unwrap_or((*c).flags);
}

/// Whether the reads of single units of this string took longer than a copy.
#[inline(always)]
pub(crate) fn mostly_by_units(bits: u64) -> bool {
    unsafe {
        let c = cell_of(bits);
        (*c).flags / UNIT_READ > (*c).byte_len / BYTES_PER_UNIT_READ
    }
}

/// The code unit at `index` of the string, as a position in the header.
/// `None` when the string has no such unit.
#[inline(always)]
fn unit_at(value: f64, index: i32) -> Option<(*const StringHeader, i32)> {
    let bits = value.to_bits();
    if index < 0 || index as u32 >= utf16_len(bits) {
        return None;
    }
    let (s, skip) = lend_from(bits);
    Some((s, skip as i32 + index))
}

/// Applies `read` to the unit at `index`. Out of range, `read` sees -1, which
/// every reader of one unit answers as it answers any index out of range.
#[cold]
#[inline(never)]
pub(crate) fn read_unit<R>(
    value: f64,
    index: i32,
    read: impl FnOnce(*const StringHeader, i32) -> R,
) -> R {
    match unit_at(value, index) {
        Some((s, at)) => read(s, at),
        None => read(unsafe { (*cell_of(value.to_bits())).buffer }, -1),
    }
}

/// The one-character string of an ASCII byte.
#[inline(always)]
pub(crate) fn ascii_char(byte: u8) -> f64 {
    f64::from_bits(crate::value::JSValue::short_string_unchecked(&[byte]).bits())
}

/// `value.at(index)`, where a negative index counts from the end.
#[cold]
#[inline(never)]
pub(crate) fn at(value: f64, index: i32) -> f64 {
    let index = if index < 0 {
        index + utf16_len(value.to_bits()) as i32
    } else {
        index
    };
    match unit_at(value, index) {
        Some((s, at)) => js_string_at(s, at),
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// `value[key]` where `value` is an ASCII growing string that has the unit;
/// `None` for anything else.
#[inline(always)]
pub(crate) fn ascii_index(value: f64, key: f64) -> Option<f64> {
    let index = key as u32;
    if !is_growing_string_bits(value.to_bits()) || f64::from(index) != key {
        return None;
    }
    ascii_unit(value, index).map(ascii_char)
}

/// `value[key]` for a Number `key`: a character, or `undefined`.
#[cold]
#[inline(never)]
pub(crate) fn index_get(value: f64, key: f64) -> f64 {
    let len = utf16_len(value.to_bits());
    if !(key >= 0.0 && key < f64::from(len) && key.fract() == 0.0) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let (s, skip) = lend_from(value.to_bits());
    char_ops::heap_string_index_get(s, f64::from(skip) + key)
}

#[cold]
#[inline(never)]
pub(crate) fn slice(value: f64, start: i32, end: i32, substring: bool) -> f64 {
    let len = utf16_len(value.to_bits()) as i32;
    range(
        value,
        if substring {
            slice_ops::substring_bounds(len, start, end)
        } else {
            slice_ops::slice_bounds(len, start, end)
        },
    )
}

/// `substr` with operands that are numbers or `undefined`.
#[cold]
#[inline(never)]
pub(crate) fn substr(value: f64, start: f64, length: f64) -> f64 {
    let len = utf16_len(value.to_bits());
    let start = char_ops::js_string_number_end_index_to_i32(start, 0);
    let length = char_ops::js_string_number_end_index_to_i32(length, i32::MAX);
    range(value, slice_ops::substr_bounds(len, start, length))
}

fn range(value: f64, bounds: Option<(u32, u32)>) -> f64 {
    match bounds {
        Some((start, end)) => slice_range::growing_range_value(value, start, end),
        None => crate::value::js_nanbox_string(js_string_from_bytes(ptr::null(), 0) as i64),
    }
}

#[cold]
#[inline(never)]
pub(crate) fn trim(value: f64, start: bool, end: bool) -> f64 {
    let bits = value.to_bits();
    let (data, len) = view_words(bits);
    let bytes = unsafe { std::slice::from_raw_parts(data, len as u32 as usize) };
    let (from, to) = slice_ops::js_whitespace_trim_range(bytes, start, end);
    let bounds = (from < to).then(|| {
        (
            compute_utf16_len_wtf8(&bytes[..from]),
            utf16_len(bits) - compute_utf16_len_wtf8(&bytes[to..]),
        )
    });
    range(value, bounds)
}

/// `index` within the string, as a position in its header.
fn clamped(value: f64, index: i32) -> (*const StringHeader, i32, i32) {
    let len = utf16_len(value.to_bits()) as i32;
    let (s, skip) = lend_from(value.to_bits());
    (s, skip as i32, index.clamp(0, len))
}

#[cold]
#[inline(never)]
pub(crate) fn index_of(value: f64, needle: *const StringHeader, from: i32) -> i32 {
    let (s, skip, from) = clamped(value, from);
    match js_string_index_of_from(s, needle, skip + from) {
        -1 => -1,
        at => at - skip,
    }
}

#[cold]
#[inline(never)]
pub(crate) fn last_index_of(value: f64, needle: *const StringHeader, from: f64) -> i32 {
    // `NaN` is the end, as in `js_string_last_index_of_from`.
    let from = if from.is_nan() { i32::MAX } else { from as i32 };
    let (s, skip, from) = clamped(value, from);
    let at = js_string_last_index_of_from(s, needle, f64::from(skip + from), 1);
    if at < skip { -1 } else { at - skip }
}

#[cold]
#[inline(never)]
pub(crate) fn starts_with(value: f64, prefix: *const StringHeader, from: i32) -> i32 {
    let (s, skip, from) = clamped(value, from);
    js_string_starts_with_at(s, prefix, skip + from)
}

#[cold]
#[inline(never)]
pub(crate) fn ends_with(value: f64, suffix: *const StringHeader, end: i32) -> i32 {
    let (s, skip, end) = clamped(value, end);
    if unsafe { (*suffix).utf16_len } > end as u32 {
        return 0;
    }
    js_string_ends_with_at(s, suffix, skip + end)
}
