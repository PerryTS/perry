//! Shared ordinary property operations. Proxy dispatch uses installer slots.
use super::*;

pub(crate) fn array_from_args(args: &[f64]) -> f64 {
    let arr = crate::array::js_array_alloc(0);
    let mut a = arr;
    for &arg in args {
        a = crate::array::js_array_push_f64(a, arg);
    }
    f64::from_bits(POINTER_TAG | ((a as u64) & POINTER_MASK))
}

/// Node reports the offending value: `1 is not a constructor`, and a Proxy by
/// its target, without running a trap.
#[cold]
fn throw_not_a_constructor(mut value: f64) -> f64 {
    while lookup(value).is_some() {
        value = crate::proxy_hooks::proxy_target(value);
    }
    throw_type_error(&format!(
        "{} is not a constructor",
        value_display_string(value)
    ))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_construct(target: f64, args_like: f64, new_target: f64) -> f64 {
    if !is_constructor_function(target) {
        return throw_not_a_constructor(target);
    }
    let nt = if new_target.to_bits() == TAG_UNDEFINED {
        target
    } else {
        new_target
    };
    if !is_constructor_function(nt) {
        return throw_not_a_constructor(nt);
    }
    let args = create_list_from_array_like(args_like);
    if lookup(target).is_some() {
        let args_array = array_from_args(&args);
        return proxy_construct(target, args_array, nt);
    }
    let (ptr, n) = if args.is_empty() {
        (std::ptr::null::<f64>(), 0usize)
    } else {
        (args.as_ptr(), args.len())
    };
    unsafe { crate::object::js_new_function_construct_with_new_target(target, ptr, n, nt) }
}

/// `Reflect.ownKeys(target)` (#2763) — returns string own-property names
/// followed by own symbol keys (Node order: integer-index then insertion-order
/// string keys, then symbols). Throws `TypeError` for a non-object target.
///
/// For a proxy, dispatches the `ownKeys` trap (with type/duplicate/invariant
/// validation) via [`proxy_own_keys`].
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_own_keys(target: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_objects::own_keys(target, 0) {
        return value;
    }

    if lookup(target).is_some() {
        return proxy_own_keys(target);
    }
    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("ownKeys");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    // String own names (this fn already throws for null/undefined; we've
    // validated above for the other primitives).
    let keys = scope.root_nanbox_f64(crate::object::js_object_get_own_property_names(
        target.get_nanbox_f64(),
    ));
    if keys.get_nanbox_u64() & POINTER_MASK == 0 {
        return keys.get_nanbox_f64();
    }
    // Append own symbol keys (#2763).
    let symbols =
        unsafe { crate::symbol::js_object_get_own_property_symbols(target.get_nanbox_f64()) };
    if symbols == 0 {
        return keys.get_nanbox_f64();
    }
    let symbols = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(symbols));
    let array = |handle: &crate::gc::RuntimeHandle<'_>| {
        crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64())
            as *mut crate::array::ArrayHeader
    };
    for i in 0..crate::array::js_array_length(array(&symbols)) {
        let symbol = crate::array::js_array_get(array(&symbols), i);
        let grown = crate::array::js_array_push_f64(array(&keys), f64::from_bits(symbol.bits()));
        keys.set_nanbox_f64(crate::value::js_nanbox_pointer(grown as i64));
    }
    keys.get_nanbox_f64()
}

/// `Reflect.apply(fn, thisArg, argumentsList)` (#2767).
///
/// - throws `TypeError` for a non-callable target,
/// - implements `CreateListFromArrayLike(argumentsList)` (throws for a
///   non-object `argumentsList`, reads `0..length` from any array-like),
/// - binds `thisArg` for the call.
///
/// Proxy targets still dispatch to `proxy_apply` (which forwards the
/// already-constructed `args_array`). Proxy `apply` trap result fidelity for
/// an `undefined` trap return is out of scope here — Perry's proxy-apply path
/// keeps a pragmatic fallback (see `proxy_apply`).
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_apply(f: f64, this_arg: f64, args_array: f64) -> f64 {
    // If `f` is a proxy with apply trap, dispatch through it.
    if lookup(f).is_some() {
        return proxy_apply(f, this_arg, args_array);
    }
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return crate::object::global_this::host_reflect_intrinsics::apply_with_native_invocation(
            f, this_arg, args_array,
        );
    }
    // Non-callable target → TypeError (before evaluating argumentsList,
    // matching Node which reports the function check first).
    if !is_callable(f) {
        return throw_type_error("Reflect.apply target is not a function");
    }
    // Building the list allocates (index keys) and can run user getters, so the
    // callee and the receiver are rooted across it (#10532 review).
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = scope.root_nanbox_f64(f);
    let receiver = scope.root_nanbox_f64(this_arg);
    let args = create_list_from_array_like(args_array);
    call_with_this_and_args(callee.get_nanbox_f64(), receiver.get_nanbox_f64(), &args)
}

/// `Call(f, thisArg, argv[0..argc])` for a compiled host-realm call rooted at
/// a global name (`Math.min(a, b)`, `document.createElement(t)`): exactly
/// `js_reflect_apply(f, this_arg, [argv...])` over a fresh dense array, whose
/// `CreateListFromArrayLike` yields the same values, but without building the
/// array. The callee was read before the arguments were evaluated, so the
/// not-callable check still follows them. A Proxy's `apply` trap receives an
/// argument array, so only that path builds one.
///
/// # Safety
/// `argv` must point at `argc` readable values (or be null when `argc` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_native_language_call(
    f: f64,
    this_arg: f64,
    argv: *const f64,
    argc: usize,
) -> f64 {
    let args = if argv.is_null() || argc == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(argv, argc) }
    };
    if lookup(f).is_some() {
        // The trap's argument array allocates: root the callee, the receiver
        // and the arguments across it.
        let scope = crate::gc::RuntimeHandleScope::new();
        let callee = scope.root_nanbox_f64(f);
        let receiver = scope.root_nanbox_f64(this_arg);
        let values = scope.root_nanbox_f64_slice(args);
        let array = crate::array::js_array_alloc(values.len() as u32);
        let mut array = array;
        for value in &values {
            array = crate::array::js_array_push_f64(array, value.get_nanbox_f64());
        }
        let array = f64::from_bits(POINTER_TAG | ((array as u64) & POINTER_MASK));
        return proxy_apply(callee.get_nanbox_f64(), receiver.get_nanbox_f64(), array);
    }
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return crate::object::global_this::host_reflect_intrinsics::call_with_native_invocation(
            f, this_arg, args,
        );
    }
    if !is_callable(f) {
        return throw_type_error("Reflect.apply target is not a function");
    }
    call_with_this_and_args(f, this_arg, args)
}

/// `Reflect.defineProperty(obj, key, descriptor)` — returns `false` when the
/// definition cannot be applied (#2758): defining a *new* property on a
/// non-extensible object, or redefining an existing *non-configurable*
/// property. Successful definitions return `true`. For a proxy target, the
/// coerced `defineProperty` trap result is returned.
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_define_property(obj: f64, key: f64, bag: f64) -> f64 {
    unsafe {
        if !crate::object::object_ops::definition_target_is_object(obj) {
            return reflect_non_object_typeerror("defineProperty");
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        // Public operands can use the admitted legacy raw object ABI. Convert
        // them allocation-free before the collecting ToPropertyKey call.
        let receiver =
            scope.root_nanbox_f64(crate::object::object_ops::normalize_descriptor_operand(obj));
        let bag =
            scope.root_nanbox_f64(crate::object::object_ops::normalize_descriptor_operand(bag));
        let key = scope.root_nanbox_f64(crate::object::js_to_property_key(key));
        let descriptor = crate::object::object_ops::decode_property_descriptor(&scope, &bag);
        // DEC 250: a definition the lock refuses is a failed
        // [[DefineOwnProperty]], reported as `false`, not thrown. Asked after
        // the descriptor's getters ran (they are observable first, 28.1.3).
        if crate::object::builtin_proto::lock_refuses_write(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
        ) {
            return nanbox_bool(false);
        }
        nanbox_bool(crate::object::object_ops::define_own_property_decoded(
            &scope,
            &receiver,
            &key,
            &descriptor,
        ))
    }
}

/// `Reflect.getPrototypeOf(obj)` — shares the actual prototype lookup with
/// `Object.getPrototypeOf` (#2757): returns the object's `[[Prototype]]`,
/// including `null` for null-prototype objects, not the object itself.
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_get_prototype_of(obj: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::operation(
        obj,
        0,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    ) {
        return value;
    }

    // Reflect.getPrototypeOf on a non-object target must throw TypeError (spec
    // step 1). Note `Object.getPrototypeOf` is more lenient (ToObject-coerces
    // primitives), so guard here before delegating. Proxies have a registered
    // entry and are objects, so they pass this check and dispatch below.
    if lookup(obj).is_some() {
        return proxy_get_prototype_of_impl(obj);
    }
    if !reflect_value_is_object(obj) {
        return reflect_non_object_typeerror("getPrototypeOf");
    }
    crate::object::js_object_get_prototype_of(obj)
}

/// `Reflect.isExtensible(target)` — throws a `TypeError` for non-object targets
/// (#2762), otherwise returns the boolean extensibility of the target. For a
/// proxy, dispatches to the `isExtensible` trap when present.
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_is_extensible(target: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::operation(
        target,
        2,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    ) {
        return value;
    }

    if lookup(target).is_some() {
        return proxy_is_extensible(target);
    }
    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("isExtensible");
    }
    crate::object::js_object_is_extensible(target)
}

/// `Reflect.preventExtensions(target)` — throws a `TypeError` for non-object
/// targets (#2762) and returns a boolean (`true` on success), unlike
/// `Object.preventExtensions` which returns the object. For a proxy, dispatches
/// to the `preventExtensions` trap when present and returns its coerced result.
#[unsafe(no_mangle)]
pub extern "C" fn js_reflect_prevent_extensions(target: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::operation(
        target,
        3,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    ) {
        return value;
    }

    if lookup(target).is_some() {
        return proxy_prevent_extensions(target);
    }
    if !reflect_value_is_object(target) {
        return reflect_non_object_typeerror("preventExtensions");
    }
    crate::object::js_object_prevent_extensions(target);
    nanbox_bool(true)
}
