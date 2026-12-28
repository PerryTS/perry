//! Proxy [[Get]] carries the original Receiver through traps and target hops.
use super::*;

/// `proxy[key]` uses the proxy itself as Receiver. Prototype and Reflect reads
/// use the explicit-receiver entry below.
#[unsafe(no_mangle)]
pub extern "C" fn js_proxy_get(proxy_boxed: f64, key: f64) -> f64 {
    proxy_get_with_receiver(proxy_boxed, key, proxy_boxed)
}

#[inline]
pub(crate) fn proxy_get_with_receiver(proxy_boxed: f64, key: f64, receiver: f64) -> f64 {
    proxy_get_with_receiver_impl(proxy_boxed, key, receiver, false)
}

/// A named prototype walk carries a resolution guard into Proxy dispatch.
/// Only its user trap starts a fresh resolution; transparent target forwarding
/// must keep the guard. Ordinary Proxy reads retain their existing work.
#[inline]
pub(crate) fn proxy_get_from_prototype(proxy_boxed: f64, key: f64, receiver: f64) -> f64 {
    proxy_get_with_receiver_impl(proxy_boxed, key, receiver, true)
}

#[inline(never)]
fn proxy_get_with_receiver_impl(
    proxy_boxed: f64,
    key: f64,
    receiver: f64,
    from_prototype: bool,
) -> f64 {
    let _proxy_pin = pin_proxy_for_native_call(proxy_boxed);
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let id = match lookup(proxy_boxed) {
        Some(id) => id,
        None => return f64::from_bits(TAG_UNDEFINED),
    };
    // `[[Get]] ( P, Receiver )` receives an already-computed property key P, but
    // codegen calls this helper with the raw index value for a computed read on
    // a statically-known proxy (`proxy[10]` lowers to
    // `js_proxy_get(proxy, 10.0)`). Apply `ToPropertyKey` so a numeric index is
    // seen by the trap as the canonical string key (`10` -> `"10"`) and the
    // forward-to-target path below stringifies consistently. Symbols and
    // strings pass through unchanged. Without this the get trap received a raw
    // number and key-equality checks (`key === "10"`) silently failed (test262
    // Proxy/get/trap-is-{null,undefined}-target-is-proxy `proxy[10]`). A key
    // that is already a string (the overwhelmingly common `proxy.foo` case) or
    // a symbol is left untouched, so this only pays `ToPropertyKey` for the
    // numeric / object-index forms.
    let (key, symbol_key) = if crate::value::is_string_bits(key.to_bits()) {
        (key, false)
    } else if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        (key, true)
    } else {
        let key = unsafe { crate::object::js_to_property_key(key) };
        (key, unsafe { crate::symbol::js_is_symbol(key) } != 0)
    };
    let (target, handler, revoked) = entry(id)
        .map(|e| (e.target, e.handler, e.revoked))
        .unwrap_or((
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
            false,
        ));
    if revoked {
        return revoked_return();
    }
    // Looking up handler.get can itself run a getter and move the heap.
    let target_h = scope.root_nanbox_f64(target);
    let handler_h = scope.root_nanbox_f64(handler);
    let key_h = scope.root_nanbox_f64(key);
    let trap = handler_trap(handler_h.get_nanbox_f64(), "get");
    if is_callable(trap) {
        let _boundary =
            from_prototype.then(crate::object::prototype_chain::UserCodeResolutionBoundary::enter);
        let result = call_trap(
            handler_h.get_nanbox_f64(),
            trap,
            &[
                target_h.get_nanbox_f64(),
                key_h.get_nanbox_f64(),
                receiver.get_nanbox_f64(),
            ],
        );
        let result_h = scope.root_nanbox_f64(result);
        invariants::enforce_get_invariant(
            target_h.get_nanbox_f64(),
            key_h.get_nanbox_f64(),
            result_h.get_nanbox_f64(),
        );
        return result_h.get_nanbox_f64();
    }
    // No get trap — forward to the target's `[[Get]]`. A proxy target must
    // recurse through proxy dispatch rather than ordinary target dispatch, which would deref
    // the fake pointer.
    let target = target_h.get_nanbox_f64();
    let key = key_h.get_nanbox_f64();
    if lookup(target).is_some() {
        return proxy_get_with_receiver_impl(
            target,
            key,
            receiver.get_nanbox_f64(),
            from_prototype,
        );
    }
    // `p.apply` / `p.call` / `p.bind` VALUE reads on a callable-wrapping
    // proxy resolve to Function.prototype's methods with the PROXY as the
    // receiver — reify a bound method so a later invocation dispatches
    // `js_native_call_method(proxy, "call", …)` and routes through the
    // proxy's [[Call]] (apply trap). Reading off the target instead would
    // bypass the trap. (Test262 proxy-toString reads `.apply` as a value;
    // Function.prototype.toString on the reified method is the
    // NativeFunction form.)
    if crate::object::value_is_callable(target) {
        if let Some(name) = key_to_rust_string(key) {
            let method: Option<&'static [u8]> = match name.as_str() {
                "apply" => Some(b"apply"),
                "call" => Some(b"call"),
                "bind" => Some(b"bind"),
                _ => None,
            };
            if let Some(m) = method {
                // Only when the target has no OWN override of the slot.
                let t_ptr = extract_pointer(target.to_bits()) as usize;
                if !crate::closure::closure_has_own_dynamic_prop(t_ptr, &name) {
                    return unsafe { crate::closure::reify_function_method_value(proxy_boxed, m) };
                }
            }
        }
    }
    // An accessor on the target's chain runs with `this = receiver` (the
    // proxy), as `target.[[Get]](key, receiver)` requires; a builtin getter's
    // brand check then rejects it (`new Proxy(u8, {}).length` throws).
    if receiver.get_nanbox_f64().to_bits() != target_h.get_nanbox_f64().to_bits() {
        if let Some(value) = crate::object::property_ops::reflect::call_getter_with_receiver(
            target_h.get_nanbox_f64(),
            key_h.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
        ) {
            return value;
        }
    }
    // The symbol resolver takes Receiver as an argument (#10481); published,
    // it would still be armed when the getter's body runs.
    if symbol_key {
        return unsafe {
            crate::symbol::js_object_get_symbol_property_with_receiver(
                target_h.get_nanbox_f64(),
                key_h.get_nanbox_f64(),
                receiver.get_nanbox_f64(),
            )
        };
    }
    // Ordinary target getters and further prototype hops must keep Receiver.
    // Clear/restore the override around the operation; getters and Proxy hops
    // consume it before entering user code so nested reads bind independently.
    let previous_override =
        match crate::object::accessor_receiver_override_begin(receiver.get_nanbox_f64()) {
            Some(value) => Some(scope.root_nanbox_f64(value)),
            None => None,
        };
    let result = target_get_property_key(target_h.get_nanbox_f64(), key_h.get_nanbox_f64());
    crate::object::accessor_receiver_override_end(
        previous_override.map(crate::gc::RuntimeHandle::into_nanbox_f64),
    );
    result
}
