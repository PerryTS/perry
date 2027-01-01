//! Ordinary receiver-aware property assignment.
use super::*;

/// Extract the heap pointer (48-bit) of a NaN-boxed value (POINTER_TAG /
/// STRING_TAG / a native id). Every other value answers 0: a word whose top
/// 16 bits are clear is a Number (a denormal, or +0), not a raw pointer.
pub(crate) fn extract_pointer(bits: u64) -> u64 {
    let top = bits >> 48;
    // A native id reaches the by-name/handle dispatch as its raw id.
    if top == 0x7FFD
        || crate::value::is_heap_string_bits(bits)
        || top == (crate::value::HANDLE_TAG >> 48)
    {
        bits & POINTER_MASK
    } else {
        0
    }
}

pub(crate) fn small_handle_from_value(value: f64) -> Option<i64> {
    let bits = value.to_bits();
    let top = bits >> 48;
    if top == (crate::value::HANDLE_TAG >> 48) {
        let raw = (bits & POINTER_MASK) as i64;
        if raw > 0 && (raw as usize) < crate::value::addr_class::HANDLE_BAND_MAX {
            return Some(raw);
        }
    } else if top == 0 && crate::value::addr_class::is_small_handle(bits as usize) {
        return Some(bits as i64);
    }
    None
}

pub(crate) fn set_handle_property(target: f64, key: f64, value: f64) -> Option<bool> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(value);
    let handle = small_handle_from_value(target.get_nanbox_f64())?;
    let Some(name) = key_to_rust_string(key.get_nanbox_f64()) else {
        // A SYMBOL-keyed write on a small native handle (e.g. the
        // @hono/node-server `incoming[wrapBodyStream] = true` on the HTTP
        // IncomingMessage handle). The handle is not a heap ObjectHeader, so
        // it has no field storage; route the write to the per-object symbol
        // side table (keyed by the handle pointer, exactly like a plain
        // object) and report success. Returning `Some(false)` here made
        // strict-mode assignment throw `TypeError: Cannot assign to read only
        // property` and 500 every POST/PUT served by Hono's node adapter.
        if unsafe { crate::symbol::js_is_symbol(key.get_nanbox_f64()) } != 0 {
            unsafe {
                crate::symbol::js_object_set_symbol_property(
                    target.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                    value.get_nanbox_f64(),
                )
            };
            return Some(true);
        }
        return Some(false);
    };
    if name == "__proto__" {
        legacy_dunder_proto_set(target.get_nanbox_f64(), value.get_nanbox_f64());
        return Some(true);
    }
    if let Some(done) = crate::object::handle_expando::handle_expando_special_set(
        handle,
        &name,
        value.get_nanbox_f64(),
    ) {
        return Some(done);
    }
    if let Some(dispatch) = crate::object::handle_property_set_dispatch() {
        unsafe { dispatch(handle, name.as_ptr(), name.len(), value.get_nanbox_f64()) };
    }
    Some(true)
}

pub(crate) fn target_get_property_key(target: f64, property_key: f64) -> f64 {
    if unsafe { crate::symbol::js_is_symbol(property_key) } != 0 {
        return unsafe { crate::symbol::js_object_get_symbol_property(target, property_key) };
    }
    let key_ptr =
        crate::value::js_get_string_pointer_unified(property_key) as *const crate::StringHeader;
    if key_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Class constructors use Perry's INT32-tagged ClassRef representation,
    // not a heap pointer. Preserve those bits exactly as the ordinary dynamic
    // class-property path does; pointer extraction would turn the target into
    // null and make `new Proxy(C, {}).staticMethod` read as `undefined`.
    if crate::object::class_ref_id(target).is_some() {
        return crate::object::js_object_get_field_by_name_f64(
            target.to_bits() as *const crate::ObjectHeader,
            key_ptr,
        );
    }
    let obj_ptr = extract_pointer(target.to_bits()) as *const crate::ObjectHeader;
    if obj_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    crate::object::js_object_get_field_by_name_f64(obj_ptr, key_ptr)
}

/// `Reflect.set` with an explicit receiver: OrdinarySet(target, P, V,
/// receiver), boolean result NaN-boxed.
pub(crate) fn reflect_ordinary_set_with_receiver(
    target: f64,
    property_key: f64,
    value: f64,
    receiver: f64,
) -> f64 {
    nanbox_bool(ordinary_set_with_receiver(
        target,
        property_key,
        value,
        receiver,
    ))
}

pub(crate) fn target_set(target: f64, key: f64, value: f64) {
    // #6935: `js_to_property_key` runs a user `Symbol.toPrimitive` / `toString`
    // / `valueOf` for an object key (and allocates for every primitive one), so
    // it can trigger a GC that **evacuates** live objects. Both the `target`
    // receiver and the `value` being written into it were raw NaN-boxed Rust
    // locals across the call — a stale target dropped the write onto a
    // forwarding stub, a stale value stored a dangling pointer in a live
    // object. `target_get` already roots; this write sibling did not.
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_u64(target.to_bits());
    let value_handle = scope.root_nanbox_f64(value);
    let property_key = unsafe { crate::object::js_to_property_key(key) };
    let property_key = scope.root_nanbox_f64(property_key).get_nanbox_f64();
    let target = f64::from_bits(target_handle.get_nanbox_u64());
    let value = value_handle.get_nanbox_f64();
    if unsafe { crate::symbol::js_is_symbol(property_key) } != 0 {
        unsafe {
            crate::symbol::js_object_set_symbol_property(target, property_key, value);
        }
        return;
    }
    // #6943 audit: this `js_string_coerce` is provably INERT and needs no
    // rooting. `js_to_property_key` returns either a Symbol — taken by the
    // early return above — or `js_nanbox_string(heap_ptr)`, i.e. an
    // already-heap `STRING_TAG` value, which `js_string_coerce` hands straight
    // back without touching the allocator.
    let key_ptr = crate::builtins::js_string_coerce(property_key) as *const crate::StringHeader;
    if crate::object::class_ref_id(target).is_some() {
        // Preserve the INT32-tagged class-ref bits so class dynamic props
        // land in CLASS_DYNAMIC_PROPS instead of being pointer-extracted to 0.
        if !key_ptr.is_null() {
            crate::object::js_object_set_field_by_name(
                target.to_bits() as *mut crate::ObjectHeader,
                key_ptr,
                value,
            );
        }
        return;
    }
    let obj_addr = extract_pointer(target.to_bits()) as usize;
    if crate::closure::is_closure_ptr(obj_addr) {
        if let Some(name) = key_to_rust_string(property_key) {
            crate::closure::closure_set_dynamic_prop(obj_addr, &name, value);
        }
        return;
    }
    let obj_ptr = obj_addr as *mut crate::ObjectHeader;
    if obj_ptr.is_null() || key_ptr.is_null() {
        return;
    }
    crate::object::js_object_set_field_by_name(obj_ptr, key_ptr, value);
}

/// [`target_set`] for `[[Set]]`'s ordinary data store once its interception
/// checks proved nothing on the chain intercepts `key`
/// ([`ordinary_set_with_receiver`]'s fast arm): a plain object's index key
/// may take an elements store here (`array::plain_elements`). Definitions
/// never come this way, so no attribute is recorded for a key the store took.
fn target_set_admitting_elements(target: f64, key: f64, value: f64) {
    let bits = target.to_bits();
    let key_js = crate::JSValue::from_bits(key.to_bits());
    // A heap-string property key (what `js_to_property_key` hands this arm
    // for a Number) is read in place: no coercion, no allocation.
    if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG && key_js.is_string() {
        let obj = (bits & crate::value::POINTER_MASK) as *mut crate::ObjectHeader;
        let key_ptr = key_js.as_string_ptr();
        if unsafe { crate::array::plain_elements::set_by_name_admitting(obj, key_ptr, value) } {
            return;
        }
    }
    target_set(target, key, value);
}

pub(crate) fn raw_ptr_from_value(value: f64) -> Option<usize> {
    let bits = value.to_bits();
    let top16 = bits >> 48;
    // A value names an object by its tag alone: a word with clear top 16 bits
    // is a Number (a denormal), never an address.
    if top16 != (POINTER_TAG >> 48) {
        return None;
    }
    let raw = (bits & POINTER_MASK) as usize;
    // #7531: `value` is a Proxy `target`/`key` candidate -- caller-supplied,
    // so it can be a fetch/zlib/proxy/common-registry handle id. The old
    // floor (`GC_HEADER_SIZE + 0x1000`) sits below every handle band; the
    // local name `raw` also made this invisible to
    // `scripts/check/addr_class_inventory.py`'s `handle-floor` regex (it only
    // matches `ptr`/`addr`/`bits`-shaped identifiers), so this was debt the
    // ratchet could not see. `array_ptr_from_value` derefs
    // `raw - GC_HEADER_SIZE` right after this with only a magnitude-only
    // `is_valid_obj_ptr` guard in between, so a handle id reached that
    // deref.
    if !crate::value::addr_class::is_above_handle_band(raw) {
        return None;
    }
    Some(raw)
}

pub(crate) fn array_ptr_from_value(value: f64) -> Option<*mut crate::array::ArrayHeader> {
    let raw = raw_ptr_from_value(value)?;
    if crate::buffer::is_registered_buffer(raw)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some()
        || !crate::object::is_valid_obj_ptr(raw as *const u8)
    {
        return None;
    }
    unsafe {
        let gc = crate::value::addr_class::try_read_gc_header(raw)?;
        if crate::gc_type_is_array!(gc.obj_type) || gc.obj_type == crate::gc::GC_TYPE_LAZY_ARRAY {
            Some(raw as *mut crate::array::ArrayHeader)
        } else {
            None
        }
    }
}

pub(crate) fn key_equals(key: f64, name: &[u8]) -> bool {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some((ptr, len)) = crate::string::str_bytes_from_jsvalue(key, &mut scratch) else {
        return false;
    };
    if ptr.is_null() || len as usize != name.len() {
        return false;
    }
    unsafe { std::slice::from_raw_parts(ptr, len as usize) == name }
}

pub(crate) fn key_is_length(key: f64) -> bool {
    key_equals(key, b"length")
}

/// Does deleting `key` off `target` hit a non-configurable exotic own property
/// that lives outside the ordinary descriptor table? Covers an Array's `length`
/// and a plain (non-arrow, non-bound) function's `prototype` — both are
/// non-configurable, so `Reflect.deleteProperty` / `delete` must report failure.
pub(crate) fn is_non_configurable_exotic_own(target: f64, key: f64) -> bool {
    if array_ptr_from_value(target).is_some() && key_is_length(key) {
        return true;
    }
    if key_equals(key, b"prototype") {
        let raw = extract_pointer(target.to_bits()) as usize;
        if raw != 0 && crate::closure::is_closure_ptr(raw) {
            let closure = raw as *const crate::closure::ClosureHeader;
            // Arrow and bound functions have no own `prototype` slot at all, so
            // deleting it succeeds vacuously; only a plain function's `prototype`
            // is a non-configurable own property.
            if !crate::closure::closure_is_arrow(closure)
                && !crate::closure::closure_is_bound_method(closure)
                && !crate::closure::closure_body_is_non_constructor(closure)
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn parse_canonical_nonnegative_i32(bytes: &[u8]) -> Option<i32> {
    if bytes.is_empty() || (bytes.len() > 1 && bytes[0] == b'0') {
        return None;
    }
    let mut value = 0u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add((byte - b'0') as u32)?;
        if value > i32::MAX as u32 {
            return None;
        }
    }
    Some(value as i32)
}

pub(crate) fn integer_index_key(key: f64) -> Option<i32> {
    if !key.is_nan() {
        return (key.is_finite() && key >= 0.0 && key.fract() == 0.0 && key <= i32::MAX as f64)
            .then_some(key as i32);
    }

    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (ptr, len) = crate::string::str_bytes_from_jsvalue(key, &mut scratch)?;
    if ptr.is_null() {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    parse_canonical_nonnegative_i32(bytes)
}

pub(crate) fn set_integer_indexed_exotic(target: f64, key: f64, value: f64) -> bool {
    let Some(index) = integer_index_key(key) else {
        return false;
    };
    let Some(raw) = raw_ptr_from_value(target) else {
        return false;
    };
    // #8149: `ArrayBuffer` / `SharedArrayBuffer` / `DataView` are registered
    // buffers, but they are NOT integer-indexed exotic objects — `dv[0] = 7`
    // creates an ORDINARY own property in node and leaves the byte at 0.
    // `set_nonindexed_buffer_named_self` does that.
    if crate::buffer::is_non_indexed_buffer_view(raw) {
        return false;
    }
    if crate::buffer::is_registered_buffer(raw) {
        crate::buffer::js_buffer_set_value(raw as *mut crate::buffer::BufferHeader, index, value);
        return true;
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some() {
        crate::typedarray_hook_slots::js_typed_array_set(
            raw as *mut crate::typedarray_hook_slots::TypedArrayHeader,
            index,
            value,
        );
        return true;
    }
    false
}

#[derive(Clone, Copy)]
pub(crate) enum OwnSetDescriptor {
    Data { writable: bool },
    Accessor { setter_bits: u64 },
}

pub(crate) fn key_to_rust_string(value: f64) -> Option<String> {
    if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        return None;
    }
    let key_str = crate::builtins::js_string_coerce(value);
    if key_str.is_null() {
        return None;
    }
    unsafe {
        let name_ptr = (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let name_len = (*key_str).byte_len as usize;
        std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len))
            .ok()
            .map(|s| s.to_string())
    }
}

pub(crate) fn property_key_to_rust_string(value: f64) -> Option<String> {
    let property_key = unsafe { crate::object::js_to_property_key(value) };
    key_to_rust_string(property_key)
}

pub(crate) fn own_set_descriptor(target: f64, key: f64) -> Option<OwnSetDescriptor> {
    #[cfg(feature = "native-host-objects")]
    if crate::object::perry_host_object_is_v1(target.to_bits())
        || crate::object::host_date_properties::owned(target).is_some()
        || crate::object::global_this::host_collection_intrinsics::family(target).is_some()
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target);
        let key = scope.root_nanbox_f64(key);
        let descriptor = scope.root_nanbox_f64(js_reflect_get_own_property_descriptor(
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
        ));
        if descriptor.get_nanbox_u64() == TAG_UNDEFINED {
            return None;
        }
        if unsafe {
            reflect::descriptor_field_present(descriptor.get_nanbox_f64(), b"get")
                || reflect::descriptor_field_present(descriptor.get_nanbox_f64(), b"set")
        } {
            let setter = unsafe {
                crate::value::js_dynamic_object_get_property(
                    descriptor.get_nanbox_f64(),
                    b"set".as_ptr().cast(),
                    3,
                )
            };
            return Some(OwnSetDescriptor::Accessor {
                setter_bits: if setter.to_bits() == TAG_UNDEFINED {
                    0
                } else {
                    setter.to_bits()
                },
            });
        }
        return Some(OwnSetDescriptor::Data {
            writable: unsafe {
                reflect::descriptor_bool_field(descriptor.get_nanbox_f64(), b"writable")
            } == Some(true),
        });
    }
    if small_handle_from_value(target).is_some() {
        return None;
    }
    // Object model §3.2: an optional layout key whose slot holds the hole is
    // absent (`key_view`), so the walk goes on to the prototype chain.
    if target.to_bits() & !POINTER_MASK == POINTER_TAG
        && unsafe {
            crate::object::key_view::own_key_is_hole(
                extract_pointer(target.to_bits()) as *const crate::ObjectHeader,
                crate::JSValue::from_bits(key.to_bits()),
            )
        }
    {
        return None;
    }

    // Ordinary prototype holders answer from their shape's key index. A
    // missing key is an indexed absence, not a byte scan of every builtin
    // key followed by a virtual/global property lookup.
    let addr = extract_pointer(target.to_bits()) as usize;
    let indexed_owner = unsafe {
        match crate::value::addr_class::try_read_gc_header(addr) {
            Some(header) if crate::object_has_meta_word!(header.obj_type) => {
                // The indexed answer reads the layout alone; a prototype with
                // an overflow keeps keys and attributes in its entries (object
                // model step 4), which the complete lookup below reads.
                let meta = crate::meta_read!(crate::meta_obj_from_type!(
                    addr as *const crate::ObjectHeader as *mut _,
                    header.obj_type,
                ));
                (!meta.is_null()
                    && (*meta).flags & crate::object::OBJECT_META_FLAG_IS_PROTOTYPE != 0
                    && (*meta).overflow == 0)
                    .then_some(addr)
            }
            Some(header) if crate::gc_type_is_array!(header.obj_type) => {
                let bag = crate::object::shape_store::named_bag(
                    addr as *const crate::ObjectHeader,
                    key.to_bits(),
                );
                // The array's named layout key whose slot holds the hole is
                // absent (`key_view`, object model §3.2): the walk goes on to
                // the prototype chain.
                if bag.is_some_and(|bag| {
                    crate::object::key_view::own_key_is_hole(
                        bag,
                        crate::JSValue::from_bits(key.to_bits()),
                    )
                }) {
                    return None;
                }
                // As for a prototype above: a bag with an overflow keeps its
                // keys and attributes in its entries (a delete, then a
                // re-definition), which the complete lookup below reads.
                bag.filter(|&bag| !crate::object::overflow::has_overflow(bag))
                    .map(|bag| bag as usize)
            }
            _ => None,
        }
    };
    if let Some(indexed_owner) = indexed_owner
        && let Some(shape) = unsafe {
            crate::object::shapes::object_shape_descriptor(
                indexed_owner as *const crate::ObjectHeader,
            )
        }
        && shape.object_kind.is_ordinary_layout()
    {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if let Some(bytes) = unsafe {
            crate::string::js_string_key_bytes(
                crate::JSValue::from_bits(key.to_bits()),
                &mut scratch,
            )
        } {
            let keys = shape.keys as usize as *const crate::ArrayHeader;
            use crate::object::shapes::KeysIndexVerdict;
            let verdict = if keys.is_null() {
                // Keyless dictionary shapes do not answer own absence;
                // the descriptor path below reads their receiver keys.
                KeysIndexVerdict::Unindexed
            } else {
                unsafe {
                    let hash = crate::object::key_bytes_hash(bytes.as_ptr(), bytes.len());
                    let verdict = crate::object::shapes::shape_slot_lookup_verdict(
                        shape.keys_view(),
                        bytes,
                        hash,
                        shape.logical_key_count,
                        true,
                    );
                    // A shortened mutable key list retires its old
                    // index. Rebuild before claiming absence.
                    if matches!(verdict, KeysIndexVerdict::Unindexed) {
                        crate::object::shapes::shape_slot_lookup_verdict(
                            shape.keys_view(),
                            bytes,
                            hash,
                            shape.logical_key_count,
                            true,
                        )
                    } else {
                        verdict
                    }
                }
            };
            match verdict {
                KeysIndexVerdict::Absent => return None,
                KeysIndexVerdict::Unindexed => {}
                KeysIndexVerdict::Found(slot) => {
                    let entry = unsafe { crate::object::key_attrs::keys_entry(keys, slot) };
                    if crate::object::key_attrs::entry_is_private(entry) {
                        return None;
                    }
                    if entry & crate::object::key_attrs::ENTRY_ACCESSOR != 0 {
                        let acc =
                            crate::object::get_accessor_descriptor_bytes(indexed_owner, bytes)?;
                        return Some(OwnSetDescriptor::Accessor {
                            setter_bits: acc.set,
                        });
                    }
                    return Some(OwnSetDescriptor::Data {
                        writable: entry & crate::object::key_attrs::ENTRY_NON_WRITABLE == 0,
                    });
                }
            }
        }
    }

    if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        // `undefined` is a valid value for an existing own property. Using a
        // value read as the existence probe made the first overwrite of the
        // symbol metadata installed by an async_hooks `init` callback take the
        // absent-property path and disappear on native AsyncResource handles.
        if !unsafe { crate::symbol::has_own_symbol_property(target, key) } {
            return None;
        }
        // #10481: a symbol ACCESSOR is not a data slot — report its setter so
        // the walk runs it with the receiver instead of shadowing it.
        let (owner, sym_key) = unsafe {
            (
                crate::symbol::obj_key_from_f64(target),
                crate::symbol::sym_key_from_f64(key),
            )
        };
        if let Some((_, setter_bits)) =
            crate::symbol::symbol_accessor_descriptor_bits(owner, sym_key)
        {
            return Some(OwnSetDescriptor::Accessor { setter_bits });
        }
        // An existing symbol-keyed own data property is non-writable when the
        // receiver is frozen or its per-symbol attrs say so — so a strict
        // `obj[sym] = v` is rejected (throws) rather than silently no-op'd
        // (test262 Object/freeze/frozen-object-contains-symbol-properties-strict).
        // Mirrors the string-keyed / `set_symbol_property` guards.
        let writable = !crate::symbol::symbol_property_is_non_writable(target, key);
        return Some(OwnSetDescriptor::Data { writable });
    }

    // The null-receiver guard stays BEFORE the coercion: `key_to_rust_string`
    // can run a user `toString`, and moving it earlier would make that side
    // effect observable on a path that short-circuits.
    // ClassRef constructors are non-pointer values with an own prototype.
    if extract_pointer(target.to_bits()) as usize == 0
        && crate::object::class_ref_id(target).is_none()
    {
        return None;
    }
    // #6943: `key_to_rust_string` runs the GC-capable `js_string_coerce`, and
    // `obj_ptr` is BOTH a dereferenced heap address (the typed-array probe) and
    // the raw ADDRESS KEY of the `ACCESSOR_DESCRIPTORS` /
    // `PROPERTY_DESCRIPTORS` side tables. A stale one does not crash: it
    // silently misses, so a non-writable own property or a setter-less accessor
    // reads back as "no descriptor" and the [[Set]] that should have been
    // rejected goes through. Root the receiver across the coercion and derive
    // the address afterwards. (Found in the same review pass as the `key` gap
    // below.)
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_u64(target.to_bits());
    let key_handle = scope.root_nanbox_f64(key);
    let key_name = key_to_rust_string(key);
    let target = f64::from_bits(target_handle.get_nanbox_u64());
    let Some(key_name) = key_name else {
        return surrogate_name_set_descriptor(target, key_handle.get_nanbox_f64());
    };
    // Class constructors have an immutable own prototype, which no descriptor
    // side table holds.
    if key_name == "prototype"
        && (crate::object::class_ref_id(target).is_some()
            || crate::object::class_registry::is_class_object_value(target))
    {
        return Some(OwnSetDescriptor::Data { writable: false });
    }
    let obj_ptr = extract_pointer(target.to_bits()) as usize;
    if obj_ptr == 0 {
        return None;
    }
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active()
        && let Some(error) = crate::object::global_this::host_error_intrinsics::owned_error(target)
    {
        if let Some(accessor) = crate::object::get_accessor_descriptor(obj_ptr, &key_name) {
            return Some(OwnSetDescriptor::Accessor {
                setter_bits: accessor.set,
            });
        }
        let builtin = unsafe { crate::error::js_error_has_builtin_own_property(error, &key_name) };
        if builtin
            || crate::object::exotic_expando::value_lookup(
                crate::object::exotic_expando::ExoticKind::Error,
                obj_ptr,
                &key_name,
            )
            .is_some()
        {
            return Some(OwnSetDescriptor::Data {
                writable: crate::object::get_property_attrs(obj_ptr, &key_name)
                    .is_none_or(|attrs| attrs.writable()),
            });
        }
        return None;
    }
    // A typed array keeps its ordinary (non-index) own expando properties and
    // their descriptors in the typed-array side tables, which the generic
    // address-keyed lookups below skip (`object_has_descriptors` is
    // deliberately gated off for typed arrays). Consult that state directly so
    // a non-writable own data property / setter-less accessor rejects the write
    // (test262 TypedArray internals/Set key-is-not-numeric-index).
    if crate::typedarray_props::is_typed_array_owner(obj_ptr) {
        return match crate::typedarray_props::typed_array_own_set_descriptor(obj_ptr, &key_name) {
            Some(crate::typedarray_props::TypedArrayOwnSetDescriptor::Data { writable }) => {
                Some(OwnSetDescriptor::Data { writable })
            }
            Some(crate::typedarray_props::TypedArrayOwnSetDescriptor::Accessor { setter_bits }) => {
                Some(OwnSetDescriptor::Accessor { setter_bits })
            }
            None => None,
        };
    }
    // `ACCESSOR_DESCRIPTORS` / `PROPERTY_DESCRIPTORS` are keyed by raw address,
    // so a fresh object reusing a freed address would otherwise read back the
    // previous tenant's stale getter-only accessor / non-writable descriptor and
    // report this `obj.k = v` as read-only — falsely throwing "Cannot assign to
    // read only property" on a plain `{}` (Next.js app-page-turbo runtime's
    // `exports.Fragment = …`, reached here once a descriptor on Object.prototype
    // disables the plain-object [[Set]] fast path process-wide, #5054). Gate on
    // the per-object `OBJ_FLAG_HAS_DESCRIPTORS` flag — set reliably for every
    // descriptor installed on a `GC_TYPE_OBJECT`, and clear on a fresh
    // allocation. Closures don't carry the flag, so keep consulting the side
    // tables for them (their `name`/`length` + user `defineProperty` descriptors
    // live there).
    // A class function object's static accessor is an accessor property of
    // its own-property object (#11521: a getter-only one refuses the write).
    // Its own data properties live in the same object; anything else is not
    // own, and the walk continues at the class's [[Prototype]].
    if let Some(class_id) = crate::object::class_value::class_closure_id(obj_ptr) {
        if key_name == "prototype" {
            return Some(OwnSetDescriptor::Data { writable: false });
        }
        if let Some((acc, _, _)) =
            crate::object::class_value::class_static_own_accessor(class_id, &key_name)
        {
            return Some(OwnSetDescriptor::Accessor {
                setter_bits: acc.set,
            });
        }
        if crate::object::class_value::class_static_get(class_id, &key_name).is_some() {
            let writable = crate::object::class_static_defined_attrs(class_id, &key_name)
                .is_none_or(|(writable, _, _)| writable);
            return Some(OwnSetDescriptor::Data { writable });
        }
        return None;
    }
    if crate::object::object_has_descriptors(obj_ptr)
        || unsafe {
            crate::object::key_attrs::attrs_live_in_keys(obj_ptr)
                && crate::object::key_attrs::object_summary(obj_ptr as *const crate::ObjectHeader)
                    != 0
        }
        || crate::closure::is_closure_ptr(obj_ptr)
    {
        if let Some(acc) = crate::object::get_accessor_descriptor(obj_ptr, &key_name) {
            return Some(OwnSetDescriptor::Accessor {
                setter_bits: acc.set,
            });
        }
        if let Some(attrs) = crate::object::get_property_attrs(obj_ptr, &key_name) {
            return Some(OwnSetDescriptor::Data {
                writable: attrs.writable(),
            });
        }
    }
    if crate::closure::is_closure_ptr(obj_ptr) {
        if crate::object::has_own_helpers::closure_own_key_present(obj_ptr, &key_name) {
            // A function's lazily synthesized prototype is already an own
            // property. Preserve its attributes when the first operation is
            // an assignment, before any read materializes the default object.
            if key_name == "prototype" && crate::object::function_would_have_own_prototype(target) {
                // An unborn lazy builtin family's constructor: its birth gives
                // `prototype` the builtin's attributes.
                if unsafe { crate::object::birth_unborn_family_of(obj_ptr) }
                    && let Some(attrs) = crate::object::get_property_attrs(obj_ptr, &key_name)
                {
                    return Some(OwnSetDescriptor::Data {
                        writable: attrs.writable(),
                    });
                }
                crate::object::set_builtin_property_attrs(
                    obj_ptr,
                    key_name.clone(),
                    crate::object::PropertyAttrs::new(true, false, false),
                );
            }
            return Some(OwnSetDescriptor::Data {
                writable: !matches!(key_name.as_str(), "name" | "length"),
            });
        }
        return None;
    }
    if crate::object::obj_value_has_own_key(target, key) {
        return Some(OwnSetDescriptor::Data { writable: true });
    }
    // An Error's `message`, `stack`, `cause` and `errors` are own properties in
    // its cell, which is no key list.
    use crate::object::exotic_expando::{ExoticKind, exotic_expando_kind_of_value};
    // The own-key probe can collect.
    let target = f64::from_bits(target_handle.get_nanbox_u64());
    if let Some((addr, ExoticKind::Error)) = exotic_expando_kind_of_value(target) {
        // SAFETY: the kind names a live Error cell, and nothing collects here.
        unsafe {
            if crate::error::js_error_has_builtin_own_property(addr as *mut _, &key_name) {
                let attrs = crate::error::builtin_slot_attrs(addr as *const _);
                return Some(OwnSetDescriptor::Data {
                    writable: attrs.writable(),
                });
            }
        }
    }
    None
}

/// [`own_set_descriptor`] for a name with a lone surrogate: no `str`, so no
/// index and no built-in name, only a stored property.
fn surrogate_name_set_descriptor(target: f64, key: f64) -> Option<OwnSetDescriptor> {
    let owner = extract_pointer(target.to_bits()) as usize;
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // SAFETY: a string key, read before anything allocates.
    let name = unsafe {
        crate::string::js_string_key_bytes(crate::JSValue::from_bits(key.to_bits()), &mut scratch)
    }?;
    if owner == 0 {
        return None;
    }
    if let Some(acc) = crate::object::get_accessor_descriptor_bytes(owner, name) {
        return Some(OwnSetDescriptor::Accessor {
            setter_bits: acc.set,
        });
    }
    let writable = crate::object::get_property_attrs_bytes(owner, name).map(|a| a.writable());
    if writable.is_none() && !crate::object::obj_value_has_own_key(target, key) {
        return None;
    }
    Some(OwnSetDescriptor::Data {
        writable: writable.unwrap_or(true),
    })
}

pub(crate) fn prototype_of_for_set(value: f64) -> Option<f64> {
    if !reflect_value_is_object(value) {
        return None;
    }
    // A host prototype equal to the object itself reads as no prototype: a
    // cycle guard for the [[Set]] walk, as the Proxy and ordinary arms below.
    #[cfg(feature = "native-host-objects")]
    if let Some(prototype) =
        crate::object::host_structure::operation(value, 0, f64::from_bits(TAG_UNDEFINED))
    {
        return (prototype.to_bits() != TAG_NULL && prototype.to_bits() != value.to_bits())
            .then_some(prototype);
    }
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        if crate::object::global_this::host_collection_intrinsics::family(value).is_some() {
            let prototype =
                crate::object::global_this::host_collection_intrinsics::prototype_of(value)
                    .unwrap_or_else(|| {
                        crate::object::throw_object_type_error(
                            b"Collection lacks its creation-realm prototype",
                        )
                    });
            return (prototype.to_bits() != TAG_NULL).then_some(prototype);
        }
        if crate::object::host_date_properties::owned(value).is_some() {
            let prototype = crate::object::host_date_properties::prototype_of(value)
                .unwrap_or_else(|| {
                    crate::object::throw_object_type_error(
                        b"Date lacks its creation-realm prototype",
                    )
                });
            return (prototype.to_bits() != TAG_NULL).then_some(prototype);
        }
        if crate::object::global_this::host_error_intrinsics::owned_error(value).is_some() {
            let prototype = crate::object::global_this::host_error_intrinsics::prototype_of(value)
                .unwrap_or_else(|| {
                    crate::object::throw_object_type_error(
                        b"Error lacks its creation-realm prototype",
                    )
                });
            return (prototype.to_bits() != TAG_NULL).then_some(prototype);
        }
    }
    // A tagged Proxy receiver must dispatch before an ObjectHeader read.
    // Its own target/handler fields provide the prototype operation.
    if lookup(value).is_some() {
        let proto = proxy_get_prototype_of_impl(value);
        let proto_bits = proto.to_bits();
        return if proto_bits == TAG_NULL
            || proto_bits == TAG_UNDEFINED
            || proto_bits == value.to_bits()
        {
            None
        } else {
            Some(proto)
        };
    }
    let bits = value.to_bits();
    if (bits >> 48) == (POINTER_TAG >> 48) {
        let raw = (bits & POINTER_MASK) as usize;
        // #7531: `lookup(value)` above only recognizes an already-registered
        // revocable-Proxy id; a fetch/zlib/common-registry handle id (or a
        // Proxy id from a DIFFERENT realm/registry) reaches here instead.
        // The old floor (`GC_HEADER_SIZE + 0x1000`) sits below every handle
        // band, and the local name `raw` made it invisible to
        // `scripts/check/addr_class_inventory.py`'s `handle-floor` regex. Below,
        // a rejected `object_static_prototype` lookup falls through to
        // `is_valid_obj_ptr(obj)` -- a magnitude-only check whose own floor
        // is 0x1000 -- followed by an unconditional `(*obj).class_id` read,
        // so an admitted handle id reached that deref.
        // A class function object is a closure, not an ObjectHeader: its
        // [[Prototype]] is the class's (the parent class for `extends`).
        if let Some(class_id) = crate::object::class_value::class_closure_id(raw) {
            let proto = crate::object::class_value::class_prototype_addr(class_id);
            return (proto != 0 && proto != raw)
                .then(|| f64::from_bits(POINTER_TAG | proto as u64));
        }
        if crate::value::addr_class::is_above_handle_band(raw) {
            if let Some(proto_bits) = crate::object::prototype_chain::object_static_prototype(raw) {
                if proto_bits == TAG_NULL || proto_bits == TAG_UNDEFINED || proto_bits == bits {
                    return None;
                }
                return Some(f64::from_bits(proto_bits));
            }
            let obj = raw as *const crate::ObjectHeader;
            if crate::value::addr_class::is_plausible_heap_addr(raw) {
                unsafe {
                    let class_id = crate::object::class_registry::member_class_id((*obj).class_id);
                    if class_id != 0 {
                        let proto = crate::object::class_prototype_object(class_id);
                        if !proto.is_null() && proto as usize != raw {
                            return Some(crate::value::js_nanbox_pointer(proto as i64));
                        }
                    }
                }
            }
        }
    }
    let proto = crate::object::js_object_get_prototype_of(value);
    let bits = proto.to_bits();
    if bits == TAG_NULL || bits == TAG_UNDEFINED || bits == value.to_bits() {
        None
    } else {
        Some(proto)
    }
}

pub(crate) fn reflect_target_get_prototype_of(value: f64) -> f64 {
    // `null` from a Proxy is its answer: its trap is not asked again.
    if lookup(value).is_some() {
        return proxy_get_prototype_of_impl(value);
    }
    prototype_of_for_set(value).unwrap_or_else(|| crate::object::js_object_get_prototype_of(value))
}

pub(crate) fn call_setter_with_receiver(setter_bits: u64, receiver: f64, value: f64) -> bool {
    if setter_bits == 0 {
        return false;
    }
    let this_scope = crate::gc::RuntimeHandleScope::new(); // #9445
    let receiver = this_scope.root_nanbox_f64(receiver);
    let value = this_scope.root_nanbox_f64(value);
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        unsafe {
            crate::object::invoke_accessor_setter(
                setter_bits,
                receiver.get_nanbox_f64(),
                value.get_nanbox_f64(),
            );
        }
        return true;
    }
    let rebound = crate::closure::clone_closure_rebind_this(setter_bits, receiver.get_nanbox_f64());
    let closure = closure_from(f64::from_bits(rebound));
    if closure.is_null() {
        return false;
    }
    let _ = crate::closure::js_closure_call1(
        closure,
        crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
        value.get_nanbox_f64(),
    );
    true
}

/// Ordinary named-property Set for the BufferHeader-backed objects that are
/// not integer-indexed exotics (ArrayBuffer, SharedArrayBuffer, DataView).
///
/// These values have no ObjectHeader/GcHeader. The generic Set tail eventually
/// asks whether the receiver is a GC heap object before CreateDataProperty;
/// a process-global SharedArrayBuffer can therefore be rejected even though
/// the buffer registries authoritatively classify it as an Object. Walk the
/// descriptors normally, but materialize the final own data property in the
/// buffer expando table instead of the ObjectHeader store.
pub(crate) fn set_nonindexed_buffer_named_self(target: f64, key: f64, value: f64) -> Option<bool> {
    if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        return None;
    }
    let raw = raw_ptr_from_value(target)?;
    if !crate::buffer::is_non_indexed_buffer_view(raw) {
        return None;
    }
    let name = key_to_rust_string(key)?;

    // Existing own accessor/data descriptors take the same precedence as in
    // OrdinarySetWithOwnDescriptor. Buffer expandos live in side tables, so
    // inspect those tables without treating the BufferHeader as ObjectHeader.
    if let Some(accessor) = crate::object::get_accessor_descriptor(raw, &name) {
        return Some(call_setter_with_receiver(accessor.set, target, value));
    }
    if crate::buffer::buffer_has_own_prop(raw, &name) {
        if crate::object::get_property_attrs(raw, &name).is_some_and(|attrs| !attrs.writable()) {
            return Some(false);
        }
        crate::buffer::buffer_set_own_prop(raw, &name, value);
        return Some(true);
    }

    // A descriptor on the prototype can reject the write or invoke a setter.
    // A writable inherited data descriptor (including the standard
    // `.constructor`) creates an own property on the original receiver.
    let mut current = prototype_of_for_set(target);
    for _ in 0..64 {
        let Some(proto) = current else {
            break;
        };
        if let Some(desc) = own_set_descriptor(proto, key) {
            match desc {
                OwnSetDescriptor::Data { writable: false } => return Some(false),
                OwnSetDescriptor::Data { writable: true } => break,
                OwnSetDescriptor::Accessor { setter_bits } => {
                    return Some(call_setter_with_receiver(setter_bits, target, value));
                }
            }
        }
        current = prototype_of_for_set(proto);
    }

    if crate::typedarray_props::typed_array_owner_no_extend(raw) {
        return Some(false);
    }
    crate::buffer::buffer_set_own_prop(raw, &name, value);
    Some(true)
}

/// An index store on an ArrayBuffer, SharedArrayBuffer or DataView: an ordinary
/// property named `key`. A strict store that the object refuses throws.
pub(crate) fn set_buffer_index_property(raw: usize, key: &str, value: f64, strict: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
        crate::string::js_string_from_str(key) as i64,
    ));
    let owner = crate::value::js_nanbox_pointer(raw as i64);
    let stored =
        set_nonindexed_buffer_named_self(owner, key.get_nanbox_f64(), value.get_nanbox_f64());
    if strict && stored == Some(false) {
        crate::error::throw_refused_write(owner, key.get_nanbox_f64());
    }
}

/// #5129: build a fresh data property descriptor
/// `{ value, writable: true, enumerable: true, configurable: true }`
/// (the CreateDataProperty shape) for defining a property on a Proxy receiver
/// via its `[[DefineOwnProperty]]`.
pub(crate) unsafe fn build_create_data_descriptor(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_root = scope.root_nanbox_f64(value);
    let desc = crate::object::js_object_alloc(0, 4);
    let desc_handle = scope.root_raw_mut_ptr(desc);
    for (name, field) in [
        (b"value".as_slice(), value_root.get_nanbox_f64()),
        (b"writable".as_slice(), f64::from_bits(TAG_TRUE)),
        (b"enumerable".as_slice(), f64::from_bits(TAG_TRUE)),
        (b"configurable".as_slice(), f64::from_bits(TAG_TRUE)),
    ] {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        desc_handle.with_mut_ptr::<crate::ObjectHeader, _>(|desc_handle_ptr| {
            crate::object::js_object_set_field_by_name(desc_handle_ptr, key, field)
        });
    }
    desc_handle.with_mut_ptr::<crate::ObjectHeader, _>(|desc| {
        f64::from_bits(POINTER_TAG | ((desc as u64) & POINTER_MASK))
    })
}

/// Define a writable, enumerable, configurable own data property using the
/// receiver's `[[DefineOwnProperty]]`. This is the operation used by public
/// class fields: it bypasses inherited setters on ordinary objects and still
/// drives a Proxy's `defineProperty` trap.
///
/// The descriptor is a Property Descriptor record, not a JS object: no
/// descriptor object is allocated, and nothing is read back through
/// `%Object.prototype%` (an inherited `get` cannot turn it into an accessor).
pub(crate) fn create_data_property(receiver: f64, key: f64, value: f64) -> bool {
    unsafe {
        if !crate::object::object_ops::definition_target_is_object(receiver) {
            reflect_non_object_typeerror("defineProperty");
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let value = scope.root_nanbox_f64(value);
        let key = scope.root_nanbox_f64(crate::object::js_to_property_key(key));
        let descriptor =
            crate::object::object_ops::DescView::create_data(&scope, value.get_nanbox_f64());
        crate::object::object_ops::define_own_property_decoded(&scope, &receiver, &key, &descriptor)
    }
}

/// #5129: build a `{ value }`-only property descriptor — the `valueDesc` of
/// OrdinarySetWithOwnDescriptor step 2.d.iii, used to update an existing
/// writable data property on a Proxy receiver without disturbing its other
/// attributes (`writable`/`enumerable`/`configurable`).
pub(crate) unsafe fn build_value_only_descriptor(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_root = scope.root_nanbox_f64(value);
    let desc = crate::object::js_object_alloc(0, 1);
    let desc_handle = scope.root_raw_mut_ptr(desc);
    let key = crate::string::js_string_from_bytes(b"value".as_ptr(), 5);
    desc_handle.with_mut_ptr::<crate::ObjectHeader, _>(|desc_handle_ptr| {
        crate::object::js_object_set_field_by_name(
            desc_handle_ptr,
            key,
            value_root.get_nanbox_f64(),
        )
    });
    desc_handle.with_mut_ptr::<crate::ObjectHeader, _>(|desc| {
        f64::from_bits(POINTER_TAG | ((desc as u64) & POINTER_MASK))
    })
}

pub(crate) fn create_or_update_receiver_property(receiver: f64, key: f64, value: f64) -> bool {
    if crate::object::deferred_namespace::with_key_target(receiver, key, |_, _| ()).is_some() {
        return false;
    }

    if !reflect_value_is_object(receiver) {
        return false;
    }
    // Receiver.[[DefineOwnProperty]] on a native Error, Date or collection
    // cell (never its [[Set]]).
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active()
        && (crate::object::global_this::host_error_intrinsics::owned_error(receiver).is_some()
            || crate::object::host_date_properties::owned(receiver).is_some()
            || crate::object::global_this::host_collection_intrinsics::family(receiver).is_some())
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let key = scope.root_nanbox_f64(key);
        let value = scope.root_nanbox_f64(value);
        let existing = unsafe {
            crate::object::descriptors::own_property(
                receiver.get_nanbox_f64(),
                key.get_nanbox_f64(),
            )
        };
        let descriptor = if let Some(existing) = existing {
            let (_, flags) = unsafe { existing.value_and_flags() };
            if flags & crate::object::key_attrs::ENTRY_ACCESSOR != 0
                || flags & crate::object::key_attrs::ENTRY_NON_WRITABLE != 0
            {
                return false;
            }
            unsafe { build_value_only_descriptor(value.get_nanbox_f64()) }
        } else {
            unsafe { build_create_data_descriptor(value.get_nanbox_f64()) }
        };
        let descriptor = scope.root_nanbox_f64(descriptor);
        return crate::value::js_is_truthy(js_reflect_define_property(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            descriptor.get_nanbox_f64(),
        )) != 0;
    }
    #[cfg(feature = "native-host-objects")]
    if crate::object::perry_host_object_is_v1(receiver.to_bits()) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let key = scope.root_nanbox_f64(key);
        let value = scope.root_nanbox_f64(value);
        let existing = scope.root_nanbox_f64(js_reflect_get_own_property_descriptor(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
        ));
        let descriptor = if reflect_value_is_object(existing.get_nanbox_f64()) {
            let accessor = unsafe {
                reflect::descriptor_field_present(existing.get_nanbox_f64(), b"get")
                    || reflect::descriptor_field_present(existing.get_nanbox_f64(), b"set")
            };
            if accessor
                || unsafe { reflect::descriptor_bool_field(existing.get_nanbox_f64(), b"writable") }
                    != Some(true)
            {
                return false;
            }
            unsafe { build_value_only_descriptor(value.get_nanbox_f64()) }
        } else {
            unsafe { build_create_data_descriptor(value.get_nanbox_f64()) }
        };
        let descriptor = scope.root_nanbox_f64(descriptor);
        // This is Receiver.[[DefineOwnProperty]], never Receiver.[[Set]].
        return crate::value::js_is_truthy(js_reflect_define_property(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            descriptor.get_nanbox_f64(),
        )) != 0;
    }
    // #5129: a Proxy receiver — e.g. a `set` trap forwarding
    // `Reflect.set(target, key, value, proxy)` (the 4-arg form) — must route
    // through the proxy's `[[DefineOwnProperty]]` (its `defineProperty` trap,
    // or, absent a trap, a define on the proxy's target), NOT an ordinary data
    // store. This is OrdinarySetWithOwnDescriptor's tail
    // `CreateDataProperty(Receiver, P, V)`. Treating the proxy id as a heap
    // object (the `target_set` fall-through below) segfaulted; re-invoking the
    // `set` trap would have recursed infinitely.
    if lookup(receiver).is_some() {
        // OrdinarySetWithOwnDescriptor steps 2.c–2.e for a Proxy receiver. We
        // must mirror the ordinary algorithm's receiver-own-descriptor checks,
        // not jump straight to CreateDataProperty:
        //
        //   2.c existingDescriptor = Receiver.[[GetOwnProperty]](P)
        //   2.d if it exists:
        //       i.   accessor descriptor      → return false
        //       ii.  non-writable data        → return false
        //       iii. else redefine `{ value }` only (preserve other attrs)
        //   2.e else CreateDataProperty(Receiver, P, V)
        //
        // `[[GetOwnProperty]]` fires the proxy's getOwnPropertyDescriptor trap
        // (trap-less: reads its target) and returns a completed plain
        // descriptor object, or `undefined` when absent. A throwing/invariant-
        // violating trap unwinds via `js_throw` and never returns here.
        // The traps, and each descriptor built here, can collect.
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let key = scope.root_nanbox_f64(key);
        let value = scope.root_nanbox_f64(value);
        let existing = scope.root_nanbox_f64(js_reflect_get_own_property_descriptor(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
        ));
        let desc = if reflect_value_is_object(existing.get_nanbox_f64()) {
            let is_accessor = unsafe {
                reflect::descriptor_field_present(existing.get_nanbox_f64(), b"get")
                    || reflect::descriptor_field_present(existing.get_nanbox_f64(), b"set")
            };
            // A completed data descriptor always carries `writable`; treat a
            // missing flag as non-writable (reject) to stay on the safe side.
            let writable =
                unsafe { reflect::descriptor_bool_field(existing.get_nanbox_f64(), b"writable") };
            if is_accessor || writable != Some(true) {
                return false;
            }
            unsafe { build_value_only_descriptor(value.get_nanbox_f64()) }
        } else {
            unsafe { build_create_data_descriptor(value.get_nanbox_f64()) }
        };
        return crate::value::js_is_truthy(js_reflect_define_property(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            desc,
        )) != 0;
    }
    if let Some(desc) = own_set_descriptor(receiver, key) {
        match desc {
            OwnSetDescriptor::Data { writable } => {
                if !writable {
                    return false;
                }
            }
            OwnSetDescriptor::Accessor { .. } => {
                // OrdinarySetWithOwnDescriptor step 2.d.i: reaching here means
                // the source (target own) descriptor was a data property (or
                // absent -> CreateDataProperty). A RECEIVER own accessor makes
                // the algorithm return false WITHOUT invoking the setter -- the
                // setter only fires when it is the descriptor found by the
                // OrdinarySet walk itself (the Accessor arm in
                // ordinary_set_with_receiver), never through this
                // CreateDataProperty-on-receiver tail.
                return false;
            }
        }
    } else if crate::object::obj_value_no_extend(receiver) {
        return false;
    } else if unsafe { crate::object::layout_desc::family_create(receiver, key, value) } {
        // Case 2c: a family object's late key, or a key outside its layout.
        return true;
    } else {
        // OrdinarySetWithOwnDescriptor creates an OWN data property here.
        // Re-entering [[Set]] would walk the receiver's prototypes again and
        // recurse forever when that chain contains a trapless Proxy.
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let key = scope.root_nanbox_f64(key);
        let descriptor = crate::object::object_ops::DescView::create_data(&scope, value);
        return unsafe {
            crate::object::object_ops::define_own_property_decoded(
                &scope,
                &receiver,
                &key,
                &descriptor,
            )
        };
    }
    target_set(receiver, key, value);
    true
}

pub(crate) fn ordinary_set_with_receiver(target: f64, key: f64, value: f64, receiver: f64) -> bool {
    #[cfg(feature = "native-host-objects")]
    let native_scope = crate::gc::RuntimeHandleScope::new();
    #[cfg(feature = "native-host-objects")]
    let _native_roots = crate::gc::host_active().then(|| {
        (
            native_scope.root_nanbox_f64(target),
            native_scope.root_nanbox_f64(key),
            native_scope.root_nanbox_f64(value),
            native_scope.root_nanbox_f64(receiver),
        )
    });

    if crate::object::deferred_namespace::is_deferred(target) {
        return false;
    }
    if let Some(ok) = set_handle_property(target, key, value) {
        return ok;
    }

    // #5054 fast path: the spec walk below probes own_set_descriptor on the
    // target, which ends in a LINEAR keys_array scan — so every dynamic
    // `obj[key] = v` was O(own-key-count) and building a wide dynamic object
    // quadratic (10k props ~ 12s). When nothing the walk models can apply,
    // the write reduces to the ordinary data-property store:
    //   - target written as itself (receiver bits identical),
    //   - plain GC_TYPE_OBJECT with class_id 0 (no class setter machinery),
    //   - no descriptor ever installed on THIS object
    //     (OBJ_FLAG_HAS_DESCRIPTORS) and not frozen/sealed/non-extensible,
    //   - no recorded setPrototypeOf target (prototype chain is exactly
    //     Object.prototype) and no descriptor on Object.prototype,
    //   - string key.
    // The target names an object by its tag alone: a word with clear top 16
    // bits is a Number (a denormal), never a heap address.
    let target_top16 = target.to_bits() >> 48;
    if target.to_bits() == receiver.to_bits()
        && target_top16 == 0x7FFD
        && unsafe { crate::symbol::js_is_symbol(key) } == 0
    {
        let addr = extract_pointer(target.to_bits()) as usize;
        // Typed arrays must be excluded before the header probe: small TAs
        // are plain-alloc'd without a GcHeader.
        if !crate::typedarray_props::is_typed_array_owner(addr)
            && crate::object::exotic_expando::exotic_expando_kind_of_value(target).is_none()
            && !crate::closure::is_closure_ptr(addr)
        {
            unsafe {
                if let Some(header) = crate::value::addr_class::try_read_gc_header(addr) {
                    const SLOW_FLAGS: u16 = crate::gc::OBJ_FLAG_FROZEN
                        | crate::gc::OBJ_FLAG_SEALED
                        | crate::gc::OBJ_FLAG_NO_EXTEND;
                    // #10287: an own descriptor is vetted per KEY (the summary
                    // proves absence outright), so one `defineProperty` no
                    // longer sends every later store on this receiver down the
                    // full walk. Read before the coercion below: it reads key
                    // bytes only and cannot allocate.
                    if crate::gc_type_is_object!(header.obj_type)
                        && header._reserved & SLOW_FLAGS == 0
                        && crate::object::own_descriptors_skip_key(addr, key)
                    {
                        let class_id = crate::object::class_registry::member_class_id(
                            (*(addr as *const crate::ObjectHeader)).class_id,
                        );
                        if class_id == crate::object::NATIVE_MODULE_CLASS_ID
                            && crate::object::nm_namespace_hooks::nm_readonly_constant(
                                addr as *const crate::ObjectHeader,
                                key,
                            )
                            .is_some()
                        {
                            return false;
                        }
                        // #6943: BOTH arms below reach a GC-capable
                        // `js_string_coerce` on `key` — the class arm calls it
                        // directly for the store-plan key, and the plain-object
                        // arm reaches it through
                        // `object_proto_may_intercept_key` ->
                        // `obj_value_has_own_key`. The coercion is inert only
                        // for an already-heap `STRING_TAG` key; an SSO short
                        // key materializes onto the heap, a numeric key builds
                        // its stringification, and an object key runs a user
                        // `toString` / `valueOf`. Any of those can trigger a GC
                        // that **evacuates**.
                        //
                        // The rule is: when the coercion is NOT inert, every
                        // operand that outlives it must be rooted and re-read
                        // afterwards. That is four of them, not three —
                        // `addr` (the receiver, dereferenced for `plan_eligible`
                        // and passed to `class_instance_set_may_intercept`),
                        // `target` and the `value` about to be written INTO it,
                        // and **`key` itself**, which is re-used at the
                        // interception check and again at `target_set`. An
                        // object key is a `POINTER_TAG` heap value and is
                        // exactly the shape that runs the user JS which can
                        // evacuate it. (`key` was missed in the first pass of
                        // this fix; caught in review.)
                        //
                        // Only an already-heap `STRING_TAG` key is inert — it
                        // is handed straight back with no allocation — so that
                        // one shape takes no scope. Every other shape does: an
                        // SSO short key materializes onto the heap, a numeric
                        // key builds its stringification, and an object key
                        // runs a user `toString` / `valueOf`.
                        let scope = (!crate::builtins::string_coerce_is_inert(key))
                            .then(crate::gc::RuntimeHandleScope::new);
                        let roots = scope.as_ref().map(|s| {
                            (
                                s.root_nanbox_u64(target.to_bits()),
                                s.root_nanbox_f64(value),
                                s.root_raw_mut_ptr(addr as *mut u8),
                                s.root_nanbox_f64(key),
                            )
                        });
                        // Re-read an operand through its handle (or pass the
                        // original through untouched on the inert path).
                        let cur_target = || match &roots {
                            Some((t, ..)) => f64::from_bits(t.get_nanbox_u64()),
                            None => target,
                        };
                        let cur_value = || match &roots {
                            Some((_, v, ..)) => v.get_nanbox_f64(),
                            None => value,
                        };
                        let cur_addr = || match &roots {
                            Some((_, _, a, _)) => a.with_mut_ptr::<u8, _>(|a| a as usize),
                            None => addr,
                        };
                        let cur_key = || match &roots {
                            Some((_, _, _, k)) => k.get_nanbox_f64(),
                            None => key,
                        };
                        let fast_safe = if class_id == 0 {
                            // Plain object: prototype is exactly Object.prototype, and
                            // Object.prototype doesn't intercept this key (per-key, not
                            // the coarse process-wide descriptor flag — that made wide
                            // builds O(n²)). #10287: a RECORDED prototype (a
                            // function-constructed receiver, `Object.create`,
                            // `setPrototypeOf`) is walked per key rather than rejected.
                            // A receiver whose shape proves it ordinary with
                            // no chain has nothing to intercept the key.
                            use crate::object::shapes::store_kind;
                            let obj = cur_addr() as *const crate::ObjectHeader;
                            if store_kind::null_shape_proven(obj, header._reserved) {
                                true
                            } else {
                                match crate::object::prototype_chain::object_static_prototype(
                                    cur_addr(),
                                ) {
                                    None => {
                                        !crate::object::object_proto_may_intercept_key(cur_key())
                                    }
                                    // A null chain: nothing intercepts.
                                    Some(crate::value::TAG_NULL) => true,
                                    Some(_) => {
                                        !crate::object::plain_custom_prototype_may_intercept(
                                            cur_addr(),
                                            cur_key(),
                                        )
                                    }
                                }
                            }
                        } else {
                            // `DisposableStack#disposed` is a getter-only
                            // builtin accessor on a reserved native prototype.
                            // Those class ids are intentionally absent from the
                            // JS class-vtable registry, so the shared
                            // class-interception plan cannot discover it.
                            // Keep an own descriptor on the instance eligible
                            // for the normal walk; otherwise report the
                            // inherited accessor's rejected [[Set]] here
                            // (silent in sloppy PutValue, TypeError in strict).
                            let inherited_disposed_readonly = matches!(
                                class_id,
                                crate::disposable::CLASS_ID_DISPOSABLE_STACK
                                    | crate::disposable::CLASS_ID_ASYNC_DISPOSABLE_STACK
                            ) && property_key_to_rust_string(key)
                                .as_deref()
                                == Some("disposed")
                                // #6943: `property_key_to_rust_string` runs
                                // `ToPropertyKey` + `js_string_coerce`, so both
                                // operands must be re-read before this probe.
                                && own_set_descriptor(cur_target(), cur_key()).is_none();
                            if inherited_disposed_readonly {
                                return false;
                            }
                            // Class instance: a `class_id == 0` guard would send EVERY wide class-instance build down
                            // the O(own-key) slow walk (O(n²)). Safe to fast-path when no inherited accessor /
                            // non-writable anywhere in the prototype chain could intercept
                            // this key.
                            //
                            // This receiver-based [[Set]] is the dominant real-code store
                            // path (codegen emits js_put_value_set for many `obj.f = v`),
                            // and it must not re-run the full O(chain) interception walk on every
                            // call. Consult the SHARED store-plan cache first: the verdict
                            // is the identical `!class_instance_set_may_intercept(class_id,
                            // key)` that `js_object_set_field_by_name` already memoizes, so
                            // a hit on either path serves the other. Only trust a cached
                            // class-chain verdict for instances whose chain matches the
                            // class chain — SLOW_FLAGS above already excluded
                            // frozen/sealed/descriptor bits; add the per-instance
                            // divergence flags (setPrototypeOf override / null proto).
                            let key_ptr = crate::builtins::js_string_coerce(cur_key())
                                as *const crate::StringHeader;
                            // #6943: re-read the receiver AND the key through
                            // their handles — everything below uses both.
                            let addr = cur_addr();
                            let key = cur_key();
                            let interned = crate::object::interned_key_ptr(key_ptr);
                            // #6595: a per-evaluation CLASS OBJECT (what a
                            // capture-carrying class materializes as,
                            // `ShapeObjectKind::Class`) shares its
                            // template cid with its instances, and its own-data
                            // writes must reach the #6530
                            // `mirror_class_object_static_write` hook in
                            // `js_object_set_field_by_name`. Recording a plan
                            // here armed the mirror-free fast lane for the very
                            // store being vetted, so from the second same-shaped
                            // class on (shape-transition cache hit) post-class
                            // statics like bundled zod's `ZodX.create` vanished
                            // from ClassRef static dispatch. Class objects
                            // neither record nor honor store plans.
                            let plan_eligible = class_id != crate::object::NATIVE_MODULE_CLASS_ID
                                // #8113: this asks for ORDINARY specifically —
                                // it must stay FALSE for a class object or
                                // #6595 reopens. `object_is_regular` is exactly
                                // `descriptor.object_kind == Ordinary` (#8086), not the weaker
                                // "is an ObjectHeader" test.
                                && crate::object::object_is_regular(
                                    addr as *const crate::ObjectHeader,
                                )
                                && interned != 0;

                            if plan_eligible
                                && crate::object::prop_plan::store_plan_check(
                                    LayoutWord(
                                        (crate::object::shapes::object_shape_stamp(
                                            addr as *const crate::ObjectHeader,
                                        ))
                                        .0,
                                    ),
                                    interned,
                                )
                            {
                                true
                            } else {
                                let clear = !crate::object::class_instance_set_may_intercept(
                                    addr, class_id, key,
                                );
                                if clear && plan_eligible {
                                    crate::object::prop_plan::store_plan_record(
                                        LayoutWord(
                                            (crate::object::shapes::object_shape_stamp(
                                                cur_addr() as *const crate::ObjectHeader
                                            ))
                                            .0,
                                        ),
                                        interned,
                                    );
                                }
                                clear
                            }
                        };
                        // #6943: the store itself takes the refreshed receiver,
                        // KEY and payload — all three were rooted across
                        // whichever coercion the arm above performed.
                        if fast_safe {
                            target_set_admitting_elements(cur_target(), cur_key(), cur_value());
                            return true;
                        }
                    }
                }
            }
        }
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let target_h = scope.root_nanbox_f64(target);
    let key_h = scope.root_nanbox_f64(key);
    let value_h = scope.root_nanbox_f64(value);
    let receiver_h = scope.root_nanbox_f64(receiver);

    // CommonJS native-module namespaces are MUTABLE in Node — monkey-patching
    // like Next.js's `require('node:timers').setImmediate = patched` must
    // store the override (read back through the namespace vtable's
    // `get_own_field`) rather than reporting the built-in member
    // non-writable and throwing under strict mode.
    {
        let jv = crate::value::JSValue::from_bits(target.to_bits());
        if jv.is_pointer() {
            let obj = extract_pointer(target.to_bits()) as *const crate::object::ObjectHeader;
            if !obj.is_null() && unsafe { (*obj).class_id } == crate::object::NATIVE_MODULE_CLASS_ID
            {
                if unsafe { crate::object::nm_namespace_hooks::nm_readonly_constant(obj, key) }
                    .is_some()
                {
                    return false;
                }
                let module_name = unsafe { crate::object::get_module_name_from_namespace(target) };
                if let (false, Some(prop)) =
                    (module_name.is_empty(), property_key_to_rust_string(key))
                    && prop != "__module__"
                    // The key's conversion can collect: read the target again.
                    && let obj = extract_pointer(target_h.get_nanbox_u64())
                        as *const crate::object::ObjectHeader
                    && !unsafe {
                        crate::object::nm_namespace_hooks::nm_defined_unassignable(obj, &prop)
                    }
                {
                    if module_name == "buffer.Buffer" && prop == "poolSize" {
                        crate::object::set_buffer_pool_size(value_h.get_nanbox_f64());
                    } else {
                        crate::object::nm_namespace_hooks::interp_refuse_nm_member(
                            obj as usize,
                            &module_name,
                            &prop,
                            false,
                        );
                        crate::object::native_namespace_prop_override_store(
                            &module_name,
                            &prop,
                            value_h.get_nanbox_f64(),
                        );
                        unsafe {
                            crate::object::nm_namespace_hooks::nm_store_defined_slot(
                                extract_pointer(target_h.get_nanbox_u64())
                                    as *mut crate::object::ObjectHeader,
                                &prop,
                                value_h.get_nanbox_f64(),
                            )
                        };
                    }
                    return true;
                }
            }
        }
    }

    set_interceptor(
        target_h.get_nanbox_f64(),
        key_h.get_nanbox_f64(),
        value_h.get_nanbox_f64(),
        receiver_h.get_nanbox_f64(),
    )
    .unwrap_or_else(|| {
        create_or_update_receiver_property(
            receiver_h.get_nanbox_f64(),
            key_h.get_nanbox_f64(),
            value_h.get_nanbox_f64(),
        )
    })
}

/// #11201: `[[Set]]` reaching a class-backed link — a declared or
/// per-evaluation class prototype, or a class instance used as a prototype
/// (`Object.create(new C())`) — on the chain of a receiver with class id 0.
/// The link's accessors live in the class vtable, not in the descriptor tables
/// `own_set_descriptor` reads, so without this the walk ran past an inherited
/// `set x` and created an own data property instead of calling it.
///
/// A receiver WITH a class id never takes this arm: its write reaches
/// `js_object_set_field_by_name`, whose vtable walk is keyed by that id. An
/// own property of the link has already been answered by `own_set_descriptor`.
/// `Some(true)`: the setter ran; `Some(false)`: getter-only, the write is
/// rejected; `None`: no accessor for `key`, continue the walk.
pub(crate) fn class_link_accessor_set(
    current: f64,
    key: f64,
    value: f64,
    receiver: f64,
) -> Option<bool> {
    let link = extract_pointer(current.to_bits()) as *const crate::ObjectHeader;
    let recv = extract_pointer(receiver.to_bits()) as *const crate::ObjectHeader;
    if link.is_null() || crate::object::object_member_class_id(recv) != 0 {
        return None;
    }
    // A class function object is a closure (no ObjectHeader class id): its
    // static accessors are own properties `own_set_descriptor` reports.
    if crate::object::class_value::class_closure_id(link as usize).is_some() {
        return None;
    }
    let class_id = crate::object::object_member_class_id(link);
    if class_id == 0
        || class_id == crate::object::NATIVE_MODULE_CLASS_ID
        || crate::object::is_class_object_ptr(link.cast())
    {
        return None;
    }
    class_super_accessor_set(class_id, key, value, receiver)
}

pub(crate) fn class_super_accessor_set(
    parent_class_id: u32,
    key: f64,
    value: f64,
    receiver: f64,
) -> Option<bool> {
    let key_name = property_key_to_rust_string(key)?;
    // Charter step 3: the accessor is a property of the parent's prototype
    // chain. `Some(false)`: getter-only, the write is refused.
    unsafe { crate::object::class_chain_setter_apply(parent_class_id, &key_name, receiver, value) }
}

pub(crate) fn receiver_super_parent_class_id(receiver: f64) -> Option<u32> {
    let obj = extract_pointer(receiver.to_bits()) as *const crate::ObjectHeader;
    if obj.is_null() {
        return None;
    }
    let class_id = unsafe { crate::object::class_registry::member_class_id((*obj).class_id) };
    if class_id == 0 {
        return None;
    }
    crate::object::get_parent_class_id(class_id)
}

/// `super[key] = value` for class methods. The property lookup starts at the
/// parent prototype, but writes use the current `this` as Receiver.
#[unsafe(no_mangle)]
pub extern "C" fn js_super_put_value_set(
    parent_class_id: u32,
    key: f64,
    value: f64,
    receiver: f64,
    strict: i32,
) -> f64 {
    // Static-context super uses the parent CONSTRUCTOR as the lookup target,
    // while retaining the child constructor as Receiver. A statically-known
    // class parent is represented by a ClassRef; a function-valued parent is
    // the value captured at class-definition time. The previous instance-only
    // path looked at `Parent.prototype` and made valid static writes fail.
    if let Some(child_id) = crate::object::class_ref_id(receiver) {
        // A builtin parent id (`extends Error`) never gets a class function
        // object; its constructor is the class's dynamic parent value.
        let target =
            if parent_class_id != 0 && crate::object::is_class_id_registered(parent_class_id) {
                crate::object::class_value::class_value(parent_class_id)
            } else {
                crate::object::js_get_dynamic_parent_value(child_id)
            };
        let tv = crate::value::JSValue::from_bits(target.to_bits());
        if !tv.is_undefined() && !tv.is_null() {
            return js_put_value_set(target, key, value, receiver, strict);
        }
        // A base class's constructor inherits from Function.prototype. Perry
        // does not materialize that object for this path; when lookup misses,
        // OrdinarySet creates the own property on Receiver.
        return js_put_value_set(receiver, key, value, receiver, strict);
    }
    if parent_class_id == 0 && crate::object::is_class_object_value(receiver) {
        let obj = crate::value::JSValue::from_bits(receiver.to_bits())
            .as_pointer::<crate::ObjectHeader>();
        let child_id = if obj.is_null() {
            0
        } else {
            crate::object::object_member_class_id(obj)
        };
        let dynamic_parent = crate::object::js_get_dynamic_parent_value(child_id);
        if crate::value::JSValue::from_bits(dynamic_parent.to_bits()).is_undefined() {
            return js_put_value_set(receiver, key, value, receiver, strict);
        }
        return js_put_value_set(dynamic_parent, key, value, receiver, strict);
    }
    // Resolve the key once. Both conversion and an inherited setter can
    // evacuate the receiver and the assignment result.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_root = scope.root_nanbox_f64(receiver);
    let value_root = scope.root_nanbox_f64(value);
    let key_root = scope.root_nanbox_f64(unsafe { crate::object::js_to_property_key(key) });
    let receiver = receiver_root.get_nanbox_f64();
    let value = value_root.get_nanbox_f64();
    let key = key_root.get_nanbox_f64();
    let receiver_parent_class_id = receiver_super_parent_class_id(receiver);
    if let Some(ok) =
        class_super_accessor_set(parent_class_id, key, value, receiver).or_else(|| {
            receiver_parent_class_id
                .filter(|cid| *cid != parent_class_id)
                .and_then(|cid| class_super_accessor_set(cid, key, value, receiver))
        })
    {
        if !ok && strict != 0 {
            let key_name = key_to_rust_string(key_root.get_nanbox_f64())
                .unwrap_or_else(|| "property".to_string());
            crate::error::throw_immutable_write(0, &key_name);
        }
        return value_root.get_nanbox_f64();
    }

    let effective_parent_class_id = if parent_class_id != 0 {
        parent_class_id
    } else {
        receiver_parent_class_id.unwrap_or(0)
    };
    let proto = crate::object::class_prototype_object(effective_parent_class_id);
    let receiver = receiver_root.get_nanbox_f64();
    let key = key_root.get_nanbox_f64();
    let value = value_root.get_nanbox_f64();
    if !proto.is_null() {
        let target = crate::value::js_nanbox_pointer(proto as i64);
        return js_put_value_set(target, key, value, receiver, strict);
    }

    // No resolvable parent-class prototype — `super` is `Object.prototype`
    // (e.g. `class A {}` with no `extends`). Per spec `super.x = v` performs
    // the home object's prototype `[[Set]]` with `this` as the receiver, which
    // for a missing key + no inherited setter creates an own data property on
    // the receiver. Do that ordinary set instead of throwing. (Test262
    // syntax/class-body-method-definition-super-property.)
    if crate::object::deferred_namespace::is_deferred(receiver) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let key = scope.root_nanbox_f64(key);
        let value = scope.root_nanbox_f64(value);
        crate::object::deferred_namespace::with_key_target(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            |_, _| (),
        );
        return js_put_value_set(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            strict,
        );
    }
    js_put_value_set(receiver, key, value, receiver, strict)
}
