//! Slicing, substring, trimming, case conversion, and index-of operations.

use super::*;

/// Get a slice of a string in UTF-16 code units
/// Returns a new string from start to end (exclusive).
/// start/end are in UTF-16 code unit indices (JS semantics).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_slice(
    s: *const StringHeader,
    start: i32,
    end: i32,
) -> *mut StringHeader {
    match header_len(s).and_then(|len| slice_bounds(len, start, end)) {
        Some((a, b)) => super::slice_range::copy_utf16_range(s, a, b),
        None => js_string_from_bytes(ptr::null(), 0),
    }
}

/// `slice` for the boxed (`f64`) builtin entries: a result of at most
/// `SHORT_STRING_MAX_LEN` ASCII bytes is the inline short-string value, as
/// `charAt` returns; anything else is the heap string `js_string_slice` returns.
pub fn js_string_slice_value(s: *const StringHeader, start: i32, end: i32) -> f64 {
    match header_len(s).and_then(|len| slice_bounds(len, start, end)) {
        Some((a, b)) => super::slice_range::copy_utf16_range_value(s, a, b),
        None => boxed_heap(js_string_from_bytes(ptr::null(), 0)),
    }
}

#[inline(always)]
fn boxed_heap(p: *mut StringHeader) -> f64 {
    f64::from_bits(crate::value::JSValue::string_ptr(p).bits())
}

#[inline(always)]
fn header_len(s: *const StringHeader) -> Option<i32> {
    is_valid_string_ptr(s).then(|| unsafe { (*s).utf16_len } as i32)
}

/// Normalised nonempty UTF-16 range of `slice` on `len` units, or `None` for
/// the empty string.
#[inline(always)]
pub(super) fn slice_bounds(len: i32, start: i32, end: i32) -> Option<(u32, u32)> {
    // Handle negative indices (from end)
    let start = if start < 0 {
        (len + start).max(0)
    } else {
        start.min(len)
    };
    let end = if end < 0 {
        (len + end).max(0)
    } else {
        end.min(len)
    };

    if start >= end {
        return None;
    }
    Some((start as u32, end as u32))
}

/// Get a substring (similar to slice but different behavior)
/// - Negative indices are treated as 0
/// - If start > end, arguments are swapped
///   start/end are in UTF-16 code unit indices (JS semantics).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_substring(
    s: *const StringHeader,
    start: i32,
    end: i32,
) -> *mut StringHeader {
    match header_len(s).and_then(|len| substring_bounds(len, start, end)) {
        Some((a, b)) => super::slice_range::copy_utf16_range(s, a, b),
        None => js_string_from_bytes(ptr::null(), 0),
    }
}

/// `substring` for the boxed (`f64`) builtin entries; see `js_string_slice_value`.
pub fn js_string_substring_value(s: *const StringHeader, start: i32, end: i32) -> f64 {
    match header_len(s).and_then(|len| substring_bounds(len, start, end)) {
        Some((a, b)) => super::slice_range::copy_utf16_range_value(s, a, b),
        None => boxed_heap(js_string_from_bytes(ptr::null(), 0)),
    }
}

#[inline(always)]
pub(super) fn substring_bounds(len: i32, start: i32, end: i32) -> Option<(u32, u32)> {
    // Treat negative indices as 0
    let mut start = start.max(0).min(len);
    let mut end = end.max(0).min(len);

    // Swap if start > end
    if start > end {
        std::mem::swap(&mut start, &mut end);
    }

    if start >= end {
        return None;
    }
    Some((start as u32, end as u32))
}

/// Legacy `String.prototype.substr(start, length)` (ECMA-262 Annex B.2.3.1).
///
/// Differs from `substring`/`slice`:
///   * a negative `start` counts from the END of the string
///     (`max(size + start, 0)`),
///   * the second argument is a LENGTH, not an end index, and an `undefined`
///     length (omitted OR explicitly `undefined`) means "to the end of the
///     string" — distinct from a `0`/non-positive length, which yields `""`.
///
/// `start` and `length` arrive as raw NaN-boxed JS values (`f64`). Both are run
/// through `ToIntegerOrInfinity` *here*, in spec order (start first, then
/// length), so a boolean / numeric string / `{ valueOf }` object coerces
/// correctly and a throwing `valueOf` or a `Symbol` propagates its exception —
/// matching `substring`/`slice`. Doing the coercion in the runtime (rather than
/// a codegen `fptosi`, which is UB on a NaN) also avoids a sentinel collision: a
/// `-Infinity` length must clamp to `0` (→ `""`), not be mistaken for "omitted".
/// Either coercion can run user code and move `s` or a not-yet-coerced `length`
/// object (the conservative native-stack scan is off by default, so nothing
/// pins an argument address): both are rooted and re-read from their handles
/// after the user code ran (#12539). Closes #2897; fixes the substr tail of #5347.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_substr(
    s: *const StringHeader,
    start_val: f64,
    length_val: f64,
) -> *mut StringHeader {
    substr_with(
        s,
        start_val,
        length_val,
        || js_string_from_bytes(ptr::null(), 0),
        super::slice_range::copy_utf16_range,
    )
}

/// `substr` for the boxed (`f64`) builtin entries; see `js_string_slice_value`.
pub fn js_string_substr_value(s: *const StringHeader, start_val: f64, length_val: f64) -> f64 {
    substr_with(
        s,
        start_val,
        length_val,
        || boxed_heap(js_string_from_bytes(ptr::null(), 0)),
        super::slice_range::copy_utf16_range_value,
    )
}

#[inline(always)]
fn substr_with<R>(
    s: *const StringHeader,
    start_val: f64,
    length_val: f64,
    empty: impl FnOnce() -> R,
    copy: impl FnOnce(*const StringHeader, u32, u32) -> R,
) -> R {
    if !is_valid_string_ptr(s) {
        return empty();
    }

    let size = unsafe { (*s).utf16_len };
    let scope = crate::gc::RuntimeHandleScope::new();
    let s_handle = scope.root_string_ptr(s);
    // `length` is still a raw NaN-boxed value while `start` coerces: root it too.
    let length_handle = scope.root_nanbox_f64(length_val);

    // Step 4: ToIntegerOrInfinity(start), observed FIRST. ±Infinity clamps to
    // the i32 bounds; widen to i64 so `size + i32::MIN` can't overflow below.
    let int_start = crate::string::js_string_index_to_i32(start_val);

    // Step 8: an `undefined` length means the rest of the string (`size`);
    // otherwise ToIntegerOrInfinity(length), observed AFTER start.
    let length_val = length_handle.get_nanbox_f64();
    let int_length = if crate::value::JSValue::from_bits(length_val.to_bits()).is_undefined() {
        i32::MAX
    } else {
        crate::string::js_string_index_to_i32(length_val)
    };
    let Some((start, end)) = substr_bounds(size, int_start, int_length) else {
        return empty();
    };

    let s = s_handle.with_const_ptr::<StringHeader, _>(|s_handle_ptr| s_handle_ptr);
    copy(s, start, end)
}

/// Steps 5 to 10 of `substr` on `size` units: the nonempty UTF-16 range, or
/// `None` for the empty string.
#[inline(always)]
pub(super) fn substr_bounds(size: u32, start: i32, length: i32) -> Option<(u32, u32)> {
    // Wide enough that `size + i32::MIN`, which `-Infinity` gives, is exact.
    let size = i64::from(size);
    // Steps 5-7: a negative start counts from the end.
    let start = if start < 0 {
        (size + i64::from(start)).max(0)
    } else {
        i64::from(start).min(size)
    };
    // Steps 9 and 10.
    let end = (start + i64::from(length).clamp(0, size)).min(size);
    (start < end).then_some((start as u32, end as u32))
}

// `#[used]` keepalive: `js_string_substr` is reached only from generated `.o`,
// so the whole-program auto-optimize bitcode rebuild would dead-strip it
// without an anchor (see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_SUBSTR: extern "C" fn(*const StringHeader, f64, f64) -> *mut StringHeader =
    js_string_substr;

/// JS `TrimString` whitespace set (ECMA-262 §22.1.3.32, `WhiteSpace` +
/// `LineTerminator`). Differs from Rust's `char::is_whitespace` (Unicode
/// `White_Space`): JS *includes* U+FEFF (`<ZWNBSP>` / BOM) and *excludes*
/// U+0085 (NEL), so `str::trim()` both under- and over-trims for JS.
#[inline]
pub(crate) fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'        // TAB
        | '\u{000A}'      // LF  <LineTerminator>
        | '\u{000B}'      // VT
        | '\u{000C}'      // FF
        | '\u{000D}'      // CR  <LineTerminator>
        | '\u{0020}'      // SPACE
        | '\u{00A0}'      // NBSP
        | '\u{1680}'      // OGHAM SPACE MARK
        | '\u{2000}'
            ..='\u{200A}' // EN QUAD .. HAIR SPACE
        | '\u{2028}'      // LINE SEPARATOR      <LineTerminator>
        | '\u{2029}'      // PARAGRAPH SEPARATOR <LineTerminator>
        | '\u{202F}'      // NARROW NO-BREAK SPACE
        | '\u{205F}'      // MEDIUM MATHEMATICAL SPACE
        | '\u{3000}'      // IDEOGRAPHIC SPACE
        | '\u{FEFF}' // ZERO WIDTH NO-BREAK SPACE / BOM
    )
}

/// Is the WTF-8 sequence starting at `i` a JS whitespace code point?
/// Returns `(is_whitespace, advance)`.
///
/// The sequence must be COMPLETE — fully contained in `bytes` — to count as
/// whitespace. `wtf8_step` zero-fills continuation bytes that don't exist, so a
/// truncated tail like `E2 80` would otherwise decode as U+2000 (EN QUAD, which
/// IS JS whitespace) and `trim`/`trimEnd` would silently eat those bytes. A
/// truncated tail is therefore treated as non-whitespace and preserved verbatim
/// — consistent with `case_convert`, which also only maps complete sequences.
#[inline]
fn js_whitespace_seq_at(bytes: &[u8], i: usize) -> (bool, usize) {
    let (advance, units, cp) = crate::string::wtf8_step(bytes, i);
    let complete = i + advance <= bytes.len();
    let is_ws = complete && units > 0 && char::from_u32(cp).map(is_js_whitespace).unwrap_or(false);
    (is_ws, advance)
}

/// Byte range `[start, end)` of `bytes` after trimming JS whitespace from the
/// requested ends. Bounds-driven (#6085): decodes with `wtf8_step` instead of
/// `str::trim_matches`, whose `chars()` walk reads continuation bytes past an
/// exact-sized payload that ends in a truncated multi-byte lead.
///
/// Trimming behavior on valid input is unchanged; a truncated/invalid tail is
/// never treated as whitespace, so it survives the trim byte-for-byte.
pub(super) fn js_whitespace_trim_range(
    bytes: &[u8],
    trim_start: bool,
    trim_end: bool,
) -> (usize, usize) {
    let mut start = 0usize;
    if trim_start {
        while start < bytes.len() {
            let (is_ws, advance) = js_whitespace_seq_at(bytes, start);
            if !is_ws {
                break;
            }
            start = (start + advance).min(bytes.len());
        }
    }

    let mut end = bytes.len();
    if trim_end {
        end = js_whitespace_trim_end(bytes, start);
    }

    (start, end.max(start))
}

/// Walk only the trailing edge for valid UTF-8/WTF-8. At most four bytes
/// identify a candidate sequence. Malformed payloads can have ambiguous
/// boundaries (a lead can consume an ASCII space or another lead), so use the
/// historical bounded forward walk for those instead of guessing.
fn js_whitespace_trim_end(bytes: &[u8], start: usize) -> usize {
    let mut end = bytes.len();
    while end > start {
        let mut candidate = end - 1;
        while candidate > start && bytes[candidate] & 0xc0 == 0x80 && end - candidate < 4 {
            candidate -= 1;
        }
        // A lead in the preceding three bytes must not nominally extend into
        // this candidate. Valid text never does; malformed text may, even when
        // the candidate itself looks like a complete whitespace sequence.
        for i in candidate.saturating_sub(3).max(start)..candidate {
            if bytes[i] >= 0xc0 && i + wtf8_step(bytes, i).0 > candidate {
                return js_whitespace_trim_end_forward(bytes, start);
            }
        }
        let (is_ws, advance) = js_whitespace_seq_at(&bytes[..end], candidate);
        if candidate + advance != end {
            return js_whitespace_trim_end_forward(bytes, start);
        }
        if !is_ws {
            break;
        }
        end = candidate;
    }
    end
}

fn js_whitespace_trim_end_forward(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    let mut end = start;
    while i < bytes.len() {
        let (is_ws, advance) = js_whitespace_seq_at(bytes, i);
        i = (i + advance).min(bytes.len());
        if !is_ws {
            end = i;
        }
    }
    end
}

/// Shared trim entry point over the raw payload bytes.
fn trim_impl(s: *const StringHeader, trim_start: bool, trim_end: bool) -> *mut StringHeader {
    if !is_valid_string_ptr(s) {
        return js_string_from_bytes(ptr::null(), 0);
    }
    let mode = u8::from(trim_start) | (u8::from(trim_end) << 1);
    if unsafe { (*s).byte_len } >= trim_cache::MIN_CACHED_BYTES {
        let cached = trim_cache::lookup(s, mode);
        if !cached.is_null() {
            return cached;
        }
    }
    let bytes = unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) };
    let (start, end) = js_whitespace_trim_range(bytes, trim_start, trim_end);
    if start == end {
        return js_string_from_bytes(ptr::null(), 0);
    }
    if start == 0
        && end == bytes.len()
        && (unsafe { super::is_image_string(s) }
            || !matches!(
                crate::arena::classify_heap_space(s as usize),
                crate::arena::HeapSpace::Unknown
            ))
    {
        // Returning the receiver creates an alias: the receiver read that
        // reached here marked an append target's string held. Foreign storage
        // must still be copied because a GC root cannot extend the external
        // owner's lifetime; a string image owns its address for the life of
        // the executable, so a literal with nothing to trim stays that literal
        // (and its atom: a Map keyed by `name.trim()` keeps the key's stored
        // hash).
        return s.cast_mut();
    }
    // Count only removed edges. Recounting the retained payload would restore
    // O(interior length) scanning even after the reverse boundary walk.
    let removed_units =
        compute_utf16_len_wtf8(&bytes[..start]) + compute_utf16_len_wtf8(&bytes[end..]);
    let utf16_len = unsafe { (*s).utf16_len }.saturating_sub(removed_units);
    // Trimming only removes whole whitespace code points, so the cuts are on
    // code point boundaries: the retained run keeps the source's encoding
    // proof, and any lone surrogate in the source survives into the result.
    let flags =
        unsafe { (*s).flags } & (STRING_FLAG_WTF8_VALIDATED | STRING_FLAG_HAS_LONE_SURROGATES);
    // A step of a program that takes a text apart from the front.
    let rests = if end == bytes.len() && end - start >= super::growing::MIN_REST_BYTES as usize {
        super::growing::next_rest(unsafe { (*s).flags })
    } else {
        0
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_string_ptr(s);
    // string_copy_range re-reads its rooted source AFTER allocating. Never
    // hand the allocator a borrowed pointer into the moving source payload.
    let result = string_copy_range(s, start, (end - start) as u32, utf16_len, flags);
    // A new header takes only proofs about the text.
    unsafe { (*result).flags |= rests };
    source.with_const_ptr(|source_now: *const StringHeader| {
        trim_cache::remember(source_now, result, mode)
    });
    result
}

/// Trim whitespace from both ends of a string
#[unsafe(no_mangle)]
pub extern "C" fn js_string_trim(s: *const StringHeader) -> *mut StringHeader {
    trim_impl(s, true, true)
}

/// Trim whitespace from start of a string (trimStart/trimLeft)
#[unsafe(no_mangle)]
pub extern "C" fn js_string_trim_start(s: *const StringHeader) -> *mut StringHeader {
    trim_impl(s, true, false)
}

/// Trim whitespace from end of a string (trimEnd/trimRight)
#[unsafe(no_mangle)]
pub extern "C" fn js_string_trim_end(s: *const StringHeader) -> *mut StringHeader {
    trim_impl(s, false, true)
}

/// Unicode case conversion over the raw payload (#6085).
///
/// Whole-string lowercasing handles context-dependent Greek sigma (#10116).
/// Only validated UTF-8 may enter Rust's string iterators: unchecked views
/// could read past an exact-sized payload ending in a truncated lead (#6085).
/// For WTF-8, the bounded decoder builds scalar runs for lowercasing; lone
/// surrogates and undecodable bytes are copied verbatim and end the context.
/// Uppercasing remains context-free, including expansions such as `ß`→`SS`.
fn case_convert(s: *const StringHeader, upper: bool) -> *mut StringHeader {
    if !is_valid_string_ptr(s) {
        return js_string_from_bytes(ptr::null(), 0);
    }
    let bytes = unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) };

    // ASCII fast path (#10090): default-locale ASCII case mapping is
    // context-free and strictly 1-byte-in/1-byte-out, so skip the scalar
    // wtf8_step decode / per-char to_lowercase()/to_uppercase() iterator
    // construction / re-encode loop entirely and let `to_ascii_lowercase`/
    // `to_ascii_uppercase` do a vectorizable byte-table transform instead.
    //
    // Must gate on `bytes.is_ascii()` (a real per-byte scan), NOT the
    // `is_ascii_string(s)` `byte_len == utf16_len` AGGREGATE proxy used
    // elsewhere for O(1) checks: that aggregate can lie for malformed WTF-8,
    // where a stray continuation byte (0 UTF-16 units) and a truncated
    // multi-byte lead (2 units) cancel out to look ASCII while containing
    // non-ASCII bytes (see `split_parts_get_metadata_from_their_own_bytes`).
    // A genuinely all-ASCII input can never carry a lone surrogate, so the
    // result's flags are trivially 0 and its utf16_len == its byte_len.
    if bytes.is_ascii() {
        let out = if upper {
            bytes.to_ascii_uppercase()
        } else {
            bytes.to_ascii_lowercase()
        };
        let len = out.len() as u32;
        return js_string_from_ascii_bytes(out.as_ptr(), len);
    }

    if !upper && let Some(text) = unsafe { header_str_checked(s) } {
        let out = text.to_lowercase();
        return js_string_from_str(&out);
    }

    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut lowercase_run = String::new();
    let mut has_lone_surrogate = false;
    let mut buf = [0u8; 4];
    let mut i = 0usize;
    while i < bytes.len() {
        let (advance, units, cp) = crate::string::wtf8_step(bytes, i);
        let end = (i + advance).min(bytes.len());
        // A sequence is only case-mapped when it decodes to a real scalar value
        // AND the encoder round-trips it (a truncated tail must not be
        // "repaired" into a different character).
        let mapped = if units > 0 && advance == end - i {
            char::from_u32(cp)
        } else {
            None
        };
        match mapped {
            Some(ch) => {
                if upper {
                    for c in ch.to_uppercase() {
                        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                    }
                } else {
                    // Keep the original scalars together so Unicode's Cased
                    // and Case_Ignorable context is available on both sides.
                    lowercase_run.push(ch);
                }
            }
            None => {
                if !lowercase_run.is_empty() {
                    out.extend_from_slice(lowercase_run.to_lowercase().as_bytes());
                    lowercase_run.clear();
                }
                // Lone surrogate / truncated / stray continuation byte: copy the
                // raw bytes so the payload round-trips unchanged.
                if (0xD800..=0xDFFF).contains(&cp) {
                    has_lone_surrogate = true;
                }
                out.extend_from_slice(&bytes[i..end]);
            }
        }
        i = end;
    }
    if !lowercase_run.is_empty() {
        out.extend_from_slice(lowercase_run.to_lowercase().as_bytes());
    }
    if has_lone_surrogate || unsafe { (*s).flags } & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
        return js_string_from_wtf8_bytes(out.as_ptr(), out.len() as u32);
    }
    js_string_from_bytes(out.as_ptr(), out.len() as u32)
}

/// Convert string to lowercase
#[unsafe(no_mangle)]
pub extern "C" fn js_string_to_lower_case(s: *const StringHeader) -> *mut StringHeader {
    case_convert(s, false)
}

/// Convert string to uppercase
#[unsafe(no_mangle)]
pub extern "C" fn js_string_to_upper_case(s: *const StringHeader) -> *mut StringHeader {
    case_convert(s, true)
}

/// Find a substring in `s.toUpperCase()` without allocating that intermediate
/// JS string for ASCII inputs. Used only by scalar replacement of a
/// non-escaping uppercase local.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_to_upper_case_index_of(
    s: *const StringHeader,
    needle: *const StringHeader,
) -> i32 {
    if !is_valid_string_ptr(s) || !is_valid_string_ptr(needle) {
        return -1;
    }
    let needle = string_as_bytes(needle);
    if is_ascii_string(s) {
        if !needle.is_ascii() {
            return -1;
        }
        if needle.is_empty() {
            return 0;
        }
        let bytes = string_as_bytes(s);
        if needle.len() > bytes.len() {
            return -1;
        }
        for start in 0..=bytes.len() - needle.len() {
            if bytes[start..start + needle.len()].iter().zip(needle).all(
                |(&source_byte, &needle_byte)| {
                    let upper = if source_byte.is_ascii_lowercase() {
                        source_byte - (b'a' - b'A')
                    } else {
                        source_byte
                    };
                    upper == needle_byte
                },
            ) {
                return start as i32;
            }
        }
        return -1;
    }

    let source = unsafe { wtf8::Wtf8Str::from_header(s) };
    let upper = wtf8::map_text(source, &mut str::to_uppercase);
    let text = match str::from_utf8(&upper) {
        Ok(text) => wtf8::Wtf8Str::from_str(text),
        Err(_) => wtf8::Wtf8Str::from_wtf8_bytes(&upper),
    };
    wtf8::match_positions(text, needle)
        .next()
        .map_or(-1, |byte_offset| {
            compute_utf16_len_wtf8(&upper[..byte_offset]) as i32
        })
}

/// Find index of substring (-1 if not found)
#[unsafe(no_mangle)]
pub extern "C" fn js_string_index_of(
    haystack: *const StringHeader,
    needle: *const StringHeader,
) -> i32 {
    js_string_index_of_from(haystack, needle, 0)
}

/// [`super::is_ascii_string`] out of line: inlined into the search it costs
/// the search for a word a quarter of its time.
#[inline(never)]
fn is_ascii_text(s: *const StringHeader) -> bool {
    super::is_ascii_string(s)
}

/// Find index of substring starting from a given position (-1 if not found).
/// from_index and return value are in UTF-16 code unit indices (JS semantics).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_index_of_from(
    haystack: *const StringHeader,
    needle: *const StringHeader,
    from_index: i32,
) -> i32 {
    if !is_valid_string_ptr(haystack) || !is_valid_string_ptr(needle) {
        return -1;
    }

    unsafe {
        let start = from_index.max(0).min((*haystack).utf16_len as i32) as usize;
        if (*needle).byte_len == 0 {
            return start as i32;
        }
        // A character past U+007F has fewer code units than bytes, and an ASCII
        // text has none.
        if (*needle).utf16_len != (*needle).byte_len && is_ascii_text(haystack) {
            return -1;
        }
        let Some(h) = header_str_checked(haystack) else {
            return search_utf16(haystack, needle, start, false);
        };
        let Some(n) = header_str_checked(needle) else {
            return search_utf16(haystack, needle, start, false);
        };
        let ascii = (*haystack).utf16_len == (*haystack).byte_len;
        // `base` is the UTF-16 index of `byte_start`.
        let (byte_start, base) = if ascii {
            (start, start)
        } else {
            let at = super::slice_range::boundary_at(haystack, h.as_bytes(), start);
            (at.past_split(h.as_bytes()), start + usize::from(at.low))
        };
        // A one-byte pattern uses the standard library's memchr searcher,
        // avoiding construction of a Two-Way substring searcher per call.
        let found = if n.len() == 1 {
            h[byte_start..].find(n.as_bytes()[0] as char)
        } else {
            h[byte_start..].find(n)
        };
        found.map_or(-1, |offset| {
            if ascii {
                (base + offset) as i32
            } else {
                let skipped = &h[byte_start..byte_start + offset];
                (base + super::slice_range::units_in(skipped)) as i32
            }
        })
    }
}

/// Convert a `position` argument (a NaN-boxed double) into an `i32` start
/// index using JS `ToIntegerOrInfinity` + clamp semantics, as used by
/// `String.prototype.includes(search, position)`:
/// `NaN`/`-Infinity` → 0, `+Infinity` → `i32::MAX` (past the end → no match),
/// otherwise truncate toward zero and saturate into `i32` range. This avoids
/// LLVM `fptosi`'s undefined result on non-finite inputs and matches Node's
/// behavior (`"ababa".includes("a", Infinity) === false`).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_position_to_index(pos_f64: f64) -> i32 {
    pos_f64 as i32
}

// `#[used]` keepalive: `js_string_position_to_index` is reached only from
// generated `.o`, so the auto-optimize whole-program bitcode pass would
// otherwise dead-strip it.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_POSITION_TO_INDEX: extern "C" fn(f64) -> i32 = js_string_position_to_index;

/// Find the last index of a substring (-1 if not found).
/// Returns the UTF-16 code unit offset of the LAST occurrence, or -1 if not found.
/// An empty needle returns the string's UTF-16 length.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_last_index_of(
    haystack: *const StringHeader,
    needle: *const StringHeader,
) -> i32 {
    if !is_valid_string_ptr(haystack) || !is_valid_string_ptr(needle) {
        return -1;
    }
    let len = unsafe { (*haystack).utf16_len } as usize;
    string_last_index_at(haystack, needle, len)
}

fn string_last_index_at(
    haystack: *const StringHeader,
    needle: *const StringHeader,
    pos: usize,
) -> i32 {
    unsafe {
        if (*needle).byte_len == 0 {
            return pos as i32;
        }
        if let (Some(h), Some(n)) = (header_str_checked(haystack), header_str_checked(needle)) {
            let ascii = (*haystack).utf16_len == (*haystack).byte_len;
            // `base` is the UTF-16 index of byte `boundary`, the last
            // permitted match start: one below `pos` when `pos` splits a pair.
            let (boundary, base) = if ascii {
                (pos, pos)
            } else {
                let at = super::slice_range::boundary_at(haystack, h.as_bytes(), pos);
                (at.byte, pos - usize::from(at.low))
            };
            // Include a complete needle beginning at the last permitted start.
            let mut end = (boundary + n.len()).min(h.len());
            while !h.is_char_boundary(end) {
                end -= 1;
            }
            let found = if n.len() == 1 {
                h[..end].rfind(n.as_bytes()[0] as char)
            } else {
                h[..end].rfind(n)
            };
            return found.map_or(-1, |byte| {
                if ascii {
                    byte as i32
                } else {
                    (base - super::slice_range::units_in(&h[byte..boundary])) as i32
                }
            });
        }
    }
    search_utf16(haystack, needle, pos, true)
}

/// WTF-8 surrogate needles match individual UTF-16 units, including a half
/// of an astral scalar. Rust-owned scratch never holds a moving heap borrow.
fn search_utf16(
    haystack: *const StringHeader,
    needle: *const StringHeader,
    pos: usize,
    reverse: bool,
) -> i32 {
    fn units(header: *const StringHeader) -> Vec<u16> {
        let text = unsafe { wtf8::Wtf8Str::from_header(header) };
        let mut units = Vec::new();
        for cp in text.code_points() {
            if cp >= 0x10000 {
                units.push((0xd800 + ((cp - 0x10000) >> 10)) as u16);
                units.push((0xdc00 + ((cp - 0x10000) & 0x3ff)) as u16);
            } else {
                units.push(cp as u16);
            }
        }
        units
    }
    let h = units(haystack);
    let n = units(needle);
    if n.is_empty() {
        return pos.min(h.len()) as i32;
    }
    if n.len() > h.len() {
        return -1;
    }
    if reverse {
        (0..=pos.min(h.len() - n.len()))
            .rev()
            .find(|&i| h[i..].starts_with(&n))
    } else {
        (pos.min(h.len())..=h.len() - n.len()).find(|&i| h[i..].starts_with(&n))
    }
    .map_or(-1, |i| i as i32)
}

/// `String.prototype.lastIndexOf(searchString, position)` (ECMA-262 §22.1.3.9):
/// the highest match-start index `<= position` (UTF-16 units), or -1.
/// `has_pos == 0` means no `position` argument (defaults to +Infinity, i.e.
/// search the whole string) and delegates to the fast `js_string_last_index_of`.
/// `position` is `ToIntegerOrInfinity`-clamped to `[0, length]`; `NaN` → end.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_last_index_of_from(
    haystack: *const StringHeader,
    needle: *const StringHeader,
    position: f64,
    has_pos: i32,
) -> i32 {
    if has_pos == 0 {
        return js_string_last_index_of(haystack, needle);
    }
    if !is_valid_string_ptr(haystack) {
        return -1;
    }
    let hlen16 = unsafe { (*haystack).utf16_len as i64 };
    // ToIntegerOrInfinity(position), clamped to [0, length]. NaN → search end.
    let pos16: i64 = if position.is_nan() || position >= hlen16 as f64 {
        hlen16
    } else if position <= 0.0 {
        0
    } else {
        position as i64
    };
    if !is_valid_string_ptr(needle) || unsafe { (*needle).byte_len } == 0 {
        // Empty needle matches at every position; the answer is min(pos, len).
        return pos16 as i32;
    }
    string_last_index_at(haystack, needle, pos16 as usize)
}
