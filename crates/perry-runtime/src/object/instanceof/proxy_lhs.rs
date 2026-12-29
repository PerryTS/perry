//! A Proxy on the left of `instanceof`: OrdinaryHasInstance (ECMA-262 7.3.21)
//! step 6 starts at the Proxy's [[GetPrototypeOf]], so its trap answers and a
//! revoked Proxy throws. Without a trap the target answers, and the target's
//! own dispatch knows the values whose prototype is not materialized.
use super::dynamic_dispatch::{is_program_function, owns_data_prototype};
use super::*;
use crate::proxy_hooks::{
    ProxyPrototype, proxy_is_proxy, proxy_is_revoked, proxy_prototype_step,
    proxy_untrapped_prototype_target,
};

/// `proxy instanceof constructor` for a callable that is neither a Proxy nor a
/// bound function, once none of its `@@hasInstance` hooks is left to ask.
#[cold]
#[inline(never)]
pub(super) fn constructor_has_instance(mut proxy: f64, constructor: f64) -> f64 {
    // Nothing runs or allocates here, so the order of the steps cannot show. A
    // getter for `prototype` can revoke a Proxy or give it a trap.
    if owns_data_prototype(constructor) {
        while let Some(target) = proxy_untrapped_prototype_target(proxy) {
            proxy = target;
        }
        if proxy_is_proxy(proxy) == 0 {
            return ordinary_dispatch(proxy, constructor);
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let proxy = scope.root_nanbox_f64(proxy);
    let value = scope.root_nanbox_f64(proxy.get_nanbox_f64());
    let constructor = scope.root_nanbox_f64(constructor);
    if is_builtin(constructor.get_nanbox_f64(), "console", "Console") {
        // Node's hook reads a private symbol: no trap runs, and only a revoked
        // Proxy throws.
        let mut layer = proxy.get_nanbox_f64();
        while proxy_is_proxy(layer) != 0 {
            if proxy_is_revoked(layer) != 0 {
                proxy_prototype_step(layer);
            }
            layer = crate::proxy_hooks::proxy_target(layer);
        }
        return ordinary_dispatch(layer, constructor.get_nanbox_f64());
    }
    // Steps 4-5 come before the Proxy is asked.
    let target = read_constructor_prototype(&scope, &constructor);
    // The prototype of a function of the program can change under the traps
    // below, or be a getter: the one read above decides.
    let of_program = is_program_function(constructor.get_nanbox_f64());
    if proto_identity_addr(target.get_nanbox_f64()) == 0 {
        // A native constructor may know its instances by brand alone; every
        // other one throws here.
        let innermost = proxied_value(value.get_nanbox_f64());
        let undefined = crate::JSValue::from_bits(target.get_nanbox_f64().to_bits()).is_undefined();
        if of_program || !undefined || is_primitive_operand(innermost) {
            throw_non_object_prototype(target.get_nanbox_f64());
        }
        return ordinary_dispatch(innermost, constructor.get_nanbox_f64());
    }
    // Taken before a trap runs: a trap can revoke its Proxy.
    let innermost = scope.root_nanbox_f64(proxied_value(proxy.get_nanbox_f64()));
    while proxy_is_proxy(value.get_nanbox_f64()) != 0 {
        match proxy_prototype_step(value.get_nanbox_f64()) {
            ProxyPrototype::OfTarget(next) => value.set_nanbox_f64(next),
            ProxyPrototype::Trapped(link) => {
                value.set_nanbox_f64(link);
                let null = crate::JSValue::from_bits(link.to_bits()).is_null();
                if !null
                    && (proto_identity_addr(link) == proto_identity_addr(target.get_nanbox_f64())
                        || prototype_chain_has(&value, &target))
                {
                    return f64::from_bits(crate::value::TAG_TRUE);
                }
                if !of_program
                    && (is_builtin(constructor.get_nanbox_f64(), "stream", "Writable")
                        || (!null && is_prototype_of(&value, &innermost) && !reaches_proxy(&value)))
                {
                    return ordinary_dispatch(
                        innermost.get_nanbox_f64(),
                        constructor.get_nanbox_f64(),
                    );
                }
                return f64::from_bits(crate::value::TAG_FALSE);
            }
        }
    }
    if of_program {
        return f64::from_bits(if prototype_chain_has(&value, &target) {
            crate::value::TAG_TRUE
        } else {
            crate::value::TAG_FALSE
        });
    }
    ordinary_dispatch(value.get_nanbox_f64(), constructor.get_nanbox_f64())
}

/// Whether `link` is the prototype of `object`, which is no Proxy. The target's
/// own dispatch then answers for the Proxy too: it knows the native values that
/// are not linked to their constructor's `prototype`.
fn is_prototype_of(
    link: &crate::gc::RuntimeHandle<'_>,
    object: &crate::gc::RuntimeHandle<'_>,
) -> bool {
    let actual = js_object_get_prototype_of(object.get_nanbox_f64());
    proto_identity_addr(actual) == proto_identity_addr(link.get_nanbox_f64())
}

/// Whether `link` is a Proxy or has one on its prototype chain. The walk above
/// has asked it, and the target's dispatch would ask it again. Runs no trap.
fn reaches_proxy(link: &crate::gc::RuntimeHandle<'_>) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let link = scope.root_nanbox_f64(link.get_nanbox_f64());
    for _ in 0..100_000 {
        if proxy_is_proxy(link.get_nanbox_f64()) != 0 {
            return true;
        }
        let next = js_object_get_prototype_of(link.get_nanbox_f64());
        let addr = proto_identity_addr(next);
        // Some native values answer themselves.
        if addr == 0 || addr == proto_identity_addr(link.get_nanbox_f64()) {
            return false;
        }
        link.set_nanbox_f64(next);
    }
    false
}

/// Whether `constructor` is this one of a builtin module. `Writable` and
/// `Console` have an `@@hasInstance` of their own in Node that accepts an
/// instance whatever its prototype is; `Writable` asks for the prototype first.
fn is_builtin(constructor: f64, module: &str, name: &str) -> bool {
    unsafe { bound_native_callable_module_and_method(constructor) }
        .is_some_and(|(of, method)| of == module && method == name)
}

/// [`constructor_has_instance`] for a caller that may have only a class id.
/// `Err` is the innermost target, for an id whose constructor has no global
/// name: its brand answers.
#[cold]
#[inline(never)]
pub(super) fn class_id_has_instance(
    proxy: f64,
    class_id: u32,
    constructor: Option<f64>,
    binding: Option<&'static str>,
) -> Result<f64, f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(proxy);
    let constructor = constructor
        .or_else(|| super::static_dispatch::global_binding_read(binding))
        .unwrap_or_else(|| {
            if is_class_id_registered(class_id) {
                super::class_constructor_ref_value(class_id)
            } else {
                global_name(class_id).map_or(
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                    crate::object::builtin_constructor_value,
                )
            }
        });
    let value = value.get_nanbox_f64();
    if value_is_callable(constructor) && proxy_is_proxy(constructor) == 0 {
        return Ok(constructor_has_instance(value, constructor));
    }
    Err(proxied_value(value))
}

/// The value inside a Proxy, or inside the Proxies around it.
fn proxied_value(mut value: f64) -> f64 {
    while proxy_is_proxy(value) != 0 {
        value = crate::proxy_hooks::proxy_target(value);
    }
    value
}

/// The global constructor of a class id for which a static site passes no
/// binding.
fn global_name(class_id: u32) -> Option<&'static str> {
    [
        "Array", "WeakMap", "WeakSet", "DataView", "Number", "String", "Boolean", "Blob", "File",
        "Response", "Request", "Headers",
    ]
    .into_iter()
    .find(|name| global_builtin_constructor_class_id(name) == class_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_static_site_asks_the_proxy() {
        const MAP: u32 = 0xFFFF_0022;
        const ARRAY: u32 = 0xFFFF_0024;
        let scope = crate::gc::RuntimeHandleScope::new();
        let null = f64::from_bits(crate::value::TAG_NULL);
        let handler = scope.root_nanbox_f64(js_object_create(null));
        let array = crate::value::js_nanbox_pointer(crate::array::js_array_alloc(0) as i64);
        let array = scope.root_nanbox_f64(array);
        let proxy = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
            array.get_nanbox_f64(),
            handler.get_nanbox_f64(),
        ));
        let is = |id| js_instanceof(proxy.get_nanbox_f64(), id).to_bits() == crate::value::TAG_TRUE;
        assert!(is(ARRAY));
        assert!(!is(MAP));
        crate::proxy_hooks::proxy_revoke(proxy.get_nanbox_f64());
        for id in [ARRAY, MAP] {
            assert!(crate::exception::catch_thrown(|| is(id)).is_err());
        }
    }
}
