//! `Object.getOwnPropertyDescriptor(s)`, `Object.getOwnPropertyNames`, and
//! `Object.create` (with descriptor bag) — descriptor introspection and
//! creation, split out of `object_ops.rs` to keep that file under the
//! 2000-line cap (#2816/#2817/#2843). Pure relocation; `use super::*` gives
//! the same visibility the parent module has.

use super::*;
#[path = "descriptor_keys.rs"]
pub(crate) mod own_keys;
pub(crate) use own_keys::{OwnNamesSnapshot, OwnProperty};

unsafe fn class_ref_wtf8_own_property(
    obj_value: f64,
    class_id: u32,
    name: &[u8],
) -> Option<OwnProperty> {
    if super::class_registry::class_static_key_deleted_bytes(class_id, name) {
        return None;
    }
    if let Some((accessor, attrs)) =
        super::class_registry::class_dynamic_static_accessor_descriptor_bytes(
            class_id, name, obj_value,
        )
    {
        let undefined = crate::value::TAG_UNDEFINED;
        return OwnProperty::accessor(
            f64::from_bits(if accessor.get == 0 {
                undefined
            } else {
                accessor.get
            }),
            f64::from_bits(if accessor.set == 0 {
                undefined
            } else {
                accessor.set
            }),
            attrs.enumerable(),
            attrs.configurable(),
        );
    }
    if let Some(descriptor) =
        crate::object::class_value::class_static_accessor_descriptor_bytes(class_id, name)
    {
        return OwnProperty::public(descriptor);
    }
    if let Some(value) = super::class_registry::class_own_static_field_value_bytes(class_id, name) {
        let (writable, enumerable, configurable) =
            super::class_registry::class_static_defined_attrs_bytes(class_id, name)
                .unwrap_or((true, true, true));
        return OwnProperty::data(value, writable, enumerable, configurable);
    }
    if super::class_registry::lookup_static_method_owner_bytes(class_id, name)
        .is_some_and(|(owner, _)| owner == class_id)
    {
        if let Some(value) =
            crate::object::class_value::inherited_static_method_value_bytes(class_id, name)
        {
            return OwnProperty::data(value, true, false, true);
        }
    }
    None
}

fn property_name_array_index(name: &str) -> Option<u32> {
    if name.is_empty() || (name.len() > 1 && name.as_bytes()[0] == b'0') {
        return None;
    }
    let value = name.parse::<u32>().ok()?;
    if value == u32::MAX || value.to_string() != name {
        return None;
    }
    Some(value)
}

pub(crate) fn sort_property_names_ecma(names: &mut Vec<String>) {
    let mut indexed = Vec::new();
    let mut rest = Vec::new();
    for name in names.drain(..) {
        if let Some(index) = property_name_array_index(&name) {
            indexed.push((index, name));
        } else {
            rest.push(name);
        }
    }
    crate::cold_sort::sort_by_u64_key(&mut indexed, |(index, _)| u64::from(*index));
    names.extend(indexed.into_iter().map(|(_, name)| name));
    names.extend(rest);
}

fn sort_property_name_bytes_ecma(names: &mut Vec<Vec<u8>>) {
    let mut indexed = Vec::new();
    let mut rest = Vec::new();
    for name in names.drain(..) {
        let index = std::str::from_utf8(&name)
            .ok()
            .and_then(property_name_array_index);
        if let Some(index) = index {
            indexed.push((index, name));
        } else {
            rest.push(name);
        }
    }
    crate::cold_sort::sort_by_u64_key(&mut indexed, |(index, _)| u64::from(*index));
    names.extend(indexed.into_iter().map(|(_, name)| name));
    names.extend(rest);
}

fn push_unique_name_bytes(names: &mut Vec<Vec<u8>>, name: Vec<u8>) {
    if !names.iter().any(|existing| existing == &name) {
        names.push(name);
    }
}

fn push_unique_name(names: &mut Vec<String>, name: String) {
    if !names.iter().any(|existing| existing == &name) {
        names.push(name);
    }
}

fn boxed_string_payload(value: f64) -> Option<f64> {
    if crate::builtins::boxed_primitive_to_string_tag(value) != Some("String") {
        return None;
    }
    crate::builtins::boxed_primitive_payload(value).map(|(_, payload)| payload)
}

unsafe fn string_value_utf16_len(str_value: f64) -> Option<u32> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (ptr, blen) = crate::string::str_bytes_from_jsvalue(str_value, &mut scratch)?;
    if ptr.is_null() {
        return Some(0);
    }
    Some(crate::string::compute_utf16_len(ptr, blen))
}

unsafe fn boxed_string_own_property_names(obj_value: f64, str_value: f64) -> f64 {
    let mut names: Vec<String> = Vec::new();
    let utf16_len = string_value_utf16_len(str_value).unwrap_or(0);
    for i in 0..utf16_len {
        names.push(i.to_string());
    }
    names.push("length".to_string());

    let obj = extract_obj_ptr(obj_value);
    if !obj.is_null() {
        let keys_view = crate::object::object_keys(obj);
        let keys = keys_view.arr();
        if !keys.is_null() {
            let len = keys_view.count() as usize;
            let order = ecma_own_key_order(keys_view);
            let pos = |j: usize| -> u32 {
                match &order {
                    Some(ord) => ord[j],
                    None => j as u32,
                }
            };
            let mut sso_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            for j in 0..len {
                let key_val = crate::array::js_array_get(keys, pos(j));
                let Some(name_bytes) = crate::string::js_string_key_bytes(key_val, &mut sso_buf)
                else {
                    continue;
                };
                if let Ok(name) = std::str::from_utf8(name_bytes) {
                    push_unique_name(&mut names, name.to_string());
                }
            }
        }
    }

    sort_property_names_ecma(&mut names);
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = crate::array::js_array_alloc(names.len() as u32);
    let result_h = scope.root_raw_mut_ptr(result);
    for name in names {
        let str_ptr = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        result_h.with_mut_ptr(|result| {
            crate::array::js_array_push(result, JSValue::string_ptr(str_ptr))
        });
    }
    result_h.with_mut_ptr(|result: *mut crate::ArrayHeader| {
        f64::from_bits(JSValue::array_ptr(result).bits())
    })
}

/// Object.getOwnPropertyDescriptor(obj, key) — returns a data descriptor
/// `{ value, writable, enumerable, configurable }` for data properties, or an
/// accessor descriptor `{ get, set, enumerable, configurable }` for properties
/// installed via `Object.defineProperty(obj, key, { get, set })`. Returns
/// TAG_UNDEFINED if the property doesn't exist.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_own_property_descriptor(obj_value: f64, key_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_objects::get_own_descriptor(obj_value, key_value) {
        return value;
    }

    // A Number has no own property, whichever Number it is. The decodes
    // below read the low 48 bits of some Numbers as an address (clear top 16
    // bits; a negative denormal), so every Number takes one placeholder.
    let obj_value = if crate::JSValue::from_bits(obj_value.to_bits()).is_number() {
        1.0
    } else {
        obj_value
    };
    unsafe {
        own_property(obj_value, key_value)
            .map_or(f64::from_bits(crate::value::TAG_UNDEFINED), |property| {
                property.materialize()
            })
    }
}

// A keyed descriptor reads only that native-backed property. Refreshing the
// entire mirror here would rebuild every environment string once per key when
// Object.assign inspects the source's descriptors.
#[optimize(size)]
unsafe fn process_env_own_property(key_value: f64) -> Option<OwnProperty> {
    let key = crate::builtins::js_string_coerce(key_value);
    let value = crate::process::js_getenv(key);
    if value.is_null() {
        None
    } else {
        OwnProperty::data(
            crate::value::js_nanbox_string(value as i64),
            true,
            true,
            true,
        )
    }
}

/// The descriptor authority returns property facts before reflection chooses
/// to materialize a JavaScript descriptor. Snapshot consumers read these same
/// facts directly; ordinary data/accessor resolution does not allocate.
#[optimize(size)]
pub(crate) unsafe fn own_property(obj_value: f64, key_value: f64) -> Option<OwnProperty> {
    if crate::process::is_process_env_object(obj_value)
        && crate::symbol::js_is_symbol(key_value) == 0
    {
        return process_env_own_property(key_value);
    }
    if let Some(result) =
        super::deferred_namespace::with_key_target(obj_value, key_value, |obj, key| {
            own_property_ordinary(obj, key)
        })
    {
        return result;
    }
    own_property_ordinary(obj_value, key_value)
}

unsafe fn own_property_ordinary(obj_value: f64, key_value: f64) -> Option<OwnProperty> {
    unsafe {
        // #2818: ToObject(null/undefined) throws TypeError, matching Node.
        let obj_jv = crate::JSValue::from_bits(obj_value.to_bits());
        if obj_jv.is_null() || obj_jv.is_undefined() {
            super::has_own_helpers::throw_to_object_nullish_type_error();
        }

        // A Proxy is a small registered id, not a heap object — the ordinary
        // resolution below would deref the fake pointer and segfault. The
        // Reflect entry point shares `[[GetOwnProperty]]` semantics (trap +
        // invariant checks + FromPropertyDescriptor) and forwards non-proxies
        // straight back here, so there's no recursion. (Proxy crash cluster.)
        if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
            return OwnProperty::public(crate::proxy::js_reflect_get_own_property_descriptor(
                obj_value, key_value,
            ));
        }
        if let Some(view) = crate::array::subclass_elements::own_elements_value(obj_value) {
            if let Some(elements_key) = crate::array::subclass_elements::key_of_value(key_value)
                .filter(|k| view.admits(*k) && !view.keyed(*k))
            {
                return crate::array::subclass_elements::own_property_descriptor(
                    view,
                    elements_key,
                )
                .and_then(OwnProperty::public);
            }
        }

        // #6363: a native HANDLE receiver (zlib stream, fetch Headers/Request/
        // Response/Blob, crypto hash, …) is a pointer-tagged registry id, not a
        // heap object. Its own properties are exactly the user-assigned expandos
        // — from a plain `handle.foo = v` write or an
        // `Object.defineProperty(handle, …)`; both land in the `handle_expando`
        // table. The handle's TYPED surface (`blob.size`, `response.status`) is
        // prototype accessors in Node, so it is deliberately NOT reported here:
        // `getOwnPropertyDescriptor(blob, "size")` is `undefined` in Node too.
        // Falling through to the ordinary path would deref the id as an
        // `ObjectHeader` and report `undefined` for a property that IS defined.
        if obj_jv.is_handle() {
            let raw = obj_jv.as_handle();
            {
                if crate::symbol::js_is_symbol(key_value) != 0 {
                    return OwnProperty::public(symbol_own_property_descriptor(
                        obj_value, key_value,
                    ));
                }
                let Some(name) = metadata_key_to_string(key_value) else {
                    return None;
                };
                let hid = raw as i64;
                if !crate::object::handle_expando::handle_expando_has(hid, &name) {
                    return None;
                }
                let attrs = crate::object::handle_expando::handle_expando_attrs(hid, &name);
                if let Some(acc) =
                    crate::object::handle_expando::handle_expando_accessor(hid, &name)
                {
                    // A `0` half means "absent" — reflect it as `undefined`, not 0.
                    let undef = crate::value::TAG_UNDEFINED;
                    return OwnProperty::accessor(
                        f64::from_bits(if acc.get == 0 { undef } else { acc.get }),
                        f64::from_bits(if acc.set == 0 { undef } else { acc.set }),
                        attrs.enumerable(),
                        attrs.configurable(),
                    );
                }
                let value = crate::object::handle_expando::handle_expando_data_get(hid, &name)
                    .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
                return OwnProperty::data(
                    value,
                    attrs.writable(),
                    attrs.enumerable(),
                    attrs.configurable(),
                );
            }
        }

        // A private field (#11791) or a runtime-internal key is not a property.
        if obj_jv.is_pointer() {
            let object = obj_jv.as_pointer::<super::ObjectHeader>();
            if super::object_is_shaped(object) && super::field_get_set::own_keys_may_hide(object) {
                let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                if crate::string::js_string_key_bytes(
                    crate::JSValue::from_bits(key_value.to_bits()),
                    &mut sso,
                )
                .is_some_and(|bytes| super::field_get_set::own_key_hidden_bytes(object, bytes))
                {
                    return None;
                }
            }
        }

        // A per-evaluation class object (`ClassExprFresh`, #1772/#1787) is a
        // POINTER-tagged heap object, not a `0x7FFE` class ref, so the
        // `class_ref_id` branch below never fires for it. Its static METHODS
        // live in the class registry keyed by the header class_id (not as own
        // properties), so `getOwnPropertyDescriptor(C, "staticMethod")` reported
        // `undefined` — which broke NestJS's tslib `__decorate` chain
        // (`descriptor.value` on undefined → "reading 'value'") when the Logger
        // class took the fresh path (its getter/methods capture module locals
        // like `DEFAULT_LOGGER`, forcing `ClassExprFresh`). Mirror the class-ref
        // branch's static-method descriptor: a `static m(){}` is a `{ writable,
        // enumerable: false, configurable }` own data property of the
        // constructor. `is_class_object_value` is pointer-safe (it checks the
        // NaN-box tag before any deref). Own per-evaluation static FIELDS fall
        // through to the ordinary own-property path (checked here via
        // `own_key_present` so a field shadows a same-named template method).
        // Skip Symbol keys here: `metadata_key_to_string` / `js_string_coerce`
        // would stringify a Symbol and wrongly return a string-named static
        // method descriptor instead of letting it reach the symbol descriptor
        // path below.
        if super::class_registry::is_class_object_value(obj_value)
            && crate::symbol::js_is_symbol(key_value) == 0
        {
            let metadata_scope = crate::gc::RuntimeHandleScope::new();
            let metadata_obj_value = metadata_scope.root_nanbox_u64(obj_value.to_bits());
            if let Some(method_name) = super::metadata_key_to_bytes(key_value) {
                let obj_value = f64::from_bits(metadata_obj_value.get_nanbox_u64());
                let class_obj = extract_obj_ptr(obj_value);
                if !class_obj.is_null() {
                    // `prototype`: `{ !w, !e, !c }`, owned for the object's
                    // whole life (`class_object_has_prototype_property`).
                    if super::field_get_set::class_object_has_prototype_property(&method_name) {
                        let proto = f64::from_bits(
                            super::field_get_set::class_object_prototype_value(class_obj).bits(),
                        );
                        return OwnProperty::data(proto, false, false, false);
                    }
                    let class_id = super::js_object_get_class_id(class_obj);
                    if let Some((acc, attrs)) =
                        super::class_registry::class_dynamic_static_accessor_descriptor_bytes(
                            class_id,
                            &method_name,
                            obj_value,
                        )
                    {
                        let undef = crate::value::TAG_UNDEFINED;
                        return OwnProperty::accessor(
                            f64::from_bits(if acc.get == 0 { undef } else { acc.get }),
                            f64::from_bits(if acc.set == 0 { undef } else { acc.set }),
                            attrs.enumerable(),
                            attrs.configurable(),
                        );
                    }
                    if let Some(descriptor) =
                        crate::object::class_value::class_static_accessor_descriptor_bytes(
                            class_id,
                            &method_name,
                        )
                    {
                        return OwnProperty::public(descriptor);
                    }
                }
            }
        }

        // #2818: string primitives box to String objects whose own
        // properties are the index keys "0".."len-1" (writable:false,
        // enumerable:true, configurable:false) plus "length"
        // (writable:false, enumerable:false, configurable:false).
        if obj_jv.is_any_string() {
            return OwnProperty::public(string_primitive_descriptor(obj_value, key_value));
        }
        if let Some(str_value) = boxed_string_payload(obj_value) {
            let desc = string_primitive_descriptor(str_value, key_value);
            if desc.to_bits() != crate::value::TAG_UNDEFINED {
                return OwnProperty::public(desc);
            }
        }

        if crate::symbol::js_is_symbol(key_value) != 0 {
            return OwnProperty::public(symbol_own_property_descriptor(obj_value, key_value));
        }

        // TypedArrays are Integer-Indexed exotic objects: a canonical numeric
        // index key resolves to the element as a writable/enumerable/
        // configurable data property (valid index) or to no own property
        // (out-of-bounds / invalid index), never the ordinary keys table.
        match super::typed_array_own_index(obj_value, key_value) {
            super::TypedArrayOwnIndex::Element(value) => {
                return OwnProperty::data(value, true, true, true);
            }
            super::TypedArrayOwnIndex::OutOfBounds => {
                return None;
            }
            super::TypedArrayOwnIndex::NotTypedArray => {}
        }

        if let Some(addr) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
            // #6943: `addr` is the TypedArray's heap address, resolved before
            // the GC-capable key coercion and dereferenced as a
            // `TypedArrayHeader` after it.
            let scope = crate::gc::RuntimeHandleScope::new();
            let addr_handle = scope.root_raw_mut_ptr(addr as *mut u8);
            // Allocating coercion + re-read as one combinator (#7341).
            let (key_str, addr_ptr) =
                addr_handle.across_mut::<u8, _>(|| crate::builtins::js_string_coerce(key_value));
            let addr = addr_ptr as usize;
            if key_str.is_null() {
                return None;
            }
            return OwnProperty::public(
                crate::typedarray_props::typed_array_get_own_property_descriptor(
                    addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
                    key_str,
                ),
            );
        }

        if obj_jv.is_pointer() {
            let addr = crate::value::js_nanbox_get_pointer(obj_value) as usize;
            if crate::buffer::is_registered_buffer(addr) {
                let scope = crate::gc::RuntimeHandleScope::new();
                let receiver = scope.root_nanbox_f64(obj_value);
                let Some(name) = metadata_key_to_string(key_value) else {
                    return None;
                };
                let addr = crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()) as usize;
                // Plain node Buffers are byte-indexed exotic objects but are
                // not always marked as Uint8Array owners, so the typed-array
                // arm above can legitimately decline them. Their canonical
                // in-bounds byte keys still have ordinary element descriptors;
                // an out-of-bounds canonical index cannot fall through to an
                // expando/accessor of the same spelling.
                if crate::buffer::is_byte_indexed_buffer(addr) {
                    if let Some(index) = property_name_array_index(&name) {
                        let buf = addr as *const crate::buffer::BufferHeader;
                        let len = crate::buffer::js_buffer_length(buf).max(0) as u32;
                        if index < len && index <= i32::MAX as u32 {
                            return OwnProperty::data(
                                f64::from(crate::buffer::js_buffer_get(buf, index as i32)),
                                true,
                                true,
                                true,
                            );
                        }
                        return None;
                    }
                }
                if let Some(accessor) = get_accessor_descriptor(addr, &name) {
                    let attrs = get_property_attrs(addr, &name)
                        .unwrap_or_else(|| PropertyAttrs::new(false, false, false));
                    return OwnProperty::accessor(
                        f64::from_bits(if accessor.get == 0 {
                            crate::value::TAG_UNDEFINED
                        } else {
                            accessor.get
                        }),
                        f64::from_bits(if accessor.set == 0 {
                            crate::value::TAG_UNDEFINED
                        } else {
                            accessor.set
                        }),
                        attrs.enumerable(),
                        attrs.configurable(),
                    );
                }
                let Some(value) = crate::buffer::buffer_get_own_prop(addr, &name) else {
                    return None;
                };
                let attrs = get_property_attrs(addr, &name)
                    .unwrap_or_else(|| PropertyAttrs::new(true, true, true));
                return OwnProperty::data(
                    value,
                    attrs.writable(),
                    attrs.enumerable(),
                    attrs.configurable(),
                );
            }
        }

        // Date / RegExp / Error exotic instances: own properties live in the
        // expando side tables (plus a few builtin own slots), never in an
        // `ObjectHeader` — the ordinary path below would bit-cast the cell.
        if let Some((addr, kind)) = super::exotic_expando::exotic_expando_kind_of_value(obj_value) {
            use super::exotic_expando::ExoticKind;
            let Some(name) = super::metadata_key_to_string(key_value) else {
                return None;
            };
            if let Some(acc) = super::get_accessor_descriptor(addr, &name) {
                let attrs = super::get_property_attrs(addr, &name)
                    .unwrap_or(PropertyAttrs::new(false, false, false));
                let undef = crate::value::TAG_UNDEFINED;
                return OwnProperty::accessor(
                    f64::from_bits(if acc.get == 0 { undef } else { acc.get }),
                    f64::from_bits(if acc.set == 0 { undef } else { acc.set }),
                    attrs.enumerable(),
                    attrs.configurable(),
                );
            }
            if let Some(bits) = super::exotic_expando::value_lookup(kind, addr, &name) {
                let attrs = super::get_property_attrs(addr, &name)
                    .unwrap_or(PropertyAttrs::new(true, true, true));
                return OwnProperty::data(
                    f64::from_bits(bits),
                    attrs.writable(),
                    attrs.enumerable(),
                    attrs.configurable(),
                );
            }
            if kind == ExoticKind::Error && name == "cause" {
                let err = addr as *const crate::error::ErrorHeader;
                if (*err).flags & crate::error::ERROR_FLAG_HAS_CAUSE != 0 {
                    let attrs = super::get_property_attrs(addr, &name)
                        .unwrap_or(PropertyAttrs::new(true, false, true));
                    return OwnProperty::data(
                        (*err).cause,
                        attrs.writable(),
                        attrs.enumerable(),
                        attrs.configurable(),
                    );
                }
            }
            // Builtin own slots: RegExp `lastIndex` (writable, non-enum,
            // non-config) and Error `message`/`stack` (writable, non-enum,
            // configurable).

            #[cfg(feature = "native-host-objects")]
            if kind == ExoticKind::Error && crate::gc::host_active() {
                let value = super::global_this::host_error_intrinsics::builtin_own(
                    addr as *mut crate::error::ErrorHeader,
                    &name,
                )?;
                let attrs = super::get_property_attrs(addr, &name)
                    .unwrap_or(PropertyAttrs::new(true, false, true));
                return OwnProperty::data(
                    value,
                    attrs.writable(),
                    attrs.enumerable(),
                    attrs.configurable(),
                );
            }
            if kind == ExoticKind::Error && matches!(name.as_str(), "message" | "stack") {
                let attrs = super::get_property_attrs(addr, &name)
                    .unwrap_or(PropertyAttrs::new(true, false, true));
                let err = addr as *mut crate::error::ErrorHeader;
                let s = if name == "message" {
                    crate::error::js_error_get_message(err)
                } else {
                    crate::error::js_error_get_stack(err)
                };
                return OwnProperty::data(
                    f64::from_bits(crate::js_nanbox_string(s as i64).to_bits()),
                    attrs.writable(),
                    attrs.enumerable(),
                    attrs.configurable(),
                );
            }
            return None;
        }

        if let Some(class_id) = class_ref_id(obj_value) {
            let method_name = super::metadata_key_to_bytes(key_value);
            if let Some(method_name_bytes) = method_name {
                let method_name = match String::from_utf8(method_name_bytes.clone()) {
                    Ok(name) => name,
                    Err(_) => {
                        return class_ref_wtf8_own_property(obj_value, class_id, &method_name_bytes)
                    }
                };
                if super::class_registry::class_static_key_deleted(class_id, &method_name) {
                    return None;
                }
                // Private registry entries retain their source spelling, but
                // a public computed static field named `"#x"` is a distinct
                // String property and must remain reflectable.
                if method_name.starts_with('#') {
                    if let Some(v) =
                        super::class_registry::class_own_static_field_value(class_id, &method_name)
                    {
                        return OwnProperty::data(v, true, true, true);
                    }
                    return None;
                }
                if let Some((acc, attrs)) =
                    super::class_registry::class_dynamic_static_accessor_descriptor(
                        class_id,
                        &method_name,
                        obj_value,
                    )
                {
                    let undef = crate::value::TAG_UNDEFINED;
                    return OwnProperty::accessor(
                        f64::from_bits(if acc.get == 0 { undef } else { acc.get }),
                        f64::from_bits(if acc.set == 0 { undef } else { acc.set }),
                        attrs.enumerable(),
                        attrs.configurable(),
                    );
                }
                if method_name == "name"
                    && super::class_registry::lookup_static_method_in_chain(class_id, "name")
                        .is_none()
                    // #7190: an own static `name` — installed by
                    // `Object.defineProperty(C, "name", { value })` — must win
                    // over the class-registry name, the same way it already
                    // wins for `C.name` itself. Without this the VALUE read and
                    // the DESCRIPTOR disagreed: `C.name` reported the redefined
                    // string while `getOwnPropertyDescriptor(C, "name")` still
                    // reported the declared one, which is the state that makes
                    // a mismatch look like the define never happened.
                    && !super::class_registry::class_has_own_dynamic_prop(class_id, "name")
                {
                    if let Some(class_name) = super::class_registry::class_name_for_id(class_id) {
                        let s = crate::string::js_string_from_bytes(
                            class_name.as_ptr(),
                            class_name.len() as u32,
                        );
                        return OwnProperty::data(
                            crate::js_nanbox_string(s as i64),
                            false,
                            false,
                            true,
                        );
                    }
                }
                // A static accessor is an own property of `C` itself and
                // reflects as an accessor descriptor, its raw func_ptrs
                // wrapped as callable function values.
                if let Some(desc) = crate::object::class_value::class_static_accessor_descriptor(
                    class_id,
                    &method_name,
                ) {
                    return OwnProperty::public(desc);
                }
                // Own data properties, including `prototype`, live in the
                // class function object's property bag. Read their actual
                // values and shape attributes, never an encoded class ref.
                if let Some(v) =
                    super::class_registry::class_own_static_field_value(class_id, &method_name)
                {
                    // #7190: a key installed by `Object.defineProperty`
                    // reports the attributes it was defined with; a
                    // declared `static x = …` field keeps (true, true, true).
                    let (writable, enumerable, configurable) =
                        super::class_registry::class_static_defined_attrs(class_id, &method_name)
                            .unwrap_or((true, true, true));
                    return OwnProperty::data(v, writable, enumerable, configurable);
                }
            }
            return None;
        }

        // #2059: function objects (closures) are not `ObjectHeader`s — routing
        // them through `extract_obj_ptr`/`own_key_present` below reads an
        // out-of-bounds "keys_array" slot (offset 16, past a 0-capture
        // closure's payload) and segfaults. Resolve their descriptors here:
        // the built-in `name`/`length` slots (non-writable, non-enumerable,
        // configurable per spec) plus any user-attached own data property.
        {
            let jsv = crate::JSValue::from_bits(obj_value.to_bits());
            if jsv.is_pointer() {
                let ptr = jsv.as_pointer::<u8>() as usize;
                if crate::closure::is_closure_ptr(ptr) {
                    // #6943: `ptr` is the closure's heap address, taken from
                    // `obj_value` above and used all through this arm (deleted-key
                    // probe, attrs/accessor side-table lookups, `closure_length`,
                    // the `func_ptr` read) *after* the GC-capable coercion below.
                    let scope = crate::gc::RuntimeHandleScope::new();
                    let ptr_handle = scope.root_raw_mut_ptr(ptr as *mut u8);
                    // Allocating coercion + re-read as one combinator (#7341).
                    let (key_str, ptr_raw) = ptr_handle
                        .across_mut::<u8, _>(|| crate::builtins::js_string_coerce(key_value));
                    let ptr = ptr_raw as usize;
                    if key_str.is_null() {
                        return None;
                    }
                    let name_ptr =
                        (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                    let name_len = (*key_str).byte_len as usize;
                    let name = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len))
                        .unwrap_or("");

                    // #3655: a `delete`d configurable slot is no longer own.
                    if crate::closure::closure_is_key_deleted(ptr, name) {
                        return None;
                    }
                    // A generator function declares `prototype`: an
                    // unmaterialized slot is born with its bag (allocates).
                    // So does an unborn lazy builtin family's constructor (a
                    // descriptor reads the value and attributes of any key):
                    // its family's birth gives it the bag.
                    if !crate::closure::props::has_store(ptr) {
                        ptr_handle.across_mut::<u8, _>(|| {
                            crate::object::birth_unborn_family_of(ptr);
                        });
                    }
                    // A function that owns `prototype` from birth but has not
                    // materialized it yet (a bag-less plain function whose
                    // family record lists it, or one whose bag holds only
                    // later keys such as `fn.extra = 1`). The materialize
                    // point creates it (allocates) in the bag, its one home,
                    // which answers its value and attributes below. A generator's
                    // `prototype` has its own materialize point, just below.
                    let ptr = ptr_handle.with_mut_ptr::<u8, _>(|ptr| ptr as usize);
                    if name == "prototype"
                        && !crate::closure::closure_has_own_dynamic_prop(ptr, "prototype")
                        && !crate::closure::props::closure_has_generator_body(
                            ptr as *const crate::closure::ClosureHeader,
                        )
                        && crate::object::has_own_helpers::closure_own_key_present(ptr, "prototype")
                    {
                        ptr_handle.across_mut::<u8, _>(|| {
                            crate::object::ordinary_function_prototype_value_for_read(
                                crate::value::js_nanbox_pointer(ptr as i64),
                            );
                        });
                    }
                    let ptr = ptr_handle.with_mut_ptr::<u8, _>(|ptr| ptr as usize);
                    let (name, ptr) = if name == "prototype"
                        && crate::closure::props::closure_has_generator_body(
                            ptr as *const crate::closure::ClosureHeader,
                        )
                        && !crate::closure::props::has_store(ptr)
                    {
                        let (_, moved) = ptr_handle.across_mut::<u8, _>(|| {
                            crate::object::generator_function_prototype_of(ptr)
                        });
                        ("prototype", moved as usize)
                    } else {
                        (name, ptr)
                    };

                    // (value, writable, enumerable, configurable). `name`/`length` are the
                    // built-in own data slots; anything else falls back to the
                    // user-attached dynamic-property side table.
                    // Built-in `name`/`length` are spec'd `{ writable: false,
                    // configurable: true }`. A registered descriptor (e.g.
                    // from `install_proto_method`, #3143, or a user
                    // `Object.defineProperty`) overrides those defaults.
                    let registered = super::get_property_attrs(ptr, name);
                    let writable_default = registered.map(|a| a.writable());
                    let enumerable_default = registered.map(|a| a.enumerable());
                    let configurable_default = registered.map(|a| a.configurable()).unwrap_or(true);
                    if let Some(acc) = super::get_accessor_descriptor(ptr, name) {
                        let attrs =
                            registered.unwrap_or(super::PropertyAttrs::new(false, false, false));
                        let get = if acc.get == 0 {
                            f64::from_bits(crate::value::TAG_UNDEFINED)
                        } else {
                            f64::from_bits(acc.get)
                        };
                        let set = if acc.set == 0 {
                            f64::from_bits(crate::value::TAG_UNDEFINED)
                        } else {
                            f64::from_bits(acc.set)
                        };
                        return OwnProperty::accessor(
                            get,
                            set,
                            attrs.enumerable(),
                            attrs.configurable(),
                        );
                    }
                    let resolved: Option<(f64, bool, bool, bool)> = if let Some(value) =
                        crate::closure::closure_get_own_dynamic_prop(ptr, name)
                    {
                        let attrs = registered.unwrap_or(PropertyAttrs::new(true, true, true));
                        Some((
                            value,
                            attrs.writable(),
                            attrs.enumerable(),
                            attrs.configurable(),
                        ))
                    } else {
                        match name {
                            "length" => {
                                let closure_value = crate::value::js_nanbox_pointer(ptr as i64);
                                let arity = if let Some(arity) =
                                    super::native_module::bound_native_callable_value_arity(
                                        closure_value,
                                    ) {
                                    arity
                                } else if let Some(len) =
                                    super::native_module::builtin_closure_length(ptr)
                                {
                                    // #3143: per-closure spec length for built-in
                                    // proto methods (shared func_ptr can't carry it).
                                    len
                                } else {
                                    crate::closure::closure_length(
                                        ptr as *const crate::closure::ClosureHeader,
                                    )
                                    .unwrap_or(0)
                                };
                                // Numbers are NaN-boxed as their raw f64 bits.
                                Some((
                                    arity as f64,
                                    writable_default.unwrap_or(false),
                                    enumerable_default.unwrap_or(false),
                                    configurable_default,
                                ))
                            }
                            "name" => {
                                let dynv = crate::closure::closure_get_dynamic_prop(ptr, "name");
                                if dynv.to_bits() != crate::value::TAG_UNDEFINED {
                                    // Function `.name` is spec'd non-writable; honor
                                    // a registered override but otherwise report
                                    // `writable: false` (#3143), not the old default
                                    // of `true`.
                                    Some((
                                        dynv,
                                        writable_default.unwrap_or(false),
                                        enumerable_default.unwrap_or(false),
                                        configurable_default,
                                    ))
                                } else {
                                    let fname = crate::builtins::function_name_for_closure(
                                        ptr as *const crate::closure::ClosureHeader,
                                    )
                                    .unwrap_or_default();
                                    let s = crate::string::js_string_from_bytes(
                                        fname.as_ptr(),
                                        fname.len() as u32,
                                    );
                                    Some((
                                        crate::js_nanbox_string(s as i64),
                                        writable_default.unwrap_or(false),
                                        enumerable_default.unwrap_or(false),
                                        configurable_default,
                                    ))
                                }
                            }
                            _ => None,
                        }
                    };
                    let Some((value, writable, enumerable, configurable)) = resolved else {
                        return None;
                    };
                    return OwnProperty::data(value, writable, enumerable, configurable);
                }
            }
        }

        let obj = extract_obj_ptr(obj_value);
        if obj.is_null() {
            return None;
        }
        if let Some(shape) = super::object_is_shaped(obj)
            .then(|| super::shapes::object_shape_descriptor(obj))
            .flatten()
        {
            // A namespace's live binding is an accessor inside, a data
            // property to reflection: the namespace arm below answers it.
            if matches!(
                shape.object_kind,
                super::shapes::ShapeObjectKind::Ordinary
                    | super::shapes::ShapeObjectKind::OrdinaryUnmarked
            ) && shape.proto_id != super::shapes::PROTO_ID_PER_OBJECT
                && (*obj).class_id != MODULE_NAMESPACE_CLASS_ID
            {
                let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
                if let Some(name) = crate::string::js_string_key_bytes(
                    crate::JSValue::from_bits(key_value.to_bits()),
                    &mut short,
                ) {
                    return ordinary_own_property(obj, name);
                }
            }
        }
        // Extract key string.
        //
        // #6943: `obj` is the receiver's header, resolved on the line above and
        // dereferenced below (`arguments_object_descriptor`, the GcHeader
        // probe, the array/`keys_array` walks). It was a raw Rust local across
        // the GC-capable coercion. The already-heap-string key — the
        // overwhelmingly common `getOwnPropertyDescriptor(o, "x")` — keeps the
        // pre-fix path: `js_string_coerce` returns that pointer unchanged
        // without touching the allocator.
        let (obj, key_str) = if crate::builtins::string_coerce_is_inert(key_value) {
            (obj, crate::builtins::js_string_coerce(key_value))
        } else {
            let scope = crate::gc::RuntimeHandleScope::new();
            let obj_handle = scope.root_raw_mut_ptr(obj);
            // Allocating coercion + re-read as one combinator (#7341).
            let (key_str, obj_now) = obj_handle
                .across_mut::<ObjectHeader, _>(|| crate::builtins::js_string_coerce(key_value));
            (obj_now, key_str)
        };
        if key_str.is_null() {
            return None;
        }
        // Extract key as a Rust string for descriptor lookup.
        let key_rust: Option<String> = {
            let name_ptr = (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
            let name_len = (*key_str).byte_len as usize;
            let name_bytes = std::slice::from_raw_parts(name_ptr, name_len);
            std::str::from_utf8(name_bytes).ok().map(|s| s.to_string())
        };

        if let Some(desc) = super::arguments_object_descriptor(obj, key_str) {
            return OwnProperty::public(desc);
        }
        if crate::array::is_array_subclass_value(obj_value) && key_rust.as_deref() == Some("length")
        {
            let scope = crate::gc::RuntimeHandleScope::new();
            let obj_handle = scope.root_raw_mut_ptr(obj);
            let (length, obj) = obj_handle.across_mut::<ObjectHeader, _>(|| {
                crate::object::js_object_get_field_by_name(obj, key_str)
            });
            let frozen =
                (*crate::object::gc_header_for(obj))._reserved & crate::gc::OBJ_FLAG_FROZEN != 0;
            let writable = !frozen
                && get_property_attrs(obj as usize, "length")
                    .map(|attrs| attrs.writable())
                    .unwrap_or(true);
            return OwnProperty::data(f64::from_bits(length.bits()), writable, false, false);
        }
        if (obj as usize) >= crate::gc::GC_HEADER_SIZE + 0x1000 {
            let gc_header =
                (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            if crate::gc_type_is_array!((*gc_header).obj_type) {
                // Accessors and attributes follow array growth, just like reads.
                let arr = super::array_object_ops::array_header(obj);
                let obj = arr as *mut ObjectHeader;
                let Some(ref name) = key_rust else {
                    return None;
                };
                let is_frozen = crate::array::array_is_frozen(arr);
                if name == "length" {
                    // `defineProperty(arr, "length", {writable:false})` records
                    // the flag in the attrs side table — honor it here.
                    let writable = !is_frozen
                        && get_property_attrs(obj as usize, "length")
                            .map(|a| a.writable())
                            .unwrap_or(true);
                    return OwnProperty::data(
                        crate::array::js_array_length(arr) as f64,
                        writable,
                        false,
                        false,
                    );
                }
                if let Some(index) = super::canonical_array_index(name) {
                    // An array index converted to an accessor via
                    // `Object.defineProperty(arr, i, { get/set })` is recorded in
                    // the accessor side table; report it as an accessor descriptor.
                    if let Some(acc) = get_accessor_descriptor(obj as usize, name) {
                        let attrs = get_property_attrs(obj as usize, name)
                            .unwrap_or(PropertyAttrs::new(false, false, false));
                        let get = if acc.get == 0 {
                            f64::from_bits(crate::value::TAG_UNDEFINED)
                        } else {
                            f64::from_bits(acc.get)
                        };
                        let set = if acc.set == 0 {
                            f64::from_bits(crate::value::TAG_UNDEFINED)
                        } else {
                            f64::from_bits(acc.set)
                        };
                        return OwnProperty::accessor(
                            get,
                            set,
                            attrs.enumerable(),
                            attrs.configurable(),
                        );
                    }
                    if super::has_own_helpers::array_own_key_present(arr, key_str) {
                        let value = crate::array::js_array_get_f64(arr, index);
                        // A dense element defaults to writable/enumerable/
                        // configurable (frozen drops writable+configurable). A
                        // prior `Object.defineProperty(arr, i, {...})` records
                        // explicit attributes in the side table — honor those.
                        let attrs = get_property_attrs(obj as usize, name)
                            .unwrap_or_else(|| PropertyAttrs::new(!is_frozen, true, !is_frozen));
                        return OwnProperty::data(
                            value,
                            attrs.writable(),
                            attrs.enumerable(),
                            attrs.configurable(),
                        );
                    }
                    return None;
                }
                // Named (non-index) accessor installed via defineProperty.
                if let Some(acc) = get_accessor_descriptor(obj as usize, name) {
                    let attrs = get_property_attrs(obj as usize, name)
                        .unwrap_or(PropertyAttrs::new(false, false, false));
                    let undef = crate::value::TAG_UNDEFINED;
                    return OwnProperty::accessor(
                        f64::from_bits(if acc.get == 0 { undef } else { acc.get }),
                        f64::from_bits(if acc.set == 0 { undef } else { acc.set }),
                        attrs.enumerable(),
                        attrs.configurable(),
                    );
                }
                if let Some(value) = crate::array::array_named_property_get(arr, key_str) {
                    let attrs = get_property_attrs(obj as usize, name)
                        .unwrap_or(PropertyAttrs::new(true, true, true));
                    return OwnProperty::data(
                        value,
                        attrs.writable(),
                        attrs.enumerable(),
                        attrs.configurable(),
                    );
                }
                if name == "constructor" {
                    // `%Array.prototype%`'s own `constructor` is `%Array%`:
                    // both from the realm entry, never `globalThis.Array`.
                    if obj as usize == crate::array::array_prototype_addr_if_resolved() {
                        let ctor = super::builtin_constructor_value("Array");
                        if crate::value::JSValue::from_bits(ctor.to_bits()).is_pointer() {
                            return OwnProperty::data(ctor, true, false, true);
                        }
                    }
                }
                return None;
            }
        }

        if (*obj).class_id == NATIVE_MODULE_CLASS_ID {
            if let Some(name) = key_rust.as_deref() {
                if let Some(property @ OwnProperty::Accessor(..)) =
                    ordinary_own_property(obj, name.as_bytes())
                {
                    return Some(property);
                }
            }
            // Namespace-object descriptors route through the armed ops table
            // (see `nm_namespace_hooks`) so binaries without module imports
            // don't statically link the namespace/exports web. Unarmed +
            // matching class_id is unreachable: only the bootstrap that arms
            // the table ever assigns NATIVE_MODULE_CLASS_ID.
            if let Some(ops) = super::nm_namespace_ops() {
                if let Some(desc) = (ops.get_own_descriptor)(obj, key_str, key_rust.as_deref()) {
                    return OwnProperty::public(desc);
                }
            }
        }

        if (*obj).class_id == MODULE_NAMESPACE_CLASS_ID {
            // 10.4.6.5: an export is a data property holding the binding's
            // value; a name the namespace does not export is no property.
            ordinary_own_property(obj, key_rust.as_deref()?.as_bytes())?;
            return OwnProperty::public(module_namespace_own_property_descriptor(obj, key_str));
        }
        ordinary_own_property(obj, key_rust.as_deref()?.as_bytes())
    }
}

/// The getter of module namespace `obj`'s live binding `name`: the internal
/// accessor that reflection reports as a data property (10.4.6.5).
/// `TAG_UNDEFINED` when `name` is no live binding of `obj`.
pub(crate) unsafe fn namespace_binding_getter(obj: *mut ObjectHeader, name: &[u8]) -> u64 {
    match ordinary_own_property(obj, name) {
        Some(OwnProperty::Accessor(get, _, _)) => get.to_bits(),
        _ => crate::value::TAG_UNDEFINED,
    }
}

#[optimize(size)]
unsafe fn ordinary_own_property(obj: *mut ObjectHeader, name: &[u8]) -> Option<OwnProperty> {
    // Resolve the own property once. Its key entry proves presence and
    // attributes, and that same position supplies either the data value
    // or the accessor pair. Reflection never performs an inherited Get.
    let keys = super::object_keys(obj);
    let Some(slot) = super::keys_find_property_slot_by_bytes(keys, keys.count(), name) else {
        return None;
    };
    let entry = super::key_attrs::keys_entry(keys.arr(), slot);
    let attrs = PropertyAttrs {
        bits: super::key_attrs::entry_to_attr_bits(entry),
    };
    if entry & super::key_attrs::ENTRY_ACCESSOR != 0 {
        let acc = super::accessor_pair::slot_accessor(obj, slot);
        return OwnProperty::accessor(
            f64::from_bits(if acc.get != 0 {
                acc.get
            } else {
                crate::value::TAG_UNDEFINED
            }),
            f64::from_bits(if acc.set != 0 {
                acc.set
            } else {
                crate::value::TAG_UNDEFINED
            }),
            attrs.enumerable(),
            attrs.configurable(),
        );
    }
    OwnProperty::data(
        f64::from_bits(js_object_get_key_field(obj, slot).bits()),
        attrs.writable(),
        attrs.enumerable(),
        attrs.configurable(),
    )
}

mod builders;
use builders::string_primitive_descriptor;
pub(crate) use builders::{
    build_accessor_descriptor, build_data_descriptor, handle_own_names_array,
    handle_own_names_raw_array, symbol_own_property_descriptor,
};

/// Object.getOwnPropertyNames(obj) — returns all own property names (including non-enumerable).
/// Takes a NaN-boxed f64 object pointer, returns a NaN-boxed f64 array pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_own_property_names(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_objects::own_keys(obj_value, 1) {
        return value;
    }

    let obj_value = crate::process::refresh_process_env(obj_value);
    if let Some(result) = super::deferred_namespace::with_keys_target(obj_value, |target| {
        js_object_get_own_property_names(target)
    }) {
        return result;
    }
    // A class object stores everything it owns except `prototype`
    // (`class_object_has_prototype_property`), which was created with it,
    // right after `length` and `name`.
    if super::class_registry::is_class_object_value(obj_value) {
        let names = js_object_get_own_property_names_shape(obj_value);
        return class_object_names_with_prototype(names);
    }
    // An elements-backed Array-subclass instance: present indices, then
    // `length`, then the shape's own string keys.
    if crate::array::subclass_elements::own_elements_value(obj_value).is_some() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj_h = scope.root_nanbox_f64(obj_value);
        let (names, obj_value) =
            obj_h.across_nanbox(|| js_object_get_own_property_names_shape(obj_value));
        if let Some(view) = crate::array::subclass_elements::own_elements_value(obj_value) {
            let names_ptr = crate::value::js_nanbox_get_pointer(names) as *mut ArrayHeader;
            let combined = unsafe {
                crate::array::subclass_elements::prepend_index_keys(
                    view,
                    names_ptr,
                    view.store_backed(),
                )
            };
            return crate::value::js_nanbox_pointer(combined as i64);
        }
        return names;
    }
    js_object_get_own_property_names_shape(obj_value)
}

/// `names` (a class object's stored own keys in property order: integer
/// indices first, then strings in creation order) with `prototype` inserted
/// where ClassDefinitionEvaluation created it among the strings: after the
/// leading `length` / `name` that are still the object's first string keys.
fn class_object_names_with_prototype(names: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let names = scope.root_nanbox_f64(names);
    let mut out: Vec<String> = Vec::new();
    unsafe {
        let arr = crate::value::js_nanbox_get_pointer(names.get_nanbox_f64())
            as *const crate::array::ArrayHeader;
        for i in 0..crate::array::js_array_length(arr) {
            let v = crate::array::js_array_get_f64(arr, i);
            let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            if let Some((p, len)) = crate::string::str_bytes_from_jsvalue(v, &mut scratch) {
                out.push(
                    String::from_utf8_lossy(std::slice::from_raw_parts(p, len as usize))
                        .into_owned(),
                );
            }
        }
    }
    let at = out
        .iter()
        .position(|n| n != "length" && n != "name" && property_name_array_index(n).is_none())
        .unwrap_or(out.len());
    out.insert(at, "prototype".to_string());
    let result = crate::array::js_array_alloc(out.len() as u32);
    let result = scope.root_raw_mut_ptr(result);
    for name in out {
        let s = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        result.with_mut_ptr::<crate::array::ArrayHeader, _>(|r| {
            crate::array::js_array_push(r, JSValue::string_ptr(s));
        });
    }
    result.with_mut_ptr::<crate::array::ArrayHeader, _>(|r| {
        f64::from_bits((r as u64) | 0x7FFD_0000_0000_0000)
    })
}

/// [`js_object_get_own_property_names`] over the shape alone.
/// A receiver whose heap cell IS a `GC_TYPE_ARRAY`. `Array.isArray` is also
/// true for a `class X extends Array` instance, but that is an `ObjectHeader`
/// (#8953: reading it through the array key helpers dereferenced a null
/// cleaned pointer); its own keys come from the ordinary object walk — plus
/// the elements store, for the elements-backed form.
fn real_array_receiver(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let raw = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    unsafe { crate::value::addr_class::try_read_gc_header(raw) }
        .is_some_and(|h| crate::gc_type_is_array!(h.obj_type))
}

fn js_object_get_own_property_names_shape(obj_value: f64) -> f64 {
    // A Number has no own property names, whichever Number it is: one with
    // clear top 16 bits must not reach the raw-pointer decodes below.
    let obj_value = crate::value::addr_class::number_receiver_for_dispatch(obj_value);
    unsafe {
        // #2818: ToObject(null/undefined) throws TypeError, matching Node.
        let obj_jv = crate::JSValue::from_bits(obj_value.to_bits());
        if obj_jv.is_null() || obj_jv.is_undefined() {
            super::has_own_helpers::throw_to_object_nullish_type_error();
        }
        // A Proxy is a small registered id, not a heap object — route it to the
        // `ownKeys` trap (string subset) before the handle-dispatch fallback,
        // which would mis-read the fake pointer and return an empty array.
        if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
            return crate::proxy_hooks::proxy_own_property_names(obj_value);
        }
        if obj_jv.is_handle() {
            let raw = obj_jv.as_handle();
            {
                if let Some(dispatch) = super::class_registry::handle_own_property_names_dispatch()
                {
                    let names = dispatch(raw as i64);
                    if names.to_bits() != crate::value::TAG_UNDEFINED {
                        return names;
                    }
                }
                // #6363: the handle's own properties are the user-assigned
                // expandos (`handle.foo = v`, `Object.defineProperty(handle, …)`).
                // `getOwnPropertyNames` reports them regardless of enumerability.
                return handle_own_names_array(raw as i64, false);
            }
        }
        // #5268: a native-module namespace/default object (`fs`, `path`, …)
        // must enumerate its export surface here, not the internal
        // `__module__` sentinel that the generic field walk would return.
        // graceful-fs's `clone.js` does
        // `getOwnPropertyNames(fs).forEach(k => defineProperty(copy, k,
        // getOwnPropertyDescriptor(fs, k)))`; with only `__module__` listed,
        // the clone dropped every fs method (`readFileSync` → undefined).
        // Mirror `Object.keys` (vt_own_keys_array → native_module_enumerable_keys).
        if obj_jv.is_pointer() {
            let obj_ptr = crate::value::js_nanbox_get_pointer(obj_value) as *const ObjectHeader;
            if !obj_ptr.is_null() {
                // Armed ops table (see `nm_namespace_hooks`): namespace key
                // enumeration links only when a namespace can exist.
                if let Some(arr) =
                    super::nm_namespace_ops().and_then(|ops| (ops.own_keys_array)(obj_ptr))
                {
                    return f64::from_bits((arr as u64) | 0x7FFD_0000_0000_0000);
                }
            }
        }
        if let Some(str_value) = boxed_string_payload(obj_value) {
            return boxed_string_own_property_names(obj_value, str_value);
        }
        if let Some(addr) = crate::typedarray_props::typed_array_addr_from_value(obj_value) {
            let result = crate::typedarray_props::typed_array_own_property_names(
                addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
                false,
            );
            return f64::from_bits((result as u64) | 0x7FFD_0000_0000_0000);
        }
        // #8149: a registered BUFFER receiver the arm above did not claim — a
        // node `Buffer` (never `mark_as_uint8array`-tagged, so absent from the
        // typed-array owner set), an `ArrayBuffer`, or a `DataView`. Without
        // this the generic walk below reads a `BufferHeader` as an
        // `ObjectHeader`; `Object.getOwnPropertyNames(Buffer.from([1,2,3]))`
        // answered `[]` where node lists the byte indices.
        if obj_jv.is_pointer() {
            let addr = crate::value::js_nanbox_get_pointer(obj_value) as usize;
            if let Some(keys) = super::field_get_set::enumeration::registered_buffer_own_keys(addr)
            {
                let mut out = crate::array::js_array_alloc(keys.len().max(1) as u32);
                for name in keys {
                    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                    out = crate::array::js_array_push(out, crate::value::JSValue::string_ptr(key));
                }
                return f64::from_bits((out as u64) | 0x7FFD_0000_0000_0000);
            }
        }
        // Date / RegExp / Error exotic instances: expando keys (including
        // non-enumerable ones) + per-kind builtin own slots.
        if let Some((addr, kind)) = super::exotic_expando::exotic_expando_kind_of_value(obj_value) {
            use super::exotic_expando::ExoticKind;
            let mut names = match kind {
                // The host Error key walk below includes the surviving builtin slots.
                #[cfg(feature = "native-host-objects")]
                ExoticKind::Error if crate::gc::host_active() => Vec::new(),
                ExoticKind::Error => {
                    // Constructor diagnostics precede later expando keys;
                    // assigned causes must keep their own insertion position.
                    let mut builtin = vec!["stack".to_string()];
                    let error = addr as *mut crate::error::ErrorHeader;
                    let has_cause = (*error).flags & crate::error::ERROR_FLAG_HAS_CAUSE != 0;
                    if crate::error::js_error_has_own_property(error, "message") {
                        builtin.push("message".to_string());
                    }
                    if has_cause {
                        builtin.push("cause".to_string());
                    }
                    builtin
                }
                ExoticKind::Date
                | ExoticKind::Temporal
                | ExoticKind::Promise
                | ExoticKind::Map
                | ExoticKind::Set => Vec::new(),
            };
            for key in super::exotic_expando::exotic_own_keys(kind, addr, false) {
                if !names.contains(&key) {
                    names.push(key);
                }
            }
            let arr = crate::array::js_array_alloc(names.len().max(1) as u32);
            let mut out = arr;
            for name in names {
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                out = crate::array::js_array_push(out, crate::value::JSValue::string_ptr(key));
            }
            return f64::from_bits((out as u64) | 0x7FFD_0000_0000_0000);
        }
        if let Some(class_id) = class_ref_id(obj_value) {
            // The class function object's own keys, in its bag's creation
            // order: a key deleted and defined again is a new key and comes
            // last, as for any object.
            if let Some(fo) = crate::object::class_value::class_value_if_minted(class_id) {
                let ptr = fo as usize;
                // This agent's live class closure (the enclosing `unsafe`).
                let names = crate::closure::bag_own_key_names_bytes(ptr);
                let mut out: Vec<Vec<u8>> = Vec::new();
                for intrinsic in [b"length".as_slice(), b"name", b"prototype"] {
                    if !names.iter().any(|n| n == intrinsic)
                        && !crate::closure::closure_is_key_deleted(
                            ptr,
                            std::str::from_utf8(intrinsic).unwrap(),
                        )
                        && (intrinsic == b"prototype"
                            || !super::class_registry::class_static_key_deleted(
                                class_id,
                                std::str::from_utf8(intrinsic).unwrap(),
                            ))
                    {
                        out.push(intrinsic.to_vec());
                    }
                }
                for name in names {
                    if name.starts_with(b"#")
                        || super::field_get_set::is_internal_runtime_key_bytes(&name)
                    {
                        continue;
                    }
                    push_unique_name_bytes(&mut out, name);
                }
                sort_property_name_bytes_ecma(&mut out);
                let result = crate::array::js_array_alloc(out.len() as u32);
                for name in out {
                    let str_ptr =
                        crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                    crate::array::js_array_push(result, JSValue::string_ptr(str_ptr));
                }
                return f64::from_bits((result as u64) | 0x7FFD_0000_0000_0000);
            }
            let mut names: Vec<Vec<u8>> =
                vec![b"length".to_vec(), b"name".to_vec(), b"prototype".to_vec()];
            for name in super::class_registry::class_own_string_member_names(class_id, true) {
                if !super::class_registry::class_static_key_deleted_bytes(class_id, &name) {
                    push_unique_name_bytes(&mut names, name);
                }
            }
            for name in super::class_registry::class_own_dynamic_prop_names(class_id) {
                push_unique_name_bytes(&mut names, name.into_bytes());
            }
            // Accessor properties a `defineProperty` added.
            for name in crate::object::class_value::class_static_accessor_names_bytes(class_id) {
                push_unique_name_bytes(&mut names, name);
            }
            names.retain(|n| {
                !super::field_get_set::is_internal_runtime_key_bytes(n)
                    // A deleted `length` / `name` is no longer own.
                    && !((n.as_slice() == b"length" || n.as_slice() == b"name")
                        && super::class_registry::class_static_key_deleted_bytes(class_id, n))
            });
            sort_property_name_bytes_ecma(&mut names);
            let result = crate::array::js_array_alloc(names.len() as u32);
            for name in names {
                let str_ptr = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                crate::array::js_array_push(result, JSValue::string_ptr(str_ptr));
            }
            return f64::from_bits((result as u64) | 0x7FFD_0000_0000_0000);
        }

        // String / array values have no `ObjectHeader.keys_array`; their own
        // property names are the index names `"0".."len-1"` plus `"length"`.
        // Reading a bogus `keys_array` off their header segfaulted (#800).
        {
            let jv = JSValue::from_bits(obj_value.to_bits());
            let n: Option<u32> = if jv.is_any_string() {
                let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                match crate::string::str_bytes_from_jsvalue(obj_value, &mut scratch) {
                    Some((p, blen)) if !p.is_null() => {
                        Some(crate::string::compute_utf16_len(p, blen))
                    }
                    _ => Some(0),
                }
            } else if real_array_receiver(obj_value) {
                let ap = extract_obj_ptr(obj_value) as *const crate::array::ArrayHeader;
                Some(crate::array::js_array_length(ap))
            } else {
                None
            };
            if let Some(n) = n {
                let result = crate::array::js_array_alloc(n + 1);
                if real_array_receiver(obj_value) {
                    let ap = extract_obj_ptr(obj_value) as *const crate::array::ArrayHeader;
                    for i in 0..n {
                        if super::has_own_helpers::array_own_key_present(ap, {
                            let s = i.to_string();
                            crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32)
                        }) {
                            let s = i.to_string();
                            let k = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
                            crate::array::js_array_push(result, JSValue::string_ptr(k));
                        }
                    }
                    let lk = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
                    crate::array::js_array_push(result, JSValue::string_ptr(lk));
                    let named = crate::array::array_named_property_enumeration_names(ap, false, n);
                    for name in &named {
                        let k =
                            crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                        crate::array::js_array_push(result, JSValue::string_ptr(k));
                    }
                    // Accessor-only named properties (defineProperty {get/set})
                    // are own keys too (gOPN includes non-enumerable).
                    {
                        for name in super::accessor_descriptor_keys_for_obj(ap as usize) {
                            if super::canonical_array_index(&name).is_some()
                                || named.contains(&name)
                            {
                                continue;
                            }
                            let k = crate::string::js_string_from_bytes(
                                name.as_ptr(),
                                name.len() as u32,
                            );
                            crate::array::js_array_push(result, JSValue::string_ptr(k));
                        }
                    }
                } else {
                    for i in 0..n {
                        let s = i.to_string();
                        let k = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
                        crate::array::js_array_push(result, JSValue::string_ptr(k));
                    }
                    let lk = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
                    crate::array::js_array_push(result, JSValue::string_ptr(lk));
                }
                return f64::from_bits((result as u64) | 0x7FFD_0000_0000_0000);
            }
        }

        // #3655: functions/closures. Own keys come in creation order: the
        // function object's own property bag holds them in that order, so a
        // key deleted and defined again is a new key and comes last, as for
        // any object. `length`, `name` and `prototype` a function has not
        // materialized into its bag yet were created with the function,
        // before every bag key; each honors `delete`. Reading `keys_array`
        // off a closure (below) would be out of bounds.
        if obj_jv.is_pointer() {
            let ptr = crate::value::js_nanbox_get_pointer(obj_value) as usize;
            if crate::closure::is_closure_ptr(ptr) {
                // `is_closure_ptr` proved a live closure cell.
                let bag_keys = crate::closure::props::bag_own_key_names(ptr);
                let in_bag = |k: &str| bag_keys.iter().any(|n| n == k);
                let mut names: Vec<String> = Vec::new();
                for intrinsic in ["length", "name"] {
                    if !in_bag(intrinsic) && !crate::closure::closure_is_key_deleted(ptr, intrinsic)
                    {
                        names.push(intrinsic.to_string());
                    }
                }
                for name in bag_keys.iter() {
                    if crate::closure::closure_is_key_deleted(ptr, name) {
                        continue;
                    }
                    push_unique_name(&mut names, name.clone());
                }
                // A constructor's (or a generator's) `prototype` is own from
                // birth, materialized or not: created right after `length`
                // and `name` (the bag's birth keys), before every later key.
                // Materialized later (a read, a freeze, a redefinition), it
                // is still that key: non-configurable, never deleted and
                // created again, so its place is its birth place, wherever
                // its bag slot was appended.
                let intrinsic_in_bag = in_bag("prototype")
                    && super::class_registry::function_would_have_own_prototype(
                        crate::value::js_nanbox_pointer(ptr as i64),
                    );
                if intrinsic_in_bag {
                    names.retain(|n| n != "prototype");
                }
                if intrinsic_in_bag
                    || (!in_bag("prototype")
                        && crate::object::has_own_helpers::closure_own_key_present(
                            ptr,
                            "prototype",
                        ))
                {
                    let at = names
                        .iter()
                        .take_while(|n| {
                            (*n == "length" || *n == "name")
                                && !crate::closure::props::state_is_tombstoned_bytes(
                                    ptr,
                                    n.as_bytes(),
                                )
                        })
                        .count();
                    names.insert(at, "prototype".to_string());
                }
                // Accessors a function keeps outside its bag (the descriptor
                // side table) follow the bag keys.
                for name in super::accessor_descriptor_keys_for_obj(ptr) {
                    if crate::closure::closure_is_key_deleted(ptr, &name) {
                        continue;
                    }
                    push_unique_name(&mut names, name);
                }
                sort_property_names_ecma(&mut names);
                let result = crate::array::js_array_alloc(names.len() as u32);
                for name in names {
                    let s = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                    crate::array::js_array_push(result, JSValue::string_ptr(s));
                }
                return f64::from_bits((result as u64) | 0x7FFD_0000_0000_0000);
            }
        }

        let obj = extract_obj_ptr(obj_value);
        if obj.is_null() {
            let empty = crate::array::js_array_alloc(0);
            return f64::from_bits((empty as u64) | 0x7FFD_0000_0000_0000);
        }
        // A heap value that isn't a plain ordinary object (Date `DateCell`,
        // RegExp, Map/Set, Promise, …) has no `ObjectHeader.keys_array` — reading
        // one off its header dereferences garbage and segfaults. `Object.create({},
        // new Date(0))` / `Object.defineProperties(obj, new RegExp())` reach here
        // with such a value. Perry doesn't model expando properties on these
        // exotic objects, so report no own keys rather than crashing.
        if !is_valid_obj_ptr(obj as *const u8) {
            let empty = crate::array::js_array_alloc(0);
            return f64::from_bits((empty as u64) | 0x7FFD_0000_0000_0000);
        }
        {
            let gc =
                (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            if crate::gc_type_is_not_object!((*gc).obj_type) {
                let empty = crate::array::js_array_alloc(0);
                return f64::from_bits((empty as u64) | 0x7FFD_0000_0000_0000);
            }
        }
        let keys_view = crate::object::object_keys(obj);
        let keys = keys_view.arr();
        if keys.is_null() {
            let empty = crate::array::js_array_alloc(0);
            return f64::from_bits((empty as u64) | 0x7FFD_0000_0000_0000);
        }
        // Clone the keys array — Object.getOwnPropertyNames includes ALL keys (even non-enumerable).
        let len = keys_view.count() as usize;
        let order = ecma_own_key_order(keys_view);
        let pos = |j: usize| -> u32 {
            match &order {
                Some(ord) => ord[j],
                None => j as u32,
            }
        };
        // Drop only compiler/runtime storage keys. A user String key beginning
        // with `#` is still an ordinary reflectable property.
        let hide_private = super::field_get_set::own_keys_may_hide(obj);
        let hide_wasi_state = crate::wasi_hook_slots::is_wasi_import_object(obj)
            || crate::wasi_hook_slots::is_wasi_instance(f64::from_bits(
                crate::value::js_nanbox_pointer(obj as i64).to_bits(),
            ));

        // Declared class prototypes: every own member is a physical key
        // (methods and, since S2, accessors). Order the string half as
        // `constructor`, then ClassBody order, then later keys.
        if let Some(class_id) =
            super::class_registry::class_id_for_decl_prototype_object(obj as usize)
        {
            let mut physical: Vec<Vec<u8>> = Vec::new();
            let mut sso_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            for i in 0..len {
                let key_val = crate::array::js_array_get(keys, pos(i));
                if !key_val.is_any_string()
                    || key_val.bits() == crate::value::TAG_HOLE
                    || key_val.bits() == crate::value::TAG_UNDEFINED
                {
                    continue;
                }
                let Some(bytes) = crate::string::js_string_key_bytes(key_val, &mut sso_buf) else {
                    continue;
                };
                if super::field_get_set::is_internal_runtime_key_bytes(bytes)
                    || (hide_private
                        && super::key_attrs::entry_is_private(super::key_attrs::keys_entry(
                            keys,
                            pos(i),
                        )))
                {
                    continue;
                }
                push_unique_name_bytes(&mut physical, bytes.to_vec());
            }

            let mut names: Vec<Vec<u8>> = Vec::new();
            if physical.iter().any(|name| name == b"constructor") {
                names.push(b"constructor".to_vec());
            }
            for name in super::class_registry::class_own_string_member_names(class_id, false) {
                if super::class_registry::class_proto_key_deleted_bytes(class_id, &name) {
                    continue;
                }
                if physical.contains(&name) {
                    push_unique_name_bytes(&mut names, name);
                }
            }
            for name in physical {
                push_unique_name_bytes(&mut names, name);
            }
            sort_property_name_bytes_ecma(&mut names);
            let result = crate::array::js_array_alloc(names.len() as u32);
            for name in names {
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                crate::array::js_array_push(result, JSValue::string_ptr(key));
            }
            return f64::from_bits((result as u64) | 0x7FFD_0000_0000_0000);
        }

        // The one allocation of the copy: its pushes fit the capacity.
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj_value = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
        let (result, keys) = scope
            .root_raw_const_ptr(keys)
            .across_const::<ArrayHeader, _>(|| crate::array::js_array_alloc(len as u32));
        let obj = extract_obj_ptr(obj_value.get_nanbox_f64());
        let mut sso_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        for i in 0..len {
            let key_val = crate::array::js_array_get(keys, pos(i));
            // Tombstoned slot from an O(1) delete: not a key. Same raw-push
            // hole hazard as `js_object_keys`' fast path — this loop emitted
            // the marker itself (visible as `null` in getOwnPropertyNames).
            if !key_val.is_any_string()
                || key_val.bits() == crate::value::TAG_HOLE
                || key_val.bits() == crate::value::TAG_UNDEFINED
            {
                // Tombstoned slot from an O(1) delete. `js_array_get` translates
                // TAG_HOLE to `undefined` per OrdinaryGet (#323), so the marker
                // arrives here in EITHER form — and `undefined` is never a legal
                // key, so both are skips. Comparing TAG_HOLE alone was dead code
                // and let the hole reach the output as JSON `null`.
                continue;
            }
            if hide_private || hide_wasi_state {
                if let Some(b) = crate::string::js_string_key_bytes(key_val, &mut sso_buf) {
                    if (hide_private && super::field_get_set::own_slot_hidden(obj, pos(i), key_val))
                        || (hide_wasi_state && b.starts_with(b"__wasi"))
                    {
                        continue;
                    }
                }
            }
            crate::array::js_array_push_f64(result, f64::from_bits(key_val.bits()));
        }
        f64::from_bits((result as u64) | 0x7FFD_0000_0000_0000)
    }
}

/// `Object.getOwnPropertyDescriptors` for a Proxy receiver: one `ownKeys`
/// trap, then the per-key `getOwnPropertyDescriptor` trap reads in the trap's
/// verbatim key order (strings and symbols interleaved as returned). Split out
/// of the generic path so a proxy never observes the extra `ownKeys` the
/// two-helper enumeration there would fire.
unsafe fn proxy_get_own_property_descriptors(obj_value: f64) -> f64 {
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    // The per-key descriptor read runs a user trap that can GC, so the
    // receiver, key list, result object, and per-iteration key/descriptor all
    // live in handles (same discipline as the generic path below).
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_nanbox_f64(obj_value);
    let keys_boxed = crate::proxy_hooks::proxy_own_keys(obj_value);
    let keys_arr =
        (keys_boxed.to_bits() & crate::value::POINTER_MASK) as *mut crate::array::ArrayHeader;
    let keys_handle = scope.root_raw_mut_ptr(keys_arr);
    let result_handle = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    let key_handle = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    let desc_handle = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    let len =
        crate::array::js_array_length(keys_handle.get_raw_const_ptr::<crate::array::ArrayHeader>());
    for i in 0..len {
        let key_val = crate::array::js_array_get(
            keys_handle.get_raw_const_ptr::<crate::array::ArrayHeader>(),
            i,
        );
        key_handle.set_nanbox_u64(key_val.bits());
        let desc = js_object_get_own_property_descriptor(
            obj_handle.get_nanbox_f64(),
            key_handle.get_nanbox_f64(),
        );
        // Spec step: skip keys whose descriptor read comes back undefined
        // (removed by the trap between key collection and this read).
        if desc.to_bits() == crate::value::TAG_UNDEFINED {
            continue;
        }
        desc_handle.set_nanbox_f64(desc);
        if crate::symbol::js_is_symbol(key_handle.get_nanbox_f64()) != 0 {
            let result_value = f64::from_bits(
                (result_handle.get_raw_mut_ptr::<ObjectHeader>() as u64) | POINTER_TAG,
            );
            crate::symbol::js_object_set_symbol_property(
                result_value,
                key_handle.get_nanbox_f64(),
                desc_handle.get_nanbox_f64(),
            );
        } else {
            // Allocating coercion + receiver re-read as one combinator (#7341).
            let (key_str, result_ptr) = result_handle.across_mut::<ObjectHeader, _>(|| {
                crate::builtins::js_string_coerce(key_handle.get_nanbox_f64())
            });
            if !key_str.is_null() {
                super::assign::object_define_string_key(
                    result_ptr,
                    key_str,
                    desc_handle.get_nanbox_f64(),
                );
            }
        }
    }
    f64::from_bits((result_handle.get_raw_mut_ptr::<ObjectHeader>() as u64) | POINTER_TAG)
}

/// Object.getOwnPropertyDescriptors(obj) — returns a new object whose own
/// property keys (the same set `Object.getOwnPropertyNames` reports, including
/// non-enumerable keys and class-ref method names) each map to the property
/// descriptor produced by `js_object_get_own_property_descriptor`. Spec:
/// "for each own property key K of O, set result[K] = descriptor(O, K)".
///
/// effect's `SchemaAST.annotations` builds a fresh AST node via
/// `Object.create(Object.getPrototypeOf(ast), Object.getOwnPropertyDescriptors(ast))`,
/// so without this the plural call lowered to a null callee and Schema.ts
/// module init threw `TypeError: value is not a function` (#1791/#1758).
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_own_property_descriptors(obj_value: f64) -> f64 {
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    unsafe {
        // ToObject(Symbol) is a wrapper with no own properties. The symbol's
        // own cell is not a property holder, so never walk it as one.
        if crate::symbol::js_is_symbol(obj_value) != 0 {
            let result = super::js_object_alloc(0, 0);
            return f64::from_bits(POINTER_TAG | (result as u64 & crate::value::POINTER_MASK));
        }
        // A Proxy receiver gets its own arm: the spec performs ONE
        // [[OwnPropertyKeys]] (`ownKeys` trap), then a [[GetOwnProperty]]
        // (`getOwnPropertyDescriptor` trap) per key. The generic path below
        // enumerates string and symbol keys through two separate helpers,
        // each firing its own `ownKeys` trap — an observably extra call
        // (test262 getOwnPropertyDescriptors/observable-operations).
        if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
            return proxy_get_own_property_descriptors(obj_value);
        }
        // Root the receiver before the allocating name snapshot. Ordinary
        // data shapes supply their immutable keys directly, with the shape's
        // prefix count; every other family supplies its public ordered list.
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj_handle = scope.root_nanbox_f64(obj_value);
        let names = OwnNamesSnapshot::collect(&scope, &obj_handle);
        let result_handle = names.result(&scope);
        let key_handle = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
        let desc_handle = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));

        for i in 0..names.count() {
            let Some((key, property)) = names.property(&obj_handle, i) else {
                continue;
            };
            key_handle.set_nanbox_f64(key);
            let desc = property.materialize();
            desc_handle.set_nanbox_f64(desc);
            if names.has_final_result_keys() {
                super::store_object_field_slot(
                    result_handle.get_raw_mut_ptr(),
                    i as usize,
                    desc_handle.get_nanbox_u64(),
                );
            } else {
                let (key_str, result_ptr) = result_handle.across_mut::<ObjectHeader, _>(|| {
                    crate::builtins::js_string_coerce(key_handle.get_nanbox_f64())
                });
                if !key_str.is_null() {
                    super::assign::object_define_string_key(
                        result_ptr,
                        key_str,
                        desc_handle.get_nanbox_f64(),
                    );
                }
            }
        }
        // [[OwnPropertyKeys]] includes symbol keys after the string keys, and
        // `Object.getOwnPropertyDescriptors` must report a descriptor for each
        // (including non-enumerable ones). `getOwnPropertyNames` above only
        // covers the string subset, so enumerate the symbol keys separately and
        // install each descriptor under its symbol key on the result object.
        // (test262 getOwnPropertyDescriptors/symbols-included, order-after-*.)
        //
        // The result object stays rooted through this loop too (`result_handle`
        // is still live), so `result_value` is re-derived from the handle on
        // each use rather than captured once before the allocating symbol
        // enumeration.
        let result_value = |handle: &crate::gc::RuntimeHandle<'_>| -> f64 {
            f64::from_bits((handle.get_raw_mut_ptr::<ObjectHeader>() as u64) | POINTER_TAG)
        };
        let sym_arr_raw = crate::symbol::js_object_get_own_property_symbols(f64::from_bits(
            obj_handle.get_nanbox_u64(),
        ));
        if sym_arr_raw != 0 {
            let sym_handle = scope.root_raw_mut_ptr(sym_arr_raw as *mut crate::array::ArrayHeader);
            if !sym_handle
                .get_raw_const_ptr::<crate::array::ArrayHeader>()
                .is_null()
            {
                let slen = crate::array::js_array_length(
                    sym_handle.get_raw_const_ptr::<crate::array::ArrayHeader>(),
                ) as usize;
                for i in 0..slen {
                    let sym_val = crate::array::js_array_get(
                        sym_handle.get_raw_const_ptr::<crate::array::ArrayHeader>(),
                        i as u32,
                    );
                    key_handle.set_nanbox_u64(sym_val.bits());
                    let desc = js_object_get_own_property_descriptor(
                        f64::from_bits(obj_handle.get_nanbox_u64()),
                        key_handle.get_nanbox_f64(),
                    );
                    if desc.to_bits() == crate::value::TAG_UNDEFINED {
                        continue;
                    }
                    desc_handle.set_nanbox_f64(desc);
                    crate::symbol::js_object_set_symbol_property(
                        result_value(&result_handle),
                        key_handle.get_nanbox_f64(),
                        desc_handle.get_nanbox_f64(),
                    );
                }
            }
        }
        result_value(&result_handle)
    }
}

/// Object.create(proto[, propertiesObject]) — create an object with the given
/// prototype and (optionally) define properties from a descriptor bag.
///
/// `props_value` is the (NaN-boxed) properties object, or `undefined` when the
/// caller passed only one argument. #2816: the prototype argument must be an
/// object or `null`; primitives / `undefined` throw
/// `TypeError: Object prototype may only be an Object or null`.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_create_with_props(proto_value: f64, props_value: f64) -> f64 {
    #[cfg(perry_contract_checks)]
    crate::contracts::object_create(proto_value);
    // #2816: apply the descriptor bag, if one was supplied.
    let props_jv = crate::value::JSValue::from_bits(props_value.to_bits());
    if props_jv.is_undefined() {
        return js_object_create(proto_value);
    }
    // The birth may move the bag as well as the prototype. The caller's root
    // cannot refresh this copied argument; retain it here and reload it before
    // the self-rooting DefineProperties entry point takes over.
    let scope = crate::gc::RuntimeHandleScope::new();
    let props = scope.root_nanbox_f64(props_value);
    let result = js_object_create(proto_value);
    js_object_define_properties(result, props.get_nanbox_f64())
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_OBJECT_CREATE_WITH_PROPS: extern "C" fn(f64, f64) -> f64 = js_object_create_with_props;

/// `Object.getOwnPropertyDescriptor` handling for native-module namespace
/// objects (extracted verbatim from the former inline branch). Reached ONLY
/// through `NmNamespaceOps::get_own_descriptor` — the sole reference lives in
/// the ops static on the native-module side, so binaries without module
/// imports link neither this nor the fs/exports machinery it references.
/// Returns `None` to fall through to the generic own-property handling.
pub(crate) unsafe fn nm_get_own_descriptor(
    obj: *mut ObjectHeader,
    key_str: *const crate::string::StringHeader,
    key_name: Option<&str>,
) -> Option<f64> {
    use super::NmMember;
    let module_name = read_native_module_name(obj)?;
    let key_name = key_name?;
    let Some(member) = nm_member(&module_name, key_name) else {
        if !super::native_module::native_namespace_prop_stored(&module_name, key_name) {
            return None;
        }
        let attrs = super::get_property_attrs(obj as usize, key_name)
            .unwrap_or(PropertyAttrs::new(true, true, true));
        return Some(build_data_descriptor(
            f64::from_bits(js_object_get_field_by_name(obj, key_str).bits()),
            attrs.writable(),
            attrs.enumerable(),
            attrs.configurable(),
        ));
    };
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    Some(match member {
        NmMember::FsAccessor => {
            let get = super::native_module::fs_namespace_descriptor_getter_value(key_name);
            let set = if matches!(key_name, "Utf8Stream" | "promises") {
                undefined
            } else {
                super::native_module::fs_namespace_descriptor_setter_value(key_name)
            };
            build_accessor_descriptor(get, set, true, true)
        }
        // Through the `process` constant registry: a descriptor read needs the
        // `process` value, whose every source installs that registry row.
        NmMember::ReadonlyData if key_name == "permission" => {
            let value = super::native_module_registry::nm_const_lookup("process")
                .and_then(|f| unsafe { f("process", "permission", 0.0, false) })
                .unwrap_or(undefined);
            build_data_descriptor(value, false, true, false)
        }
        _ => {
            let value = f64::from_bits(js_object_get_field_by_name(obj, key_str).bits());
            match member {
                NmMember::ReadonlyConstant { enumerable } => {
                    build_data_descriptor(value, false, enumerable, false)
                }
                NmMember::Data { configurable } => {
                    build_data_descriptor(value, true, true, configurable)
                }
                _ => build_data_descriptor(value, false, true, false),
            }
        }
    })
}

/// What the module's tables say about own member `key` of namespace `module`
/// (`None`: no such member, or deleted, or hidden). Reached through
/// `NmNamespaceOps::member` and from the descriptor above.
#[inline(never)]
pub(crate) fn nm_member(module: &str, key: &str) -> Option<super::NmMember> {
    use super::NmMember;
    if let Some(enumerable) = super::native_module::readonly_constant_enumerability(module, key) {
        return Some(NmMember::ReadonlyConstant { enumerable });
    }
    if !native_module_has_enumerable_key(module, key) {
        return None;
    }
    Some(match (module, key) {
        (
            "fs",
            "ReadStream" | "WriteStream" | "FileReadStream" | "FileWriteStream" | "Utf8Stream"
            | "promises",
        ) => NmMember::FsAccessor,
        ("fs", "constants")
        | ("process" | "process.namespace" | "process.default", "permission") => {
            NmMember::ReadonlyData
        }
        ("module" | "async_hooks" | "vm", _) => NmMember::Data {
            configurable: false,
        },
        _ => NmMember::Data { configurable: true },
    })
}

#[cfg(test)]
mod error_name_tests {
    use super::*;

    #[test]
    fn constructor_cause_names_precede_later_error_properties() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let message = crate::string::js_string_from_bytes(b"payload".as_ptr(), 7);
        let error = crate::error::js_error_new_with_cause_from_value(
            crate::js_nanbox_string(message as i64),
            23.0,
        );
        let error = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(error as i64));
        let code = crate::string::js_string_from_bytes(b"code".as_ptr(), 4);
        js_object_set_field_by_name(
            crate::value::js_nanbox_get_pointer(error.get_nanbox_f64()) as *mut _,
            code,
            17.0,
        );
        let names = scope.root_nanbox_f64(js_object_get_own_property_names(error.get_nanbox_f64()));
        let array = crate::value::js_nanbox_get_pointer(names.get_nanbox_f64())
            as *const crate::ArrayHeader;
        let keys: Vec<String> = (0..crate::array::js_array_length(array))
            .map(|index| unsafe {
                let key = crate::JSValue::from_bits(
                    crate::array::js_array_get_f64(array, index).to_bits(),
                );
                let mut sso = [0; crate::value::SHORT_STRING_MAX_LEN];
                String::from_utf8(
                    crate::string::js_string_key_bytes(key, &mut sso)
                        .unwrap()
                        .to_vec(),
                )
                .unwrap()
            })
            .collect();
        assert_eq!(keys, ["stack", "message", "cause", "code"]);
    }
}
