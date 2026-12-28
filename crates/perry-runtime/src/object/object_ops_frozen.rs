//! Object freeze / seal / extensibility helpers, extracted from
//! `object_ops.rs` to keep that file under the 2k-line limit. These map the
//! `Object.freeze` / `Object.seal` / `Object.preventExtensions` family (and
//! their `is*` predicates) onto shape-owned integrity and the existing header mirrors.

use super::*;

/// Restrict actual own properties, including synthesized data slots and
/// accessors. The descriptor funnel materializes data values in the bag.
unsafe fn restrict_function_keys(owner: usize, freeze: bool) {
    let _no_move = crate::gc::GcSuppressScope::new();
    let value = crate::value::js_nanbox_pointer(owner as i64);
    let names = js_object_get_own_property_names(value);
    let names = crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader;
    for i in 0..(*names).length {
        let key = crate::array::js_array_get_f64(names, i);
        let desc = js_object_get_own_property_descriptor(value, key);
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let Some(bytes) =
            crate::string::js_string_key_bytes(JSValue::from_bits(key.to_bits()), &mut scratch)
        else {
            continue;
        };
        let name = String::from_utf8_lossy(bytes).into_owned();
        super::set_property_attrs(
            owner,
            name,
            PropertyAttrs::new(
                !freeze && desc_field_true(desc, b"writable"),
                desc_field_true(desc, b"enumerable"),
                false,
            ),
        );
    }
    // Synthesized function keys are now materialized in its ordinary holder.
    // Publish integrity there too, so the named-store shape and Function twin
    // carry the same facts as the receiver header.
    if let Some(_edit) = super::descriptor_state::HolderEdit::new(owner) {
        super::descriptor_state::owner_key_target(owner).restrict(if freeze {
            super::descriptor_state::Restrict::Freeze
        } else {
            super::descriptor_state::Restrict::Seal
        });
    }
}

/// Drop `writable`/`configurable` on every own **symbol-keyed** property of
/// `obj` through the existing symbol ownership funnel. Ordinary owned tables
/// already restrict their string and symbol entries in one integrity operation;
/// other receiver families retain this normalized symbol walk.
unsafe fn mark_all_symbol_keys(
    obj: *mut ObjectHeader,
    drop_writable: bool,
    drop_configurable: bool,
) {
    let owner = obj as usize;
    for (sym_ptr, _) in crate::symbol::clone_symbol_entries_for_obj_ptr(owner) {
        let mut attrs = crate::symbol::get_symbol_property_attrs(owner, sym_ptr)
            .unwrap_or_else(|| PropertyAttrs::new(true, true, true));
        if drop_writable {
            attrs.bits &= !PropertyAttrs::WRITABLE;
        }
        if drop_configurable {
            attrs.bits &= !PropertyAttrs::CONFIGURABLE;
        }
        crate::symbol::set_symbol_property_attrs(owner, sym_ptr, attrs);
    }
}

/// Build a partial property descriptor object for `SetIntegrityLevel`:
/// `{ configurable: false }` (sealed, or a frozen accessor) or
/// `{ configurable: false, writable: false }` (a frozen data property).
unsafe fn build_integrity_descriptor(set_writable_false: bool) -> f64 {
    let _no_move = crate::gc::GcSuppressScope::new();
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    let obj = js_object_alloc(0, 2);
    let false_v = f64::from_bits(TAG_FALSE);
    let ck = crate::string::js_string_from_bytes(b"configurable".as_ptr(), 12);
    js_object_set_field_by_name(obj, ck, false_v);
    if set_writable_false {
        let wk = crate::string::js_string_from_bytes(b"writable".as_ptr(), 8);
        js_object_set_field_by_name(obj, wk, false_v);
    }
    crate::value::js_nanbox_pointer(obj as i64)
}

/// `SetIntegrityLevel(O, level)` (ECMA-262 7.3.16) for a Proxy receiver. A
/// Proxy is a small registered id, not a heap object — `extract_obj_ptr` yields
/// the fake pointer and `gc_header_for` would deref unmapped memory (the
/// `Object.seal`/`Object.freeze` proxy crash cluster). Route through the proxy
/// `[[PreventExtensions]]`, `[[OwnPropertyKeys]]`, `[[GetOwnProperty]]` and
/// `[[DefineOwnProperty]]` traps. Returns the proxy; throws a `TypeError` when a
/// trap reports failure (`PreventExtensions` false ⇒ `SetIntegrityLevel` false
/// ⇒ `Object.seal`/`Object.freeze` throw).
unsafe fn set_integrity_level_proxy(obj_value: f64, frozen: bool) -> f64 {
    let ok = crate::proxy::js_reflect_prevent_extensions(obj_value);
    if crate::value::js_is_truthy(ok) == 0 {
        throw_object_type_error(
            b"Cannot set integrity level: 'preventExtensions' trap returned falsish",
        );
    }
    let keys = crate::proxy_hooks::proxy_own_keys(obj_value);
    let scope = crate::gc::RuntimeHandleScope::new();
    let keys = scope.root_raw_const_ptr(extract_obj_ptr(keys) as *const crate::array::ArrayHeader);
    if keys.with_const_ptr::<crate::array::ArrayHeader, _>(|ptr| ptr.is_null()) {
        return obj_value;
    }
    let len = keys
        .with_const_ptr::<crate::array::ArrayHeader, _>(|ptr| crate::array::js_array_length(ptr));
    for i in 0..len {
        let key_scope = crate::gc::RuntimeHandleScope::new();
        let k =
            key_scope.root_nanbox_f64(keys.with_const_ptr::<crate::array::ArrayHeader, _>(|ptr| {
                crate::array::js_array_get_f64(ptr, i)
            }));
        let desc = if frozen {
            let cur = key_scope.root_nanbox_f64(
                crate::proxy::js_reflect_get_own_property_descriptor(obj_value, k.get_nanbox_f64()),
            );
            if crate::value::JSValue::from_bits(cur.get_nanbox_u64()).is_undefined() {
                continue;
            }
            let is_accessor = desc_has_field(cur.get_nanbox_f64(), b"get")
                || desc_has_field(cur.get_nanbox_f64(), b"set");
            build_integrity_descriptor(!is_accessor)
        } else {
            build_integrity_descriptor(false)
        };
        // DefinePropertyOrThrow: js_object_define_property routes the proxy
        // through the `[[DefineOwnProperty]]` trap and throws if it reports
        // failure, propagating the abrupt completion just like the spec.
        js_object_define_property(obj_value, k.get_nanbox_f64(), desc);
    }
    obj_value
}

/// Truthiness of a boolean descriptor field (`configurable`/`writable`).
unsafe fn desc_field_true(desc: f64, name: &[u8]) -> bool {
    let v = desc_read_field(desc, name);
    crate::value::js_is_truthy(f64::from_bits(v.bits())) != 0
}

/// `TestIntegrityLevel(O, level)` (ECMA-262 7.3.15) for a Proxy receiver. Drives
/// the `[[IsExtensible]]`, `[[OwnPropertyKeys]]` and `[[GetOwnProperty]]` traps
/// in spec order (test262 `isSealed`/`isFrozen` `proxy-no-ownkeys-returned-keys-order`
/// asserts each key returned by `ownKeys` is queried via `getOwnPropertyDescriptor`).
unsafe fn test_integrity_level_proxy(obj_value: f64, frozen: bool) -> bool {
    let ext = crate::proxy::js_reflect_is_extensible(obj_value);
    if crate::value::js_is_truthy(ext) != 0 {
        return false;
    }
    let keys = crate::proxy_hooks::proxy_own_keys(obj_value);
    let scope = crate::gc::RuntimeHandleScope::new();
    let keys = scope.root_raw_const_ptr(extract_obj_ptr(keys) as *const crate::array::ArrayHeader);
    if keys.with_const_ptr::<crate::array::ArrayHeader, _>(|ptr| ptr.is_null()) {
        return true;
    }
    let len = keys
        .with_const_ptr::<crate::array::ArrayHeader, _>(|ptr| crate::array::js_array_length(ptr));
    for i in 0..len {
        let key_scope = crate::gc::RuntimeHandleScope::new();
        let k =
            key_scope.root_nanbox_f64(keys.with_const_ptr::<crate::array::ArrayHeader, _>(|ptr| {
                crate::array::js_array_get_f64(ptr, i)
            }));
        let cur = key_scope.root_nanbox_f64(crate::proxy::js_reflect_get_own_property_descriptor(
            obj_value,
            k.get_nanbox_f64(),
        ));
        if crate::value::JSValue::from_bits(cur.get_nanbox_u64()).is_undefined() {
            continue;
        }
        if desc_field_true(cur.get_nanbox_f64(), b"configurable") {
            return false;
        }
        if frozen {
            let is_data = desc_has_field(cur.get_nanbox_f64(), b"value")
                || desc_has_field(cur.get_nanbox_f64(), b"writable");
            if is_data && desc_field_true(cur.get_nanbox_f64(), b"writable") {
                return false;
            }
        }
    }
    true
}

/// #10933: may an integrity op write `OBJ_FLAG_*` into this value's header?
///
/// The band check these call sites used to rely on keeps small registry ids
/// out, and says nothing about whether `value - 8` is a header at all. Several
/// values perry hands to JS have none: a registered symbol is a
/// `Box::into_raw`'d `SymbolHeader`, the unresolved-namespace stub is a
/// `.rodata` static (where the write FAULTS), and the async-hook handles are
/// bare `Box`es. Writing through those corrupted whatever the allocator had
/// put in front of them — measured: `Object.freeze(Symbol.for(x))` set
/// `0x7` six bytes before the symbol on 30 of 32 probes.
///
/// The right question is ownership, not magnitude, and
/// `try_read_tracked_gc_header` is the funnel that answers it: it proves the
/// allocator owns this address on THIS thread (arena membership or the
/// gc_malloc registry) instead of trusting `addr - 8` to be a header. A value
/// it refuses takes the no-op path these functions already have for a handle
/// (`Object.freeze(handle)` returns the handle —
/// `node-suite/zlib/handle-band-object-ops`).
#[inline]
unsafe fn integrity_flags_are_writable(obj: *const ObjectHeader) -> bool {
    !obj.is_null() && crate::value::addr_class::try_read_tracked_gc_header(obj as usize).is_some()
}

/// Extensibility is part of a shaped object's semantics. Retire its previous
/// ShapeId when an integrity flag changes so a shape-keyed add path cannot
/// reuse an edge learned while the object was extensible.
unsafe fn set_integrity_flags(obj: *mut ObjectHeader, flags: u16) {
    // Array growth aliases retain their old header. Integrity must restrict
    // the live owner, just like the descriptor and element readers do.
    let obj = if crate::gc_type_is_array!((*gc_header_for(obj)).obj_type) {
        super::array_object_ops::array_header(obj) as *mut ObjectHeader
    } else {
        obj
    };
    let gc = gc_header_for(obj);
    let added = (*gc)._reserved & flags != flags;
    (*gc)._reserved |= flags;
    if added {
        shapes::transition_object_shape_semantics(obj);
    }
}

/// Step 1 of every integrity-level algorithm: "If Type(O) is not Object".
/// A Symbol is pointer-tagged, and `extract_obj_ptr` hands back its cell (a
/// fresh symbol is a leaf cell of the string kind, a registered one a boxed
/// `GC_TYPE_SYMBOL`), so these entries ask the value's type, never the address.
/// Without it `Object.freeze(sym)` reached the descriptor holder refusal and
/// `Object.isFrozen(sym)` answered `false`.
#[inline]
fn is_symbol_primitive(value: f64) -> bool {
    unsafe { crate::symbol::js_is_symbol(value) != 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_object_freeze(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::integrity(obj_value, true, true) {
        return value;
    }

    #[cfg(perry_contract_checks)]
    crate::contracts::hard_value(obj_value, "Object.freeze");
    if is_symbol_primitive(obj_value) {
        return obj_value;
    }
    crate::array::subclass_elements::deopt_value(obj_value);
    if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
        return unsafe {
            set_integrity_level_proxy(obj_value, /*frozen=*/ true)
        };
    }
    if let Some(owner) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
        crate::typedarray_props::typed_array_mark_no_extend(owner);
        if unsafe { crate::typedarray_props::owner_length(owner) } != 0 {
            unsafe {
                super::descriptor_state::owner_key_target(owner)
                    .restrict(super::descriptor_state::Restrict::NoExtend)
            };
            throw_object_type_error(b"Cannot freeze array buffer views with elements");
        }
        // An empty integer-indexed owner has only its ordinary holder to restrict.
        if let Some(_edit) = super::descriptor_state::HolderEdit::new(owner) {
            unsafe {
                super::descriptor_state::owner_key_target(owner)
                    .restrict(super::descriptor_state::Restrict::Freeze)
            };
        }
        return obj_value;
    }
    unsafe {
        let obj = extract_obj_ptr(obj_value);
        crate::object::arguments::arguments_object_unmap_all(obj);
        if shapes::transition_object_integrity(
            obj,
            crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND,
        ) {
            return obj_value;
        }
        // #10933 replaced the handle-band check here with an OWNERSHIP check.
        // The band rejected a common-band registry id (crypto `Hash`, `Blob`,
        // …), which is why it was written; it could not reject a real address
        // whose `- 8` is not a header, and the `gc_header_for(obj)` write just
        // below then stored into memory belonging to something else. The
        // no-op-and-return-the-value behaviour for a rejected receiver is
        // unchanged (`node-suite/zlib/handle-band-object-ops` `Object.freeze(blob)`).
        if integrity_flags_are_writable(obj) {
            set_integrity_flags(
                obj,
                crate::gc::OBJ_FLAG_FROZEN
                    | crate::gc::OBJ_FLAG_SEALED
                    | crate::gc::OBJ_FLAG_NO_EXTEND,
            );
            // TypedArray receivers are NOT `ObjectHeader`s — the key walk
            // below would read a garbage `keys_array` off the TA header and
            // can fault depending on heap layout. The GC flags above are the
            // entire integrity state for them.
            if crate::typedarray_hook_slots::lookup_typed_array_kind(obj as usize).is_some()
                || crate::typedarray_props::typed_array_addr_from_value(obj_value).is_some()
            {
                return obj_value;
            }
            // Map / Set instances are NOT plain `ObjectHeader`s: their entries
            // live in a dedicated backing registered in the map/set tables, and
            // the `keys_array` slot the walk below reads is not a real key array.
            // `mark_all_keys` would dereference that garbage and corrupt the
            // backing — after `Object.freeze(map)`, a later `map.get(k)` /
            // `map.values()` then read a bad pointer and SIGSEGV (mime's
            // `_freeze()` froze its `#typeToExtensions` Map-of-Sets). Per spec,
            // freezing a Map/Set only makes the object non-extensible; its
            // entries stay mutable through the collection methods. So set the
            // integrity GC flags (already done above) and stop — same shape as
            // the TypedArray arm.
            if crate::map::is_registered_map(obj as usize)
                || crate::set::is_registered_set(obj as usize)
            {
                return obj_value;
            }
            // Closures: own props are `name`/`length` + dynamic props — the
            // keys_array walk below would read garbage off the ClosureHeader.
            // Record explicit non-writable/non-configurable attrs.
            // A class function object's own properties (and their
            // attributes) live in its own-property object.
            if let Some(class_id) = crate::object::class_value::class_closure_id(obj as usize) {
                crate::object::class_value::class_static_restrict_all(class_id, true);
                mark_all_symbol_keys(
                    obj, /*drop_writable=*/ true, /*drop_configurable=*/ true,
                );
                return obj_value;
            }
            if crate::closure::is_closure_ptr(obj as usize) {
                restrict_function_keys(obj as usize, true);
                mark_all_symbol_keys(
                    obj, /*drop_writable=*/ true, /*drop_configurable=*/ true,
                );
                return obj_value;
            }
            // Date / RegExp / Error exotic instances: their own props live in
            // the side tables, so freeze them there instead of the key walk.
            if let Some(kind) = super::exotic_expando::exotic_expando_kind(obj as usize) {
                for key in super::exotic_expando::exotic_own_keys(kind, obj as usize, false) {
                    let cur = super::get_property_attrs(obj as usize, &key)
                        .unwrap_or(PropertyAttrs::new(true, true, true));
                    super::set_property_attrs(
                        obj as usize,
                        key,
                        PropertyAttrs::new(false, cur.enumerable(), false),
                    );
                }
                return obj_value;
            }
            // Arrays store indices densely and named props in a side table —
            // neither is in `keys_array`, so handle them explicitly.
            if super::mark_all_array_props(
                obj, /*drop_writable=*/ true, /*drop_configurable=*/ true,
            ) {
                mark_all_symbol_keys(
                    obj, /*drop_writable=*/ true, /*drop_configurable=*/ true,
                );
                return obj_value;
            }
            // Drop writable + configurable for every existing key.
            mark_all_keys(
                obj, /*drop_writable=*/ true, false, /*drop_configurable=*/ true,
            );
            mark_all_symbol_keys(
                obj, /*drop_writable=*/ true, /*drop_configurable=*/ true,
            );
        }
    }
    obj_value
}

/// Object.seal(obj) — sets the sealed flag and drops `configurable` on every
/// existing key. Writable is preserved (sealed ≠ frozen). Returns the object.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_seal(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::integrity(obj_value, true, false) {
        return value;
    }

    #[cfg(perry_contract_checks)]
    crate::contracts::hard_value(obj_value, "Object.seal");
    if is_symbol_primitive(obj_value) {
        return obj_value;
    }
    crate::array::subclass_elements::deopt_value(obj_value);
    if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
        return unsafe {
            set_integrity_level_proxy(obj_value, /*frozen=*/ false)
        };
    }
    // A TypedArray is NOT an ObjectHeader: reading `keys_array` off its
    // header yields garbage that `mark_all_keys` then dereferences
    // (`Object.seal(new Uint32Array())` segfaulted on Linux). Seal on a TA
    // only needs the no-extend/sealed flags — integer-indexed elements are
    // exotic and never configurable through this table.
    if let Some(owner) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
        crate::typedarray_props::typed_array_mark_no_extend(owner);
        if unsafe { crate::typedarray_props::owner_length(owner) } != 0 {
            unsafe {
                super::descriptor_state::owner_key_target(owner)
                    .restrict(super::descriptor_state::Restrict::NoExtend)
            };
            throw_object_type_error(b"Cannot seal array buffer views with elements");
        }
        unsafe {
            super::descriptor_state::owner_key_target(owner)
                .restrict(super::descriptor_state::Restrict::Seal)
        };
        return obj_value;
    }
    unsafe {
        let obj = extract_obj_ptr(obj_value);
        if shapes::transition_object_integrity(
            obj,
            crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND,
        ) {
            return obj_value;
        }
        if integrity_flags_are_writable(obj) {
            set_integrity_flags(
                obj,
                crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND,
            );
            // TypedArray receivers: GC flags only — see `js_object_freeze`.
            if crate::typedarray_hook_slots::lookup_typed_array_kind(obj as usize).is_some()
                || crate::typedarray_props::typed_array_addr_from_value(obj_value).is_some()
            {
                return obj_value;
            }
            // Map / Set: GC integrity flags only — the `keys_array` walk would
            // corrupt their backing. See the matching arm in `js_object_freeze`.
            if crate::map::is_registered_map(obj as usize)
                || crate::set::is_registered_set(obj as usize)
            {
                return obj_value;
            }
            // Closures: seal via the side tables (drop configurable only) —
            // see the matching arm in `js_object_freeze`.
            if let Some(class_id) = crate::object::class_value::class_closure_id(obj as usize) {
                crate::object::class_value::class_static_restrict_all(class_id, false);
                mark_all_symbol_keys(
                    obj, /*drop_writable=*/ false, /*drop_configurable=*/ true,
                );
                return obj_value;
            }
            if crate::closure::is_closure_ptr(obj as usize) {
                restrict_function_keys(obj as usize, false);
                mark_all_symbol_keys(
                    obj, /*drop_writable=*/ false, /*drop_configurable=*/ true,
                );
                return obj_value;
            }
            // Date / RegExp / Error exotic instances: seal via the side
            // tables (drop configurable only) — see `js_object_freeze`.
            if let Some(kind) = super::exotic_expando::exotic_expando_kind(obj as usize) {
                for key in super::exotic_expando::exotic_own_keys(kind, obj as usize, false) {
                    let cur = super::get_property_attrs(obj as usize, &key)
                        .unwrap_or(PropertyAttrs::new(true, true, true));
                    super::set_property_attrs(
                        obj as usize,
                        key,
                        PropertyAttrs::new(cur.writable(), cur.enumerable(), false),
                    );
                }
                return obj_value;
            }
            // Arrays: indices + named props live outside `keys_array`.
            if super::mark_all_array_props(
                obj, /*drop_writable=*/ false, /*drop_configurable=*/ true,
            ) {
                mark_all_symbol_keys(
                    obj, /*drop_writable=*/ false, /*drop_configurable=*/ true,
                );
                return obj_value;
            }
            // Drop configurable for every existing key (but leave writable intact).
            mark_all_keys(
                obj, /*drop_writable=*/ false, false, /*drop_configurable=*/ true,
            );
            mark_all_symbol_keys(
                obj, /*drop_writable=*/ false, /*drop_configurable=*/ true,
            );
        }
    }
    obj_value
}

/// Object.preventExtensions(obj) — sets the no-extend flag. Returns the object.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_prevent_extensions(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::prevent_object(obj_value) {
        return value;
    }

    #[cfg(perry_contract_checks)]
    crate::contracts::hard_value(obj_value, "Object.preventExtensions");
    if is_symbol_primitive(obj_value) {
        return obj_value;
    }
    crate::array::subclass_elements::deopt_value(obj_value);
    // A Proxy is a small registered id, not a heap object — `extract_obj_ptr`
    // yields the fake pointer and `gc_header_for` would deref unmapped memory.
    // Route through the `[[PreventExtensions]]` trap; per spec throw a TypeError
    // if it reports failure, then return the proxy. (Proxy crash cluster.)
    if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
        let ok = crate::proxy::js_reflect_prevent_extensions(obj_value);
        if crate::value::js_is_truthy(ok) == 0 {
            throw_object_type_error(b"'preventExtensions' on proxy: trap returned falsish");
        }
        return obj_value;
    }
    if let Some(owner) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
        crate::typedarray_props::typed_array_mark_no_extend(owner);
        unsafe {
            super::descriptor_state::owner_key_target(owner)
                .restrict(super::descriptor_state::Restrict::NoExtend)
        };
        return obj_value;
    }
    unsafe {
        let obj = extract_obj_ptr(obj_value);
        if shapes::transition_object_integrity(obj, crate::gc::OBJ_FLAG_NO_EXTEND) {
            return obj_value;
        }
        if integrity_flags_are_writable(obj) {
            set_integrity_flags(obj, crate::gc::OBJ_FLAG_NO_EXTEND);
            if super::mark_all_array_props(obj, false, false) {
                return obj_value;
            }
            if crate::closure::is_closure_ptr(obj as usize)
                && crate::object::class_value::class_closure_id(obj as usize).is_none()
            {
                if let Some(_edit) = super::descriptor_state::HolderEdit::new(obj as usize) {
                    super::descriptor_state::owner_key_target(obj as usize)
                        .restrict(super::descriptor_state::Restrict::NoExtend);
                }
            }
        }
    }
    obj_value
}

/// `TestIntegrityLevel(O, level)` (ECMA-262 7.3.16) for an ordinary heap
/// object: the object must be non-extensible, and every own property must be
/// non-configurable — plus, for the `frozen` level, every own *data* property
/// must be non-writable. Returns `true` if the object satisfies the level.
///
/// A key with no side-table descriptor entry uses the default
/// `{writable: true, enumerable: true, configurable: true}`, which is
/// configurable (and writable), so any such key fails both levels — matching
/// the behaviour of `Object.freeze`/`Object.seal`, which populate the table.
impl super::descriptor_state::KeyTarget {
    /// [`KeyTarget::restrict`] on an ordinary holder.
    #[inline]
    pub(crate) unsafe fn restrict_object(
        o: *mut ObjectHeader,
        level: super::descriptor_state::Restrict,
    ) {
        if o.is_null() {
            return;
        }
        let value = crate::value::js_nanbox_pointer(o as i64);
        match level {
            super::descriptor_state::Restrict::NoExtend => js_object_prevent_extensions(value),
            super::descriptor_state::Restrict::Seal => js_object_seal(value),
            super::descriptor_state::Restrict::Freeze => js_object_freeze(value),
        };
    }
    /// [`KeyTarget::satisfies`] on an ordinary holder.
    #[inline]
    pub(crate) unsafe fn object_satisfies(o: *mut ObjectHeader, frozen: bool) -> bool {
        o.is_null() || object_integrity_level(o, frozen)
    }
}

unsafe fn object_integrity_level(obj: *mut ObjectHeader, frozen: bool) -> bool {
    if shapes::shape_word_is_writable(obj) {
        if let Some(shape) = shapes::object_shape_descriptor(obj) {
            let proven = if frozen {
                crate::gc::OBJ_FLAG_FROZEN
            } else {
                crate::gc::OBJ_FLAG_SEALED
            };
            if shape.integrity_flags & proven != 0 {
                return true;
            }
            if shape.integrity_flags & crate::gc::OBJ_FLAG_NO_EXTEND == 0 {
                return false;
            }
        }
    }
    // Growth aliases share the live array's integrity.
    let obj = if crate::gc_type_is_array!((*gc_header_for(obj)).obj_type) {
        super::array_object_ops::array_header(obj) as *mut ObjectHeader
    } else {
        obj
    };
    // Must be non-extensible first.
    let gc = gc_header_for(obj);
    let proven = if frozen {
        crate::gc::OBJ_FLAG_FROZEN
    } else {
        crate::gc::OBJ_FLAG_SEALED
    };
    if (*gc)._reserved & proven != 0 {
        return true;
    }
    if (*gc)._reserved & crate::gc::OBJ_FLAG_NO_EXTEND == 0 {
        return false;
    }
    // Closures: own props are `name`/`length` + dynamic props (side-table
    // attrs), NOT a `keys_array` — the walk below would read garbage off the
    // ClosureHeader. `name`/`length` are non-writable but configurable by
    // default, so an un-frozen function fails both levels; `js_object_freeze`
    // / `seal` record explicit attrs that satisfy them.
    if let Some(class_id) = crate::object::class_value::class_closure_id(obj as usize) {
        return crate::object::class_value::class_static_integrity(class_id, frozen);
    }
    if (*gc).obj_type == crate::gc::GC_TYPE_CLOSURE || crate::closure::is_closure_ptr(obj as usize)
    {
        let owner = obj as usize;
        for builtin in ["name", "length"] {
            if crate::closure::closure_is_key_deleted(owner, builtin) {
                continue;
            }
            let attrs = get_property_attrs(owner, builtin)
                .unwrap_or(PropertyAttrs::new(false, false, true));
            if attrs.configurable() {
                return false;
            }
        }
        for (name, _) in crate::closure::closure_dynamic_props_snapshot(owner) {
            if crate::closure::closure_is_key_deleted(owner, &name) {
                continue;
            }
            let Some(attrs) = get_property_attrs(owner, &name) else {
                return false;
            };
            if attrs.configurable() {
                return false;
            }
            if frozen
                && get_accessor_descriptor(owner, &name).is_none()
                && attrs.writable()
                && name != "prototype"
            {
                return false;
            }
        }
        return true;
    }
    // Date / RegExp / Error exotic instances: own props live in the side
    // tables; the keys_array walk below would bit-cast the cell.
    if let Some(kind) = super::exotic_expando::exotic_expando_kind(obj as usize) {
        let owner = obj as usize;
        for name in super::exotic_expando::exotic_own_keys(kind, owner, false) {
            let Some(attrs) = get_property_attrs(owner, &name) else {
                return false;
            };
            if attrs.configurable() {
                return false;
            }
            if frozen && get_accessor_descriptor(owner, &name).is_none() && attrs.writable() {
                return false;
            }
        }
        return true;
    }
    // Dense indices and length use the array's integrity facts; customized
    // indices, named properties and symbols share its ordinary holder.
    if crate::gc_type_is_array!((*gc).obj_type) {
        let arr = super::array_object_ops::array_header(obj);
        if frozen
            && crate::array::js_array_length(arr) != 0
            && get_property_attrs(arr as usize, "length").map_or(true, |a| a.writable())
        {
            return false;
        }
        for i in 0..crate::array::js_array_length(arr) {
            if !crate::array::array_has_own_index(arr, i) {
                continue;
            }
            let name = i.to_string();
            let attrs = get_property_attrs(arr as usize, &name)
                .unwrap_or(PropertyAttrs::new(true, true, true));
            if attrs.configurable()
                || (frozen
                    && attrs.writable()
                    && get_accessor_descriptor(arr as usize, &name).is_none())
            {
                return false;
            }
        }
        // The named own keys are the ones [[OwnPropertyKeys]] lists after the
        // indices and `length` (both settled above), and each one's attributes
        // are read BY KEY through the reader [[GetOwnProperty]] answers from,
        // never by a bit at the key's position in the holder's key list.
        for name in crate::array::array_named_property_names(arr, false) {
            if name == "length" || super::canonical_array_index(&name).is_some() {
                continue;
            }
            let attrs = get_property_attrs(arr as usize, &name)
                .unwrap_or(PropertyAttrs::new(true, true, true));
            if attrs.configurable()
                || (frozen
                    && attrs.writable()
                    && get_accessor_descriptor(arr as usize, &name).is_none())
            {
                return false;
            }
        }
        return true;
    }
    let keys_view = crate::object::object_keys(obj);
    let keys = keys_view.arr();
    if keys.is_null() {
        return true; // no own keys + non-extensible ⇒ frozen/sealed
    }
    let keys_ptr = keys as usize;
    if (keys_ptr as u64) >> 48 != 0 || keys_ptr < 0x10000 {
        return true;
    }
    let key_count = keys_view.count() as usize;
    if key_count > 65536 {
        return false;
    }
    for i in 0..key_count {
        let key_val = crate::array::js_array_get(keys, i as u32);
        if !key_val.is_string() {
            continue;
        }
        let stored_key = key_val.as_string_ptr();
        if stored_key.is_null() {
            continue;
        }
        let name_ptr = (stored_key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let name_len = (*stored_key).byte_len as usize;
        let name = std::slice::from_raw_parts(name_ptr, name_len);
        // No side-table entry ⇒ default {w,e,c}=true ⇒ configurable ⇒ fails.
        let Some(attrs) = super::get_property_attrs_bytes(obj as usize, name) else {
            return false;
        };
        if attrs.configurable() {
            return false;
        }
        if frozen {
            // Data properties must be non-writable; accessor properties have no
            // writability constraint.
            let is_accessor = super::get_accessor_descriptor_bytes(obj as usize, name).is_some();
            if !is_accessor && attrs.writable() {
                return false;
            }
        }
    }
    // Symbol-keyed own properties must satisfy the same constraints.
    let owner = obj as usize;
    for (sym_ptr, _) in crate::symbol::clone_symbol_entries_for_obj_ptr(owner) {
        let Some(attrs) = crate::symbol::get_symbol_property_attrs(owner, sym_ptr) else {
            return false; // default {w,e,c}=true ⇒ configurable ⇒ fails
        };
        if attrs.configurable() {
            return false;
        }
        if frozen {
            let is_accessor =
                crate::symbol::symbol_accessor_descriptor_bits(owner, sym_ptr).is_some();
            if !is_accessor && attrs.writable() {
                return false;
            }
        }
    }
    true
}

/// A native handle receiver (fetch `Headers`/`Request`/`Response`/`Blob`, zlib
/// stream, crypto hash, …): a pointer-tagged registry id that is not a Proxy.
/// It is an ordinary object in Node. Its own properties live in the
/// `handle_expando` table, which has no extensibility bit: every
/// `[[DefineOwnProperty]]` on it admits a new key, and
/// `Object.preventExtensions` cannot record anything for it. So it is always
/// extensible, and therefore neither sealed nor frozen. Callers test for a
/// Proxy first (proxies share the band).
fn is_native_handle_object(obj_value: f64) -> bool {
    crate::JSValue::from_bits(obj_value.to_bits()).is_handle()
}

/// Object.isFrozen(obj) — returns NaN-boxed boolean.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_is_frozen(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::integrity(obj_value, false, true) {
        return value;
    }

    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    if is_symbol_primitive(obj_value) {
        return f64::from_bits(TAG_TRUE);
    }
    if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
        return if unsafe {
            test_integrity_level_proxy(obj_value, /*frozen=*/ true)
        } {
            f64::from_bits(TAG_TRUE)
        } else {
            f64::from_bits(TAG_FALSE)
        };
    }
    if is_native_handle_object(obj_value) {
        return f64::from_bits(TAG_FALSE);
    }
    if let Some(owner) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
        let satisfies = crate::typedarray_props::typed_array_owner_no_extend(owner)
            && unsafe { crate::typedarray_props::owner_length(owner) == 0 };
        if !satisfies {
            return f64::from_bits(TAG_FALSE);
        }
        return if unsafe { super::descriptor_state::owner_key_target(owner).satisfies(true) } {
            f64::from_bits(TAG_TRUE)
        } else {
            f64::from_bits(TAG_FALSE)
        };
    }
    unsafe {
        let obj = extract_obj_ptr(obj_value);
        if obj.is_null() || (obj as usize) <= 0x10000 {
            return f64::from_bits(TAG_TRUE); // non-objects are vacuously frozen
        }
        if (*obj).class_id == super::namespace_create::MODULE_NAMESPACE_CLASS_ID
            || (*obj).class_id == super::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID
        {
            // 10.4.6.5: every export is a writable data property (its live
            // binding's accessor is internal), so a namespace is frozen only
            // when it exports nothing.
            let names = super::js_object_keys(obj);
            return f64::from_bits(if crate::array::js_array_length(names) == 0 {
                TAG_TRUE
            } else {
                TAG_FALSE
            });
        }
        let gc = gc_header_for(obj);
        // Fast path: the FROZEN flag is authoritative when set.
        if (*gc)._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return f64::from_bits(TAG_TRUE);
        }
        if object_integrity_level(obj, /*frozen=*/ true) {
            f64::from_bits(TAG_TRUE)
        } else {
            f64::from_bits(TAG_FALSE)
        }
    }
}

/// Object.isSealed(obj) — returns NaN-boxed boolean.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_is_sealed(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::integrity(obj_value, false, false) {
        return value;
    }

    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    if is_symbol_primitive(obj_value) {
        return f64::from_bits(TAG_TRUE);
    }
    if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
        return if unsafe {
            test_integrity_level_proxy(obj_value, /*frozen=*/ false)
        } {
            f64::from_bits(TAG_TRUE)
        } else {
            f64::from_bits(TAG_FALSE)
        };
    }
    if is_native_handle_object(obj_value) {
        return f64::from_bits(TAG_FALSE);
    }
    if let Some(owner) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
        let satisfies = crate::typedarray_props::typed_array_owner_no_extend(owner);
        if !satisfies {
            return f64::from_bits(TAG_FALSE);
        }
        return if unsafe { super::descriptor_state::owner_key_target(owner).satisfies(false) } {
            f64::from_bits(TAG_TRUE)
        } else {
            f64::from_bits(TAG_FALSE)
        };
    }
    unsafe {
        let obj = extract_obj_ptr(obj_value);
        if obj.is_null() || (obj as usize) <= 0x10000 {
            return f64::from_bits(TAG_TRUE); // non-objects are vacuously sealed
        }
        let gc = gc_header_for(obj);
        if (*gc)._reserved & crate::gc::OBJ_FLAG_SEALED != 0 {
            return f64::from_bits(TAG_TRUE);
        }
        if object_integrity_level(obj, /*frozen=*/ false) {
            f64::from_bits(TAG_TRUE)
        } else {
            f64::from_bits(TAG_FALSE)
        }
    }
}

/// Object.isExtensible(obj) — returns NaN-boxed boolean.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_is_extensible(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::operation(
        obj_value,
        2,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    ) {
        return value;
    }

    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    if is_symbol_primitive(obj_value) {
        return f64::from_bits(TAG_FALSE);
    }
    // Proxy receiver: route through the `[[IsExtensible]]` trap rather than
    // dereferencing the fake pointer. (Proxy crash cluster.)
    if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
        let r = crate::proxy::js_reflect_is_extensible(obj_value);
        return if crate::value::js_is_truthy(r) != 0 {
            f64::from_bits(TAG_TRUE)
        } else {
            f64::from_bits(TAG_FALSE)
        };
    }
    if is_native_handle_object(obj_value) {
        return f64::from_bits(TAG_TRUE);
    }
    unsafe {
        let obj = extract_obj_ptr(obj_value);
        if obj.is_null() || (obj as usize) <= 0x10000 {
            return f64::from_bits(TAG_FALSE); // non-objects are not extensible
        }
        // Typed arrays and ArrayBuffers use a non-standard allocation that does
        // not carry the 8-byte object `GcHeader` the freeze/seal/extend flags
        // live in (small typed arrays are raw-`alloc`'d with the
        // `TypedArrayHeader` at offset 0 — only the large-object path interposes
        // a `GcHeader`). Reading `_reserved` for them dereferences whatever
        // precedes the allocation, so `isExtensible` would non-deterministically
        // report `false` depending on heap layout. Integer-indexed exotic
        // objects are extensible by default; report that instead of reading a
        // header that may not exist.
        if let Some(owner) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
            return if crate::typedarray_props::typed_array_owner_no_extend(owner) {
                f64::from_bits(TAG_FALSE)
            } else {
                f64::from_bits(TAG_TRUE)
            };
        }
        let raw = crate::value::js_nanbox_get_pointer(obj_value) as usize;
        if raw > 0x10000 && crate::buffer::is_registered_buffer(raw) {
            return if crate::typedarray_props::typed_array_owner_no_extend(raw) {
                f64::from_bits(TAG_FALSE)
            } else {
                f64::from_bits(TAG_TRUE)
            };
        }
        if shapes::shape_word_is_writable(obj) {
            if let Some(shape) = shapes::object_shape_descriptor(obj) {
                return f64::from_bits(
                    if shape.integrity_flags & crate::gc::OBJ_FLAG_NO_EXTEND == 0 {
                        TAG_TRUE
                    } else {
                        TAG_FALSE
                    },
                );
            }
        }
        let obj = if crate::gc_type_is_array!((*gc_header_for(obj)).obj_type) {
            super::array_object_ops::array_header(obj) as *mut ObjectHeader
        } else {
            obj
        };
        let gc = gc_header_for(obj);
        if (*gc)._reserved & crate::gc::OBJ_FLAG_NO_EXTEND != 0 {
            f64::from_bits(TAG_FALSE)
        } else {
            f64::from_bits(TAG_TRUE)
        }
    }
}

#[cfg(test)]
mod header_gate_tests {
    //! #10933: `Object.freeze` / `seal` / `preventExtensions` used to write
    //! `OBJ_FLAG_*` into `(value - 8) + 2` for ANY pointer-tagged value above
    //! the handle band, with nothing establishing that the value HAS a header.
    //! Several values perry hands to JS do not: a registered symbol is a
    //! `Box::into_raw`'d `SymbolHeader`, the unresolved-namespace stub is a
    //! `.rodata` static (where the write faults), and the async handles are
    //! bare `Box`es. The write then lands in memory that belongs to something
    //! else.
    //!
    //! MUST-FAIL before the gate: measured on v0.5.1633, 30 of 32 registered
    //! symbols had the word at `sym - 8` change, `0x...0000 -> 0x...00070000`,
    //! which is `FROZEN|SEALED|NO_EXTEND` landing in `_reserved`.

    /// The bytes in front of a header-less value must be untouched by all
    /// three integrity operations.
    #[test]
    fn integrity_ops_do_not_write_in_front_of_a_header_less_value() {
        // Registered / well-known symbols are the header-less population:
        // a fresh `Symbol()` goes through `gc_malloc` and DOES carry a header.
        let mut syms: Vec<usize> = Vec::new();
        for i in 0..32 {
            let name = format!("freezeGate{i}");
            let ptr = crate::symbol::well_known_symbol(&name);
            assert!(
                !ptr.is_null(),
                "the probe needs real symbols to be meaningful"
            );
            syms.push(ptr as usize);
        }
        let before: Vec<u64> = syms
            .iter()
            .map(|a| unsafe { std::ptr::read_volatile((*a - 8) as *const u64) })
            .collect();

        for a in &syms {
            let boxed = f64::from_bits(crate::value::JSValue::pointer(*a as *const u8).bits());
            super::js_object_freeze(boxed);
            super::js_object_seal(boxed);
            super::js_object_prevent_extensions(boxed);
        }

        let mut changed = Vec::new();
        for (i, a) in syms.iter().enumerate() {
            let now = unsafe { std::ptr::read_volatile((*a - 8) as *const u64) };
            if now != before[i] {
                changed.push(format!("sym[{i}] {:#018x} -> {:#018x}", before[i], now));
            }
        }
        assert!(
            changed.is_empty(),
            "an integrity op wrote in front of a header-less value ({} of {}):\n  {}",
            changed.len(),
            syms.len(),
            changed.join("\n  ")
        );
    }

    /// And the ops still WORK on a real object, so the gate is not a blanket
    /// no-op: a test that passed by disabling the feature would be worthless.
    #[test]
    fn integrity_ops_still_apply_to_a_real_object() {
        let obj = crate::object::js_object_alloc(0, 0);
        assert!(!obj.is_null());
        let boxed = f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits());
        super::js_object_freeze(boxed);
        let gc = unsafe { crate::object::object_ops::gc_header_for(obj) };
        assert_ne!(
            unsafe { (*gc)._reserved } & crate::gc::OBJ_FLAG_FROZEN,
            0,
            "freeze must still mark a real object"
        );
    }
}
