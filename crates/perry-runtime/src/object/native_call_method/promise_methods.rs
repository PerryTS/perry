//! Method calls on a promise value. The `promise_api` install fills the slot
//! that reaches this module.

use super::*;

pub(crate) type Dispatch = unsafe fn(
    &crate::gc::RuntimeHandleScope,
    &crate::gc::RuntimeHandle,
    &[crate::gc::RuntimeHandle],
    &str,
    *const f64,
    usize,
) -> Option<f64>;

pub(crate) unsafe fn dispatch_promise(
    root_scope: &crate::gc::RuntimeHandleScope,
    object_handle: &crate::gc::RuntimeHandle,
    arg_handles: &[crate::gc::RuntimeHandle],
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
    // #5142: a promise can carry user-attached own expando methods.
    // @tanstack/query-core's `pendingThenable()` stores `resolve`/`reject`
    // closures on the thenable and invokes them as `thenable.resolve(value)`;
    // an own expando function shadows the inherited prototype method, so
    // resolve and call it here before the intrinsic then/catch/finally and the
    // generic "<m> is not a function" fall-through. Only dispatch when the
    // stored value is actually callable — a non-callable expando
    // (`thenable.status()`) falls through to the normal not-a-function path.
    //
    // #5590: this INCLUDES `then`/`catch`/`finally`. A user-assigned own
    // `then` (`p.then = function(){…}`) must shadow the intrinsic — the spec's
    // `Invoke(promise, "then", …)` does a `Get` of the property, which finds
    // the own override. The Promise combinators rely on this: `Promise.all`'s
    // per-element `Invoke(nextPromise, "then", «resolveElement, reject»)` must
    // dispatch to a custom `then` when present (test262 all/race/allSettled/any
    // `invoke-then.js`). A callable own override wins here; a promise without
    // one falls through to the intrinsic then/catch/finally block below.
    if crate::promise::js_value_is_promise(object_handle.get_nanbox_f64()) != 0 {
        #[cfg(feature = "native-host-objects")]
        if crate::gc::host_active() {
            let method = super::global_this::host_promise_intrinsics::property(
                object_handle.get_nanbox_f64(),
                method_name,
            );
            if !crate::promise::spec_combinators::is_callable_value(method) {
                crate::object::object_ops::throw_object_type_error(
                    b"Promise property is not callable",
                );
            }
            let args = refreshed_args();
            return Some(crate::closure::native_call_value_this(
                method,
                crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            ));
        }
        let recv = object_handle.get_nanbox_f64();
        let raw = (recv.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        if let Some(v) = super::exotic_expando::exotic_get_own_property(
            raw,
            super::exotic_expando::ExoticKind::Promise,
            method_name,
            recv,
        ) {
            let cand = (v.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
            if (v.to_bits() & crate::value::TAG_MASK) == crate::value::POINTER_TAG
                && crate::closure::is_closure_ptr(cand)
            {
                let result = crate::closure::native_call_value_this(
                    v,
                    // Re-read: the own-property read above can run a getter.
                    crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                    args_ptr,
                    args_len,
                );
                return Some(result);
            }
        }
    }

    // A method the `class … extends Promise` instance's class declares
    // (`async withResponse() {…}`): the prototype chain answers it, not the
    // intrinsic promise methods below.
    if !matches!(method_name, "then" | "catch" | "finally")
        && crate::promise::js_value_is_promise(object_handle.get_nanbox_f64()) != 0
    {
        if let Some(result) = super::collection_methods::call_inherited_user_method(
            root_scope,
            object_handle.get_nanbox_f64(),
            method_name,
            refreshed_args,
        ) {
            return Some(result);
        }
    }

    // Issue #489 followup: Promise's `then` / `catch` / `finally` are
    // intrinsic — when the dynamic dispatch path lands a `.then(cb)` on
    // a Promise (drizzle's `mysql-proxy/session.js`:
    // `this.client(...).then(({rows}) => rows)` where the static
    // analyzer couldn't prove the receiver is a Promise), route directly
    // to `js_promise_then` / `js_promise_catch` / `js_promise_finally`.
    // Without this, the field-scan + class-id walks below find nothing
    // and return undefined — drizzle's `MySqlRemoteSession.all` then
    // resolves to undefined and downstream `data[0].insertId` accesses
    // silently fail.
    if matches!(method_name, "then" | "catch" | "finally")
        && crate::promise::js_value_is_promise(object_handle.get_nanbox_f64()) != 0
    {
        let promise_val = object_handle.get_nanbox_f64();
        // A `class X extends Promise` override of then/catch/finally is what
        // `x.then(...)` calls, not the intrinsic.
        if let Some(result) = super::collection_methods::call_inherited_user_method(
            root_scope,
            promise_val,
            method_name,
            refreshed_args,
        ) {
            return Some(result);
        }
        let promise_ptr = (promise_val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *mut crate::Promise;
        let promise_handle = root_scope.root_raw_mut_ptr(promise_ptr);

        // Check for own properties that require the spec path:
        //  - own "then": the user replaced the method (spy / non-callable / accessor)
        //  - own "constructor": SpeciesConstructor must read it (then/catch/finally all
        //    chain a new promise through the species constructor)
        let promise_addr = promise_handle.get_raw_mut_ptr::<crate::Promise>() as usize;
        let has_own_then = crate::promise::promise_has_own_property(promise_addr, "then");
        let has_own_ctor = crate::promise::promise_has_own_constructor(promise_addr);

        if has_own_then || has_own_ctor {
            // Spec path: look up the prototype method and call it with the
            // promise value as `this` so the thunk can read it.
            if has_own_then && method_name == "then" {
                // For "then" with own "then": Invoke(promise, "then", args) directly.
                // exotic_get_own_property invokes accessor getters (propagating throws)
                // and returns the data value; is_callable_value checks callability.
                let own_then = unsafe {
                    crate::object::exotic_expando::exotic_get_own_property(
                        promise_addr,
                        crate::object::exotic_expando::ExoticKind::Promise,
                        "then",
                        promise_val,
                    )
                }
                .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
                if !crate::promise::spec_combinators::is_callable_value(own_then) {
                    let msg = b"'then' property on Promise is not callable";
                    let msg_str =
                        crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
                    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
                }
                let args = refreshed_args();
                let result = unsafe {
                    crate::closure::native_call_value_this(
                        own_then,
                        // Re-read: the own `then` read above can run a getter.
                        crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                        args.as_ptr(),
                        args.len(),
                    )
                };
                return Some(result);
            }
            // For "catch"/"finally" with own "then", or "then" with own "constructor":
            // call the prototype thunk with `this` = the promise so it can
            // read the receiver and invoke call_receiver_then / SpeciesConstructor.
            if let Some(proto_method) = crate::promise::promise_proto_method(method_name) {
                let args = refreshed_args();
                let result = unsafe {
                    crate::closure::native_call_value_this(
                        proto_method,
                        crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                        args.as_ptr(),
                        args.len(),
                    )
                };
                return Some(result);
            }
            // Fallthrough to fast path if prototype method lookup fails.
        }

        let args = refreshed_args();
        let arg0_box = if !args.is_empty() {
            args[0]
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        let arg1_box = if args.len() >= 2 {
            args[1]
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        let result = match method_name {
            "then" => crate::promise::js_promise_then(
                promise_handle.get_raw_mut_ptr(),
                crate::promise::then::arg_to_closure(arg0_box),
                crate::promise::then::arg_to_closure(arg1_box),
            ),
            "catch" => crate::promise::js_promise_catch(
                promise_handle.get_raw_mut_ptr(),
                crate::promise::then::arg_to_closure(arg0_box),
            ),
            "finally" => crate::promise::js_promise_finally(
                promise_handle.get_raw_mut_ptr(),
                crate::promise::then::arg_to_closure(arg0_box),
            ),
            _ => unreachable!(),
        };
        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
    }
    None
}
