//! `s.slice(a, b) === t`, `s.substring(a, b) === t` and `s.substr(a, n) === t`
//! decided on the bytes of `s`, without building the substring.
//!
//! The caller has proven `Pristine(String)`. Each entry answers 1 or 0, or
//! [`UNDECIDED`] for operands whose evaluation belongs to the builtin: a
//! receiver that is no string, an index that is no Number (its coercion may
//! run user code), and a receiver whose byte offsets are not its UTF-16
//! indices. None of them allocates, throws or runs user code.

use super::{byte_eq, js_string_key_bytes};
use crate::string::{STRING_FLAG_WTF8_VALIDATED, StringHeader, is_valid_string_ptr, string_data};
use crate::value::{JSValue, SHORT_STRING_MAX_LEN};

const UNDECIDED: i32 = -1;

/// The bytes of an ASCII string value: byte `i` is UTF-16 unit `i`.
#[inline(always)]
unsafe fn ascii_bytes(value: JSValue, scratch: &mut [u8; SHORT_STRING_MAX_LEN]) -> Option<&[u8]> {
    if crate::value::is_growing_string_bits(value.bits()) {
        let (data, len, ascii) = crate::string::growing::view(value.bits())?;
        return ascii.then(|| std::slice::from_raw_parts(data, len as usize));
    }
    if value.is_string() {
        let s: *const StringHeader = value.as_string_ptr();
        if !is_valid_string_ptr(s)
            || (*s).utf16_len != (*s).byte_len
            || (*s).flags & STRING_FLAG_WTF8_VALIDATED == 0
        {
            return None;
        }
        return Some(std::slice::from_raw_parts(
            string_data(s),
            (*s).byte_len as usize,
        ));
    }
    if value.is_short_string() {
        let n = value.short_string_to_buf(scratch);
        return scratch[..n].is_ascii().then_some(&scratch[..n]);
    }
    None
}

/// `ToIntegerOrInfinity`, saturated to `i32`, of a Number or an absent
/// argument (`absent`); `None` for a value whose coercion is the builtin's.
#[inline(always)]
fn index(v: f64, absent: i32) -> Option<i32> {
    let value = JSValue::from_bits(v.to_bits());
    if value.is_number() {
        Some(v as i32)
    } else {
        value.is_undefined().then_some(absent)
    }
}

/// `range(len, a, b)` is the half-open unit range the method copies, within
/// `0..=len` at both ends.
#[inline(always)]
fn range_eq(
    recv: f64,
    a: f64,
    b: f64,
    other: f64,
    range: impl FnOnce(i32, i32, i32) -> (i32, i32),
) -> i32 {
    let mut recv_scratch = [0; SHORT_STRING_MAX_LEN];
    let mut other_scratch = [0; SHORT_STRING_MAX_LEN];
    unsafe {
        let Some(bytes) = ascii_bytes(JSValue::from_bits(recv.to_bits()), &mut recv_scratch) else {
            return UNDECIDED;
        };
        let len = bytes.len() as i32;
        let (Some(a), Some(b)) = (index(a, 0), index(b, i32::MAX)) else {
            return UNDECIDED;
        };
        // A substring is a primitive string: no other value equals it.
        let Some(other) =
            js_string_key_bytes(JSValue::from_bits(other.to_bits()), &mut other_scratch)
        else {
            return 0;
        };
        let (start, end) = range(len, a, b);
        debug_assert!(0 <= start && start <= len && 0 <= end && end <= len);
        let count = (end - start).max(0) as usize;
        if count != other.len() {
            return 0;
        }
        let part = std::slice::from_raw_parts(bytes.as_ptr().add(start as usize), count);
        i32::from(byte_eq::equal(part, other))
    }
}

/// An index counted from the end when negative, within `0..=len`.
#[inline(always)]
fn relative(len: i32, i: i32) -> i32 {
    if i < 0 { (len + i).max(0) } else { i.min(len) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_string_slice_eq(recv: f64, start: f64, end: f64, other: f64) -> i32 {
    range_eq(recv, start, end, other, |len, start, end| {
        (relative(len, start), relative(len, end))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_string_substring_eq(recv: f64, start: f64, end: f64, other: f64) -> i32 {
    range_eq(recv, start, end, other, |len, start, end| {
        let (start, end) = (start.clamp(0, len), end.clamp(0, len));
        (start.min(end), start.max(end))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_string_substr_eq(recv: f64, start: f64, length: f64, other: f64) -> i32 {
    range_eq(recv, start, length, other, |len, start, length| {
        let start = relative(len, start);
        (start, start + length.clamp(0, len - start))
    })
}

#[cfg(test)]
#[path = "range_eq_tests.rs"]
mod tests;
