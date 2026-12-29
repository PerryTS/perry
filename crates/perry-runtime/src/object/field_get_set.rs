//! Indexed and named field get/set: the inline-cache hot path
//! (`js_object_get_field_by_name`, `js_object_get_field_ic_miss`,
//! `js_object_set_field_by_name`), plus keys/values/entries/has_property
//! and the polymorphic index accessors.
//!
//! Split out of `object.rs` (issue #1103). Pure relocation — no logic
//! changes.

use super::*;

/// Property-key spelling retained while call sites migrate to the sanctioned
/// string-payload API. See [`crate::string::OwnedStringBytes`] for the GC
/// safety contract shared by all string consumers.
pub(crate) type HeapKeyBytes = crate::string::OwnedStringBytes;

/// Hidden own-field name under which a `class X extends Request/Response`
/// instance stashes the id of its underlying native Web-Fetch handle. Written
/// by the `js_request_subclass_init` / `js_response_subclass_init` super-init
/// shims (global_this.rs); read here (property forward), in
/// `native_call_method.rs` (body-method forward), and in `instanceof.rs`
/// (`x instanceof Request/Response`). A Request/Response is a registry-backed
/// native handle, not a heap object whose methods live on the JS prototype
/// chain, so a subclass instance can only reach those members via the handle.
pub(crate) const FETCH_SUBCLASS_HANDLE_FIELD: &[u8] = b"__perry_fetch_handle__";

crate::perry_thread_local! {
    static FETCH_SUBCLASS_HANDLE_ELEMENT: RuntimePrivateElement =
        RuntimePrivateElement::new(&String::from_utf8_lossy(FETCH_SUBCLASS_HANDLE_FIELD));
}

/// The private element (`RuntimePrivateElement`) a `class X extends
/// Request/Response/Headers/Blob` instance keeps its native Fetch handle in.
pub(crate) fn fetch_subclass_handle_element<R>(f: impl FnOnce(&RuntimePrivateElement) -> R) -> R {
    FETCH_SUBCLASS_HANDLE_ELEMENT.with(f)
}

crate::perry_thread_local! {
    static STREAM_SUBCLASS_HANDLE_ELEMENT: RuntimePrivateElement =
        RuntimePrivateElement::new("__perry_stream_handle__");
}

/// Hold the Web Streams handle `handle` on `owner`, a subclass instance
/// (`class X extends ReadableStream`, `… extends WritableStreamDefaultWriter`):
/// a private element, like the Fetch subclass handle, so no key listing,
/// descriptor or `in` sees it. Called by the streams provider (C ABI: the
/// stdlib archive's own copy of this crate would hold its own element).
#[unsafe(no_mangle)]
pub extern "C" fn js_stream_subclass_handle_set(owner: f64, handle: f64) -> bool {
    STREAM_SUBCLASS_HANDLE_ELEMENT.with(|e| e.set(owner, handle))
}

/// The Web Streams handle subclass instance `owner` holds; `undefined` when
/// it holds none.
#[unsafe(no_mangle)]
pub extern "C" fn js_stream_subclass_handle_get(owner: f64) -> f64 {
    STREAM_SUBCLASS_HANDLE_ELEMENT
        .with(|e| e.get(owner))
        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Has any fetch-subclass instance EVER stashed a native handle in this
/// process? `fetch_subclass_handle_id` costs a key-string alloc + a full
/// property read per call; the `in`-operator fast path (#6748) gates on this
/// flag so the overwhelmingly-common no-fetch-subclass program never pays it.
pub(crate) static FETCH_SUBCLASS_EVER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// If `obj` (a raw heap object address) is a `class X extends Request/Response`
/// instance, return the id of its underlying native fetch handle. Returns
/// `None` for any non-object / non-subclass receiver, so callers can fall
/// through to their normal dispatch unchanged.
pub(crate) unsafe fn fetch_subclass_handle_id(obj: usize) -> Option<i64> {
    // #7795: nothing has ever stashed a fetch handle, so this probe cannot
    // return `Some` — answer from the monotone flag instead of interning a key
    // string and running a full recursive `js_object_get_field_by_name`. This
    // sits on the ORDINARY-OBJECT PROPERTY-MISS path, which every `await` of a
    // plain object reaches through the spec thenable check (`Get(v, "then")`),
    // so an un-gated probe is a per-miss allocation in programs that never
    // subclass `Request`/`Response`. `FETCH_SUBCLASS_EVER` already existed for
    // the `in`-operator fast path (#6748) and is set at the single stash site
    // (`attach_fetch_handle_to_this`); this just consults it here too.
    if !FETCH_SUBCLASS_EVER.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    // #7526: classify by BAND, not by magnitude. The old floor
    // (`GC_HEADER_SIZE + 0x1000`) plus `is_valid_obj_ptr` is a magnitude test
    // only — `is_valid_obj_ptr`'s `HEAP_MIN` is 0x1000 — so every Web Fetch
    // handle id sailed through it: they live in `[0x40000, 0xE0000)`, well
    // above the floor and well below `HANDLE_BAND_MAX` (2 MiB). `new
    // Response(...)` yields id 0x40000 exactly, and `r instanceof Request`
    // reaches here, so the very first fetch handle a program allocates
    // dereferenced 0x3fff8 and took a SIGSEGV. `is_plausible_heap_addr` is the
    // canonical pairing (`is_above_handle_band && is_valid_obj_ptr`) and
    // rejects every band without touching memory.
    if !crate::value::addr_class::is_plausible_heap_addr(obj) {
        return None;
    }
    let Some(gc_header) = crate::value::addr_class::try_read_gc_header(obj) else {
        return None;
    };
    if crate::gc_type_is_not_object!(gc_header.obj_type) {
        return None;
    }
    // The handle is the instance's own private element (allocation-free:
    // a shape compare and a slot load on a hit).
    let v = JSValue::from_bits(
        fetch_subclass_handle_element(|e| e.get(crate::value::js_nanbox_pointer(obj as i64)))?
            .to_bits(),
    );
    if v.is_undefined() {
        return None;
    }
    if v.is_handle() {
        let id = v.as_handle() as i64;
        return crate::value::addr_class::is_fetch_handle_band(id as usize).then_some(id);
    }
    if v.is_pointer() {
        return None;
    }
    let id = f64::from_bits(v.bits());
    if id.is_finite() && id > 0.0 && id.fract() == 0.0 {
        Some(id as i64)
    } else {
        None
    }
}

/// Normalize a Fetch `Request`/`Response` value for a direct stdlib FFI call.
///
/// Bare Fetch values are already registry handles and pass through unchanged.
/// A userland subclass such as Next.js's `NextResponse` is a GC object whose
/// native handle lives in [`FETCH_SUBCLASS_HANDLE_FIELD`]; typed lowering used
/// to pass that object address to `js_fetch_response_*`, where it could never
/// resolve in the stdlib registry.  Recover and re-box the backing handle so
/// typed and dynamic property access share the same record.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_unwrap_handle(value: f64) -> f64 {
    let js_value = crate::value::JSValue::from_bits(value.to_bits());
    if !js_value.is_pointer() {
        return value;
    }
    let raw = crate::value::js_nanbox_get_pointer(value) as usize;
    match unsafe { fetch_subclass_handle_id(raw) } {
        Some(id) => crate::value::js_nanbox_pointer(id),
        None => value,
    }
}

/// 1 when `value` is an ordinary heap object that no native fetch handle
/// backs: a value a user-replaced `fetch` returned, whose members are its
/// own. Fetch handles and `Request`/`Response` subclass instances answer 0.
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_is_userland_object(value: f64) -> i32 {
    let js_value = crate::value::JSValue::from_bits(value.to_bits());
    if !js_value.is_pointer() {
        return 0;
    }
    let raw = crate::value::js_nanbox_get_pointer(value) as usize;
    if !crate::value::addr_class::is_plausible_heap_addr(raw) {
        return 0;
    }
    i32::from(unsafe { fetch_subclass_handle_id(raw) }.is_none())
}

/// Hidden own-field name under which a `class X extends Temporal.<Type>`
/// instance stashes the NaN-boxed pointer to its underlying Temporal cell.
/// Written by `js_fetch_or_value_super` (the runtime-value super dispatcher,
/// global_this/fetch_globals.rs) when the resolved parent is a Temporal
/// constructor; read here (getter forward), in `native_call_method.rs`
/// (method forward), and in `instanceof.rs`. A Temporal value is a NaN-boxed
/// cell that dispatches via brand arms, not a JS prototype chain, so a subclass
/// instance (a plain heap object) can only reach its members through this
/// stashed cell. Stored as a real pointer-valued field so GC keeps the cell
/// alive and rewrites the slot on evacuation. (#5587)
// Ungated: always-live property lookup compares against it (see
// `crate::temporal::hooked`), and a constant keeps nothing alive.
pub(crate) const TEMPORAL_SUBCLASS_CELL_FIELD: &[u8] = b"__perry_temporal_cell__";

/// Has any `class X extends Temporal.<Type>` instance EVER stashed a cell in
/// this process? The sibling of [`FETCH_SUBCLASS_EVER`], for the same reason:
/// `temporal_subclass_cell` costs a key-string alloc plus a full recursive
/// property read per call, and it is consulted on the ordinary-object
/// property-MISS path. Set at the single stash site
/// (`attach_temporal_cell_to_this`, `global_this/fetch_globals.rs`), which is
/// the only writer of `TEMPORAL_SUBCLASS_CELL_FIELD`. (#7795)
#[cfg(feature = "temporal")]
pub(crate) static TEMPORAL_SUBCLASS_EVER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// If `obj` (a raw heap object address) is a `class X extends Temporal.<Type>`
/// instance, return the NaN-boxed value of its stashed Temporal cell. Only an
/// OWN stash counts: an object that inherits from a subclass instance has no
/// Temporal internal slots of its own. Returns
/// `None` for any non-object / non-subclass receiver (so callers fall through
/// to their normal dispatch unchanged) or if the stashed value is somehow no
/// longer a live Temporal cell.
#[cfg(feature = "temporal")]
pub(crate) unsafe fn temporal_subclass_cell(obj: usize) -> Option<f64> {
    // #7795: see `fetch_subclass_handle_id`. No Temporal subclass instance has
    // ever stashed a cell, so this probe cannot return `Some`.
    if !TEMPORAL_SUBCLASS_EVER.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    // Reject any address that isn't a plausible heap pointer.  Proxy ids live
    // in [0xF0000, 0x100000) — they pass a naïve `>= GC_HEADER_SIZE + 0x1000`
    // check but are NOT heap pointers.  On Linux (HEAP_MIN = 0x1000) the old
    // `is_valid_obj_ptr` guard passed them too, causing a SIGSEGV when the
    // GC header was read at (proxy_id − 8).  `is_plausible_heap_addr` rejects
    // the entire handle band [0, HANDLE_BAND_MAX) unconditionally.
    if !crate::value::addr_class::is_plausible_heap_addr(obj) {
        return None;
    }
    let gc_header = (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_object!((*gc_header).obj_type) {
        return None;
    }
    let v = js_object_record_get_by_bytes(
        obj as *const ObjectHeader,
        TEMPORAL_SUBCLASS_CELL_FIELD.as_ptr(),
        TEMPORAL_SUBCLASS_CELL_FIELD.len(),
    );
    if v.is_undefined() {
        return None;
    }
    let boxed = f64::from_bits(v.bits());
    if crate::temporal::is_temporal_value(boxed) {
        Some(boxed)
    } else {
        None
    }
}

/// The Web-Fetch body-reading methods (`text`/`json`/`arrayBuffer`/`blob`/
/// `bytes`/`formData`/`clone`). On a `class X extends Request/Response`
/// instance these live on the underlying native handle, not the JS prototype
/// chain, so they must be made readable as callable VALUES (see the property
/// forward in `js_object_get_field_by_name`). Mirrors the set in
/// `native_call_method.rs` (the fused-call body-method forward).
pub(crate) fn is_fetch_subclass_body_method(name: &[u8]) -> bool {
    matches!(
        name,
        b"text" | b"json" | b"arrayBuffer" | b"blob" | b"bytes" | b"formData" | b"clone"
    )
}

pub(crate) const CLASS_ID_BOXED_NUMBER: u32 = 0xFFFF_00D0;
pub(crate) const CLASS_ID_BOXED_STRING: u32 = 0xFFFF_00D1;
pub(crate) const CLASS_ID_BOXED_BOOLEAN: u32 = 0xFFFF_00D2;
pub(crate) const CLASS_ID_BOXED_BIGINT: u32 = 0xFFFF_00D3;
pub(crate) const CLASS_ID_BOXED_SYMBOL: u32 = 0xFFFF_00D4;

// ── Topical sub-modules (issue #1103: keep every file < 2000 lines) ──
mod accessors;
pub(crate) use accessors::scan_accessor_receiver_override_root_mut;
/// #9192 array prototype/constructor slots, split out of
/// `get_field_by_name_tail.rs` for the 2000-line cap.
mod array_retargeted_proto;
mod buffer_own_prop;
pub(crate) use buffer_own_prop::{
    byte_view_inherited, view_get, view_kind_name, view_prototype_bits,
};
mod class_object_props;
mod class_object_template;
#[cfg(test)]
pub(crate) use class_object_template::js_class_evaluation_object;
pub(crate) use class_object_template::{
    CLASS_TEMPLATE_KEY, InternalKey, TemplateCell, TemplateInstance, class_object_add_internal_for,
    class_object_set_instance_layout, class_object_template_cell, evaluation_instance_layout,
    record_instance_link, set_static_method_home, static_method_value, template_instance,
};
pub(crate) use class_object_template::{
    CTOR_CAPS_KEY, js_class_evaluation_object_with_parent, js_class_object_set_ctor_caps,
};
pub(crate) mod entries_shape;
pub(crate) mod enumeration;
mod exotic_named_read;
#[cfg(test)]
mod exotic_named_read_tests;
pub(crate) mod field_ops;
mod get_field_by_name;
mod get_slow;
mod primitive_canonical_read;
pub(crate) use primitive_canonical_read::primitive_canonical_get;
mod array_canonical_read;
#[cfg(all(test, feature = "native-host-objects"))]
pub(crate) use get_field_by_name::get_field_by_name_after_site_miss;
pub(crate) use get_slow::call_getter;
pub(crate) use get_slow::get_field_by_name_of_value;
pub use get_slow::{
    js_object_get_field_nonptr, js_object_get_field_site_slow, js_object_get_field_slow,
    js_object_get_field_value, js_object_get_field_value_site, js_object_get_keyed_slow,
};
#[cfg(test)]
mod get_field_by_name_probe_tests;
mod get_field_by_name_tail;
pub(crate) mod has_property;
pub(crate) mod ic_miss;
#[cfg(test)]
#[path = "field_get_set/ic_miss_array_length_tests.rs"]
mod ic_miss_array_length_tests;
mod map_set_receiver;
#[cfg(test)]
mod map_set_receiver_tests;
#[cfg(all(test, feature = "native-host-objects"))]
mod primitive_host_read_tests;
#[cfg(test)]
mod primitive_value_read_tests;
mod probe_dispatch;
/// #9131: per-instance `[[Prototype]]` override lookup, split out of
/// `get_field_by_name_tail.rs` for the 2000-line cap.
mod prototype_override;
/// A builtin's spec `Get` as a read site: an emitted site's two words, per agent.
pub(crate) mod runtime_read_site;
#[cfg(test)]
#[path = "field_get_set/undeclared_prototype_tests.rs"]
mod undeclared_prototype_tests;

/// Size of the direct-mapped `(keys_ptr, key_hash, field_index)` inline
/// cache backing `js_object_get_field_by_name`'s slow tail.
pub(crate) const FIELD_CACHE_SIZE: usize = 1024;

/// #6759 Phase A: property-lookup inline caches, grouped as the
/// `field_lookup` field of [`crate::state::RuntimeState`]; reach them via
/// `crate::state::state().field_lookup`.
pub(crate) struct FieldLookupCaches {
    /// Fixed-size direct-mapped cache (no allocation, no HashMap): each
    /// entry stores `(keys_ptr, key_hash, field_index)`. Copied-minor
    /// nursery reset can reuse a keys-array address, so cache hits still
    /// validate the key slot before returning a field.
    pub(crate) field_cache: std::cell::UnsafeCell<[(usize, u32, u32); FIELD_CACHE_SIZE]>,
}

impl FieldLookupCaches {
    /// Initializes the caches in place: an empty entry is `(0, 0, 0)`, so a
    /// zero-filled slot already holds the empty cache and nothing is written.
    ///
    /// # Safety
    ///
    /// `slot` is valid for writes and zero-filled.
    pub(crate) unsafe fn init_in(slot: *mut Self) {
        let _ = slot;
    }
}

// Explicit named re-exports so existing `crate::object::…` / `super::…`
// paths keep resolving (a glob re-export does not reliably propagate through
// `object/mod.rs`'s `pub use field_get_set::*`), and so sibling modules can
// reach the cross-module helpers via their own `use super::*;`.
pub(crate) use accessors::{
    accessor_receiver_or, accessor_receiver_override_armed, accessor_receiver_override_begin,
    accessor_receiver_override_clear, accessor_receiver_override_end,
    accessor_receiver_override_take, array_prototype_property_value,
    debug_assert_accessor_receiver_disarmed, invoke_accessor_getter, invoke_accessor_setter,
    is_typed_array_prototype, js_object_get_key_field, object_accessor_at_with_live,
    object_field_at_with_live, object_key_field_at_with_keys, object_property_at_with_live,
    ordinary_object_prototype_property_value, own_accessor_get_by_bytes, own_data_field_by_name,
    primitive_builtin_prototype_property, primitive_object_prototype_accessor,
    primitive_tagged_prototype_property, store_object_key_field, string_index_value,
};
pub use accessors::{
    js_object_get_field, js_object_record_get_by_bytes, js_object_record_set_by_bytes,
    own_property_get_by_bytes,
};
pub(crate) use class_object_props::{
    class_evaluation_prototype_class_id, class_object_default_to_string,
    class_object_has_prototype_property, class_object_materialized_prototype,
    class_object_prototype_value, class_object_registry_serves_static, class_object_source_text,
    define_class_object_own_properties,
};
pub(crate) use enumeration::{
    canonical_array_index, canonical_array_index_bytes, ecma_own_key_order,
    instance_private_key_hidden, is_internal_runtime_key, is_internal_runtime_key_bytes,
    keys_contain_array_index, own_key_hidden_bytes, own_keys_may_hide, own_slot_hidden,
};
pub use enumeration::{
    js_for_in_begin, js_for_in_key_live, js_for_in_keys_value, js_object_entries,
    js_object_entries_value, js_object_keys, js_object_keys_value, js_object_values,
    js_object_values_value,
};
pub(crate) use field_ops::object_member_class_id;
pub use field_ops::{
    js_object_free, js_object_get_class_id, js_object_get_field_f64, js_object_set_field,
    js_object_set_field_f64, js_object_set_keys, js_object_to_value, js_value_to_object,
};
pub(crate) use get_field_by_name::class_value_get_field;
pub use get_field_by_name::js_object_get_field_by_name;
pub(crate) use get_field_by_name::primitive_number_get;
pub(crate) use get_field_by_name::primitive_tagged_get;
pub(crate) use get_field_by_name_tail::get_field_by_name_object_tail;
pub(super) use has_property::native_module_own_field_by_key;
pub(crate) use has_property::{
    WIDE_KEY_INDEX_MIN_KEYS, closure_dynamic_prop_by_key, prototype_value_has_property,
    reified_function_method_name, wide_key_index_lookup, wide_key_index_note_hit,
};
pub use has_property::{js_in_operator, js_object_has_property};
pub(crate) use ic_miss::RuntimePrivateElement;
#[cfg(test)]
pub(crate) use ic_miss::get_field_miss;
pub(crate) use ic_miss::intrinsic_private_add;
pub(crate) use ic_miss::intrinsic_private_get;
pub(crate) use ic_miss::intrinsic_private_set;
pub(crate) use ic_miss::private_lexical_brand_depth;
#[cfg(test)]
pub(crate) use ic_miss::private_lexical_brand_push;
#[cfg(test)]
pub(crate) use ic_miss::private_member_access_hints_depth;
pub(crate) use ic_miss::{
    IntrinsicPrivateReadSite, PrivateHintBrandScope, bind_primitive_proto_method_static,
    cannot_be_private_member_name, class_evaluation_of, current_private_lexical_brand_value,
    define_static_private_field, is_built_by_evaluation, note_borrowed_receiver,
    note_private_template_evaluated, private_evaluation_brand_value, private_field_of,
    private_lexical_brand_check_marks, private_lexical_brand_pop, private_lexical_brand_push_at,
    private_lexical_brand_push_for, private_lexical_brand_rebind, private_lexical_brand_unwind_to,
    private_member_access_hints_check_marks, private_member_access_hints_unwind_to,
    private_member_call_by_name, private_member_get_by_name, private_member_set_by_name,
    private_namespace_bytes, private_static_method_value, receiver_answers_without_entry,
    running_evaluation_value, scan_private_lexical_brand_roots_mut,
    stamp_private_birth_evaluation_brand, stamp_private_evaluation_brand,
    static_lexical_brand_push, take_private_method_call_hint, take_private_method_owner_hint,
    template_evaluated_again,
};
pub use ic_miss::{
    js_class_field_add, js_object_get_field_by_name_f64, js_object_get_field_by_property_id_f64,
    js_object_set_field_by_property_id, js_private_brand_add, js_private_brand_check,
    js_private_field_add, js_private_guard, js_private_guard_site, js_private_method_call,
    js_private_method_guard,
};
// The read path's spill flip, shared with the static-key store IC's ways
// (`proxy/put_value/packed_set.rs`): one encoding for both compact words.
pub(crate) use ic_miss::PACKED_SPILL_FLIP;
pub(crate) use ic_miss::PRIVATE_FRESH_EVALUATION_BRAND;
#[cfg(test)]
pub(crate) use ic_miss::{
    primitive_proto_method_name_static, test_pending_private_access_owner,
    test_push_catch_private_hint,
};

#[cfg(test)]
mod buffer_ic_miss_tests {
    use super::*;

    unsafe fn key(bytes: &[u8]) -> *const crate::StringHeader {
        crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
    }

    unsafe fn string_value_bytes(value: f64) -> Vec<u8> {
        let bits = value.to_bits();
        assert_eq!((bits >> 48) as u16, 0x7fff);
        let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as *const crate::StringHeader;
        let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        std::slice::from_raw_parts(data, (*ptr).byte_len as usize).to_vec()
    }

    #[test]
    fn secret_key_members_survive_ic_miss_for_aes_sizes() {
        let _lock = crate::gc::global_side_table_test_lock();
        unsafe {
            for len in [16usize, 24, 32] {
                let scope = crate::gc::RuntimeHandleScope::new();
                let secret = scope.root_nanbox_f64(crate::key_object::new_secret_key(
                    zeroize::Zeroizing::new(vec![7; len]),
                ));
                let member = |name: &[u8]| {
                    let name = key(name);
                    let secret = secret.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK;
                    crate::object::field_get_set::get_field_miss(
                        secret as *const ObjectHeader,
                        name,
                    )
                };
                assert_eq!(string_value_bytes(member(b"type")), b"secret");
                assert_eq!(member(b"symmetricKeySize"), len as f64);
            }
        }
    }

    /// #7526: a Web Fetch handle id is NOT a heap address, and the subclass
    /// probe must reject it by BAND before dereferencing `addr - 8`.
    ///
    /// `new Response(...)` yields handle id `FETCH_HANDLE_BAND_START` (0x40000)
    /// exactly, so `r instanceof Request` — which reaches
    /// `fetch_subclass_handle_id` — took a SIGSEGV on the first fetch handle a
    /// program allocated. The old guard was a magnitude floor plus
    /// `is_valid_obj_ptr`, whose own `HEAP_MIN` is 0x1000; every band sits
    /// above that and below `HANDLE_BAND_MAX`, so none of them were excluded.
    ///
    /// This walks the band boundaries rather than one value, so a future band
    /// added to `addr_class` without a matching guard here fails the test.
    #[test]
    fn fetch_subclass_probe_rejects_every_handle_band_without_dereferencing() {
        use crate::value::addr_class::*;
        let probes = [
            (COMMON_HANDLE_BAND_END, "fetch band start (the #7526 crash)"),
            (FETCH_HANDLE_BAND_START, "fetch band start"),
            (FETCH_HANDLE_BAND_START + 1, "inside the fetch band"),
            (FETCH_HANDLE_BAND_END - 1, "fetch band end"),
            (UI_STATE_ID_BAND_START, "ui state id band"),
            (HANDLE_BAND_MAX - 1, "last handle-band address"),
            (1, "smallest handle"),
        ];
        for (addr, what) in probes {
            assert!(
                !is_plausible_heap_addr(addr),
                "{what} ({addr:#x}) must not be classified as a heap address"
            );
            // The probe must return None WITHOUT faulting; reaching the
            // assertion at all is half the test.
            let got = unsafe { fetch_subclass_handle_id(addr) };
            assert!(
                got.is_none(),
                "{what} ({addr:#x}) must not probe as a subclass handle"
            );
        }
    }
}

#[cfg(any(test, feature = "regex-engine"))]
pub(crate) mod runtime_store_site;

#[cfg(any(test, target_os = "wasi"))]
pub(crate) use ic_miss::{
    private_lexical_brand_restore_depth, private_member_access_hints_restore_depth,
};

/// The next class-template thread token (image run).
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub(crate) fn snap_image_next_token() -> u64 {
    class_object_template::snap_image_next_token()
}
