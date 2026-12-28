//! The one reader of string values: is this word a string, which form does it
//! have, where are its bytes, how long is it. Code elsewhere asks here instead
//! of testing `STRING_TAG` or `SHORT_STRING_TAG`
//! (`scripts/check/check_string_tag_tests.py`), so a new form has one place to be
//! taught. `JSValue::is_string` and its siblings are these functions.
//!
//! Every test is on the top 16 bits, so tests in a row share one shift and
//! compare with 16-bit immediates.

use super::*;
use crate::string::{StringHeader, string_data};

/// A string in any form.
#[inline(always)]
pub const fn is_string_bits(bits: u64) -> bool {
    is_heap_string_bits(bits) || is_short_tag_bits(bits)
}

/// A string whose payload is the address of a flat `StringHeader`. `false`
/// says nothing about the other forms: a caller that then assumes "not a
/// string" wants [`is_string_bits`].
#[inline(always)]
pub const fn is_heap_string_bits(bits: u64) -> bool {
    bits >> 48 == STRING_TAG >> 48
}

/// An inline or a growing string: the two forms share their top 16 bits.
///
/// The two questions below are this one and then bit 47, never one test of 17
/// bits: the compiler then drops them where a test of the top 16 bits has
/// already found a heap string, which is the path that has to be short.
#[inline(always)]
pub(crate) const fn is_short_tag_bits(bits: u64) -> bool {
    bits >> 48 == SHORT_STRING_TAG >> 48
}

/// Whether a word [`is_short_tag_bits`] accepts is not `""`. One test for both
/// forms: bit 47 is the top length bit, and a growing string is never empty.
#[inline(always)]
pub(crate) const fn short_tag_has_text(bits: u64) -> bool {
    bits & SHORT_STRING_LEN_MASK != 0
}

/// Payload bit 47, which tells the two forms apart.
const GROWING_BIT: u64 = GROWING_STRING_TAG ^ SHORT_STRING_TAG;

/// A string whose bytes are in the word itself.
#[inline(always)]
pub const fn is_short_string_bits(bits: u64) -> bool {
    is_short_tag_bits(bits) && bits & GROWING_BIT == 0
}

/// A string whose payload names a cell of a buffer that may still grow
/// (`string::growing`). A caller that needs a header asks
/// [`flat_string_bits`] or [`JSValue::as_string_ptr`].
#[inline(always)]
pub const fn is_growing_string_bits(bits: u64) -> bool {
    is_short_tag_bits(bits) && bits & GROWING_BIT != 0
}

/// `bits` with a growing string replaced by its flat one, for code that then
/// tests the tag by hand. Never collects.
#[inline(always)]
pub fn flat_string_bits(bits: u64) -> u64 {
    if is_growing_string_bits(bits) {
        return STRING_TAG | crate::string::growing::flatten(bits) as u64;
    }
    bits
}

/// Only a growing string can supply a header outside the flat heap form.
#[cold]
#[inline(never)]
pub(super) fn header_of_other(bits: u64) -> *const StringHeader {
    if is_growing_string_bits(bits) {
        crate::string::growing::flatten(bits)
    } else {
        std::ptr::null()
    }
}

/// [`flat_string_bits`] of a value.
#[inline(always)]
pub fn flat_string_value(value: f64) -> f64 {
    f64::from_bits(flat_string_bits(value.to_bits()))
}

/// A word whose payload is the address of a collected cell: object, string or
/// BigInt. The collector and the write barriers ask this, and read the address
/// with [`heap_ref_addr`]: a growing string does not store it as it is.
#[inline(always)]
pub const fn is_heap_ref_bits(bits: u64) -> bool {
    let top16 = bits >> 48;
    // The growing strings and the BigInts are neighbours: one range test.
    const _: () = assert!((GROWING_STRING_TAG >> 47) + 1 == BIGINT_TAG >> 47);
    top16 == POINTER_TAG >> 48
        || top16 == STRING_TAG >> 48
        || (bits >> 47).wrapping_sub(GROWING_STRING_TAG >> 47) < 3
}

/// The address in a word [`is_heap_ref_bits`] accepts.
#[inline(always)]
pub const fn heap_ref_addr(bits: u64) -> usize {
    if is_growing_string_bits(bits) {
        return ((bits & (POINTER_MASK >> 1)) << GROWING_STRING_ADDR_SHIFT) as usize;
    }
    (bits & POINTER_MASK) as usize
}

/// `bits`, a word [`is_heap_ref_bits`] accepts, with another address: how the
/// collector writes a moved cell back.
#[inline(always)]
pub const fn with_heap_ref_addr(bits: u64, addr: usize) -> u64 {
    if is_growing_string_bits(bits) {
        return GROWING_STRING_TAG | (addr as u64 >> GROWING_STRING_ADDR_SHIFT);
    }
    (bits & TAG_MASK) | (addr as u64 & POINTER_MASK)
}

/// `(byte_len, data)` of an inline string, with every byte at or past `len`
/// cleared, so two encodings of the same content compare equal as words even
/// if a producer left stale bytes in the unused tail.
#[inline(always)]
pub(crate) const fn short_string_parts(bits: u64) -> (u32, u64) {
    const MAX: u32 = SHORT_STRING_MAX_LEN as u32;
    let claimed = ((bits & SHORT_STRING_LEN_MASK) >> SHORT_STRING_LEN_SHIFT) as u32;
    // A length past the word would send a reader past its buffer.
    let len = if claimed > MAX { MAX } else { claimed };
    (len, bits & ((1u64 << (len * 8)) - 1))
}

/// SSO-aware decoder. Returns `Some((ptr, len))` view over the
/// bytes of a string JSValue, regardless of representation:
/// - Heap `STRING_TAG` → returns the `StringHeader`'s data pointer
///   + `byte_len`.
/// - Inline `SHORT_STRING_TAG` → copies into the caller's scratch
///   buffer (which must live at least `SHORT_STRING_MAX_LEN` bytes)
///   and returns a pointer into it.
/// - A growing string → its range of the buffer, which stays open.
/// - Anything else → `None`.
///
/// Safety: the returned pointer is valid for the lifetime of either
/// (a) the underlying `StringHeader`, OR (b) the caller-owned
/// `scratch` buffer. Callers must not hold this pointer past a
/// subsequent `scratch` modification or a GC cycle that could sweep
/// the heap-backed `StringHeader`.
#[inline]
pub fn str_bytes_from_jsvalue(
    value: f64,
    scratch: &mut [u8; SHORT_STRING_MAX_LEN],
) -> Option<(*const u8, u32)> {
    if let Some(flat) = flat_str_bytes(value, scratch) {
        return Some(flat);
    }
    crate::string::growing::view(value.to_bits()).map(|(data, len, _)| (data, len))
}

/// [`str_bytes_from_jsvalue`] without the growing form, which gets `None`. An
/// operation that is short for ordinary strings uses this one and repeats
/// itself for a growing string where it handles `None`, in a function of its
/// own: its ordinary path then holds neither the test nor the call.
#[inline]
pub(crate) fn flat_str_bytes(
    value: f64,
    scratch: &mut [u8; SHORT_STRING_MAX_LEN],
) -> Option<(*const u8, u32)> {
    let bits = value.to_bits();
    let jsval = JSValue::from_bits(bits);
    unsafe {
        if jsval.is_short_string() {
            let n = jsval.short_string_to_buf(scratch);
            return Some((scratch.as_ptr(), n as u32));
        }
        if is_heap_string_bits(bits) {
            let hdr = (bits & POINTER_MASK) as *const StringHeader;
            if hdr.is_null() {
                return Some((std::ptr::null(), 0));
            }
            let data = (hdr as *const u8).add(std::mem::size_of::<StringHeader>());
            return Some((data, (*hdr).byte_len));
        }
    }
    None
}

/// Run `f` over the bytes of a string value in either representation — heap
/// `STRING_TAG` or inline SSO `SHORT_STRING_TAG` — and return its result, or
/// `None` when `value` is not a string (#11519).
///
/// This is the closure form of [`str_bytes_from_jsvalue`]: the SSO bytes live
/// in a stack scratch buffer owned by this frame, so no allocation happens on
/// either path. `f` must not allocate on the GC heap while it holds the slice
/// (a heap string's payload could move); copy the bytes out first if it needs
/// to.
#[inline]
pub fn with_string_value_bytes<R>(value: f64, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    let mut scratch = [0u8; SHORT_STRING_MAX_LEN];
    let (ptr, len) = str_bytes_from_jsvalue(value, &mut scratch)?;
    if ptr.is_null() || len == 0 {
        return Some(f(&[]));
    }
    // SAFETY: `str_bytes_from_jsvalue` returned a live heap payload or a view
    // of `scratch`, both valid for the duration of this call.
    Some(f(unsafe { std::slice::from_raw_parts(ptr, len as usize) }))
}

/// Sibling of [`str_bytes_from_jsvalue`] that additionally reports whether the
/// operand is pure ASCII.
///
/// - Heap `STRING_TAG`: Perry heap-string payloads are **not guaranteed valid
///   UTF-8** (WTF-8 lone surrogates, `Buffer.toString` of arbitrary bytes, FFI
///   blobs — #6085), so the header's `utf16_len == byte_len` can only be used
///   as a one-directional filter, never as the answer:
///   - `utf16_len != byte_len` ⟹ **definitely not ASCII**, no scan needed.
///     This direction is unconditional, not a well-formedness assumption:
///     [`compute_utf16_len_wtf8`] advances exactly one byte and adds exactly
///     one unit per iteration whenever it sees a byte `< 0x80`, so a payload
///     of nothing but such bytes always produces `utf16_len == byte_len`
///     exactly — the contrapositive holds for *any* byte content, valid or
///     not.
///   - `utf16_len == byte_len` does **not** imply ASCII: a truncated
///     multi-byte lead byte is charged its full nominal unit count by
///     [`compute_utf16_len_wtf8`] while the payload holds fewer bytes than
///     that sequence would need, so a short malformed payload can coincide —
///     `[0xC3]` (a lone 2-byte lead) records `utf16_len == 1 == byte_len`,
///     and `[0xF0, 0x41]` (a truncated 4-byte lead followed by an unrelated
///     byte) records `utf16_len == 2 == byte_len` — both non-ASCII. See
///     `string/compare.rs`'s `utf16_cmp_bytes` doc, which documents the same
///     hazard for the same reason. When the header is this ambiguous, fall
///     back to an actual byte scan (`<[u8]>::is_ascii`, word-at-a-time, total
///     over arbitrary bytes — no validity precondition at all).
/// - Inline `SHORT_STRING_TAG`: [`JSValue::try_short_string`] stores whatever
///   bytes it's given verbatim, with no ASCII requirement, and there is no
///   header standing in for the scan — always run `is_ascii()` on the
///   already-materialised ≤5-byte scratch, which is trivial at that size.
///
/// Left as a separate function (not a shared implementation with
/// `str_bytes_from_jsvalue`) so the latter's ~50 other call sites pay no new
/// cost for a bit they don't use.
#[inline]
pub fn str_bytes_ascii_from_jsvalue(
    value: f64,
    scratch: &mut [u8; SHORT_STRING_MAX_LEN],
) -> Option<(*const u8, u32, bool)> {
    if let Some(flat) = flat_str_bytes_ascii(value, scratch) {
        return Some(flat);
    }
    crate::string::growing::view(value.to_bits())
}

/// [`flat_str_bytes`] with the ASCII answer.
#[inline]
pub(crate) fn flat_str_bytes_ascii(
    value: f64,
    scratch: &mut [u8; SHORT_STRING_MAX_LEN],
) -> Option<(*const u8, u32, bool)> {
    let bits = value.to_bits();
    let jsval = JSValue::from_bits(bits);
    unsafe {
        if jsval.is_short_string() {
            let n = jsval.short_string_to_buf(scratch);
            let ascii = scratch[..n].is_ascii();
            return Some((scratch.as_ptr(), n as u32, ascii));
        }
        if is_heap_string_bits(bits) {
            let hdr = (bits & POINTER_MASK) as *const StringHeader;
            if hdr.is_null() {
                return Some((std::ptr::null(), 0, true));
            }
            let data = string_data(hdr);
            let byte_len = (*hdr).byte_len;
            // `!=` proves non-ASCII outright (see doc above); `==` is
            // ambiguous — a truncated/malformed lead byte can coincidentally
            // match — so only THAT arm pays for the real scan.
            let ascii = (*hdr).utf16_len == byte_len
                && ((*hdr).flags & crate::string::STRING_FLAG_WTF8_VALIDATED != 0
                    || std::slice::from_raw_parts(data, byte_len as usize).is_ascii());
            return Some((data, byte_len, ascii));
        }
    }
    None
}

pub(crate) unsafe fn string_value_utf16_len(str_value: f64) -> Option<u32> {
    let mut scratch = [0u8; SHORT_STRING_MAX_LEN];
    let (ptr, blen) = str_bytes_from_jsvalue(str_value, &mut scratch)?;
    if ptr.is_null() {
        return Some(0);
    }
    Some(crate::string::compute_utf16_len(ptr, blen))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_word_has_one_answer() {
        let heap = STRING_TAG | 0x1000;
        let short = JSValue::try_short_string(b"ab").unwrap().bits();
        let others = [
            0.5f64.to_bits(),
            f64::NAN.to_bits(),
            f64::NEG_INFINITY.to_bits(),
            TAG_UNDEFINED,
            HANDLE_TAG | 1,
            INTERNAL_WORD_TAG | 1,
            JS_HANDLE_TAG | 1,
        ];
        assert!(is_string_bits(heap) && is_heap_string_bits(heap) && is_heap_ref_bits(heap));
        assert!(!is_short_string_bits(heap));
        assert!(is_string_bits(short) && is_short_string_bits(short));
        assert!(!is_heap_string_bits(short) && !is_heap_ref_bits(short));
        for bits in [POINTER_TAG | 0x1000, BIGINT_TAG | 0x1000] {
            assert!(is_heap_ref_bits(bits) && !is_string_bits(bits));
        }
        for bits in others {
            assert!(
                !is_heap_ref_bits(bits) && !is_string_bits(bits),
                "{bits:#x}"
            );
        }
    }

    #[test]
    fn short_parts_drop_stale_tail_bytes() {
        let clean = JSValue::try_short_string(b"ab").unwrap().bits();
        assert_eq!(short_string_parts(clean | 0xFF_0000), (2, 0x6261));
        let full = JSValue::try_short_string(b"abcde").unwrap().bits();
        assert_eq!(short_string_parts(full), (5, 0x65_6463_6261));
    }

    #[test]
    fn a_claimed_length_stays_inside_the_word() {
        let full = JSValue::try_short_string(b"abcde").unwrap().bits();
        for claimed in [6u64, 8, 127] {
            let bits = (full & !SHORT_STRING_LEN_MASK) | (claimed << SHORT_STRING_LEN_SHIFT);
            let mut scratch = [0; SHORT_STRING_MAX_LEN];
            let (ptr, len) = str_bytes_from_jsvalue(f64::from_bits(bits), &mut scratch).unwrap();
            assert_eq!(
                (ptr, len as usize),
                (scratch.as_ptr(), SHORT_STRING_MAX_LEN)
            );
            assert_eq!(short_string_parts(bits), (5, 0x65_6463_6261));
        }
    }
}
