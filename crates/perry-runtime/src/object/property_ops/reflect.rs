//! Shared ordinary property operations. Proxy dispatch uses installer slots.
use super::*;

/// `Reflect.get(target, key, receiver)` (#2766).
///
/// - throws `TypeError` for a non-object target,
/// - uses `receiver` as the `this` binding for accessor getters,
/// - dispatches proxy `get` traps with `(target, key, receiver)`.
///
/// `receiver` is the optional third argument; codegen passes `target` when the
/// call site omits it (matching the spec default), and `undefined` is treated
/// as "use target".
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_get(target: f64, key: f64, receiver: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_objects::get_key(target, key, receiver) {
        return value;
    }

    js_reflect_get_impl(target, key, receiver, true)
}

/// Reflect-style lookup for runtime and embedder bindings where `receiver` is
/// already explicit, so an `undefined` receiver must remain undefined instead
/// of defaulting to target.
pub fn js_reflect_get_with_explicit_receiver(target: f64, key: f64, receiver: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_objects::get_key(target, key, receiver) {
        return value;
    }

    js_reflect_get_impl(target, key, receiver, false)
}

pub(crate) fn js_reflect_get_impl(
    target: f64,
    key: f64,
    receiver: f64,
    default_undefined: bool,
) -> f64 {
    reflect_get_key::<false>(target, key, receiver, default_undefined)
}

/// Internal Get with an already-computed key and explicit receiver.
pub(crate) fn canonical_get(target: f64, key: f64, receiver: f64) -> f64 {
    reflect_get_key::<true>(target, key, receiver, false)
}

fn reflect_get_key<const CANONICAL: bool>(
    target: f64,
    key: f64,
    receiver: f64,
    default_undefined: bool,
) -> f64 {
    // A data read has no observable receiver binding or key conversion. The
    // classifier accepts only already-string keys and proves every traversed
    // object ordinary before returning, so no handles are needed on a hit.
    if let Some(value) = if CANONICAL {
        None
    } else {
        unsafe {
            crate::object::native_get::try_data_get(
                crate::value::JSValue::from_bits(target.to_bits()),
                crate::value::JSValue::from_bits(key.to_bits()),
            )
        }
    } {
        return f64::from_bits(value.bits());
    }
    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("get");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_f64(target);
    let key_handle = scope.root_nanbox_f64(key);
    let receiver_handle = scope.root_nanbox_f64(receiver);
    let property_key = if CANONICAL {
        key_handle.get_nanbox_f64()
    } else {
        unsafe { crate::object::js_to_property_key(key_handle.get_nanbox_f64()) }
    };
    let property_key_handle = scope.root_nanbox_f64(property_key);
    let target = target_handle.get_nanbox_f64();
    let property_key = property_key_handle.get_nanbox_f64();
    // Default receiver to target when undefined.
    let receiver = receiver_handle.get_nanbox_f64();
    let recv = if default_undefined && receiver.to_bits() == TAG_UNDEFINED {
        target
    } else {
        receiver
    };
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        if let Some(value) = crate::object::global_this::host_binary_intrinsics::get_property(
            target,
            property_key,
            recv,
        ) {
            return value;
        }
        if let Some(value) = crate::object::global_this::host_collection_intrinsics::get_property(
            target,
            property_key,
            recv,
        ) {
            return value;
        }
        if let Some(value) =
            crate::object::host_date_properties::get_property(target, property_key, recv)
        {
            return value;
        }
        if let Some(value) = crate::object::global_this::host_error_intrinsics::get_property(
            target,
            property_key,
            recv,
        ) {
            return value;
        }
        if crate::promise::js_value_is_promise(target) != 0 {
            if unsafe { crate::symbol::js_is_symbol(property_key) } != 0 {
                return crate::object::global_this::host_promise_intrinsics::symbol_property_with_receiver(
                    target,
                    property_key,
                    recv,
                );
            }
            let text = crate::value::js_get_string_pointer_unified(property_key)
                as *const crate::StringHeader;
            // An expando name is always UTF-8, so a key holding a lone
            // surrogate can only be inherited.
            let Ok(name) = String::from_utf8(crate::string::string_as_bytes(text).to_vec()) else {
                return crate::object::global_this::host_promise_intrinsics::inherited_property(
                    target,
                    property_key,
                    recv,
                );
            };
            return crate::object::global_this::host_promise_intrinsics::property_with_receiver(
                target, &name, recv,
            );
        }
    }
    if lookup(target).is_some() {
        return proxy_get_with_receiver(target, property_key, recv);
    }
    if recv.to_bits() != target.to_bits() {
        if let Some(value) = call_getter_with_receiver(target, property_key, recv) {
            return value;
        }
    }
    let recv = if default_undefined && receiver_handle.get_nanbox_f64().to_bits() == TAG_UNDEFINED {
        target_handle.get_nanbox_f64()
    } else {
        receiver_handle.get_nanbox_f64()
    };
    // #10481: the Symbol resolver invokes every accessor it finds with an
    // explicit receiver, so hand it the one this call was given; an inherited
    // getter must not see the target the lookup started from.
    if unsafe { crate::symbol::js_is_symbol(property_key_handle.get_nanbox_f64()) } != 0 {
        return unsafe {
            crate::symbol::js_object_get_symbol_property_with_receiver(
                target_handle.get_nanbox_f64(),
                property_key_handle.get_nanbox_f64(),
                recv,
            )
        };
    }
    target_get_property_key(
        target_handle.get_nanbox_f64(),
        property_key_handle.get_nanbox_f64(),
    )
}

/// The accessor step of `[[Get]](property_key, receiver)` for a `receiver`
/// that is not `target`: a getter on `target`'s chain runs with
/// `this = receiver`, so a builtin getter's brand check sees it. `None` when
/// the key names no accessor (an own data property shadows inherited ones).
///
/// An object-literal getter captures `this` in a closure slot, so it is
/// cloned with `this` rebound.
pub(crate) fn call_getter_with_receiver(
    target: f64,
    property_key: f64,
    receiver: f64,
) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let getter_bits = if unsafe { crate::symbol::js_is_symbol(property_key) } != 0 {
        unsafe { crate::symbol::reflect_symbol_getter_closure_bits(target, property_key) }
    } else {
        crate::object::reflect_getter_closure_bits(target, property_key)
    }?;
    if getter_bits == 0 {
        // Accessor with no getter -> undefined.
        return Some(f64::from_bits(TAG_UNDEFINED));
    }
    let getter = scope.root_nanbox_f64(f64::from_bits(getter_bits));
    // A host heap calls the getter through its creation realm.
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return Some(unsafe {
            f64::from_bits(
                crate::object::invoke_accessor_getter(
                    getter.get_nanbox_u64(),
                    receiver.get_nanbox_f64(),
                )
                .bits(),
            )
        });
    }
    // A sloppy getter sees a primitive receiver boxed; a strict one sees it raw.
    let receiver = scope.root_nanbox_f64(crate::closure::coerce_call_this(
        getter.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ));
    let rebound = crate::closure::clone_closure_rebind_this(
        getter.get_nanbox_f64().to_bits(),
        receiver.get_nanbox_f64(),
    );
    let closure = closure_from(f64::from_bits(rebound));
    if closure.is_null() {
        return None;
    }
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    // Also pass the receiver as the `this` parameter for free-function
    // getters that read it rather than a slot.
    Some(crate::closure::js_closure_call0(
        closure,
        crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
    ))
}

/// `Reflect.set(target, key, value, receiver?)` - returns the boolean result
/// of the `[[Set]]` operation (#2756): `false` for a non-writable property or
/// a new key on a non-extensible object, and the coerced trap result for a
/// proxy. An absent/`undefined` `receiver` defaults to `target`; a distinct
/// receiver redirects the eventual data write per OrdinarySet (observable for
/// Integer-Indexed exotic targets — test262 internals/Set/*-reflect-set).
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_set(target: f64, key: f64, value: f64, receiver: f64) -> f64 {
    let receiver = if receiver.to_bits() == crate::value::TAG_UNDEFINED {
        target
    } else {
        receiver
    };
    js_reflect_set_with_explicit_receiver(target, key, value, receiver)
}

/// `Reflect.set(target, "__proto__", value, receiver?)` whose key is the
/// literal (DECISIONS 217, `perry_hir::proto_key`): the setter runs as in
/// Node; the guard of a computed key does not apply.
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_set_literal_key(
    target: f64,
    key: f64,
    value: f64,
    receiver: f64,
) -> f64 {
    let receiver = if receiver.to_bits() == crate::value::TAG_UNDEFINED {
        target
    } else {
        receiver
    };
    reflect_set(target, key, value, receiver, false)
}

/// `Reflect.set` for runtime and embedder bindings whose receiver is already
/// explicit: an `undefined` receiver stays undefined.
pub fn js_reflect_set_with_explicit_receiver(
    target: f64,
    key: f64,
    value: f64,
    receiver: f64,
) -> f64 {
    reflect_set(target, key, value, receiver, true)
}

fn reflect_set(target: f64, key: f64, value: f64, receiver: f64, checked: bool) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_mutation::set(target, key, value, receiver) {
        return value;
    }

    #[cfg(perry_contract_checks)]
    crate::contracts::runtime_write(target, key, value, "Reflect.set");
    // Reflect.set on a non-object target must throw TypeError (spec step 1),
    // matching Reflect.has/get/etc. Pre-fix it silently returned false.
    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("set");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_f64(target);
    let key_handle = scope.root_nanbox_f64(key);
    let value_handle = scope.root_nanbox_f64(value);
    let receiver_handle = scope.root_nanbox_f64(receiver);
    let property_key_handle = scope
        .root_nanbox_f64(unsafe { crate::object::js_to_property_key(key_handle.get_nanbox_f64()) });
    let target = target_handle.get_nanbox_f64();
    let property_key = property_key_handle.get_nanbox_f64();
    let value = value_handle.get_nanbox_f64();
    let receiver = receiver_handle.get_nanbox_f64();
    // DECISIONS 217: `Reflect.set` is a [[Set]] with a runtime key.
    if checked {
        crate::proto_key_guard::armed_check(property_key, "Reflect.set with the key \"__proto__\"");
    }
    set_resolved(target, property_key, value, receiver)
}

/// `[[Set]](target, property_key, value, receiver)` for an object `target`
/// and a key that is already a property key (a Symbol or a heap string):
/// the boolean result of the operation, never a throw for a refused write.
/// Only what the operation itself runs (a setter, a proxy trap) can throw.
/// Node-API's stores are this operation (V8 `Object::Set`).
pub(crate) fn set_resolved(target: f64, property_key: f64, value: f64, receiver: f64) -> f64 {
    if lookup(target).is_some() {
        return super::proxy_set_with_receiver(target, property_key, value, receiver);
    }
    // DEC 250: a write the lock refuses is a failed [[Set]], reported, not
    // thrown (the store funnels throw on the same decision).
    if crate::object::builtin_proto::lock_refuses_write(receiver, property_key) {
        return nanbox_bool(false);
    }
    // Two [[Set]]s whose rejection `Reflect.set` reports as `false`: an
    // Array's `length` (ArraySetLength stops at an element that cannot be
    // deleted; a frozen Array or a read-only `length` rejects), and a typed
    // array's `length` / `byteLength` / `byteOffset` / `buffer` (accessors
    // of `%TypedArray%.prototype` with no setter).
    if target.to_bits() == receiver.to_bits() {
        if key_is_length(property_key) {
            if let Some(arr) = array_ptr_from_value(target) {
                return nanbox_bool(crate::array::array_set_length_reflect(arr, value));
            }
        }
        if let Some(addr) = crate::typedarray_props::typed_array_addr_from_value(target) {
            if let Some(name) = key_to_rust_string(property_key) {
                if matches!(
                    name.as_str(),
                    "length" | "byteLength" | "byteOffset" | "buffer"
                ) {
                    return nanbox_bool(unsafe {
                        crate::typedarray_props::typed_array_set_property_by_name(
                            addr, &name, value,
                        )
                    });
                }
            }
        }
    }
    // ES-module namespace imports use the namespace exotic [[Set]] operation:
    // their reflected data descriptors report writable=true, but writes still
    // fail. `node:async_hooks` is materialized through Perry's shared native
    // namespace object, so preserve that otherwise-unusual combination here.
    let target_ptr = extract_pointer(target.to_bits());
    if target_ptr != 0 {
        let obj = target_ptr as *const crate::object::ObjectHeader;
        if crate::value::addr_class::is_plausible_heap_addr(target_ptr as usize)
            && unsafe { (*obj).class_id } == crate::object::NATIVE_MODULE_CLASS_ID
            && unsafe { crate::object::read_native_module_name(obj) }.as_deref()
                == Some("async_hooks")
        {
            return nanbox_bool(false);
        }
    }
    reflect_ordinary_set_with_receiver(target, property_key, value, receiver)
}

/// `Reflect.has(target, key)` (#2764) - `[[HasProperty]]` semantics:
///
/// - throws `TypeError` for a non-object target,
/// - walks the recorded ordinary prototype chain (e.g. `Object.create(proto)`),
/// - dispatches to a proxy `has` trap (with `ToBoolean` coercion).
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_has(target: f64, key: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_mutation::has(target, key) {
        return value;
    }

    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("has");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_f64(target);
    let key_handle = scope.root_nanbox_f64(key);
    let property_key_handle = scope
        .root_nanbox_f64(unsafe { crate::object::js_to_property_key(key_handle.get_nanbox_f64()) });
    let target = target_handle.get_nanbox_f64();
    let property_key = property_key_handle.get_nanbox_f64();
    if lookup(target).is_some() {
        let trap_result = proxy_has(target, property_key);
        // #2764: normalize the trap result with ToBoolean.
        return coerce_trap_bool(trap_result);
    }
    if unsafe { crate::symbol::js_is_symbol(property_key) } != 0
        && unsafe { crate::symbol::js_object_has_own_symbol_property(target, property_key) }
    {
        return nanbox_bool(true);
    }
    // Own + (for class refs / closures) internal lookup.
    let own = crate::object::js_object_has_property(target, property_key);
    if own.to_bits() == TAG_TRUE {
        return own;
    }
    // Private names are never reflectable via `Reflect.has` / `in` through the
    // prototype chain: a `#name`-prefixed string key models a private element
    // (method/accessor) installed on the prototype's internal slot, invisible to
    // ordinary [[HasProperty]]. The own-key probe above already hid it on the
    // instance (`js_object_has_property` gates `#`-hiding on `class_id != 0`),
    // but the inherited field-read below walks the prototype chain and FINDS the
    // private method there, leaking `true` for `Reflect.has(c, '#m')`. Suppress
    // only the inherited probe — a genuine OWN string property literally named
    // `"#x"` (set via `obj["#x"] = …` on a plain object) was already returned
    // above. The real brand check (`#name in obj`) routes through
    // `js_private_brand_check`, not here.
    {
        let kv = crate::value::JSValue::from_bits(property_key.to_bits());
        if kv.is_any_string() {
            let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            if let Some(bytes) = unsafe { crate::string::js_string_key_bytes(kv, &mut sso) } {
                if bytes.first() == Some(&b'#') {
                    return nanbox_bool(false);
                }
            }
        }
    }
    // #2764: `[[HasProperty]]` must also see inherited properties. Perry's
    // `js_object_has_property` only checks own keys, but the ordinary field
    // getter DOES walk the (Object.create / setPrototypeOf-recorded) prototype
    // chain. So probe via a field read: a non-`undefined` result means the
    // property resolves somewhere on the chain. (A genuinely
    // present-but-`undefined` inherited value is indistinguishable here, which
    // matches the own-undefined behavior of `js_object_has_property` and is
    // acceptable for the inherited case.)
    let inherited = target_get_property_key(target, property_key);
    if inherited.to_bits() != TAG_UNDEFINED {
        return nanbox_bool(true);
    }
    nanbox_bool(false)
}

/// `Reflect.deleteProperty(target, key)` - returns the boolean delete result
/// (#2760): `false` for a non-configurable property, and the coerced trap
/// result for a proxy.
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_delete(target: f64, key: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_mutation::delete(target, key) {
        return value;
    }

    // Reflect.deleteProperty on a non-object target must throw TypeError (spec
    // step 1). Pre-fix it silently returned true.
    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("deleteProperty");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_f64(target);
    let key_handle = scope.root_nanbox_f64(key);
    let property_key_handle = scope
        .root_nanbox_f64(unsafe { crate::object::js_to_property_key(key_handle.get_nanbox_f64()) });
    let target = target_handle.get_nanbox_f64();
    let property_key = property_key_handle.get_nanbox_f64();
    if lookup(target).is_some() {
        return proxy_delete(target, property_key);
    }
    // A native namespace's members live in its module tables and the
    // override table, not in its keys.
    if let Some(deleted) = unsafe { crate::object::nm_delete_member(target, property_key) } {
        return nanbox_bool(deleted != 0);
    }
    reflect_ordinary_delete_property_key(target, property_key)
}

pub(crate) fn descriptor_key(name: &[u8]) -> (*const crate::StringHeader, f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key_value = crate::value::js_nanbox_string(key as i64);
    (key, key_value)
}

pub(crate) unsafe fn descriptor_field_present(desc: f64, name: &[u8]) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let desc_handle = scope.root_nanbox_f64(desc);
    let (key, key_value) = descriptor_key(name);
    let desc = desc_handle.get_nanbox_f64();
    if lookup(desc).is_some() {
        let key_handle = scope.root_nanbox_f64(key_value);
        return crate::value::js_is_truthy(proxy_has(
            desc_handle.get_nanbox_f64(),
            key_handle.get_nanbox_f64(),
        )) != 0;
    }
    let ptr = extract_pointer(desc.to_bits()) as *mut crate::object::ObjectHeader;
    crate::object::own_key_present(ptr, key)
}

pub(crate) unsafe fn descriptor_field(desc: f64, name: &[u8]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let desc_handle = scope.root_nanbox_f64(desc);
    let (key, key_value) = descriptor_key(name);
    let desc = desc_handle.get_nanbox_f64();
    if lookup(desc).is_some() {
        let key_handle = scope.root_nanbox_f64(key_value);
        return proxy_get(desc_handle.get_nanbox_f64(), key_handle.get_nanbox_f64());
    }
    let ptr = extract_pointer(desc.to_bits()) as *const crate::object::ObjectHeader;
    if ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    f64::from_bits(crate::object::js_object_get_field_by_name(ptr, key).bits())
}

pub(crate) unsafe fn descriptor_bool_field(desc: f64, name: &[u8]) -> Option<bool> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let desc_handle = scope.root_nanbox_f64(desc);
    if !descriptor_field_present(desc_handle.get_nanbox_f64(), name) {
        return None;
    }
    Some(crate::value::js_is_truthy(descriptor_field(desc_handle.get_nanbox_f64(), name)) != 0)
}

/// `Reflect.getOwnPropertyDescriptor(target, key)` — Reflect-specific
/// `[[GetOwnProperty]]` entry point: non-object targets throw, property keys
/// are normalized before dispatch, and proxy traps are observed.
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_get_own_property_descriptor(target: f64, key: f64) -> f64 {
    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("getOwnPropertyDescriptor");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_nanbox_f64(target);
    let key_handle = scope.root_nanbox_f64(key);
    let property_key_handle = scope
        .root_nanbox_f64(unsafe { crate::object::js_to_property_key(key_handle.get_nanbox_f64()) });
    let target = target_handle.get_nanbox_f64();
    let property_key = property_key_handle.get_nanbox_f64();

    if lookup(target).is_some() {
        return proxy_get_own_property_descriptor(&scope, &target_handle, &property_key_handle);
    }
    crate::object::js_object_get_own_property_descriptor(target, property_key)
}
