//! `String.prototype.split` — by-string and by-empty-delimiter, with limit.

use super::*;
use crate::array::ArrayHeader;

/// Store one freshly-created heap string into a `String.prototype.split`
/// result. The result array starts with an all-pointer layout, so advancing
/// `length` after the write makes its initialized prefix visible to GC without
/// a per-element layout-map update. The write barrier remains necessary if a
/// collection has promoted the rooted result array while it is being built.
/// A result is born young at any size (a large one in young large storage),
/// so its parts are born young too, and while it stays young with marking
/// idle a store owes nothing: the runtime twin of the generated parent gate
/// decides, from the header the store is about to touch anyway. A
/// collection during the split that promotes the result, or starts marking,
/// flips that answer for every later store.
#[inline]
unsafe fn store_split_string(arr: *mut ArrayHeader, index: usize, string: *mut StringHeader) {
    const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

    let elements_ptr = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
    let value_bits = STRING_TAG | (string as u64 & POINTER_MASK);
    // GC_STORE_AUDIT(BARRIERED): split result string slot is followed by a runtime write barrier.
    std::ptr::write(elements_ptr.add(index), f64::from_bits(value_bits));
    if crate::gc::newborn_parent_needs_barrier(arr as usize) {
        crate::gc::runtime_write_barrier_slot(
            arr as usize,
            elements_ptr.add(index) as usize,
            value_bits,
        );
    }
    // The all-pointer layout only covers the initialized prefix. Publish this
    // element after the write and barrier, before the next allocation can run
    // a collection.
    (*arr).length = (index + 1) as u32;
}

/// Split a string by a delimiter
/// Returns an array of string pointers (stored as f64 bit patterns)
#[unsafe(no_mangle)]
pub extern "C" fn js_string_split(
    s: *const StringHeader,
    delimiter: *const StringHeader,
) -> *mut ArrayHeader {
    js_string_split_n(s, delimiter, -1)
}

/// The encoding proof every part of a non-empty-delimiter split of `s`
/// carries: a well-formed UTF-8 delimiter begins with a lead or ASCII byte
/// and ends a whole code point, and it cannot match inside a canonical WTF-8
/// surrogate sequence, so in a proven source every cut is on a code point
/// boundary and each part is a proven run. O(delimiter), once per split.
///
/// # Safety
/// `s` must point at a live `StringHeader`.
unsafe fn split_part_proof(s: *const StringHeader, delimiter: &[u8]) -> u32 {
    if (*s).flags & STRING_FLAG_WTF8_VALIDATED != 0 && super::provenance::is_utf8(delimiter) {
        STRING_FLAG_WTF8_VALIDATED
    } else {
        0
    }
}

/// Locate one part of a non-empty byte-delimiter split without constructing
/// `&str` slices. Perry payloads may contain malformed WTF-8, so the scan must
/// not rely on Rust's UTF-8 validity invariant.
fn split_part_byte_range(source: &[u8], delimiter: &[u8], target: usize) -> Option<(usize, usize)> {
    debug_assert!(!delimiter.is_empty());
    let mut part_start = 0usize;
    let mut part_index = 0usize;
    let mut scan = 0usize;
    while scan + delimiter.len() <= source.len() {
        if source[scan..].starts_with(delimiter) {
            if part_index == target {
                return Some((part_start, scan));
            }
            part_index += 1;
            scan += delimiter.len();
            part_start = scan;
        } else {
            scan += 1;
        }
    }
    (part_index == target).then_some((part_start, source.len()))
}

/// One element of an EMPTY-delimiter split, located by UTF-16 code-unit index
/// (#9409). `split("")` cuts at code-unit boundaries, so an astral character
/// covers two indices and neither of them is a byte range in the source.
enum EmptyDelimiterPart {
    /// A byte range to copy verbatim: a BMP character, a WTF-8 lone surrogate
    /// already in the payload, or a malformed sequence.
    Bytes { start: usize, end: usize },
    /// One synthesized half of an astral character.
    Surrogate(u16),
}

/// The `index`-th part of `source.split("")`, plus the part's own UTF-16
/// length. `None` once `index` is past the end.
///
/// Shared by the two scalar-replacement fast paths so `split("")[k]` and
/// `split("")[k].length` cannot disagree with the array `js_string_split_n`
/// builds. A malformed lead byte reports zero units and still occupies one
/// index, exactly as the array walk treats it.
fn empty_delimiter_part(source: &[u8], index: usize) -> Option<(EmptyDelimiterPart, usize)> {
    let mut byte_offset = 0usize;
    let mut remaining = index;
    while byte_offset < source.len() {
        let (advance, units, code_point) = crate::string::wtf8_step(source, byte_offset);
        let end = (byte_offset + advance).min(source.len());
        let parts = units.max(1);
        if remaining < parts {
            if units == 2 && code_point >= 0x10000 {
                let astral = code_point - 0x10000;
                let unit = if remaining == 0 {
                    0xD800 + (astral >> 10) as u16
                } else {
                    0xDC00 + (astral & 0x3FF) as u16
                };
                return Some((EmptyDelimiterPart::Surrogate(unit), 1));
            }
            return Some((
                EmptyDelimiterPart::Bytes {
                    start: byte_offset,
                    end,
                },
                units,
            ));
        }
        remaining -= parts;
        byte_offset = end;
    }
    None
}

/// Materialize one element of a string-delimiter split as a boxed JS value.
/// This is used when codegen proves the result array does not escape and only
/// a constant element is observed. A missing element remains `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_split_part_value(
    s: *const StringHeader,
    delimiter: *const StringHeader,
    index: i32,
) -> f64 {
    if index < 0 || !is_valid_string_ptr(s) || !is_valid_string_ptr(delimiter) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let source = unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) };
    let delimiter_bytes =
        unsafe { slice::from_raw_parts(string_data(delimiter), (*delimiter).byte_len as usize) };
    if delimiter_bytes.is_empty() {
        let Some((part, _)) = empty_delimiter_part(source, index as usize) else {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        };
        let result = match part {
            // Half of an astral character: the same one-code-unit constructor
            // `charAt` uses, which flags the WTF-8 lone surrogate it produces.
            EmptyDelimiterPart::Surrogate(unit) => crate::string::string_from_code_unit(unit),
            EmptyDelimiterPart::Bytes { start, end } => {
                let mut buf = [0u8; 4];
                let bytes = &source[start..end];
                buf[..bytes.len()].copy_from_slice(bytes);
                let has_lone_surrogate = unsafe {
                    (*s).flags & STRING_FLAG_HAS_LONE_SURROGATES != 0
                        && crate::string::bytes_have_lone_surrogate(bytes)
                };
                if has_lone_surrogate {
                    js_string_from_wtf8_bytes(buf.as_ptr(), bytes.len() as u32)
                } else {
                    js_string_from_bytes(buf.as_ptr(), bytes.len() as u32)
                }
            }
        };
        return crate::value::js_nanbox_string(result as i64);
    }

    let Some((start, end)) = split_part_byte_range(source, delimiter_bytes, index as usize) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let byte_len = (end - start) as u32;
    let source_all_ascii = source.iter().all(|&byte| byte < 0x80);
    let source_has_lone_surrogates = unsafe { (*s).flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 };
    let part_proof = unsafe { split_part_proof(s, delimiter_bytes) };
    let scope = crate::gc::RuntimeHandleScope::new();
    let source_handle = scope.root_string_ptr(s);
    let (result, result_data) = string_storage_alloc(byte_len);
    unsafe {
        let source_now = source_handle.get_raw_const_ptr::<StringHeader>();
        let part_ptr = string_data(source_now).add(start);
        let (utf16_len, flags) = if source_all_ascii {
            (byte_len, STRING_FLAG_WTF8_VALIDATED)
        } else {
            let part = slice::from_raw_parts(part_ptr, byte_len as usize);
            let flags =
                if source_has_lone_surrogates && crate::string::bytes_have_lone_surrogate(part) {
                    STRING_FLAG_HAS_LONE_SURROGATES
                } else {
                    0
                };
            (compute_utf16_len(part_ptr, byte_len), flags | part_proof)
        };
        init_string_header(result, utf16_len, byte_len, byte_len, 0, flags);
        if byte_len != 0 {
            ptr::copy_nonoverlapping(part_ptr, result_data, byte_len as usize);
        }
    }
    crate::value::js_nanbox_string(result as i64)
}

/// Return the UTF-16 length of one string-delimiter split part without
/// materializing that part. Scalar replacement uses this for a direct
/// `split("literal")[constant].length` read.
///
/// A missing part returns zero, matching the existing scalar string-length
/// lowering's guarded pointer load for `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_split_part_utf16_length(
    s: *const StringHeader,
    delimiter: *const StringHeader,
    index: i32,
) -> f64 {
    if index < 0 || !is_valid_string_ptr(s) || !is_valid_string_ptr(delimiter) {
        return 0.0;
    }
    let source = unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) };
    let delimiter_bytes =
        unsafe { slice::from_raw_parts(string_data(delimiter), (*delimiter).byte_len as usize) };
    if delimiter_bytes.is_empty() {
        // Every part of an empty-delimiter split is ONE code unit — including
        // each half of an astral character, which is the whole point of #9409.
        return match empty_delimiter_part(source, index as usize) {
            Some((_, units)) => units as f64,
            None => 0.0,
        };
    }

    let Some((start, end)) = split_part_byte_range(source, delimiter_bytes, index as usize) else {
        return 0.0;
    };
    let part = &source[start..end];
    if part.iter().all(|&byte| byte < 0x80) {
        part.len() as f64
    } else {
        compute_utf16_len(part.as_ptr(), part.len() as u32) as f64
    }
}

#[inline]
fn ascii_upper_byte(byte: u8) -> u8 {
    if byte.is_ascii_lowercase() {
        byte - (b'a' - b'A')
    } else {
        byte
    }
}

/// Return the UTF-16 length of `s.toUpperCase().split(delimiter)[index]`
/// without materializing the uppercase JS string when `s` is ASCII.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_to_upper_case_split_part_utf16_length(
    s: *const StringHeader,
    delimiter: *const StringHeader,
    index: i32,
) -> f64 {
    if index < 0 || !is_valid_string_ptr(s) || !is_valid_string_ptr(delimiter) {
        return 0.0;
    }
    let bytes = unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) };
    let delimiter_bytes =
        unsafe { slice::from_raw_parts(string_data(delimiter), (*delimiter).byte_len as usize) };
    if !bytes.iter().all(|&byte| byte < 0x80) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let source_handle = scope.root_string_ptr(s);
        let delimiter_handle = scope.root_string_ptr(delimiter);
        let upper = crate::string::js_string_to_upper_case(
            source_handle.get_raw_const_ptr::<StringHeader>(),
        );
        let upper_handle = scope.root_string_ptr(upper);
        return js_string_split_part_utf16_length(
            upper_handle.get_raw_const_ptr::<StringHeader>(),
            delimiter_handle.get_raw_const_ptr::<StringHeader>(),
            index,
        );
    }

    if delimiter_bytes.is_empty() {
        return ((index as usize) < bytes.len()) as u8 as f64;
    }
    if !delimiter_bytes.iter().all(|&byte| byte < 0x80) {
        return if index == 0 { bytes.len() as f64 } else { 0.0 };
    }

    let target = index as usize;
    let mut part_start = 0usize;
    let mut part_index = 0usize;
    let mut scan = 0usize;
    while scan + delimiter_bytes.len() <= bytes.len() {
        let matches = bytes[scan..scan + delimiter_bytes.len()]
            .iter()
            .zip(delimiter_bytes)
            .all(|(&source_byte, &delimiter_byte)| ascii_upper_byte(source_byte) == delimiter_byte);
        if matches {
            if part_index == target {
                return (scan - part_start) as f64;
            }
            part_index += 1;
            scan += delimiter_bytes.len();
            part_start = scan;
        } else {
            scan += 1;
        }
    }
    if part_index == target {
        (bytes.len() - part_start) as f64
    } else {
        0.0
    }
}

/// Split a string by a delimiter, with optional limit (issue #567).
/// `limit < 0` → no limit (matches `js_string_split`).
/// `limit == 0` → empty array.
/// `limit > 0` → at most `limit` substrings.
// Compiled in both builds. Linking `regex-engine` re-exports the engine's
// `split` from `crate::string` instead of this one (see `string::mod`), but the
// engine path delegates back here once it has ruled out `@@split`, so the
// implementation must exist either way. Only the exported C symbols are
// conditional -- they would collide with the engine's.
#[cfg_attr(not(feature = "regex-engine"), unsafe(no_mangle))]
pub extern "C" fn js_string_split_n(
    s: *const StringHeader,
    delimiter: *const StringHeader,
    limit: i32,
) -> *mut ArrayHeader {
    if !is_valid_string_ptr(s) {
        // Return empty array
        return crate::array::js_array_alloc(0);
    }

    // The LLVM backend can't always statically distinguish `s.split(regex)`
    // from `s.split(string)` at the call site — it uses a single decl for
    // both. Detect regex delimiters by checking whether the pointer was
    // recorded by `js_regexp_new` and delegate to `js_string_split_regex`
    // on a match. Otherwise the regex header would be read as a
    // StringHeader and segfault on the first byte of its program-set pointer.
    #[cfg(feature = "regex-engine")]
    if crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
        (delimiter as *const u8) as i64,
    ))
    .is_some()
    {
        return crate::regex::hooked::js_string_split_regex_n(
            s,
            delimiter as *const crate::regex::RegExpHeader,
            limit,
        );
    }

    if limit == 0 {
        return crate::array::js_array_alloc(0);
    }

    let delim: &[u8] = if !is_valid_string_ptr(delimiter) {
        b""
    } else {
        string_as_bytes(delimiter)
    };
    if !delim.is_empty() {
        return split_by_delimiter(s, delim, limit);
    }

    // The result-array and per-part string allocations below can evacuate the
    // source. Root it before deriving offsets into its payload, then refresh
    // its address after every allocation that precedes a read.
    let scope = crate::gc::RuntimeHandleScope::new();
    let s_handle = scope.root_string_ptr(s);
    // A plain `bool`, so it stays valid even if a later allocation moves the
    // source string.
    let src_has_lone_surrogates = unsafe { (*s).flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 };

    {
        // Empty delimiter: split into individual characters (single pass).
        //
        // #6085: `str_data.chars()` decodes through std's UTF-8-validity
        // assumption (`next_code_point` reads continuation bytes with
        // `unwrap_unchecked`). Perry payloads are EXACT-SIZED and not
        // guaranteed valid UTF-8 — a `Buffer`/FFI blob sliced at a byte
        // delimiter can end in a truncated multi-byte lead — so that walk read
        // up to 3 bytes past the end of the allocation. Step the raw bytes with
        // the bounded WTF-8 decoder instead and emit each sequence verbatim;
        // well-formed input yields byte-identical parts.
        //
        // #9409: the unit of the split is a UTF-16 CODE UNIT, not a WTF-8
        // sequence. §22.1.3.23 runs SplitMatch over the code-unit sequence, so
        // an astral character — one 4-byte WTF-8 sequence, but TWO code units
        // (`"😀".length === 2`) — becomes two parts, each a lone surrogate.
        // Stepping one WTF-8 sequence per part made `"😀".split("")` a
        // one-element array while `charAt(0)`/`charAt(1)` on the same string
        // already reported the two halves.
        //
        // Pass 1: count the parts. No allocation happens here, so the source
        // payload cannot move under us.
        let mut n = 0usize;
        unsafe {
            let src = slice::from_raw_parts(string_data(s), (*s).byte_len as usize);
            let mut i = 0usize;
            'count: while i < src.len() {
                let (advance, units, _) = crate::string::wtf8_step(src, i);
                i = (i + advance).min(src.len());
                // `units` is 2 for an astral sequence and 1 for anything else,
                // including a WTF-8 lone surrogate. A stray continuation byte
                // reports 0 units but still owns bytes: emit it as its own part, or a `Buffer`-derived
                // payload would silently lose bytes across a split/join (#9409).
                for _ in 0..units.max(1) {
                    n += 1;
                    if limit > 0 && n as i64 >= limit as i64 {
                        break 'count;
                    }
                }
            }
        }

        // Pass 2: allocate the result array, then fill it slot by slot.
        //
        // GC safety: `js_string_from_bytes` allocates, and a collection can
        // both RECLAIM and (under C4b evacuation) MOVE the source string and
        // the result array. A raw `*mut StringHeader` parked in a plain `Vec`
        // is neither a root nor rewritten, so accumulating the parts there and
        // writing them into the array afterwards is unsound. Root the source
        // and the array in a `RuntimeHandleScope`, re-read both after every
        // allocation, and store each part into the (rooted) array immediately —
        // from then on the array keeps it alive.
        let (arr, _) = s_handle.across_const::<StringHeader, _>(|| {
            crate::array::js_array_alloc_pointer_elements(n as u32)
        });
        let arr_handle = scope.root_raw_mut_ptr(arr);

        let mut i = 0usize;
        // The trailing half of an astral character, produced with its leading
        // half and emitted by the next iteration. `limit` can stop the loop
        // between the two, which is exactly what `"😀".split("", 1)` must do.
        let mut pending_low_surrogate: Option<u16> = None;
        for idx in 0..n {
            // Copy the sequence into a stack buffer BEFORE allocating:
            // `js_string_from_bytes` allocates first and copies second, so
            // handing it a pointer into the GC heap is the #5062 dangling-source
            // class. A WTF-8 sequence is at most 4 bytes.
            let mut buf = [0u8; 4];
            let mut seq_len = 0usize;
            // Set when this part is one half of an astral character; the half
            // is synthesized from the code point, not copied from the payload.
            let mut code_unit = pending_low_surrogate.take();
            if code_unit.is_none() {
                unsafe {
                    let s_now = s_handle.get_raw_const_ptr::<StringHeader>();
                    let src = slice::from_raw_parts(string_data(s_now), (*s_now).byte_len as usize);
                    if i >= src.len() {
                        break;
                    }
                    let (advance, units, code_point) = crate::string::wtf8_step(src, i);
                    let end = (i + advance).min(src.len());
                    if units == 2 && code_point >= 0x10000 {
                        let astral = code_point - 0x10000;
                        code_unit = Some(0xD800 + (astral >> 10) as u16);
                        pending_low_surrogate = Some(0xDC00 + (astral & 0x3FF) as u16);
                    } else {
                        seq_len = end - i;
                        buf[..seq_len].copy_from_slice(&src[i..end]);
                    }
                    i = end;
                }
            }
            // `js_string_from_bytes` derives utf16_len from the bytes (correct
            // even for a malformed sequence) but hardcodes flags = 0. A lone
            // surrogate carved out of a WTF-8 source must keep its flag, or
            // `isWellFormed()` on the part wrongly reports true.
            // `string_from_code_unit` — what `charAt` already uses — applies
            // the same rule to a synthesized surrogate half.
            let seq = &buf[..seq_len];
            let (sh, arr_now) = arr_handle.across_mut::<ArrayHeader, _>(|| {
                if let Some(unit) = code_unit {
                    crate::string::string_from_code_unit(unit)
                } else if src_has_lone_surrogates && crate::string::bytes_have_lone_surrogate(seq) {
                    js_string_from_wtf8_bytes(seq.as_ptr(), seq_len as u32)
                } else {
                    js_string_from_bytes(seq.as_ptr(), seq_len as u32)
                }
            });
            unsafe {
                // The parts come from the shared string constructors, born
                // young: the full barrier stays.
                store_split_string(arr_now, idx, sh);
            }
        }
        arr_handle.get_raw_mut_ptr::<ArrayHeader>()
    }
}

/// Parts a split keeps on the stack before spilling to the heap.
const INLINE_PARTS: usize = 16;

/// Byte ranges `(offset, len)` of a split's parts: inline for the handful a
/// typical split produces, spilling to a `Vec` past that. Collecting straight
/// into a `Vec` cost a malloc/free pair per call, ~10% of a three-part split
/// (#10519).
/// The ranges `str::split(delimiter).take(max_parts)` would return, found by
/// comparing bytes, for a source that is not UTF-8.
fn push_byte_split_ranges(
    source: &[u8],
    delimiter: &[u8],
    max_parts: usize,
    ranges: &mut PartRanges,
) {
    let (mut part_start, mut scan, mut taken) = (0usize, 0usize, 0usize);
    while taken < max_parts && scan + delimiter.len() <= source.len() {
        if source[scan..].starts_with(delimiter) {
            ranges.push((part_start as u32, (scan - part_start) as u32));
            taken += 1;
            scan += delimiter.len();
            part_start = scan;
        } else {
            scan += 1;
        }
    }
    if taken < max_parts {
        ranges.push((part_start as u32, (source.len() - part_start) as u32));
    }
}

struct PartRanges {
    inline: [(u32, u32); INLINE_PARTS],
    len: usize,
    spill: Vec<(u32, u32)>,
}

impl PartRanges {
    #[inline]
    fn new() -> Self {
        Self {
            inline: [(0, 0); INLINE_PARTS],
            len: 0,
            spill: Vec::new(),
        }
    }

    #[inline]
    fn push(&mut self, range: (u32, u32)) {
        if self.len < INLINE_PARTS {
            self.inline[self.len] = range;
        } else {
            if self.len == INLINE_PARTS {
                self.spill.reserve(INLINE_PARTS * 2);
                self.spill.extend_from_slice(&self.inline);
            }
            self.spill.push(range);
        }
        self.len += 1;
    }

    #[inline]
    fn as_slice(&self) -> &[(u32, u32)] {
        if self.len <= INLINE_PARTS {
            &self.inline[..self.len]
        } else {
            &self.spill
        }
    }
}

/// Split `s` on a NON-EMPTY delimiter. `limit < 0` is unbounded, `0` yields an
/// empty array, `> 0` keeps at most that many parts.
///
/// `delimiter` is read only while the parts are located, before the first
/// allocation, so it may borrow the payload of an unrooted heap string.
fn split_by_delimiter(s: *const StringHeader, delimiter: &[u8], limit: i32) -> *mut ArrayHeader {
    debug_assert!(!delimiter.is_empty());
    if limit == 0 {
        return crate::array::js_array_alloc(0);
    }
    let max_parts = if limit > 0 {
        limit as usize
    } else {
        usize::MAX
    };

    // Record the parts as BYTE RANGES into the source payload, not as `&str`
    // slices. `string_storage_alloc` below allocates, and a collection can move
    // the source string -- borrowed slices (and the raw pointers inside them)
    // would dangle, and `ptr::copy_nonoverlapping` from a stale address is the
    // #5062 class. Offsets stay valid across a move; the source address is
    // re-read from a rooted handle on every iteration.
    //
    // The per-part metadata inputs are derived here too, ONCE, from the source
    // payload. NOT `is_ascii_string(s)`: that compares `byte_len == utf16_len`
    // over the WHOLE source, which malformed bytes can satisfy while the
    // individual parts do not. For `[0x80, b'|', 0xF0]` the source is 3 == 3
    // (so the old check said "ASCII"), but the parts need utf16_len 0 and 2 --
    // the fast path stamped 1 and 1 onto them, corrupting `.length` and every
    // downstream index operation. Scan the bytes instead: a genuinely
    // all-ASCII source has all-ASCII parts, which IS sound per-part. Both are
    // plain `bool`s, so they stay valid if a later allocation moves the source.
    let mut ranges = PartRanges::new();
    let part_proof = unsafe { split_part_proof(s, delimiter) };
    let (src_all_ascii, src_has_lone_surrogates) = unsafe {
        let source = string_as_bytes(s);
        let src_base = source.as_ptr() as usize;
        let range = |part: &str| {
            (
                (part.as_ptr() as usize - src_base) as u32,
                part.len() as u32,
            )
        };
        // `str::split` (memchr for one byte) needs both sides as `&str`; a
        // payload with a lone surrogate or malformed bytes is not UTF-8 and
        // takes the byte scan, which finds the same occurrences.
        let text = wtf8::Wtf8Str::from_header(s)
            .as_str()
            .zip(str::from_utf8(delimiter).ok());
        match (text, delimiter) {
            (None, _) => push_byte_split_ranges(source, delimiter, max_parts, &mut ranges),
            // A one-byte delimiter is ASCII (WTF-8 spells every non-ASCII
            // unit, lone surrogates included, in two or more bytes), so a
            // `char` pattern names exactly the same occurrences as the `&str`
            // one. It takes std's memchr-based searcher instead of the two-way
            // `StrSearcher`, whose per-call setup is paid in full for a
            // single-character needle -- the common `split(".")`,
            // `split(",")`, `split(" ")` shape (#10519).
            //
            // `byte < 0x80` is not implied: storage can hold malformed bytes,
            // and `0x80 as char` is U+0080, which is two bytes wide.
            (Some((str_data, _)), &[byte]) if byte < 0x80 => {
                for part in str_data.split(byte as char).take(max_parts) {
                    ranges.push(range(part));
                }
            }
            (Some((str_data, delimiter)), _) => {
                for part in str_data.split(delimiter).take(max_parts) {
                    ranges.push(range(part));
                }
            }
        }
        (
            // `is_ascii` is the same predicate as `all(|b| b < 0x80)`, but std
            // tests a word at a time. The byte-at-a-time form was ~74% of this
            // function's own time splitting a 211-byte JWT on "." (#10519).
            // A limit can discard a very long tail (JWT split(".", 1)).
            // Only the retained ranges need an ASCII metadata proof.
            source[..ranges
                .as_slice()
                .last()
                .map(|&(offset, len)| (offset + len) as usize)
                .unwrap_or(0)]
                .is_ascii(),
            (*s).flags & STRING_FLAG_HAS_LONE_SURROGATES != 0,
        )
    };
    let part_ranges = ranges.as_slice();
    let n = part_ranges.len();
    if n == 1 && part_ranges[0] == (0, unsafe { (*s).byte_len }) {
        return split_single_element(s);
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let s_handle = scope.root_string_ptr(s);
    let (arr, mut s_cur) = s_handle.across_const::<StringHeader, _>(|| {
        crate::array::js_array_alloc_pointer_elements(n as u32)
    });
    let arr_handle = scope.root_raw_mut_ptr(arr);
    // JST slice 4 (D): `s_cur` and `arr_cur` are the live addresses of the
    // source and the result. A piece taken from the block that is already open
    // (`string_storage_alloc_for_no_collect` returns `Some`) cannot have
    // collected, so both are still valid and neither is reloaded from its
    // handle. A refusal takes the rooted collecting allocation exactly as every
    // piece did before, and refreshes both from the handles.
    let mut arr_cur = arr;

    unsafe {
        for (i, &(offset, byte_len)) in part_ranges.iter().enumerate() {
            // Allocate the destination FIRST (it may move the source), then
            // re-read the source address before touching its bytes.
            let ((sh, data_ptr), s_now, arr_now) =
                match crate::string::string_storage_alloc_no_collect(byte_len) {
                    Some(allocated) => (allocated, s_cur, arr_cur),
                    None => {
                        let (((sh, data_ptr), s_now), arr_now) = arr_handle
                            .across_mut::<ArrayHeader, _>(|| {
                                s_handle.across_const::<StringHeader, _>(|| {
                                    string_storage_alloc(byte_len)
                                })
                            });
                        s_cur = s_now;
                        arr_cur = arr_now;
                        ((sh, data_ptr), s_now, arr_now)
                    }
                };
            let part_ptr = string_data(s_now).add(offset as usize);
            // Derive metadata from THIS PART's own bytes. The only shortcut
            // taken is the all-ASCII one, which was verified by scanning the
            // source payload (so it holds for every part).
            let (utf16_len, flags) = if src_all_ascii {
                (byte_len, STRING_FLAG_WTF8_VALIDATED)
            } else {
                let part_bytes = slice::from_raw_parts(part_ptr, byte_len as usize);
                let flags = if src_has_lone_surrogates
                    && crate::string::bytes_have_lone_surrogate(part_bytes)
                {
                    STRING_FLAG_HAS_LONE_SURROGATES
                } else {
                    0
                };
                (compute_utf16_len(part_ptr, byte_len), flags | part_proof)
            };
            init_string_header(sh, utf16_len, byte_len, byte_len, 0, flags);
            if byte_len > 0 {
                ptr::copy_nonoverlapping(part_ptr, data_ptr, byte_len as usize);
            }
            store_split_string(arr_now, i, sh);
        }
    }

    arr_cur
}

/// `String.prototype.split` for the shape nearly every call has: a heap string
/// receiver, a string separator, and an absent or numeric `limit` (#10519).
/// `None` means "not this shape" and the caller runs the general algorithm.
///
/// For these inputs every coercion the specification performs is the identity
/// or pure arithmetic -- `ToString` of a string, `ToUint32` of a Number -- and a
/// primitive string separator has no `@@split` of its own, so the answer is the
/// byte split and nothing else. The general entries reach the same byte split
/// through three nested handle scopes, a setjmp exception trap, a proxy-table
/// probe, and a `ToString` that copies an inline separator to the heap: ~1,500
/// of the ~3,200 instructions `"a.b.c".split(".")` cost, against ~1,230 for
/// the equivalent `indexOf`/`slice` code.
///
/// A separator containing a WTF-8 lone surrogate is declined: the byte scan
/// cannot match one half of a valid pair in the receiver, which a UTF-16 unit
/// scan does (`"\u{1F600}".split(lowHalf)` is two parts). WTF-8 spells a
/// surrogate `ED A0..BF xx`, so the test is exact. An empty separator is left
/// to the general path, which splits by code unit.
#[inline]
pub(crate) fn split_string_by_string(receiver: f64, separator: f64, limit: f64) -> Option<f64> {
    use crate::value::JSValue;
    let receiver_jv = JSValue::from_bits(receiver.to_bits());
    if !receiver_jv.is_string() {
        return None;
    }
    let s = receiver_jv.as_string_ptr();
    if !is_valid_string_ptr(s) {
        return None;
    }
    let limit_jv = JSValue::from_bits(limit.to_bits());
    let limit = if limit_jv.is_undefined() {
        -1
    } else if limit_jv.is_number() {
        // A plain double: `ToUint32` runs no user code and cannot throw.
        i32::try_from(split_limit_to_uint32(limit)).unwrap_or(i32::MAX)
    } else {
        return None;
    };
    let separator_jv = JSValue::from_bits(separator.to_bits());
    let mut inline = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let delimiter: &[u8] = if separator_jv.is_short_string() {
        let len = separator_jv.short_string_to_buf(&mut inline);
        &inline[..len]
    } else if separator_jv.is_string() {
        let d = separator_jv.as_string_ptr();
        if !is_valid_string_ptr(d) {
            return None;
        }
        // A live string; `split_by_delimiter` reads it only before its first
        // allocation.
        string_as_bytes(d)
    } else {
        return None;
    };
    if delimiter.is_empty()
        || delimiter
            .windows(2)
            .any(|w| w[0] == 0xED && (0xA0..=0xBF).contains(&w[1]))
    {
        return None;
    }
    let parts = split_by_delimiter(s, delimiter, limit);
    Some(crate::value::js_nanbox_pointer(parts as i64))
}

/// `ToUint32(ToNumber(value))` (ECMA-262 §7.1.7). Runs the full `ToNumber`
/// (so a boxed `{ valueOf }` / `{ toString }` argument is coerced and may
/// throw), then reduces mod 2^32. `NaN`/`±Infinity`/`0` → 0.
fn split_limit_to_uint32(boxed: f64) -> u32 {
    let n = crate::builtins::js_number_coerce(boxed);
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    n.trunc().rem_euclid(4_294_967_296.0) as u32
}

/// Build the single-element array `[S]` (the `separator === undefined` result
/// of `String.prototype.split`).
fn split_single_element(s: *const StringHeader) -> *mut ArrayHeader {
    const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
    let scope = crate::gc::RuntimeHandleScope::new();
    let s_handle = scope.root_string_ptr(s);
    let (arr, s) = s_handle.across_const::<StringHeader, _>(|| crate::array::js_array_alloc(1));
    unsafe {
        (*arr).length = 1;
        let elements_ptr = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
        let nanboxed = STRING_TAG | (s as u64 & POINTER_MASK);
        // GC_STORE_AUDIT(BARRIERED): slot recorded via note_array_slot.
        std::ptr::write(elements_ptr, f64::from_bits(nanboxed));
        crate::array::note_array_slot(arr, 0, nanboxed);
    }
    arr
}

/// `String.prototype.split(separator, limit)` (ECMA-262 §22.1.3.21) with full
/// argument coercion. `s` is the already-`ToString`-coerced `this`;
/// `separator` and `limit` arrive as boxed `JSValue`s. The codegen fast path
/// and the runtime dispatch arm both route here so coercion is uniform:
///   - a RegExp separator takes over via `RegExp[Symbol.split]` (detected by
///     the regex-pointer registry), with `ToUint32(limit)`;
///   - `lim = ToUint32(limit)` is computed BEFORE `ToString(separator)` (spec
///     order — either may run user `valueOf`/`toString` and throw);
///   - `limit === 0` ⇒ empty array;
///   - `separator === undefined` ⇒ single-element `[S]`;
///   - otherwise split by `ToString(separator)`, capped at `lim`.
#[cfg_attr(not(feature = "regex-engine"), unsafe(no_mangle))]
pub extern "C" fn js_string_split_value(
    s: *const StringHeader,
    separator: f64,
    limit: f64,
) -> *mut ArrayHeader {
    use crate::value::JSValue;
    // Only the regex-engine arm below reads this; binding it unconditionally
    // makes `cargo check -p perry --bins` warn, and fail under -D warnings, in
    // a build without that feature. A whole-workspace build unifies the feature
    // and hides it, which is why it survived review.
    #[cfg(feature = "regex-engine")]
    let sep_jv = JSValue::from_bits(separator.to_bits());
    let lim_jv = JSValue::from_bits(limit.to_bits());
    let scope = crate::gc::RuntimeHandleScope::new();
    let s_handle = scope.root_string_ptr(s);
    let separator_handle = scope.root_nanbox_f64(separator);

    // Step 2: a separator with a `[Symbol.split]` method (a RegExp) takes over.
    #[cfg(feature = "regex-engine")]
    if sep_jv.is_pointer() {
        let ptr = crate::value::js_nanbox_get_pointer(separator) as *const u8;
        if crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((ptr) as i64)).is_some() {
            let ((limit_i32, separator), s) = s_handle.across_const::<StringHeader, _>(|| {
                separator_handle.across_nanbox(|| {
                    if lim_jv.is_undefined() {
                        -1
                    } else {
                        let u = split_limit_to_uint32(limit);
                        if u > i32::MAX as u32 {
                            i32::MAX
                        } else {
                            u as i32
                        }
                    }
                })
            });
            let ptr = crate::value::js_nanbox_get_pointer(separator) as *const u8;
            return crate::regex::hooked::js_string_split_regex_n(
                s,
                ptr as *const crate::regex::RegExpHeader,
                limit_i32,
            );
        }
    }

    // Step 6: lim = limit===undefined ? 2^32-1 : ToUint32(limit) (may throw).
    let ((lim, separator), s) = s_handle.across_const::<StringHeader, _>(|| {
        separator_handle.across_nanbox(|| {
            if lim_jv.is_undefined() {
                u32::MAX
            } else {
                split_limit_to_uint32(limit)
            }
        })
    });

    // Step 7: R = ToString(separator) (may throw). For `undefined` the result
    // is unused (step 9) and `ToString(undefined)` is side-effect-free, so we
    // skip it.
    let sep_is_undefined = JSValue::from_bits(separator.to_bits()).is_undefined();
    let (r_str, s): (*mut StringHeader, *const StringHeader) = if sep_is_undefined {
        (std::ptr::null_mut(), s)
    } else {
        s_handle.across_const::<StringHeader, _>(|| crate::builtins::js_string_coerce(separator))
    };

    // Step 8: limit 0 → empty array.
    if lim == 0 {
        return crate::array::js_array_alloc(0);
    }
    // Step 9: undefined separator → [S].
    if sep_is_undefined {
        return split_single_element(s);
    }

    // `js_string_split_n` takes an i32 limit (< 0 ⇒ unbounded); cap `lim`.
    let limit_i32 = if lim > i32::MAX as u32 {
        i32::MAX
    } else {
        lim as i32
    };
    js_string_split_n(s, r_str, limit_i32)
}

#[cfg_attr(not(feature = "regex-engine"), unsafe(no_mangle))]
pub extern "C" fn js_string_split_js(receiver: f64, separator: f64, limit: f64) -> f64 {
    if let Some(parts) = split_string_by_string(receiver, separator, limit) {
        return parts;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let separator = scope.root_nanbox_f64(separator);
    let limit = scope.root_nanbox_f64(limit);
    if matches!(
        receiver.get_nanbox_f64().to_bits(),
        crate::value::TAG_NULL | crate::value::TAG_UNDEFINED
    ) {
        crate::collection_iter::throw_type_error("String.split requires a non-null receiver");
    }
    let input = scope.root_string_ptr(crate::value::js_jsvalue_to_string_coerce(
        receiver.get_nanbox_f64(),
    ));
    let parts = input.with_const_ptr(|input| {
        js_string_split_value(input, separator.get_nanbox_f64(), limit.get_nanbox_f64())
    });
    crate::value::js_nanbox_pointer(parts as i64)
}
