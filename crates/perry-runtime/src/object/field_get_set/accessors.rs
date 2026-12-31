//! Indexed field get + accessor/prototype-property helpers.
//! Pure relocation out of field_get_set.rs (issue #1103 split).

use super::*;

/// Read the value of `obj`'s key position `position` (its storage slot, or
/// its ordered overflow entry). Slot-addressed FFI and codegen keep using
/// [`js_object_get_field`].
#[inline]
pub(crate) unsafe fn js_object_get_key_field(obj: *const ObjectHeader, position: u32) -> JSValue {
    let (keys, live) = crate::object::object_keys_and_live_slot_count(obj);
    object_key_field_at_with_keys(obj, keys.arr(), position, live)
}

/// [`js_object_get_key_field`] with the receiver's current `keys` and live
/// inline bound already resolved.
#[inline(always)]
pub(crate) unsafe fn object_key_field_at_with_keys(
    obj: *const ObjectHeader,
    keys: *const ArrayHeader,
    position: u32,
    live: u32,
) -> JSValue {
    match crate::object::key_attrs::list_storage_slot(keys, position) {
        Some(slot) => object_field_at_with_live(obj, slot, live),
        None => JSValue::from_bits(
            crate::object::overflow::get_from(keys.cast(), obj, position)
                .unwrap_or(crate::value::TAG_UNDEFINED),
        ),
    }
}

/// Write the value of `obj`'s key position `position` of its current key list
/// `keys` ([`crate::object::object_keys`]): the write half of
/// [`object_key_field_at_with_keys`]. A layout list's key is stored in its
/// storage slot, an ordered overflow's entry in the entry (or the slot it
/// refers to). An entry's position is NOT a slot number: the entries follow
/// the key order, and a key filled out of the layout's order keeps its slot.
///
/// # Safety
/// `obj` is a live shaped object, `keys` its current list and `position`
/// below its count. The caller has settled every attribute question.
pub(crate) unsafe fn store_object_key_field(
    obj: *mut ObjectHeader,
    keys: *const ArrayHeader,
    position: u32,
    value: JSValue,
) {
    match crate::object::key_attrs::list_storage_slot(keys, position) {
        Some(slot) if slot < crate::object::object_inline_capacity(obj) => {
            js_object_set_field(obj, slot, value)
        }
        Some(slot) => crate::object::overflow_set(obj as usize, slot as usize, value.bits()),
        None => {
            crate::object::overflow::store_index(obj, position, value.bits());
        }
    }
}

/// Get a field from an object by index
///
/// #1129/#1136: the small-pointer guard below must not use a high floor such as 16 MB: it
/// would reject legitimate iOS-device heap pointers from libsystem_malloc. The
/// caller supplies a live object, since nothing downstream checks it before reading it; this
/// gate only needs to keep the small-handle range and null/guard pages
/// out before unsafe deref. 64 KB matches the bar used elsewhere in
/// this module (e.g. `js_object_get_field_ic_miss`).
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_field(obj: *const ObjectHeader, field_index: u32) -> JSValue {
    let obj = {
        let b = obj as u64;
        let t = b >> 48;
        if t >= 0x7FF8 {
            if t == 0x7FFC
                || (b & 0x0000_FFFF_FFFF_FFFF) == 0
                || (b & 0x0000_FFFF_FFFF_FFFF) < 0x10000
            {
                return JSValue::undefined();
            }
            (b & 0x0000_FFFF_FFFF_FFFF) as *const ObjectHeader
        } else {
            obj
        }
    };
    if obj.is_null() || (obj as usize) < 0x10000 {
        return JSValue::undefined();
    }
    unsafe {
        // Bounds check: check inline fields first, then overflow map
        let fc = crate::object::object_live_slot_count(obj);
        object_field_at_with_live(obj, field_index, fc)
    }
}

/// [`js_object_get_field`]'s body against a live inline-slot bound the caller
/// already resolved (#8122): the by-name lookup tail and the parameter guard
/// resolve the receiver's descriptor once per call and read every field they
/// need against that bound, instead of paying `object_live_slot_count`'s
/// shape-table probe per field.
///
/// # Safety
/// `obj` must be a live, non-null `GC_TYPE_OBJECT` and `live` its published
/// live inline-slot bound.
#[inline(always)]
pub(crate) unsafe fn object_field_at_with_live(
    obj: *const ObjectHeader,
    field_index: u32,
    live: u32,
) -> JSValue {
    if field_index >= live {
        return object_field_past_live(obj, field_index);
    }
    // The published shape bound already proves this slot is inline. JSON
    // objects can legitimately have more than 10,000 slots (#10175); their
    // total field count is not a reason to reject an in-bounds read.
    let fields_ptr = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const JSValue;
    let val = *fields_ptr.add(field_index as usize);
    // Guard: null POINTER_TAG (0x7FFD_0000_0000_0000) is never legitimate — replace with undefined
    if val.bits() == 0x7FFD_0000_0000_0000 {
        return null_pointer_field(obj, field_index, live);
    }
    // I32 at rest (PR C): an I32 lane's word reads as its canonical double,
    // through the layout accessor (one compare for every other word).
    JSValue::from_bits(crate::layout_slot::slot_word_value(
        obj,
        field_index,
        val.bits(),
    ))
}

/// A field past the inline bound: the spill.
#[inline(never)]
unsafe fn object_field_past_live(obj: *const ObjectHeader, field_index: u32) -> JSValue {
    match overflow_get(obj as usize, field_index as usize) {
        Some(bits) => JSValue::from_bits(bits),
        None => JSValue::undefined(),
    }
}

#[cold]
#[optimize(size)]
#[inline(never)]
unsafe fn null_pointer_field(obj: *const ObjectHeader, field_index: u32, live: u32) -> JSValue {
    // Through `raw_stderr`, not `eprintln!`: the field reads above it
    // (`js_object_get_own_field_or_undef`) are GC leaves, and `core::fmt` /
    // an `io::Error` drop on their graph would make each one a safepoint.
    crate::raw_stderr::Line::new()
        .str("[NULL_PTR_FIELD_GET] obj=")
        .hex(obj as u64)
        .str(" field_index=")
        .dec(u64::from(field_index))
        .str(" class_id=")
        .dec(u64::from((*obj).class_id))
        .str(" field_count=")
        .dec(u64::from(live))
        .emit();
    JSValue::undefined()
}

/// An own DATA property of `obj` named `key`, private-name entries skipped.
/// An own accessor reads as `Some(undefined)`: callers that need [[Get]]
/// semantics use [`own_property_get_by_bytes`].
pub(crate) unsafe fn own_data_field_by_name(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    if key.is_null() {
        return None;
    }
    own_property_slot(obj, |keys, key_count| {
        crate::object::keys_find_property_slot_by_key_ptr(keys, key_count, key)
    })
    .map(OwnSlot::data_or_undefined)
}

/// Callback-free read of an opaque binding record's own data property.
/// No string allocation, prototype lookup, accessor invocation or safepoint.
///
/// # Safety
/// obj and key must be readable. The caller retains the object during the read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_record_get_by_bytes(
    obj: *const ObjectHeader,
    key: *const u8,
    len: usize,
) -> JSValue {
    let key = std::slice::from_raw_parts(key, len);
    own_property_slot(obj, |keys, count| {
        crate::object::record_key_position(keys, count, key, || {
            crate::object::keys_find_property_slot_by_bytes(keys, count, key)
        })
    })
    .map(OwnSlot::data_or_undefined)
    .unwrap_or_else(JSValue::undefined)
}

/// Overwrite an existing data field of an opaque binding-owned record.
/// Missing keys and accessors are refused; the caller can use ordinary Set.
/// The indexed store retains the runtime's exact-slot write barrier.
///
/// # Safety
/// obj is a rooted, mutable ordinary binding record, inaccessible to JS; key
/// is readable for len bytes. This call neither allocates GC cells nor runs JS.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_record_set_by_bytes(
    obj: *mut ObjectHeader,
    key: *const u8,
    len: usize,
    value: JSValue,
) -> i32 {
    let key = std::slice::from_raw_parts(key, len);
    let mut found = (std::ptr::null_mut(), 0);
    let Some(OwnSlot::Data(_)) = own_property_slot(obj, |keys, count| {
        let position = crate::object::keys_find_property_slot_by_bytes(keys, count, key)?;
        found = (keys.arr(), position);
        Some(position)
    }) else {
        return 0;
    };
    store_object_key_field(obj, found.0, found.1, value);
    1
}

/// [[Get]] of an own property of `obj` named by the bytes `key` (a method
/// name from rodata, so no key string is built): a data value as stored,
/// `undefined` included; an accessor through its getter, called on
/// `receiver` (`undefined` without one). Private-name entries are a separate
/// namespace and never match. `None` when `obj` has no such own property.
///
/// The getter runs user code, so the caller must not hold GC values across
/// this call.
///
/// # Safety
/// `receiver` must be a live JavaScript value, and `obj` must be live.
pub unsafe fn own_property_get_by_bytes(
    obj: *const ObjectHeader,
    key: &[u8],
    receiver: f64,
) -> Option<JSValue> {
    Some(own_property_slot_by_bytes(obj, key)?.value_for_receiver(receiver))
}

/// Probe only own accessors before native virtual-property resolution.
/// Data properties remain subject to that receiver family's override ordering.
pub(crate) unsafe fn own_accessor_get_by_bytes(
    obj: *const ObjectHeader,
    key: &[u8],
    receiver: f64,
) -> Option<JSValue> {
    match own_property_slot_by_bytes(obj, key)? {
        accessor @ OwnSlot::Accessor { .. } => Some(accessor.value_for_receiver(receiver)),
        OwnSlot::Data(_) => None,
    }
}

unsafe fn own_property_slot_by_bytes(obj: *const ObjectHeader, key: &[u8]) -> Option<OwnSlot> {
    own_property_slot(obj, |keys, key_count| {
        crate::object::keys_find_property_slot_by_bytes(keys, key_count, key)
    })
}

/// What an own-property slot holds.
enum OwnSlot {
    Data(JSValue),
    /// The slot holds an accessor pair, never a data value: its getter
    /// (0 when it has none), read from the holder's slot.
    Accessor {
        getter: u64,
    },
}

impl OwnSlot {
    unsafe fn value_for_receiver(self, receiver: f64) -> JSValue {
        match self {
            Self::Data(value) => value,
            Self::Accessor { getter: 0 } => JSValue::undefined(),
            Self::Accessor { getter } => invoke_accessor_getter(getter, receiver),
        }
    }

    fn data_or_undefined(self) -> JSValue {
        match self {
            OwnSlot::Data(value) => value,
            OwnSlot::Accessor { .. } => JSValue::undefined(),
        }
    }
}

unsafe fn own_property_slot(
    obj: *const ObjectHeader,
    find_slot: impl FnOnce(crate::object::ObjectKeys, u32) -> Option<u32>,
) -> Option<OwnSlot> {
    if obj.is_null() || !is_valid_obj_ptr(obj as *const u8) {
        return None;
    }
    let obj_gc = (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_object!((*obj_gc).obj_type) {
        return None;
    }
    let keys_view = crate::object::object_keys(obj);
    let keys = keys_view.arr();
    let keys_ptr = keys as usize;
    if keys.is_null() || (keys_ptr as u64) >> 48 != 0 || keys_ptr < 0x10000 {
        return None;
    }
    let keys_gc = (keys as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if !matches!(
        (*keys_gc).obj_type,
        crate::gc_array_type_pat!() | crate::gc::GC_TYPE_OVERFLOW
    ) {
        return None;
    }

    let key_count = keys_view.count() as usize;
    if key_count > 65536 {
        return None;
    }
    let alloc_limit = crate::object::object_inline_capacity(obj) as usize;
    // #6759: shape-index + raw dense-slot scan, replacing the per-element
    // `js_array_get` + `js_string_key_matches` walk. This is the READ path's
    // copy of the scan that #8936 killed on the [[Set]]/delete side — an
    // isolated overwrite-loop profile still showed `js_array_get_f64` at 23.5%
    // self time, and the caller graph attributed it here. The shared helper
    // preserves #1781's SSO-key acceptance (its byte resolver is SSO-aware).
    if let Some(islot) = find_slot(keys_view, key_count as u32) {
        if crate::object::key_attrs::key_is_accessor_at(keys, islot) {
            // The holder's shape resolved the key to this slot, so its lane
            // holds the accessor pair (#12015): read it there, no name search.
            let live = crate::object::object_live_slot_count(obj);
            let accessor =
                super::super::accessor_pair::slot_accessor_with_live(obj, keys, islot, live);
            return Some(OwnSlot::Accessor {
                getter: accessor.get,
            });
        }
        if crate::object::overflow::is_table(keys) {
            return Some(OwnSlot::Data(JSValue::from_bits(
                crate::object::overflow::get_from(keys.cast(), obj, islot)
                    .unwrap_or(crate::value::TAG_UNDEFINED),
            )));
        }
        let i = crate::object::key_attrs::key_storage_slot(keys, islot) as usize;
        if i < alloc_limit {
            return Some(OwnSlot::Data(js_object_get_field(obj, i as u32)));
        }
        return Some(OwnSlot::Data(match overflow_get(obj as usize, i) {
            Some(bits) => JSValue::from_bits(bits),
            None => JSValue::undefined(),
        }));
    }
    None
}

/// #2856 synthetic method reads + #9019 own-field shadowing for a Map/Set
/// iterator receiver's property GET (extracted from
/// `get_field_by_name_tail.rs`, which sits at the file-size cap).
///
/// Ordinary [[Get]] order: an OWN property — user code can store one past
/// the reserved floor since #9019 — shadows every synthetic method. This is
/// also what makes user data properties and accessor descriptors readable.
/// Only the legacy synthetic `@@iterator` alias is bound here; ordinary
/// property reads resolve through the same generic Get as other objects.
pub(crate) unsafe fn map_set_iterator_property(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    let key_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    let key_len = (*key).byte_len as usize;
    let key_bytes = std::slice::from_raw_parts(key_ptr, key_len);
    let bind_name: Option<&'static [u8]> = match key_bytes {
        b"@@iterator" => Some(b"@@iterator"),
        _ => None,
    };
    if let Some(name) = bind_name {
        let this_f64 = f64::from_bits(crate::value::js_nanbox_pointer(obj as i64).to_bits());
        let result = super::super::js_class_method_bind(this_f64, name.as_ptr(), name.len());
        return Some(JSValue::from_bits(result.to_bits()));
    }
    // Ordinary reads (including own accessor pairs) use the same generic
    // Get as every other object. Only the legacy synthetic alias lives here.
    None
}

crate::perry_thread_local! {
    static OBJECT_PROTOTYPE_LOOKUP_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

struct ObjectPrototypeLookupGuard;

impl Drop for ObjectPrototypeLookupGuard {
    fn drop(&mut self) {
        OBJECT_PROTOTYPE_LOOKUP_DEPTH.with(|depth| {
            depth.set(depth.get().saturating_sub(1));
        });
    }
}

fn object_prototype_lookup_guard() -> Option<ObjectPrototypeLookupGuard> {
    OBJECT_PROTOTYPE_LOOKUP_DEPTH.with(|depth| {
        if depth.get() != 0 {
            None
        } else {
            depth.set(1);
            Some(ObjectPrototypeLookupGuard)
        }
    })
}

unsafe fn default_object_prototype_property_value(
    receiver_addr: usize,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    let _guard = object_prototype_lookup_guard()?;
    // Under a host the default is the receiver's creation realm's
    // `%Object.prototype%` (the host's allocation metadata), built by the
    // host with that realm: nothing to bootstrap.
    #[cfg(feature = "native-host-objects")]
    if let Some(proto_addr) =
        crate::object::global_this::host_core_intrinsics::creation_realm_object_prototype(
            receiver_addr,
        )
    {
        if proto_addr == 0 {
            return None;
        }
        if let Some(settled) = object_prototype_data_read(proto_addr, receiver_addr, key) {
            return settled;
        }
        return prototype_property_value_with_guard(proto_addr, receiver_addr, key);
    }
    // The address cache deliberately avoids constructing globalThis on array
    // index-write hot paths. A real inherited Get/HasProperty miss cannot use
    // that shortcut: an unmaterialized Object.prototype still has its methods.
    // It needs %Object.prototype% and nothing else, and that intrinsic is built
    // on its own (`ensure_object_intrinsics`), complete, and later adopted by
    // the realm global. Building the whole realm global here instead (several
    // hundred builtins, ~35M instructions and ~9 MB) made the first
    // `o.hasOwnProperty(k)` or `o.toString()` of a program pay for every
    // builtin it never names. Bootstrap may allocate, so keep both inputs
    // rooted until the intrinsic address has been resolved. The existing hot
    // path stays intact once this thread has a realm global.
    if !super::super::global_this_is_materialized() {
        // R-UNBORN-PROTO-MISS: an unborn prototype is unwritten, so a key its
        // static layout does not list is absent without birthing it.
        if crate::object::unborn_object_prototype_lacks(key) {
            return None;
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver_h =
            scope.root_nanbox_f64(crate::value::js_nanbox_pointer(receiver_addr as i64));
        let key_h = scope.root_nanbox_f64(crate::value::nanbox_string_key(key));
        let (_, proto) = crate::object::ensure_object_intrinsics();
        let proto_addr = proto as usize;
        if proto_addr == 0 {
            return None;
        }
        let receiver_addr =
            crate::value::js_nanbox_get_pointer(receiver_h.get_nanbox_f64()) as usize;
        let key = crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64())
            as *const crate::StringHeader;
        if let Some(settled) = object_prototype_data_read(proto_addr, receiver_addr, key) {
            return settled;
        }
        return prototype_property_value_with_guard(proto_addr, receiver_addr, key);
    }
    let proto_addr = crate::array::object_prototype_addr();
    if proto_addr == 0 {
        return None;
    }
    if let Some(settled) = object_prototype_data_read(proto_addr, receiver_addr, key) {
        return settled;
    }
    prototype_property_value_with_guard(proto_addr, receiver_addr, key)
}

/// The inherited read of `%Object.prototype%` itself, answered from its shape
/// when that can decide it: a data property (the inherited value, `undefined`
/// reading as absent) or a key none of its own listings carries (`None`).
/// `Some(answer)` is final; `None` leaves the read to
/// [`prototype_property_value_with_guard`], which owns accessors, a receiver
/// that is the intrinsic itself, and every shape the data walk declines.
///
/// This is the generic read's own first step on the prototype
/// (`js_object_get_field_by_name`): the same data lookup, without the rooting
/// scope, the accessor-receiver override or the exotic-receiver ladder an
/// ordinary miss would run first. A lookup allocates nothing and runs no user
/// code, so no handle needs to outlive it.
#[inline]
unsafe fn object_prototype_data_read(
    proto_addr: usize,
    receiver_addr: usize,
    key: *const crate::StringHeader,
) -> Option<Option<JSValue>> {
    if proto_addr == receiver_addr {
        return None;
    }
    let verdict =
        super::super::native_get::try_data_lookup_by_name(proto_addr as *const ObjectHeader, key)?;
    Some(verdict.filter(|value| !value.is_undefined()))
}

/// Read an inherited property after resolving its prototype. Keeping
/// bootstrap guard acquisition outside this helper lets Error-family lookup
/// resolve a lazy builtin without a recursive ordinary-object fallback.
unsafe fn prototype_property_value_with_guard(
    proto_addr: usize,
    receiver_addr: usize,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    // #7498: THIS IS THE FRAME `PERRY_GC_PROTECT_FROMSPACE=1` FAULTS IN on the
    // `[...obj.arr]` path — a 56-byte from-space `GC_TYPE_STRING`, i.e. `key`.
    // Both arguments are GC-managed and both are live across the call below
    // before their first use: the recursive `js_object_get_field_by_name` on
    // `Object.prototype` can run an accessor, which is user code, and user code
    // allocates. A copying minor there moves the key string and the receiver and
    // rewrites only the slots it can see; a bare argument is not one.
    //
    // Root all three before the first of those calls and read each back at its
    // point of use. NaN-boxed handles only, so this module adds no bare
    // `get_raw_*_ptr` to `scripts/check/raw_handle_debt.py`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(proto_addr as i64));
    let key_h = scope.root_nanbox_f64(crate::value::nanbox_string_key(key));
    let receiver_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(receiver_addr as i64));
    let proto_ptr =
        || crate::value::js_nanbox_get_pointer(proto_h.get_nanbox_f64()) as *mut ObjectHeader;
    let key = || {
        crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64()) as *const crate::StringHeader
    };
    let receiver_addr =
        || crate::value::js_nanbox_get_pointer(receiver_h.get_nanbox_f64()) as usize;

    // #7795: resolve `Object.prototype` from the memoized, GC-healed cache
    // instead of re-running `globalThis.Object` (which interns an `"Object"`
    // key string) plus a `closure_get_dynamic_prop("prototype")` on EVERY
    // ordinary-object property MISS. `object_prototype_addr` performs exactly
    // this resolution, caches only a successful one, heals the address through
    // the forwarding chain, and is itself a registered GC root
    // (`scan_prototype_addr_cache_roots_mut`) — the array index-read fast path
    // already depends on it. `Object.prototype` is non-writable and
    // non-configurable per spec, so the memo cannot go stale.
    if proto_ptr() as usize == receiver_addr() {
        return None;
    }
    let receiver = crate::value::js_nanbox_pointer(receiver_addr() as i64);
    // The displaced accessor receiver rides through `js_object_get_field_by_name`
    // — which can run a getter — before being republished. Rooting the
    // ACCESSOR_RECEIVER_OVERRIDE cell (#7231) protects the armed value, not the
    // saved one; that residual is what this handle closes.
    let prev_override = accessor_receiver_override_begin(receiver);
    let prev_override_h = prev_override.map(|v| scope.root_nanbox_f64(v));
    let property = js_object_get_field_by_name(proto_ptr(), key());
    accessor_receiver_override_end(prev_override_h.map(|h| h.get_nanbox_f64()));
    if property.is_undefined() {
        None
    } else {
        Some(property)
    }
}

/// `[[Get]]` of `key` past the class objects of a class chain: on
/// `%Function.prototype%` and what it inherits, the class object `obj` as the
/// receiver. `None` when nothing there holds the key.
#[cold]
#[inline(never)]
pub(super) unsafe fn class_object_function_prototype_value(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    // The prototype may be born by this read, which allocates.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    let key_h = scope.root_nanbox_f64(crate::value::nanbox_string_key(key));
    let proto = super::super::class_value::base_function_prototype(Some(obj as usize));
    let proto = crate::value::js_nanbox_get_pointer(proto) as usize;
    if proto == 0 {
        return None;
    }
    prototype_property_value_with_guard(
        proto,
        crate::value::js_nanbox_get_pointer(receiver_h.get_nanbox_f64()) as usize,
        crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64()) as *const crate::StringHeader,
    )
}

pub(crate) unsafe fn ordinary_object_prototype_property_value(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    if obj.is_null() || key.is_null() {
        return None;
    }
    let gc = gc_header_for(obj);
    if crate::gc_type_is_not_object!((*gc).obj_type) {
        return None;
    }
    // #10827: this asked only whether the RECEIVER was born without a
    // prototype. A receiver whose chain was ended higher up — an instance of a
    // class whose `prototype` was `setPrototypeOf(..., null)`, or one pointed
    // at an `Object.create(null)` — reached `Object.prototype` anyway and
    // answered `toString` from it while `"toString" in o` said false.
    // Object.prototype's own terminal null edge must not hide its properties
    // from receivers whose chain reaches it.
    if super::super::prototype_chain::prototype_chain_ends_in_null_before_object_prototype(
        obj as usize,
    ) {
        return None;
    }
    if super::super::prototype_chain::object_static_prototype(obj as usize).is_some() {
        return None;
    }
    // A class object is a function object, no instance of its template: its
    // chain passes `%Function.prototype%` before `Object.prototype`
    // (ECMA-262 15.7.14 step 8).
    if super::super::class_registry::is_class_object_ptr(obj as *const u8) {
        return class_object_function_prototype_value(obj, key);
    }
    let class_id = crate::object::class_registry::member_class_id((*obj).class_id);
    // Declared ES class instances have a registered class id, but still end
    // their implicit prototype chain at Object.prototype.  Their class
    // methods/accessors have already been consulted before this fallback, so
    // a miss must remain eligible for Object.prototype (including user-added
    // properties).  Keep excluding unregistered native/synthetic class ids:
    // those object kinds resolve their own intrinsic prototype chains.
    if class_id != 0 && !super::super::shapes::object_is_plain_record(obj) {
        if !super::super::class_registry::is_class_id_registered(class_id) {
            return None;
        }
        if super::super::extends_builtin_error(class_id) {
            // Error subclasses end at an Error-family prototype before
            // Object.prototype. Hold the recursion guard while resolving the
            // lazy builtin: constructor/prototype lookup itself may miss an
            // ordinary property, and must not re-enter this same fallback.
            let scope = crate::gc::RuntimeHandleScope::new();
            let receiver_h =
                scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as usize as i64));
            let key_h = scope.root_nanbox_f64(crate::value::nanbox_string_key(key));
            let _guard = object_prototype_lookup_guard()?;
            let prototype_name = super::super::builtin_error_prototype_name(class_id);
            let prototype = super::super::builtin_prototype_value(prototype_name);
            let prototype_value = JSValue::from_bits(prototype.to_bits());
            if prototype_value.is_pointer() {
                let prototype_addr = prototype_value.as_pointer::<ObjectHeader>() as usize;
                if prototype_addr != 0 {
                    let receiver_addr =
                        crate::value::js_nanbox_get_pointer(receiver_h.get_nanbox_f64()) as usize;
                    let key = crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64())
                        as *const crate::StringHeader;
                    if let Some(value) =
                        prototype_property_value_with_guard(prototype_addr, receiver_addr, key)
                    {
                        return Some(value);
                    }
                }
            }
            // The guard drops with this branch; let the ordinary final
            // fallback consult Object.prototype on a genuine Error miss.
        }

        // #9362: Object.setPrototypeOf(C.prototype, parentPrototype) changes
        // the inherited surface of C instances. util.inherits(C, Parent) uses
        // exactly that operation after materializing C.prototype. Class
        // instance lookup normally uses the vtable and then jumps straight to
        // Object.prototype, so a user-selected parent on the declaration
        // prototype was skipped. Walk the materialized declaration prototype
        // on a vtable miss, preserving the instance as the accessor receiver.
        let _guard = object_prototype_lookup_guard()?;
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_raw_mut_ptr(obj as *mut ObjectHeader);
        let key = scope.root_string_ptr(key);
        let decl_proto = super::super::class_decl_prototype_value(class_id);
        // Bootstrap recursion is bounded only while materializing the
        // prototype. A getter body starts a fresh Get on its own receiver.
        drop(_guard);
        if crate::value::JSValue::from_bits(decl_proto.to_bits()).is_pointer() {
            let addr = crate::value::js_nanbox_get_pointer(decl_proto) as usize;
            if let Some(value) = receiver.with_mut_ptr::<ObjectHeader, _>(|ptr| {
                key.with_const_ptr(|key| {
                    prototype_property_value_with_guard(addr, ptr as usize, key)
                })
            }) {
                return Some(value);
            }
        }
        return receiver.with_mut_ptr::<ObjectHeader, _>(|ptr| {
            key.with_const_ptr(|key| default_object_prototype_property_value(ptr as usize, key))
        });
    }
    default_object_prototype_property_value(obj as usize, key)
}

crate::perry_thread_local! {
    /// Receiver to bind when an accessor getter is reached by walking a
    /// prototype chain. `js_object_get_field_by_name(proto, key)` re-derives the
    /// accessor receiver from its `obj` argument — which is the PROTOTYPE during
    /// an inherited read, not the original instance. `resolve_inherited_field`
    /// stashes the real receiver here for the duration of the walk; the getter
    /// invocation consumes it so `this` is the instance, matching the spec's
    /// `[[Get]](P, Receiver)`. (object-literal getters on a `Object.create`
    /// prototype — e.g. @hono/node-server's request prototype reading
    /// `this[incomingKey].method`.)
    ///
    /// **This is a GC root, and must stay one (#7231).** The stashed receiver
    /// is a NaN-boxed heap value that stays armed for the whole prototype
    /// walk, and a walk can reach a Proxy `get` trap — arbitrary user code
    /// that allocates. Nothing else refers to it while it sits here, so
    /// without `scan_accessor_receiver_override_root_mut` the getter is
    /// invoked with a `this` naming from-space.
    ///
    /// RESIDUAL, same shape as `CURRENT_NEW_TARGET`: the displaced value that
    /// `accessor_receiver_override_begin` returns rides a bare Rust local
    /// through the walk and is republished by `_end`. Rooting the cell
    /// protects the ARMED value, not the saved one.
    ///
    /// A throw skips `_end`. Every landing pad disarms the cell instead
    /// ([`accessor_receiver_override_clear`]), so a getter read after the
    /// `catch` never binds the receiver of the read that threw. That is exact
    /// for a compiled `try` because user code is entered with the cell empty
    /// (each getter call and Proxy hop takes it first; debug builds check it
    /// in `closure::body_call`). A Rust-side catch can sit inside an armed
    /// read; `exception::trap` puts back the value it was entered with.
    static ACCESSOR_RECEIVER_OVERRIDE: std::cell::Cell<Option<f64>>
        = const { std::cell::Cell::new(None) };
}

/// Root + rewrite the in-flight inherited-accessor receiver.
pub(crate) fn scan_accessor_receiver_override_root_mut(
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    ACCESSOR_RECEIVER_OVERRIDE.with(|cell| {
        if let Some(mut value) = cell.get()
            && visitor.visit_nanbox_f64_slot(&mut value)
        {
            cell.set(Some(value));
        }
    });
}

pub(crate) fn accessor_receiver_override_begin(receiver: f64) -> Option<f64> {
    ACCESSOR_RECEIVER_OVERRIDE.with(|c| {
        // Keep the OUTERMOST receiver across multi-hop prototype walks.
        let to_set = c.get().or(Some(receiver));
        c.replace(to_set)
    })
}

/// Consume the original receiver before entering user code through a Proxy,
/// just as invoke_accessor_getter does before entering a getter body.
pub(crate) fn accessor_receiver_override_take() -> Option<f64> {
    ACCESSOR_RECEIVER_OVERRIDE.with(|c| c.take())
}

/// `this` for a getter found on `holder`: the receiver a prototype read
/// published, taken, else `holder`. One copy, for the exotic holders.
#[inline(never)]
pub(crate) fn accessor_receiver_or(holder: f64) -> f64 {
    accessor_receiver_override_take().unwrap_or(holder)
}

pub(crate) fn accessor_receiver_override_armed() -> bool {
    ACCESSOR_RECEIVER_OVERRIDE.with(|c| c.get().is_some())
}

/// Landing pad: whatever read armed the cell was abandoned by the throw.
pub(crate) fn accessor_receiver_override_clear() {
    ACCESSOR_RECEIVER_OVERRIDE.with(|c| c.set(None));
}

/// The premise of [`accessor_receiver_override_clear`], checked wherever the
/// runtime enters a function body.
#[inline(always)]
pub(crate) fn debug_assert_accessor_receiver_disarmed() {
    #[cfg(feature = "pheap-audit")]
    crate::pheap::audit::held::entering();
    debug_assert!(
        !accessor_receiver_override_armed(),
        "a function body is entered with an accessor receiver armed"
    );
}

/// Always inline: one store on the path of every read that forwards to a target.
#[inline(always)]
pub(crate) fn accessor_receiver_override_end(prev: Option<f64>) {
    ACCESSOR_RECEIVER_OVERRIDE.with(|c| c.set(prev));
}

/// `this` to pass to a class getter (vtable `getters`) found while resolving a
/// property. When the getter was reached by walking a prototype chain, `obj` is
/// the PROTOTYPE the getter lives on — bind the original instance stashed by
/// `resolve_inherited_field` instead. Take() consumes it so the getter body
/// runs with a clean override.
pub(crate) unsafe fn class_getter_this(obj: *const ObjectHeader) -> f64 {
    ACCESSOR_RECEIVER_OVERRIDE
        .with(|c| c.take())
        .unwrap_or_else(|| f64::from_bits(crate::value::js_nanbox_pointer(obj as i64).to_bits()))
}

pub(crate) unsafe fn invoke_accessor_getter(get_bits: u64, receiver: f64) -> JSValue {
    let closure = (get_bits & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
    if closure.is_null() {
        return JSValue::undefined();
    }
    // Consume any inherited-receiver override: the getter's `this` must be the
    // original instance, not the prototype the accessor lives on. Take() clears
    // it so the getter BODY runs with a fresh override (a nested inherited read
    // inside the getter gets its own).
    let eff_receiver = ACCESSOR_RECEIVER_OVERRIDE
        .with(|c| c.take())
        .unwrap_or(receiver);
    // OrdinaryCallBindThis: a primitive receiver (accessor inherited from
    // Number.prototype / Object.prototype etc.) is boxed ONCE up front for a
    // sloppy getter; a strict getter observes the raw primitive.
    //
    // #9417: every value below is GC-managed and lives across an allocation.
    // `coerce_call_this` boxes a primitive receiver, `clone_closure_rebind_this`
    // allocates a fresh `ClosureHeader`, and the getter call runs USER CODE —
    // any of the three can drive an evacuating young-gen minor. A bare Rust
    // local is exactly the slot the collector cannot see or rewrite (#7249,
    // #7498), and the receiver here is not merely read afterwards: it is
    // passed to the getter as its `this`. A stale copy would install a
    // pre-collection address as the getter's `this`, after which every ordinary property read off it answers
    // `undefined` (`js_object_get_own_field_or_undef` fails its
    // `obj_type == GC_TYPE_OBJECT` check on the retired cell and returns
    // TAG_UNDEFINED rather than faulting) — the silent-wrong-answer shape
    // claude-code reported as `Cannot read properties of undefined (reading
    // 'def')` on its unauthenticated path.
    //
    // Root all four and re-read each at its point of use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let get_h = scope.root_nanbox_u64(get_bits);
    let recv_h = scope.root_nanbox_f64(eff_receiver);

    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        return JSValue::from_bits(
            crate::object::host_global::call_function(
                get_h.get_nanbox_f64(),
                recv_h.get_nanbox_f64(),
                &[],
            )
            .to_bits(),
        );
    }
    let coerced = crate::closure::coerce_call_this(
        f64::from_bits(get_h.get_nanbox_u64()),
        recv_h.get_nanbox_f64(),
    );
    let recv_h = scope.root_nanbox_f64(coerced);
    let call_bits =
        crate::closure::clone_closure_rebind_this(get_h.get_nanbox_u64(), recv_h.get_nanbox_f64());
    let call_h = scope.root_nanbox_u64(call_bits);
    if (call_h.get_nanbox_u64() & crate::value::POINTER_MASK) == 0 {
        return JSValue::undefined();
    }
    let closure = (call_h.get_nanbox_u64() & crate::value::POINTER_MASK)
        as *const crate::closure::ClosureHeader;
    let result_f64 = {
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        // R-INTERP-NS: a program getter is its own writer.
        let word = crate::dyn_eval_hooks::suspend_write_target(closure);
        let r = crate::closure::js_closure_call0(
            closure,
            crate::closure::JsThis::from_f64(recv_h.get_nanbox_f64()),
        );
        crate::dyn_eval_hooks::resume_write_target(word);
        r
    };
    JSValue::from_bits(result_f64.to_bits())
}

/// Setter analog of [`invoke_accessor_getter`]: rebinds `this` to the
/// receiver and invokes the setter closure with the assigned value.
pub(crate) unsafe fn invoke_accessor_setter(set_bits: u64, receiver: f64, value: f64) {
    let closure = (set_bits & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
    if closure.is_null() {
        return;
    }
    // Strict/sloppy receiver coercion — see invoke_accessor_getter.
    // #9417: same rooting contract as `invoke_accessor_getter` — plus `value`,
    // which is a bare local across the closure-clone allocation and is then
    // handed to user code as the assigned value.
    let scope = crate::gc::RuntimeHandleScope::new();
    let set_h = scope.root_nanbox_u64(set_bits);
    let recv_h = scope.root_nanbox_f64(receiver);
    let value_h = scope.root_nanbox_f64(value);

    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        crate::object::host_global::call_function(
            set_h.get_nanbox_f64(),
            recv_h.get_nanbox_f64(),
            &[value_h.get_nanbox_f64()],
        );
        return;
    }
    let coerced = crate::closure::coerce_call_this(
        f64::from_bits(set_h.get_nanbox_u64()),
        recv_h.get_nanbox_f64(),
    );
    let recv_h = scope.root_nanbox_f64(coerced);
    let call_bits =
        crate::closure::clone_closure_rebind_this(set_h.get_nanbox_u64(), recv_h.get_nanbox_f64());
    let call_h = scope.root_nanbox_u64(call_bits);
    if (call_h.get_nanbox_u64() & crate::value::POINTER_MASK) == 0 {
        return;
    }
    let closure = (call_h.get_nanbox_u64() & crate::value::POINTER_MASK)
        as *const crate::closure::ClosureHeader;
    // R-INTERP-NS: a program setter is its own writer.
    let word = crate::dyn_eval_hooks::suspend_write_target(closure);
    let _ = crate::closure::js_closure_call1(
        closure,
        crate::closure::JsThis::from_f64(recv_h.get_nanbox_f64()),
        value_h.get_nanbox_f64(),
    );
    crate::dyn_eval_hooks::resume_write_target(word);
}

/// The caller has resolved this holder's key to `slot` under its current
/// shape. Read that lane's attributes directly, including builtin prototype
/// accessors, without classifying the receiver or searching the name again.
/// The getter may collect; no raw holder/key view is used after it runs.
#[inline]
pub(crate) unsafe fn object_accessor_at_with_live(
    obj: *const ObjectHeader,
    keys: *const ArrayHeader,
    slot: u32,
    live: u32,
) -> Option<JSValue> {
    if !super::super::key_attrs::key_is_accessor_at(keys, slot) {
        return None;
    }
    let acc = super::super::accessor_pair::slot_accessor_with_live(obj, keys, slot, live);
    if acc.get == 0 {
        return Some(JSValue::undefined());
    }
    let receiver = crate::value::js_nanbox_pointer(obj as i64);
    Some(invoke_accessor_getter(acc.get, receiver))
}

/// [`object_accessor_at_with_live`], else the data value at `position`: one
/// attribute-word load answers both the accessor question and the slot.
#[inline]
pub(crate) unsafe fn object_property_at_with_live(
    obj: *const ObjectHeader,
    keys: *const ArrayHeader,
    position: u32,
    live: u32,
) -> JSValue {
    let word = super::super::key_attrs::key_word(keys, position);
    if word as u8 & super::super::key_attrs::ENTRY_ACCESSOR != 0 {
        return object_accessor_at_with_live(obj, keys, position, live).unwrap_or_default();
    }
    if crate::object::overflow::is_table(keys) {
        return JSValue::from_bits(
            crate::object::overflow::get_from(keys.cast(), obj, position)
                .unwrap_or(crate::value::TAG_UNDEFINED),
        );
    }
    object_field_at_with_live(
        obj,
        super::super::key_attrs::slot_of_word(word, position),
        live,
    )
}

/// True when `addr` is the shared `%TypedArray%.prototype` intrinsic or one of
/// the per-kind typed-array prototypes (`Int8Array.prototype`, …). These objects
/// host the `%TypedArray%.prototype` methods/getters but are NOT themselves
/// typed arrays, so a method invoked directly on them (e.g.
/// `Int8Array.prototype.entries()`) must fail `ValidateTypedArray` and throw a
/// `TypeError`. Mirrors the per-kind/intrinsic detection in
/// the builtin-accessor read path.
pub(crate) unsafe fn is_typed_array_prototype(addr: usize) -> bool {
    if addr == 0 || (addr as u64) >> 48 != 0 || !super::super::is_valid_obj_ptr(addr as *const u8) {
        return false;
    }
    let intrinsic_proto =
        super::super::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(std::sync::atomic::Ordering::Relaxed);
    if intrinsic_proto != 0 && addr as i64 == intrinsic_proto {
        return true;
    }
    // Per-kind protos are plain `GC_TYPE_OBJECT`s carrying the proto flag in the
    // shared `_reserved` word; gate the flag read on the object type so a
    // regular array whose `_reserved` happens to collide isn't misclassified.
    let gc = (addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    crate::gc_type_is_object!((*gc).obj_type)
        && ((*gc)._reserved & crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO) != 0
}

pub(crate) unsafe fn primitive_object_prototype_accessor(
    name: &str,
    receiver: f64,
) -> Option<JSValue> {
    // A primitive inherits from this realm's intrinsic, independently of
    // assignments to the writable global constructor binding. The existing
    // movable intrinsic root supplies that identity; its shape still owns
    // every property and accessor change.
    let proto_ptr = crate::array::object_prototype_addr();
    if proto_ptr == 0 {
        return None;
    }
    let acc = get_accessor_descriptor(proto_ptr, name)?;
    if acc.get == 0 {
        return Some(JSValue::undefined());
    }
    Some(invoke_accessor_getter(acc.get, receiver))
}

unsafe fn bind_closure_value_to_receiver(value: JSValue, receiver: f64) -> JSValue {
    let bits = value.bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return value;
    }
    let ptr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(ptr) {
        return value;
    }
    JSValue::from_bits(crate::closure::clone_closure_rebind_this(bits, receiver))
}

pub(crate) unsafe fn primitive_builtin_prototype_property(
    mut key: *const crate::StringHeader,
    mut receiver: f64,
) -> Option<JSValue> {
    if key.is_null() {
        return None;
    }
    let mut proto_addr = crate::array::primitive_wrapper_prototype_addr(receiver);
    if proto_addr == 0 {
        // The first observable primitive read may need realm bootstrap.
        // Both borrowed arguments must be refreshed if bootstrap collects.
        let scope = crate::gc::RuntimeHandleScope::new();
        let key_root = scope.root_string_ptr(key);
        let receiver_root = scope.root_nanbox_f64(receiver);
        super::super::js_get_global_this();
        key = key_root.with_const_ptr::<crate::StringHeader, _>(|key_root_ptr| key_root_ptr);
        receiver = receiver_root.get_nanbox_f64();
        proto_addr = crate::array::primitive_wrapper_prototype_addr(receiver);
    }
    if proto_addr == 0 {
        return None;
    }
    let proto_ptr = proto_addr as *const ObjectHeader;
    // An ACCESSOR installed on the builtin prototype
    // (`Object.defineProperty(Number.prototype, "x", { get(){…} })`) must run
    // with the ORIGINAL primitive receiver — boxed/raw per getter strictness
    // inside `invoke_accessor_getter` — not the prototype object the accessor
    // happens to live on (which a plain field read below would hand it).
    {
        if let Some(name) = crate::string::header_str_checked(key)
            && let Some(acc) = get_accessor_descriptor(proto_ptr as usize, name)
        {
            if acc.get == 0 {
                return Some(JSValue::undefined());
            }
            return Some(invoke_accessor_getter(acc.get, receiver));
        }
    }
    // #10482: the direct-accessor short-circuit just above only covers an
    // accessor installed ON `proto_ptr` itself (`Number.prototype`). A key
    // inherited from FURTHER up the chain — `Object.prototype.__proto__`,
    // now a real accessor — resolves through this generic fallback instead,
    // which recurses into `js_object_get_field_by_name(proto_ptr, key)`.
    // That recursive walk finds the accessor on the ancestor and invokes it,
    // but with no override in place it binds `this` to whichever prototype
    // object the walk was probing (`Number.prototype`) rather than the
    // original primitive `receiver` — so `(5).__proto__` was answering
    // `Object.getPrototypeOf(Number.prototype)` (`Object.prototype`) instead
    // of `Object.getPrototypeOf(5)` (`Number.prototype`). Stash the real
    // receiver in the same thread-local override
    // `resolve_inherited_field_from_prototype` uses for the identical
    // problem one level up, so `invoke_accessor_getter` (reached from
    // inside the recursive call) picks it up via `ACCESSOR_RECEIVER_OVERRIDE`
    // instead of the prototype object it was handed.
    let prev_override = accessor_receiver_override_begin(receiver);
    let value = js_object_get_field_by_name(proto_ptr, key);
    accessor_receiver_override_end(prev_override);
    if value.is_undefined() {
        return None;
    }
    Some(bind_closure_value_to_receiver(value, receiver))
}

/// The Boolean/BigInt property-read lane carries a NaN-boxed primitive rather
/// than a raw number. A BigInt and the property key can move while resolving
/// the builtin prototype, so keep both rooted across every lookup and re-read
/// their addresses before the recursive prototype walk.
pub(crate) unsafe fn primitive_tagged_prototype_property(
    builtin_name: &[u8],
    key: *const crate::StringHeader,
    receiver: f64,
) -> Option<JSValue> {
    if key.is_null() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let key_h = scope.root_nanbox_f64(crate::value::nanbox_string_key(key));
    let receiver_h = scope.root_nanbox_f64(receiver);
    // The realm entry `%Boolean.prototype%` / `%BigInt.prototype%`, not a
    // read through the current global binding (`globalThis.Boolean = X`).
    let name = std::str::from_utf8(builtin_name).ok()?;
    let proto_h = scope.root_nanbox_f64(crate::object::builtin_prototype_value(name));
    let proto_value = JSValue::from_bits(proto_h.get_nanbox_u64());
    if !proto_value.is_pointer() {
        return None;
    }

    {
        let key_ptr = JSValue::from_bits(key_h.get_nanbox_u64()).as_string_ptr();
        if let Some(name) = crate::string::header_str_checked(key_ptr) {
            let proto_ptr =
                JSValue::from_bits(proto_h.get_nanbox_u64()).as_pointer::<ObjectHeader>();
            if let Some(acc) = get_accessor_descriptor(proto_ptr as usize, name) {
                if acc.get == 0 {
                    return Some(JSValue::undefined());
                }
                return Some(invoke_accessor_getter(acc.get, receiver_h.get_nanbox_f64()));
            }
        }
    }

    let prev_override = accessor_receiver_override_begin(receiver_h.get_nanbox_f64());
    let prev_h = prev_override.map(|value| scope.root_nanbox_f64(value));
    let proto_ptr = JSValue::from_bits(proto_h.get_nanbox_u64()).as_pointer::<ObjectHeader>();
    let key_ptr = JSValue::from_bits(key_h.get_nanbox_u64()).as_string_ptr();
    let value = js_object_get_field_by_name(proto_ptr, key_ptr);
    accessor_receiver_override_end(prev_h.map(|handle| handle.get_nanbox_f64()));
    if value.is_undefined() {
        return None;
    }
    let value_h = scope.root_nanbox_u64(value.bits());
    Some(bind_closure_value_to_receiver(
        JSValue::from_bits(value_h.get_nanbox_u64()),
        receiver_h.get_nanbox_f64(),
    ))
}

pub(crate) unsafe fn string_index_value(
    str_value: f64,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    if key.is_null() {
        return None;
    }
    let str_ptr =
        crate::value::js_get_string_pointer_unified(str_value) as *const crate::StringHeader;
    if str_ptr.is_null() {
        return None;
    }
    let key_value = JSValue::string_ptr(key as *mut crate::StringHeader);
    let value = crate::string::js_string_index_get(str_ptr, f64::from_bits(key_value.bits()));
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_undefined() {
        None
    } else {
        Some(js_value)
    }
}

/// Resolve an inherited `Array.prototype` property for an Array-subclass
/// instance after its own fields and class-declared methods have missed.
/// An explicit per-instance prototype replaces the ordinary class chain and
/// therefore suppresses this implicit fallback.
pub(crate) unsafe fn array_subclass_prototype_field(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    if obj.is_null()
        || key.is_null()
        || super::super::prototype_chain::object_static_prototype(obj as usize).is_some()
        || !crate::array::is_array_subclass_class_id((*obj).class_id)
    {
        return None;
    }
    // The caller's key string itself, rooted across the lookup: no copy of
    // it is allocated (PCL3 #7 KEYCOPY).
    array_prototype_property_value_key(key, obj as usize)
}

/// [`array_prototype_property_value_key`] of a name the caller holds as
/// text (a literal such as `constructor` or `toJSON`, or a method name): its
/// property atom, interned once with the receiver rooted. A caller that holds
/// the key string passes it to the key form instead.
pub(crate) unsafe fn array_prototype_property_value(
    name: &str,
    receiver_addr: usize,
) -> Option<JSValue> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(receiver_addr as i64));
    // `name` may borrow a heap payload (#7498, see the key form): own its
    // bytes before the intern, which can allocate.
    let name_copy = super::HeapKeyBytes::copy_of(name.as_bytes());
    let key = crate::string::canonical_key(name_copy.as_bytes());
    if key.is_null() {
        return None;
    }
    array_prototype_property_value_key(
        key,
        crate::value::js_nanbox_get_pointer(receiver_h.get_nanbox_f64()) as usize,
    )
}

/// The inherited `Array.prototype` (or recorded `[[Prototype]]`) property
/// `key` of the array `receiver_addr`. `key` is the caller's key string, used
/// as the lookup key throughout: rooted in this scope with the receiver, never
/// copied to a fresh heap string or re-interned (PCL3 #7 KEYCOPY). `None`
/// when the key is not UTF-8 or nothing on the chain holds it.
pub(crate) unsafe fn array_prototype_property_value_key(
    key: *const crate::StringHeader,
    receiver_addr: usize,
) -> Option<JSValue> {
    if key.is_null() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(receiver_addr as i64));
    let key_h = scope.root_nanbox_f64(crate::value::nanbox_string_key(
        key as *mut crate::StringHeader,
    ));
    // #7498 — THE FAULT `PERRY_GC_PROTECT_FROMSPACE=1` REPORTS FOR
    // `[...obj.arr]`: a `&str` sliced out of a key `StringHeader`'s payload is
    // a BORROW OF THE GC HEAP, which the collector can neither see nor
    // rewrite, and intrinsic resolution or a getter below can allocate and
    // move the key. The by-name consumers below that take `&str` therefore
    // read an owned copy of the bytes ([`HeapKeyBytes`]: inline up to 64
    // bytes, no allocation); the key itself stays the rooted string.
    let name_copy = super::HeapKeyBytes::copy_of_key(key);
    let name: &str = std::str::from_utf8(name_copy.as_bytes()).ok()?;
    let receiver_addr =
        || crate::value::js_nanbox_get_pointer(receiver_h.get_nanbox_f64()) as usize;
    let key = || {
        crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64()) as *const crate::StringHeader
    };

    // #9192: an explicit `Object.setPrototypeOf(arr, p)` REPLACES the implicit
    // `Array.prototype` chain this function otherwise hardcodes. Before the fix
    // a retargeted array both failed to inherit `p`'s named properties AND kept
    // inheriting `Array.prototype`'s — `Object.setPrototypeOf(a, {foo:1})` left
    // `a.foo` undefined while `typeof a.map` stayed `"function"` (node: `1` and
    // `"undefined"`). `null` inherits nothing at all.
    //
    // The two callers that pass a NON-array receiver here
    // (`array_subclass_prototype_field` and the `fill` fallback in
    // `native_call_method`) already require the absence of a recorded
    // prototype, so this branch is reachable only for a retargeted array.
    if let Some(proto_bits) =
        super::super::prototype_chain::object_static_prototype(receiver_addr())
    {
        if proto_bits == crate::value::TAG_NULL {
            return None;
        }
        return super::super::prototype_chain::resolve_inherited_field_from_prototype(
            receiver_addr(),
            proto_bits,
            key(),
        );
    }

    // An array inherits the realm's intrinsic prototype, independently of
    // the writable global Array binding. Its existing rooted address also
    // avoids looking up that constructor and its prototype on every miss.
    let mut proto_addr = crate::array::array_prototype_addr();
    if proto_addr == 0 {
        // Identity-only array write paths deliberately leave the realm lazy.
        // An observable inherited read must complete it on first use.
        crate::object::js_get_global_this();
        proto_addr = crate::array::array_prototype_addr();
        if proto_addr == 0 {
            return None;
        }
    }
    let proto = crate::value::js_nanbox_pointer(proto_addr as i64);
    // #7498: the receiver and the key are rooted before intrinsic resolution
    // above; Array.prototype is rooted before the calls below, which can
    // collect (`js_object_get_field_by_name` runs getters and
    // `default_object_prototype_property_value` interns another key).
    let proto_h = scope.root_nanbox_f64(proto);
    let proto_ptr = || crate::value::js_nanbox_get_pointer(proto_h.get_nanbox_f64()) as usize;

    // An accessor has a holder slot too. Its pair must be read before the
    // data-property probe, and an absent getter still shadows the next holder.
    if let Some(acc) = get_accessor_descriptor(proto_ptr(), name) {
        let value = if acc.get == 0 {
            JSValue::undefined()
        } else {
            invoke_accessor_getter(
                acc.get,
                crate::value::js_nanbox_pointer(receiver_addr() as i64),
            )
        };
        return Some(value);
    }
    if let Some(v) = own_data_field_by_name(proto_ptr() as *const ObjectHeader, key()) {
        return Some(v);
    }
    if let Some(v) = crate::array::array_named_property_get_by_name(
        proto_ptr() as *const crate::array::ArrayHeader,
        name,
    ) {
        return Some(JSValue::from_bits(v.to_bits()));
    }
    // The intrinsic's recorded parent is authoritative too. In particular a
    // relink to a null-rooted chain must never fall back to Object.prototype.
    if let Some(parent) = super::super::prototype_chain::object_static_prototype(proto_ptr()) {
        return super::super::prototype_chain::resolve_inherited_field_from_prototype(
            receiver_addr(),
            parent,
            key(),
        );
    }
    if proto_ptr() == receiver_addr() {
        return default_object_prototype_property_value(receiver_addr(), key());
    }
    let receiver = crate::value::js_nanbox_pointer(receiver_addr() as i64);
    let prev_override = accessor_receiver_override_begin(receiver);
    let prev_override_h = prev_override.map(|v| scope.root_nanbox_f64(v));
    let v = js_object_get_field_by_name(proto_ptr() as *const ObjectHeader, key());
    accessor_receiver_override_end(prev_override_h.map(|h| h.get_nanbox_f64()));
    if v.is_undefined() {
        default_object_prototype_property_value(receiver_addr(), key())
    } else {
        Some(v)
    }
}
