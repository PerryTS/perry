//! Character-level access: charCodeAt, charAt, codePointAt, fromCharCode,
//! fromCodePoint, at, plus spread-into-array (`toCharArray`).

use super::*;

mod utf16_cursor;
mod utf16_index;
pub use utf16_cursor::{js_string_utf16_unit_at_cursor, js_string_utf16_unit_from_place};
#[cfg(test)]
pub(crate) use utf16_index::test_utf16_index_entries;
pub(crate) use utf16_index::{prune_dead_utf16_indexes, scan_utf16_index_roots_mut};

#[cfg(test)]
mod computed_property_tests;

/// String-method ToNumber, preserving undefined for operation-specific
/// defaults. One shared fast path replaces the emitted guard at every site.
#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn js_string_number_coerce(value: f64) -> f64 {
    let bits = value.to_bits();
    if (bits & 0x7FFF_0000_0000_0000) < 0x7FF9_0000_0000_0000 || bits == crate::value::TAG_UNDEFINED
    {
        value
    } else {
        crate::builtins::js_number_coerce(value)
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_NUMBER_COERCE: extern "C" fn(f64) -> f64 = js_string_number_coerce;

/// JS index coercion for the String character-access methods (#2787).
/// Applies `ToIntegerOrInfinity`: a non-numeric argument is first run through
/// the full `ToNumber` (`js_number_coerce`) so an object index with a custom
/// `valueOf`/`toString` (`"lego".charAt({toString:()=>1})` → `"e"`), a numeric
/// string (`"1"`), a boolean, `null`, etc. coerce per spec — and a `Symbol`
/// index throws `TypeError` (ToNumber(Symbol)). `undefined`/`NaN` map to `0`;
/// finite values truncate toward zero; the result is clamped into `i32` so the
/// integer-index helpers below see a safe value (a far-out-of-range magnitude
/// clamps to a still-OOB index, which the helpers already handle). Codegen
/// routes the raw NaN-boxed index through here instead of `fptosi`, which is
/// undefined behavior on a NaN.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_index_to_i32(index: f64) -> i32 {
    let jsval = crate::value::JSValue::from_bits(index.to_bits());
    // Only a plain double is unconditionally a Number. Legacy class
    // constructor values can share INT32's representation: the full
    // ToNumber entry owns that distinction and user ToPrimitive calls.
    let n = if jsval.is_number() {
        index
    } else {
        crate::builtins::js_number_coerce(index)
    };
    // ToNumber has produced a canonical double. Rust supplies truncation,
    // NaN -> zero and saturation without another boxed-int tag check.
    n as i32
}

/// `end`-argument coercion for `slice`/`substring`. Per ECMA-262 §22.1.3.20 /
/// §22.1.3.24, an `undefined` `end` (whether the arg is omitted or explicitly
/// `undefined`) means "to the end of the string" — `len`, NOT `ToInteger(
/// undefined) === 0`. So `"abc".substring(0, undefined)` is `"abc"`, not `""`.
/// Any other value goes through the ordinary `ToIntegerOrInfinity`.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_end_index_to_i32(value: f64, len: i32) -> i32 {
    if crate::value::JSValue::from_bits(value.to_bits()).is_undefined() {
        return len;
    }
    js_string_index_to_i32(value)
}

/// ToIntegerOrInfinity on an already-coerced Number (or undefined).
/// This entry cannot invoke user code. Rust supplies truncation and saturation.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_number_index_to_i32(index: f64) -> i32 {
    index as i32
}

/// Already-coerced end index; undefined retains the method's default.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_number_end_index_to_i32(value: f64, len: i32) -> i32 {
    if value.to_bits() == crate::value::TAG_UNDEFINED {
        len
    } else {
        js_string_number_index_to_i32(value)
    }
}

// Generated code is the only caller of the end-index twin in some programs.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_NUMBER_INDEX: extern "C" fn(f64) -> i32 = js_string_number_index_to_i32;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_NUMBER_END_INDEX: extern "C" fn(f64, i32) -> i32 = js_string_number_end_index_to_i32;

/// Get character code at index (returns UTF-16 code unit, or NaN if out of bounds).
/// Index is in UTF-16 code units (matches JS spec). For ASCII strings this is
/// equivalent to byte indexing. Non-ASCII strings use a lazy sparse index and
/// cursor, so repeated access does not decode the entire prefix (#10055).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_char_code_at(s: *const StringHeader, index: i32) -> f64 {
    if !is_valid_string_ptr(s) || index < 0 {
        return f64::NAN;
    }

    let u16len = unsafe { (*s).utf16_len } as usize;
    let idx = index as usize;
    if idx >= u16len {
        return f64::NAN;
    }

    // ASCII fast path: byte_len == utf16_len means every byte is one
    // UTF-16 code unit. Direct byte index, no scan, no allocation.
    if is_ascii_string(s) {
        unsafe {
            return *string_data(s).add(idx) as f64;
        }
    }

    // Non-ASCII: bounded WTF-8 walk counting UTF-16 units (#6085). The
    // previous `str_data.chars()` loop decoded through the UTF-8-validity
    // assumption, which over-reads an exact-sized payload ending in a
    // truncated multi-byte lead. Indexing never reads past byte_len.
    match utf16_unit_at(s, idx) {
        Some(unit) => unit as f64,
        None => f64::NAN,
    }
}

/// Bounded lookup of the UTF-16 code unit at `idx` (UTF-16 index) in a
/// non-ASCII string's WTF-8 payload. Never reads past `byte_len` (#6085);
/// truncated tail bytes decode from what is present (missing bytes read as 0),
/// matching `wtf8_step`. Returns `None` when `idx` is past the last decodable
/// unit (an invalid payload's header `utf16_len` can overcount).
fn utf16_unit_at(s: *const StringHeader, idx: usize) -> Option<u16> {
    utf16_index::unit_at(s, idx)
}

/// Byte offset of the code point containing UTF-16 index `idx`, plus whether
/// `idx` is its low surrogate half, resolved through the same cached index.
/// `None` means the caller should fall back to its own walk (short payloads,
/// `idx == 0`, or an index past the last decodable unit).
pub(super) fn utf16_boundary_at(s: *const StringHeader, idx: usize) -> Option<(usize, bool)> {
    utf16_index::boundary_at(s, idx)
}

#[path = "property_get.rs"]
pub(crate) mod property_get;
pub use property_get::js_string_index_get_boxed;
pub(crate) use property_get::string_property_get_canonical;

/// `s[key]` indexed read with ECMAScript CanonicalNumericIndexString semantics
/// (#3987): returns the single-UTF-16-code-unit string at `key` only when `key`
/// is a canonical array index — a non-negative integer (or a numeric string
/// that round-trips, e.g. `"1"`) within `[0, length)`. Every other key returns
/// `undefined`: `NaN`, `Infinity`, negatives, fractions like `1.5`,
/// out-of-range indices, non-canonical strings like `"01"` / `" 1"` / `"1.0"`,
/// and non-numeric keys.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_index_get(s: *const StringHeader, key: f64) -> f64 {
    const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);
    if !is_valid_string_ptr(s) {
        return UNDEFINED;
    }
    // The receiver can be a NON-string heap object: codegen's name-only type
    // heuristics (e.g. `.message`/`.name` → String, the Error-field assumption
    // in type_analysis/strings.rs) route `X.message[k]` here even when the
    // property actually holds an object. The `statuses` npm package does
    // exactly that — `status.message = { 100: "Continue", ... }` is a map
    // stored as a function static, so http-errors' `statuses.message[code]`
    // was char-at-indexed and every lookup returned `undefined`;
    // `toIdentifier(undefined)` then threw at Next.js server BOOT. JS
    // semantics for `obj[k]` on an object are an ordinary property lookup —
    // sniff the GC header and delegate non-string receivers to the
    // polymorphic index-get (which is fully guarded for every receiver kind,
    // and which routes genuine GC_TYPE_STRING receivers back here, so the
    // `!= GC_TYPE_STRING` gate below is also the recursion breaker).
    if let Some(h) = unsafe { crate::value::addr_class::try_read_gc_header(s as usize) }
        && h.obj_type != crate::gc::GC_TYPE_STRING
    {
        return crate::object::js_object_get_index_polymorphic(s as i64, key);
    }
    heap_string_index_get(s, key)
}

/// `s[key]` of a heap string's own characters.
pub(crate) fn heap_string_index_get(s: *const StringHeader, key: f64) -> f64 {
    const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);
    let len = unsafe { (*s).utf16_len } as u64;

    let idx = match canonical_index_of(key) {
        Some(idx) => idx,
        None => return UNDEFINED,
    };

    if idx >= len {
        return UNDEFINED;
    }
    // An ASCII receiver's character is one byte, which is exactly a
    // short-string value: pack it here instead of routing through
    // `js_string_char_at` -> `ascii_char_string`, whose canonical table costs a
    // thread-local lookup and hands back a heap `StringHeader` that the caller
    // immediately NaN-boxes. Same value either way — a short string and a heap
    // string with the same bytes compare equal everywhere (`is_any_string` +
    // `string_bytes` decode both) — and two equal characters now share one bit
    // pattern rather than one pointer.
    if is_ascii_string(s) {
        let byte = unsafe { *string_data(s).add(idx as usize) };
        debug_assert!(byte < 0x80, "utf16_len == byte_len proves one-byte units");
        return f64::from_bits(crate::value::JSValue::short_string_unchecked(&[byte]).bits());
    }
    let ptr = js_string_char_at(s, idx as i32);
    crate::value::js_nanbox_string(ptr as i64)
}

/// The index `s[key]` names, per `CanonicalNumericIndexString`, or `None` when
/// the key is not an index at all (`s.length`, `s["01"]`, a symbol, …) and the
/// caller must continue to the ordinary property lookup.
fn canonical_index_of(key: f64) -> Option<u64> {
    let jsval = crate::value::JSValue::from_bits(key.to_bits());
    if jsval.is_number() {
        // Real double: only a finite, non-negative integer is an array index.
        if !key.is_finite() || key < 0.0 || key.fract() != 0.0 {
            return None;
        }
        // Saturating; an out-of-range magnitude fails the caller's bound check.
        return Some(key as u64);
    }
    if jsval.is_any_string() {
        return crate::builtins::jsvalue_string_content(key)
            .and_then(|k| canonical_string_index(&k));
    }
    None
}

/// `s[i]` on a short-string receiver of pure ASCII: the answer is one of its
/// own packed bytes, so neither the receiver nor the result needs to reach the
/// heap. `None` falls through to the general path, which owns every other case
/// (non-index keys, out-of-range indices, non-ASCII payloads).
fn short_string_index_get(jsval: crate::value::JSValue, key: f64) -> Option<f64> {
    let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let len = jsval.short_string_to_buf(&mut buf);
    let bytes = &buf[..len];
    if !bytes.is_ascii() {
        // A multi-byte payload makes the byte index and the UTF-16 index
        // disagree; the heap path resolves those.
        return None;
    }
    let idx = canonical_index_of(key)?;
    if idx >= len as u64 {
        return None;
    }
    let byte = bytes[idx as usize];
    Some(f64::from_bits(
        crate::value::JSValue::short_string_unchecked(&[byte]).bits(),
    ))
}

/// Parse a property-key string into a canonical array index per
/// `CanonicalNumericIndexString`: the string must equal the exact `ToString` of
/// the resulting non-negative integer, so `"0"`→0 and `"12"`→12 are canonical
/// but `"01"`, `"1.0"`, `"+1"`, `" 1"`, `"1e0"`, and `""` are not. Indices must
/// be below `2^32 - 1` (the array-index ceiling).
fn canonical_string_index(s: &str) -> Option<u64> {
    if s == "0" {
        return Some(0);
    }
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes[0] == b'0' || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = s.parse().ok()?;
    if n >= u32::MAX as u64 {
        return None;
    }
    Some(n)
}

/// Get character at UTF-16 code unit index (returns single-character string).
/// For a BMP character this returns the character itself; for a surrogate half
/// of an astral character this returns the lone surrogate (matching JS behavior).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_char_at(s: *const StringHeader, index: i32) -> *mut StringHeader {
    if !is_valid_string_ptr(s) || index < 0 {
        return js_string_from_bytes(std::ptr::null(), 0);
    }

    let u16len = unsafe { (*s).utf16_len };
    if index as u32 >= u16len {
        return js_string_from_bytes(std::ptr::null(), 0);
    }

    // ASCII fast path: skip utf16_len scan. The result is one of exactly 128
    // possible strings, so it comes from the canonical per-thread table
    // (`ascii_char_string`) instead of being minted: `s[i]` / `charAt` /
    // `[...s]` / every runtime character walk stops allocating. The table's
    // entries are `refcount = 0` (shared, never mutated in place), which is
    // what makes returning the same pointer to every caller sound.
    if is_ascii_string(s) {
        unsafe {
            let data = string_data(s);
            return crate::string::ascii_char_string(*data.add(index as usize));
        }
    }

    // UTF-16 path: walk the raw (WTF-8) bytes counting UTF-16 code units and
    // return the single code unit at `index`. Astral code points split into
    // their surrogate halves, so `"😀"[0]` is the lone high surrogate (length
    // 1) — matching JS UTF-16 indexing (#4793). Walking bytes directly (rather
    // than `str::chars()`) keeps this sound on inputs that already hold lone
    // surrogates, and `wtf8_step` bounds every continuation-byte read so a
    // truncated multi-byte tail can't read past the exact-sized payload (#6085).
    match utf16_unit_at(s, index as usize) {
        Some(unit) => string_from_code_unit(unit),
        None => js_string_from_bytes(std::ptr::null(), 0),
    }
}

/// Split a string into an array of single-character strings.
/// Used by the spread operator: `[..."hello"]` → `["h","e","l","l","o"]`.
/// JS spread iterates by codepoints (not UTF-16 units), so "😀" → ["😀"] (1 element).
/// Returns an ArrayHeader pointer with NaN-boxed STRING_TAG elements.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_to_char_array(s: i64) -> i64 {
    string_to_char_array_with_pre_element_alloc_hook(s, &|| {})
}

fn string_to_char_array_with_pre_element_alloc_hook(s: i64, hook: &impl Fn()) -> i64 {
    let str_ptr = (s as u64 & crate::value::POINTER_MASK) as *const StringHeader;
    if str_ptr.is_null() || !is_valid_string_ptr(str_ptr) {
        return crate::array::js_array_alloc(0) as i64;
    }
    // Bounded WTF-8 walk (#6085): `string_as_str(..).chars()` decodes through
    // std's UTF-8-validity assumption, so a payload whose last sequence is a
    // truncated multi-byte lead (WTF-8 / Buffer / FFI-sourced bytes are not
    // guaranteed well-formed) reads up to 3 bytes past the exact-sized
    // allocation. `wtf8_step` bounds every continuation read; well-formed input
    // yields byte-identical elements.
    //
    // Copy the payload out of the moving heap before the first allocation
    // (#9983). `js_string_from_bytes` allocates its result before copying its
    // input, so merely rooting `str_ptr` would not keep a borrowed slice of its
    // payload valid while that call collects and relocates the source string.
    let bytes = unsafe {
        slice::from_raw_parts(string_data(str_ptr), (*str_ptr).byte_len as usize).to_vec()
    };
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let (advance, _, _) = crate::string::wtf8_step(&bytes, i);
        let end = (i + advance).min(bytes.len());
        spans.push((i, end));
        i = end;
    }
    // The result array is live across every per-character allocation below,
    // any of which can run a moving minor: keep it in a runtime handle and
    // take its current head from `across_mut` after each allocation
    // (docs/src/internals/gc-rooting-invariant.md).
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(spans.len() as u32));
    for (i, &(start, end)) in spans.iter().enumerate() {
        let seq = &bytes[start..end];
        let (ch_ptr, arr_ptr) = arr.across_mut::<crate::array::ArrayHeader, _>(|| {
            hook();
            js_string_from_bytes(seq.as_ptr(), seq.len() as u32)
        });
        let nanboxed =
            f64::from_bits(crate::value::STRING_TAG | (ch_ptr as u64 & crate::value::POINTER_MASK));
        // No allocation between the element allocation and this store: store
        // and record the slot on the current head as one barriered operation.
        unsafe { crate::array::note_array_slot(arr_ptr, i, nanboxed.to_bits()) };
    }
    arr.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| arr as i64)
}

#[cfg(test)]
pub(crate) fn test_string_to_char_array_with_pre_element_alloc_hook(s: i64, hook: fn()) -> i64 {
    string_to_char_array_with_pre_element_alloc_hook(s, &hook)
}

/// JS `ToUint16` for `String.fromCharCode` (#2788): a non-finite value
/// (`NaN`/`±Inf`) maps to `0`; otherwise truncate toward zero and reduce
/// modulo 2^16 into `[0, 65535]`. `rem_euclid` keeps the result non-negative,
/// so `-1` wraps to `65535` and `0x1F600` wraps to `0xF600`.
fn to_uint16(code: f64) -> u16 {
    if !code.is_finite() {
        return 0;
    }
    code.trunc().rem_euclid(65536.0) as u16
}

/// `String.fromCharCode` per-argument coercion (ECMA-262 §22.1.2.1):
/// `nextCU = ToUint16(next)`, where `ToUint16` first applies the abstract
/// `ToNumber`. A bare numeric value short-circuits; everything else is run
/// through the full `ToNumber` so a boxed `new Boolean(true)` / a `{ valueOf }`
/// object coerce (→ 1 / their numeric value) instead of mapping to `0`, and a
/// `BigInt` or `Symbol` throws.
fn fromcharcode_arg_to_uint16(code: f64) -> u16 {
    let jv = crate::value::JSValue::from_bits(code.to_bits());
    let n = if jv.is_number() {
        code
    } else {
        crate::builtins::js_number_coerce(code)
    };
    to_uint16(n)
}

/// Generic 3-byte WTF-8 encoding of a single BMP code point / lone surrogate
/// (`0x800..=0xFFFF`). For a lone surrogate (`0xD800..=0xDFFF`) this is the
/// same byte layout the UTF-8 encoder would produce if surrogates were scalar
/// values, which is exactly the WTF-8 representation Perry round-trips.
#[inline]
pub(crate) fn encode_3byte_wtf8(unit: u16) -> [u8; 3] {
    [
        0xE0 | (unit >> 12) as u8,
        0x80 | ((unit >> 6) & 0x3F) as u8,
        0x80 | (unit & 0x3F) as u8,
    ]
}

/// The UTF-16 code units of a string value, copied out of the heap; none for
/// any other value.
pub(crate) fn code_units(value: f64) -> Vec<u16> {
    super::with_string_value_bytes(value, |bytes| {
        let mut units = Vec::with_capacity(bytes.len());
        if bytes.is_ascii() {
            units.extend(bytes.iter().map(|&byte| u16::from(byte)));
            return units;
        }
        let mut at = 0;
        while at < bytes.len() {
            let (advance, count, point) = crate::string::wtf8_step(bytes, at);
            match count {
                0 => {}
                1 => units.push(point as u16),
                _ => {
                    let point = point.wrapping_sub(0x1_0000);
                    units.push(0xD800 | ((point >> 10) & 0x3FF) as u16);
                    units.push(0xDC00 | (point & 0x3FF) as u16);
                }
            }
            at += advance;
        }
        units
    })
    .unwrap_or_default()
}

/// The string of the one code unit `unit` as a value, as `s[i]` gives it. An
/// ASCII unit does not allocate.
pub(crate) fn code_unit_value(unit: u16) -> f64 {
    match u8::try_from(unit) {
        Ok(byte) if byte.is_ascii() => {
            f64::from_bits(crate::value::JSValue::short_string_unchecked(&[byte]).bits())
        }
        _ => crate::value::js_nanbox_string(string_from_code_unit(unit) as i64),
    }
}

/// Build a fresh string holding exactly one UTF-16 code unit. Lone surrogates
/// (`0xD800..=0xDFFF`) are encoded as WTF-8 and the result is flagged
/// `HAS_LONE_SURROGATES` (so `isWellFormed()` / `JSON.stringify` see them);
/// every other unit is ordinary UTF-8. This is the round-tripping replacement
/// for the old `char::from_u32(..).unwrap_or('\u{FFFD}')` lossy path.
pub(crate) fn string_from_code_unit(unit: u16) -> *mut StringHeader {
    if unit < 0x80 {
        // Canonical table (see `ascii_char_string`): a one-ASCII-character
        // string has 128 possible contents and is never mutated in place.
        return crate::string::ascii_char_string(unit as u8);
    }
    if (0xD800..=0xDFFF).contains(&unit) {
        let buf = encode_3byte_wtf8(unit);
        return js_string_from_bytes_known_utf16(
            buf.as_ptr(),
            3,
            1,
            STRING_FLAG_WTF8_VALIDATED | STRING_FLAG_HAS_LONE_SURROGATES,
        );
    }
    // BMP, non-surrogate → a valid Unicode scalar value.
    let ch = unsafe { char::from_u32_unchecked(unit as u32) };
    let mut buf = [0u8; 4];
    let encoded = ch.encode_utf8(&mut buf);
    js_string_from_bytes_known_utf16(
        encoded.as_ptr(),
        encoded.len() as u32,
        1,
        STRING_FLAG_WTF8_VALIDATED,
    )
}

/// Append the WTF-8/UTF-8 bytes of one UTF-16 code unit to `out`, returning
/// `true` if a lone surrogate was appended (so the caller knows to use the
/// WTF-8 string-construction path that sets `HAS_LONE_SURROGATES`).
#[inline]
pub(super) fn push_code_unit_wtf8(out: &mut Vec<u8>, unit: u16) -> bool {
    if unit < 0x80 {
        out.push(unit as u8);
        false
    } else if (0xD800..=0xDFFF).contains(&unit) {
        out.extend_from_slice(&encode_3byte_wtf8(unit));
        true
    } else {
        let ch = unsafe { char::from_u32_unchecked(unit as u32) };
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        false
    }
}

/// Append the WTF-8/UTF-8 bytes of one (range-validated) code point to `out`,
/// for `String.fromCodePoint`. A BMP surrogate code point is emitted as a lone
/// surrogate (returns `true`); astral code points encode as ordinary UTF-8.
#[inline]
fn push_code_point_wtf8(out: &mut Vec<u8>, cp: u32) -> bool {
    if cp <= 0xFFFF {
        push_code_unit_wtf8(out, cp as u16)
    } else {
        let ch = unsafe { char::from_u32_unchecked(cp) };
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        false
    }
}

/// Encode a sequence of code points / UTF-16 code units as canonical WTF-8.
/// A high surrogate immediately followed by a low surrogate is combined into
/// its astral code point and emitted as ordinary 4-byte UTF-8 (so
/// `String.fromCharCode(0xD83D, 0xDE00)` is the emoji, with `codePointAt(0)`
/// = 0x1F600). Only a *genuinely lone* surrogate stays as a 3-byte WTF-8
/// sequence. Returns the bytes and whether any lone surrogate was emitted
/// (so the caller can pick the flag-setting construction path). (#4793)
fn encode_code_points_wtf8(cps: &[u32]) -> (Vec<u8>, bool) {
    let mut out: Vec<u8> = Vec::with_capacity(cps.len());
    let mut has_lone_surrogate = false;
    let mut i = 0;
    while i < cps.len() {
        let cp = cps[i];
        if (0xD800..=0xDBFF).contains(&cp)
            && i + 1 < cps.len()
            && (0xDC00..=0xDFFF).contains(&cps[i + 1])
        {
            let astral = 0x10000 + ((cp - 0xD800) << 10) + (cps[i + 1] - 0xDC00);
            let ch = unsafe { char::from_u32_unchecked(astral) };
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
            i += 2;
            continue;
        }
        has_lone_surrogate |= push_code_point_wtf8(&mut out, cp);
        i += 1;
    }
    (out, has_lone_surrogate)
}

/// Create a string from a character code (String.fromCharCode).
/// The argument is coerced with `ToUint16` (#2788), so out-of-range and
/// negative values wrap modulo 65536 rather than returning `""`. Codegen
/// passes the raw NaN-boxed `f64` (not `fptosi`, which is UB on a NaN).
/// Lone surrogates (`0xD800..=0xDFFF`) round-trip via WTF-8 (#4793).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_from_char_code(code: f64) -> *mut StringHeader {
    let unit = fromcharcode_arg_to_uint16(code);
    string_from_code_unit(unit)
}

/// Create a string from a spread/apply argument source:
/// `String.fromCharCode(...arrayLike)` / `String.fromCharCode.apply(_, bytes)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_from_char_code_array(value: f64) -> *mut StringHeader {
    // `.apply(_, undefined | null)` passes no arguments (CreateListFromArrayLike).
    let jsv = crate::value::JSValue::from_bits(value.to_bits());
    if jsv.is_null() || jsv.is_undefined() {
        return js_string_from_bytes(std::ptr::null(), 0);
    }
    let arr = crate::object::js_array_like_to_array(value);
    if arr.is_null() {
        return js_string_from_bytes(std::ptr::null(), 0);
    }

    let len = crate::array::js_array_length(arr) as usize;
    if len == 0 {
        return js_string_from_bytes(std::ptr::null(), 0);
    }

    // An element's ToNumber can run user code that collects and moves the
    // array: read every element through the handle.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(arr);
    let mut cps: Vec<u32> = Vec::with_capacity(len);
    for i in 0..len {
        let code = arr.with_const_ptr(|a| crate::array::js_array_get_f64(a, i as u32));
        cps.push(fromcharcode_arg_to_uint16(code) as u32);
    }
    string_from_code_points(&cps)
}

/// Throw `RangeError: Invalid code point <n>` for `String.fromCodePoint`,
/// matching Node's message. Rust's `f64` Display drops the trailing `.0` for
/// integer-valued floats (`1114112.0` -> "1114112") and keeps fractional
/// digits (`3.14` -> "3.14"), so it matches JS number formatting here.
fn throw_invalid_code_point(code: f64) -> ! {
    let msg = format!("Invalid code point {}", code);
    let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg_str))
}

/// `String.fromCodePoint` per-argument step (ECMA-262 22.1.2.2): `ToNumber`,
/// then `RangeError` unless the number is an integer in `0..=0x10FFFF`. A
/// bare Number skips the conversion; anything else (a numeric string, a
/// boolean, `{ valueOf }`) converts first, and a BigInt or Symbol throws.
fn code_point_arg_to_u32(code: f64) -> u32 {
    let code = if crate::value::JSValue::from_bits(code.to_bits()).is_number() {
        code
    } else {
        crate::builtins::js_number_coerce(code)
    };
    if !code.is_finite() || code.fract() != 0.0 || code < 0.0 || code > 0x10FFFF as f64 {
        throw_invalid_code_point(code);
    }
    code as u32
}

/// Create a string from a Unicode code point (String.fromCodePoint).
/// Supports the full Unicode range (0..=0x10FFFF), unlike fromCharCode
/// (0..=0xFFFF). Per spec (#2788), a negative, non-integer, or `> 0x10FFFF`
/// argument throws `RangeError`. Codegen passes the raw NaN-boxed `f64` so the
/// non-integer/non-finite cases are observable (a prior `fptosi` truncated
/// `3.14` to `3` and silently produced a character).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_from_code_point(code: f64) -> *mut StringHeader {
    let cp = code_point_arg_to_u32(code);
    // A surrogate code point (`0xD800..=0xDFFF`) is a valid `fromCodePoint`
    // argument but not a Rust `char`; `string_from_code_unit` round-trips it
    // through WTF-8 instead of substituting U+FFFD (#4793). Astral code points
    // (`> 0xFFFF`) are ordinary scalar values.
    if cp <= 0xFFFF {
        return string_from_code_unit(cp as u16);
    }
    let ch = unsafe { char::from_u32_unchecked(cp) };
    let mut buf = [0u8; 4];
    let encoded = ch.encode_utf8(&mut buf);
    js_string_from_bytes_known_utf16(
        encoded.as_ptr(),
        encoded.len() as u32,
        2,
        STRING_FLAG_WTF8_VALIDATED,
    )
}

/// `String.fromCodePoint(...codePoints)` — variadic form. Builds a string from
/// an array-like of code points, validating each (RangeError on a non-integer /
/// negative / > 0x10FFFF value) per ECMAScript. A lone surrogate emits U+FFFD
/// (WTF-8 categorical gap), matching `js_string_from_code_point`. Used by the
/// reified `String.fromCodePoint` constructor static so value reads / spread
/// calls work. (#4627)
pub fn js_string_from_code_point_array(value: f64) -> *mut StringHeader {
    // `.apply(_, undefined | null)` passes no arguments (CreateListFromArrayLike).
    let jsv = crate::value::JSValue::from_bits(value.to_bits());
    if jsv.is_null() || jsv.is_undefined() {
        return js_string_from_bytes(std::ptr::null(), 0);
    }
    let arr = crate::object::js_array_like_to_array(value);
    if arr.is_null() {
        return js_string_from_bytes(std::ptr::null(), 0);
    }
    let len = crate::array::js_array_length(arr) as usize;
    // Each element is converted, then checked, in order (ECMA-262 22.1.2.2):
    // its ToNumber can run user code that collects and moves the array, so
    // every element is read through the handle.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(arr);
    let mut cps: Vec<u32> = Vec::with_capacity(len);
    for i in 0..len {
        let code = arr.with_const_ptr(|a| crate::array::js_array_get_f64(a, i as u32));
        cps.push(code_point_arg_to_u32(code));
    }
    string_from_code_points(&cps)
}

/// The string of the code points `cps` (WTF-8, lone surrogates flagged).
fn string_from_code_points(cps: &[u32]) -> *mut StringHeader {
    let (out, has_lone_surrogate) = encode_code_points_wtf8(cps);
    let units = cps.iter().map(|&cp| if cp > 0xffff { 2 } else { 1 }).sum();
    let flags = STRING_FLAG_WTF8_VALIDATED
        | if has_lone_surrogate {
            STRING_FLAG_HAS_LONE_SURROGATES
        } else {
            0
        };
    js_string_from_bytes_known_utf16(out.as_ptr(), out.len() as u32, units, flags)
}

/// `String.fromCharCode(...units)` over the call's own argument values (a
/// native-arguments body). Number units convert without running code; any
/// other may run `valueOf` and collect, so then the values are rooted first
/// and each is read from its handle in order.
pub(crate) fn js_string_from_char_code_values(args: &[f64]) -> *mut StringHeader {
    let mut cps: Vec<u32> = Vec::with_capacity(args.len());
    if args
        .iter()
        .all(|value| crate::value::JSValue::from_bits(value.to_bits()).is_number())
    {
        cps.extend(args.iter().map(|&value| u32::from(to_uint16(value))));
    } else {
        let scope = crate::gc::RuntimeHandleScope::new();
        let roots = scope.root_nanbox_f64_slice(args);
        cps.extend(
            roots
                .iter()
                .map(|root| u32::from(fromcharcode_arg_to_uint16(root.get_nanbox_f64()))),
        );
    }
    string_from_code_points(&cps)
}

/// `String.fromCodePoint(...points)` over the call's own argument values (a
/// native-arguments body). Nothing runs code or collects before the result
/// string is allocated from the collected code points.
pub(crate) fn js_string_from_code_point_values(args: &[f64]) -> *mut StringHeader {
    let mut cps: Vec<u32> = Vec::with_capacity(args.len());
    for &code in args {
        if !code.is_finite() || code.fract() != 0.0 || code < 0.0 || code > 0x10FFFF as f64 {
            throw_invalid_code_point(code);
        }
        cps.push(code as u32);
    }
    string_from_code_points(&cps)
}

/// String.prototype.at(index) — supports negative indices.
/// Returns NaN-boxed single-char string, or NaN-boxed undefined if out of bounds.
/// Index is in UTF-16 code units (matches JS spec).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_at(s: *const StringHeader, index: i32) -> f64 {
    if !is_valid_string_ptr(s) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // #6085: the old `string_as_str(s).encode_utf16().collect()` materialized
    // every code unit through std's UTF-8-validity assumption, reading past an
    // exact-sized payload whose last sequence is a truncated multi-byte lead.
    // The header's `utf16_len` already IS the code-unit count (it is computed
    // by the WTF-8-aware `compute_utf16_len` at construction), so resolve the
    // negative index against it and fetch the single unit with the bounded walk.
    let len = unsafe { (*s).utf16_len } as i32;
    let resolved = if index < 0 { len + index } else { index };
    if resolved < 0 || resolved >= len {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // #2948: `at()` is UTF-16 *code-unit* based, exactly like `charAt`/`[i]` —
    // NOT code-point based like `codePointAt`. For an astral char stored as a
    // surrogate pair, each index returns the lone surrogate code unit (Node:
    // `"😀".at(0).charCodeAt(0) === 0xd83d`), it does NOT decode the pair.
    let unit = if is_ascii_string(s) {
        unsafe { *string_data(s).add(resolved as usize) as u16 }
    } else {
        match utf16_unit_at(s, resolved as usize) {
            Some(u) => u,
            None => return f64::from_bits(crate::value::TAG_UNDEFINED),
        }
    };
    // Use charAt's WTF-8 builder: a surrogate half is a valid JS code unit
    // even though it is not a Rust char.
    let ptr = string_from_code_unit(unit);
    crate::value::js_nanbox_string(ptr as i64)
}

/// String.prototype.codePointAt(index) — returns the Unicode code point at the given
/// UTF-16 code unit position, or NaN-boxed undefined if out of bounds.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_code_point_at(s: *const StringHeader, index: i32) -> f64 {
    if !is_valid_string_ptr(s) || index < 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let u16len = unsafe { (*s).utf16_len } as usize;
    let idx = index as usize;
    if idx >= u16len {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }

    // ASCII fast path — identical to charCodeAt's.
    if is_ascii_string(s) {
        unsafe {
            return *string_data(s).add(idx) as f64;
        }
    }

    // Non-ASCII: go through the same lazy sparse index + cursor `charCodeAt`
    // uses (#10055/#10067). Walking the WTF-8 payload from byte 0 on every call would make a
    // sequential scan over a string holding even one non-ASCII character O(n^2) (#10656).
    //
    // No bespoke decoding is needed: `codePointAt` is *defined* on code units,
    // so the spec algorithm is two indexed reads. `unit_at` keeps the bounded
    // WTF-8 stepping that #6085 needs, so the truncated-payload guarantee is
    // preserved — a missing continuation byte still decodes from what is
    // present rather than over-reading.
    let first = match utf16_unit_at(s, idx) {
        Some(unit) => unit,
        None => return f64::from_bits(crate::value::TAG_UNDEFINED),
    };
    // A lone/low surrogate, a BMP code point, or a leading surrogate with
    // nothing after it: the unit is the answer.
    if !is_leading_surrogate(first) || idx + 1 >= u16len {
        return first as f64;
    }
    match utf16_unit_at(s, idx + 1) {
        Some(second) if is_trailing_surrogate(second) => {
            let high = (first as u32 - 0xD800) << 10;
            let low = second as u32 - 0xDC00;
            (0x10000 + high + low) as f64
        }
        // Unpaired leading surrogate — per spec the code unit itself.
        _ => first as f64,
    }
}

#[inline]
fn is_leading_surrogate(unit: u16) -> bool {
    (0xD800..0xDC00).contains(&unit)
}

#[inline]
fn is_trailing_surrogate(unit: u16) -> bool {
    (0xDC00..0xE000).contains(&unit)
}
