//! String concatenation: pairwise, fused with NaN-boxed value, and n-way chain.

use super::intern::{
    INTERN_MAX_BYTE_LEN, concat_content_matches, fnv1a_concat, intern_slot, with_intern_table,
};
use super::*;

/// SSO-aware string concatenation: takes both operands as NaN-boxed f64
/// values, returns the result as an SSO `f64` when total ≤
/// `SHORT_STRING_MAX_LEN` (zero heap alloc), or as a heap `STRING_TAG`-
/// boxed pointer otherwise.
///
/// This is the engine-style fast path for `s + t` in code where both
/// operands are statically-typed strings. The previous lowering had
/// codegen `unbox_str_handle` each operand (which materialises SSO →
/// heap, defeating the whole SSO win), call `js_string_concat`
/// (heap-only), then re-NaN-box the result. For ABC451D's recursive
/// `before + after` (1.4M concats with 1-9 byte operands, all SSO), that
/// was 3 heap allocations per concat. The new path keeps SSO inline
/// throughout — for the common case where both operands AND the
/// result fit SSO (≤ 5 bytes total), there's literally zero heap
/// allocation. Result is returned NaN-boxed so callers don't need a
/// follow-up wrap.
/// Canonicalize a freshly-built concatenation result for WTF-8: a lone high
/// surrogate immediately followed by a lone low surrogate (which can newly
/// arise when two surrogate-bearing strings are joined, e.g.
/// `String.fromCharCode(0xD83D) + String.fromCharCode(0xDE00)` or
/// `"\uD83D" + "\uDE00"`) must be stored as the astral code point's 4-byte
/// UTF-8, so `codePointAt` / console output match JS. Each surrogate is a
/// 3-byte WTF-8 sequence: high = `ED A0..AF 80..BF`, low = `ED B0..BF 80..BF`.
///
/// Cheap-gated by the caller on `STRING_FLAG_HAS_LONE_SURROGATES`: ordinary
/// (ASCII / valid-UTF-8) concatenations never reach here. When no adjacent
/// pair exists (a genuinely lone surrogate), the input pointer is returned
/// unchanged; only an actual merge allocates a new string. `utf16_len` is
/// unaffected (a pair and its astral form are both 2 code units). (#4793)
pub(crate) fn canonicalize_surrogate_pairs(ptr: *mut StringHeader) -> *mut StringHeader {
    if !is_valid_string_ptr(ptr) {
        return ptr;
    }
    let (blen, u16len, flags) = unsafe { ((*ptr).byte_len, (*ptr).utf16_len, (*ptr).flags) };
    if flags & STRING_FLAG_HAS_LONE_SURROGATES == 0 || blen < 6 {
        return ptr;
    }
    let bytes = unsafe { std::slice::from_raw_parts(string_data(ptr), blen as usize) };

    // First pass: is there any adjacent high→low surrogate pair? Avoid all
    // allocation for the common single-lone-surrogate result.
    let is_high = |s: &[u8]| s[0] == 0xED && (0xA0..=0xAF).contains(&s[1]);
    let is_low = |s: &[u8]| s[0] == 0xED && (0xB0..=0xBF).contains(&s[1]);
    let mut has_pair = false;
    let mut i = 0usize;
    while i + 6 <= bytes.len() {
        if is_high(&bytes[i..]) && is_low(&bytes[i + 3..]) {
            has_pair = true;
            break;
        }
        i += 1;
    }
    if !has_pair {
        return ptr;
    }

    // Second pass: rebuild, merging each high→low pair into 4-byte UTF-8 and
    // tracking whether any surrogate remains lone (to keep the flag accurate).
    let mut out: Vec<u8> = Vec::with_capacity(blen as usize);
    let mut still_has_lone = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let rem = &bytes[i..];
        if rem.len() >= 3 && rem[0] == 0xED && (0xA0..=0xBF).contains(&rem[1]) {
            // A surrogate sequence. Try to pair a high with a following low.
            if is_high(rem) && rem.len() >= 6 && is_low(&rem[3..]) {
                let hi = ((rem[0] as u32 & 0x0F) << 12)
                    | ((rem[1] as u32 & 0x3F) << 6)
                    | (rem[2] as u32 & 0x3F);
                let lo = ((rem[3] as u32 & 0x0F) << 12)
                    | ((rem[4] as u32 & 0x3F) << 6)
                    | (rem[5] as u32 & 0x3F);
                let astral = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                let ch = unsafe { char::from_u32_unchecked(astral) };
                let mut buf = [0u8; 4];
                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                i += 6;
                continue;
            }
            // Lone surrogate — copy verbatim, remember the flag stays set.
            still_has_lone = true;
            out.extend_from_slice(&rem[..3]);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }

    let new_flags = (flags & STRING_FLAG_WTF8_VALIDATED)
        | if still_has_lone {
            STRING_FLAG_HAS_LONE_SURROGATES
        } else {
            0
        };
    js_string_from_bytes_known_utf16(out.as_ptr(), out.len() as u32, u16len, new_flags)
}

/// True when the `len` bytes at `data` are all ASCII (`< 0x80`), or the slice
/// is empty/null. Used to decide whether a concat result may be stored inline
/// through the concat helpers' ASCII SSO fast path. `<[u8]>::is_ascii`
/// inspects the bytes word-at-a-time and is total over arbitrary byte
/// strings — the only sound way to answer this for a Perry heap-string
/// payload, which is not guaranteed valid UTF-8 (see
/// [`str_bytes_ascii_from_jsvalue`](super::str_bytes_ascii_from_jsvalue)'s
/// doc for why the header's `utf16_len == byte_len` cannot stand in for it).
#[inline]
fn bytes_all_ascii(data: *const u8, len: u32) -> bool {
    if data.is_null() || len == 0 {
        return true;
    }
    unsafe { std::slice::from_raw_parts(data, len as usize) }.is_ascii()
}

/// `ptr::copy_nonoverlapping` with a byte loop for short payloads: the libc
/// `memmove`/`memcpy` PLT call costs more than the copy itself for the
/// digit-and-slug-sized strings the concat hot paths assemble (a 3-byte
/// prefix + 3 digits was paying two `_platform_memmove` calls per op, ~24%
/// of the `"id-" + i` loop in `sample`). 16 is past every SSO/digit shape
/// while keeping the loop trivially unrollable.
///
/// # Safety
/// Same contract as `ptr::copy_nonoverlapping`: both regions valid for
/// `len` bytes, non-overlapping.
#[inline(always)]
pub(crate) unsafe fn copy_bytes_small(src: *const u8, dst: *mut u8, len: usize) {
    // Overlapping-window chunk copies, NOT a byte loop: LLVM's loop-idiom
    // pass recognises a plain byte loop and emits the very `memcpy` call
    // this helper exists to avoid (verified in `sample`: the loop version
    // still showed `_platform_memmove`). Each arm reads/writes two windows
    // that both lie inside `[0, len)`, so nothing outside the regions is
    // touched even when the windows overlap each other.
    if len >= 16 {
        ptr::copy_nonoverlapping(src, dst, len);
    } else if len >= 8 {
        let head = src.cast::<u64>().read_unaligned();
        let tail = src.add(len - 8).cast::<u64>().read_unaligned();
        dst.cast::<u64>().write_unaligned(head);
        dst.add(len - 8).cast::<u64>().write_unaligned(tail);
    } else if len >= 4 {
        let head = src.cast::<u32>().read_unaligned();
        let tail = src.add(len - 4).cast::<u32>().read_unaligned();
        // GC_STORE_AUDIT(POINTER_FREE): all unaligned arms copy raw UTF-8
        // payload bytes, never traced slots.
        dst.cast::<u32>().write_unaligned(head);
        dst.add(len - 4).cast::<u32>().write_unaligned(tail);
    } else if len >= 2 {
        let head = src.cast::<u16>().read_unaligned();
        let tail = src.add(len - 2).cast::<u16>().read_unaligned();
        dst.cast::<u16>().write_unaligned(head);
        dst.add(len - 2).cast::<u16>().write_unaligned(tail);
    } else if len == 1 {
        // GC_STORE_AUDIT(POINTER_FREE): string payload BYTES, not JSValues —
        // this helper copies UTF-8 into freshly allocated storage, so no slot
        // here can hold a heap edge and no barrier applies. The wider arms
        // above do the same copy through `write_unaligned`.
        *dst = *src;
    }
}

/// A payload view plus the metadata its producer already proved. `owner` is
/// only used to root/reload the view if the open nursery block cannot serve it.
#[derive(Clone, Copy)]
struct ConcatPart {
    data: *const u8,
    len: u32,
    ascii: bool,
    units: u32,
    flags: u32,
    owner: *const StringHeader,
}

impl ConcatPart {
    fn ascii(data: *const u8, len: u32) -> Self {
        Self {
            data,
            len,
            ascii: true,
            units: len,
            flags: STRING_FLAG_WTF8_VALIDATED,
            owner: ptr::null(),
        }
    }
}

#[inline]
fn concat_string_part(
    value: f64,
    scratch: &mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Option<ConcatPart> {
    let bits = value.to_bits();
    let owner = (bits & crate::value::POINTER_MASK) as *const StringHeader;
    if crate::value::is_heap_string_bits(bits) && !owner.is_null() {
        let h = unsafe { &*owner };
        // The header proves what the scan of the general arm would find.
        if h.flags & STRING_FLAG_WTF8_VALIDATED != 0 {
            return Some(ConcatPart {
                data: string_data(owner),
                len: h.byte_len,
                ascii: h.utf16_len == h.byte_len,
                units: h.utf16_len,
                flags: h.flags,
                owner,
            });
        }
    }
    let (data, len, ascii) = crate::value::flat_str_bytes_ascii(value, scratch)?;
    if crate::value::is_heap_string_bits(bits) && !owner.is_null() {
        return Some(unsafe {
            ConcatPart {
                data,
                len,
                ascii,
                units: (*owner).utf16_len,
                flags: (*owner).flags,
                owner,
            }
        });
    }
    let (units, flags) = if ascii {
        (len, STRING_FLAG_WTF8_VALIDATED)
    } else {
        raw_string_metadata(data, len)
    };
    Some(ConcatPart {
        data,
        len,
        ascii,
        units,
        flags,
        owner: ptr::null(),
    })
}

crate::cteval!(pure);
/// SSO-aware pairwise `a + b` for two operands the codegen believes are
/// strings. Both operands arrive NaN-boxed so an SSO operand stays inline, and
/// the result is NaN-boxed too — SSO when the total fits five ASCII bytes, a
/// heap `StringHeader` otherwise.
///
/// **A non-string operand is delegated, not treated as empty.** Perry does not
/// validate declared types at runtime, so "the codegen believes these are
/// strings" is a claim about an annotation, not about the bits. This function
/// used to `unwrap_or((null, 0))` such an operand, which silently rendered
/// `"ab" + 42` as `"ab"`; the codegen then had to route every possibly-lying
/// operand around it (see the `dother`/`cold` arms of the self-append lowering
/// in `lower_string_concat.rs`, whose comment says exactly that). Handing the
/// pair to [`js_dynamic_string_or_number_add`] instead gives a lie the full
/// spec answer — `ToPrimitive`, string concat when either side really is a
/// string, numeric add when neither is — so a static string proof is now a
/// PERFORMANCE claim that cannot change a program's output.
///
/// [`js_dynamic_string_or_number_add`]: crate::value::js_dynamic_string_or_number_add
#[unsafe(no_mangle)]
pub extern "C" fn js_string_concat_box(l_value: f64, r_value: f64) -> f64 {
    // Two short ASCII strings whose join fits inline: built from the bits,
    // the same value the general path would build (see `short_pair`). The
    // general path sits behind a call so this arm pays none of its frame.
    if super::short_pair::short_pairs_enabled() {
        if let Some(joined) = super::short_pair::concat_short_pair(l_value, r_value) {
            return joined;
        }
    }
    if let Some(joined) = super::growing::switched_append(l_value, r_value) {
        return joined;
    }
    if crate::value::is_growing_string_bits(l_value.to_bits()) {
        return concat_to_growing(l_value, r_value);
    }
    concat_box_general(l_value, r_value)
}

/// The append after the third long one in a row. Out of line and last, so the
/// ordinary concat keeps no value over the call.
#[inline(never)]
fn start_growing(l_value: f64, r_value: f64) -> f64 {
    // No answer took the count away, so this does not come back here.
    super::growing::append_long(l_value, r_value)
        .unwrap_or_else(|| concat_box_general(l_value, r_value))
}

/// The general pairwise concat of [`js_string_concat_box`]: any operand pair,
/// including the annotation-lie arm.
#[inline(never)]
fn concat_box_general(l_value: f64, r_value: f64) -> f64 {
    use super::growing::STRING_APPENDS;
    let mut scratch_l = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let mut scratch_r = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // A PLAIN-F64 small-integer operand next to a string operand is the
    // template-literal hot shape (`` `id-${i}` ``): itoa it into a stack
    // buffer and flow it through the same SSO/heap assembly the two-string
    // case uses, instead of handing the pair to the full dynamic `+` (whose
    // ToPrimitive round trip and `format!` formatting were the template
    // path's entire overhead). Only exact spec-identical cases are taken:
    // an integral value in 0..=999_999_999 prints identically under itoa
    // and `Number::toString`; anything else — fractional, negative, huge,
    // NaN-boxed — keeps the dynamic arm. One side must still be a REAL
    // string, so the annotation-lie semantics of the dynamic arm are
    // unchanged for number+number.
    // Digits from `fast_itoa_u32` are always ASCII (`'0'..='9'`, no sign — the
    // admission range below is non-negative), so this arm's third tuple
    // element is a constant `true`, never a scan.
    #[inline]
    fn itoa_operand(bits_value: f64, buf: &mut [u8; 32]) -> Option<ConcatPart> {
        // Ordered finite bounds reject every NaN-boxed non-number too.
        if (0.0..=999_999_999.0).contains(&bits_value) && (bits_value as u32) as f64 == bits_value {
            let len = fast_itoa_u32(bits_value as u32, buf);
            Some(ConcatPart::ascii(buf.as_ptr(), len as u32))
        } else {
            None
        }
    }
    let l_str = concat_string_part(l_value, &mut scratch_l);
    let r_str = concat_string_part(r_value, &mut scratch_r);
    if let (Some(l), Some(r)) = (l_str, r_str) {
        if l.flags & STRING_APPENDS == STRING_APPENDS {
            return start_growing(l_value, r_value);
        }
        // Two real strings: straight to assembly, no number buffer touched
        // (the itoa scratch below would cost this path a 32-byte memset).
        return concat_byte_parts(l, r);
    }
    // Exactly one side can be a string here, so a single itoa buffer serves
    // both mixed arms; it must outlive the call since `concat_byte_parts`
    // reads through the raw pointer.
    let mut num_buf = [0u8; 32];
    match (l_str, r_str) {
        // At a full count the text of the number must start the buffer: the
        // call at the end comes back with it.
        (Some(l), None) if l.flags & STRING_APPENDS != STRING_APPENDS => {
            if let Some(r) = itoa_operand(r_value, &mut num_buf) {
                return concat_byte_parts(l, r);
            }
        }
        (None, Some(r)) => {
            if let Some(l) = itoa_operand(l_value, &mut num_buf) {
                return concat_byte_parts(l, r);
            }
        }
        _ => {}
    }
    let flat = crate::value::flat_string_value(r_value);
    if flat.to_bits() != r_value.to_bits() {
        return concat_box_general(l_value, flat);
    }
    // `concat_string_part` returns `None` for the non-string values and for a
    // growing string, so every remaining pair — number+number included — is
    // the annotation-lie arm and nothing else.
    unsafe { crate::value::js_dynamic_string_or_number_add(l_value, r_value) }
}

/// [`concat_box_general`] for a growing left side.
#[inline(never)]
fn concat_to_growing(l_value: f64, r_value: f64) -> f64 {
    if !crate::value::is_string_bits(r_value.to_bits()) {
        // Comes back with the text of `r_value`.
        return unsafe { crate::value::js_dynamic_string_or_number_add(l_value, r_value) };
    }
    if let Some(joined) = super::growing::append_long(l_value, r_value) {
        return joined;
    }
    if crate::string::with_string_value_bytes(r_value, |r| r.is_empty()) == Some(true) {
        return l_value;
    }
    concat_box_general(crate::value::flat_string_value(l_value), r_value)
}

/// Memo for short ASCII concat results (`"field_" + j`, `"row" + i`, slug and
/// id building — the shape that dominates computed property keys).
///
/// A result of 6..=`CONCAT_MEMO_MAX_BYTES` bytes is past SSO's 5-byte ceiling,
/// so today every one of them heap-allocates. In a build-then-key loop that is
/// pure garbage: measured on `bench_object_property`, 200k such allocations per
/// run, whose only consumer is the property-key lookup that reads their bytes
/// and drops them. They cost a young collection, and that collection costs far
/// more than the allocations themselves (a scavenge copying 248 KB takes ~7 ms,
/// most of it fixed per-collection work).
///
/// Returning the SAME string object for equal bytes is unobservable: JS strings
/// are primitives, `===` compares by value, and a concat result is born
/// `refcount = 0` (shared), which is exactly the marker that forbids the
/// in-place `+=` append — so a memo hit can never be mutated under its other
/// holders. That the results are already shared is what makes this sound
/// without any new discipline at the call sites.
///
/// Bounded and evicting on collision, so it can never grow: entries are strong
/// GC roots (`scan_concat_memo_roots_mut`) rather than pinned, so an evicted
/// string becomes collectable immediately. Pinning would have made a long
/// program's distinct short concats accumulate forever — a memory-parity
/// regression traded for wall time, which is the wrong trade
/// (`memory-parity-directive`).
const CONCAT_MEMO_SIZE: usize = 512;
pub(super) const CONCAT_MEMO_MAX_BYTES: u32 = 12;

// Candidates per governor window.
const MEMO_WINDOW: u32 = 4096;
// Earn the probe: at least half a window's candidates must hit.
//
// This was `2` (a 25% floor) — chosen as a plausible fraction, never measured
// against the probe's own cost. A differential instruction-count probe
// (`"abcdefgN" + "xJJ"`, N ∈ 8, JJ ∈ 0..79 — 640 distinct 11-byte results
// against the memo's 512 slots, vs an 8-distinct 10-byte set that hits
// ~100%) against the SAME binary with the governor's decision forced ON/OFF
// via a temporary env knob (since removed) put the break-even — the hit rate
// at which the memo's probe cost equals its allocation savings — at:
//
//   before F0/F1/F2 (double ASCII scan + stack-buffer memo probe): ~69-72%
//   after F0/F1 + F2's UNSOUND positive header-ASCII path (since reverted,
//     see `str_bytes_ascii_from_jsvalue`'s doc):                   ~54%
//   after F0/F1 + F2 corrected to a sound header-negative-filter
//     -then-scan (current code):                                  ~50.6%
//
// (`cost / (cost + save)`, reading `cost` off the low-hit-rate workload and
// `save` off the ~100%-hit one — both relative to the same memo-off
// baseline, which the `long73` memo-ineligible control confirmed was flat
// across the forced on/off runs, so the two workloads' allocation-path costs
// are comparable). The break-even barely moved between the unsound and
// sound versions of F2, because this governor times the MEMO PROBE itself
// (hash/lookup/admit, F1's concern) — not the ASCII determination that
// gates whether `concat_byte_parts` reaches the probe at all, which F2
// changed. `1` (a 50% floor) was already the closest power-of-two to the
// unsound path's ~54%, and it is still the closest power-of-two to the
// sound path's ~50.6% — no change from the F2 fix.
const MEMO_MIN_HIT_SHIFT: u32 = 1;
// A hostile workload ends up probing one window in 2^8 rather than one in two.
const MEMO_MAX_BACKOFF: u32 = 8;

const GOV_ENABLED: u64 = 1 << 63;
const GOV_HIT_SHIFT: u32 = 32;
const GOV_COUNT_MASK: u64 = 0xFFFF_FFFF;

// `per_test_global!`: the governor tests reset it, drive exactly one window of
// probes and assert on the verdict, so with process-wide counters any other
// test's concatenations moved the window mid-test. Outside a test build these
// are the plain statics.
per_test_global! {
    static MEMO_GOV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1 << 63);
    static MEMO_SKIP_WINDOWS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static MEMO_BACKOFF: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
}

/// Count this candidate and report whether the memo path is worth walking.
/// Closes a window every `MEMO_WINDOW` candidates.
#[inline]
pub(super) fn concat_memo_should_probe() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let v = MEMO_GOV.load(Relaxed);
    let count = (v & GOV_COUNT_MASK) + 1;
    if count < MEMO_WINDOW as u64 {
        MEMO_GOV.store((v & !GOV_COUNT_MASK) | count, Relaxed);
        return v & GOV_ENABLED != 0;
    }
    let hits = (v >> GOV_HIT_SHIFT) & 0x7FFF_FFFF;
    let now_enabled = if v & GOV_ENABLED != 0 {
        if (hits << MEMO_MIN_HIT_SHIFT) >= count {
            MEMO_BACKOFF.store(0, Relaxed);
            true
        } else {
            let b = (MEMO_BACKOFF.load(Relaxed) + 1).min(MEMO_MAX_BACKOFF);
            MEMO_BACKOFF.store(b, Relaxed);
            MEMO_SKIP_WINDOWS.store(1u32 << b, Relaxed);
            false
        }
    } else {
        // Serving out a backoff; expire it into a probation window so a
        // workload that turns hot later is still picked up.
        let left = MEMO_SKIP_WINDOWS.load(Relaxed).saturating_sub(1);
        MEMO_SKIP_WINDOWS.store(left, Relaxed);
        left == 0
    };
    MEMO_GOV.store(if now_enabled { GOV_ENABLED } else { 0 }, Relaxed);
    now_enabled
}

#[inline]
pub(super) fn concat_memo_note_hit() {
    MEMO_GOV.fetch_add(1u64 << GOV_HIT_SHIFT, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn test_reset_memo_governor() {
    use std::sync::atomic::Ordering::Relaxed;
    MEMO_GOV.store(GOV_ENABLED, Relaxed);
    MEMO_SKIP_WINDOWS.store(0, Relaxed);
    MEMO_BACKOFF.store(0, Relaxed);
    CONCAT_MEMO_TAGS.with(|t| unsafe { (*t.get()).fill(0) });
}

#[cfg(test)]
pub(crate) fn test_memo_enabled() -> bool {
    MEMO_GOV.load(std::sync::atomic::Ordering::Relaxed) & GOV_ENABLED != 0
}

#[cfg(test)]
pub(crate) fn test_memo_window() -> u32 {
    MEMO_WINDOW
}

#[cfg(test)]
pub(crate) fn test_memo_should_probe() -> bool {
    concat_memo_should_probe()
}

#[cfg(test)]
pub(crate) fn test_memo_note_hit() {
    concat_memo_note_hit();
}

// Admission doorkeeper (#9391). A result must be observed TWICE before it
// earns a memo entry.
//
// Without this the memo is a net loss on exactly the workload it looks most
// applicable to. `bench_gc_pressure` builds `"item_" + i` half a million
// times with every result distinct: the memo missed 100% of the time, yet
// inserted on every miss — keeping up to 512 strings alive as strong GC
// roots, promoting garbage that should have died young, and adding a root
// scan per collection, all for zero hits. Measured 18 ms with the memo
// against 12 ms without.
//
// A one-byte hash tag per slot fixes it by construction rather than by
// governor: a never-repeated key writes its tag and leaves, so it never costs
// an allocation or a root, while a reused key matches its own tag on the
// second occurrence and is admitted then. No windows, no hit-rate counters,
// and no disabled state that can get stuck off. The tags are plain bytes —
// never addresses — so they are invisible to the collector.
//
// A tag collision between two distinct keys only admits one of them a little
// early; the entry itself is still content-compared on lookup, so admission
// can never produce a wrong string.
crate::perry_thread_local! {
    static CONCAT_MEMO_TAGS: std::cell::UnsafeCell<[u8; CONCAT_MEMO_SIZE]> =
        const { std::cell::UnsafeCell::new([0u8; CONCAT_MEMO_SIZE]) };
}

/// Returns true when this result has been seen before and may be admitted.
/// Otherwise records it and declines, so the first sighting costs nothing but
/// a byte.
#[inline]
pub(super) fn concat_memo_admit(slot: usize, tag: u8) -> bool {
    CONCAT_MEMO_TAGS.with(|t| unsafe {
        let slot_tag = &mut (*t.get())[slot];
        if *slot_tag == tag {
            true
        } else {
            *slot_tag = tag;
            false
        }
    })
}

crate::perry_thread_local! {
    static CONCAT_MEMO: std::cell::UnsafeCell<[*mut StringHeader; CONCAT_MEMO_SIZE]> =
        const { std::cell::UnsafeCell::new([std::ptr::null_mut(); CONCAT_MEMO_SIZE]) };
}

/// FNV-1a over concatenated content `a ++ b`, without materialising the
/// concatenation. FNV-1a is a streaming hash — folding in `a`'s bytes then
/// `b`'s bytes is bit-identical to folding in `(a ++ b)`'s bytes — so a
/// two-operand walk needs no scratch buffer at all. This is the memo's
/// analogue of the intern table's `fnv1a_concat`, over raw byte slices
/// instead of `StringHeader` pointers (the memo's operands may be an SSO
/// scratch view, not a heap header).
#[inline]
fn concat_memo_hash_parts(a: &[u8], b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in a {
        h ^= byte as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    for &byte in b {
        h ^= byte as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

/// Slot and admission tag from one hash walk over `a ++ b`. The tag is a
/// different slice of the same digest, so two keys sharing a slot rarely
/// share a tag.
#[inline]
fn concat_memo_slot_and_tag_parts(a: &[u8], b: &[u8]) -> (usize, u8) {
    let h = concat_memo_hash_parts(a, b);
    // FNV-1a avalanches poorly in its high bits, so slicing a tag straight out
    // of `h >> 32` gave two distinct keys the same tag about half the time —
    // measured 256,516 admissions in 501,000 probes where ~1/128 was intended,
    // which defeats the doorkeeper entirely. A splitmix64 finalizer first.
    let mut z = h;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (
        (z as usize) & (CONCAT_MEMO_SIZE - 1),
        // Never 0: that is the "no key seen here yet" sentinel.
        (((z >> 40) as u8) | 1),
    )
}

/// A cached string whose content is exactly `a ++ b`, or null. The compare is
/// done in the same two parts, against the cached entry's payload — no
/// scratch buffer, and a hash collision is a miss, never a wrong answer.
#[inline]
fn concat_memo_lookup_parts(slot: usize, a: &[u8], b: &[u8]) -> *mut StringHeader {
    let cached = CONCAT_MEMO.with(|c| unsafe { (*c.get())[slot] });
    if cached.is_null() {
        return std::ptr::null_mut();
    }
    unsafe {
        if (*cached).byte_len as usize != a.len() + b.len() {
            return std::ptr::null_mut();
        }
        let data = crate::string::string_data(cached);
        if !a.is_empty() && std::slice::from_raw_parts(data, a.len()) != a {
            return std::ptr::null_mut();
        }
        if !b.is_empty() && std::slice::from_raw_parts(data.add(a.len()), b.len()) != b {
            return std::ptr::null_mut();
        }
    }
    cached
}

/// Single-slice callers (the `"prefix" + i` arm in
/// [`js_string_concat_value`], which already has its two pieces contiguous
/// in a scratch buffer by the time it probes) go through the two-slice
/// primitives with an empty second operand — one hash/lookup definition,
/// not two.
#[inline]
pub(super) fn concat_memo_slot_and_tag(bytes: &[u8]) -> (usize, u8) {
    concat_memo_slot_and_tag_parts(bytes, &[])
}

#[inline]
pub(super) fn concat_memo_lookup(slot: usize, bytes: &[u8]) -> *mut StringHeader {
    concat_memo_lookup_parts(slot, bytes, &[])
}

#[inline]
pub(super) fn concat_memo_insert(slot: usize, ptr: *mut StringHeader) {
    CONCAT_MEMO.with(|c| unsafe {
        // GC_STORE_AUDIT(ROOT): CONCAT_MEMO is scanned by scan_concat_memo_roots_mut.
        crate::gc::runtime_store_root_raw_mut_ptr_slot(&raw mut (*c.get())[slot], ptr);
    });
}

/// GC root scanner for [`CONCAT_MEMO`]. Same contract as the small-int cache:
/// the entries are strong roots, so evacuation rewrites them rather than
/// leaving the memo holding freed strings.
pub fn scan_concat_memo_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CONCAT_MEMO.with(|c| unsafe {
        for slot in (*c.get()).iter_mut() {
            let mut addr = *slot as usize;
            if visitor.visit_tagged_usize_slot(&mut addr, crate::value::STRING_TAG) {
                *slot = addr as *mut StringHeader;
            }
        }
    });
}

pub fn scan_concat_memo_roots(mark: &mut dyn FnMut(f64)) {
    let mut visitor = crate::gc::RuntimeRootVisitor::for_copy(mark);
    scan_concat_memo_roots_mut(&mut visitor);
}

#[cfg(test)]
pub(crate) fn test_clear_concat_memo() {
    CONCAT_MEMO.with(|c| unsafe {
        for slot in (*c.get()).iter_mut() {
            // GC_STORE_AUDIT(ROOT): test cleanup clears CONCAT_MEMO roots.
            crate::gc::runtime_store_root_raw_mut_ptr_slot(&raw mut *slot, std::ptr::null_mut());
        }
    });
}

/// Byte view over a `(ptr, len)` operand, empty for a null/zero-length one.
/// `slice::from_raw_parts` requires a non-null, aligned pointer even at
/// length 0, so the null check must come first.
///
/// # Safety
/// `ptr` must be valid for `len` bytes when non-null.
#[inline(always)]
unsafe fn operand_byte_slice<'a>(ptr: *const u8, len: u32) -> &'a [u8] {
    if ptr.is_null() || len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(ptr, len as usize)
    }
}

/// Shared tail of [`js_string_concat_box`]: assemble two raw byte slices
/// (each a real string's payload or an itoa'd integer) into an SSO immediate
/// when the total fits five ASCII bytes, a heap `StringHeader` otherwise.
///
/// The third tuple element is whether that operand is pure ASCII, computed
/// once by the caller — see
/// [`str_bytes_ascii_from_jsvalue`](super::str_bytes_ascii_from_jsvalue) for
/// how (a sound header-filter-then-scan for a heap string, a plain scan for
/// an SSO one, or a constant `true` for an itoa'd operand). Taking it as a
/// precomputed bit here, instead of re-deriving it with a fresh byte scan, is
/// F0: this function used to scan both operands for ASCII-ness twice (once
/// via `bytes_all_ascii` up front, again via `l_slice.is_ascii() &&
/// r_slice.is_ascii()` on the heap path below with `both_ascii` sitting
/// unused in scope) — one real scan per operand now, not two.
#[inline(always)]
fn concat_byte_parts(mut l: ConcatPart, mut r: ConcatPart) -> f64 {
    let total_blen = l.len + r.len;
    let both_ascii = l.ascii && r.ascii;

    // SSO fast path — assemble the result inline when it fits (≤ 5
    // bytes). Pure bit arithmetic, no heap touch.
    if both_ascii && total_blen as usize <= crate::value::SHORT_STRING_MAX_LEN {
        unsafe {
            let mut payload: u64 = 0;
            for i in 0..l.len as usize {
                payload |= (*l.data.add(i) as u64) << (i * 8);
            }
            for i in 0..r.len as usize {
                payload |= (*r.data.add(i) as u64) << ((l.len as usize + i) * 8);
            }
            let len_bits = (total_blen as u64) << crate::value::SHORT_STRING_LEN_SHIFT;
            return f64::from_bits(crate::value::SHORT_STRING_TAG | len_bits | payload);
        }
    }

    // Byte views over both operands — used by the memo probe below and by
    // the heap path's copy (and, on the non-ASCII arm only, its UTF-16/flags
    // walk). Built once and shared, rather than re-derived per use.
    let l_slice: &[u8] = unsafe { operand_byte_slice(l.data, l.len) };
    let r_slice: &[u8] = unsafe { operand_byte_slice(r.data, r.len) };

    // Memo probe, ahead of the allocation: hash and look up `l_slice ++
    // r_slice` directly (F1 — no stack buffer to materialise the
    // concatenation just to ask about it; FNV-1a is a streaming hash and the
    // compare runs in the same two parts against the cached entry). Restricted
    // to short ASCII results, so `flags`/`utf16_len` are trivially
    // `0`/`total_blen` and the surrogate canonicalization below is a no-op —
    // the cached string is bit-identical to what the heap path would have
    // built.
    let memoizable =
        both_ascii && total_blen <= CONCAT_MEMO_MAX_BYTES && concat_memo_should_probe();
    let mut memo_slot = 0usize;
    let mut memo_admitted = false;
    if memoizable {
        let (slot, tag) = concat_memo_slot_and_tag_parts(l_slice, r_slice);
        memo_slot = slot;
        let hit = concat_memo_lookup_parts(memo_slot, l_slice, r_slice);
        if !hit.is_null() {
            concat_memo_note_hit();
            return f64::from_bits(crate::value::JSValue::string_ptr(hit).bits());
        }
        // Same admission rule as the `"prefix" + i` arm: a first sighting
        // costs a tag byte, never a rooted string. See `concat_memo_admit`.
        memo_admitted = concat_memo_admit(memo_slot, tag);
    }

    // Heap path — allocate a StringHeader and memcpy. Decode both
    // operands' byte slices via `str_bytes_ascii_from_jsvalue` (already done
    // above) and write directly into the new header's payload region.
    // An over-long result throws before any storage is reserved.
    super::check_string_length(l.units as usize + r.units as usize);
    let (ptr, data_ptr) = match string_storage_alloc_no_collect(total_blen) {
        Some(storage) => storage,
        None => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let left = scope.root_string_ptr(l.owner);
            let right = scope.root_string_ptr(r.owner);
            let (storage, left_now) =
                left.across_const::<StringHeader, _>(|| string_storage_alloc(total_blen));
            if !l.owner.is_null() {
                l.data = string_data(left_now);
            }
            if !r.owner.is_null() {
                r.data = right.with_const_ptr::<StringHeader, _>(|right| string_data(right));
            }
            storage
        }
    };
    unsafe {
        let utf16_len = l.units + r.units;
        let flags = combine_string_flags(l.flags, r.flags);

        init_string_header(ptr, utf16_len, total_blen, total_blen, 0, flags);
        // A length test inside the arm of the long copies: short strings pay none.
        if l.len >= 16 {
            if l.len as usize >= perry_abi::GROWING_STRING_MIN_BYTES {
                (*ptr).flags |= super::growing::next_append(l.flags);
            }
            ptr::copy_nonoverlapping(l.data, data_ptr, l.len as usize);
        } else if l.len != 0 {
            copy_bytes_small(l.data, data_ptr, l.len as usize);
        }
        if r.len != 0 {
            copy_bytes_small(r.data, data_ptr.add(l.len as usize), r.len as usize);
        }
        // Merge any surrogate pair newly formed across the join boundary
        // (no-op unless the result carries the lone-surrogate flag).
        let ptr = super::concat_boundary::canonicalize_concat_boundary(ptr, l.len);
        if memoizable && memo_admitted {
            // Publish only after the header and payload are fully written:
            // the memo is a GC root, so a half-built entry would be traced.
            concat_memo_insert(memo_slot, ptr);
        }
        // NaN-box as STRING_TAG.
        f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
    }
}

/// Concatenate two strings
///
/// v0.5.78x perf: consolidate the eight is_valid_string_ptr checks into
/// two (one per input) and read all per-input fields in a single unsafe
/// block. The compiler should CSE the calls but visible source-level
/// duplication makes the codegen path harder to follow and adds a
/// real per-call cost on hot paths (1M concats / 24 ms = 24 ns each).
#[unsafe(no_mangle)]
pub extern "C" fn js_string_concat(
    a: *const StringHeader,
    b: *const StringHeader,
) -> *mut StringHeader {
    if crate::hot_diag::enum_on() {
        crate::hot_diag::enum_with(|d| d.concat_calls += 1);
    }
    // Snapshot all validity-gated reads from `a` in one pass. For invalid
    // pointers this stays at the zero-defaults so the rest of the function
    // sees a "behaves like an empty string" view.
    let a_valid = is_valid_string_ptr(a);
    let b_valid = is_valid_string_ptr(b);
    let (blen_a, u16len_a, flags_a) = if a_valid {
        unsafe { ((*a).byte_len, (*a).utf16_len, (*a).flags) }
    } else {
        (0, 0, STRING_FLAG_WTF8_VALIDATED)
    };
    let (blen_b, u16len_b, flags_b) = if b_valid {
        unsafe { ((*b).byte_len, (*b).utf16_len, (*b).flags) }
    } else {
        (0, 0, STRING_FLAG_WTF8_VALIDATED)
    };
    let total_blen = blen_a + blen_b;

    // Intern fast path: if result is short enough, check the intern table
    // before allocating. Repeated property-name concatenations like
    // "field_" + j return the existing interned pointer — zero allocation.
    if total_blen > 0 && total_blen <= INTERN_MAX_BYTE_LEN {
        unsafe {
            let hash = fnv1a_concat(a, blen_a, b, blen_b);
            let slot = intern_slot(hash);
            let hit = with_intern_table(|table| {
                let entry = &(*table)[slot];
                if entry.string_ptr != 0 && entry.hash == hash {
                    let existing = entry.string_ptr as *const StringHeader;
                    if is_valid_string_ptr(existing)
                        && (*existing).byte_len == total_blen
                        && concat_content_matches(a, blen_a, b, blen_b, existing)
                    {
                        return Some(existing);
                    }
                }
                None
            });
            if let Some(existing) = hit {
                return existing as *mut StringHeader;
            }
        }
    }

    super::check_string_length(u16len_a as usize + u16len_b as usize);
    let (ptr, data_ptr, a, b) = match string_storage_alloc_no_collect(total_blen) {
        Some((ptr, data)) => (ptr, data, a, b),
        None => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let left = scope.root_string_ptr(a);
            let right = scope.root_string_ptr(b);
            let ((ptr, data), a) =
                left.across_const::<StringHeader, _>(|| string_storage_alloc(total_blen));
            (ptr, data, a, right.with_const_ptr::<StringHeader, _>(|b| b))
        }
    };

    unsafe {
        init_string_header(
            ptr,
            u16len_a + u16len_b,
            total_blen,
            total_blen,
            0,
            combine_string_flags(flags_a, flags_b),
        );

        if a_valid && blen_a > 0 {
            ptr::copy_nonoverlapping(string_data(a), data_ptr, blen_a as usize);
        }
        if b_valid && blen_b > 0 {
            ptr::copy_nonoverlapping(
                string_data(b),
                data_ptr.add(blen_a as usize),
                blen_b as usize,
            );
        }

        super::concat_boundary::canonicalize_concat_boundary(ptr, blen_a)
    }
}

/// Fused string + NaN-boxed value concatenation (issue #58).
///
/// `"item_" + i` currently requires two gc_malloc calls:
///   1. `js_jsvalue_to_string(i)` → intermediate StringHeader
///   2. `js_string_concat(prefix, intermediate)` → result StringHeader
///
/// This function collapses both into a single allocation when the value
/// is a number (the common case for `"str" + i` patterns in loops).
/// For non-number values, it falls back to add_operand_to_string + concat.
///
/// The number formatting uses `itoa` for integers and a stack buffer for
/// `format!`, eliminating the Rust heap allocation from `format!()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_concat_value(
    prefix: *const StringHeader,
    value: f64,
) -> *mut StringHeader {
    // #6655: `prefix` is a raw movable heap pointer held across GC-capable
    // operations — an allocation on the fast path below, and
    // `add_operand_to_string(value)` (an arbitrary user `valueOf`) on the
    // slow path. The scope setup + `root_string_ptr` costs ~7% of the `"id-" + i` loop, and the
    // NUMBER arm only needs it when its allocation cannot use the already-open
    // nursery block: `string_storage_alloc_no_collect`'s `Some` contract is
    // "nothing on the heap moved", which keeps every raw read of `prefix`
    // valid with no root at all. So each arm roots for itself: the number arm
    // only in its block-boundary fallback, the user-`toString` arm always.
    let prefix_blen = if is_valid_string_ptr(prefix) {
        unsafe { (*prefix).byte_len }
    } else {
        0
    };
    let prefix_u16 = if is_valid_string_ptr(prefix) {
        unsafe { (*prefix).utf16_len }
    } else {
        0
    };

    // Use the value model's numeric classification for every IEEE f64,
    // including negatives and NaN payloads; format into the result directly.
    let bits = value.to_bits();
    let is_number = crate::value::JSValue::from_bits(bits).is_number();

    if is_number {
        // Format the number into a stack buffer
        let mut num_buf = [0u8; 32]; // max f64 string is ~24 chars
        let num_len = format_number_into(value, &mut num_buf);

        return concat_formatted_number(prefix, &num_buf, num_len, prefix_blen, prefix_u16);
    }

    // Slow path: non-number value — fall back to add_operand_to_string + js_string_concat.
    // `add_operand_to_string` can run a user `valueOf` and collect, so root
    // `prefix` across it and reload from the handle afterwards (#6655).
    let scope = crate::gc::RuntimeHandleScope::new();
    let prefix_handle = scope.root_string_ptr(prefix);
    let value_str = add_operand_to_string(value);
    prefix_handle.with_const_ptr::<StringHeader, _>(|prefix| js_string_concat(prefix, value_str))
}

/// The text of the operand of `+` whose other operand is a string:
/// `ToString(ToPrimitive(value))`, so an object answers with its `valueOf`
/// before its `toString`, and a Symbol throws a `TypeError`.
#[inline(always)]
pub(super) fn add_operand_to_string(value: f64) -> *mut StringHeader {
    // ToPrimitive returns a primitive as it is. A Symbol is a reference here.
    if crate::value::is_reference_bits(value.to_bits()) {
        return reference_operand_to_string(value);
    }
    crate::value::js_jsvalue_to_string(value)
}

/// [`add_operand_to_string`] of an object or a Symbol.
#[cold]
#[inline(never)]
fn reference_operand_to_string(value: f64) -> *mut StringHeader {
    let primitive = unsafe { crate::value::js_to_primitive_default_for_add(value) };
    unsafe { crate::value::js_add_throw_if_symbol(primitive) };
    crate::value::js_jsvalue_to_string(primitive)
}

/// Build the heap result from digits already formatted by the caller. The
/// inline-result admission must not discard these digits and format again on
/// a capacity miss. Prefix metadata and the ordinary rooted allocation path
/// are shared with `js_string_concat_value`.
fn concat_formatted_number(
    prefix: *const StringHeader,
    num_buf: &[u8; 32],
    num_len: usize,
    prefix_blen: u32,
    prefix_u16: u32,
) -> *mut StringHeader {
    // Single allocation for prefix + number string. `Some` from the
    // no-collect allocator means the open nursery block served it and
    // nothing moved — `prefix` stays valid raw. `None` (block boundary,
    // large size, free-list latch) takes the original rooted path:
    // `string_storage_alloc` → `arena_alloc_gc` can collect and evacuate,
    // so the incoming `prefix` may have moved — re-read it from its
    // handle before touching the header or copying the payload (#6655).
    let total_blen = prefix_blen as usize + num_len;

    // Memo probe, ahead of the allocation. This is the `"prefix" + i`
    // shape (computed property keys, id building) and it is where the
    // allocations actually come from: `js_string_concat_value_box`'s SSO
    // arm handles results up to 5 bytes, so everything longer lands here
    // and heap-allocates. Restricted to a plain ASCII prefix so the cached
    // string is bit-identical to what the block below would build
    // (flags == 0, utf16_len == byte_len).
    //
    // `prefix_u16 == prefix_blen` is NOT the runtime's ASCII predicate —
    // it is necessary but not sufficient: a truncated multi-byte lead
    // byte can make a non-ASCII `prefix` coincide on `utf16_len ==
    // byte_len` too (see `str_bytes_ascii_from_jsvalue`'s doc in
    // `string/mod.rs`, and `string/compare.rs`'s `utf16_cmp_bytes` doc,
    // for the exact mechanism and a concrete payload). It DOES soundly
    // rule out non-ASCII when the lengths differ, so it stays first in
    // the chain as a free short-circuit — but when it's true, the
    // `bytes_all_ascii` scan below is still required, not redundant
    // with it.
    let memoizable = total_blen <= CONCAT_MEMO_MAX_BYTES as usize
        && is_valid_string_ptr(prefix)
        && prefix_u16 == prefix_blen
        && unsafe { (*prefix).flags & !STRING_FLAG_WTF8_VALIDATED == 0 }
        && bytes_all_ascii(string_data(prefix), prefix_blen)
        && concat_memo_should_probe();
    let mut memo_buf = [0u8; CONCAT_MEMO_MAX_BYTES as usize];
    let mut memo_slot = 0usize;
    let mut memo_admitted = false;
    if memoizable {
        unsafe {
            if prefix_blen > 0 {
                copy_bytes_small(
                    string_data(prefix),
                    memo_buf.as_mut_ptr(),
                    prefix_blen as usize,
                );
            }
            copy_bytes_small(
                num_buf.as_ptr(),
                memo_buf.as_mut_ptr().add(prefix_blen as usize),
                num_len,
            );
        }
        let bytes = &memo_buf[..total_blen];
        let (slot, tag) = concat_memo_slot_and_tag(bytes);
        memo_slot = slot;
        let hit = concat_memo_lookup(memo_slot, bytes);
        if !hit.is_null() {
            concat_memo_note_hit();
            return hit;
        }
        // Missed: admit only a result we have seen before, so a stream of
        // never-repeated keys costs a tag byte instead of a rooted string.
        memo_admitted = concat_memo_admit(memo_slot, tag);
    }

    super::check_string_length(prefix_u16 as usize + num_len);
    let (ptr, data_ptr, prefix) =
        match crate::string::string_storage_alloc_no_collect(total_blen as u32) {
            Some((ptr, data_ptr)) => (ptr, data_ptr, prefix),
            None => {
                let scope = crate::gc::RuntimeHandleScope::new();
                let prefix_handle = scope.root_string_ptr(prefix);
                let ((ptr, data_ptr), prefix) = prefix_handle
                    .across_const::<StringHeader, _>(|| string_storage_alloc(total_blen as u32));
                (ptr, data_ptr, prefix)
            }
        };

    unsafe {
        // Both prefix and number digits are ASCII, so utf16_len == byte_len for the number part
        let flags = if is_valid_string_ptr(prefix) {
            (*prefix).flags
        } else {
            0
        };
        init_string_header(
            ptr,
            prefix_u16 + num_len as u32,
            total_blen as u32,
            total_blen as u32,
            0,
            flags,
        );

        if is_valid_string_ptr(prefix) && prefix_blen > 0 {
            copy_bytes_small(string_data(prefix), data_ptr, prefix_blen as usize);
        }
        copy_bytes_small(
            num_buf.as_ptr(),
            data_ptr.add(prefix_blen as usize),
            num_len,
        );
    }

    if memoizable && memo_admitted {
        // Publish only after header and payload are written: the memo is a
        // GC root, so a half-built entry would be traced.
        concat_memo_insert(memo_slot, ptr);
    }
    ptr
}

/// NaN-box-returning twin of [`js_string_concat_value`]: SSO immediate when
/// the result fits (≤ 5 ASCII bytes), heap `STRING_TAG` box otherwise.
///
/// The SSO arm matters twice over. It removes the per-iteration allocation
/// from the `"k" + i` computed-key pattern — but more importantly it makes
/// the result's BITS content-stable: `"k" + 42` yields the identical f64
/// every evaluation. Every key-keyed cache downstream (the dynamic-key
/// write IC's ways, the megamorphic write stub, read plans) compares key
/// VALUE bits, so a heap pointer minted fresh per iteration can never hit —
/// which is exactly what the stub-cache counters showed (600k inserts,
/// 1.19M probes, 0 hits, 99% `way_key_neq`). ASCII-only for the same
/// `utf16_len` soundness reason as `js_string_concat_box`'s SSO arm.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_concat_value_box(prefix: *const StringHeader, value: f64) -> f64 {
    super::growing::switched(concat_value_box(prefix, value))
}

#[inline(always)]
fn concat_value_box(prefix: *const StringHeader, value: f64) -> f64 {
    // Ordered integer bounds reject NaN-boxed values and avoid validating a
    // prefix when the number cannot fit the formatter's SSO range.
    if (-9_999.0..=99_999.0).contains(&value)
        && is_valid_string_ptr(prefix)
        && unsafe { (*prefix).byte_len } == 0
    {
        if let Some(sso) = crate::string::small_integer_sso_bits(value) {
            return f64::from_bits(sso);
        }
    }
    // The range test plus the `as u32` round trip replace `fract() == 0.0`,
    // which on the baseline x86-64 target is a libm `trunc` call (#10762). NaN
    // fails the range test, and the range test runs first, so the cast only
    // ever sees a value it can represent.
    // The exact u32 formatter serves both inline results and the existing
    // heap fallback, which reuses these digits. Admit its full integer domain
    // rather than sending larger results through a second general formatter.
    if (0.0..=u32::MAX as f64).contains(&value)
        && (value as u32) as f64 == value
        && is_valid_string_ptr(prefix)
    {
        let prefix_blen = unsafe { (*prefix).byte_len } as usize;
        if prefix_blen < crate::value::SHORT_STRING_MAX_LEN {
            let mut num_buf = [0u8; 32];
            let num_len = fast_itoa_u32(value as u32, &mut num_buf);
            if prefix_blen + num_len <= crate::value::SHORT_STRING_MAX_LEN {
                let data = string_data(prefix);
                if bytes_all_ascii(data, prefix_blen as u32) {
                    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                    unsafe {
                        copy_bytes_small(data, sso.as_mut_ptr(), prefix_blen);
                        copy_bytes_small(
                            num_buf.as_ptr(),
                            sso.as_mut_ptr().add(prefix_blen),
                            num_len,
                        );
                    }
                    return f64::from_bits(
                        crate::value::JSValue::short_string_unchecked(
                            &sso[..prefix_blen + num_len],
                        )
                        .bits(),
                    );
                }
            }
            // The inline capacity test already formatted the exact digits.
            // Reuse them when the result needs a heap string, including a
            // non-ASCII prefix whose bytes cannot use the inline encoding.
            let ptr =
                concat_formatted_number(prefix, &num_buf, num_len, prefix_blen as u32, unsafe {
                    (*prefix).utf16_len
                });
            return f64::from_bits(crate::value::js_nanbox_string(ptr as i64).to_bits());
        }
    }
    let ptr = js_string_concat_value(prefix, value);
    f64::from_bits(crate::value::js_nanbox_string(ptr as i64).to_bits())
}

/// Ceiling on the per-call part count. Must match `CONCAT_CHAIN_MAX_PARTS` in
/// `perry-codegen/src/lower_string_concat.rs`. The cap keeps the stack scratch
/// bounded so a pathological fold cannot overflow the stack.
const CONCAT_CHAIN_MAX_PARTS: usize = 32;

/// N-way string concatenation.
///
/// Replaces a left-spine of `Binary { Add }` string-concat nodes with a
/// single allocation. The pairwise form of `id + "," + name + "," + email + "," + score
/// + "," + ternary + ",2026-05-09"` is nine nested `js_string_concat`
/// calls — each allocates a fresh StringHeader, copies the accumulating
/// prefix, then copies the next part. Total work is quadratic in the
/// number of parts: 9 allocs, ~225 bytes copied per row for the
/// `string_concat_csv` kernel.
///
/// This function does the entire chain in one pass:
///   1. Walk the parts, recording (data_ptr, byte_len) for strings and
///      formatting numbers into a small-int cache or per-part stack buffer.
///   2. Sum the byte lengths.
///   3. One arena allocation sized to the total.
///   4. Copy each part's bytes into the destination.
///
/// `parts` is an array of `n` NaN-boxed `f64` values. The codegen-side
/// fold in `Expr::Binary { Add }` flattens left-spines of string-typed
/// adds and emits this call instead of the pairwise chain.
///
/// Returns a fresh shared (refcount=0) StringHeader. Callers NaN-box
/// with STRING_TAG via the standard `nanbox_string_inline` helper.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_concat_chain(parts: *const f64, n: i32) -> *mut StringHeader {
    if crate::hot_diag::enum_on() {
        crate::hot_diag::enum_with(|d| d.concat_chain_calls += 1);
    }
    let n = (n as usize).min(CONCAT_CHAIN_MAX_PARTS);
    if n == 0 || parts.is_null() {
        return crate::string::js_string_from_bytes(b"".as_ptr(), 0);
    }

    // ★ Size the stack scratch to the chain actually being built. One
    // `MAX_PARTS = 32` shape made EVERY call pay ~2 KB of stack
    // initialisation — the release disassembly opens `sub sp, sp, #0x7e0`,
    // then `memset(sp+0x20, _, 0x400)` for `num_bufs`, then 32 `str xzr` for
    // the handle array — whether the chain had 32 parts or 2. Real chains are
    // 2-4 parts: `seen = seen + "[" + names[i] + "]"` in an environment-lookup
    // loop is four, and was memsetting 2 KB per append.
    if n <= 4 {
        concat_chain_sized::<4>(parts, n)
    } else if n <= 8 {
        concat_chain_sized::<8>(parts, n)
    } else {
        concat_chain_sized::<CONCAT_CHAIN_MAX_PARTS>(parts, n)
    }
}

/// N-way concat for `s = s + a + b + ...`, where `parts[0]` is an owner read
/// of `s`. An all-heap-string chain can copy the suffix pieces straight into a
/// unique accumulator, or allocate the complete result once when it cannot.
/// Other value shapes retain the ordinary concat-chain semantics.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_append_chain(parts: *const f64, n: i32) -> *mut StringHeader {
    let n = (n as usize).min(CONCAT_CHAIN_MAX_PARTS);
    if n < 2 || parts.is_null() {
        return js_string_concat_chain(parts, n as i32);
    }
    if n <= 4 {
        append_chain_all_heap_strings::<4>(parts, n)
    } else if n <= 8 {
        append_chain_all_heap_strings::<8>(parts, n)
    } else {
        append_chain_all_heap_strings::<CONCAT_CHAIN_MAX_PARTS>(parts, n)
    }
}

/// All-heap-string fast path for [`js_string_append_chain`]. Falling back to
/// `js_string_concat_chain` preserves dynamic/SSO coercion and the `s + s`
/// overlap case without adding those branches to the hot copy loop.
fn append_chain_all_heap_strings<const MAX_PARTS: usize>(
    parts: *const f64,
    n: usize,
) -> *mut StringHeader {
    let mut piece_ptrs: [*const StringHeader; MAX_PARTS] = [std::ptr::null(); MAX_PARTS];
    let mut piece_lens: [u32; MAX_PARTS] = [0; MAX_PARTS];
    let mut total_blen = 0u32;
    let mut total_u16 = 0u32;
    let mut piece_flags = STRING_FLAG_WTF8_VALIDATED;

    for i in 0..n {
        let bits = unsafe { *parts.add(i) }.to_bits();
        if !crate::value::is_heap_string_bits(bits) {
            return js_string_concat_chain(parts, n as i32);
        }
        let piece = (bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
        if !is_valid_string_ptr(piece) || (i > 0 && piece == piece_ptrs[0]) {
            return js_string_concat_chain(parts, n as i32);
        }
        let blen = unsafe { (*piece).byte_len };
        piece_ptrs[i] = piece;
        piece_lens[i] = blen;
        total_blen = total_blen.saturating_add(blen);
        total_u16 = total_u16.saturating_add(unsafe { (*piece).utf16_len });
        piece_flags = combine_string_flags(piece_flags, unsafe { (*piece).flags });
    }

    // The in-place arm below writes the header directly (no
    // `init_string_header`); the saturating sums keep an over-long total
    // over the limit.
    super::check_string_length(total_u16 as usize);
    let dest = piece_ptrs[0] as *mut StringHeader;
    let dest_blen = piece_lens[0];
    let suffix_blen = total_blen.saturating_sub(dest_blen);
    if suffix_blen == 0 {
        return dest;
    }

    unsafe {
        if (*dest).refcount == 1 && total_blen <= (*dest).capacity {
            let mut cursor = (string_data(dest) as *mut u8).add(dest_blen as usize);
            for i in 1..n {
                let len = piece_lens[i] as usize;
                ptr::copy_nonoverlapping(string_data(piece_ptrs[i]), cursor, len);
                cursor = cursor.add(len);
            }
            (*dest).byte_len = total_blen;
            (*dest).utf16_len = total_u16;
            // The new payload is proven only when every piece was proven.
            (*dest).flags = piece_flags;
            return if piece_flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
                canonicalize_surrogate_pairs(dest)
            } else {
                dest
            };
        }
    }

    // An empty one-frame accumulator keeps exact capacity: no RSS-for-speed
    // reserve. Once a non-empty accumulator grows, match js_string_append's
    // existing geometric capacity so later iterations remain amortized.
    let capacity = if dest_blen == 0 {
        total_blen
    } else {
        total_blen.saturating_mul(2).max(32)
    };

    if let Some((result, cursor)) = string_storage_alloc_no_collect(capacity) {
        return unsafe {
            init_string_header(result, total_u16, total_blen, capacity, 1, piece_flags);
            copy_heap_chain(&piece_ptrs, &piece_lens, n, cursor);
            if piece_flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
                canonicalize_surrogate_pairs(result)
            } else {
                result
            }
        };
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let mut handles = [const { None }; MAX_PARTS];
    for i in 0..n {
        handles[i] = Some(scope.root_string_ptr(piece_ptrs[i]));
    }
    let (result, mut cursor) = string_storage_alloc(capacity);
    unsafe {
        init_string_header(result, total_u16, total_blen, capacity, 1, piece_flags);
        for i in 0..n {
            let len = piece_lens[i] as usize;
            if len == 0 {
                continue;
            }
            handles[i]
                .as_ref()
                .expect("append-chain string handle")
                .with_const_ptr::<StringHeader, _>(|piece| {
                    ptr::copy_nonoverlapping(string_data(piece), cursor, len);
                });
            cursor = cursor.add(len);
        }
        if piece_flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
            canonicalize_surrogate_pairs(result)
        } else {
            result
        }
    }
}

unsafe fn copy_heap_chain<const MAX_PARTS: usize>(
    piece_ptrs: &[*const StringHeader; MAX_PARTS],
    piece_lens: &[u32; MAX_PARTS],
    n: usize,
    mut cursor: *mut u8,
) {
    for i in 0..n {
        let len = piece_lens[i] as usize;
        if len == 0 {
            continue;
        }
        unsafe {
            ptr::copy_nonoverlapping(string_data(piece_ptrs[i]), cursor, len);
            cursor = cursor.add(len);
        }
    }
}

#[cfg(test)]
thread_local! {
/// #7912 counter: how many chains took the unrooted fast path below. A gate
/// that cannot see its subject run is not a gate — the unit tests assert this
/// moves, so a refactor that quietly stops taking the fast path is red rather
/// than "still correct, just slow again".
    pub(crate) static CONCAT_CHAIN_NO_COLLECT_HITS: std::cell::Cell<u64> =
        const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[inline]
fn note_no_collect_hit() {
    CONCAT_CHAIN_NO_COLLECT_HITS.with(|c| c.set(c.get() + 1));
}

#[cfg(not(test))]
#[inline(always)]
fn note_no_collect_hit() {}

// Keep the established heap-only path ahead of primitive conversion: callers
// with heap strings pay exactly its original admission and copy work.
#[inline]
fn concat_chain_all_heap_strings_no_collect<const MAX_PARTS: usize>(
    parts: *const f64,
    n: usize,
) -> Option<*mut StringHeader> {
    let mut piece_ptrs: [*const StringHeader; MAX_PARTS] = [std::ptr::null(); MAX_PARTS];
    let mut piece_lens: [u32; MAX_PARTS] = [0; MAX_PARTS];
    let mut piece_flags: u32 = STRING_FLAG_WTF8_VALIDATED;
    let mut total_blen: u32 = 0;
    let mut total_u16: u32 = 0;

    // Admission scan FIRST, and it touches nothing but `parts`. A chain with
    // a number, an SSO value or an object in it needs a different conversion
    // path. It must reach that path having paid only n register compares,
    // not n cold
    // `StringHeader` loads it is about to throw away and redo.
    // STRING_TAG = 0x7FFF; `is_valid_string_ptr` is a range test, no deref.
    for i in 0..n {
        let bits = unsafe { *parts.add(i) }.to_bits();
        if !crate::value::is_heap_string_bits(bits) {
            return None;
        }
        let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
        if !is_valid_string_ptr(ptr) {
            return None;
        }
        piece_ptrs[i] = ptr;
    }

    for i in 0..n {
        // Mirrors the rooted loop exactly, including that an EMPTY part
        // contributes no flags: `piece_flags |= flags` sits inside its
        // `blen > 0` guard there, and a divergence here would be a
        // silent WTF-8 behaviour change rather than a slowdown.
        let ptr = piece_ptrs[i];
        let blen = unsafe { (*ptr).byte_len };
        if blen > 0 {
            piece_lens[i] = blen;
            piece_flags = combine_string_flags(piece_flags, unsafe { (*ptr).flags });
            total_blen = total_blen.saturating_add(blen);
            total_u16 = total_u16.saturating_add(unsafe { (*ptr).utf16_len });
        }
    }

    super::check_string_length(total_u16 as usize);
    let (ptr, mut cursor) = string_storage_alloc_no_collect(total_blen)?;
    note_no_collect_hit();

    unsafe {
        init_string_header(ptr, total_u16, total_blen, total_blen, 0, piece_flags);
        for i in 0..n {
            let l = piece_lens[i] as usize;
            if l == 0 {
                continue;
            }
            ptr::copy_nonoverlapping(string_data(piece_ptrs[i]), cursor, l);
            cursor = cursor.add(l);
        }
        Some(canonicalize_surrogate_pairs(ptr))
    }
}

/// Primitive operands can be sized and converted without invoking user code
/// or allocating a GC object. Keep numeric/inline-string bytes on the stack
/// and borrow heap-string bytes until the no-collect allocation answers.
/// A block-boundary refusal roots/reloads heap operands and reuses the stack
/// conversions. Unsupported kinds retain the original general rooted path.
#[inline]
fn concat_chain_primitives<const MAX_PARTS: usize>(
    parts: *const f64,
    n: usize,
) -> Option<*mut StringHeader> {
    // Reject user conversions before touching headers or formatting numbers.
    // Tagged integers retain the rooted path: they can represent class IDs.
    for i in 0..n {
        let bits = unsafe { *parts.add(i) }.to_bits();
        let value = crate::value::JSValue::from_bits(bits);
        if crate::value::is_heap_string_bits(bits) {
            if !is_valid_string_ptr((bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader) {
                return None;
            }
        } else if !value.is_number() && !value.is_short_string() {
            return None;
        }
    }

    let mut scratch: [core::mem::MaybeUninit<[u8; 32]>; MAX_PARTS] =
        [core::mem::MaybeUninit::uninit(); MAX_PARTS];
    let mut piece_ptrs: [*const u8; MAX_PARTS] = [std::ptr::null(); MAX_PARTS];
    let mut piece_lens: [u32; MAX_PARTS] = [0; MAX_PARTS];
    let mut piece_flags = STRING_FLAG_WTF8_VALIDATED;
    let mut total_blen: u32 = 0;
    let mut total_u16: u32 = 0;
    for i in 0..n {
        let raw = unsafe { *parts.add(i) };
        let value = crate::value::JSValue::from_bits(raw.to_bits());
        let (blen, u16len) = if crate::value::is_heap_string_bits(raw.to_bits()) {
            let ptr = (raw.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
            let blen = unsafe { (*ptr).byte_len };
            // Empty operands contribute neither bytes nor provenance flags,
            // exactly as in the rooted path.
            if blen == 0 {
                continue;
            }
            piece_ptrs[i] = string_data(ptr);
            piece_flags = combine_string_flags(piece_flags, unsafe { (*ptr).flags });
            (blen, unsafe { (*ptr).utf16_len })
        } else {
            let buf = scratch[i].write([0u8; 32]);
            let (len, u16len) = if value.is_short_string() {
                let mut bytes = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                let len = value.short_string_to_buf(&mut bytes);
                buf[..len].copy_from_slice(&bytes[..len]);
                let (units, flags) = raw_string_metadata(buf.as_ptr(), len as u32);
                if len != 0 {
                    piece_flags = combine_string_flags(piece_flags, flags);
                }
                (len, units)
            } else {
                let len = format_number_into(raw, buf);
                (len, len as u32) // NumberToString is ASCII.
            };
            piece_ptrs[i] = buf.as_ptr();
            (len as u32, u16len)
        };
        piece_lens[i] = blen;
        total_blen = total_blen.saturating_add(blen);
        total_u16 = total_u16.saturating_add(u16len);
    }

    // Some proves that the borrowed payloads remain valid. A refusal has
    // moved nothing; root every heap operand before the collecting allocation
    // and reuse the numeric/inline bytes instead of converting them again.
    // The saturating sums keep an over-long total over the limit; it throws
    // before any storage is reserved (the rooted copy below included).
    super::check_string_length(total_u16 as usize);
    let (ptr, mut cursor) = match string_storage_alloc_no_collect(total_blen) {
        Some(result) => {
            note_no_collect_hit();
            result
        }
        None => {
            return Some(concat_primitive_rooted_copy::<MAX_PARTS>(
                parts,
                n,
                &mut piece_ptrs,
                &piece_lens,
                total_blen,
                total_u16,
                piece_flags,
            ));
        }
    };
    unsafe {
        init_string_header(ptr, total_u16, total_blen, total_blen, 0, piece_flags);
        for i in 0..n {
            let len = piece_lens[i] as usize;
            if len != 0 {
                ptr::copy_nonoverlapping(piece_ptrs[i], cursor, len);
                cursor = cursor.add(len);
            }
        }
        // Joining primitive strings can create a surrogate pair; raw inputs
        // can also contain interior pairs. Preserve the complete repair.
        Some(canonicalize_surrogate_pairs(ptr))
    }
}

/// The converted primitive bytes are stack-owned. Only heap-string payloads
/// can move, so root their headers before allocation and reload them after it.
#[cold]
fn concat_primitive_rooted_copy<const MAX_PARTS: usize>(
    parts: *const f64,
    n: usize,
    piece_ptrs: &mut [*const u8; MAX_PARTS],
    piece_lens: &[u32; MAX_PARTS],
    total_blen: u32,
    total_u16: u32,
    flags: u32,
) -> *mut StringHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut handles = [const { None }; MAX_PARTS];
    for i in 0..n {
        let bits = unsafe { *parts.add(i) }.to_bits();
        if crate::value::is_heap_string_bits(bits) && piece_lens[i] != 0 {
            handles[i] =
                Some(scope.root_string_ptr((bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader));
        }
    }
    let (result, mut cursor) = string_storage_alloc(total_blen);
    unsafe {
        init_string_header(result, total_u16, total_blen, total_blen, 0, flags);
        for i in 0..n {
            let len = piece_lens[i] as usize;
            if len == 0 {
                continue;
            }
            if let Some(handle) = &handles[i] {
                piece_ptrs[i] =
                    handle.with_const_ptr::<StringHeader, _>(|piece| string_data(piece));
            }
            ptr::copy_nonoverlapping(piece_ptrs[i], cursor, len);
            cursor = cursor.add(len);
        }
        canonicalize_surrogate_pairs(result)
    }
}

/// The body of [`js_string_concat_chain`], monomorphised on the scratch-array
/// size. `0 < n <= MAX_PARTS` and `!parts.is_null()` are preconditions the
/// dispatcher establishes.
///
/// Heap strings first use their established no-collect path. Known primitive
/// conversions are formatted once; other kinds use the general rooted path.
fn concat_chain_sized<const MAX_PARTS: usize>(parts: *const f64, n: usize) -> *mut StringHeader {
    debug_assert!(n > 0 && n <= MAX_PARTS);
    if let Some(result) = concat_chain_all_heap_strings_no_collect::<MAX_PARTS>(parts, n) {
        return result;
    }
    if let Some(result) = concat_chain_primitives::<MAX_PARTS>(parts, n) {
        return result;
    }
    // Per-part scratch buffer for number formatting. 32 bytes is enough
    // for any f64 string representation (max ~24 chars). Left UNINITIALISED:
    // a slot becomes readable only via `MaybeUninit::write`, on exactly the
    // two numeric arms, which are also the only arms that publish a
    // `piece_ptrs[i]` into it — so the copy loop can never read an
    // uninitialised slot.
    let mut num_bufs: [core::mem::MaybeUninit<[u8; 32]>; MAX_PARTS] =
        [core::mem::MaybeUninit::uninit(); MAX_PARTS];
    // For each part: (ptr, len, flags). ptr is either a pointer into
    // num_bufs[i] (numeric path) or null for a rooted string handle;
    // len is the byte count; flags carries STRING_FLAG_HAS_LONE_SURROGATES
    // if the part is a string with that flag set.
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut piece_string_handles = [const { None }; MAX_PARTS];
    let mut piece_ptrs: [*const u8; MAX_PARTS] = [std::ptr::null(); MAX_PARTS];
    let mut piece_lens: [u32; MAX_PARTS] = [0; MAX_PARTS];
    let mut piece_u16: [u32; MAX_PARTS] = [0; MAX_PARTS];
    let mut piece_flags: u32 = STRING_FLAG_WTF8_VALIDATED;
    let mut total_blen: u32 = 0;
    let mut total_u16: u32 = 0;

    // Slow-path string headers from js_jsvalue_to_string (need to keep
    // the StringHeader alive for the duration; arena strings stay live
    // since the GC won't run mid-FFI-call, and we won't trigger more
    // allocations between formatting and copying).
    for i in 0..n {
        let value = unsafe { *parts.add(i) };
        let bits = value.to_bits();

        // STRING_TAG = 0x7FFF — heap string pointer in lower 48 bits.
        if crate::value::is_heap_string_bits(bits) {
            let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
            if is_valid_string_ptr(ptr) {
                let blen = unsafe { (*ptr).byte_len };
                let u16len = unsafe { (*ptr).utf16_len };
                let flags = unsafe { (*ptr).flags };
                if blen > 0 {
                    piece_string_handles[i] = Some(scope.root_string_ptr(ptr));
                    piece_lens[i] = blen;
                    piece_u16[i] = u16len;
                    piece_flags = combine_string_flags(piece_flags, flags);
                    total_blen = total_blen.saturating_add(blen);
                    total_u16 = total_u16.saturating_add(u16len);
                }
                continue;
            }
        }

        // SHORT_STRING_TAG = 0x7FF9 — payload encoded inline. Materialize
        // through the slow path (rare in hot loops).
        if crate::value::is_string_bits(bits) {
            let s = crate::value::js_jsvalue_to_string(value);
            if is_valid_string_ptr(s) {
                let blen = unsafe { (*s).byte_len };
                let u16len = unsafe { (*s).utf16_len };
                let flags = unsafe { (*s).flags };
                if blen > 0 {
                    piece_string_handles[i] = Some(scope.root_string_ptr(s));
                    piece_lens[i] = blen;
                    piece_u16[i] = u16len;
                    piece_flags = combine_string_flags(piece_flags, flags);
                    total_blen = total_blen.saturating_add(blen);
                    total_u16 = total_u16.saturating_add(u16len);
                }
            }
            continue;
        }

        // All IEEE f64 numbers use inline formatting, including negatives.
        let is_number = crate::value::JSValue::from_bits(bits).is_number();
        if is_number {
            let len = format_number_into(value, num_bufs[i].write([0u8; 32]));
            piece_ptrs[i] = num_bufs[i].as_ptr() as *const u8;
            piece_lens[i] = len as u32;
            piece_u16[i] = len as u32; // ASCII for all formatted numbers
            total_blen = total_blen.saturating_add(len as u32);
            total_u16 = total_u16.saturating_add(len as u32);
            continue;
        }

        // Anything else (bool, null, undefined, object, etc.) — slow path.
        let s = crate::value::js_jsvalue_to_string(value);
        if is_valid_string_ptr(s) {
            let blen = unsafe { (*s).byte_len };
            let u16len = unsafe { (*s).utf16_len };
            let flags = unsafe { (*s).flags };
            if blen > 0 {
                piece_string_handles[i] = Some(scope.root_string_ptr(s));
                piece_lens[i] = blen;
                piece_u16[i] = u16len;
                piece_flags = combine_string_flags(piece_flags, flags);
                total_blen = total_blen.saturating_add(blen);
                total_u16 = total_u16.saturating_add(u16len);
            }
        }
    }

    // Single allocation for the entire result, once its length is known to
    // be valid.
    super::check_string_length(total_u16 as usize);
    let (ptr, mut cursor) = string_storage_alloc(total_blen);

    unsafe {
        init_string_header(ptr, total_u16, total_blen, total_blen, 0, piece_flags);
        for i in 0..n {
            let l = piece_lens[i] as usize;
            if l == 0 {
                continue;
            }
            if let Some(handle) = &piece_string_handles[i] {
                handle.with_const_ptr::<StringHeader, _>(|piece| {
                    if is_valid_string_ptr(piece) {
                        ptr::copy_nonoverlapping(string_data(piece), cursor, l);
                        cursor = cursor.add(l);
                    }
                });
            } else if !piece_ptrs[i].is_null() {
                ptr::copy_nonoverlapping(piece_ptrs[i], cursor, l);
                cursor = cursor.add(l);
            }
        }

        canonicalize_surrogate_pairs(ptr)
    }
}

/// Format an f64 into a 32-byte stack buffer using the fast paths from
/// `js_string_concat_value` / `js_value_concat_string`. Returns the number
/// of bytes written.
#[inline]
pub(crate) fn format_number_into(value: f64, buf: &mut [u8; 32]) -> usize {
    // Integers that fit i32 are the bulk of every formatted number — loop
    // counters, ids, counts, sizes, byte values, HTTP codes — and this arm
    // decides them without the i64 arm's range test and without its
    // `is_nan`/`is_infinite` pair.
    //
    // Both halves of the guard are load-bearing, and the range test is
    // load-bearing for SPEED as well as correctness: `abs() < 2^31` is what
    // lets LLVM prove the `as i32` cannot overflow and emit a bare
    // `cvttsd2si` instead of Rust's ~8-instruction SATURATING cast sequence.
    // Written without it (guarding on the `(n as f64) == value` round trip
    // alone) this arm MEASURED 7 instructions per call SLOWER than the code
    // it replaced on 6-digit values, for exactly that reason. The i64 arm
    // below gets the same proof from its own `abs() < 1e15`.
    //
    // The range test excludes NaN and +-Infinity (every comparison with NaN is
    // false), and the round trip then excludes a fraction. It replaced
    // `fract() == 0.0`, which on the baseline x86-64 target is a libm `trunc`
    // call — 15 instructions on every integer formatted (#10762). `-0.0`
    // passes, converts to 0 and renders "0" — the spec answer, and the same
    // one the `value == 0.0` arm below produces.
    //
    // Strictly additive: every value this accepts is exactly an i32, which the
    // i64 arm would have handed to these very same `fast_itoa_u32` /
    // `fast_itoa_i64` helpers. The bytes cannot differ.
    if value.abs() < 2_147_483_648.0 {
        let n = value as i32;
        if n as f64 == value {
            if n >= 0 {
                return fast_itoa_u32(n as u32, buf);
            }
            return fast_itoa_i64(n as i64, buf);
        }
    }
    if value.fract() == 0.0 && value.abs() < 1e15 && !value.is_nan() && !value.is_infinite() {
        let n = value as i64;
        if (0..=999_999_999).contains(&n) {
            return fast_itoa_u32(n as u32, buf);
        }
        return fast_itoa_i64(n, buf);
    }
    if value.is_nan() {
        buf[..3].copy_from_slice(b"NaN");
        return 3;
    }
    if value.is_infinite() {
        if value > 0.0 {
            buf[..8].copy_from_slice(b"Infinity");
            return 8;
        }
        buf[..9].copy_from_slice(b"-Infinity");
        return 9;
    }
    if value == 0.0 {
        buf[0] = b'0';
        return 1;
    }
    // #3987: match ECMAScript NumberToString (scientific notation for
    // |n| >= 1e21 / < 1e-6) instead of Rust's full-decimal `{}`.
    format_ryu_js_into(value, buf)
}

/// Fused value + string concatenation (value on the LEFT, string on the RIGHT).
/// Handles the `i + "_suffix"` pattern.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_concat_string(
    value: f64,
    suffix: *const StringHeader,
) -> *mut StringHeader {
    // #6655: mirror of `js_string_concat_value` — `suffix` is a raw movable
    // heap pointer held across `string_storage_alloc` (fast path) and across
    // `add_operand_to_string(value)`'s user `valueOf` (slow path).
    let scope = crate::gc::RuntimeHandleScope::new();
    let suffix_handle = scope.root_string_ptr(suffix);
    let suffix_blen = if is_valid_string_ptr(suffix) {
        unsafe { (*suffix).byte_len }
    } else {
        0
    };
    let suffix_u16 = if is_valid_string_ptr(suffix) {
        unsafe { (*suffix).utf16_len }
    } else {
        0
    };

    let bits = value.to_bits();
    let is_number = crate::value::JSValue::from_bits(bits).is_number();

    if is_number {
        let mut num_buf = [0u8; 32];
        let num_len = format_number_into(value, &mut num_buf);

        let total_blen = num_len + suffix_blen as usize;
        super::check_string_length(num_len + suffix_u16 as usize);
        // The allocation can collect and evacuate (#6655).
        let ((ptr, data_ptr), suffix) = suffix_handle
            .across_const::<StringHeader, _>(|| string_storage_alloc(total_blen as u32));

        unsafe {
            let flags = if is_valid_string_ptr(suffix) {
                (*suffix).flags
            } else {
                0
            };
            init_string_header(
                ptr,
                num_len as u32 + suffix_u16,
                total_blen as u32,
                total_blen as u32,
                0,
                flags,
            );

            ptr::copy_nonoverlapping(num_buf.as_ptr(), data_ptr, num_len);
            if is_valid_string_ptr(suffix) && suffix_blen > 0 {
                ptr::copy_nonoverlapping(
                    string_data(suffix),
                    data_ptr.add(num_len),
                    suffix_blen as usize,
                );
            }
        }

        return ptr;
    }

    // Reload `suffix` after the user `valueOf` (#6655).
    let value_str = add_operand_to_string(value);
    suffix_handle.with_const_ptr::<StringHeader, _>(|suffix| js_string_concat(value_str, suffix))
}

/// Resolve a value the caller has already established `is_any_string()` to a
/// raw `StringHeader*`, materialising SSO bits exactly the way the codegen's
/// `unbox_str_handle` does.
///
/// The caller must pass the result straight into a helper that roots it —
/// nothing may allocate between the SSO materialisation and that root.
#[inline]
fn string_handle_of(value: f64) -> *const StringHeader {
    let jsval = crate::value::JSValue::from_bits(value.to_bits());
    if jsval.is_string() {
        return jsval.as_string_ptr();
    }
    crate::value::js_get_string_pointer_unified(value) as *const StringHeader
}

/// `l + r` where the codegen's only evidence that `l` is a string is a
/// DECLARED type (or a receiver-blind method-name guess) — #7837 defect 1.
///
/// The fused `js_string_concat_value` cannot make this decision itself,
/// because codegen hands it an already-unboxed `StringHeader*` and the tag is
/// gone by then. So a declared-only operand is passed NaN-BOXED instead, and
/// the operator is chosen from the bits:
///
/// * `l` really is a string → the identical fused single-allocation concat the
///   strict path emits, so an honest program pays one predictable compare
///   inside a call it was already making, and no codegen diamond at all;
/// * `l` is anything else → the spec's `+`, which is what
///   `const s: string = (42 as any); s + 7` must answer (`49`, not `"427"`).
///
/// See [`js_value_add_string`] for the mirrored operand order.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_string_add_value(l_value: f64, r_value: f64) -> f64 {
    if crate::value::JSValue::from_bits(l_value.to_bits()).is_any_string() {
        let handle = string_handle_of(l_value);
        let out = js_string_concat_value(handle, r_value);
        return super::growing::switched(crate::value::js_nanbox_string(out as i64));
    }
    crate::value::js_dynamic_string_or_number_add(l_value, r_value)
}

/// `l + r` where the declared-only string operand is on the RIGHT — the mirror
/// of [`js_string_add_value`], guarding `js_value_concat_string` the same way.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_value_add_string(l_value: f64, r_value: f64) -> f64 {
    if crate::value::JSValue::from_bits(r_value.to_bits()).is_any_string() {
        let handle = string_handle_of(r_value);
        let out = js_value_concat_string(l_value, handle);
        return super::growing::switched(crate::value::js_nanbox_string(out as i64));
    }
    crate::value::js_dynamic_string_or_number_add(l_value, r_value)
}

/// Signed decimal into a stack buffer; the concat paths' replacement for
/// `format!("{}", n)`, which allocated and freed a heap `String` per piece.
/// Every caller passes a value with `|n| < 1e15`, so 32 bytes always fit.
#[inline]
pub(crate) fn fast_itoa_i64(n: i64, buf: &mut [u8; 32]) -> usize {
    if (0..=u32::MAX as i64).contains(&n) {
        return fast_itoa_u32(n as u32, buf);
    }
    let negative = n < 0;
    let mut v = n.unsigned_abs();
    let digits = v.ilog10() as usize + 1;
    let len = digits + usize::from(negative);
    if negative {
        buf[0] = b'-';
    }
    let mut pos = len;
    while v > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    len
}

/// ECMAScript `Number::toString` for a finite value outside the integer fast
/// path, written straight into a stack buffer. `ryu-js` supplies the even
/// tie-break and the fixed/scientific thresholds (#3987), exactly as
/// `js_format_f64` does, without the intermediate heap `String`. Its longest
/// output (sign, 17 digits, point, exponent) is 25 bytes.
#[inline]
pub(crate) fn format_ryu_js_into(value: f64, buf: &mut [u8; 32]) -> usize {
    let mut ryu = ryu_js::Buffer::new();
    let bytes = ryu.format_finite(value).as_bytes();
    let len = bytes.len().min(buf.len());
    buf[..len].copy_from_slice(&bytes[..len]);
    len
}

/// Two decimal digits per entry, `"00".."99"`. A constant of the formatter,
/// not a cache.
const DIGIT_PAIRS: &[u8; 200] = b"0001020304050607080910111213141516171819\
2021222324252627282930313233343536373839\
4041424344454647484950515253545556575859\
6061626364656667686970717273747576777879\
8081828384858687888990919293949596979899";

/// Decimal digit count of `n` (`0` has one).
#[inline(always)]
pub(crate) fn decimal_len(n: u32) -> usize {
    (n | 1).ilog10() as usize + 1
}

/// Write the `len` decimal digits of `n` at `out..out+len`, two per step,
/// back to front. `len` must be `decimal_len(n)`.
///
/// # Safety
/// `out` is valid for `len` bytes.
#[inline(always)]
pub(crate) unsafe fn write_decimal(out: *mut u8, mut n: u32, len: usize) {
    let mut pos = len;
    while n >= 100 {
        let pair = (n % 100) as usize * 2;
        n /= 100;
        pos -= 2;
        out.add(pos)
            .copy_from_nonoverlapping(DIGIT_PAIRS.as_ptr().add(pair), 2);
    }
    if n >= 10 {
        pos -= 2;
        let pair = n as usize * 2;
        out.add(pos)
            .copy_from_nonoverlapping(DIGIT_PAIRS.as_ptr().add(pair), 2);
    } else {
        pos -= 1;
        *out.add(pos) = b'0' + n as u8;
    }
    debug_assert_eq!(pos, 0);
}

/// Fast integer-to-ASCII formatting into a provided buffer.
/// Returns the number of bytes written.
///
/// The length is known first (one `ilog10`), then digits are written in place
/// back-to-front two at a time: one divide by 100 per pair halves the serial
/// multiply-high chain a digit-at-a-time loop pays (6-7 digit ids are the
/// common shape).
#[inline]
pub(crate) fn fast_itoa_u32(n: u32, buf: &mut [u8; 32]) -> usize {
    let len = decimal_len(n);
    // SAFETY: `len <= 10 <= buf.len()`.
    unsafe { write_decimal(buf.as_mut_ptr(), n, len) };
    len
}

#[cfg(test)]
#[path = "concat_primitive_tests.rs"]
mod primitive_tests;
