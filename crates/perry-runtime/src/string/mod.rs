//! String runtime support for Perry
//!
//! Strings are heap-allocated UTF-8 (or WTF-8) sequences with capacity for efficient appending.
//! Layout:
//!   - StringHeader at the start (utf16_len at offset 0 for inline codegen access)
//!   - Followed by `capacity` bytes of data (only `byte_len` bytes are valid)
//!
//! Strings containing lone surrogates (U+D800..U+DFFF) are stored as WTF-8 bytes and
//! marked with STRING_FLAG_HAS_LONE_SURROGATES in the `flags` field.

use std::ptr;
use std::slice;
use std::str;

/// An owned snapshot of a `StringHeader` payload.
///
/// A slice derived from a `StringHeader` points into the moving GC heap. A
/// `RuntimeHandleScope` keeps the string alive and refreshes its root slot, but
/// it cannot refresh a slice that was created before a collection. Use this
/// type when the bytes are needed across any call that may allocate or poll the
/// collector. Payloads up to [`Self::INLINE_CAPACITY`] stay inline; longer
/// payloads spill to a `Vec` rather than falling back to a heap borrow.
///
/// For long payloads that should not be copied, root the header with
/// [`crate::gc::RuntimeHandleScope::root_string_ptr`] and call
/// [`crate::gc::RuntimeHandle::with_string_bytes`] again after every possible
/// collection point.
pub struct OwnedStringBytes {
    inline: [u8; Self::INLINE_CAPACITY],
    len: usize,
    spill: Vec<u8>,
}

impl OwnedStringBytes {
    /// Payloads at or below this length do not allocate while being copied.
    pub const INLINE_CAPACITY: usize = 64;

    /// Copy bytes from a non-GC source.
    pub fn copy_from_slice(src: &[u8]) -> Self {
        let mut inline = [0u8; Self::INLINE_CAPACITY];
        let mut spill = Vec::new();
        if src.len() <= Self::INLINE_CAPACITY {
            inline[..src.len()].copy_from_slice(src);
        } else {
            spill = src.to_vec();
        }
        Self {
            inline,
            len: src.len(),
            spill,
        }
    }

    /// Copy the current payload of a heap string.
    ///
    /// The copy is complete before this function returns, so the resulting
    /// bytes remain valid across allocations and collections.
    ///
    /// # Safety
    ///
    /// `header` must be non-null and point to a live, initialized
    /// [`StringHeader`] for the duration of this call. Call this before the
    /// first operation that may collect, or re-read `header` from a
    /// `RuntimeHandle` immediately before calling it.
    pub unsafe fn copy_from_header(header: *const StringHeader) -> Self {
        let bytes =
            unsafe { slice::from_raw_parts(string_data(header), (*header).byte_len as usize) };
        Self::copy_from_slice(bytes)
    }

    /// Compatibility name used by the property-key lookup tower.
    pub(crate) fn copy_of(src: &[u8]) -> Self {
        Self::copy_from_slice(src)
    }

    /// Compatibility name used by the property-key lookup tower.
    pub(crate) unsafe fn copy_of_key(header: *const StringHeader) -> Self {
        unsafe { Self::copy_from_header(header) }
    }

    /// Borrow the owned payload.
    pub fn as_bytes(&self) -> &[u8] {
        if self.len <= Self::INLINE_CAPACITY {
            &self.inline[..self.len]
        } else {
            &self.spill
        }
    }
}

impl AsRef<[u8]> for OwnedStringBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

// ── Submodules (topical split of the original `string.rs`) ─────────────
//
// Each sibling uses `use super::*;` and re-imports the shared helpers
// kept in this file. We re-export the public/FFI surface explicitly
// below so external callers see the same names as before.

mod host_static;
#[cfg(feature = "native-host-objects")]
pub use host_static::perry_host_string_is_static_v1;
mod alloc;
mod read;
pub(crate) use read::read_utf8;
mod json_construction;
pub(crate) use json_construction::string_from_json_bytes;
mod append;
mod base64_codec;
mod char_ops;
mod compare;
mod compare_value_eq;
#[cfg(test)]
pub(crate) use compare::test_key_byte_reads;
pub(crate) mod concat;
mod concat_boundary;
pub(crate) mod concat_parts;
pub(crate) mod concat_site;
mod format;
mod html;
pub(crate) mod intern;
mod io;
mod iter_object;
#[cfg(feature = "native-host-objects")]
pub(crate) use iter_object::string_values_iter_with_prototype;
mod locale;
pub(crate) mod normalize_hooked;
mod pad;
mod provenance;
pub(crate) mod short_pair;
use provenance::combine_string_flags;
pub(crate) use provenance::{header_proves_utf8, is_utf8, raw_string_metadata};
pub(crate) mod literal_replace;
#[cfg(test)]
mod provenance_tests;
mod raw;
mod slice_ops;
mod slice_range;
mod split;
pub(crate) mod suffix_cursor;
pub(crate) mod trim_cache;
mod utf16_count;
#[cfg(test)]
mod utf8_if_valid_tests;
pub(crate) mod wtf8;

#[cfg(test)]
mod append_holders_tests;
#[cfg(test)]
mod as_str_wtf8_tests;
#[cfg(test)]
mod case_tests;
#[cfg(test)]
mod length_cap_tests;
#[cfg(test)]
mod number_to_string_box_tests;
#[cfg(test)]
mod slice_tests;
#[cfg(test)]
mod split_fast_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod trim_tests;

/// #6085 guard-page regression tests: prove no string scanner reads past the
/// end of an exact-sized payload. Unix-only (needs `mmap` + `mprotect`).
#[cfg(all(test, unix))]
mod tests_guard_page;
#[cfg(test)]
mod tests_validated_flag;
#[cfg(test)]
mod tests_wtf8_collation;

// Explicit named re-exports — preserve the original `crate::string::*`
// surface 1:1. NO glob re-exports.
pub(crate) use alloc::addref_heap_string_bits;
#[cfg(test)]
pub(crate) use alloc::js_string_addref;
pub(crate) use alloc::js_string_from_utf8_if_valid;
pub use alloc::{
    js_string_addref_if_heap_string, js_string_builder_new, js_string_from_bytes,
    js_string_from_bytes_longlived, js_string_from_bytes_with_capacity, js_string_from_wtf8_bytes,
    js_string_length, js_string_materialize_to_heap, js_string_new_sso,
};
pub use append::{js_string_append, js_string_append_known_heap};
pub use base64_codec::{forgiving_base64_decode, js_atob, js_btoa};
#[cfg(test)]
pub(crate) use char_ops::test_string_to_char_array_with_pre_element_alloc_hook;
pub use char_ops::{
    js_string_at, js_string_char_at, js_string_char_code_at, js_string_code_point_at,
    js_string_end_index_to_i32, js_string_from_char_code, js_string_from_char_code_array,
    js_string_from_code_point, js_string_from_code_point_array, js_string_index_get,
    js_string_index_get_boxed, js_string_index_to_i32, js_string_to_char_array,
    js_string_utf16_unit_at_cursor,
};
// The one-UTF-16-code-unit string builder `charAt` uses. `split("")` needs the
// same constructor: both cut a string at code-unit boundaries, so both have to
// be able to produce a lone surrogate (#9409).
#[cfg(test)]
pub(crate) use char_ops::test_utf16_index_entries;
pub(crate) use char_ops::{
    encode_3byte_wtf8, js_string_from_char_code_values, js_string_from_code_point_values,
    prune_dead_utf16_indexes, scan_utf16_index_roots_mut, string_from_code_unit,
    string_property_get_canonical,
};
pub use compare::{
    js_string_compare, js_string_ends_with, js_string_ends_with_at, js_string_equals,
    js_string_is_well_formed, js_string_locale_compare, js_string_locale_compare_resolved,
    js_string_normalize, js_string_search_value_to_string, js_string_starts_with,
    js_string_starts_with_at, js_string_to_well_formed,
};
pub use compare_value_eq::js_string_equals_value;
// #1781: SSO-aware key lookup helpers, used to retire the
// `is_string() && js_string_equals(key, key_val.as_string_ptr())` shape
// across object/.
pub(crate) use compare::{
    compare_primitive_strings, js_string_key_bytes, js_string_key_matches,
    js_string_key_matches_bytes, key_bytes_equal, utf16_cmp_bytes,
};
pub use concat::{
    js_string_add_value, js_string_append_chain, js_string_concat, js_string_concat_box,
    js_string_concat_chain, js_string_concat_value, js_value_add_string, js_value_concat_string,
    scan_concat_memo_roots, scan_concat_memo_roots_mut,
};
pub use concat_parts::{
    js_string_concat_lit_value_box, js_string_concat_parts, js_string_concat_parts_2,
    js_string_concat_parts_3, js_string_concat_parts_4, js_string_concat_parts_5,
};
pub use concat_site::{js_string_concat_site_value, CONCAT_SITE_SLOTS};
pub(crate) use format::ascii_char_string;
pub(crate) use format::js_format_f64;

/// The canonical `StringHeader` for a runtime-internal constant property name.
///
/// Perry's runtime resolves fixed names — `"constructor"`, `"prototype"`,
/// `"toString"`, the `globalThis` builtin a primitive method call dispatches
/// through — by MINTING a fresh heap string for the literal on every lookup
/// and throwing it away one call later. On the compiled claude-code TUI that
/// is measured in hundreds of megabytes per reply
/// (`js_get_global_this_builtin_value` alone: 133 MB of the 990 MB a
/// 3300-character reply allocates), all of it identical bytes.
///
/// This routes those literals through the intern table that already exists for
/// exactly this purpose (`js_string_materialize_to_heap` uses it for computed
/// property names): content-keyed, per-thread, reused until the next heap change,
/// `refcount = 0` and `GC_FLAG_INTERNED` so nothing mutates it in place — and
/// weak across heap changes, so it adds no root surface. A key that is interned also makes the property-read and
/// property-write fast paths eligible, which the freshly minted copy never was.
///
/// Use it only for names the runtime itself spells as a literal. A key built
/// from user data belongs on the ordinary allocation path.
#[inline]
pub(crate) fn canonical_key(name: &[u8]) -> *mut StringHeader {
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    intern::intern_prehashed_bytes(name.as_ptr(), name.len(), hash, false) as *mut StringHeader
}
#[cfg(feature = "regex-engine")]
pub use crate::regex::hooked::{js_string_split_js, js_string_split_n};
#[cfg(test)]
pub(crate) use format::{
    debug_assert_small_string_caches_not_minor_relevant, test_write_small_int_cache_slot,
};
pub use format::{
    js_number_to_exponential, js_number_to_fixed, js_number_to_precision, js_number_to_string,
    js_number_to_string_box, scan_small_int_cache_roots, scan_small_int_cache_roots_mut,
};
pub(crate) use format::{number_to_string_box, small_integer_sso_bits};
pub use html::{
    js_string_anchor, js_string_big, js_string_blink, js_string_bold, js_string_fixed,
    js_string_fontcolor, js_string_fontsize, js_string_italics, js_string_link, js_string_small,
    js_string_strike, js_string_sub, js_string_sup,
};
pub(crate) use intern::discard_weak_interns;
pub(crate) use intern::existing_property_atom;
pub(crate) use intern::existing_property_atom_of_value;
pub(crate) use intern::hide_weak_names;
pub use intern::js_string_intern;
pub use intern::js_string_pool_atom;
pub(crate) use intern::property_atom_from_bytes;
pub(crate) use intern::static_key_atom;
#[cfg(test)]
pub(crate) use intern::test_evict_interned;
pub(crate) use intern::IMAGE_ATOM_FLAGS;
pub(crate) use intern::INTERN_MAX_BYTE_LEN;
pub(crate) use intern::{
    agent_atoms_born, atom_colour, atom_for_key, atom_lookup, program_colour_image, set_atom_colour,
};
#[cfg(test)]
pub(crate) use intern::{test_clear_intern_table, test_init_string_bytes, test_intern_slot_ptr};
pub use io::{js_string_error, js_string_print, js_string_warn};
pub(crate) use iter_object::dispatch_string_iterator_method_builtin;
pub use iter_object::{
    dispatch_string_iterator_method, string_values_iter, STRING_ITERATOR_CLASS_ID,
};
pub use locale::{
    js_string_resolve_collator_args, js_string_to_locale_lower_case, js_string_to_locale_upper_case,
};
pub use pad::{
    js_string_alloc_space, js_string_pad_end, js_string_pad_fill, js_string_pad_start,
    js_string_repeat,
};
pub use raw::js_string_raw;
pub(crate) use slice_ops::is_js_whitespace;
pub use slice_ops::{
    js_string_index_of, js_string_index_of_from, js_string_last_index_of,
    js_string_last_index_of_from, js_string_slice, js_string_slice_value, js_string_substr,
    js_string_substr_value, js_string_substring, js_string_substring_value,
    js_string_to_lower_case, js_string_to_upper_case, js_string_trim, js_string_trim_end,
    js_string_trim_start,
};
pub use split::js_string_split;
/// The engine-free `String.prototype.split`, for the engine path to delegate to
/// once it has ruled out `@@split`.
#[cfg(feature = "regex-engine")]
pub(crate) use split::js_string_split_js as js_string_split_plain;
#[cfg(feature = "regex-engine")]
pub(crate) use split::split_string_by_string;
#[cfg(not(feature = "regex-engine"))]
pub use split::{js_string_split_js, js_string_split_n};

pub(crate) use intern::intern_lookup_bytes;

#[cfg(test)]
pub(crate) use format::{
    test_clear_small_int_cache_root, test_seed_small_int_cache_root, test_small_int_cache_root,
};

/// Reserved-header spelling for immutable executable strings. Heap strings
/// use these bits only for survival age and never acquire this marker.
pub(crate) const STRING_IMAGE_MARKER: u16 = 0x494d;

/// `GcHeader::size` of an executable string image with `byte_len` payload
/// bytes: GC header, string header, the NUL-terminated payload padded to 8,
/// then the 8-byte atom hash. Codegen (`string_pool/image.rs`) emits exactly
/// this layout; runtime images (`object/runtime_layouts.rs`) build it and the
/// image classifier (`value/addr_class/image.rs`) validates against it.
pub(crate) const fn image_string_gc_size(byte_len: u32) -> usize {
    let payload_end =
        crate::gc::GC_HEADER_SIZE + std::mem::size_of::<StringHeader>() + byte_len as usize + 1;
    (payload_end + 7) / 8 * 8 + 8
}

/// A string image owns its address for the life of the executable. This is
/// separate from the intern bit, which also controls speculative own reads.
#[inline]
pub(crate) unsafe fn is_image_string(s: *const StringHeader) -> bool {
    let gc = crate::gc::header_from_trusted_user_ptr(s.cast());
    (*gc)._reserved == STRING_IMAGE_MARKER
}

/// Flag: string bytes contain WTF-8 lone-surrogate sequences (U+D800..U+DFFF).
/// Set by js_string_from_wtf8_bytes. Checked by isWellFormed/toWellFormed.
pub const STRING_FLAG_HAS_LONE_SURROGATES: u32 = 1;
/// The payload came from an unescaped JSON token, so quoting it requires no
/// byte-level escape scan. String-producing mutations do not propagate this
/// provenance bit unless they independently prove the resulting payload.
pub(crate) const STRING_FLAG_JSON_ESCAPE_FREE: u32 = 1 << 1;
/// This payload is canonical WTF-8 with an exact `utf16_len`: adjacent
/// lead/trail surrogate sequences have been paired into astral UTF-8.
/// Constructors establish this proof at the raw-byte boundary or directly
/// from typed encoders. Copies on code-unit boundaries preserve it; concat
/// intersects its inputs' proof, and append recomputes it for the new payload.
/// A clear lone-surrogate bit then permits a Rust `&str` borrow without a scan.
/// Regex uses the SAME proof for `BoundSubject::new_counted`; its checked
/// binding can also establish it for an otherwise unproved header (#10166).
/// No header size or payload ABI changes, and no second validity authority.
pub(crate) const STRING_FLAG_WTF8_VALIDATED: u32 = 1 << 2;

/// Bits 5..7 of `flags`: this string is an asymmetric `KeyObject`, 1 public or
/// 2 private (0 = an ordinary string). Bits 7..11 hold its key type. The brand
/// lives in the cell so it moves and dies with it; no producer copies it to
/// another string. `perry-codegen` tests these bits for `typeof x === "string"`
/// (`STRING_FLAG_KEY_OBJECT_KIND`).
const KEY_OBJECT_KIND_SHIFT: u32 = 5;
const KEY_OBJECT_TYPE_SHIFT: u32 = 7;
pub(crate) const KEY_OBJECT_KIND_MASK: u32 = 0b11 << KEY_OBJECT_KIND_SHIFT;
const KEY_OBJECT_TYPE_MASK: u32 = 0b1111 << KEY_OBJECT_TYPE_SHIFT;

/// Brand `s` as an asymmetric `KeyObject`. `kind`: 1 public, 2 private.
/// `asym_type`: 1 rsa, 2 ec (P-256), 3 ed25519, 4 x25519, 5 ec (P-384),
/// 6 ec (P-521), 7/8/9 ML-KEM-512/768/1024, 10/11/12 ML-DSA-44/65/87,
/// 13 ec (secp256k1).
///
/// # Safety
/// `s` is a live heap string this caller just allocated.
pub unsafe fn mark_as_asymmetric_key(s: *mut StringHeader, kind: u8, asym_type: u8) {
    debug_assert!(matches!(kind, 1 | 2) && asym_type < 16);
    (*s).flags |=
        ((kind as u32) << KEY_OBJECT_KIND_SHIFT) | ((asym_type as u32) << KEY_OBJECT_TYPE_SHIFT);
}

/// An asymmetric `KeyObject` of the key `text`; see [`mark_as_asymmetric_key`].
pub fn new_asymmetric_key(text: &str, kind: u8, asym_type: u8) -> *mut StringHeader {
    let key = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    unsafe { mark_as_asymmetric_key(key, kind, asym_type) };
    key
}

/// Calls `read` with the key text of an asymmetric `KeyObject`, or answers `None`
/// for every other value. `read` must not allocate a value.
pub fn with_asymmetric_key<R>(value: f64, read: impl FnOnce(&[u8]) -> R) -> Option<R> {
    asymmetric_key_meta(value)?;
    let key = crate::value::JSValue::from_bits(value.to_bits()).as_string_ptr();
    Some(read(unsafe { string_as_bytes(key) }))
}

/// Whether two asymmetric `KeyObject`s hold one key; `None` when `right` is none.
pub fn same_asymmetric_key(left: f64, right: f64) -> Option<bool> {
    with_asymmetric_key(right, |right| {
        with_asymmetric_key(left, |left| left == right) == Some(true)
    })
}

/// The `(kind, asym_type)` of an asymmetric `KeyObject` value, as
/// [`mark_as_asymmetric_key`] wrote them; `None` for every other value.
#[inline]
pub fn asymmetric_key_meta(value: f64) -> Option<(u8, u8)> {
    let value = crate::value::JSValue::from_bits(value.to_bits());
    let s = value.is_string().then(|| value.as_string_ptr())?;
    if !is_valid_string_ptr(s) {
        return None;
    }
    let flags = unsafe { (*s).flags };
    let kind = (flags & KEY_OBJECT_KIND_MASK) >> KEY_OBJECT_KIND_SHIFT;
    (kind != 0).then(|| {
        let asym_type = (flags & KEY_OBJECT_TYPE_MASK) >> KEY_OBJECT_TYPE_SHIFT;
        (kind as u8, asym_type as u8)
    })
}

/// Whether the string cell `s` is an asymmetric `KeyObject`.
///
/// # Safety
/// `s` is a live heap string.
#[inline]
pub(crate) unsafe fn header_is_key_object(s: *const StringHeader) -> bool {
    (*s).flags & KEY_OBJECT_KIND_MASK != 0
}

/// What an asymmetric `KeyObject` prints as in an error message. Its string holds
/// the key itself, which no message may contain.
pub fn key_object_inspected(value: f64) -> Option<&'static str> {
    asymmetric_key_meta(value).map(|(kind, _)| {
        if kind == 1 {
            "PublicKeyObject [KeyObject] {}"
        } else {
            "PrivateKeyObject [KeyObject] {}"
        }
    })
}

/// Complete a successful checked regex binding's header proof. Legacy byte
/// producers may have counted WTF-8 without deriving the surrogate flag; the
/// newly shared proof must certify that flag too before permitting `&str`.
#[cfg(feature = "regex-engine")]
pub(crate) unsafe fn mark_wtf8_validated(s: *mut StringHeader) {
    if (*s).flags & STRING_FLAG_WTF8_VALIDATED != 0 {
        return;
    }
    if is_image_string(s) {
        // A noncanonical generalized-WTF8 literal cannot gain this proof.
        // Its image header is immutable, including the absence of the bit.
        return;
    }
    let (_, flags) = raw_string_metadata(string_data(s), (*s).byte_len);
    (*s).flags =
        ((*s).flags & !(STRING_FLAG_HAS_LONE_SURROGATES | STRING_FLAG_WTF8_VALIDATED)) | flags;
}

/// A static empty string that can be used as a safe fallback for null pointers.
/// Has utf16_len=0, byte_len=0, capacity=0, refcount=0, flags=WTF8_VALIDATED (shared).
#[unsafe(no_mangle)]
pub static PERRY_EMPTY_STRING: StringHeader = StringHeader {
    utf16_len: 0,
    byte_len: 0,
    capacity: 0,
    refcount: 0,
    flags: STRING_FLAG_WTF8_VALIDATED,
};

/// Get a pointer to the static empty string (for codegen null guards).
#[unsafe(no_mangle)]
pub extern "C" fn js_get_empty_string() -> *const StringHeader {
    &PERRY_EMPTY_STRING as *const StringHeader
}

/// Whether the address `addr` of a native argument, as `js_ffi_arg_ptr` returns
/// it, is that of a string.
///
/// # Safety
/// `addr` comes from a reference or a string, not from a number, and is not
/// that of a buffer: a small one has no header.
pub unsafe fn is_string_argument(addr: usize) -> bool {
    addr == js_get_empty_string() as usize
        || !crate::value::addr_class::is_handle_band(addr)
            && unsafe { (*crate::gc::header_from_trusted_user_ptr(addr as *const u8)).obj_type }
                == crate::gc::GC_TYPE_STRING
}

/// Check if a pointer is valid (not null and not a small invalid value from bad NaN-unboxing).
/// When codegen extracts a "pointer" from TAG_UNDEFINED (0x7FFC_0000_0000_0001), the lower
/// 48-bit AND yields 1, which passes is_null() but crashes on dereference.
#[inline]
pub fn is_valid_string_ptr(p: *const StringHeader) -> bool {
    // The lower bound already excludes null and every NaN-unboxed sentinel.
    (p as usize) >= 0x1000
}

/// Borrowed byte view for a Perry string-like dispatch key.
///
/// Current static dispatch IDs use immutable descriptors emitted into the
/// compiled module. Legacy lowering paths may carry a raw `StringHeader*`,
/// while dynamic paths may naturally carry a full NaN-boxed string value,
/// including `SHORT_STRING_TAG`. This view lets by-ID wrappers accept all
/// forms without open-coding heap-only string reads at each callsite.
#[derive(Clone, Copy)]
pub struct PerryStringRef {
    pub ptr: *const u8,
    pub len: usize,
    pub heap: *const StringHeader,
    /// Address of the immutable AOT descriptor, or zero for legacy/dynamic
    /// forms. A nonzero value tells heap materialization that `hash` was
    /// precomputed by trusted codegen.
    pub static_id: usize,
    /// Precomputed FNV-1a content hash for a static descriptor.
    pub hash: u64,
    /// Whether descriptor bytes use Perry's WTF-8 representation.
    pub is_wtf8: bool,
}

/// Immutable descriptor emitted into the compiled module's read-only data for
/// static property/method names. By-id dispatch uses a tagged pointer to this
/// descriptor instead of a `StringHeader*`, because the latter belongs to the
/// main thread's moving GC arena and is not valid in `perry/thread` workers.
#[repr(C)]
pub(crate) struct StaticDispatchString {
    pub(crate) byte_len: u32,
    pub(crate) flags: u32,
    pub(crate) hash: u64,
    pub(crate) bytes: *const u8,
}

pub(crate) const STATIC_DISPATCH_TAG: u64 = 0x7FF8_0000_0000_0000;
const STATIC_DISPATCH_FLAG_WTF8: u32 = 1;
const STATIC_DISPATCH_FLAG_IMAGE: u32 = 2;

/// Resolve a static property/method id into a byte view.
///
/// Accepted forms:
/// - tagged immutable [`StaticDispatchString`] pointer (current codegen);
/// - raw interned `StringHeader*` pointer payload (legacy codegen);
/// - boxed heap `STRING_TAG` bits;
/// - boxed inline `SHORT_STRING_TAG` bits, copied into `scratch`.
#[inline]
pub fn perry_string_ref_from_dispatch_id(
    id: i64,
    scratch: &mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Option<PerryStringRef> {
    if id == 0 {
        return None;
    }

    let bits = id as u64;
    let tag = bits & crate::value::TAG_MASK;
    if tag == STATIC_DISPATCH_TAG {
        let descriptor =
            (bits & crate::value::POINTER_MASK) as usize as *const StaticDispatchString;
        if descriptor.is_null()
            || (descriptor as usize & (std::mem::align_of::<StaticDispatchString>() - 1)) != 0
        {
            return None;
        }
        unsafe {
            if (*descriptor).bytes.is_null() {
                return None;
            }
            return Some(PerryStringRef {
                ptr: (*descriptor).bytes,
                len: (*descriptor).byte_len as usize,
                heap: if (*descriptor).flags & STATIC_DISPATCH_FLAG_IMAGE != 0 {
                    (*descriptor).bytes.sub(std::mem::size_of::<StringHeader>())
                        as *const StringHeader
                } else {
                    std::ptr::null()
                },
                static_id: descriptor as usize,
                hash: (*descriptor).hash,
                is_wtf8: (*descriptor).flags & STATIC_DISPATCH_FLAG_WTF8 != 0,
            });
        }
    }
    if tag == crate::value::STRING_TAG || tag == crate::value::SHORT_STRING_TAG {
        return str_bytes_from_jsvalue(f64::from_bits(bits), scratch).map(|(ptr, len)| {
            let jsval = crate::value::JSValue::from_bits(bits);
            PerryStringRef {
                ptr,
                len: len as usize,
                heap: if jsval.is_string() {
                    jsval.as_string_ptr()
                } else {
                    std::ptr::null()
                },
                static_id: 0,
                hash: 0,
                is_wtf8: false,
            }
        });
    }

    let hdr = id as usize as *const StringHeader;
    unsafe {
        let header = crate::value::addr_class::try_read_string_header(hdr)?;
        Some(PerryStringRef {
            ptr: string_data(hdr),
            len: header.byte_len as usize,
            heap: hdr,
            static_id: 0,
            hash: 0,
            is_wtf8: header.flags & STRING_FLAG_HAS_LONE_SURROGATES != 0,
        })
    }
}

/// Return the descriptor's image key directly. Older/unloadable descriptors
/// retain weak, current-thread materialization. Image keys never enter that
/// cache and keep the same identity across collections and worker threads.
#[inline]
pub(crate) fn materialize_dispatch_key(key: PerryStringRef) -> *const StringHeader {
    if !key.heap.is_null() {
        key.heap
    } else {
        intern::intern_dispatch_bytes(key.static_id, key.ptr, key.len, key.hash, key.is_wtf8)
    }
}

/// Weakly intern a runtime-owned short ASCII name in the current thread.
/// This is runtime data, so its reuse lasts only until the next heap change.
#[inline]
pub(crate) fn intern_ascii_literal(bytes: &[u8]) -> *const StringHeader {
    let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
    intern::intern_prehashed_bytes(bytes.as_ptr(), bytes.len(), hash, false)
}

/// Header for heap-allocated strings
///
/// `utf16_len` is at offset 0 so codegen can inline `.length` as a single i32 load.
/// `byte_len` tracks the actual byte count for internal memcpy/slice operations.
///
/// The `refcount` field enables in-place append optimization in `js_string_append`:
/// - refcount=0: shared/unknown ownership — never mutated in-place (safe default)
/// - refcount=1: unique owner — `js_string_append` can append in-place if capacity allows
///
/// Only strings created by `js_string_append` get refcount=1. When a string pointer is
/// copied to another variable, codegen calls `js_string_addref_if_heap_string` to set refcount=0 (shared).
///
/// `flags`: STRING_FLAG_HAS_LONE_SURROGATES (=1) marks WTF-8 strings with lone surrogates;
/// bits 5..11 brand an asymmetric `KeyObject` ([`mark_as_asymmetric_key`]).
#[repr(C)]
pub struct StringHeader {
    /// Length in UTF-16 code units (JS `.length` semantics). At offset 0 for inline codegen.
    pub utf16_len: u32,
    /// Length in bytes (internal use for memcpy, capacity checks, etc.)
    pub byte_len: u32,
    /// Capacity in bytes (allocated space for data)
    pub capacity: u32,
    /// Ownership hint: 0=shared (never mutate in-place), 1=unique (in-place append OK).
    /// From `intern::KEY_WORD_MIN` up: shared, and the word is the key word of
    /// this text (its folded FNV-1a hash, `intern::key_word_of_hash`).
    pub refcount: u32,
    /// Bit flags: STRING_FLAG_HAS_LONE_SURROGATES = 1
    pub flags: u32,
}

/// ABI pin for the codegen-side inline string fast paths.
///
/// `perry-codegen` emits raw loads at these offsets instead of calling into
/// the runtime — `expr/property_get.rs` reads `utf16_len` for the inline
/// `.length`, and `lower_string_method.rs`'s inline `charCodeAt` (#7592)
/// additionally reads `byte_len` (for the runtime's own
/// `is_ascii_string` predicate, `utf16_len == byte_len`) and the payload at
/// `size_of::<StringHeader>()`.
///
/// `perry-codegen` does not depend on `perry-runtime`, so the two sides
/// cannot share a constant. This assertion is the link: reordering, resizing,
/// or padding this struct fails the runtime BUILD here, at the definition,
/// rather than silently miscompiling every `.length` and `charCodeAt` in
/// every user program.  (12) is read by the inline pointer-push
/// arm in . The literals are duplicated in
/// `lower_string_method.rs`'s `STRING_HEADER_*` constants, which name this
/// item.
const STRING_HEADER_ABI_MATCHES_CODEGEN: () = {
    assert!(std::mem::size_of::<StringHeader>() == 20);
    assert!(std::mem::offset_of!(StringHeader, utf16_len) == 0);
    assert!(std::mem::offset_of!(StringHeader, byte_len) == 4);
    assert!(std::mem::offset_of!(StringHeader, refcount) == 12);
    assert!(std::mem::offset_of!(StringHeader, refcount) == 12);
    assert!(std::mem::offset_of!(StringHeader, flags) == 16);
};
const _: () = STRING_HEADER_ABI_MATCHES_CODEGEN;

/// Revision of the [`StringHeader`] ABI, paired with
/// `perry_ffi::STRING_HEADER_ABI_REVISION`.
///
/// `perry-ffi` is published to crates.io, and a wrapper compiled against an old
/// mirror linked against a new runtime could otherwise read the wrong payload
/// with no diagnostic. Bump this and the perry-ffi constant together on ANY
/// change to the header's size, field set, field offsets, representation, or
/// the meaning of the payload exposed by `perry_ffi::read_bytes`.
///
/// * 1 — `{utf16_len, byte_len, capacity, refcount, flags}`, 20 bytes; the
///   byte payload begins immediately after the header.
#[unsafe(no_mangle)]
pub extern "C" fn perry_string_header_abi_revision() -> u32 {
    1
}

// ── UTF-8 ↔ UTF-16 conversion helpers ──────────────────────────────────

/// Count UTF-16 code units for a UTF-8 byte slice. Returns 0 for empty/null.
///
/// Defensive against invalid UTF-8 input: `str::from_utf8_unchecked` is UB on
/// non-UTF-8 bytes and `.encode_utf16().count()` walking via `chars()` reads
/// past the slice end, surfacing as a SIGSEGV in the multi-byte handler.
/// Issue #609 hit this when `@perryts/mysql` fell through to
/// `Buffer.from(String(buf), 'utf8')` for a random-bytes Buffer parameter
/// — the load-bearing call chain was `Buffer.toString()` →
/// `js_buffer_to_string` → `js_string_from_bytes` → here.
///
/// Caller paths that already validated UTF-8 (codegen string-literal init,
/// JSON parser, `from_utf8`-fronted runtime helpers) hit the same fast path
/// they did before. Untrusted callers that hand us raw Buffer bytes now
/// fall back to a byte-walking WTF-8-shape counter that never reads past
/// the slice end.
#[inline]
pub(crate) fn compute_utf16_len(data: *const u8, byte_len: u32) -> u32 {
    if data.is_null() || byte_len == 0 {
        return 0;
    }
    let bytes = unsafe { slice::from_raw_parts(data, byte_len as usize) };
    // ASCII fast path: if no byte has high bit set, utf16_len == byte_len
    if bytes.iter().all(|&b| b < 0x80) {
        return byte_len;
    }
    if bytes.len() >= 64 {
        return utf16_count::count_bytes(bytes);
    }
    match str::from_utf8(bytes) {
        Ok(s) => s.encode_utf16().count() as u32,
        Err(_) => compute_utf16_len_wtf8(bytes),
    }
}

/// One bounded WTF-8 decode step at `bytes[i]` (caller guarantees `i < bytes.len()`).
/// Returns `(advance, utf16_units, code_point)`.
///
/// Issue #6085: Perry heap-string payloads are EXACT-SIZED allocations
/// (`string_storage_alloc` reserves `byte_len` bytes, no NUL terminator, no
/// tail padding) and may legally hold non-UTF-8 bytes (WTF-8 lone surrogates,
/// `Buffer.toString('utf8')` of arbitrary bytes, FFI blobs). Scanning such a
/// payload through `str::from_utf8_unchecked(...)` + `chars()`/`encode_utf16()`
/// is undefined behavior: the std decoders assume UTF-8 validity, so a
/// multi-byte lead in the last 1–3 bytes licenses the optimizer to read the
/// "guaranteed" continuation bytes past the end of the allocation. When the
/// payload ends flush against an unmapped page that read is an access
/// violation (`0x...FFF8`-style faulting addresses on Windows x64).
///
/// This helper is the bounds-driven replacement: it classifies the sequence
/// from the lead byte exactly like [`compute_utf16_len_wtf8`] (so cursor walks
/// agree with the `utf16_len` recorded in the header) and reads continuation
/// bytes only via bounds-checked `get()`, substituting 0 for bytes that don't
/// exist. Valid UTF-8/WTF-8 input decodes byte-for-byte identically to the
/// std decoders.
///
/// - ASCII byte → `(1, 1, b)`
/// - stray continuation byte in lead position → `(1, 0, 0xFFFD)` (skipped by
///   unit counting, mirroring `compute_utf16_len_wtf8`)
/// - 2/3-byte lead → `(2/3, 1, cp)`
/// - 4-byte lead → `(4, 2, cp)` (astral → surrogate pair)
///
/// `advance` may point past `bytes.len()` for a truncated tail; loop
/// conditions (`i < bytes.len()`) or an explicit `min(len)` clamp keep the
/// cursor sound — exactly the convention `compute_utf16_len_wtf8` uses.
#[inline]
pub(crate) fn wtf8_step(bytes: &[u8], i: usize) -> (usize, usize, u32) {
    let b = bytes[i];
    if b < 0x80 {
        return (1, 1, b as u32);
    }
    if b < 0xC0 {
        // Continuation byte in lead position — invalid; skip one byte.
        return (1, 0, 0xFFFD);
    }
    let b1 = bytes.get(i + 1).copied().unwrap_or(0) as u32;
    if b < 0xE0 {
        return (2, 1, ((b as u32 & 0x1F) << 6) | (b1 & 0x3F));
    }
    let b2 = bytes.get(i + 2).copied().unwrap_or(0) as u32;
    if b < 0xF0 {
        return (
            3,
            1,
            ((b as u32 & 0x0F) << 12) | ((b1 & 0x3F) << 6) | (b2 & 0x3F),
        );
    }
    let b3 = bytes.get(i + 3).copied().unwrap_or(0) as u32;
    (
        4,
        2,
        ((b as u32 & 0x07) << 18) | ((b1 & 0x3F) << 12) | ((b2 & 0x3F) << 6) | (b3 & 0x3F),
    )
}

/// Convert a UTF-16 code unit index to a WTF-8 byte offset.
/// Returns `bytes.len()` if `utf16_idx` is past the end.
///
/// Bounds-driven byte walk (#6085): the previous `s.chars()` loop decoded
/// through the UTF-8-validity assumption, which over-reads an exact-sized
/// payload ending in a truncated multi-byte lead. `wtf8_step` reads only
/// bounds-checked bytes; valid input maps identically.
#[inline]
pub(crate) fn utf16_offset_to_byte_offset(bytes: &[u8], utf16_idx: usize) -> usize {
    if utf16_idx == 0 {
        return 0;
    }
    let mut byte_off = 0usize;
    let mut u16_count = 0usize;
    while byte_off < bytes.len() {
        if u16_count >= utf16_idx {
            return byte_off;
        }
        let (advance, units, _) = wtf8_step(bytes, byte_off);
        byte_off = (byte_off + advance).min(bytes.len());
        u16_count += units;
    }
    byte_off // past the end → return full byte length
}

/// Heap storage policy for `StringHeader` strings.
///
/// - `js_string_new_sso` returns inline `SHORT_STRING_TAG` values for short boxed
///   strings that do not require a real `StringHeader*`.
/// - Normal heap strings, including native input, use GC-managed arenas.
///   Large JSON result leaves may use GC-tracked malloc storage instead.
/// - `arena_alloc_gc` routes small and medium payloads to moving nursery pages
///   and large pointer-free leaves to individually owned young non-moving
///   storage using the existing `LARGE_OBJECT_THRESHOLD_BYTES`.
///
/// Keep this helper as the single normal heap-string storage entry point. Other
/// `GC_TYPE_STRING` users, notably `SymbolHeader` and JSON tape scratch buffers,
/// are compatibility residents with different layouts and should not be forced
/// through `StringHeader` initialization.
#[inline]
pub(crate) fn string_storage_alloc(capacity: u32) -> (*mut StringHeader, *mut u8) {
    let payload_size = std::mem::size_of::<StringHeader>() + capacity as usize;
    let raw = crate::arena::arena_alloc_gc(payload_size, 8, crate::gc::GC_TYPE_STRING);
    let ptr = raw as *mut StringHeader;
    let data = string_data(ptr).cast_mut();
    zero_alignment_padding_tail(raw, payload_size);
    (ptr, data)
}

/// JSON results at or above this size use individually tracked storage.
pub(crate) const JSON_MALLOC_OUTPUT_THRESHOLD: u32 = 512 * 1024;

/// Allocate a large, pointer-free JSON result. The flag reports whether it is
/// malloc-tracked (`true`) or born old in the arena (`false`), so callers
/// charge malloc-output debt only for tracked leaves.
///
/// Ordinary large strings are born old because copying them through survivor
/// space is wasteful. Repeated `JSON.stringify` is different: each result is a
/// leaf commonly discarded at the next loop edge. Tracking that leaf as an
/// individual malloc object lets the next minor sweep reclaim it without a
/// whole-old-heap trace. Smaller results retain the arena fast path.
///
/// #10169: that trade inverts when the young generation already holds at
/// least as many bytes as the leaf — typically a freshly parsed document the
/// caller is still using — unless the previous minor measured the young
/// generation as mostly garbage. A non-empty malloc registry forbids the
/// untraced in-place promotion (`skip_remembering` needs it empty), so the
/// next minor would trace that whole tree — 55 ms for a 20 MB document — to
/// reclaim one leaf; and a single stale tracked leaf keeps vetoing it until
/// swept. Such a leaf is born old in the arena instead, and the collector is
/// told (`gc::note_young_leaf_born_old`) so that an UNMEASURED young
/// generation gets a minor before old-reclaim can re-mark it in place: a
/// stringify-only loop over one parsed input thus has its input promoted
/// once, after which the young generation is too small for this route, while
/// a parse/stringify loop's transient tree dies in Eden under the old-reclaim
/// full that also reclaims the leaf.
#[inline]
pub(crate) fn json_output_storage_alloc(capacity: u32) -> (*mut StringHeader, *mut u8, bool) {
    if capacity < JSON_MALLOC_OUTPUT_THRESHOLD {
        let (ptr, data) = string_storage_alloc(capacity);
        return (ptr, data, false);
    }
    if json_leaf_prefers_arena(capacity) {
        let payload_size = std::mem::size_of::<StringHeader>() + capacity as usize;
        let raw = crate::arena::arena_alloc_gc_old(payload_size, 8, crate::gc::GC_TYPE_STRING);
        let ptr = raw as *mut StringHeader;
        let data = string_data(ptr).cast_mut();
        zero_alignment_padding_tail(raw, payload_size);
        crate::gc::note_young_leaf_born_old();
        return (ptr, data, false);
    }
    let payload_size = std::mem::size_of::<StringHeader>() + capacity as usize;
    let raw = crate::gc::gc_malloc(payload_size, crate::gc::GC_TYPE_STRING);
    let ptr = raw as *mut StringHeader;
    let data = unsafe { raw.add(std::mem::size_of::<StringHeader>()) };
    (ptr, data, true)
}

/// The young generation holds at least the leaf's own bytes and at least one
/// nursery's worth of data (so a minor is what comes next, which is the only
/// time tracking the leaf costs a whole-young trace), and was not measured as
/// dying. Below a nursery the malloc path stays: a loop that stringifies a
/// small parsed input into document-sized results never collects at all, and
/// born-old results would only trade malloc's recycled pages for fresh arena
/// pages (measured: +17 % CPU on a 1 MB stringify loop). See
/// [`json_output_storage_alloc`].
#[inline]
pub(crate) fn json_leaf_prefers_arena(capacity: u32) -> bool {
    crate::gc::gen_gc_enabled()
        && crate::arena::moving_from_space_in_use_bytes() >= capacity as usize
        && crate::gc::allocation_pacing::moving_young_generation_holds_a_nursery()
        && !crate::gc::young_generation_measured_dying()
}

/// Maximum number of UTF-16 code units in one Perry string. Mirrors V8's
/// `buffer.constants.MAX_STRING_LENGTH` on the Node version Perry targets.
pub(crate) const MAX_STRING_LENGTH: usize = 536_870_888;

/// Throw the common V8-compatible error used by exact-size string builders.
#[cold]
#[inline(never)]
pub(crate) fn throw_invalid_string_length() -> ! {
    crate::exception::throw_core(invalid_string_length_error())
}

/// The `RangeError: Invalid string length` value, for a path that rejects a
/// promise with it or must release Rust-owned buffers before it throws.
#[cold]
pub(crate) fn invalid_string_length_error() -> crate::error::CoreError {
    let message = "Invalid string length";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::error::CoreError::range_error(msg)
}

/// [`string_storage_alloc`] with **no collection point**: `Some` means the
/// bytes came out of the nursery block that was already open, so nothing on
/// the heap moved and any raw string pointer the caller read *before* this
/// call is still valid. `None` means the caller must root its operands and
/// re-issue through [`string_storage_alloc`].
///
/// See `arena::arena_alloc_gc_no_collect` for why the guarantee holds.
#[inline(always)]
pub(crate) fn string_storage_alloc_no_collect(
    capacity: u32,
) -> Option<(*mut StringHeader, *mut u8)> {
    let payload_size = std::mem::size_of::<StringHeader>() + capacity as usize;
    let raw = crate::arena::arena_alloc_gc_no_collect(payload_size, 8, crate::gc::GC_TYPE_STRING);
    if raw.is_null() {
        return None;
    }
    let ptr = raw as *mut StringHeader;
    let data = unsafe { raw.add(std::mem::size_of::<StringHeader>()) };
    zero_alignment_padding_tail(raw, payload_size);
    Some((ptr, data))
}

#[inline]
pub(crate) fn string_storage_alloc_longlived(capacity: u32) -> (*mut StringHeader, *mut u8) {
    let payload_size = std::mem::size_of::<StringHeader>() + capacity as usize;
    let raw = crate::arena::arena_alloc_gc_longlived(payload_size, 8, crate::gc::GC_TYPE_STRING);
    let ptr = raw as *mut StringHeader;
    let data = unsafe { raw.add(std::mem::size_of::<StringHeader>()) };
    zero_alignment_padding_tail(raw, payload_size);
    (ptr, data)
}

/// #7647: `arena_alloc_gc`/`arena_alloc_gc_longlived`/`arena_alloc_gc_old` all
/// round a request's total size UP to 8-byte alignment
/// (`gc_padded_total_size` in `arena/allocators.rs`), so a payload whose own
/// natural size is not already a multiple of 8 gets up to 7 trailing bytes
/// that are part of the allocation (`GcHeader.size`, what the collector and
/// every heap-walking pass treat as this object's true extent) but were
/// never requested by, or written by, the caller.
///
/// For every other `GC_TYPE_*` this trailing pad is a non-issue in practice
/// because the type's own construction writes every declared field (an
/// Object/Closure/Array literal has no "unstated" slot) -- and where it
/// legitimately can, it is already handled: `js_array_grow`'s
/// `[old_capacity, new_capacity)` slack is explicitly `TAG_HOLE`-filled, with
/// a comment naming this exact hazard. A string is different: only
/// `capacity` bytes of text are ever written by `init_string_header` and its
/// callers' `copy_nonoverlapping`s, so the alignment pad beyond `capacity`
/// -- unlike the array case, invisible to any `StringHeader` field -- is
/// genuinely never initialized.
///
/// That is harmless to every *string* API: `.length`, indexing, iteration,
/// and every consumer in this crate are bounded by `byte_len`/`capacity`,
/// never `GcHeader.size`. It is NOT harmless to `PERRY_GC_FROMSPACE_SCAN`
/// (`gc/fromspace_scan.rs`), which -- by design, and deliberately consulting
/// no layout state -- trusts `GcHeader.size` as the payload's true extent
/// and scans every word up to it looking for stale from-space references.
/// Leftover bytes from whatever the arena block last held there can, and
/// measurably do, occasionally decode as a plausible NaN-boxed or bare
/// pointer: the #7647 parse-then-churn gate fixture hit this on roughly
/// 1 in 40 parsed-record strings on a clean, correct build, reported as a
/// false "dangling reference" though nothing ever reads that byte range
/// through a real string operation.
///
/// Zeroing the pad is O(<=7 bytes) per allocation, negligible next to the
/// content copy it sits beside, and makes a string's declared size fully
/// reflect written bytes -- closing the blind spot at this crate's one
/// normal string-storage choke point rather than asking every probe that
/// reaches for the scan to design around it.
#[inline]
fn zero_alignment_padding_tail(raw: *mut u8, requested_payload_size: usize) {
    unsafe {
        let header = raw.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let allocated_payload = ((*header).size as usize).saturating_sub(crate::gc::GC_HEADER_SIZE);
        let padding = allocated_payload.saturating_sub(requested_payload_size);
        // Alignment rounding leaves at most 7 tail bytes; only a free-list or
        // size-class block can exceed that. A libc `memset` PLT call for those
        // few bytes measured ~4% of a hot concat loop — zero them inline.
        if padding > 0 {
            if padding <= 8 && allocated_payload >= 8 {
                // One unaligned 8-byte zero store covering the whole tail.
                // It may reach backward into the payload's last bytes, which
                // is fine: the payload is uninitialized until the caller
                // writes it (a byte LOOP here gets idiom-recognized by LLVM
                // back into the `bzero` PLT call this branch exists to
                // avoid — a real cost when the padding is 2 bytes).
                // GC_STORE_AUDIT(INIT): fresh String tail padding is zeroed
                // before payload/header publication.
                raw.add(allocated_payload - 8)
                    .cast::<u64>()
                    .write_unaligned(0);
            } else {
                std::ptr::write_bytes(raw.add(requested_payload_size), 0, padding);
            }
        }
    }
}

#[inline]
pub(crate) unsafe fn init_string_header(
    ptr: *mut StringHeader,
    utf16_len: u32,
    byte_len: u32,
    capacity: u32,
    refcount: u32,
    flags: u32,
) {
    debug_assert!(byte_len <= capacity);
    (*ptr).utf16_len = utf16_len;
    (*ptr).byte_len = byte_len;
    (*ptr).capacity = capacity;
    (*ptr).refcount = refcount;
    // `flags` is the producer's proof for THIS payload. Byte copies preserve
    // it only on code-unit boundaries; concat/append intersect their inputs.
    (*ptr).flags = flags
        & (STRING_FLAG_HAS_LONE_SURROGATES
            | STRING_FLAG_JSON_ESCAPE_FREE
            | STRING_FLAG_WTF8_VALIDATED);
    // Every heap string is born here, so this one check bounds `.length` of
    // every string a program can observe. It runs after the header is
    // written: the unreachable block stays a well-formed string for any heap
    // walk. The only direct header writers (in-place appends, join) check
    // before they write.
    check_string_length(utf16_len as usize);
}

/// Node's `Error [ERR_STRING_TOO_LONG]`: a byte decode (`Buffer#toString`,
/// `TextDecoder#decode`) whose result would exceed [`MAX_STRING_LENGTH`].
/// Node refuses it before any string exists, with a plain `Error`, not the
/// `RangeError` string operations throw. A JS throw skips Rust drops, so
/// callers throw only once no Rust owner (decoded `String`, byte lease) is
/// pending.
#[cold]
#[inline(never)]
pub(crate) fn throw_string_too_long() -> ! {
    crate::exception::throw_core(string_too_long_error())
}

/// The `Error [ERR_STRING_TOO_LONG]` value of [`throw_string_too_long`], for
/// a reader that rejects its promise with it (`Blob#text`).
#[cold]
pub(crate) fn string_too_long_error() -> crate::error::CoreError {
    let message = "Cannot create a string longer than 0x1fffffe8 characters";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "ERR_STRING_TOO_LONG");
    crate::error::CoreError::error(msg)
}

/// Whether decoded text `s` is longer than [`MAX_STRING_LENGTH`] UTF-16
/// units. Units never exceed UTF-8 bytes, so only text this long is counted.
pub(crate) fn decoded_text_over_limit(s: &str) -> bool {
    s.len() > MAX_STRING_LENGTH && s.encode_utf16().count() > MAX_STRING_LENGTH
}

/// Throw node's `RangeError: Invalid string length` when a string of
/// `utf16_len` code units would exceed [`MAX_STRING_LENGTH`].
#[inline(always)]
pub(crate) fn check_string_length(utf16_len: usize) {
    if utf16_len > MAX_STRING_LENGTH {
        throw_invalid_string_length();
    }
}

#[inline]
pub(crate) fn js_string_from_bytes_known_utf16(
    data: *const u8,
    len: u32,
    utf16_len: u32,
    flags: u32,
) -> *mut StringHeader {
    let (ptr, data_ptr) = string_storage_alloc(len);
    unsafe {
        init_string_header(ptr, utf16_len, len, len, 0, flags);
        if len > 0 && !data.is_null() {
            ptr::copy_nonoverlapping(data, data_ptr, len as usize);
        }
    }
    ptr
}

/// SSO-aware decoder. Returns `Some((ptr, len))` view over the
/// bytes of a string JSValue, regardless of representation:
/// - Heap `STRING_TAG` → returns the `StringHeader`'s data pointer
///   + `byte_len`.
/// - Inline `SHORT_STRING_TAG` → copies into the caller's scratch
///   buffer (which must live at least `SHORT_STRING_MAX_LEN` bytes)
///   and returns a pointer into it.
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
    scratch: &mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Option<(*const u8, u32)> {
    let bits = value.to_bits();
    let jsval = crate::value::JSValue::from_bits(bits);
    unsafe {
        if jsval.is_short_string() {
            let n = jsval.short_string_to_buf(scratch);
            return Some((scratch.as_ptr(), n as u32));
        }
        if jsval.is_string() {
            let hdr = jsval.as_string_ptr();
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
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (ptr, len) = str_bytes_from_jsvalue(value, &mut scratch)?;
    if ptr.is_null() || len == 0 {
        return Some(f(&[]));
    }
    // SAFETY: `str_bytes_from_jsvalue` returned a live heap payload or a view
    // of `scratch`, both valid for the duration of this call.
    Some(f(unsafe { slice::from_raw_parts(ptr, len as usize) }))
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
    scratch: &mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Option<(*const u8, u32, bool)> {
    let bits = value.to_bits();
    let jsval = crate::value::JSValue::from_bits(bits);
    unsafe {
        if jsval.is_short_string() {
            let n = jsval.short_string_to_buf(scratch);
            let ascii = scratch[..n].is_ascii();
            return Some((scratch.as_ptr(), n as u32, ascii));
        }
        if jsval.is_string() {
            let hdr = jsval.as_string_ptr();
            if hdr.is_null() {
                return Some((std::ptr::null(), 0, true));
            }
            let data = string_data(hdr);
            let byte_len = (*hdr).byte_len;
            // `!=` proves non-ASCII outright (see doc above); `==` is
            // ambiguous — a truncated/malformed lead byte can coincidentally
            // match — so only THAT arm pays for the real scan.
            let ascii = (*hdr).utf16_len == byte_len
                && ((*hdr).flags & STRING_FLAG_WTF8_VALIDATED != 0
                    || std::slice::from_raw_parts(data, byte_len as usize).is_ascii());
            return Some((data, byte_len, ascii));
        }
    }
    None
}

/// Fast path: create a string from bytes known to be pure ASCII.
/// Skips the `compute_utf16_len` byte scan — sets utf16_len = byte_len directly.
#[inline]
pub(crate) fn js_string_from_ascii_bytes(data: *const u8, len: u32) -> *mut StringHeader {
    js_string_from_bytes_known_utf16(data, len, len, STRING_FLAG_WTF8_VALIDATED)
}

/// Allocate an uninitialised ASCII-typed string of `len` bytes and return
/// `(header_ptr, data_ptr)`. Caller MUST write all `len` bytes into the data
/// region before any read (other than `byte_len`) observes them.
///
/// Use case: encoders that produce known-ASCII output (hex, base64) where
/// the caller can write directly into the StringHeader's payload — avoids
/// an intermediate `Vec<u8>` allocation + a follow-up `copy_nonoverlapping`.
#[inline]
pub(crate) fn js_string_alloc_ascii_uninit(len: u32) -> (*mut StringHeader, *mut u8) {
    let (ptr, data_ptr) = string_storage_alloc(len);
    unsafe {
        init_string_header(ptr, len, len, len, 0, STRING_FLAG_WTF8_VALIDATED);
    }
    (ptr, data_ptr)
}

/// GC-safe copy of `byte_len` bytes starting at `byte_start` of source string
/// `s` into a freshly allocated `StringHeader`.
///
/// Why this exists (issue #5062): the normal `js_string_from_bytes` family
/// allocates the destination *before* copying, and `string_storage_alloc` can
/// trip a moving/sweeping GC. Slice/substring fast paths hand it a raw pointer
/// derived from a GC-managed source string (`string_data(s) + offset`), so if a
/// collection relocates or sweeps `s` during the destination allocation, the
/// subsequent copy reads from a dangling buffer. Under sustained server GC
/// pressure this surfaced as a chunked `String.prototype.slice` loop stamping
/// the new slice's own length word over the first bytes of the payload.
///
/// Rooting `s` in a `RuntimeHandleScope` keeps it alive across the allocation
/// AND refreshes its address if the GC moves it, so the copy always reads from
/// the live source. `byte_start`/`byte_len` are byte offsets into the source
/// payload (callers translate UTF-16 indices first); `utf16_len`/`flags` become
/// the new header's fields.
pub(crate) fn string_copy_range(
    s: *const StringHeader,
    byte_start: usize,
    byte_len: u32,
    utf16_len: u32,
    flags: u32,
) -> *mut StringHeader {
    if let Some((ptr, data_ptr)) = string_storage_alloc_no_collect(byte_len) {
        unsafe {
            init_string_header(ptr, utf16_len, byte_len, byte_len, 0, flags);
            if byte_len > 0 {
                ptr::copy_nonoverlapping(
                    string_data(s).add(byte_start),
                    data_ptr,
                    byte_len as usize,
                );
            }
        }
        return ptr;
    }
    string_copy_range_collecting(s, byte_start, byte_len, utf16_len, flags)
}

/// Only block exhaustion needs the source handle and post-allocation reload.
#[cold]
#[optimize(size)]
#[inline(never)]
fn string_copy_range_collecting(
    s: *const StringHeader,
    byte_start: usize,
    byte_len: u32,
    utf16_len: u32,
    flags: u32,
) -> *mut StringHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_string_ptr(s);
    let (ptr, data_ptr) = string_storage_alloc(byte_len);
    unsafe {
        init_string_header(ptr, utf16_len, byte_len, byte_len, 0, flags);
        if byte_len > 0 {
            // Re-read the (possibly relocated) source AFTER the allocation.
            let s_now = handle.get_raw_const_ptr::<StringHeader>();
            let src = string_data(s_now).add(byte_start);
            ptr::copy_nonoverlapping(src, data_ptr, byte_len as usize);
        }
    }
    ptr
}

/// Does `bytes` contain a WTF-8 lone-surrogate sequence
/// (`0xED 0xA0..=0xBF 0x80..=0xBF`)?
///
/// Used to derive `STRING_FLAG_HAS_LONE_SURROGATES` for a substring carved out
/// of a WTF-8 source: the flag is a property of the BYTES, so a slice of a
/// flagged string only carries it if the surrogate actually landed in that
/// slice. Bounds-driven — never reads past the slice.
#[inline]
pub(crate) fn bytes_have_lone_surrogate(bytes: &[u8]) -> bool {
    let mut i = 0usize;
    while i + 3 <= bytes.len() {
        if bytes[i] == 0xED
            && (0xA0..=0xBF).contains(&bytes[i + 1])
            && (0x80..=0xBF).contains(&bytes[i + 2])
        {
            return true;
        }
        i += 1;
    }
    false
}

/// Count UTF-16 code units for a WTF-8 byte slice without using from_utf8.
/// Lone surrogate sequences (0xED 0xA0..0xBF 0x80..0xBF) each count as 1 unit,
/// same as any other BMP codepoint. Astral sequences (4-byte) count as 2.
#[inline]
pub(crate) fn compute_utf16_len_wtf8(bytes: &[u8]) -> u32 {
    let mut count = 0u32;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            count += 1;
            i += 1;
        } else if b < 0xC0 {
            // continuation byte in lead position — skip
            i += 1;
        } else if b < 0xE0 {
            count += 1;
            i += 2;
        } else if b < 0xF0 {
            // 3-byte sequence: BMP codepoint or WTF-8 lone surrogate → 1 unit
            count += 1;
            i += 3;
        } else {
            // 4-byte sequence: astral codepoint → 2 UTF-16 units
            count += 2;
            i += 4;
        }
    }
    count
}

/// Finalize bytes accumulated by a Rust-side string builder. Unlike
/// [`js_string_from_bytes`], this derives the lone-surrogate flag while it
/// counts UTF-16 units, then canonicalizes any high/low pair created at a
/// builder boundary. The input must be owned outside the GC heap so it stays
/// valid across the destination allocation.
pub(crate) fn js_string_from_builder_bytes(bytes: &[u8]) -> *mut StringHeader {
    let len = u32::try_from(bytes.len()).unwrap_or_else(|_| throw_invalid_string_length());
    if bytes.iter().all(|&byte| byte < 0x80) {
        if bytes.len() > MAX_STRING_LENGTH {
            throw_invalid_string_length();
        }
        return js_string_from_ascii_bytes(bytes.as_ptr(), len);
    }

    let (utf16_len, flags) = raw_string_metadata(bytes.as_ptr(), len);
    if utf16_len as usize > MAX_STRING_LENGTH {
        throw_invalid_string_length();
    }

    let result = js_string_from_bytes_known_utf16(bytes.as_ptr(), len, utf16_len, flags);
    concat::canonicalize_surrogate_pairs(result)
}

/// Internal helper: Create a StringHeader from a Rust &str
#[inline]
pub(crate) fn js_string_from_str(s: &str) -> *mut StringHeader {
    js_string_from_bytes_known_utf16(
        s.as_ptr(),
        s.len() as u32,
        utf16_count::count(s) as u32,
        STRING_FLAG_WTF8_VALIDATED,
    )
}

/// Get the data pointer for a string
pub(crate) fn string_data(s: *const StringHeader) -> *const u8 {
    unsafe { (s as *const u8).add(std::mem::size_of::<StringHeader>()) }
}

/// The SSO immediate bits a heap string's CONTENT would encode as, or `None`
/// when it doesn't fit the inline form (> `SHORT_STRING_MAX_LEN` bytes, or
/// any non-ASCII byte — this cache-folding helper is deliberately ASCII-only).
///
/// This is the representation-folding half of SSO: the same short string can
/// reach a cache as an immediate or as a heap pointer depending on what the
/// codegen materialized, and identity comparisons then fail on strings that
/// are equal. Callers that key a cache on a property name use this to compare
/// content without a byte-by-byte scan at every probe.
///
/// # Safety
/// `p` must be a valid `StringHeader*` or null; the payload is read but not
/// retained, so the borrow must not span an allocation.
#[inline]
pub(crate) unsafe fn short_ascii_sso_bits(p: *const StringHeader) -> Option<u64> {
    if !is_valid_string_ptr(p) {
        return None;
    }
    let blen = (*p).byte_len as usize;
    if blen > crate::value::SHORT_STRING_MAX_LEN {
        return None;
    }
    let data = string_data(p);
    let mut payload: u64 = 0;
    for i in 0..blen {
        let b = *data.add(i);
        if b >= 0x80 {
            return None;
        }
        payload |= (b as u64) << (i * 8);
    }
    let len_bits = (blen as u64) << crate::value::SHORT_STRING_LEN_SHIFT;
    Some(crate::value::SHORT_STRING_TAG | len_bits | payload)
}

/// Get string as Rust text for immediate, non-allocating internal use.
///
/// A payload may be WTF-8 (a lone surrogate is `ED A0..BF xx`), which is not
/// UTF-8, so only a header that proves UTF-8 or bytes that validate are
/// borrowed; anything else is copied with one U+FFFD per lone surrogate (what
/// Node writes when it encodes one as UTF-8) or ill-formed sequence. A caller that
/// must keep a lone surrogate reads [`string_as_bytes`] instead.
///
/// The returned lifetime is caller-chosen and is not tied to a GC root. The
/// borrow must not span any call that may allocate or otherwise poll the
/// collector: a copying collection can move the payload while leaving this
/// slice pointed at from-space. Prefer [`OwnedStringBytes::copy_from_header`]
/// when the contents must survive such a call. For long scans, root the header
/// and use [`crate::gc::RuntimeHandle::with_string_bytes`] to re-read the
/// payload after each possible collection point.
pub(crate) fn string_as_str<'a>(s: *const StringHeader) -> std::borrow::Cow<'a, str> {
    // SAFETY: `s` is a live header (caller contract).
    let text = unsafe { wtf8::Wtf8Str::from_header(s) };
    match text.as_str() {
        Some(text) => std::borrow::Cow::Borrowed(text),
        None => std::borrow::Cow::Owned(wtf8::to_string_lossy(text.bytes())),
    }
}

/// The payload's WTF-8 bytes, under the same borrow rule as [`string_as_str`].
pub(crate) fn string_as_bytes<'a>(s: *const StringHeader) -> &'a [u8] {
    unsafe {
        let blen = (*s).byte_len as usize;
        let cap = (*s).capacity as usize;
        debug_assert!(
            blen <= cap,
            "StringHeader byte_len {} > capacity {}",
            blen,
            cap
        );
        slice::from_raw_parts(string_data(s), blen)
    }
}

/// Check if string is pure ASCII (utf16_len == byte_len → all single-byte chars)
#[inline]
pub(crate) fn is_ascii_string(s: *const StringHeader) -> bool {
    unsafe {
        (*s).utf16_len == (*s).byte_len
            && ((*s).flags & STRING_FLAG_WTF8_VALIDATED != 0
                || slice::from_raw_parts(string_data(s), (*s).byte_len as usize).is_ascii())
    }
}

/// Borrow a live header as UTF-8 when its construction proves that encoding.
/// Unknown raw/FFI payloads still use checked decoding; WTF-8 with lone
/// surrogates never becomes a Rust `&str`. The borrow cannot span collection.
///
/// # Safety
/// `s` must point at a live `StringHeader`.
#[inline]
pub(crate) unsafe fn header_str_checked<'a>(s: *const StringHeader) -> Option<&'a str> {
    let bytes = slice::from_raw_parts(string_data(s), (*s).byte_len as usize);
    if (*s).flags & STRING_FLAG_WTF8_VALIDATED != 0 {
        if (*s).flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
            None
        } else {
            Some(str::from_utf8_unchecked(bytes))
        }
    } else {
        str::from_utf8(bytes).ok()
    }
}

/// `PERRY_GC_CENSUS`: the fixed-size intern table (slots, bytes). Entries
/// point into the GC heap; only the table itself is counted.
pub(crate) fn intern_table_census() -> (usize, usize) {
    (
        intern::INTERN_TABLE_SIZE,
        intern::INTERN_TABLE_SIZE * std::mem::size_of::<intern::InternEntry>(),
    )
}

pub(crate) use iter_object::dispatch_string_iterator_step;

pub(crate) use intern::{
    is_program_atom, is_property_atom, property_atom, property_atom_from_value, property_atom_hash,
    prune_property_atoms, scan_property_atoms,
};
pub(crate) use intern::{
    key_first_atom, key_word_atom, key_word_atom_indexed, short_key_atom, short_key_atom_indexed,
    KEY_WORD_MIN,
};
#[cfg(feature = "external-gc")]
pub(crate) use intern::{
    native_program_atom_directory_is_empty, reset_native_program_atom_directory,
};
#[cfg(test)]
pub(crate) use intern::{
    sabotage_image_storage, test_atom_storage, test_atom_table_names,
    test_move_atoms_to_image_storage, ImageStorageSabotage,
};

pub(crate) mod byte_scan;
pub(crate) mod quote;
pub(crate) mod short_copy;

pub(crate) mod form_codec;

/// Allocate a StringHeader pointer holding `s`.
pub(crate) fn alloc_runtime_string(s: &str) -> *mut crate::StringHeader {
    // Use the standard string allocator which sets both utf16_len and byte_len
    crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32)
}

/// Returns bytes including the trailing NUL. Only an immutable executable
/// image can outlive a moving collection without copying.
///
/// # Safety
/// The input is a live JS value.
pub unsafe fn stable_utf8_z(value: f64) -> Option<std::borrow::Cow<'static, [u8]>> {
    let js = crate::JSValue::from_bits(value.to_bits());
    if js.is_string() {
        let s = js.as_string_ptr();
        if !s.is_null() && is_image_string(s) {
            let bytes =
                std::slice::from_raw_parts(s.add(1).cast::<u8>(), (*s).byte_len as usize + 1);
            if std::str::from_utf8(bytes).is_ok() {
                return Some(std::borrow::Cow::Borrowed(bytes));
            }
        }
    }
    with_string_value_bytes(value, |b| {
        let mut out = if std::str::from_utf8(b).is_ok() {
            let mut out = Vec::with_capacity(b.len() + 1);
            out.extend_from_slice(b);
            out
        } else {
            wtf8::to_string_lossy(b).into_bytes()
        };
        out.push(0);
        std::borrow::Cow::Owned(out)
    })
}
