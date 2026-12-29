//! #6009: the `toJSON` fast-negative probe — prove, with nothing but direct
//! reads, that resolving `toJSON` on a plain object through the generic
//! `js_object_get_field_by_name` dispatcher would miss, so the stringify
//! probes can skip the dispatcher (whose miss path recursively re-enters
//! itself through the subclass/prototype fallbacks) and all per-probe
//! allocations. Split out of `stringify.rs` for the 2000-line file gate.

use super::*;
use crate::JSValue;

// ─── toJSON fast-negative probe (#6009) ──────────────────────────────────────

pub(crate) const PROTO_TOJSON_DIRTY: u8 = 0;
const PROTO_TOJSON_ABSENT: u8 = 1;
const PROTO_TOJSON_PRESENT: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct ObjectProtoToJsonSignature {
    proto_addr: usize,
    keys_addr: usize,
    keys_len: u32,
    obj_flags: u16,
    class_id: u32,
    semantic_epoch: u64,
}

crate::perry_thread_local! {
    /// Address-bearing fields are comparison tokens only: they are never
    /// dereferenced from this cache. Moving GC therefore turns a prior entry
    /// into a signature miss without requiring another collector root.
    static OBJECT_PROTO_TOJSON_SIGNATURE: std::cell::Cell<Option<ObjectProtoToJsonSignature>> =
        const { std::cell::Cell::new(None) };
    #[cfg(test)]
    static OBJECT_PROTO_TOJSON_RECOMPUTES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Invalidate the cached `Object.prototype`-has-`toJSON` verdict. Called at
/// general top-level stringify entries and after every user callback the
/// stringify machinery invokes (`toJSON` / replacer). Specialized plain-data
/// entries instead validate the complete prototype signature before reuse.
#[inline]
pub(crate) fn invalidate_object_proto_tojson_state() {
    OBJECT_PROTO_TOJSON_STATE.with(|c| c.set(PROTO_TOJSON_DIRTY));
    OBJECT_PROTO_TOJSON_SIGNATURE.with(|c| c.set(None));
}

/// Scan `keys` (an object's `keys_array`) for any key that could make the
/// generic property walk resolve a `toJSON`: the key itself, or one of the
/// hidden marker fields through which `js_object_get_field_by_name` forwards
/// reads to a native backing that carries its own `toJSON` surface —
/// `class X extends Temporal.*` stash cells, `class X extends
/// Request/Response` handles, and native-module namespace objects. Returns
/// `true` (= caller must take the full slow-path resolution) on any match or
/// whenever the array doesn't look like a well-formed keys array.
pub(super) unsafe fn keys_array_may_carry_to_json(keys_view: crate::object::ObjectKeys) -> bool {
    let keys = keys_view.arr();
    let keys_addr = keys as usize;
    if keys_addr & 0x7 != 0 {
        return true;
    }
    let Some(keys_gc) = crate::value::addr_class::try_read_gc_header(keys_addr) else {
        return true;
    };
    if crate::gc_type_is_not_array!(keys_gc.obj_type) {
        return true;
    }
    // The receiver's own count; it names a prefix of the array.
    let key_count = keys_view.count() as usize;
    if key_count > (*keys).capacity as usize || key_count > (*keys).length as usize {
        return true;
    }
    // Wide objects (barrel namespaces etc.) keep the slow path, which probes
    // them through the O(1) wide-key index instead of a linear scan.
    if key_count > 4096 {
        return true;
    }
    // Keys arrays are dense inline-element arrays (built exclusively by
    // `ensure_key_in_keys_array` / the shape allocators), so read the element
    // slots raw — same layout walk `stringify_object_inner` does — instead of
    // paying the exported `js_array_get` validation per element.
    let elements =
        crate::array::array_elements_ptr(keys as *const crate::ArrayHeader) as *const f64;
    for i in 0..key_count {
        let stored = JSValue::from_bits((*elements.add(i)).to_bits());
        if key_may_carry_to_json(stored) {
            return true;
        }
    }
    false
}

/// [`keys_array_may_carry_to_json`] fused with the other question a member's
/// walk asks of the same keys — does any key need ECMA-262 index ordering
/// (`ecma_own_key_order`) — so the array is scanned once, not twice (#10696).
/// `None` when a key may carry a `toJSON` or the array is not a well-formed
/// keys array (the caller then takes the general path); otherwise whether
/// any key is a canonical array index.
unsafe fn member_keys_scan(keys_view: crate::object::ObjectKeys) -> Option<bool> {
    let keys = keys_view.arr();
    if keys.is_null() {
        return Some(false);
    }
    let keys_addr = keys as usize;
    if keys_addr & 0x7 != 0 {
        return None;
    }
    let keys_gc = crate::value::addr_class::try_read_gc_header(keys_addr)?;
    let key_count = keys_view.count() as usize;
    if crate::gc_type_is_not_array!(keys_gc.obj_type)
        || key_count > (*keys).capacity as usize
        || key_count > (*keys).length as usize
        || key_count > 4096
    {
        return None;
    }
    let elements =
        crate::array::array_elements_ptr(keys as *const crate::ArrayHeader) as *const f64;
    let mut has_index_key = false;
    let mut inline = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    for i in 0..key_count {
        let stored = JSValue::from_bits((*elements.add(i)).to_bits());
        let Some(bytes) = crate::string::js_string_key_bytes(stored, &mut inline) else {
            continue;
        };
        match bytes.first() {
            // Every marker is longer than an inline string, so testing inline
            // keys too answers exactly what `key_may_carry_to_json` does.
            Some(b't' | b'_') if key_bytes_may_carry_to_json(bytes) => return None,
            Some(first) if first.is_ascii_digit() && !has_index_key => {
                has_index_key = std::str::from_utf8(bytes)
                    .ok()
                    .and_then(crate::object::canonical_array_index)
                    .is_some();
            }
            _ => {}
        }
    }
    Some(has_index_key)
}

// All forwarding markers are longer than the inline-string representation.
// Keep the short-string and leading-byte exclusions tied to their constants.
const _: () = {
    assert!(crate::value::SHORT_STRING_MAX_LEN < b"toJSON".len());
    assert!(crate::object::FETCH_SUBCLASS_HANDLE_FIELD.len() >= b"toJSON".len());
    assert!(crate::object::FETCH_SUBCLASS_HANDLE_FIELD[0] == b'_');
    #[cfg(feature = "temporal")]
    {
        assert!(crate::object::TEMPORAL_SUBCLASS_CELL_FIELD.len() >= b"toJSON".len());
        assert!(crate::object::TEMPORAL_SUBCLASS_CELL_FIELD[0] == b'_');
    }
};

#[inline]
unsafe fn key_may_carry_to_json(stored: JSValue) -> bool {
    if !stored.is_string() {
        return false;
    }
    let header = stored.as_string_ptr();
    if header.is_null() {
        return false;
    }
    let len = (*header).byte_len as usize;
    if len < b"toJSON".len() {
        return false;
    }
    let data = crate::string::string_data(header);
    if !matches!(*data, b't' | b'_') {
        return false;
    }
    marker_bytes_may_carry_to_json(std::slice::from_raw_parts(data, len))
}

/// Reuse the marker proof when a serializer already has the key bytes.
#[inline]
pub(super) fn key_bytes_may_carry_to_json(bytes: &[u8]) -> bool {
    bytes.len() >= b"toJSON".len()
        && matches!(bytes[0], b't' | b'_')
        && marker_bytes_may_carry_to_json(bytes)
}

/// Ordinary keys do not need the long marker constants in their hot loop.
/// No verdict is retained: changed keys are read again on the next probe.
#[cold]
#[inline(never)]
fn marker_bytes_may_carry_to_json(bytes: &[u8]) -> bool {
    if bytes == b"toJSON"
        || bytes == crate::object::FETCH_SUBCLASS_HANDLE_FIELD
        || bytes == b"__module__"
    {
        return true;
    }
    #[cfg(feature = "temporal")]
    if bytes == crate::object::TEMPORAL_SUBCLASS_CELL_FIELD {
        return true;
    }
    false
}

/// Compute whether the DEFAULT `Object.prototype` — the object
/// `default_object_prototype_property_value` consults when a plain object's
/// own/recorded-prototype lookup misses — carries a `toJSON` property.
/// Conservative: any state we can't cheaply inspect reports PRESENT, which
/// only means the probe falls back to the (correct) slow path.
#[cold]
unsafe fn compute_object_proto_tojson_state() -> u8 {
    #[cfg(test)]
    OBJECT_PROTO_TOJSON_RECOMPUTES.with(|count| count.set(count.get() + 1));
    // Resolve the default `Object.prototype` once per thread and cache the
    // bits — the `Object.prototype` property is non-writable/non-configurable
    // per spec, so re-resolving per call (a globalThis generic-getter walk
    // plus a key-string allocation) buys nothing. The cached slot is a GC
    // mutable root (see `scan_parse_roots_mut`), so evacuation rewrites it.
    let mut proto_bits = CACHED_OBJECT_PROTO_BITS.with(|c| c.get());
    if proto_bits == 0 {
        let Some(resolved) = crate::object::prototype_chain::default_object_prototype_bits() else {
            // No resolvable Object.prototype: the slow path's default-proto
            // fallback would find nothing either. Not cached, so a later call
            // retries in case the builtin singleton initializes afterwards.
            return PROTO_TOJSON_ABSENT;
        };
        CACHED_OBJECT_PROTO_BITS.with(|c| c.set(resolved));
        proto_bits = resolved;
    }
    let proto_ptr = (proto_bits & POINTER_MASK) as usize;
    if !crate::value::addr_class::is_plausible_heap_addr(proto_ptr)
        || proto_ptr & 0x7 != 0
        || crate::gc_type_is_not_object!(gc_obj_type(proto_ptr as *const u8))
    {
        return PROTO_TOJSON_PRESENT;
    }
    let proto = proto_ptr as *const crate::ObjectHeader;
    // A class-linked or re-prototyped Object.prototype is out of the ordinary
    // enough to always defer to the slow path.
    if (*proto).class_id != 0
        || crate::object::prototype_chain::object_static_prototype_is_linked(proto_ptr)
    {
        return PROTO_TOJSON_PRESENT;
    }
    let keys_view = crate::object::object_keys(proto);
    let keys = keys_view.arr();
    if keys.is_null() {
        return PROTO_TOJSON_ABSENT;
    }
    if keys_array_may_carry_to_json(keys_view) {
        return PROTO_TOJSON_PRESENT;
    }
    PROTO_TOJSON_ABSENT
}

#[cfg(test)]
pub(super) fn test_reset_object_proto_tojson_recomputes() {
    OBJECT_PROTO_TOJSON_RECOMPUTES.with(|count| count.set(0));
}

#[cfg(test)]
pub(super) fn test_object_proto_tojson_recomputes() -> u64 {
    OBJECT_PROTO_TOJSON_RECOMPUTES.with(std::cell::Cell::get)
}

/// Snapshot every part of the default-prototype lookup whose change can alter
/// the negative verdict. Key-array contents can only change without changing
/// identity/length through delete or descriptor/prototype operations, all of
/// which advance the shared semantic property epoch.
unsafe fn object_proto_tojson_signature() -> Option<ObjectProtoToJsonSignature> {
    let proto_bits = CACHED_OBJECT_PROTO_BITS.with(|c| c.get());
    if proto_bits == 0 {
        return None;
    }
    let proto_addr = (proto_bits & POINTER_MASK) as usize;
    let header = crate::value::addr_class::try_read_tracked_gc_header(proto_addr)?.as_ref();
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let proto = proto_addr as *const crate::ObjectHeader;
    let keys_view = crate::object::object_keys(proto);
    let keys = keys_view.arr();
    let (keys_addr, keys_len) = if keys.is_null() {
        (0, 0)
    } else {
        let keys_addr = keys as usize;
        let keys_header = crate::value::addr_class::try_read_tracked_gc_header(keys_addr)?.as_ref();
        if crate::gc_type_is_not_array!(keys_header.obj_type)
            || keys_header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
            || keys_view.count() > (*keys).capacity
        {
            return None;
        }
        (keys_addr, keys_view.count())
    };
    Some(ObjectProtoToJsonSignature {
        proto_addr,
        keys_addr,
        keys_len,
        obj_flags: header._reserved,
        class_id: (*proto).class_id,
        semantic_epoch: crate::object::prop_plan::prop_plan_semantic_epoch(),
    })
}

/// Re-derive the same six fields as [`object_proto_tojson_signature`] and
/// compare them to `cached`, WITHOUT re-running `try_read_tracked_gc_header`'s
/// allocator-ownership proof. It answers the identical question; only the
/// *proof that the addresses are ours* is skipped, and only because a prior
/// full validation already established it for these exact addresses. The
/// cheap magnitude classification is NOT skipped: both header reads go
/// through `addr_class::try_read_gc_header`.
///
/// The ordering is the safety argument, and it is compare-then-dereference at
/// every step:
///
/// * `proto_addr` is re-read from `CACHED_OBJECT_PROTO_BITS` — a GC MUTABLE
///   root (`scan_parse_roots_mut`), so an evacuation rewrites it — and is
///   compared BEFORE anything is dereferenced. A match means the root still
///   names the very allocation `object_proto_tojson_signature` proved to be a
///   live, non-forwarded `GC_TYPE_OBJECT` when the verdict was recorded. A
///   relocation rewrites the root and lands here as a MISMATCH, which falls
///   through to the full recompute. That is the same moving-GC defence the
///   validated builder relies on, stated as a comparison instead of a probe.
/// * the keys array address is likewise re-read out of the live prototype's
///   keys slot and compared before `length` / `capacity` are touched.
/// * a header address is `addr - GC_HEADER_SIZE` for arena and malloc
///   allocations alike (`value::addr_class::classify_tracked_gc_header_with`),
///   so no address is taken FROM the cache and dereferenced: every dereference
///   is of an address just re-derived from a live root, after that address
///   compared equal to a validated one.
/// * that ordering establishes the addresses are the *validated* ones. It does
///   not establish they are addresses at all if the root is corrupted or has
///   been zeroed under us, which is why the magnitude classification stays:
///   `try_read_gc_header` rejects the handle band and out-of-range garbage
///   before `addr - GC_HEADER_SIZE` is formed, and it is the module-owned
///   predicate rather than a re-typed literal
///   (`scripts/check/addr_class_inventory.py` enforces that).
///
/// Worth 584 instructions per object visited, 260 of them the two arena-range
/// classifications this skips (#10696). Keeping the magnitude guard costs 10
/// of those back: the executed fast path is 49 instructions with a bare cast
/// and 59 with `try_read_gc_header`, at `-C opt-level=3` for
/// `aarch64-apple-darwin` — 0.7 % of the 1,472 Ir/object the memoised probe
/// costs. `try_read_gc_header_known_plausible` is deliberately NOT used here:
/// `buffer::is_small_buf_slab_addr` has been a constant `false` since the
/// 2026-07-09 slab audit, so that spelling compiles to byte-identical code to
/// the bare cast (LLVM folds the two into one symbol) — it would clear the
/// ratchet while checking nothing.
#[inline]
unsafe fn object_proto_tojson_signature_matches(cached: &ObjectProtoToJsonSignature) -> bool {
    let proto_bits = CACHED_OBJECT_PROTO_BITS.with(|c| c.get());
    if proto_bits == 0 {
        return false;
    }
    let proto_addr = (proto_bits & POINTER_MASK) as usize;
    if proto_addr != cached.proto_addr
        || crate::object::prop_plan::prop_plan_semantic_epoch() != cached.semantic_epoch
    {
        return false;
    }
    let Some(header) = crate::value::addr_class::try_read_gc_header(proto_addr) else {
        return false;
    };
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || header._reserved != cached.obj_flags
    {
        return false;
    }
    let proto = proto_addr as *const crate::ObjectHeader;
    if (*proto).class_id != cached.class_id {
        return false;
    }
    let keys_view = crate::object::object_keys(proto);
    let keys = keys_view.arr();
    let keys_addr = keys as usize;
    if keys_addr != cached.keys_addr {
        return false;
    }
    if keys_addr == 0 {
        return cached.keys_len == 0;
    }
    let Some(keys_header) = crate::value::addr_class::try_read_gc_header(keys_addr) else {
        return false;
    };
    crate::gc_type_is_array!(keys_header.obj_type)
        && keys_header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && keys_view.count() == cached.keys_len
        && keys_view.count() <= (*keys).capacity
}

#[inline]
pub(super) unsafe fn object_proto_may_have_to_json() -> bool {
    let state = OBJECT_PROTO_TOJSON_STATE.with(|c| c.get());
    if state != PROTO_TOJSON_DIRTY {
        if let Some(cached) = OBJECT_PROTO_TOJSON_SIGNATURE.with(std::cell::Cell::get) {
            if object_proto_tojson_signature_matches(&cached) {
                return state == PROTO_TOJSON_PRESENT;
            }
        }
    }
    object_proto_may_have_to_json_recompute()
}

/// Could the array `arr` (a resolved head) inherit a `toJSON` from a holder
/// other than `Object.prototype`? A re-parented array reads its own chain, and
/// `%Array.prototype%` takes new named members in a compiled program.
/// One header load and one shadow-bit load: never allocates or collects.
#[inline]
pub(super) unsafe fn array_chain_may_have_to_json(arr: *const crate::ArrayHeader) -> bool {
    crate::array::array_object_flags_resolved(arr) & crate::gc::GC_ARRAY_CUSTOM_PROTO != 0
        || !crate::object::builtin_proto::pristine(
            crate::object::builtin_proto::BuiltinProto::Array,
        )
}

#[cold]
#[inline(never)]
unsafe fn object_proto_may_have_to_json_recompute() -> bool {
    let computed = compute_object_proto_tojson_state();
    // Record under the FULLY VALIDATED signature: the cheap comparison above
    // is only sound against an entry whose addresses were once proven.
    let signature = object_proto_tojson_signature();
    if signature.is_some() {
        OBJECT_PROTO_TOJSON_STATE.with(|c| c.set(computed));
        OBJECT_PROTO_TOJSON_SIGNATURE.with(|c| c.set(signature));
    } else {
        invalidate_object_proto_tojson_state();
    }
    computed == PROTO_TOJSON_PRESENT
}

/// A published holder (including an unbuilt declared surface) may supply
/// toJSON. Empty CLASS identities are the negative shape fact.
fn class_chain_may_have_to_json_uncached(class_id: u32) -> bool {
    crate::object::shapes::identity_prototype_word(crate::object::shapes::class_identity_proto_id(
        class_id,
    )) != 0
        || crate::object::get_parent_class_id(class_id).is_some()
}

// ─── per-`class_id` chain verdict memo (#10696) ──────────────────────────────

/// A negative class verdict is valid while its identity word and the
/// semantic property epoch are unchanged. A nonempty word declines to Get.
#[derive(Clone, Copy)]
struct ClassChainToJsonEntry {
    class_id: u32,
    semantic_epoch: u64,
    identity_word: u64,
    may_have: bool,
}

/// Sized for the distinct object-literal SHAPES a serialization walk touches,
/// not for classes: `{a:{b:{c:{d:{e:1}}}}}` alone is five anon shape ids, and
/// an evicting pair costs a full 448-instruction walk on EVERY operation. That
/// is not hypothetical — a 16-slot table indexed by `>> 12` did exactly that
/// on `z_nest4`, and the collision was visible as a per-object registry cost
/// that refused to go to zero while the other shapes' went (#10696).
const CLASS_CHAIN_TOJSON_SLOTS: usize = 64;

const EMPTY_CLASS_CHAIN_TOJSON: ClassChainToJsonEntry = ClassChainToJsonEntry {
    // Class id 0 is answered by the caller without consulting the memo, so it
    // is a safe "empty" tag.
    class_id: 0,
    semantic_epoch: 0,
    identity_word: 0,
    may_have: false,
};

crate::perry_thread_local! {
    /// Per-slot `Cell`s rather than a `Cell<[…; N]>`: the latter copies the
    /// whole table in and out on every probe, and this path runs once per
    /// object visited by `JSON.stringify`.
    static CLASS_CHAIN_TOJSON_MEMO: [std::cell::Cell<ClassChainToJsonEntry>;
        CLASS_CHAIN_TOJSON_SLOTS] =
        const { [const { std::cell::Cell::new(EMPTY_CLASS_CHAIN_TOJSON) }; CLASS_CHAIN_TOJSON_SLOTS] };
    #[cfg(test)]
    static CLASS_CHAIN_TOJSON_RECOMPUTES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Index a class id into the memo. The multiply mixes the whole 32-bit id into
/// the HIGH bits and the shift takes them from there, so ids that differ only
/// in their low bits — which is exactly how consecutive anon shape ids are
/// minted — land in different slots.
#[inline]
fn class_chain_tojson_slot(class_id: u32) -> usize {
    const SLOT_BITS: u32 = CLASS_CHAIN_TOJSON_SLOTS.trailing_zeros();
    ((class_id as u64).wrapping_mul(0x9E37_79B1_85EB_CA87) >> (64 - SLOT_BITS)) as usize
}

#[inline]
fn class_chain_may_have_to_json(class_id: u32) -> bool {
    class_chain_to_json_entry(class_id).may_have
}

/// The memo entry for `class_id`, refilled when its shape word or epoch changes.
#[inline]
fn class_chain_to_json_entry(class_id: u32) -> ClassChainToJsonEntry {
    debug_assert_ne!(class_id, 0, "class id 0 is answered by the caller");
    let semantic_epoch = crate::object::prop_plan::prop_plan_semantic_epoch();
    let identity_word = crate::object::shapes::identity_prototype_word(
        crate::object::shapes::class_identity_proto_id(class_id),
    );
    let slot = class_chain_tojson_slot(class_id);
    let entry = CLASS_CHAIN_TOJSON_MEMO.with(|table| table[slot].get());
    if entry.class_id == class_id
        && entry.semantic_epoch == semantic_epoch
        && entry.identity_word == identity_word
    {
        return entry;
    }
    class_chain_to_json_memo_fill(class_id, semantic_epoch, identity_word, slot)
}

/// The shape proves ordinary record semantics, for an object no class
/// installed a private field on (#11791): a base constructor that returns a
/// plain object lets a derived class add one to it, and a raw own-field
/// emitter would print it.
///
/// # Safety
/// `obj` is a live `ObjectHeader`.
#[inline]
pub(super) unsafe fn object_is_plain_record(obj: *const crate::ObjectHeader) -> bool {
    crate::object::shapes::object_is_plain_record(obj)
        // A plain object's index store holds keys its layout does not name.
        && !crate::object::shapes::store_kind::receiver_has_plain_elements(obj)
        && crate::object::key_attrs::object_summary(obj)
            & (crate::object::key_attrs::SUMMARY_PRIVATE | crate::object::key_attrs::SUMMARY_HOLES)
            == 0
}

#[cold]
#[inline(never)]
fn class_chain_to_json_memo_fill(
    class_id: u32,
    semantic_epoch: u64,
    identity_word: u64,
    slot: usize,
) -> ClassChainToJsonEntry {
    #[cfg(test)]
    CLASS_CHAIN_TOJSON_RECOMPUTES.with(|count| count.set(count.get() + 1));
    let may_have = class_chain_may_have_to_json_uncached(class_id);
    let entry = ClassChainToJsonEntry {
        class_id,
        semantic_epoch,
        identity_word,
        may_have,
    };
    CLASS_CHAIN_TOJSON_MEMO.with(|table| table[slot].set(entry));
    entry
}

#[cfg(test)]
pub(super) fn test_reset_class_chain_tojson_recomputes() {
    CLASS_CHAIN_TOJSON_RECOMPUTES.with(|count| count.set(0));
}

#[cfg(test)]
pub(super) fn test_class_chain_tojson_recomputes() -> u64 {
    CLASS_CHAIN_TOJSON_RECOMPUTES.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn test_class_chain_may_have_to_json(class_id: u32) -> bool {
    class_chain_may_have_to_json(class_id)
}

#[cfg(test)]
pub(super) fn test_class_chain_may_have_to_json_uncached(class_id: u32) -> bool {
    class_chain_may_have_to_json_uncached(class_id)
}

/// #6009: prove that resolving `toJSON` on
/// `ptr` (a validated `GC_TYPE_OBJECT`) through `js_object_get_field_by_name`
/// would miss, so the probe can skip the generic dispatcher entirely. The
/// generic walk can only produce a `toJSON` from four places, each covered
/// here:
///
/// Own/class/prototype checks use direct reads, but the first default-prototype
/// lookup can initialize globalThis and allocate its lookup key. Callers that
/// need the receiver afterward must root it across this probe. The data-only
/// emitter uses `to_json_definitely_absent_without_gc` to decline that lookup.
///
/// 1. an OWN key (object-literal method, expando, or an
///    `Object.defineProperty` accessor — all of which register the key in
///    `keys_array`), or a hidden native-backing marker key that forwards
///    reads to a `toJSON`-bearing native surface —
///    `keys_array_may_carry_to_json`;
/// 2. a class prototype/vtable/prototype-object method anywhere on the class
///    parent chain — `class_chain_may_have_to_json` (HIR lowers even plain
///    object literals to anonymous shape classes, so `class_id != 0` alone
///    proves nothing: the registries must actually be consulted);
/// 3. an explicitly recorded `[[Prototype]]` (`Object.setPrototypeOf`, or
///    `Object.create` with a Proxy prototype) — any recorded entry defers to
///    the slow path;
/// 4. a `toJSON` monkey-patched onto the default `Object.prototype` —
///    `object_proto_may_have_to_json` (verdict cached under a live mutation
///    signature across callback-free specialized stringify calls).
///
/// Before this probe, every object literal paid ~3 recursive
/// `js_object_get_field_by_name` miss cascades per stringify call — ~90% of
/// `JSON.stringify` time on small objects and a ~250x gap vs V8 (#6009).
pub(crate) unsafe fn to_json_definitely_absent(ptr: *const u8) -> bool {
    let obj = ptr as *const crate::ObjectHeader;
    let keys_view = crate::object::object_keys(obj);
    let keys = keys_view.arr();
    if !keys.is_null() && keys_array_may_carry_to_json(keys_view) {
        return false;
    }
    to_json_definitely_absent_after_own_keys(ptr)
}

/// Finish the negative probe after the caller validated and scanned every
/// own key with `key_bytes_may_carry_to_json`. That proof must still apply:
/// no callback or key mutation may intervene. The receiver must be rooted
/// because the default-prototype lookup can allocate on its first use.
pub(super) unsafe fn to_json_definitely_absent_after_own_keys(ptr: *const u8) -> bool {
    let obj = ptr as *const crate::ObjectHeader;
    let class_id = crate::object::member_class_id((*obj).class_id);
    if class_id != 0 && class_chain_may_have_to_json(class_id) && !class_holders_lack_to_json(ptr) {
        return false;
    }
    if crate::object::prototype_chain::object_static_prototype_is_linked(ptr as usize) {
        return false;
    }
    if object_proto_may_have_to_json() {
        return false;
    }
    true
}

/// Does no holder of the declared class instance `ptr` list `toJSON`? The
/// question is asked of the holders' shapes directly: `Some(undefined)` from
/// [`class_instance_inherited_read`] means neither the instance's chain of
/// declared prototypes nor `%Object.prototype%` lists the name, read live from
/// each holder's shape, so a member, accessor or relink added later is seen by
/// the next call. Everything that walk does not decide alone (a `toJSON`
/// found anywhere, an accessor, a recorded or per-instance `[[Prototype]]`, a
/// registered prototype object, a runtime or per-evaluation class, a
/// prototype not built yet, a cold `%Object.prototype%`) answers `false`, and
/// the caller keeps the generic `toJSON` read.
///
/// Allocation-free, never collects and runs no user code, so the unrooted
/// walk may ask it (`inherited_to_json_possible_without_gc`).
///
/// [`class_instance_inherited_read`]: crate::object::native_call_method::class_holder::class_instance_inherited_read
#[inline]
unsafe fn class_holders_lack_to_json(ptr: *const u8) -> bool {
    crate::object::native_call_method::class_holder::class_instance_inherited_read(
        JSValue::from_bits(make_pointer_bits(ptr)),
        b"toJSON",
    )
    .is_some_and(|value| value.bits() == crate::value::TAG_UNDEFINED)
}

/// The plain-data emitter cannot enter the allocating first-time lookup of
/// Object.prototype. Let the rooted general path populate that cache first.
/// Once its constructor property is cached, even a dirty verdict is recomputed
/// with direct reads only; class/prototype overrides still decline normally.
pub(super) unsafe fn to_json_definitely_absent_without_gc(ptr: *const u8) -> bool {
    if !object_is_plain_record(ptr as *const crate::ObjectHeader) || object_proto_is_cold() {
        return false;
    }
    to_json_definitely_absent(ptr)
}

/// Can the question of `Object.prototype` allocate, its first lookup still to come?
#[inline]
fn object_proto_is_cold() -> bool {
    OBJECT_PROTO_TOJSON_STATE.with(|c| c.get()) == PROTO_TOJSON_DIRTY
        && CACHED_OBJECT_PROTO_BITS.with(|c| c.get()) == 0
}

/// Is `ptr`, the value of a member, an array that no `toJSON` can reach: no named
/// property of its own, and none on its prototypes? `false` sends the caller to
/// the lookup. Allocates nothing.
///
/// # Safety
/// `ptr` is the payload of a pointer value, above the handle band.
pub(super) unsafe fn plain_array_lacks_to_json(ptr: *const u8) -> bool {
    let arr = ptr as *const crate::ArrayHeader;
    crate::value::addr_class::try_read_gc_header(ptr as usize).is_some_and(|header| {
        crate::gc_type_is_array!(header.obj_type)
            && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
    }) && !crate::array::array_has_named_layout(arr)
        && !object_proto_is_cold()
        && !array_chain_may_have_to_json(arr)
        && !object_proto_may_have_to_json()
}

/// Could `ptr` (a validated `GC_TYPE_OBJECT`) resolve a `toJSON` from
/// anywhere but an own key — its class chain, a recorded
/// `Object.setPrototypeOf` prototype, or `Object.prototype`? Own keys are the
/// caller's business: an own callable `toJSON` is a closure-valued field.
///
/// Never allocates or collects, so a caller may hold `ptr` unrooted across
/// it: while the default-prototype cache is still cold (its first lookup can
/// populate globalThis) it answers `true`, sending the caller to the rooted
/// probe. Once that cache is warm, even a dirty verdict is recomputed with
/// direct reads only (see `to_json_definitely_absent_without_gc`).
///
/// `class_plain_record` is [`object_is_plain_record`] of `ptr`'s class, which
/// the caller also needs for itself.
#[inline]
pub(super) unsafe fn inherited_to_json_possible_without_gc(
    ptr: *const u8,
    class_plain_record: bool,
) -> bool {
    (!class_plain_record && !class_holders_lack_to_json(ptr))
        || crate::object::prototype_chain::object_static_prototype_is_linked(ptr as usize)
        || (OBJECT_PROTO_TOJSON_STATE.with(|c| c.get()) == PROTO_TOJSON_DIRTY
            && CACHED_OBJECT_PROTO_BITS.with(|c| c.get()) == 0)
        || object_proto_may_have_to_json()
}

/// An object-valued member the walk may serialize by walking it directly,
/// with the shape facts that walk needs: an ordinary object that no `toJSON`
/// can reach (#10696).
///
/// Otherwise every nested object pays two dispatch chains that both end at
/// that same walk: `member_to_json` (buffer, typed array, RegExp, boxed
/// primitive, GC type, then the `toJSON` proof) and `stringify_value_depth`
/// (handle band, boxed primitive, RegExp, Date, Temporal, raw JSON, buffer,
/// typed array, Symbol, Array-subclass backing, GC type). Each exclusion is
/// decided here instead:
///
/// - the byte-cell brands rule out buffers and typed arrays first, in
///   `member_to_json`'s order;
/// - a validated, unforwarded `GC_TYPE_OBJECT` header excludes the handle
///   band and the RegExp, Date, Temporal and Symbol cells, which carry their
///   own GC types;
/// - [`object_is_plain_record`] excludes the reserved boxed-primitive and
///   raw-JSON class ids, native module namespaces and every declared class,
///   and implies no class chain can produce a `toJSON`;
/// - a null meta record means no recorded prototype (a shaped object answers
///   `object_static_prototype` from its meta record alone) and no
///   Array-subclass elements backing (`subclass_elements::elements_of`);
/// - no own key is `toJSON` or a native-forwarding marker, and
///   `Object.prototype` has no `toJSON` — the stringify-wide half, which also
///   declines while a `toJSON` result's one-shot suppression is armed.
///
/// Never allocates, collects or calls user code (the `Object.prototype`
/// verdict is consulted only once its cache is warm), so the facts are still
/// valid when the caller starts the member's walk. Any doubt returns `None`
/// and the caller takes the general member path.
///
/// `global_proof` is the walk's copy of the stringify-wide half, with the
/// shape template's `data_record_global_proof` contract: established here on
/// first use, and cleared by the walk before anything that can run user code.
/// Only user code can give `Object.prototype` a `toJSON`, so between those
/// points one verdict serves every member instead of revalidating the
/// prototype's signature per object.
pub(super) unsafe fn plain_object_member(
    bits: u64,
    global_proof: &mut bool,
) -> Option<(*const u8, PlainMember)> {
    if bits & crate::value::TAG_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    if crate::buffer::is_registered_buffer(addr)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some()
    {
        return None;
    }
    let header = crate::value::addr_class::try_read_gc_header(addr)?;
    if crate::gc_type_is_not_object!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    let obj = addr as *const crate::ObjectHeader;
    // A recorded prototype (a fact of the shape, or a meta record's word)
    // can carry a `toJSON` of its own: only a default-chained record is plain.
    // A1_UNPROVEN: record-first: A-tested admission, meta read follows (kind-A/B question for S0f).
    if !crate::object::header::object_meta_if_present(obj as *mut _, header.obj_type).is_null()
        || !object_is_plain_record(obj)
        || crate::object::shapes::object_prototype_word(obj) != 0
    {
        return None;
    }
    let (keys, live_slots) = crate::object::object_keys_and_live_slot_count(obj);
    let has_index_key = member_keys_scan(keys)?;
    if !*global_proof {
        *global_proof = data_record_global_to_json_absent_without_gc();
        if !*global_proof {
            return None;
        }
    }
    Some((
        obj.cast(),
        PlainMember {
            keys,
            live_slots,
            has_index_key,
        },
    ))
}

/// What [`plain_object_member`] resolved about a member it admitted, for that
/// member's walk to reuse: its keys and live inline-slot bound (one shape
/// probe), and whether any key needs ECMA-262 index ordering.
#[derive(Clone, Copy)]
pub(super) struct PlainMember {
    pub(super) keys: crate::object::ObjectKeys,
    pub(super) live_slots: u32,
    pub(super) has_index_key: bool,
}

/// Establish the stringify-wide part of the plain-data record proof.
///
/// A successful data-record emission cannot invoke user code or managed
/// allocation, so an array walker may reuse this verdict across consecutive
/// records. It must discard the verdict before entering any fallback path
/// that can call `toJSON` or a getter. Per-object recorded prototypes remain
/// checked by the record emitter itself.
#[inline]
pub(super) unsafe fn data_record_global_to_json_absent_without_gc() -> bool {
    if SUPPRESS_NEXT_TO_JSON.with(|c| c.get())
        || (OBJECT_PROTO_TOJSON_STATE.with(|c| c.get()) == PROTO_TOJSON_DIRTY
            && CACHED_OBJECT_PROTO_BITS.with(|c| c.get()) == 0)
    {
        return false;
    }
    !object_proto_may_have_to_json()
}

// ─── SerializeJSONProperty key (#5909) ───────────────────────────────────────
// ECMA-262 §25.5.2.2 SerializeJSONProperty step 2.b.i calls `toJSON` with the
// property key. `TO_JSON_KEY` carries that key from each serialization loop
// (which knows the child's key) down to the three `toJSON` probes (which don't).
// See the thread-local's doc comment in `mod.rs`.

/// Reset the pending `toJSON` key to the empty String — the root key, and the
/// safe default at every top-level `JSON.stringify` entry so a key set during
/// a previous call can't leak into the next.
#[inline]
pub(crate) fn reset_to_json_key() {
    TO_JSON_KEY.with(|c| c.borrow_mut().clear());
}

/// Record an object's own property name as the key to hand `toJSON` for the
/// member about to be serialized.
#[inline]
pub(crate) fn set_to_json_key_str(key: &str) {
    TO_JSON_KEY.with(|c| {
        let mut s = c.borrow_mut();
        s.clear();
        s.push_str(key);
    });
}

/// Record an array index (its stringified form) as the key to hand `toJSON`
/// for the element about to be serialized.
#[inline]
pub(crate) fn set_to_json_key_index(index: usize) {
    let mut digits = itoa::Buffer::new();
    set_to_json_key_str(digits.format(index));
}

/// Record a NaN-boxed JS string value as the pending `toJSON` key. The
/// replacer walk (`apply_to_json_keyed`) already carries the property key as a
/// value rather than a `&str`, so decode it here. Copies the bytes into the
/// owned `String`, so nothing borrows the source header afterward.
#[inline]
pub(crate) unsafe fn set_to_json_key_value(key: f64) {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    match crate::string::str_bytes_from_jsvalue(key, &mut scratch) {
        Some((ptr, len)) => {
            let bytes = std::slice::from_raw_parts(ptr, len as usize);
            TO_JSON_KEY.with(|c| {
                let mut s = c.borrow_mut();
                s.clear();
                s.push_str(&String::from_utf8_lossy(bytes));
            });
        }
        None => reset_to_json_key(),
    }
}

/// Allocate the current pending `toJSON` key as a JS string value to pass as
/// the `toJSON(key)` argument. The bytes are copied out of the thread-local
/// first so the string allocation can't observe the cell still borrowed.
#[inline]
pub(crate) unsafe fn current_to_json_key_arg() -> f64 {
    let bytes = TO_JSON_KEY.with(|c| c.borrow().as_bytes().to_vec());
    let key = crate::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(STRING_TAG | (key as u64 & POINTER_MASK))
}

#[cfg(test)]
#[path = "stringify_tojson_probe_tests.rs"]
mod tests;
