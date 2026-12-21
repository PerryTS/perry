//! Indexing — length / element get / element set / hybrid string-or-index dispatch.
use super::indexing_support::*;
use super::*;
use std::ptr;
use std::sync::atomic::Ordering;

#[path = "indexing_keyed.rs"]
mod keyed;
#[path = "indexing_proto_chain.rs"]
mod proto_chain;
#[path = "indexing_read_cold.rs"]
mod read_cold;
pub(crate) use keyed::js_array_set_index_or_string_with_strictness;
pub use keyed::{
    js_array_get_index_or_string, js_array_set_index_or_string,
    js_array_set_index_or_string_strict, js_array_set_string_key,
};
use proto_chain::array_oob_prototype_get;
pub(crate) use proto_chain::{
    array_custom_prototype, array_holes_are_absent, array_spec_get, array_spec_has_index,
};
use proto_chain::{array_object_proto_index_owner, ArrayCustomProto};
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) use read_cold::cteval_read_runs_no_code;
pub(crate) use read_cold::perry_array_read_cold_shared;

const MAX_DENSE_ARRAY_GROW_LENGTH: u32 = 1_000_000;

#[cfg(test)]
thread_local! {
    static STRICT_DENSE_POINTER_OVERWRITE_HITS: std::cell::Cell<u64> = const {
        std::cell::Cell::new(0)
    };
}

#[cfg(test)]
pub(crate) fn test_strict_dense_pointer_overwrite_hits() -> u64 {
    STRICT_DENSE_POINTER_OVERWRITE_HITS.with(std::cell::Cell::get)
}

// Test-only entry counter for `js_array_get_f64`, the JS-facing element
// accessor. A runtime walk that reaches for it PER ELEMENT is paying the whole
// gauntlet (forward-resolution, Map/Set/typed-array/buffer registry probes,
// descriptor gate, hole translation) for what is a raw slot read, so tests that
// assert "this walk no longer uses the element accessor" count it rather than
// timing it. Same shape as the hit counter above.
#[cfg(test)]
thread_local! {
    static ELEMENT_ACCESSOR_CALLS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_element_accessor_calls() -> u64 {
    ELEMENT_ACCESSOR_CALLS.with(std::cell::Cell::get)
}

// The two strict-dense store helpers live in `strict_dense_test_helpers`
// (2000-line cap). Re-exported by name so `super::indexing::…` paths in the
// existing test modules keep resolving — a glob would not propagate.
#[cfg(test)]
pub(crate) use super::strict_dense_test_helpers::{
    test_strict_dense_number_store, test_strict_dense_pointer_overwrite,
};

pub(crate) fn object_prototype_has_index_flag() -> bool {
    OBJECT_PROTO_HAS_INDEX.load(Ordering::Relaxed)
}

/// Whether iterating `arr` with the raw dense-store loop would diverge from the
/// spec `[[HasProperty]]`/`[[Get]]` protocol. True ("exotic") when the array has
/// index accessors / custom-attr descriptors, lives in (partly) sparse storage,
/// or the prototype chain carries indexed properties. When false the fast loop
/// is byte-identical to the spec, so callers keep their hot path.
#[inline]
pub(crate) fn array_iteration_is_exotic(arr: *const ArrayHeader) -> bool {
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return false;
    }
    if super::header::receiver_may_be_registered_exotic(arr as *const ArrayHeader)
        && (crate::buffer::is_registered_buffer(arr as usize)
            || crate::typedarray_hook_slots::lookup_typed_array_kind(arr as usize).is_some())
    {
        return true;
    }
    // SAFETY: the clean above resolved this exact live head. The compatible
    // header-less receivers exited above.
    unsafe { array_iteration_is_exotic_resolved(arr) }
}

/// [`array_iteration_is_exotic`] for a caller holding a resolved head and its
/// flag word, but which has NOT excluded Buffer / TypedArray receivers.
///
/// This is the shape the hot append wants: `js_array_numeric_push_f64_unboxed`
/// resolved the receiver and read the header once, so the only thing it still
/// needs from `array_iteration_is_exotic` is the registry probe plus the policy
/// tests — not a second `clean_arr_ptr`, which re-runs allocator-ownership and
/// forwarding classification on a pointer already proved live one call up.
///
/// The registry probes stay: a Buffer or typed array must still be routed to
/// the spec path, and the flag word cannot answer that (their headers are not
/// `GC_TYPE_ARRAY`, so `array_object_flags_from_tag` reads them as `0`, which
/// on its own would let a typed array reach the raw-f64 append).
///
/// # Safety
///
/// `arr` and `flags` must satisfy [`array_object_flags_resolved`]'s contract.
pub(crate) unsafe fn array_iteration_is_exotic_cleaned(arr: *const ArrayHeader) -> bool {
    if super::header::receiver_may_be_registered_exotic(arr as *const ArrayHeader)
        && (crate::buffer::is_registered_buffer(arr as usize)
            || crate::typedarray_hook_slots::lookup_typed_array_kind(arr as usize).is_some())
    {
        return true;
    }
    unsafe { array_iteration_is_exotic_resolved(arr) }
}

/// [`array_iteration_is_exotic`] for a caller that already resolved the live
/// plain-array head, excluded Buffer/TypedArray receivers, and owns the header
/// word: the policy tests without a second receiver resolution and registry
/// probe (the iteration helpers call this once per invocation).
///
/// # Safety
///
/// `arr` and `flags` must satisfy [`array_object_flags_resolved`]'s contract.
pub(crate) unsafe fn array_iteration_is_exotic_resolved(arr: *const ArrayHeader) -> bool {
    // A re-parented array's holes and missing indices read its own
    // prototype chain, which the raw element loop never consults.
    if array_object_flags_resolved(arr) & crate::gc::GC_ARRAY_CUSTOM_PROTO != 0 {
        return true;
    }
    if array_has_element_descriptors_resolved(arr) {
        return true;
    }
    if ARRAY_PROTO_HAS_INDEX.load(Ordering::Relaxed) {
        return true;
    }
    if OBJECT_PROTO_HAS_INDEX.load(Ordering::Relaxed) {
        return true;
    }
    // Live indices beyond the dense backing store are stored in the sparse
    // named-property map, which the raw element loop never reads.
    unsafe { (*arr).length > (*arr).capacity }
}

/// Spec `OrdinaryGetOwnProperty(O, ToString(index)) != undefined` for an Array:
/// is `index` present as an *own* property (dense non-hole slot, sparse named
/// data property, or an accessor descriptor)?
pub(crate) unsafe fn array_has_own_index(arr: *const ArrayHeader, index: u32) -> bool {
    // #6748 grind: gate on the PER-ARRAY descriptor flag (set by every
    // `define_array_property` install), not the process-global
    // `descriptors_in_use()` — the global flag flips during builtin init, so
    // every array element probe paid an `index.to_string()` + accessor-map
    // String-key alloc for arrays that have no descriptors at all.
    if array_has_element_descriptors(arr) {
        let key = index.to_string();
        if crate::object::get_accessor_descriptor(arr as usize, &key).is_some() {
            return true;
        }
    }
    let key = index.to_string();
    if array_named_property_get_by_name(arr, &key).is_some() {
        return true;
    }
    if index < (*arr).length && index < (*arr).capacity {
        let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const u64;
        if ptr::read(elements.add(index as usize)) != crate::value::TAG_HOLE {
            return true;
        }
    }
    false
}

pub(crate) fn array_get_property_by_key(
    arr: *const ArrayHeader,
    key: *const crate::StringHeader,
) -> f64 {
    // #7891: an erased Array declaration can feed this ABI a heap StringHeader.
    // The receiver arrived unboxed and no longer carries STRING_TAG, so recover
    // its runtime kind from the GC header before ordinary by-name lookup. A
    // canonical index reads the UTF-16 code unit; `length`, `constructor`, OOB
    // and non-index keys fall through to the established String property path.
    // (SSO strings have no pointer/header and are separated by codegen.)
    if !arr.is_null() && !key.is_null() {
        if let Some(header) = unsafe { crate::value::addr_class::try_read_gc_header(arr as usize) }
        {
            if header.obj_type == crate::gc::GC_TYPE_STRING {
                let key_value = crate::value::JSValue::string_ptr(key as *mut crate::StringHeader);
                let indexed = crate::string::js_string_index_get(
                    arr as *const crate::StringHeader,
                    f64::from_bits(key_value.bits()),
                );
                if indexed.to_bits() != crate::value::TAG_UNDEFINED {
                    return indexed;
                }
            }
        } else {
            // No allocation at this word: `null[k]` / `undefined[k]` behind
            // an Array annotation (masked 0x2 / 0x1) throws node's TypeError.
            nullish_receiver_key_get(arr, key);
        }
    }
    let value =
        crate::object::js_object_get_field_by_name(arr as *const crate::object::ObjectHeader, key);
    f64::from_bits(value.bits())
}

/// Auto-opt dead-strip anchor: codegen emits a bare `js_array_length` symbol in
/// native-region wrappers (`__perry_wrap_*`) and elsewhere, so it must be a
/// `#[unsafe(no_mangle)]` C export AND survive dead-stripping even when no Rust caller
/// keeps it referenced — mirroring the neighbouring `js_array_push`.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_LENGTH: extern "C" fn(*const ArrayHeader) -> u32 = js_array_length;

/// The plain-array fast lane shared by [`js_array_length`] and
/// [`js_array_length_leaf`]: a live, unforwarded `GC_TYPE_ARRAY` on an arena
/// page answers its header length. Everything else — a Proxy id, a Set/Map,
/// an array-like object, a lazy JSON array, a forwarded head — answers `None`.
///
/// Header reads only: no allocation, no side-table write, no user code. That
/// is the whole of the #11522 leaf certification, so keep it that way.
#[inline(always)]
fn array_length_fast_lane(arr: *const ArrayHeader) -> Option<u32> {
    let bits = arr as u64;
    // A POINTER_TAG word names a GC-headed object (honest pointers): the
    // header byte is the whole Arr proof.
    if let Some(header) = crate::value::addr_class::pointer_value_header(bits) {
        let raw = (bits & crate::value::POINTER_MASK) as *const ArrayHeader;
        if crate::entry_contracts::Kind::Arr.holds_header(header)
            && unsafe { (*raw).length <= (*raw).capacity }
        {
            return Some(js_array_length__Arr(raw));
        }
        return None;
    }
    let raw = if bits >> 48 == 0 { bits as usize } else { 0 };
    if raw >= crate::gc::GC_HEADER_SIZE
        && raw % std::mem::align_of::<crate::gc::GcHeader>() == 0
        && crate::value::addr_class::is_plausible_heap_addr(raw)
        && !matches!(
            crate::arena::classify_heap_generation(raw),
            crate::arena::HeapGeneration::Unknown
        )
    {
        // SAFETY: owned arena page, header-aligned; the header word
        // precedes every arena block.
        let header = (raw - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_flags = unsafe { (*header).gc_flags };
        if crate::entry_contracts::Kind::Arr.holds_header(unsafe { &*header })
            && gc_flags & crate::gc::GC_FLAG_ARENA != 0
        {
            let hdr = unsafe { &*(raw as *const ArrayHeader) };
            if hdr.length <= hdr.capacity {
                return Some(js_array_length__Arr(raw as *const ArrayHeader));
            }
        }
    }
    None
}

crate::entry_contracts::kind_entry! {
    js_array_length__Arr, Arr, fn(arr: *const ArrayHeader) -> u32 {
        unsafe { (*arr).length }
    }
}

crate::cteval!(pure);
/// Perry-GC leaf half of `.length` (#11522): the plain-array fast lane, or
/// `-1` for every receiver it cannot serve.
///
/// [`js_array_length`] cannot be a GC leaf: its Proxy arm runs the user's
/// `get` trap and its array-like-object arm runs getters and `valueOf`, any
/// of which can allocate, collect and move the caller's live values. Codegen
/// calls this first and takes the collecting `js_array_length` call only on a
/// miss (`expr::array_length::emit_array_length_i32`), so the common case
/// carries no statepoint while the exotic arms get a real one.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_length_leaf(arr: *const ArrayHeader) -> i64 {
    match array_length_fast_lane(arr) {
        Some(len) => len as i64,
        None => -1,
    }
}

/// R-LEN-FWD: `value.length` for an Array value, also one whose binding still
/// names the stub its storage left when it grew (#233). An Array's `length`
/// is an own data property (ECMA-262 10.4.2) that no accessor or prototype
/// shadows, so it is the live head's header length. The head comes from the
/// shared resolver (`clean_arr_ptr`, which follows the forwarding chain);
/// `None` for any other value, or a head the plain lane cannot serve (a
/// sparse length past its store), which keeps the generic `Get`.
pub(crate) fn array_value_length(value: f64) -> Option<f64> {
    let bits = value.to_bits();
    let header = crate::value::addr_class::pointer_value_header(bits)?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        return None;
    }
    let live = clean_arr_ptr(bits as *const ArrayHeader);
    if live.is_null() {
        return None;
    }
    let tagged = live as u64 | crate::value::POINTER_TAG;
    array_length_fast_lane(tagged as *const ArrayHeader).map(f64::from)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_LENGTH_LEAF: extern "C" fn(*const ArrayHeader) -> i64 = js_array_length_leaf;

crate::cteval!(pure);
#[unsafe(no_mangle)]
pub extern "C" fn js_array_length(arr: *const ArrayHeader) -> u32 {
    // Fast lane: a live plain array on an arena page. The proxy, Set/Map,
    // object and subclass arms below all begin with probes this receiver
    // cannot satisfy. A proxy id sits in the handle band and a Set/Map/object
    // header has another type, so the lane's own checks exclude them.
    //
    // Everything past the lane can run user JS (Proxy `get` trap, getters,
    // `valueOf`), so this entry point is NOT a Perry-GC leaf (#11522).
    // Generated code reaches it only on a `js_array_length_leaf` miss.
    if let Some(len) = array_length_fast_lane(arr) {
        return len;
    }
    // #5135: a Proxy typed (statically) as an array (immer drafts) reaches here
    // with the masked proxy id. Read `length` through the proxy `get` trap
    // rather than deref-ing the id as an `ArrayHeader`.
    if let Some(proxy) = array_ptr_as_proxy(arr) {
        let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
        let key_f64 = crate::value::js_nanbox_string(key as i64);
        let n = crate::builtins::js_number_coerce(crate::proxy_hooks::proxy_get(proxy, key_f64));
        return if n.is_finite() && n > 0.0 {
            n.min(u32::MAX as f64) as u32
        } else {
            0
        };
    }
    let arr = {
        let bits = arr as u64;
        let top16 = bits >> 48;
        if top16 >= 0x7FF8 {
            if top16 != (crate::value::POINTER_TAG >> 48) {
                return 0;
            }
            (bits & crate::value::POINTER_MASK) as *const ArrayHeader
        } else {
            arr
        }
    };
    if !arr.is_null() {
        let addr = arr as usize;
        // #7765: gate both probes on the receiver's own type tag — see
        // `js_array_get_f64` for why the tag answers, why it is ABA-proof, and
        // why a header-less buffer receiver still lands on the same result.
        // This reads the byte the `GC_TYPE_LAZY_ARRAY` / `GC_TYPE_OBJECT` block
        // a few lines below already reads, under the same magnitude guard, so
        // it adds no dereference this function did not already perform.
        let receiver_type = array_receiver_gc_tag(arr).0;
        if receiver_type == crate::gc::GC_TYPE_SET && crate::set::is_registered_set(addr) {
            return crate::set::js_set_size(arr as *const crate::set::SetHeader);
        }
        if receiver_type == crate::gc::GC_TYPE_MAP && crate::map::is_registered_map(addr) {
            return crate::map::js_map_size(arr as *const crate::map::MapHeader);
        }
    }
    // Issue #179 Phase 2: lazy array fast path. Check BEFORE
    // `clean_arr_ptr` because that helper rejects pointers whose
    // first two u32s look implausible as (length, capacity) — and a
    // `LazyArrayHeader`'s first fields are (magic, cached_length),
    // which trip the guard. Strip the NaN-box tag manually first.
    unsafe {
        let bits = arr as u64;
        let top16 = bits >> 48;
        let raw_ptr = if top16 >= 0x7FF8 {
            if top16 == 0x7FFC {
                return 0;
            }
            (bits & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader
        } else {
            arr
        };
        if !raw_ptr.is_null() && (raw_ptr as usize) >= crate::gc::GC_HEADER_SIZE + 0x1000 {
            let gc_header =
                (raw_ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            // Runtime plain-object receiver behind a statically-Array
            // variable (`var x = []; … x = {0:0}; x.length` — test262
            // splice/S15.4.4.12_A4_T1 #10): reading the ObjectHeader words
            // as (length, capacity) returns garbage. Read the `length`
            // property like any object instead.
            if crate::value::addr_class::is_above_handle_band(raw_ptr as usize)
                && crate::object::is_valid_obj_ptr(raw_ptr as *const u8)
                && (crate::gc_type_is_object!((*gc_header).obj_type)
                    || (*gc_header).obj_type == crate::gc::GC_TYPE_CLOSURE)
            {
                if let Some(v) = crate::array::subclass::array_subclass_fast_length_raw(raw_ptr) {
                    let n = crate::builtins::js_number_coerce(v);
                    return if n.is_nan() || n <= 0.0 {
                        0
                    } else {
                        n.min(u32::MAX as f64) as u32
                    };
                }
                let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
                let v = crate::object::js_object_get_field_by_name_f64(
                    raw_ptr as *const crate::object::ObjectHeader,
                    key,
                );
                let n = crate::builtins::js_number_coerce(v);
                return if n.is_nan() || n <= 0.0 {
                    0
                } else {
                    n.min(u32::MAX as f64) as u32
                };
            }
            if (*gc_header).obj_type == crate::gc::GC_TYPE_LAZY_ARRAY {
                let lazy = raw_ptr as *const crate::json_tape::LazyArrayHeader;
                if (*lazy).magic == crate::json_tape::LAZY_ARRAY_MAGIC {
                    // Still lazy: a materialized lazy array is an ordinary
                    // Array at the same address and never reaches here.
                    return (*lazy).cached_length;
                }
            }
        }
    }
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return 0;
    }
    unsafe { (*arr).length }
}

/// Get the length of an array (i64 bridge for perry-ui-macos)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_get_length(arr: i64) -> i64 {
    js_array_length(arr as *const ArrayHeader) as i64
}

/// Get an element from an array by index (i64 bridge for perry-ui-macos)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_get_element(arr: i64, index: i64) -> f64 {
    js_array_get_f64(arr as *const ArrayHeader, index as u32)
}

/// Alias for js_array_get_element (used by perry-ui-windows dialog)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_get_element_f64(arr: i64, index: i64) -> f64 {
    js_array_get_f64(arr as *const ArrayHeader, index as u32)
}

/// Fast-path array element access: skips all polymorphic registry checks
/// (buffer, set, map). Only does bounds checking and element access.
/// Use when the codegen KNOWS the pointer is a plain Array (not Map/Set/Buffer).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_get_f64_unchecked(arr: *const ArrayHeader, index: u32) -> f64 {
    let cleaned = clean_arr_ptr(arr);
    if cleaned.is_null() {
        // #7574: array-like OBJECT receiver — see `js_array_get_f64`.
        if let Some(value) = crate::array::subclass::array_subclass_fast_index_get_raw(arr, index) {
            return value;
        }
        if crate::array::subclass::array_object_receiver(arr).is_some() {
            return js_array_get_f64(arr, index);
        }
        if let Some(value) = non_array_receiver_index_get(arr, index) {
            return value;
        }
        // `null[i]` / `undefined[i]` behind an Array annotation arrives as the
        // masked word 0x2 / 0x1: node's TypeError. Asked on this arm only.
        nullish_receiver_index_get(arr, index);
        return f64::NAN;
    }
    let arr = cleaned;
    // Index accessors / custom attrs installed via `Object.defineProperty`
    // need the descriptor-aware getter.
    if unsafe { array_has_element_descriptors_resolved(arr) } {
        return js_array_get_f64(arr, index);
    }
    const TAG_UNDEFINED_F64: f64 = f64::from_bits(0x7FFC_0000_0000_0001u64);
    unsafe {
        let length = (*arr).length;
        if index >= length {
            return array_oob_prototype_get(arr as usize, index);
        }
        // Sparse consult only when the index is past the dense backing store:
        // `array_sparse_index_property_get` always returns None below capacity,
        // so checking capacity first keeps the dense hot path call-free.
        if index >= (*arr).capacity {
            if let Some(value) = array_sparse_index_property_get(arr, index) {
                return value;
            }
            return array_oob_prototype_get(arr as usize, index);
        }
        let elements_ptr =
            crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64;
        let raw = *elements_ptr.add(index as usize);
        // Issue #323: translate HOLE sentinel (set by `new Array(n)`) back to
        // `undefined`. The sentinel is internal — user code only ever sees
        // TAG_UNDEFINED for unset slots.
        if raw.to_bits() == crate::value::TAG_HOLE {
            return TAG_UNDEFINED_F64;
        }
        raw
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_numeric_get_f64_unboxed(arr: *mut ArrayHeader, index: u32) -> f64 {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return js_array_get_f64(arr, index);
    }

    // Hot path for guarded raw-f64 arrays. The typed-feedback guard already
    // proved this receiver is a non-forwarded plain Array with raw numeric
    // layout, so keep the helper leaf-small: avoid re-running the expensive
    // rebuild/descriptor path on every indexed read in numeric loops.
    // SAFETY: the clean above resolved this exact live head and no safepoint
    // has intervened.
    let flags = unsafe { array_object_flags_resolved(arr) };
    unsafe {
        if flags & crate::gc::GC_ARRAY_RAW_F64_LAYOUT != 0
            && !array_has_element_descriptors_resolved(arr)
            && index < (*arr).length
        {
            let elements_ptr =
                crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64;
            return *elements_ptr.add(index as usize);
        }

        if let Some(value) = array_numeric_raw_f64_get(arr, index) {
            return value;
        }
    }
    js_array_get_f64(arr, index)
}

/// One step of an index walk over an array (%ArrayIteratorPrototype%.next):
/// the element at `index`, or `None` once `index` reaches the length, which is
/// read again at this step. `value` is the NaN-boxed array. A live dense array
/// answers both from the one header read [`js_array_get_f64`] takes anyway;
/// every other receiver goes through [`js_array_length`] and
/// [`js_array_get_f64`].
pub(crate) fn array_step_get(value: f64, index: u32) -> Option<f64> {
    let bits = value.to_bits();
    if let Some(header) = crate::value::addr_class::pointer_value_header(bits) {
        let raw = (bits & crate::value::POINTER_MASK) as *const ArrayHeader;
        if crate::gc_type_is_array!(header.obj_type)
            && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            && unsafe { (*raw).length <= (*raw).capacity }
        {
            if index >= unsafe { (*raw).length } {
                return None;
            }
            // SAFETY: a live, unforwarded dense array; nothing intervened.
            return Some(unsafe { array_get_resolved(raw, index) });
        }
    }
    let arr = crate::value::js_nanbox_get_pointer(value) as *const ArrayHeader;
    if index >= js_array_length(arr) {
        return None;
    }
    Some(js_array_get_f64(arr, index))
}

/// Get an element from an array by index (returns f64)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_get_f64(arr: *const ArrayHeader, index: u32) -> f64 {
    #[cfg(test)]
    ELEMENT_ACCESSOR_CALLS.with(|c| c.set(c.get().wrapping_add(1)));

    // A POINTER_TAG receiver names a GC-headed object (honest pointers): a
    // live dense array answers from its one header read, which the full
    // path below would otherwise re-derive three times.
    if let Some(header) = crate::value::addr_class::pointer_value_header(arr as u64) {
        let raw = ((arr as u64) & crate::value::POINTER_MASK) as *const ArrayHeader;
        if crate::gc_type_is_array!(header.obj_type)
            && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            && unsafe { (*raw).length <= (*raw).capacity }
        {
            // SAFETY: a live, unforwarded dense array; nothing intervened.
            return unsafe { array_get_resolved(raw, index) };
        }
    }

    // Issue #179 Phase 5: lazy fast path — must run BEFORE
    // `clean_arr_ptr` because that helper force-materializes a lazy
    // pointer into a regular ArrayHeader. For the common read-only
    // shape (`parsed[i]` on a lazy result), force-materializing the
    // whole tree on first access dominates the workload; the sparse
    // per-element cache only materializes the touched subtree.
    //
    // Same tag-strip pattern as `js_array_length`: v0.5.206 added a
    // lazy guard in `clean_arr_ptr` that force-materializes, but
    // for the sparse-cache path we want to keep the LazyArrayHeader
    // around so the cache persists across calls. Strip the NaN-box
    // tag manually and check obj_type without going through the
    // clean-and-validate helper.
    let raw_ptr = {
        let bits = arr as u64;
        let top16 = bits >> 48;
        if top16 >= 0x7FF8 {
            if top16 == 0x7FFC {
                return f64::NAN;
            }
            (bits & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader
        } else {
            arr
        }
    };
    unsafe {
        // #11875: the floor is the handle band, not one page. A Proxy held in
        // a `T[]` binding (`sum(new Proxy(arr, {}))`) arrives as a masked
        // proxy id in the handle band, which the old
        // `GC_HEADER_SIZE + 0x1000` floor let through to a header read from
        // unmapped memory (SIGSEGV). Still a single compare.
        if crate::value::addr_class::is_above_handle_band(raw_ptr as usize) {
            let gc_header =
                (raw_ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            if (*gc_header).obj_type == crate::gc::GC_TYPE_OVERFLOW {
                // An object's overflow read as its key list: a tombstone (and
                // an unnamed fixed slot of the prefix) is the hole marker,
                // which reads back as undefined exactly as a key array's hole
                // does (#323), so every key-list reader skips it.
                let t = raw_ptr as *const crate::object::overflow::Table;
                let key = if index < (*t).length {
                    *crate::object::overflow::key_at(t, index)
                } else {
                    crate::value::TAG_UNDEFINED
                };
                return f64::from_bits(if key == crate::value::TAG_HOLE {
                    crate::value::TAG_UNDEFINED
                } else {
                    key
                });
            }
            if (*gc_header).obj_type == crate::gc::GC_TYPE_LAZY_ARRAY {
                let lazy = raw_ptr as *mut crate::json_tape::LazyArrayHeader;
                if (*lazy).magic == crate::json_tape::LAZY_ARRAY_MAGIC {
                    let value = crate::json_hooks::lazy_get(lazy, index);
                    return f64::from_bits(value.bits());
                }
            }
        }
    }

    // #7765: ONE `GcHeader` read gates both collection probes and, after the
    // array-only funnel, supplies the descriptor flags which
    // `array_object_flags` used to re-derive through a second `clean_arr_ptr`
    // and a second header read. On `gc-handoff/apps/asyncpipe_big.ts` this call
    // site was 76% of all `is_registered_set` samples and 82% of all
    // `is_registered_map` ones — both registries are non-empty there, so the
    // #7474 latch is armed and each probe really resolves a thread-local and
    // hashes on every ordinary-array element read unless this tag gates it.
    //
    // The tag answers because every registered `Map`/`Set` IS its
    // `arena_alloc_gc(_, _, GC_TYPE_MAP|GC_TYPE_SET)` header, and it is
    // ABA-proof: recycling the address into anything else rewrites the tag
    // before the new pointer is handed out. That is exactly what an
    // address-keyed negative memo could not offer (#7755).
    //
    // A header-less Buffer/TypedArray can expose allocator bookkeeping here,
    // but a coincidental collection tag is harmless: the authoritative
    // registry answers false, and those receivers are routed below.
    //
    // #8060: #8041 correctly made `clean_arr_ptr` reject every tracked
    // non-array. Map/Set indexed reads are an intentional array-like dispatch,
    // though, so classify them before that strict array-only funnel — matching
    // `js_array_length`. The managed-header tag only selects which authority to
    // ask; the registry remains the liveness/layout proof.
    let receiver_tag = array_receiver_gc_tag(raw_ptr);
    // A host-heap collection carries the same Map/Set tag but fails the
    // arena registry proof; its indexed read is the ordinary [[Get]] of its
    // own properties and creation-realm chain. Only tagged receivers ask.
    #[cfg(feature = "native-host-objects")]
    if matches!(
        receiver_tag.0,
        crate::gc::GC_TYPE_SET | crate::gc::GC_TYPE_MAP
    ) {
        if let Some(value) = host_collection_index_get(raw_ptr, index) {
            return value;
        }
    }
    if receiver_tag.0 == crate::gc::GC_TYPE_SET && crate::set::is_registered_set(raw_ptr as usize) {
        // #9462: go through the collection's own live-index accessor instead of
        // indexing the raw element buffer. Raw slots run `0..used` while `size`
        // is the LIVE count, so after any `.delete()` this arm returned the
        // TOMBSTONE itself — a bare `TAG_HOLE` with none of the translation the
        // plain-array arm below performs (`typeof s[0]` said "number",
        // `String(s[0])` said "NaN") — and its `0..size` bound also stopped
        // short of the live tail. `js_set_value_at` compacts when
        // `used != size`, after which raw index == live index again; it is the
        // same accessor `console.table` and the Set iterators already use.
        return crate::set::js_set_value_at(raw_ptr as *const crate::set::SetHeader, index);
    }
    if receiver_tag.0 == crate::gc::GC_TYPE_MAP && crate::map::is_registered_map(raw_ptr as usize) {
        // Same defect, same fix. This arm exposes the entry KEY at a raw pair
        // index; `js_map_entry_key_at` is its live-index twin.
        return crate::map::js_map_entry_key_at(raw_ptr as *const crate::map::MapHeader, index);
    }

    // A %TypedArray% receiver reaching the generic element read (an untyped
    // `mask[i]` on a `Uint32Array` field) must not pay `clean_arr_ptr`'s tracked-allocation
    // resolver, a guaranteed miss for a typed array, before the registry probe below can
    // route it. The managed header tag already read above selects the typed authority first;
    // the registry remains the liveness/layout proof, exactly as for Map/Set.
    if crate::gc::is_typed_array_type(receiver_tag.0)
        && crate::typedarray_hook_slots::lookup_typed_array_kind(raw_ptr as usize).is_some()
    {
        return crate::typedarray_hook_slots::js_typed_array_get(
            raw_ptr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            index as i32,
        );
    }

    // An ordinary-object receiver (the object-backed `class X extends Array`
    // instance — the wolf-ecs `Archetype` behind `packed[sparse[x]]`) can
    // never be an `ArrayHeader`, so `clean_arr_ptr`'s tracked-allocation
    // resolver is a guaranteed miss for it. Ask the exact dense-subclass
    // proof first; it re-validates the object header itself. Every rejected
    // case (holes, descriptors, prototype overrides, spilled/unknown layouts)
    // still reaches the complete resolver and spec-generic `Get` below.
    if crate::gc_type_is_object!(receiver_tag.0) {
        if let Some(value) = crate::array::subclass::array_subclass_fast_index_get_raw(arr, index) {
            return value;
        }
        // A host WeakMap/WeakSet or collection iterator is an object cell:
        // its read is its own [[Get]], never the array resolver below.
        #[cfg(feature = "native-host-objects")]
        if let Some(value) = host_collection_index_get(raw_ptr, index) {
            return value;
        }
    }

    let cleaned = clean_arr_ptr(arr);
    if cleaned.is_null() {
        // #11875: a Proxy held in a `T[]`-annotated binding. Its element read
        // is the proxy's `[[Get]]` (the `get` trap, else the target), the same
        // route `js_array_length` takes for its `length`.
        if let Some(proxy) = array_ptr_as_proxy(arr) {
            return crate::proxy_hooks::proxy_get(proxy, index as f64);
        }
        // #7574: `a[i]` on a `class X extends Array` instance held in a
        // `T[]`-annotated binding. Read the object's indexed property through
        // the spec-generic `Get`, not the `ObjectHeader` words.
        if let Some(value) = crate::array::subclass::array_subclass_fast_index_get_raw(arr, index) {
            return value;
        }
        if let Some(recv) = crate::array::subclass::array_object_receiver(arr) {
            return crate::array::subclass::array_object_index_get(recv, index);
        }
        // Any other object behind a `T[]` site: its ordinary [[Get]].
        if let Some(value) = non_array_receiver_index_get(arr, index) {
            return value;
        }
        // `null[i]` / `undefined[i]` behind an Array annotation arrives as the
        // masked word 0x2 / 0x1: node's TypeError. Asked on this arm only.
        nullish_receiver_index_get(arr, index);
        return f64::NAN;
    }
    let arr = cleaned;
    // #10694: a `GC_TYPE_ARRAY` header can never be a registered buffer or
    // typed array — every registration carries its own GC object type — so a
    // plain array must not pay the thread-local registry probes. The
    // iteration helpers already gate on this; the indexing path did not, and
    // on a `tsc --noEmit` of a two-line file that cost **79.7 M**
    // `is_registered_buffer` probes for a process that registers **9**
    // buffers, hitting 90 times. One already-warm GC-header byte read and an
    // integer compare replace them.
    if super::header::receiver_may_be_registered_exotic(arr) {
        // Check if this is actually a TypedArray — dispatch through typed array helper
        if crate::typedarray_hook_slots::lookup_typed_array_kind(arr as usize).is_some() {
            return crate::typedarray_hook_slots::js_typed_array_get(
                arr as *const crate::typedarray_hook_slots::TypedArrayHeader,
                index as i32,
            );
        }
        // Check if this is actually a buffer (Uint8Array) — read individual bytes
        if crate::buffer::is_registered_buffer(arr as usize) {
            let byte_val = crate::buffer::js_buffer_get(
                arr as *const crate::buffer::BufferHeader,
                index as i32,
            );
            return byte_val as f64;
        }
    }
    // SAFETY: the clean and exotic dispatch above resolved a live real
    // array, and no allocation or safepoint intervened.
    unsafe { array_get_resolved(arr, index) }
}

/// The host collection read of `raw[index]`, asked only from a receiver
/// classification arm (a collection tag, or an object cell). `None` for a
/// receiver that is no host-heap collection.
#[cfg(feature = "native-host-objects")]
#[cold]
#[inline(never)]
fn host_collection_index_get(raw: *const ArrayHeader, index: u32) -> Option<f64> {
    let receiver = crate::value::js_nanbox_pointer(raw as i64);
    crate::object::global_this::host_collection_intrinsics::get_property(
        receiver,
        index as f64,
        receiver,
    )
}

/// The indexed Get implementation after the caller has resolved a real array.
/// Shared by the polymorphic entry and generic array-like operations, which
/// already performed `as_real_array` and must not classify that head twice.
///
/// # Safety
/// `arr` is a live non-forwarded real array returned by `clean_arr_ptr`, and
/// `flags` is its current header flag word. No collection may intervene
/// between those reads and this call. Getter and prototype dispatch happen
/// only after the last direct use of that pointer.
#[inline]
pub(super) unsafe fn array_get_resolved(arr: *const ArrayHeader, index: u32) -> f64 {
    // EK §5: a read below the prefix relies on its slot being plain data.
    crate::array::ek_debug_verify_read(arr, index as usize);
    // #6748 grind: per-array flag, not the process-global gate (see
    // `array_has_own_index`) — this probe allocated two Strings on EVERY
    // checked element read once any descriptor existed process-wide, which
    // taxed every internal keys_array walk (`in`, defineProperty, Object.keys).
    if array_has_element_descriptors_resolved(arr) {
        if let Some(value) = proto_chain::array_index_accessor_get(
            arr,
            index,
            crate::value::js_nanbox_pointer(arr as i64),
        ) {
            return value;
        }
    }
    // JS spec: out-of-bounds array access returns `undefined`, not NaN.
    // This matters for destructuring defaults (`const [a, b, c = 30] = [1, 2]`)
    // where the `?? fallback` must see TAG_UNDEFINED, not NaN.
    unsafe {
        let length = (*arr).length;
        if index >= length {
            // Out of bounds: fall through to `Array.prototype[index]` (gated;
            // see `array_oob_prototype_get`). Common case is one atomic load.
            return array_oob_prototype_get(arr as usize, index);
        }
        // Capacity check first: the sparse helper always returns None below
        // capacity, so the dense hot path stays call-free (#4648 put the
        // sparse consult unconditionally first — +28% on 04_array_read).
        if index >= (*arr).capacity {
            if let Some(value) = array_sparse_index_property_get(arr, index) {
                return value;
            }
            return array_oob_prototype_get(arr as usize, index);
        }
        let elements_ptr =
            crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64;
        let raw = *elements_ptr.add(index as usize);
        // Issue #323: translate HOLE sentinel back to `undefined` (see
        // `js_array_alloc_with_length` for context). Per OrdinaryGet a hole
        // falls through to the prototype chain — a custom array prototype or
        // an `Array.prototype[i]` element shows through (test262
        // concat/S15.4.4.4_A3_T2 reads `a[2]` with a hole at 2). Both probes
        // are gated (registry lookup / relaxed atomic) so the dense hot path
        // is unchanged.
        if raw.to_bits() == crate::value::TAG_HOLE {
            // #9192: `array_oob_prototype_get` classifies every recorded custom-`[[Prototype]]` shape
            // (array / ordinary object / explicit null) behind the same latch, so a plain-object
            // prototype fills the hole too.
            return array_oob_prototype_get(arr as usize, index);
        }
        raw
    }
}

/// Relaxed read of the `Array.prototype`-has-indexed-properties flag, for the
/// typed-feedback guards (a polluted prototype invalidates the raw-slot fast
/// path: holes must read through the chain).
pub(crate) fn array_prototype_has_index_flag() -> bool {
    ARRAY_PROTO_HAS_INDEX.load(Ordering::Relaxed)
}

/// Fast-path array element write: skips all polymorphic registry checks
/// (buffer). Only does bounds checking and element write.
/// Use when the codegen KNOWS the pointer is a plain Array (not Buffer).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_f64_unchecked(arr: *mut ArrayHeader, index: u32, value: f64) {
    let cleaned = clean_arr_ptr_mut(arr);
    if cleaned.is_null() {
        non_array_receiver_index_set(arr, index, value, false);
        return;
    }
    let arr = cleaned;
    // SAFETY: the clean above resolved this exact live head and no safepoint
    // has intervened.
    let flags = unsafe { array_object_flags_resolved(arr) };
    if flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
        return;
    }
    // Index accessors / non-writable attrs need the descriptor-aware setter.
    if array_has_element_descriptors(arr) {
        js_array_set_f64_extend(arr, index, value);
        return;
    }
    unsafe {
        let length = (*arr).length;
        if index >= length {
            return;
        }
        if index >= (*arr).capacity {
            array_sparse_index_property_set(arr, index, value);
            return;
        }
        // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout
        // note and write barrier as part of the slot write.
        store_array_slot_resolved(arr, index as usize, value, flags);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_numeric_set_f64_unboxed(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> i32 {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return 0;
    }

    // SAFETY: the clean above resolved this exact live head and no safepoint
    // has intervened.
    let flags = unsafe { array_object_flags_resolved(arr) };
    if flags & crate::gc::OBJ_FLAG_FROZEN != 0
        || unsafe { array_has_element_descriptors_resolved(arr) }
    {
        return 0;
    }

    // Hot path for the codegen's guarded numeric-array store. Raw-f64 arrays
    // are pointer-free, so an in-bounds numeric overwrite can update the
    // payload directly without per-slot layout notes or revalidating/rebuilding
    // the whole layout on every iteration. Preserve the helper fallback for
    // direct runtime calls and arrays that have not been converted yet.
    unsafe {
        if index < (*arr).length && flags & crate::gc::GC_ARRAY_RAW_F64_LAYOUT != 0 {
            let Some(number) = value_bits_to_number(value.to_bits()) else {
                clear_array_numeric_layout(arr);
                return 0;
            };
            let elements_ptr =
                crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
            // GC_STORE_AUDIT(POINTER_FREE): RawF64-layout payload slot —
            // `number` is a plain f64, never a NaN-boxed pointer, so no
            // write barrier is needed.
            ptr::write(elements_ptr.add(index as usize), number);
            return 1;
        }

        if array_numeric_raw_f64_set_inbounds(arr, index, value) {
            return 1;
        }
    }
    0
}

// These raw numeric-array helpers are called from generated code, so release/LTO
// builds may otherwise internalize and strip the `#[unsafe(no_mangle)]` exports.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ARRAY_NUMERIC_GET_F64_UNBOXED: extern "C" fn(*mut ArrayHeader, u32) -> f64 =
    js_array_numeric_get_f64_unboxed;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ARRAY_NUMERIC_SET_F64_UNBOXED: extern "C" fn(*mut ArrayHeader, u32, f64) -> i32 =
    js_array_numeric_set_f64_unboxed;

/// Set an element in an array by index
/// Note: This does NOT extend the array if index >= length
#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_f64(arr: *mut ArrayHeader, index: u32, value: f64) {
    let cleaned = clean_arr_ptr_mut(arr);
    if cleaned.is_null() {
        non_array_receiver_index_set(arr, index, value, false);
        return;
    }
    let arr = cleaned;
    // #10694: a `GC_TYPE_ARRAY` header can never be a registered buffer or
    // typed array — every registration carries its own GC object type — so a
    // plain array must not pay the thread-local registry probes. The
    // iteration helpers already gate on this; the indexing path did not, and
    // on a `tsc --noEmit` of a two-line file that cost **79.7 M**
    // `is_registered_buffer` probes for a process that registers **9**
    // buffers, hitting 90 times. One already-warm GC-header byte read and an
    // integer compare replace them.
    if super::header::receiver_may_be_registered_exotic(arr) {
        // Check if this is actually a buffer (Uint8Array) — write individual bytes
        if crate::buffer::is_registered_buffer(arr as usize) {
            crate::buffer::js_buffer_set_value(
                arr as *mut crate::buffer::BufferHeader,
                index as i32,
                value,
            );
            return;
        }
        // Check if this is a typed array — route through per-kind store.
        if crate::typedarray_hook_slots::lookup_typed_array_kind(arr as usize).is_some() {
            crate::typedarray_hook_slots::js_typed_array_set(
                arr as *mut crate::typedarray_hook_slots::TypedArrayHeader,
                index as i32,
                value,
            );
            return;
        }
    }
    // SAFETY: the clean above resolved this exact plain-array head; the
    // Buffer/TypedArray exits precede this direct header read.
    let flags = unsafe { array_object_flags_resolved(arr) };
    if flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
        return;
    }
    unsafe {
        let length = (*arr).length;
        if index >= length {
            return;
        }
        if index >= (*arr).capacity {
            array_sparse_index_property_set(arr, index, value);
            return;
        }
        // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout
        // note and write barrier as part of the slot write.
        store_array_slot_resolved(arr, index as usize, value, flags);
    }
}

/// Strict-mode `arr[i] = v` — the user-visible element assignment, i.e.
/// `Set(O, ToString(i), v, true)` (PutValue with `Throw = true`). On a frozen
/// array this must throw a **TypeError** instead of silently no-oping: writing
/// an existing index is a read-only violation; adding a new index (or writing
/// any index of a sealed / preventExtensions'd array past its length) is a
/// not-extensible violation.
///
/// Kept separate from `js_array_set_f64_extend` so the *internal* callers of the
/// latter — `Object.defineProperty(arr, i, …)` (which uses it as a raw
/// `[[DefineOwnProperty]]` slot-writer after clearing attrs),
/// `polymorphic_index`, and freshly-allocated runtime arrays — retain their
/// silent, non-throwing contract. Only the `arr[i] = v` assignment codegen
/// (`index_set` / `index` / `field_set_by_name`) routes here.
/// test262 built-ins/Array element/add on frozen|sealed|non-extensible.
/// Strict-mode guard for a would-be `arr[index] = v` element write: throws the
/// spec `Set`-with-`Throw` TypeError when an own data descriptor is read-only,
/// an accessor has no setter, `length` is read-only and would grow, the array
/// is frozen, or a non-extensible array would gain a new element. No-op for
/// writable slots, buffers, and typed arrays (which own their store semantics).
/// Shared by the strict element-write entry points.
#[inline]
pub(crate) fn array_strict_index_write_guard(arr: *mut ArrayHeader, index: u32) {
    let clean = clean_arr_ptr_mut(arr);
    if clean.is_null()
        || (super::header::receiver_may_be_registered_exotic(clean as *const ArrayHeader)
            && (crate::buffer::is_registered_buffer(clean as usize)
                || crate::typedarray_hook_slots::lookup_typed_array_kind(clean as usize).is_some()))
    {
        return;
    }
    // SAFETY: `clean_arr_ptr_mut` returned this live plain-array head and the
    // registry exits above exclude the compatible header-less receivers.
    let flags = unsafe { array_object_flags_resolved(clean) };
    array_strict_index_write_guard_resolved(clean, index, flags);
}

/// Strict element-write policy check for a live plain array whose header word
/// the caller already owns. This contains no Perry allocation or safepoint, so
/// the same resolved pointer and flags remain valid for the following store.
#[inline]
fn array_strict_index_write_guard_resolved(clean: *mut ArrayHeader, index: u32, flags: u16) {
    let length = unsafe { (*clean).length };

    // A descriptor-bearing array is rare, so keep all key construction and
    // side-table probes off the ordinary dense-array path. An accessor with a
    // setter remains writable even when the object is frozen; return early and
    // let `js_array_set_f64_extend` invoke it. Every other rejected descriptor
    // must throw here because that lower-level helper deliberately retains a
    // silent contract for internal DefineOwnProperty callers.
    if array_has_element_descriptors(clean) {
        let key = index.to_string();
        if let Some(accessor) = crate::object::get_accessor_descriptor(clean as usize, &key) {
            if accessor.set == 0 {
                throw_frozen_array_index_write(index);
            }
            return;
        }
        if crate::object::get_property_attrs(clean as usize, &key)
            .is_some_and(|attrs| !attrs.writable())
        {
            throw_frozen_array_index_write(index);
        }
        if index >= length
            && crate::object::get_property_attrs(clean as usize, "length")
                .is_some_and(|attrs| !attrs.writable())
        {
            crate::collection_iter::throw_type_error(
                "Cannot assign to read only property 'length' of object '[object Array]'",
            );
        }
    }

    if index < length {
        if flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
            throw_frozen_array_index_write(index);
        }
        // `length` includes holes. Filling one creates a new own property, so
        // sealed/preventExtensions arrays must reject it even though the index
        // is numerically in bounds. This probe is confined to the already-cold
        // restricted-object branch.
        if flags & (crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND) != 0
            && !unsafe { array_has_own_index(clean, index) }
        {
            throw_array_not_extensible_add(index);
        }
    } else if flags
        & (crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND)
        != 0
    {
        // New index on a non-extensible array: cannot add the property.
        throw_array_not_extensible_add(index);
    }
}

/// Fast lane for the dominant element-store shape: a plain number written
/// into an in-bounds slot of a live, unrestricted array whose GC layout is
/// either pointer-free or tag-scanned.
///
/// The general path resolves the receiver through the tracked-header
/// classifier, probes two registries, roots both operands in a handle scope,
/// canonicalizes the value, and then funnels the slot write through the
/// layout note and the write barrier. For this shape every one of those steps
/// is provably a no-op, so it is answered here with a handful of header
/// tests: the receiver is validated the same way `clean_arr_ptr` starts
/// (tag strip, address band) and is then required to sit on a page the arena
/// owns (`classify_heap_generation`, the cached lookup the write barrier
/// itself relies on) before its header is read. Everything else — forwarded
/// stubs, descriptors, frozen/sealed/non-extensible arrays, side-mask or typed
/// or element-shape layouts, typed arrays and buffers, out-of-range indices,
/// tagged or NaN values, `Array.prototype` — returns `false` untouched and
/// takes the general path exactly as before.
///
/// A plain double needs no numeric canonicalization (it is already the raw
/// `f64` the raw-f64 layout stores), cannot be a heap pointer (no barrier, no
/// pointer-mask update), and keeps a pointer-free or tag-scanned layout valid.
#[inline]
pub(crate) unsafe fn try_strict_dense_number_store(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> Option<*mut ArrayHeader> {
    let value_bits = value.to_bits();
    // A plain double or an INT32 box (`value_bits_to_number` already refuses
    // the class-reference values that share that tag). NaN keeps the general
    // path so its canonical encoding stays in one place.
    let Some(number) = super::header::value_bits_to_number(value_bits) else {
        return None;
    };
    if number.is_nan() {
        return None;
    }
    let raw = super::honest_word::arena_object_of_word(arr as u64)?;
    let mut raw = raw;
    let mut header = (raw - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*header).obj_type) {
        return None;
    }
    if (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        // An alias that kept a growth stub (the resolver path-compresses
        // longer chains to one edge): follow it once, re-proving the target
        // exactly like the stub. Anything else stays on the full resolver.
        let target = crate::gc::forwarding_address(header) as usize;
        if target < crate::gc::GC_HEADER_SIZE
            || target % std::mem::align_of::<crate::gc::GcHeader>() != 0
            || !crate::value::addr_class::is_plausible_heap_addr(target)
            || matches!(
                crate::arena::classify_heap_generation(target),
                crate::arena::HeapGeneration::Unknown
            )
        {
            return None;
        }
        let target_header = (target - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_not_array!((*target_header).obj_type)
            || (*target_header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return None;
        }
        raw = target;
        header = target_header;
    }
    let flags = (*header)._reserved;
    // Array header bits only: for `GC_TYPE_ARRAY` the 0x1000 bit is
    // `GC_ARRAY_RAW_F64_HOLES`, not the object typed-layout flag.
    const REJECT: u16 = crate::gc::OBJ_FLAG_FROZEN
        | crate::gc::OBJ_FLAG_SEALED
        | crate::gc::OBJ_FLAG_NO_EXTEND
        | crate::gc::GC_ARRAY_ELEMENT_SHAPE
        | crate::gc::GC_LAYOUT_ALL_POINTERS;
    if flags & REJECT != 0 || array_has_element_descriptors_resolved(raw as *const ArrayHeader) {
        return None;
    }
    let layout = flags & crate::gc::GC_LAYOUT_STATE_MASK;
    if layout != crate::gc::GC_LAYOUT_POINTER_FREE && layout != 0 {
        return None;
    }
    let arr = raw as *mut ArrayHeader;
    if index >= (*arr).length || index >= (*arr).capacity {
        return None;
    }
    // No registry probes: a `GC_TYPE_ARRAY` header is never a Buffer
    // (`GC_TYPE_BUFFER`), a %TypedArray% (`GC_TYPE_TYPED_ARRAY`) or a native
    // view (`GC_TYPE_NATIVE_TYPED_VIEW`) — every registration carries its own
    // object type — so the obj_type test above already answered both. Only
    // `Array.prototype` itself still needs the address compare: an index
    // write there must flip `ARRAY_PROTO_HAS_INDEX` on the slow path.
    if raw == array_prototype_addr_if_resolved() {
        return None;
    }
    // The raw-f64 layouts store the canonical double (what the general path's
    // canonicalization and `note_array_numeric_index_write` produce); every
    // other layout keeps the value's own encoding.
    let store_bits =
        if flags & (crate::gc::GC_ARRAY_RAW_F64_LAYOUT | crate::gc::GC_ARRAY_RAW_F64_HOLES) != 0 {
            number.to_bits()
        } else {
            value_bits
        };
    let slot = super::header::array_elements_ptr(arr).add(index as usize);
    // #9220: this lane used to fill a hole directly. A hole is not an own
    // property, so an inherited setter / non-writable data descriptor must be
    // consulted before an own element can be created. A raw-f64 DENSE layout
    // proves there are no holes and keeps its bit-for-bit old hot path; every
    // other admitted layout proves ownership with the slot Perry is about to
    // overwrite.
    // #9787: the shared invalidation byte covers indexed properties on both
    // default prototypes as well as retargeted arrays. Checking only whether
    // an array was retargeted misses Array.prototype / Object.prototype
    // descriptors and lets this lane create an own element over a setter.
    // Ordinary `new Array(n)` fills still pay one relaxed load and never read
    // the old slot while all three prototype conditions remain clear.
    let may_have_holes = flags & crate::gc::GC_ARRAY_RAW_F64_LAYOUT == 0
        || flags & crate::gc::GC_ARRAY_RAW_F64_HOLES != 0;
    if array_index_fast_path_invalid_for(flags)
        && may_have_holes
        && ptr::read(slot) == crate::value::TAG_HOLE
    {
        return None;
    }
    // An UNKNOWN (tag-scanned) layout may hold a pointer in this slot: log the
    // word the store drops (SATB) while a cycle marks; one byte load otherwise.
    crate::gc::satb_pre_store(slot as *const u64);
    // GC_STORE_AUDIT(POINTER_FREE): a number never holds a heap pointer, and
    // the receiver's layout was proved pointer-free or tag-scanned above.
    ptr::write(slot, store_bits);
    Some(arr)
}

/// Exercised by the unit tests: `true` when the fast lane answered the store.

/// The strict store's third exact lane: an in-range overwrite of a slot that
/// holds a heap pointer with another heap pointer — `column[index] = record`
/// on an ECS archetype's component column, once per command.
///
/// Both number lanes decline a pointer value at their first test, and the
/// store then paid the whole tower: the registry-probing head resolver, a
/// second flag resolution, the descriptor guard, the string add-ref probe,
/// a handle scope, the prototype note and the extend path's own descriptor
/// checks, to reach the same one-slot write. The admission here is the
/// plain-number lane's receiver discipline (the same decode, magnitude,
/// alignment, plausibility and generation classification before the header
/// is read), the same integrity / descriptor / element-shape / raw-f64
/// rejections, plus what a pointer overwrite specifically needs: the head's
/// layout is not pointer-free and the old slot already holds a pointer (its
/// per-slot mask bit is therefore set, or the array is tag-scanned), so the
/// store changes no layout claim. The write itself is
/// [`store_array_slot_resolved`] — the exact layout note and write barrier
/// the general path performs — so what is skipped is bookkeeping the proven
/// shape cannot need, never a barrier. A store onto `Array.prototype` keeps
/// the general path (it must flip `ARRAY_PROTO_HAS_INDEX`).
///
/// # Safety
/// `arr` is decoded and validated before any dereference, exactly as in
/// [`try_strict_dense_number_store`].
pub(crate) unsafe fn try_strict_dense_pointer_overwrite(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> Option<*mut ArrayHeader> {
    let value_bits = value.to_bits();
    if value_bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let raw = super::honest_word::arena_object_of_word(arr as u64)?;
    let header = (raw - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*header).obj_type)
        || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let flags = (*header)._reserved;
    const REJECT: u16 = crate::gc::OBJ_FLAG_FROZEN
        | crate::gc::OBJ_FLAG_SEALED
        | crate::gc::OBJ_FLAG_NO_EXTEND
        | crate::gc::GC_ARRAY_ELEMENT_SHAPE
        | crate::gc::GC_ARRAY_RAW_F64_LAYOUT
        | crate::gc::GC_ARRAY_RAW_F64_HOLES;
    if flags & REJECT != 0 || array_has_element_descriptors_resolved(raw as *const ArrayHeader) {
        return None;
    }
    if flags & crate::gc::GC_LAYOUT_STATE_MASK == crate::gc::GC_LAYOUT_POINTER_FREE {
        return None;
    }
    let arr = raw as *mut ArrayHeader;
    if index >= (*arr).length || index >= (*arr).capacity {
        return None;
    }
    let old_bits = ptr::read(super::header::array_elements_ptr(arr).add(index as usize));
    if old_bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    if raw == array_prototype_addr_if_resolved() {
        return None;
    }
    // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout note
    // and write barrier as part of the slot write.
    super::header_gc_slots::store_array_slot_resolved(arr, index as usize, value, flags);
    Some(arr)
}

/// Exercised by the unit tests: `true` when the pointer-overwrite lane
/// answered the store.

#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_f64_extend_strict(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> *mut ArrayHeader {
    js_array_set_f64_extend_strict_impl(arr, index, value, true, false)
}

/// The same element assignment for a SLOPPY `arr[i] = v` (#9394).
///
/// ES2024 §6.2.5.7 calls `Set(O, P, V, Throw)` with `Throw =
/// IsStrictReference`, so a rejected element write is a silent no-op outside
/// strict code — for an Array exactly as for an ordinary object. Everything
/// the strict entry does to *find* the right target still runs (the dense
/// lanes, and the #9220 inherited-descriptor walk, so a prototype setter is
/// still invoked with this array as its receiver); only the rejection
/// changes from a TypeError to returning the receiver unchanged.
pub(crate) fn js_array_set_f64_extend_sloppy(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> *mut ArrayHeader {
    js_array_set_f64_extend_strict_impl(arr, index, value, false, false)
}

/// Indexed assignment after optionally completing the inherited descriptor
/// walk. `strict` is the assignment's own `Throw` flag (see
/// [`js_array_set_f64_extend_sloppy`]). `prototype_already_checked` is true
/// only for the callback from [`array_spec_set`]; it prevents a writable
/// inherited data property from recursing when the spec walk proceeds to
/// create the receiver's own element.
fn js_array_set_f64_extend_strict_impl(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
    strict: bool,
    prototype_already_checked: bool,
) -> *mut ArrayHeader {
    // #11891: a declared `T[]` receiver may be a Proxy handle rather than a
    // heap array. Its [[Set]] must run before the dense lanes inspect layout;
    // the PutValue funnel also enforces strict falsy-trap rejection.
    if let Some(proxy) = array_ptr_as_proxy(arr) {
        crate::proxy::js_put_value_set(proxy, index as f64, value, proxy, i32::from(strict));
        return arr;
    }
    // Two exact fast lanes, each storing only what the general path below
    // would store and declining every shape it cannot prove. The plain-number
    // lane (#8885) resolves the head itself, so a hit returns that head; the
    // dense-index lane (#8876) covers the remaining in-range existing-slot
    // stores. The #8885/#8876 composition on `main` had kept only the second,
    // leaving the first unreachable outside its unit tests.
    // SAFETY: the lane validates the receiver before every dereference.
    if let Some(resolved) = unsafe { try_strict_dense_number_store(arr, index, value) } {
        return resolved;
    }
    // SAFETY: as above — the lane validates the receiver before every dereference.
    if let Some(resolved) = unsafe { try_strict_dense_pointer_overwrite(arr, index, value) } {
        return resolved;
    }
    if let Some(resolved) = try_strict_dense_index_set(arr, index, value) {
        return resolved;
    }
    let clean = clean_arr_ptr_mut(arr);
    if clean.is_null()
        || (super::header::receiver_may_be_registered_exotic(clean as *const ArrayHeader)
            && (crate::buffer::is_registered_buffer(clean as usize)
                || crate::typedarray_hook_slots::lookup_typed_array_kind(clean as usize).is_some()))
    {
        // Preserve the existing polymorphic/subclass behavior on receivers
        // that are not live plain arrays. These are cold and cannot use the
        // resolved-header contract below. The guard is the *throwing* half of
        // the policy, so a sloppy assignment skips it and keeps
        // `js_array_set_f64_extend`'s silent contract.
        if strict {
            // The throwing [[Set]] of an object that is no Array at all.
            if clean.is_null() && non_array_receiver_index_set(arr, index, value, true) {
                return arr;
            }
            array_strict_index_write_guard(arr, index);
        }
        return js_array_set_f64_extend(arr, index, value);
    }

    // #9220 / #9249: only a prototype-sensitive array with no own index pays
    // the inherited [[Set]] walk. This includes both a retargeted receiver and
    // the default chain after an index is installed on `Array.prototype` or
    // `Object.prototype`. `array_custom_prototype` is the #9219 classification
    // shared with reads/HasProperty, including a Proxy prototype. Existing
    // own elements have already had every applicable dense lane above; the
    // fallback still needs the ownership check for descriptor/restricted
    // shapes that correctly declined those lanes.
    //
    // The process latches lead for the same reason they do in the
    // read/HasProperty twin: when all are clear, no inherited indexed property
    // can intercept this store and the side-table probe is skipped entirely.
    if !prototype_already_checked
        && (array_prototype_has_index_flag()
            || object_prototype_has_index_flag()
            || (crate::object::prototype_chain::array_static_proto_recorded()
                && unsafe { array_custom_prototype(clean).is_some() }))
        && unsafe { !array_has_own_index(clean, index) }
    {
        return array_spec_set(clean, index, value, strict);
    }

    // SAFETY: the clean above resolved this exact live plain-array head. The
    // guard performs no Perry allocation/safepoint, so the proof remains live
    // for the store core.
    let flags = unsafe { array_object_flags_resolved(clean) };
    if strict {
        array_strict_index_write_guard_resolved(clean, index, flags);
    }
    unsafe { js_array_set_f64_extend_resolved(clean, index, value, flags) }
}

/// Complete a strict existing-slot assignment without redispatching
/// the receiver through the guard, extending setter, layout classifier, and
/// write barrier independently.
///
/// This is deliberately narrower than the ordinary dense-array setter:
///
/// - a plain Array must have an existing own dense slot (not a hole); a dense
///   raw-f64 Number-to-Number overwrite takes the metadata-free sub-path;
/// - an object-backed Array subclass must prove the exact dense shape and a
///   writable existing numeric slot through its own guarded fast path; and
/// - frozen arrays, descriptors, growth, holes, and forwarding failures
///   decline to the unchanged strict implementation.
///
/// General values retain the ordinary numeric-layout note, element-shape note,
/// slot-layout update, and write barrier, but reuse the receiver flags already
/// read here instead of reclassifying the Array in each layer.
#[inline]
pub(crate) fn try_strict_dense_index_set(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> Option<*mut ArrayHeader> {
    let value_bits = value.to_bits();
    let number = value_bits_to_number(value_bits);
    // Complete the overwhelmingly common Number-to-Number ordinary-Array
    // overwrites from the live header and slot themselves. The generated
    // guarded store already uses this exact magnitude/header discipline; this
    // tier is for dynamic-key sites that reach the feedback helper instead
    // (notably both sparse-set number moves and ECS archetype pointer moves).
    //
    // Both values are constructively classified as Numbers, so the store
    // cannot add or remove a GC edge, change the per-slot pointer mask, demote
    // a unique string, or require a write barrier.  Requiring an existing own
    // non-hole slot plus the same frozen/descriptor/prototype guards as the
    // resolved path preserves every observable assignment case.  Forwarding,
    // growth, sparse holes, accessors and non-number values retain the complete
    // implementation below.
    if number.is_some() {
        if let Some(header) = unsafe { crate::value::addr_class::try_read_gc_header(arr as usize) }
        {
            if crate::gc_type_is_array!(header.obj_type)
                && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
                && header._reserved & crate::gc::OBJ_FLAG_FROZEN == 0
                && !unsafe { array_has_element_descriptors_resolved(arr) }
                && !super::array_index_fast_path_invalid_for(header._reserved)
            {
                unsafe {
                    let length = (*arr).length;
                    let capacity = (*arr).capacity;
                    if index < length && length <= capacity && length <= 100_000_000 {
                        let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader)
                            .cast::<f64>();
                        let slot = elements.add(index as usize);
                        let old = ptr::read(slot);
                        let old_bits = old.to_bits();
                        if let Some(new_number) = number.filter(|_| {
                            old_bits != crate::value::TAG_HOLE
                                && value_bits_to_number(old_bits).is_some()
                        }) {
                            // GC_STORE_AUDIT(POINTER_FREE): old and new were
                            // constructively decoded as ECMAScript Numbers.
                            ptr::write(slot, new_number);
                            return Some(arr);
                        }
                    }
                }
            }
        }
    }

    // Object-backed Array subclasses are rejected by `clean_arr_ptr_mut`.
    // Ask their exact shape/descriptor proof first so a hit performs only its
    // one validated-object resolution rather than two failed Array cleans.
    if let Some(number) = number {
        if crate::array::subclass::array_subclass_fast_index_set_raw(arr, index, number) {
            return Some(arr);
        }
    }

    let resolved = clean_arr_ptr_mut(arr);
    if resolved.is_null() {
        return None;
    }
    let flags = unsafe { array_object_flags_resolved(resolved) };
    if flags & crate::gc::OBJ_FLAG_FROZEN != 0
        || unsafe { array_has_element_descriptors_resolved(resolved) }
    {
        return None;
    }
    if super::array_index_fast_path_invalid_for(flags) {
        return None;
    }
    unsafe {
        if index >= (*resolved).length || index >= (*resolved).capacity {
            return None;
        }
        let elements = crate::array::array_elements_ptr(resolved as *const ArrayHeader) as *mut f64;
        if flags & crate::gc::GC_ARRAY_RAW_F64_LAYOUT != 0 {
            if let Some(number) = number {
                // GC_STORE_AUDIT(POINTER_FREE): `GC_ARRAY_RAW_F64_LAYOUT`
                // proves the retired value is a Number, and
                // `value_bits_to_number` constructively produced its
                // replacement above.
                ptr::write(elements.add(index as usize), number);
                return Some(resolved);
            }
        }

        // An in-range hole is not an existing own property: a prototype
        // accessor may intercept it and sealed/non-extensible Arrays may
        // reject creating it. The unchanged strict fallback owns that case.
        let slot = elements.add(index as usize);
        let old_bits = ptr::read(slot).to_bits();
        if old_bits == crate::value::TAG_HOLE {
            return None;
        }

        let pointer_tag = crate::value::POINTER_TAG;
        let pointer_mask = crate::value::POINTER_MASK;
        let raw_numeric_flags =
            crate::gc::GC_ARRAY_RAW_F64_LAYOUT | crate::gc::GC_ARRAY_RAW_F64_HOLES;
        if flags & raw_numeric_flags == 0
            && value_bits & crate::value::TAG_MASK == pointer_tag
            && value_bits & pointer_mask != 0
            && old_bits & crate::value::TAG_MASK == pointer_tag
            && old_bits & pointer_mask != 0
        {
            #[cfg(test)]
            STRICT_DENSE_POINTER_OVERWRITE_HITS.with(|hits| hits.set(hits.get().wrapping_add(1)));
            crate::gc::satb_pre_store(slot as *const u64);
            // GC_STORE_AUDIT(BARRIERED): old and new are constructively
            // pointer-bearing, so the slot mask is unchanged. Maintain the
            // independent element proof and the mandatory generational/SATB
            // edge.
            ptr::write(slot, value);
            crate::array::element_shape::note_element_store_resolved_flags(
                resolved,
                index as usize,
                value_bits,
                flags,
            );
            crate::gc::runtime_write_barrier_slot(resolved as usize, slot as usize, value_bits);
            return Some(resolved);
        }

        // This call does not allocate or safepoint, so the resolved receiver
        // remains live.
        crate::array::note_array_slot_resolved_flags(resolved, index as usize, value, flags);
    }
    Some(resolved)
}

/// Set an element in an array by index, extending the array if needed
/// Returns the (possibly reallocated) array pointer
/// This mimics JavaScript's arr[i] = value behavior
#[unsafe(no_mangle)]
pub extern "C" fn js_array_set_f64_extend(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
) -> *mut ArrayHeader {
    // #11891: direct/sloppy callers can also receive the masked id of a Proxy
    // bound to `T[]`. Invoke its [[Set]] instead of treating the id as an
    // invalid array and manufacturing an empty replacement.
    if let Some(proxy) = array_ptr_as_proxy(arr) {
        crate::proxy::js_put_value_set(proxy, index as f64, value, proxy, 0);
        return arr;
    }
    let cleaned = clean_arr_ptr_mut(arr);
    if cleaned.is_null() {
        // An integer-indexed receiver (a typed array or a Uint8Array buffer)
        // behind a `T[]` site: its numeric [[Set]]. The clean rejects every
        // non-`GC_TYPE_ARRAY` header (`typed_array_receiver`), so this is
        // where the receiver's header is asked.
        if crate::typedarray_props::typed_array_set_number_key(
            super::header::array_receiver_addr(arr),
            index as f64,
            value,
        ) {
            return arr;
        }
        // #7574: `a[i] = v` on a `class X extends Array` instance held in a
        // `T[]`-annotated binding. Pre-fix this stored the value into
        // `ObjectHeader.keys_array` / `.meta`. Run the object `[[Set]]` plus
        // the Array-exotic `length` maintenance, and return the ORIGINAL
        // receiver so the caller's realloc write-back keeps the binding.
        if crate::array::subclass::array_subclass_fast_index_set_raw(arr, index, value) {
            return arr;
        }
        if let Some(recv) = crate::array::subclass::array_object_receiver(arr) {
            crate::array::subclass::array_object_index_set(recv, index, value);
            return arr;
        }
        // Any other object behind a `T[]` site: its ordinary [[Set]]. The
        // caller writes the result back into its binding, so the receiver
        // itself is returned, never a fresh empty Array in its place.
        if non_array_receiver_index_set(arr, index, value, false) {
            return arr;
        }
        return js_array_alloc(0);
    }
    let arr = cleaned;
    // SAFETY: the clean above resolved this live plain-array head, and the
    // integer-indexed receivers have exited before it.
    let flags = unsafe { array_object_flags_resolved(arr) };
    unsafe { js_array_set_f64_extend_resolved(arr, index, value, flags) }
}

/// Plain-array body of [`js_array_set_f64_extend`], entered after one shared
/// ownership/forwarding proof. `flags` is the header word for `arr`.
///
/// # Safety
///
/// `arr` and `flags` must satisfy [`array_object_flags_resolved`]'s contract.
#[inline]
unsafe fn js_array_set_f64_extend_resolved(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
    flags: u16,
) -> *mut ArrayHeader {
    // If this write targets `Array.prototype`, mark the prototype as carrying an
    // indexed property so out-of-bounds element reads on ordinary arrays consult
    // it (ECMA-262 OrdinaryGet → prototype chain). Cheap no-op otherwise.
    note_array_index_write(arr as usize);
    let is_frozen = flags & crate::gc::OBJ_FLAG_FROZEN != 0;
    let blocks_extension = flags
        & (crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND)
        != 0;
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let value_handle = scope.root_nanbox_f64(value);
    unsafe {
        let length = (*arr).length;

        if index == u32::MAX {
            return arr;
        }

        // Index properties customized via `Object.defineProperty`: dispatch
        // accessor setters and honor non-writable data attributes before the
        // dense-element store. Gated on the per-array descriptor flag so the
        // common fast path pays one header-flag test.
        if array_has_element_descriptors(arr) {
            let key = index.to_string();
            if let Some(acc) = crate::object::get_accessor_descriptor(arr as usize, &key) {
                if acc.set != 0 {
                    crate::object::invoke_accessor_setter(
                        acc.set,
                        crate::value::js_nanbox_pointer(arr as i64),
                        value_handle.get_nanbox_f64(),
                    );
                }
                // The setter can move or grow its receiver. Returning the
                // pre-callback address would overwrite the caller's current
                // root with a retired address (sort's next indexed write
                // exposed this). Resolve growth only after reloading the root.
                return arr_handle.with_mut_ptr(clean_arr_ptr_mut);
            }
            if let Some(attrs) = crate::object::get_property_attrs(arr as usize, &key) {
                if !attrs.writable() {
                    return arr;
                }
            }
            // Extending past `length` requires a writable `length`.
            if index >= length {
                let len_writable = crate::object::get_property_attrs(arr as usize, "length")
                    .map(|a| a.writable())
                    .unwrap_or(true);
                if !len_writable {
                    return arr;
                }
            }
        }

        // If index is within bounds, just set it
        if index < length {
            // One integrity guard leaves ordinary writes on the same branch.
            // Filling a hole is property creation even inside length.
            if blocks_extension && (is_frozen || !array_has_own_index(arr, index)) {
                return arr;
            }
            if index >= (*arr).capacity {
                if blocks_extension {
                    return arr;
                }
                let capacity = (*arr).capacity;
                // A large pre-sized holey array has logical length but only a
                // small dense prefix. Writes at (or near) that prefix are an
                // ordinary dense fill, not sparse property creation. Grow
                // geometrically just as the extending path does. Once a true
                // far index has entered sparse storage, do not grow across it:
                // indexed reads below capacity intentionally skip the named-
                // property table, so covering it would hide the property.
                if index - capacity <= DENSE_ARRAY_GAP_LIMIT
                    && !array_has_sparse_index_properties_resolved(arr)
                {
                    let arr = js_array_grow(arr, index + 1);
                    let value = value_handle.get_nanbox_f64();
                    let store_flags = array_object_flags_resolved(arr);
                    // GC_STORE_AUDIT(BARRIERED): the resolved store performs
                    // the layout note and write barrier on the grown head.
                    store_array_slot_resolved(arr, index as usize, value, store_flags);
                    return arr;
                }
                let value = value_handle.get_nanbox_f64();
                return array_sparse_index_property_set(arr, index, value);
            }
            // GC_STORE_AUDIT(BARRIERED): the resolved store performs the
            // layout note and write barrier as part of the slot write.
            store_array_slot_resolved(arr, index as usize, value, flags);
            return arr;
        }

        if blocks_extension {
            return arr;
        }

        // Need to extend the array
        // The gap is measured from the dense store, not from `length`: a
        // sparse element or a bare `length` store leaves `length` far past
        // `capacity`, and growing across that span would cover sparse
        // elements and can exceed `ARRAY_MAX_CAPACITY`.
        let new_length = index + 1;
        if new_length > (*arr).capacity
            && new_length > MAX_DENSE_ARRAY_GROW_LENGTH
            && (index - (*arr).capacity > DENSE_ARRAY_GAP_LIMIT
                || array_has_sparse_index_properties_resolved(arr))
        {
            let value = value_handle.get_nanbox_f64();
            return array_sparse_index_property_set(arr, index, value);
        }
        let arr = if new_length > (*arr).capacity {
            js_array_grow(arr, new_length)
        } else {
            arr
        };
        let value = value_handle.get_nanbox_f64();

        // Fill any gap with TAG_HOLE so subsequent reads / iteration /
        // JSON.stringify treat them as holes (per ECMA-262 §22.1.3.30
        // step 5.b: holes serialize to "null"). Pre-fix this wrote 0.0
        // which was indistinguishable from a real numeric 0 — sparse
        // arrays serialized as `[0, 0, ...]` instead of `[null, null,
        // ...]`. Read paths translate TAG_HOLE → TAG_UNDEFINED via
        // `js_array_get_f64`'s post-#323 hole handling.
        //
        // Repsel 4a.2 (#6904): the gap fill goes through the hole-aware
        // note — TAG_HOLE is part of the raw-f64-or-holes invariant, so it
        // must not clear the layout flags the way a genuine non-numeric
        // store does. When the array carried a raw-f64 invariant before the
        // extend AND the stored value is numeric, the invariant still holds
        // afterwards: record it (dense drops to holes) instead of demoting
        // to the permanent O(n) verify walk.
        let had_raw_layout = crate::array::header::array_has_raw_f64_layout_or_holes(arr);
        for i in length..index {
            // GC_STORE_AUDIT(BARRIERED): sparse gap sentinel is layout-noted + barriered by the hole-aware note.
            crate::array::header::note_array_hole_fill_slot(arr, i as usize);
        }

        // Set the value
        // `js_array_grow` may have replaced the backing allocation, so refresh
        // the header word from the returned live head before canonicalizing.
        let store_flags = array_object_flags_resolved(arr);
        // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout
        // note and write barrier as part of the slot write.
        let value_bits = store_array_slot_resolved(arr, index as usize, value, store_flags);
        (*arr).length = new_length;
        crate::array::ek_note_published(arr, index as usize);
        if had_raw_layout
            && index > length
            && crate::array::header::value_bits_are_numeric(value_bits)
        {
            crate::array::header::demote_array_raw_f64_dense_to_holes(arr);
        }

        arr
    }
}

// `array_spec_set` stays in this module deliberately: it carries the seven
// pre-existing `get_raw_mut_ptr::<ArrayHeader>()` sites this file's
// raw-handle ceiling already covers. Moving it to a new module would read
// to `raw_handle_debt.py --no-raise-vs` as debt appearing in a module that
// did not exist at the merge base, which is a raise it refuses by design
// (#7659) even though the repository total is unchanged.
/// Spec `Set(O, ToString(index), value, Throw)` for an Array receiver. Unlike
/// the internal dense setter, this observes an inherited indexed accessor
/// before creating an own element. Array mutators use it on their exotic path
/// because a prototype setter may mutate the receiver (including freezing it
/// or making `length` non-writable) before the mutator's final length Set.
///
/// `strict` is the assignment's `Throw` argument (#9394): finding the right
/// target is the same work in both modes — an inherited setter runs either
/// way — and only a REJECTION differs, throwing in strict code and returning
/// the receiver unchanged in sloppy code. A spec-internal caller (an array
/// mutator's own `Set`) passes `true`, because those algorithms specify
/// `Throw = true` regardless of the calling code's strictness.
pub(crate) fn array_spec_set(
    arr: *mut ArrayHeader,
    index: u32,
    value: f64,
    strict: bool,
) -> *mut ArrayHeader {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return arr;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let value_handle = scope.root_nanbox_f64(value);
    let receiver =
        || crate::value::js_nanbox_pointer(arr_handle.get_raw_mut_ptr::<ArrayHeader>() as i64);
    let key = index.to_string();

    unsafe {
        if array_has_own_index(arr_handle.get_raw_mut_ptr::<ArrayHeader>(), index) {
            return js_array_set_f64_extend_strict_impl(
                arr_handle.get_raw_mut_ptr::<ArrayHeader>(),
                index,
                value_handle.get_nanbox_f64(),
                strict,
                true,
            );
        }

        // #9192: a non-array custom `[[Prototype]]` owns the whole answer — its
        // chain supplies the inherited accessor / non-writable attributes, and
        // the implicit `Array.prototype` / `Object.prototype` tail below must
        // not run. An explicit null prototype inherits nothing at all.
        let mut default_chain = true;
        let mut inherited_owner = 0usize;
        match array_custom_prototype(arr_handle.get_raw_mut_ptr::<ArrayHeader>()) {
            Some(ArrayCustomProto::Null) => default_chain = false,
            Some(ArrayCustomProto::Other(bits)) => {
                default_chain = false;
                inherited_owner = array_object_proto_index_owner(bits, &key);
            }
            Some(ArrayCustomProto::Array(proto_arr)) => {
                default_chain = false;
                inherited_owner = array_object_proto_index_owner(
                    crate::value::js_nanbox_pointer(proto_arr as i64).to_bits(),
                    &key,
                );
            }
            None => {}
        }
        if inherited_owner == 0 && default_chain {
            let proto = array_prototype_addr();
            inherited_owner = if proto != 0
                && proto != arr_handle.get_raw_mut_ptr::<ArrayHeader>() as usize
                && array_has_own_index(proto as *const ArrayHeader, index)
            {
                proto
            } else if object_prototype_has_index_flag()
                && crate::array::object_prototype_has_index_prop(index)
            {
                object_prototype_addr()
            } else {
                0
            };
        }

        // Every path that the inherited property fully handles — setter
        // invoked, or the Set rejected — leaves through the one exit below.
        // A single re-derive of the receiver serves all of them: each of these
        // arms can run JS or allocate, so the pointer has to be re-read, and
        // reading it once here rather than at three returns keeps that explicit.
        let mut handled_by_prototype = false;
        if inherited_owner != 0 {
            if let Some(accessor) = crate::object::get_accessor_descriptor(inherited_owner, &key) {
                if accessor.set == 0 {
                    // A getter-only inherited index rejects the Set. Sloppy
                    // code observes that as a no-op (#9394); strict throws.
                    if strict {
                        crate::collection_iter::throw_type_error(&format!(
                            "Cannot set property {index} which has only a getter"
                        ));
                    }
                } else {
                    crate::object::invoke_accessor_setter(
                        accessor.set,
                        receiver(),
                        value_handle.get_nanbox_f64(),
                    );
                }
                handled_by_prototype = true;
            } else if crate::object::get_property_attrs(inherited_owner, &key)
                .is_some_and(|attrs| !attrs.writable())
            {
                // A non-writable inherited data property rejects the Set
                // without creating an own element. Silent in sloppy code.
                if strict {
                    throw_frozen_array_index_write(index);
                }
                handled_by_prototype = true;
            }
        }
        if handled_by_prototype {
            return arr_handle.get_raw_mut_ptr::<ArrayHeader>();
        }

        js_array_set_f64_extend_strict_impl(
            arr_handle.get_raw_mut_ptr::<ArrayHeader>(),
            index,
            value_handle.get_nanbox_f64(),
            strict,
            true,
        )
    }
}
