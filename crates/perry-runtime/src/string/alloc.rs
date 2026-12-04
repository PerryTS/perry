//! Heap allocation, SSO construction, and basic accessors for `StringHeader`.

use super::*;

/// Create a string from raw bytes
/// Returns a pointer to StringHeader
#[unsafe(no_mangle)]
pub extern "C" fn js_string_from_bytes(data: *const u8, len: u32) -> *mut StringHeader {
    js_string_from_bytes_with_capacity(data, len, len)
}

/// Materialize an inline SSO value into a heap `StringHeader`.
/// For call sites that need a real `*mut StringHeader` pointer and
/// can't easily be migrated to use `str_bytes_from_jsvalue`. No-op
/// for values already backed by a heap string.
///
/// Allocation implication: this defeats the SSO win for the
/// materialized value, so use sparingly — only as a last-resort
/// compatibility shim on paths that truly need the heap
/// representation.
///
/// # The SSO branch allocates, and its callers hold raw pointers (#7213)
///
/// This branch is a collection point, and `js_get_string_pointer_unified` —
/// its main caller — hands generated code a **raw** `*mut StringHeader` that
/// no root describes. Every `unbox_str_handle` site in
/// `perry-codegen/src/expr/compare.rs`, `lower_string_method.rs` and
/// `lower_array_method.rs` lowers its operands first and then unboxes them
/// back-to-back before one consuming call:
///
/// ```text
///   %l = call i64 @js_get_string_pointer_unified(double %lbox)
///   %r = call i64 @js_get_string_pointer_unified(double %rbox)
///        call i32 @js_string_equals(i64 %l, i64 %r)
/// ```
///
/// `%l` is live across the second unbox. **It is not exploitable today**, and
/// the reason is worth writing down rather than rediscovering: an allocation
/// here reaches the alloc-point arm of `gc_check_trigger`, which takes
/// `ManualGcScanGuard::force_full_scan`, and a forced conservative stack scan
/// makes the copying minor ineligible (`CopiedMinorFallbackReason::
/// ConservativeStack`). So the collection this allocation can cause never
/// MOVES anything, and the same conservative scan finds `%l` on the stack and
/// keeps it alive. Both halves of the hazard are closed by accident.
///
/// By accident is the operative phrase — it rests on the alloc-point arm
/// staying non-moving, which is exactly the property the moving-GC work keeps
/// eroding. Tracked as #7213 rather than pre-emptively fixed here: a
/// `GcSuppressScope` around this allocation makes the window sound and costs
/// nothing measurable, but shipping a GC-trigger change with no test that can
/// fail without it is the thing CLAUDE.md's knob-kill policy exists to stop.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_materialize_to_heap(value: f64) -> *mut StringHeader {
    let bits = value.to_bits();
    let jsval = crate::value::JSValue::from_bits(bits);
    if jsval.is_short_string() {
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let n = jsval.short_string_to_buf(&mut buf);
        // Intern rather than mint. This function is the SSO→heap boundary
        // every `*const StringHeader` consumer crosses, and a computed
        // property name (`o["k" + i]`) crosses it on every read: minting gave
        // each iteration a fresh allocation AND a fresh address, so the
        // address-keyed read plan and the interned-key write fast paths could
        // never hit on a key they had already seen. Interning makes the
        // ADDRESS content-stable, which is what those caches actually compare.
        // Same-content strings are already required to be interchangeable
        // here (the materialized header is a value, never an identity), so
        // sharing one canonical header changes nothing observable.
        return crate::string::intern::intern_dispatch_bytes(0, buf.as_ptr(), n, 0, false)
            as *mut StringHeader;
    }
    if jsval.is_string() {
        return jsval.as_string_ptr() as *mut StringHeader;
    }
    std::ptr::null_mut()
}

/// SSO-aware string construction. Returns a NaN-boxed `JSValue` as
/// raw f64 bits. When `len <= SHORT_STRING_MAX_LEN` the result is
/// an inline `SHORT_STRING_TAG` value with no heap allocation;
/// otherwise falls back to `js_string_from_bytes` + `STRING_TAG`.
///
/// Tier 1 #2 entry point. Callers that NaN-box the result anyway
/// (as opposed to dereferencing the raw `StringHeader` pointer)
/// can migrate to this function without changing their downstream
/// consumers — as long as those consumers use
/// `JSValue::is_any_string()` + branch on `is_short_string()`
/// vs `is_string()` to decode. Call sites that need a
/// `*mut StringHeader` unconditionally should stay on
/// `js_string_from_bytes` for now.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_new_sso(data: *const u8, len: u32) -> f64 {
    unsafe {
        let ulen = len as usize;
        // This constructor keeps its ASCII-only fast path. Other producers
        // (notably JSON.parse) also create non-ASCII SSO values; their length
        // readers count UTF-16 units separately from the stored byte count.
        if ulen <= crate::value::SHORT_STRING_MAX_LEN && (ulen == 0 || !data.is_null()) {
            let bytes = std::slice::from_raw_parts(data, ulen);
            if bytes.iter().all(|&b| b < 0x80) {
                if let Some(v) = crate::value::JSValue::try_short_string(bytes) {
                    return f64::from_bits(v.bits());
                }
            }
        }
        let ptr = js_string_from_bytes(data, len);
        f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
    }
}

/// Create a string from raw bytes in the **longlived arena** (issue #179).
/// Intended for cache-resident strings that explicit root scanners keep
/// alive for the program's lifetime (`PARSE_KEY_CACHE` interned keys,
/// shape-cache `keys_array` string elements). Allocating these in a
/// dedicated arena prevents them from anchoring general-arena blocks
/// where per-iteration parse output is co-located, breaking the
/// block-persistence cascade documented in the issue.
///
/// Same layout and wire format as `js_string_from_bytes` — only the
/// backing arena differs.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_from_bytes_longlived(data: *const u8, len: u32) -> *mut StringHeader {
    let (ptr, data_ptr) = string_storage_alloc_longlived(len);
    unsafe {
        let (u16len, flags) = raw_string_metadata(data, len);
        init_string_header(ptr, u16len, len, len, 0, flags);
        if len > 0 && !data.is_null() {
            ptr::copy_nonoverlapping(data, data_ptr, len as usize);
        }
    }
    ptr
}

/// Create a string from raw bytes with extra capacity for future appending
#[unsafe(no_mangle)]
pub extern "C" fn js_string_from_bytes_with_capacity(
    data: *const u8,
    len: u32,
    capacity: u32,
) -> *mut StringHeader {
    let capacity = capacity.max(len); // Ensure capacity >= len
    let (ptr, data_ptr) = string_storage_alloc(capacity);

    unsafe {
        let (u16len, flags) = raw_string_metadata(data, len);
        // shared by default — caller can set refcount to 1 if uniquely owned.
        init_string_header(ptr, u16len, len, capacity, 0, flags);

        // Copy string data after header
        if len > 0 && !data.is_null() {
            ptr::copy_nonoverlapping(data, data_ptr, len as usize);
        }
    }

    ptr
}

/// Heap string of `bytes` if they are well-formed UTF-8: `Some(Ok(s))`, or
/// `Some(Err(()))` without allocating when the text is longer than
/// `max_units` UTF-16 units. `None` for ill-formed input, which the caller
/// decodes lossily.
///
/// One SIMD validation and one UTF-16 count; the header equals what
/// `js_string_from_bytes` writes for the same bytes.
pub(crate) fn js_string_from_utf8_if_valid(
    bytes: &[u8],
    max_units: usize,
) -> Option<Result<*mut StringHeader, ()>> {
    let units = super::utf16_count::count_valid_utf8(bytes)?;
    if units > max_units {
        return Some(Err(()));
    }
    // `units <= max_units` bounds the byte length to 4 * MAX_STRING_LENGTH,
    // which fits a u32.
    let len = bytes.len() as u32;
    let (ptr, data_ptr) = string_storage_alloc(len);
    unsafe {
        init_string_header(ptr, units as u32, len, len, 0, STRING_FLAG_WTF8_VALIDATED);
        if len > 0 {
            ptr::copy_nonoverlapping(bytes.as_ptr(), data_ptr, len as usize);
        }
    }
    Some(Ok(ptr))
}

/// Create a StringHeader from WTF-8 bytes (may contain lone-surrogate sequences).
/// Sets STRING_FLAG_HAS_LONE_SURROGATES so isWellFormed()/toWellFormed() work correctly.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_from_wtf8_bytes(data: *const u8, len: u32) -> *mut StringHeader {
    let (ptr, data_ptr) = string_storage_alloc(len);
    unsafe {
        let (u16len, flags) = raw_string_metadata(data, len);
        init_string_header(ptr, u16len, len, len, 0, flags);
        if len > 0 && !data.is_null() {
            ptr::copy_nonoverlapping(data, data_ptr, len as usize);
        }
    }
    ptr
}

/// Create an empty string with initial capacity (for building strings)
#[unsafe(no_mangle)]
pub extern "C" fn js_string_builder_new(initial_capacity: u32) -> *mut StringHeader {
    js_string_from_bytes_with_capacity(ptr::null(), 0, initial_capacity.max(16))
}

/// Mark a string as shared (refcount=0) so `js_string_append` won't mutate it in-place.
/// Called by codegen when a string pointer is copied to another variable (`let y = x`),
/// passed as a function argument, or stored into an array/object.
/// This is a NaN-boxed f64 input — extract the raw pointer first.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_addref(s: *mut StringHeader) {
    if is_valid_string_ptr(s as *const StringHeader) {
        unsafe {
            if (*s).refcount == 1 {
                (*s).refcount = 0; // Mark as shared — prevent in-place mutation
            }
        }
    }
}

/// [`js_string_addref_if_heap_string`] for a runtime store of `bits` into a
/// heap slot: the tag test is inlined into the store, so a non-string value
/// (the common case) pays no call.
#[inline(always)]
pub(crate) fn addref_heap_string_bits(bits: u64) {
    if bits & crate::value::TAG_MASK == crate::value::STRING_TAG {
        js_string_addref((bits & crate::value::POINTER_MASK) as *mut StringHeader);
    }
}

/// Tag-checked [`js_string_addref`] taking a NaN-boxed value: marks the string
/// shared ONLY when `value` is a heap `STRING_TAG` string. Small-string-optimized
/// (`SHORT_STRING_TAG`) and non-string values are a no-op — inline strings have
/// no refcount to demote, and there is no point materializing one to a fresh
/// heap allocation just to addref-and-discard it. Mirrors the tag gate in
/// `runtime_store_jsvalue_slot`, so codegen scalar-replaced field / array-element
/// stores can demote a possibly-unique string source without forcing an SSO heap
/// allocation for the (common) short-string case.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_addref_if_heap_string(value: f64) {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK == crate::value::STRING_TAG {
        js_string_addref((bits & crate::value::POINTER_MASK) as *mut StringHeader);
    }
}

/// Get string length in UTF-16 code units (JS `.length` semantics)
#[unsafe(no_mangle)]
pub extern "C" fn js_string_length(s: *const StringHeader) -> u32 {
    if !is_valid_string_ptr(s) {
        return 0;
    }
    string_length_body(s)
}

#[inline(always)]
fn string_length_body(s: *const StringHeader) -> u32 {
    unsafe { (*s).utf16_len }
}

crate::entry_contracts::kind_entry! {
    js_string_length__Str, Str, fn(s: *const StringHeader) -> u32 {
        string_length_body(s)
    }
}
