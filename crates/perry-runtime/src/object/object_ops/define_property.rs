//! `Object.defineProperty` and its class-prototype-method installation helper.
use super::*;

/// #6363: `[[DefineOwnProperty]]` for a native HANDLE receiver — a pointer-tagged
/// small registry id (zlib stream, fetch Request/Response/Headers/Blob, crypto
/// hash, …), not a heap `ObjectHeader`.
///
/// The existing native payload owns an ordinary property bag. Data and
/// accessors use its slots, and attributes use its shape. Assignment,
/// descriptor queries, enumeration and deletion all route through that bag.
///
/// The caller has already established that `hid` is in the handle band and that
/// the receiver is not a Proxy (proxies are handle-band ids too, and are routed
/// to their `[[DefineOwnProperty]]` trap earlier). A handle is always
/// extensible (`js_object_is_extensible` agrees), so only a non-configurable
/// expando can reject; the return value is the definition's verdict.
unsafe fn define_property_on_handle(
    scope: &crate::gc::RuntimeHandleScope,
    obj_value: f64,
    hid: i64,
    key_value: f64,
    descriptor: &crate::object::object_ops::DescView<'_>,
) -> bool {
    use crate::object::descriptor_state::{
        AccessorDescriptor, set_accessor_descriptor, set_property_attrs,
    };
    use crate::object::handle_expando as hx;

    // A Symbol key is an ordinary symbol shape key on the owned bag.
    // String-coercing the symbol would
    // file the value under a `"Symbol(x)"` STRING name, unreachable by the
    // symbol-keyed reader. (This is the Next.js `PATCHED_SET_HEADER` shape.)
    if crate::symbol::js_is_symbol(key_value) != 0 {
        return super::define_symbol_property::define_symbol_property(
            scope, obj_value, obj_value, key_value, descriptor,
        );
    }

    let Some(key) = super::super::metadata_key_to_string(key_value) else {
        return true;
    };

    // The property's CURRENT shape, captured before any mutation below.
    let prior = hx::handle_expando_accessor(hid, &key);
    let had_accessor = prior.is_some();
    let prior_get = scope.root_nanbox_u64(prior.map(|accessor| accessor.get).unwrap_or(0));
    let prior_set = scope.root_nanbox_u64(prior.map(|accessor| accessor.set).unwrap_or(0));
    let had_data = hx::handle_expando_data_get(hid, &key).is_some();
    // Spec retention (ValidateAndApplyPropertyDescriptor): redefining an
    // EXISTING own property keeps the attributes the descriptor omits; a brand
    // new one defaults them to `false`.
    let existing: Option<PropertyAttrs> =
        (had_accessor || had_data).then(|| hx::handle_expando_attrs(hid, &key));
    if let Some(attrs) = existing.filter(|attrs| !attrs.configurable()) {
        let current_value = if had_accessor {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        } else {
            hx::handle_expando_data_get(hid, &key)
                .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
        };
        if !nonconfigurable_redefine_allowed(
            attrs,
            had_accessor.then(|| AccessorDescriptor {
                get: prior_get.get_nanbox_u64(),
                set: prior_set.get_nanbox_u64(),
            }),
            current_value,
            descriptor,
        ) {
            return false;
        }
    }

    let has_get = descriptor.has_named(b"get");
    let has_set = descriptor.has_named(b"set");
    let has_accessor = has_get || has_set;
    let has_value = descriptor.has_named(b"value");

    if has_accessor {
        let get_field = descriptor.read_named(b"get");
        let get_bits = scope.root_nanbox_u64(if !has_get {
            prior_get.get_nanbox_u64()
        } else if get_field.is_undefined() {
            0
        } else {
            crate::closure::clone_closure_rebind_this(get_field.bits(), obj_value)
        });
        let set_field = descriptor.read_named(b"set");
        let set_bits = if !has_set {
            prior_set.get_nanbox_u64()
        } else if set_field.is_undefined() {
            0
        } else {
            crate::closure::clone_closure_rebind_this(set_field.bits(), obj_value)
        };
        set_accessor_descriptor(
            hid as usize,
            key.clone(),
            AccessorDescriptor {
                get: get_bits.get_nanbox_u64(),
                set: set_bits,
            },
        );
    } else if has_value || descriptor.has_named(b"writable") || existing.is_none() {
        // A data descriptor (`value`/`writable`) OR a generic one
        // (`{ enumerable: true }` alone). Drop any accessor that used to occupy
        // the key so the store can't fire a stale setter.
        if had_accessor {
            clear_accessor_descriptor(hid as usize, &key);
        }
        // [[Value]] is the descriptor's when present; otherwise it defaults to
        // `undefined` for a BRAND-NEW key or an accessor→data conversion (neither
        // has a data value to retain). Only a generic redefine of an EXISTING data
        // property keeps the current value.
        //
        // The `undefined` store matters beyond the value itself: it is what makes
        // the key an own property at all. `Object.defineProperty(h, "g", { enumerable:
        // true })` creates `g` in Node (`getOwnPropertyDescriptor` → `{value: undefined,
        // writable: false, enumerable: true, configurable: false}`, `"g" in h` → true);
        // recording only the attribute bits would leave every own-key probe reporting
        // it absent.
        let new_value = if has_value {
            Some(f64::from_bits(descriptor.read_named(b"value").bits()))
        } else if had_accessor || !had_data {
            Some(f64::from_bits(crate::value::TAG_UNDEFINED))
        } else {
            None
        };
        if let Some(v) = new_value {
            hx::handle_expando_set(hid, &key, v);
        }
    }

    let read_flag = |name: &[u8]| -> Option<bool> {
        descriptor.has_named(name).then(|| {
            crate::value::js_is_truthy(f64::from_bits(descriptor.read_named(name).bits())) != 0
        })
    };
    set_property_attrs(
        hid as usize,
        key,
        PropertyAttrs::new(
            read_flag(b"writable")
                .unwrap_or_else(|| existing.map(|a| a.writable()).unwrap_or(has_accessor)),
            read_flag(b"enumerable")
                .unwrap_or_else(|| existing.map(|a| a.enumerable()).unwrap_or(false)),
            read_flag(b"configurable")
                .unwrap_or_else(|| existing.map(|a| a.configurable()).unwrap_or(false)),
        ),
    );
    true
}

/// Object validates and coerces the key before decoding the descriptor once.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_define_property(obj: f64, key: f64, bag: f64) -> f64 {
    #[cfg(perry_contract_checks)]
    crate::contracts::hard_value(obj, "Object.defineProperty");
    unsafe {
        if !definition_target_is_object(obj) {
            throw_object_type_error(b"Object.defineProperty called on non-object");
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(obj);
        let bag = scope.root_nanbox_f64(bag);
        // A string key is already its own property key; only other values
        // run the (possibly user-observable, collecting) ToPropertyKey.
        let key = scope.root_nanbox_f64(if super::super::property_key_coercion_is_inert(key) {
            key
        } else {
            // A key that is no string yet names nothing in the source.
            let key = scope.root_nanbox_f64(super::super::js_to_property_key(key));
            crate::builtin_write_guard::check_key(receiver.get_nanbox_f64(), key.get_nanbox_f64());
            key.get_nanbox_f64()
        });
        let descriptor = decode_property_descriptor(&scope, &bag);
        if !define_own_property_decoded(&scope, &receiver, &key, &descriptor) {
            throw_definition_rejected(&scope, &receiver, &key);
        }
        f64::from_bits(receiver.get_nanbox_u64())
    }
}

fn is_string_key_of_namespace(receiver: f64, key: f64) -> bool {
    super::super::is_es_module_namespace(receiver)
        && unsafe { crate::symbol::js_is_symbol(key) } == 0
}

/// Object's rejection is thrown only after all temporary formatting buffers
/// have been freed; Reflect returns the same core verdict directly.
pub(crate) unsafe fn throw_definition_rejected(
    scope: &crate::gc::RuntimeHandleScope,
    receiver: &crate::gc::RuntimeHandle<'_>,
    key: &crate::gc::RuntimeHandle<'_>,
) -> ! {
    let obj = f64::from_bits(receiver.get_nanbox_u64());
    if crate::proxy_hooks::proxy_is_proxy(obj) != 0 {
        let name = describe_value_for_type_error(key.get_nanbox_f64());
        let message =
            format!("'defineProperty' on proxy: trap returned falsish for property '{name}'");
        let string = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
        drop(message);
        drop(name);
        crate::exception::throw_core(crate::error::CoreError::type_error(string));
    }
    let current = scope.root_nanbox_f64(js_object_get_own_property_descriptor(
        obj,
        key.get_nanbox_f64(),
    ));
    let no_extend = current.get_nanbox_u64() == crate::value::TAG_UNDEFINED
        && !is_string_key_of_namespace(
            f64::from_bits(receiver.get_nanbox_u64()),
            key.get_nanbox_f64(),
        )
        && crate::value::js_is_truthy(js_object_is_extensible(f64::from_bits(
            receiver.get_nanbox_u64(),
        ))) == 0;
    let name = describe_value_for_type_error(key.get_nanbox_f64());
    let is_view = crate::typedarray_props::typed_array_addr_from_value(obj);
    let message = if is_view.is_some_and(|owner| {
        crate::typedarray_props::typed_array_canonical_index_validity(owner, &name) == Some(false)
    }) {
        "Invalid typed array index".to_string()
    } else if no_extend {
        format!("Cannot define property {name}, object is not extensible")
    } else {
        format!("Cannot redefine property: {name}")
    };
    let string = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    drop(message);
    drop(name);
    crate::exception::throw_core(crate::error::CoreError::type_error(string));
}

pub(crate) unsafe fn definition_target_is_object(value: f64) -> bool {
    value_is_object_like(value)
        || super::super::class_ref_id(value).is_some()
        || crate::proxy_hooks::proxy_is_proxy(value) != 0
        || crate::JSValue::from_bits(value.to_bits()).is_handle()
}

/// One decoded [[DefineOwnProperty]] boundary for public entries and forwarding.
pub(crate) unsafe fn define_own_property_decoded(
    scope: &crate::gc::RuntimeHandleScope,
    receiver: &crate::gc::RuntimeHandle<'_>,
    key: &crate::gc::RuntimeHandle<'_>,
    descriptor: &DescView<'_>,
) -> bool {
    #[cfg(feature = "native-host-objects")]
    if let Some(accepted) = super::super::host_objects::define_decoded(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor,
    ) {
        return accepted;
    }
    if let Some(result) = super::super::deferred_namespace::with_key_target(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
        |target, property_key| {
            let receiver = scope.root_nanbox_f64(target);
            let key = scope.root_nanbox_f64(property_key);
            define_own_property_decoded_ordinary(scope, &receiver, &key, descriptor)
        },
    ) {
        return result;
    }
    if let Some(defined) = super::super::named_setter::try_define(receiver, key, descriptor) {
        return defined;
    }
    define_own_property_decoded_ordinary(scope, receiver, key, descriptor)
}

unsafe fn define_own_property_decoded_ordinary(
    scope: &crate::gc::RuntimeHandleScope,
    receiver: &crate::gc::RuntimeHandle<'_>,
    key: &crate::gc::RuntimeHandle<'_>,
    descriptor: &DescView<'_>,
) -> bool {
    // Object model §3.2: defining an optional layout key whose slot holds the
    // hole defines a new property (`layout_desc::prepare_hole_define`); a
    // data definition with exactly the attributes the layout carries the key
    // with fills the slot (a constructor's `Object.defineProperty(this, k,
    // {...})`), and is then complete.
    if crate::object::layout_desc::prepare_hole_define(receiver, key.get_nanbox_u64(), descriptor) {
        return true;
    }
    let current = f64::from_bits(receiver.get_nanbox_u64());
    match crate::array::subclass_elements::key_of_value(key.get_nanbox_f64()) {
        Some(_) if crate::array::subclass_elements::backed_value(current).is_some() => {
            crate::array::subclass_elements::deopt_value(current);
        }
        // A complete default data definition of an index key on a plain
        // object with an elements store is its element (CreateDataProperty of
        // an extensible object's writable, enumerable, configurable key).
        // Any other definition is the layout's: the store moves there first.
        Some(crate::array::subclass_elements::ElementsKey::Index(index)) => {
            let default_data = descriptor.has(DESC_VALUE)
                && !descriptor.has(DESC_GET)
                && !descriptor.has(DESC_SET)
                && descriptor.flag(b"writable") == Some(true)
                && descriptor.flag(b"enumerable") == Some(true)
                && descriptor.flag(b"configurable") == Some(true);
            if default_data
                && crate::array::plain_elements::define_default_value(
                    current,
                    index,
                    f64::from_bits(descriptor.read(DESC_VALUE).bits()),
                )
            {
                return true;
            }
            crate::array::plain_elements::leave_value(current);
        }
        _ => {}
    }
    if let Some(done) =
        crate::object::arguments::arguments_define_element(receiver, key, descriptor)
    {
        return done;
    }
    if crate::proxy_hooks::proxy_is_proxy(f64::from_bits(receiver.get_nanbox_u64())) != 0 {
        return crate::proxy_hooks::proxy_define_own_property_decoded(
            scope, receiver, key, descriptor,
        );
    }
    // A complete, default-attribute data definition is exactly
    // CreateDataProperty. Use its existing shape-owned definition mechanism:
    // it proves the receiver's extensibility and the key's current facts,
    // and never consults or invokes an inherited setter.
    if descriptor.has(DESC_VALUE)
        && !descriptor.has(DESC_GET)
        && !descriptor.has(DESC_SET)
        && descriptor.flag(b"writable") == Some(true)
        && descriptor.flag(b"enumerable") == Some(true)
        && descriptor.flag(b"configurable") == Some(true)
        && super::super::define_own_data::define_own_data_from_shape(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            f64::from_bits(descriptor.read(DESC_VALUE).bits()),
        )
        .is_some()
    {
        return true;
    }
    // A new key on a plain ordinary object: claimed with its attributes in
    // one step (`define_own_data::define_fresh_own_from_shape`).
    if super::super::define_own_data::define_fresh_own_from_shape(scope, receiver, key, descriptor)
    {
        return true;
    }
    if is_string_key_of_namespace(receiver.get_nanbox_f64(), key.get_nanbox_f64()) {
        return super::super::namespace_create::define_namespace_property(
            scope, receiver, key, descriptor,
        );
    }
    super::super::reflect_support::reflect_define_property_decoded(scope, receiver, key, descriptor)
}

/// The ordinary `[[DefineOwnProperty]]` (ValidateAndApplyPropertyDescriptor)
/// for every non-proxy receiver family: each family arm reads its own current
/// facts, validates the decoded descriptor against them (one shared predicate,
/// `nonconfigurable_redefine_allowed`, plus the family's extensibility bit)
/// and only then stores the value and the `writable` / `enumerable` /
/// `configurable` attribute flags. Returns the verdict and never throws a
/// rejection: `Object.*` throws `false` as its TypeError, `Reflect.*` returns
/// it. No descriptor record is materialized to validate.
///
/// IMPORTANT: writes the value via `js_object_set_field_by_name` BEFORE recording
/// the descriptor — otherwise a `writable: false` descriptor would block its own
/// initial value from being stored.
// `across!` (defined in the ordinary arm below) rebinds ALL FIVE roots on every
// use, by design: the shape must not depend on which of them the next statement
// happens to read. The final rebind of each is therefore dead, which is the
// point — nothing may name a pre-collection address.
#[allow(unused_assignments)]
pub(crate) unsafe fn apply_property_descriptor(
    scope: &crate::gc::RuntimeHandleScope,
    obj_value: f64,
    key_value: f64,
    descriptor: &crate::object::object_ops::DescView<'_>,
) -> bool {
    unsafe {
        // DEC 250: a definition that touches a built-in member is a redefine,
        // reported before any store (the stores below would say "replace").
        note_definition_target(obj_value, key_value);
        // #6748 follow-up: classify the receiver ONCE. A `GC_TYPE_OBJECT` that
        // is not an exotic cell (RegExp is the one OBJECT-typed exotic) cannot
        // be a proxy or handle id, a typed array, a buffer, a closure, or an
        // exotic Date/Error/Map/Set — so each of those arms (a TLS + registry
        // probe apiece) is skipped below. Mirrors the `in` operator's fast
        // path in `has_property.rs`.
        let receiver_plain_object = {
            let jv = crate::value::JSValue::from_bits(obj_value.to_bits());
            jv.is_pointer() && {
                let a = jv.as_pointer::<u8>() as usize;
                matches!(
                    crate::value::addr_class::try_read_gc_header(a),
                    Some(h) if crate::gc_type_is_object!(h.obj_type)
                ) && super::super::exotic_expando::exotic_expando_kind(a).is_none()
            }
        };
        // A numeric key defined on `Object.prototype` (data or accessor) shows
        // through array hole/OOB reads — flip the global flag.
        {
            let kb = key_value.to_bits();
            let is_numeric_key = crate::value::JSValue::from_bits(kb).is_number() || {
                let sp = crate::value::js_get_string_pointer_unified(key_value)
                    as *const crate::StringHeader;
                !sp.is_null()
                    && super::super::has_own_helpers::str_from_string_header(sp)
                        .map(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                        .unwrap_or(false)
            };
            if is_numeric_key {
                let ob = obj_value.to_bits();
                if (ob >> 48) == 0x7FFD {
                    crate::array::note_object_prototype_index_write(
                        (ob & crate::value::POINTER_MASK) as usize,
                    );
                }
            }
        }

        let obj_value_handle = scope.root_nanbox_u64(obj_value.to_bits());
        let key_handle = scope.root_nanbox_f64(key_value);
        let target = crate::JSValue::from_bits(obj_value.to_bits());
        if target.is_handle() {
            return define_property_on_handle(
                scope,
                obj_value,
                target.as_handle() as i64,
                key_value,
                descriptor,
            );
        }

        // Buffer / ArrayBuffer / SharedArrayBuffer / DataView use
        // `BufferHeader` storage, but are ordinary extensible objects for
        // named properties. Keep their descriptors in the existing buffer
        // expando table instead of falling through and interpreting the header
        // as an `ObjectHeader`.
        //
        // A `new Uint8Array(...)` is BufferHeader-backed too, but its ordinary
        // own properties live in `typedarray_props`, alongside those of every
        // other TypedArray kind. Do not claim it here: the TypedArray arm below
        // must define the property in the same table that its get/descriptor/
        // own-keys paths read. Claiming it as a generic buffer made a
        // successful definition immediately invisible to every observer.
        let buffer_addr = crate::value::JSValue::from_bits(obj_value.to_bits())
            .is_pointer()
            .then(|| crate::value::js_nanbox_get_pointer(obj_value) as usize)
            .filter(|addr| crate::buffer::is_registered_buffer(*addr))
            .filter(|addr| !crate::buffer::is_uint8array_buffer(*addr));
        if buffer_addr.is_some() {
            let current_addr = || {
                crate::value::js_nanbox_get_pointer(f64::from_bits(
                    obj_value_handle.get_nanbox_u64(),
                )) as usize
            };

            // Symbol keys stay Symbols; string coercion would create an
            // unrelated `"Symbol(...)"` expando that symbol lookup cannot see.
            if crate::symbol::js_is_symbol(key_handle.get_nanbox_f64()) != 0 {
                return super::define_symbol_property::define_symbol_property(
                    scope,
                    f64::from_bits(obj_value_handle.get_nanbox_u64()),
                    f64::from_bits(obj_value_handle.get_nanbox_u64()),
                    key_handle.get_nanbox_f64(),
                    descriptor,
                );
            }

            if let Some(name) = super::super::metadata_key_to_string(key_handle.get_nanbox_f64()) {
                // Key coercion and descriptor getters may collect. Every side
                // table access below therefore re-derives the buffer owner from
                // the rooted receiver instead of retaining `buffer_addr`.
                let addr = current_addr();
                let existing_accessor = super::super::get_accessor_descriptor(addr, &name);
                let existing_data = crate::buffer::buffer_get_own_prop(addr, &name);
                let existing_get = scope
                    .root_nanbox_u64(existing_accessor.map(|accessor| accessor.get).unwrap_or(0));
                let existing_set = scope
                    .root_nanbox_u64(existing_accessor.map(|accessor| accessor.set).unwrap_or(0));
                let existing_data_value = scope.root_nanbox_f64(
                    existing_data.unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED)),
                );
                let existing_attrs =
                    (existing_accessor.is_some() || existing_data.is_some()).then(|| {
                        super::super::get_property_attrs(addr, &name)
                            .unwrap_or(PropertyAttrs::new(true, true, true))
                    });
                if let Some(attrs) = existing_attrs {
                    if !attrs.configurable()
                        && !nonconfigurable_redefine_allowed(
                            attrs,
                            existing_accessor,
                            existing_data_value.get_nanbox_f64(),
                            descriptor,
                        )
                    {
                        return false;
                    }
                } else if crate::typedarray_props::typed_array_owner_no_extend(addr) {
                    return false;
                }

                let has_get = descriptor.has_named(b"get");
                let has_set = descriptor.has_named(b"set");
                let has_value = descriptor.has_named(b"value");
                let has_writable = descriptor.has_named(b"writable");
                if has_get || has_set {
                    let get_field = scope.root_nanbox_u64(descriptor.read_named(b"get").bits());
                    let set_field = scope.root_nanbox_u64(descriptor.read_named(b"set").bits());
                    let get_bits = scope.root_nanbox_u64(
                        if has_get && get_field.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
                            crate::closure::clone_closure_rebind_this(
                                get_field.get_nanbox_u64(),
                                f64::from_bits(obj_value_handle.get_nanbox_u64()),
                            )
                        } else if !has_get {
                            existing_get.get_nanbox_u64()
                        } else {
                            0
                        },
                    );
                    let set_bits =
                        if has_set && set_field.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
                            crate::closure::clone_closure_rebind_this(
                                set_field.get_nanbox_u64(),
                                f64::from_bits(obj_value_handle.get_nanbox_u64()),
                            )
                        } else if !has_set {
                            existing_set.get_nanbox_u64()
                        } else {
                            0
                        };
                    let addr = current_addr();
                    super::super::set_accessor_descriptor(
                        addr,
                        name.clone(),
                        super::super::AccessorDescriptor {
                            get: get_bits.get_nanbox_u64(),
                            set: set_bits,
                        },
                    );
                    // The accessor pair itself occupies the shaped bag slot.
                } else if has_value || has_writable || existing_attrs.is_none() {
                    // Data descriptor (or a brand-new generic descriptor).
                    let addr = current_addr();
                    super::super::clear_accessor_descriptor(addr, &name);
                    let value = if has_value {
                        f64::from_bits(descriptor.read_named(b"value").bits())
                    } else if existing_accessor.is_some() || existing_data.is_none() {
                        f64::from_bits(crate::value::TAG_UNDEFINED)
                    } else {
                        existing_data_value.get_nanbox_f64()
                    };
                    crate::buffer::buffer_define_own_data_prop(current_addr(), &name, value);
                }

                let read_flag = |field: &[u8]| -> Option<bool> {
                    descriptor.has_named(field).then(|| {
                        crate::value::js_is_truthy(f64::from_bits(
                            descriptor.read_named(field).bits(),
                        )) != 0
                    })
                };
                let attrs = PropertyAttrs::new(
                    read_flag(b"writable").unwrap_or_else(|| {
                        existing_attrs
                            .map(|attrs| attrs.writable())
                            .unwrap_or(false)
                    }),
                    read_flag(b"enumerable").unwrap_or_else(|| {
                        existing_attrs
                            .map(|attrs| attrs.enumerable())
                            .unwrap_or(false)
                    }),
                    read_flag(b"configurable").unwrap_or_else(|| {
                        existing_attrs
                            .map(|attrs| attrs.configurable())
                            .unwrap_or(false)
                    }),
                );
                super::super::set_property_attrs(current_addr(), name, attrs);
            }
            return true;
        }

        // Date / RegExp / Error instances are exotic cells, not
        // `ObjectHeader`s — the ordinary define path below would bit-cast
        // them and corrupt memory. Route through the expando-aware
        // [[DefineOwnProperty]] (side-table storage + attrs + accessors).
        if let Some((addr, kind)) = (!receiver_plain_object)
            .then(|| super::super::exotic_expando::exotic_expando_kind_of_value(obj_value))
            .flatten()
        {
            if crate::symbol::js_is_symbol(key_value) != 0 {
                return super::define_symbol_property::define_symbol_property(
                    scope, obj_value, obj_value, key_value, descriptor,
                );
            }
            if let Some(name) = super::super::metadata_key_to_string(key_value) {
                return super::super::exotic_expando::exotic_define_own_property(
                    addr, kind, &name, descriptor,
                );
            }
            return true;
        }

        // Constructor refs use their static property storage.
        if let Some(target_cid) = super::super::class_ref_id(obj_value) {
            if crate::value::js_is_truthy(js_object_is_extensible(obj_value)) == 0
                && js_object_get_own_property_descriptor(obj_value, key_value).to_bits()
                    == crate::value::TAG_UNDEFINED
            {
                return false;
            }
            let obj_value = obj_value_handle.get_nanbox_f64();
            let key_value = key_handle.get_nanbox_f64();
            if crate::symbol::js_is_symbol(key_value) != 0 {
                crate::symbol::CLASS_STATIC_SYMBOLS_LATCH.arm();
                let owner = super::super::class_value::class_value_ptr(target_cid);
                return super::define_symbol_property::define_symbol_property(
                    scope,
                    f64::from_bits(crate::JSValue::pointer(owner.cast()).bits()),
                    obj_value,
                    key_value,
                    descriptor,
                );
            }
            if let Some(name) = super::super::metadata_key_to_string(key_value) {
                // #10480: a declared static accessor keeps its get/set under a
                // generic descriptor; only its attributes change.
                if let Some(verdict) = super::define_class_accessor::define_declared_class_accessor(
                    target_cid, &name, descriptor,
                ) {
                    return verdict;
                }
                // A non-configurable own static (a dynamic accessor or a
                // defined data property) validates against its current facts,
                // read from the same tables its descriptor reflects.
                if !super::super::class_registry::class_static_key_deleted(target_cid, &name) {
                    let current = if let Some((accessor, attrs)) =
                        super::super::class_registry::class_dynamic_static_accessor_descriptor(
                            target_cid, &name, obj_value,
                        ) {
                        Some((attrs, Some(accessor), crate::value::TAG_UNDEFINED))
                    } else {
                        super::super::class_registry::class_own_static_field_value(
                            target_cid, &name,
                        )
                        .map(|value| {
                            let (writable, enumerable, configurable) =
                                super::super::class_registry::class_static_defined_attrs(
                                    target_cid, &name,
                                )
                                .unwrap_or((true, true, true));
                            (
                                PropertyAttrs::new(writable, enumerable, configurable),
                                None,
                                value.to_bits(),
                            )
                        })
                    };
                    if let Some((attrs, accessor, value)) = current
                        && !attrs.configurable()
                        && !nonconfigurable_redefine_allowed(
                            attrs,
                            accessor,
                            f64::from_bits(value),
                            descriptor,
                        )
                    {
                        return false;
                    }
                }

                // ECMA-262 ValidateAndApplyPropertyDescriptor: an existing own
                // static keeps every attribute the descriptor omits (a
                // declared `static x` is writable+enumerable+configurable);
                // a new key defaults them to false.
                let existing_static =
                    super::super::class_registry::class_own_static_field_value(target_cid, &name)
                        .map(|_| {
                            super::super::class_registry::class_static_defined_attrs(
                                target_cid, &name,
                            )
                            .unwrap_or((true, true, true))
                        });
                let has_get = descriptor.has_named(b"get");
                let has_set = descriptor.has_named(b"set");
                if has_get || has_set {
                    let get_field = descriptor.read_named(b"get");
                    let get_field = scope.root_nanbox_u64(get_field.bits());
                    let set_field = descriptor.read_named(b"set");
                    let set_field = scope.root_nanbox_u64(set_field.bits());
                    let get_bits = has_get.then(|| {
                        if get_field.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
                            get_field.get_nanbox_u64()
                        } else {
                            0
                        }
                    });
                    let set_bits = has_set.then(|| {
                        if set_field.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
                            set_field.get_nanbox_u64()
                        } else {
                            0
                        }
                    });
                    let class_value = f64::from_bits(obj_value_handle.get_nanbox_u64());

                    let enumerable = descriptor
                        .has_named(b"enumerable")
                        .then(|| descriptor.flag(b"enumerable").unwrap_or(false))
                        .or(existing_static.map(|(_, enumerable, _)| enumerable));

                    let configurable = descriptor
                        .has_named(b"configurable")
                        .then(|| {
                            crate::value::js_is_truthy(f64::from_bits(
                                descriptor.read_named(b"configurable").bits(),
                            )) != 0
                        })
                        .or(existing_static.map(|(_, _, configurable)| configurable));
                    super::super::class_registry::register_class_dynamic_static_accessor(
                        target_cid,
                        class_value,
                        &name,
                        get_bits,
                        set_bits,
                        enumerable,
                        configurable,
                    );
                    return true;
                }
                {
                    let value_field = descriptor.read_named(b"value");

                    let has_value = descriptor.has_named(b"value");
                    // An own accessor becomes a data property: it keeps
                    // `enumerable` and `configurable`, and its `value` and
                    // `writable` start from their defaults (ECMA-262 10.1.6.3
                    // step 6.a). The pair leaves the key first, or the value
                    // stored below would sit behind it.
                    let from_accessor = if existing_static.is_none() {
                        super::super::class_value::class_static_own_accessor(target_cid, &name)
                            .map(|(_, enumerable, configurable)| (false, enumerable, configurable))
                    } else {
                        None
                    };
                    let existing_attrs = existing_static.or(from_accessor);
                    if !value_field.is_undefined() || has_value || existing_attrs.is_some() {
                        // A static own property lands in CLASS_DYNAMIC_PROPS,
                        // the same table `static x = …` and
                        // `js_class_register_static_field` write to, so the
                        // existing static read path finds it with no new
                        // lookup.
                        if has_value || existing_static.is_none() {
                            if from_accessor.is_some() {
                                super::super::clear_accessor_descriptor(
                                    super::super::class_value::class_value_ptr(target_cid) as usize,
                                    &name,
                                );
                            }
                            super::super::class_registry::class_dynamic_prop_root_store(
                                target_cid,
                                &name,
                                f64::from_bits(value_field.bits()),
                            );
                        }
                        // A data descriptor is non-enumerable unless it
                        // says otherwise; a `static x = …` field IS
                        // enumerable, and both share CLASS_DYNAMIC_PROPS.
                        // Record which this was, or `Object.keys(C)` gains
                        // a key node does not report.
                        // ECMA-262 [[DefineOwnProperty]]: a field the
                        // descriptor omits DEFAULTS to false on a new
                        // property but is RETAINED on an existing one. The
                        // built-in `name`/`length` slots are
                        // `configurable: true`, which is why redefining
                        // `name` without saying `configurable` must stay
                        // configurable — while a brand-new key must not.
                        let has_cfg = descriptor.has_named(b"configurable");
                        let configurable = if has_cfg {
                            crate::value::js_is_truthy(f64::from_bits(
                                descriptor.read_named(b"configurable").bits(),
                            )) != 0
                        } else {
                            existing_attrs
                                .map(|(_, _, cfg)| cfg)
                                .unwrap_or(matches!(name.as_str(), "name" | "length"))
                        };
                        let writable = if descriptor.has_named(b"writable") {
                            descriptor.flag(b"writable").unwrap_or(false)
                        } else {
                            existing_attrs.is_some_and(|(w, _, _)| w)
                        };
                        let enumerable = if descriptor.has_named(b"enumerable") {
                            descriptor.flag(b"enumerable").unwrap_or(false)
                        } else {
                            existing_attrs.is_some_and(|(_, e, _)| e)
                        };
                        super::super::class_registry::class_static_set_defined_attrs(
                            target_cid,
                            &name,
                            writable,
                            enumerable,
                            configurable,
                        );
                        return true;
                    }
                }
            }
            return true;
        }

        // Closures are object-like but not ObjectHeader-backed, so descriptor
        // writes have to route through the closure property side tables.
        let target_closure_ptr = if receiver_plain_object {
            None
        } else {
            let value = crate::value::JSValue::from_bits(obj_value.to_bits());
            let raw = if value.is_pointer() {
                value.as_pointer::<u8>() as usize
            } else {
                let bits = obj_value.to_bits();
                if bits != 0 && bits <= 0x0000_FFFF_FFFF_FFFF && bits > 0x10000 {
                    bits as usize
                } else {
                    0
                }
            };
            if raw >= 0x10000 && crate::closure::is_closure_ptr(raw) {
                Some(raw)
            } else {
                None
            }
        };
        if let Some(closure_ptr) = target_closure_ptr {
            if crate::symbol::js_is_symbol(key_value) != 0 {
                return super::define_symbol_property::define_symbol_property(
                    scope, obj_value, obj_value, key_value, descriptor,
                );
            }
            // #6943: `js_string_coerce` on an object key runs a user
            // `toString` / `valueOf`, and allocates the stringified form for
            // every primitive key — either can trigger a GC that **evacuates**
            // live objects. `obj_value` (the receiver), `descriptor`, and
            // the already-dereferenced `closure_ptr` were raw Rust locals
            // across the call — neither GC roots nor shadow slots. A stale
            // receiver rebinds the accessors onto a forwarding stub; a stale
            // `closure_ptr` files the property under a dead address, where the
            // matching read can never find it. Root all three across the
            // coercion and read them back through their handles.
            let obj_handle = scope.root_nanbox_u64(obj_value.to_bits());
            let closure_handle = scope.root_raw_mut_ptr(closure_ptr as *mut u8);
            let key_str = crate::builtins::js_string_coerce(key_value);
            let obj_value = f64::from_bits(obj_handle.get_nanbox_u64());

            let closure_ptr = closure_handle
                .with_mut_ptr::<u8, _>(|closure_handle_ptr| closure_handle_ptr)
                as usize;
            if key_str.is_null() {
                return true;
            }
            let key_rust: Option<String> = {
                let name_ptr =
                    (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                let name_len = (*key_str).byte_len as usize;
                let name_bytes = std::slice::from_raw_parts(name_ptr, name_len);
                std::str::from_utf8(name_bytes).ok().map(|s| s.to_string())
            };
            let Some(key_rust) = key_rust else {
                return true;
            };
            // A generator function declares `prototype`, so a define finds
            // the existing slot with its attributes: an unmaterialized slot
            // is born with the function's bag first (allocates).
            let closure_ptr = if key_rust == "prototype"
                && crate::closure::props::closure_has_generator_body(
                    closure_ptr as *const crate::closure::ClosureHeader,
                )
                && !crate::closure::props::has_store(closure_ptr)
            {
                let _ = crate::object::generator_function_prototype_of(closure_ptr);
                closure_handle.with_mut_ptr::<u8, _>(|closure_handle_ptr| closure_handle_ptr)
                    as usize
            } else {
                closure_ptr
            };

            // Spec retention: redefining an existing own property keeps the
            // attributes the descriptor omits (see the object-path comment).
            // An entry-less `name`/`length` is the intrinsic slot, whose
            // attributes are `{writable: false, enumerable: false,
            // configurable: true}` — what every reader of those keys already
            // reports. Assuming a plain data property here would turn
            // `defineProperty(fn, "name", {value})` into a writable, enumerable key (#10521).
            let existing_attrs: Option<PropertyAttrs> =
                if super::super::has_own_helpers::closure_own_key_present(closure_ptr, &key_rust) {
                    Some(
                        super::super::get_property_attrs(closure_ptr, &key_rust).unwrap_or_else(
                            || {
                                if matches!(key_rust.as_str(), "name" | "length") {
                                    PropertyAttrs::new(false, false, true)
                                } else {
                                    PropertyAttrs::new(true, true, true)
                                }
                            },
                        ),
                    )
                } else {
                    None
                };

            if existing_attrs.is_none()
                && crate::value::js_is_truthy(js_object_is_extensible(obj_value)) == 0
            {
                return false;
            }
            // ValidateAndApplyPropertyDescriptor: a non-configurable existing own
            // property of a function object can only be redefined within the
            // spec-permitted bounds (#2843). The built-in `name`/`length` slots
            // are configurable per spec, so a redefine of those still flows
            // through unguarded. The shared core mirrors the plain-object path.
            if let Some(cur_attrs) = existing_attrs
                && !cur_attrs.configurable()
            {
                let cur_accessor = super::super::get_accessor_descriptor(closure_ptr, &key_rust);
                let cur_value = if cur_accessor.is_none() {
                    crate::closure::closure_get_dynamic_prop(closure_ptr, &key_rust)
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                if !nonconfigurable_redefine_allowed(cur_attrs, cur_accessor, cur_value, descriptor)
                {
                    return false;
                }
            }

            let get_field = descriptor.read_named(b"get");
            let has_get = descriptor.has_named(b"get");
            let has_set = descriptor.has_named(b"set");
            let current_accessor = get_accessor_descriptor(closure_ptr, &key_rust);
            let has_accessor = has_get
                || has_set
                || (current_accessor.is_some()
                    && !descriptor.has_named(b"value")
                    && !descriptor.has_named(b"writable"));

            let prior_get =
                scope.root_nanbox_u64(current_accessor.map(|accessor| accessor.get).unwrap_or(0));
            let prior_set =
                scope.root_nanbox_u64(current_accessor.map(|accessor| accessor.set).unwrap_or(0));
            if has_accessor {
                let get_bits = if !has_get {
                    prior_get.get_nanbox_u64()
                } else if get_field.is_undefined() {
                    0
                } else {
                    crate::closure::clone_closure_rebind_this(get_field.bits(), obj_value)
                };
                let get_bits = scope.root_nanbox_u64(get_bits);
                let set_field = descriptor.read_named(b"set");
                let obj_value = f64::from_bits(obj_handle.get_nanbox_u64());
                let set_bits = if !has_set {
                    prior_set.get_nanbox_u64()
                } else if set_field.is_undefined() {
                    0
                } else {
                    crate::closure::clone_closure_rebind_this(set_field.bits(), obj_value)
                };
                closure_handle.with_mut_ptr::<u8, _>(|closure_handle_ptr| {
                    set_accessor_descriptor(
                        closure_handle_ptr as usize,
                        key_rust.clone(),
                        AccessorDescriptor {
                            get: get_bits.get_nanbox_u64(),
                            set: set_bits,
                        },
                    )
                });
            } else {
                let value_field = descriptor.read_named(b"value");
                clear_accessor_descriptor(closure_ptr, &key_rust);
                if descriptor.has_named(b"value") {
                    crate::closure::closure_define_dynamic_prop(
                        closure_ptr,
                        &key_rust,
                        f64::from_bits(value_field.bits()),
                    );
                } else if current_accessor.is_some() || existing_attrs.is_none() {
                    crate::closure::closure_define_dynamic_prop(
                        closure_ptr,
                        &key_rust,
                        f64::from_bits(crate::value::TAG_UNDEFINED),
                    );
                }
            }

            let read_bool = |name: &[u8]| -> Option<bool> { descriptor.flag(name) };
            let writable = !has_accessor
                && read_bool(b"writable")
                    .unwrap_or_else(|| existing_attrs.map(|a| a.writable()).unwrap_or(false));
            let enumerable = read_bool(b"enumerable")
                .unwrap_or_else(|| existing_attrs.map(|a| a.enumerable()).unwrap_or(false));
            let configurable = read_bool(b"configurable")
                .unwrap_or_else(|| existing_attrs.map(|a| a.configurable()).unwrap_or(false));
            closure_handle.with_mut_ptr::<u8, _>(|closure_handle_ptr| {
                set_property_attrs(
                    closure_handle_ptr as usize,
                    key_rust,
                    PropertyAttrs::new(writable, enumerable, configurable),
                )
            });
            return true;
        }

        if let Some(addr) = (!receiver_plain_object)
            .then(|| crate::typedarray_props::typed_array_addr_from_value(obj_value))
            .flatten()
        {
            // A Symbol key on a TypedArray is an ORDINARY define — store it in
            // the symbol side tables (string-coercing it would file the value
            // under a "Symbol(x)" string name, unreachable via `ta[sym]`),
            // honoring accessor descriptors and recording the attributes
            // (defineProperty defaults absent fields to false, unlike a plain
            // `ta[sym] = v` write). Mirrors the generic symbol-define block.
            if crate::symbol::js_is_symbol(key_value) != 0 {
                return super::define_symbol_property::define_symbol_property(
                    scope, obj_value, obj_value, key_value, descriptor,
                );
            }
            // #6943: same GC-capable coercion as the closure arm above. Here
            // the raw local at risk is `addr` — the TypedArray's heap address,
            // resolved from `obj_value` *before* the coercion and dereferenced
            // as a `TypedArrayHeader` after it.
            let obj_handle = scope.root_nanbox_u64(obj_value.to_bits());
            let addr_handle = scope.root_raw_mut_ptr(addr as *mut u8);
            let key_str = crate::builtins::js_string_coerce(key_value);
            let obj_value = f64::from_bits(obj_handle.get_nanbox_u64());

            let addr =
                addr_handle.with_mut_ptr::<u8, _>(|addr_handle_ptr| addr_handle_ptr) as usize;
            if key_str.is_null() {
                return true;
            }
            let key_rust: Option<String> = {
                let name_ptr =
                    (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                let name_len = (*key_str).byte_len as usize;
                let name_bytes = std::slice::from_raw_parts(name_ptr, name_len);
                std::str::from_utf8(name_bytes).ok().map(|s| s.to_string())
            };
            if let Some(ref key_name) = key_rust {
                return crate::typedarray_props::typed_array_define_own_property(
                    obj_value,
                    addr as *mut crate::typedarray_hook_slots::TypedArrayHeader,
                    key_str,
                    key_name,
                    descriptor,
                );
            }
            return true;
        }

        let obj = extract_obj_ptr(obj_value);
        if obj.is_null() {
            return true;
        }
        // #1250: when the key is a Symbol, route into the symbol side
        // table (`SYMBOL_PROPERTIES`) the same way `obj[sym] = value`
        // does. Without this, `Object.defineProperty(obj, sym, ...)`
        // would drop the symbol and try to coerce it to a string,
        // which is exactly the failure mode reported for
        // `Object.defineProperty(obj, inspect.custom, …)`.
        if crate::symbol::js_is_symbol(key_value) != 0 {
            return super::define_symbol_property::define_symbol_property(
                scope, obj_value, obj_value, key_value, descriptor,
            );
        }
        // Keep receiver and coerced key rooted across shape growth, array
        // conversion, accessor rebinding and stores. Descriptor fields remain
        // rooted in the caller's immutable view. Reload addresses after each
        // allocating operation before using receiver-owned metadata.
        let obj_handle = scope.root_raw_mut_ptr(obj);
        let (key_str, mut obj) = obj_handle
            .across_mut::<ObjectHeader, _>(|| crate::builtins::js_string_coerce(key_value));
        let mut obj_value = f64::from_bits(obj_value_handle.get_nanbox_u64());

        let mut key_value = key_handle.get_nanbox_f64();
        if key_str.is_null() {
            return true;
        }
        let key_str_handle = scope.root_string_ptr(key_str);
        let mut key_str = key_str;
        // Run `$call` — which may allocate, and therefore may MOVE any of the
        // receiver and key above — then rebind all five from their roots. Never bind
        // the pre-call address to anything that outlives the call.
        macro_rules! across {
            ($call:expr_2021) => {{
                let ((result, refreshed_obj), refreshed_key) = key_str_handle
                    .across_mut::<crate::StringHeader, _>(|| {
                        obj_handle.across_mut::<ObjectHeader, _>(|| $call)
                    });
                obj = refreshed_obj;
                key_str = refreshed_key;
                obj_value = f64::from_bits(obj_value_handle.get_nanbox_u64());

                key_value = key_handle.get_nanbox_f64();
                result
            }};
        }
        // The key's bytes for the attribute lookups; `None` for the `str` form
        // when the name has a lone surrogate. Both are on the Rust heap, so
        // they can safely be read after any of the calls below.
        let key_bytes: Vec<u8> = {
            let name_ptr = (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
            let name_len = (*key_str).byte_len as usize;
            std::slice::from_raw_parts(name_ptr, name_len).to_vec()
        };
        let key_name = std::str::from_utf8(&key_bytes).ok();
        if !receiver_plain_object
            && crate::typedarray_hook_slots::lookup_typed_array_kind(obj as usize).is_some()
        {
            if let Some(key_name) = key_name {
                return crate::typedarray_props::typed_array_define_own_property(
                    obj_value,
                    obj as *mut crate::typedarray_hook_slots::TypedArrayHeader,
                    key_str,
                    key_name,
                    descriptor,
                );
            }
            return true;
        }
        let array_outcome = if receiver_plain_object {
            None
        } else {
            across!(super::super::define_array_property(
                obj, obj_value, key_str, key_name, descriptor,
            ))
        };
        if let Some(ok) = array_outcome {
            return ok;
        }
        // A namespace's fixed member: its module's table, not a stored key, is the
        // current property. A compatible definition can change only a writable one.
        if let Some((attrs, is_accessor)) = super::super::nm_namespace_hooks::nm_fixed_attrs(
            obj,
            f64::from_bits(crate::value::JSValue::string_ptr(key_str).bits()),
        ) {
            if is_accessor && (descriptor.has(DESC_VALUE) || descriptor.has(DESC_WRITABLE)) {
                return false;
            }
            let current = across!(js_object_get_field_by_name(obj, key_str));
            let allowed = across!(nonconfigurable_redefine_allowed(
                attrs,
                None,
                f64::from_bits(current.bits()),
                descriptor,
            ));
            if !allowed || !attrs.writable() {
                return allowed;
            }
        }
        // #2843: validate frozen / sealed / non-extensible invariants BEFORE
        // any mutation, so a rejected definition leaves the object untouched.
        if !across!(enforce_define_property_invariants(
            obj, key_str, &key_bytes, descriptor,
        )) {
            return false;
        }
        // A compatible definition of an immutable virtual index is a no-op.
        // The invariant check above has already rejected every actual change.
        if super::super::string_wrapper::has_index_key(obj as usize, key_str) {
            return true;
        }
        // Extract descriptor object

        // Spec (OrdinaryDefineOwnProperty / ValidateAndApplyPropertyDescriptor):
        // when the property ALREADY EXISTS as an own property, attribute fields
        // the descriptor omits must RETAIN the property's current values — they do
        // NOT reset to the new-property `false` default. Capture the current
        // attributes before any mutation below. `None` ⇒ the key is new, so the
        // historical all-`false` (writable defaults to `has_accessor`) applies.
        let existing_attrs: Option<PropertyAttrs> = {
            // #6743: wide objects answer own-key presence via the O(1) sidecar
            // (repeated defines were O(N²) through this check); narrow or
            // non-indexable receivers keep the general path.
            let indexed = own_key_present_via_index(obj, key_str);
            let present = match indexed {
                Some(present) => present,
                None => across!(super::super::obj_value_has_own_key(obj_value, key_value)),
            };
            if present {
                Some(
                    super::super::get_property_attrs_bytes(obj as usize, &key_bytes)
                        .unwrap_or_else(|| PropertyAttrs::new(true, true, true)),
                )
            } else {
                None
            }
        };

        // Detect accessor descriptor (has `get` and/or `set`) vs. data
        // descriptor (has `value`/`writable`) by `ToPropertyDescriptor` field
        // PRESENCE (HasProperty — own OR inherited) on the descriptor object,
        // not by `is_undefined`: `{ get: undefined }` is an explicit (present)
        // accessor field, and an *inherited* `value`/`get` counts as present.
        //
        // The two field VALUES are rooted: `ensure_key_in_keys_array` and the
        // first `clone_closure_rebind_this` both run before the second is read.
        let get_field_slot = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
        let set_field_slot = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
        get_field_slot.set_nanbox_u64(descriptor.read(DESC_GET).bits());
        set_field_slot.set_nanbox_u64(descriptor.read(DESC_SET).bits());
        let (desc_has_get, desc_has_set) = (descriptor.has(DESC_GET), descriptor.has(DESC_SET));
        let has_accessor = desc_has_get || desc_has_set;

        // The existing accessor (if the property is currently an accessor) —
        // used to retain `get`/`set` fields the redefining descriptor omits.
        // Its two words are closure POINTERS that are written back into the
        // (GC-scanned) accessor table below, past `ensure_key_in_keys_array` and
        // two closure clones, so they are rooted rather than copied.
        let existing_accessor: Option<AccessorDescriptor> =
            super::super::get_accessor_descriptor_bytes(obj as usize, &key_bytes);
        let had_existing_accessor = existing_accessor.is_some();
        let prior_get_slot = scope.root_nanbox_u64(existing_accessor.map(|a| a.get).unwrap_or(0));
        let prior_set_slot = scope.root_nanbox_u64(existing_accessor.map(|a| a.set).unwrap_or(0));

        let is_namespace = (*obj).class_id == NATIVE_MODULE_CLASS_ID;
        let member_key = f64::from_bits(crate::value::JSValue::string_ptr(key_str).bits());
        // An accessor that the module's table describes and no slot holds.
        let is_table_accessor = is_namespace
            && !had_existing_accessor
            && super::super::nm_namespace_hooks::nm_is_fs_accessor(obj, member_key);
        let becomes_data =
            !has_accessor && (descriptor.has(DESC_VALUE) || descriptor.has(DESC_WRITABLE));
        if is_namespace {
            super::super::nm_namespace_hooks::nm_note_defined(obj, member_key);
        }
        if is_namespace && becomes_data {
            super::super::nm_namespace_hooks::nm_replace_fs_accessor(obj, member_key);
        }

        if has_accessor {
            // A new key of a builtin module is present once the module's table
            // has it. Reads ask for the accessor first.
            if is_namespace && existing_attrs.is_none() {
                across!(store_namespace_member(
                    obj,
                    key_str,
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                ));
            }
            // Store the accessor closures in the side table. Ensure the key is present
            // in the object's keys_array so lookups (hasOwn, getOwnPropertyDescriptor,
            // keys) can see it.
            across!(ensure_key_in_keys_array(obj, key_str));
            // Issue #450: spec says the getter/setter runs with `this === obj`
            // (the property access target). The user's descriptor literal
            // `{ get() {...}, set() {...} }` was lowered with `captures_this: true`
            // and had its reserved `this` slot patched to point to the *descriptor*
            // object at construction time — that's what every other object-literal
            // method does. Clone the closure once at defineProperty time and
            // rebind `this` to `obj`, so every subsequent get/set call sees the
            // correct receiver. Closures without CAPTURES_THIS_FLAG (e.g. arrow-form
            // `get: () => this._backing` written as a field rather than a method
            // shorthand) pass through unchanged.
            //
            // Spec retention (ValidateAndApplyPropertyDescriptor): redefining
            // an existing accessor with a descriptor that omits `get` (or
            // `set`) keeps the current accessor's `get` (or `set`). When the
            // current property is a data property being converted to an
            // accessor, omitted fields default to `undefined` (0).
            let get_out_slot = scope.root_nanbox_u64(0);
            if desc_has_get {
                let get_field = get_field_slot.get_nanbox_u64();
                if crate::value::JSValue::from_bits(get_field).is_undefined() {
                    get_out_slot.set_nanbox_u64(0);
                } else {
                    // `recv_box` is derived from the CURRENT receiver, one
                    // statement before the clone that can move it.
                    let recv_box = crate::value::js_nanbox_pointer(obj as i64);
                    let cloned = across!(crate::closure::clone_closure_rebind_this(
                        get_field, recv_box
                    ));
                    get_out_slot.set_nanbox_u64(cloned);
                }
            } else {
                get_out_slot.set_nanbox_u64(prior_get_slot.get_nanbox_u64());
            }
            let set_out_slot = scope.root_nanbox_u64(0);
            if desc_has_set {
                let set_field = set_field_slot.get_nanbox_u64();
                if crate::value::JSValue::from_bits(set_field).is_undefined() {
                    set_out_slot.set_nanbox_u64(0);
                } else {
                    let recv_box = crate::value::js_nanbox_pointer(obj as i64);
                    let cloned = across!(crate::closure::clone_closure_rebind_this(
                        set_field, recv_box
                    ));
                    set_out_slot.set_nanbox_u64(cloned);
                }
            } else {
                set_out_slot.set_nanbox_u64(prior_set_slot.get_nanbox_u64());
            }
            super::super::set_accessor_descriptor_bytes(
                obj as usize,
                &key_bytes,
                AccessorDescriptor {
                    get: get_out_slot.get_nanbox_u64(),
                    set: set_out_slot.get_nanbox_u64(),
                },
            );
        } else {
            // Either a data descriptor (`value`/`writable` present) or a generic
            // descriptor (only `enumerable`/`configurable`). Detect by own-field
            // presence so `{ value: undefined }` (present) stores `undefined`,
            // while a generic descriptor on an existing accessor leaves it intact.
            let (desc_has_value, desc_has_writable) =
                (descriptor.has(DESC_VALUE), descriptor.has(DESC_WRITABLE));
            // A member of a builtin module has its value in the module's table,
            // not in a slot: a descriptor without `value` keeps that value, and
            // gives a new key `undefined`.
            let value_slot = scope.root_nanbox_u64(descriptor.read(DESC_VALUE).bits());
            let fills_member = is_namespace && !desc_has_value && !had_existing_accessor;
            let keeps_value = existing_attrs.is_some() && !(is_table_accessor && becomes_data);
            if fills_member && keeps_value {
                let current = across!(js_object_get_field_by_name(obj, key_str));
                value_slot.set_nanbox_u64(current.bits());
            }
            let stores_value = desc_has_value || fills_member;
            let is_data = desc_has_writable || stores_value;

            if is_data {
                // Converting to / redefining as a data property. Clear any
                // existing accessor for this key so the write doesn't fire the
                // setter, and clear any stale per-key descriptor so a prior
                // `writable: false` doesn't reject the forced store below. The
                // final attributes are (re)applied a few lines down.
                super::super::clear_accessor_descriptor_bytes(obj as usize, &key_bytes);
                super::super::clear_property_attrs_bytes(obj as usize, &key_bytes);
                // Ensure the key exists; store the (possibly `undefined`) value
                // via `[[DefineOwnProperty]]`, bypassing the `[[Set]]` writability
                // / frozen guard (invariants already enforced above). When
                // `value` is omitted (a `{ writable: ... }`-only descriptor on a
                // brand-new property) the value defaults to `undefined`.
                if stores_value {
                    across!(define_property_force_store_value(
                        obj,
                        key_str,
                        value_slot.get_nanbox_f64(),
                    ));
                    if is_namespace {
                        across!(store_namespace_member(
                            obj,
                            key_str,
                            value_slot.get_nanbox_f64(),
                        ));
                    }
                } else if had_existing_accessor {
                    // Accessor → data with no `value`: the value becomes the
                    // data default `undefined`.
                    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
                    across!(define_property_force_store_value(obj, key_str, undefined));
                    if is_namespace {
                        across!(store_namespace_member(obj, key_str, undefined));
                    }
                } else {
                    across!(ensure_key_in_keys_array(obj, key_str));
                }
            } else {
                // Generic descriptor: no value/writable/get/set. It only adjusts
                // enumerable/configurable and never converts the property kind.
                // Leave any existing accessor / data value untouched; just make
                // sure the key is present (for a brand-new generic define).
                across!(ensure_key_in_keys_array(obj, key_str));
            }
        }

        // Omitted attributes default to the EXISTING property's value when
        // redefining (spec retention, see `existing_attrs` above), else to
        // `false` for a new property. Accessor descriptors don't carry
        // `writable`; for a brand-new accessor we leave it `true` (via
        // `has_accessor`) so data lookups before the accessor override don't
        // reject a legitimate fallthrough write.
        //
        // Accessor → data conversion: the current property has no
        // [[Writable]], so an omitted `writable` defaults to FALSE (the
        // retained-attrs rule doesn't apply across the kind switch).
        let accessor_to_data = (had_existing_accessor || is_table_accessor) && becomes_data;
        let writable_flag = descriptor.flag(b"writable");
        let enumerable_flag = descriptor.flag(b"enumerable");
        let configurable_flag = descriptor.flag(b"configurable");
        let writable = writable_flag.unwrap_or_else(|| {
            if accessor_to_data {
                false
            } else {
                existing_attrs.map(|a| a.writable()).unwrap_or(has_accessor)
            }
        });
        let enumerable = enumerable_flag
            .unwrap_or_else(|| existing_attrs.map(|a| a.enumerable()).unwrap_or(false));
        let configurable = configurable_flag
            .unwrap_or_else(|| existing_attrs.map(|a| a.configurable()).unwrap_or(false));

        super::super::set_property_attrs_bytes(
            obj as usize,
            &key_bytes,
            PropertyAttrs::new(writable, enumerable, configurable),
        );
        super::super::arguments_object_after_define(obj, key_str, descriptor);
        true
    }
}

/// Stores a defined value where an assignment to the namespace stores it: every
/// reader of a namespace asks for stored members there.
unsafe fn store_namespace_member(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    if let Some(ops) = super::super::nm_namespace_ops() {
        (ops.field_set_override)(obj, key, value);
    }
}

/// Reports a DefineOwnProperty of the key on the receiver to the built-in lock.
unsafe fn note_definition_target(obj_value: f64, key_value: f64) {
    let jv = crate::value::JSValue::from_bits(obj_value.to_bits());
    if !jv.is_pointer() {
        return;
    }
    let addr = jv.as_pointer::<u8>() as usize;
    // Only a string key is read as text: `js_get_string_pointer_unified`
    // hands back any pointer-tagged value's address, and a symbol read as a
    // `StringHeader` is a read of the wrong allocation.
    let key = crate::value::JSValue::from_bits(key_value.to_bits());
    let sp = if key.is_string() || key.is_short_string() {
        crate::value::js_get_string_pointer_unified(key_value) as *const crate::StringHeader
    } else {
        std::ptr::null()
    };
    let bytes = if sp.is_null() {
        None
    } else {
        super::super::has_own_helpers::str_from_string_header(sp)
    };
    let key = match bytes {
        Some(name) => crate::object::builtin_proto::Key::Bytes(name.as_bytes()),
        None => crate::object::builtin_proto::Key::Value(key_value),
    };
    crate::object::builtin_proto::note_write_addr(
        addr,
        crate::object::builtin_proto::Mutation::Redefine(key),
        "defineProperty",
    );
}
