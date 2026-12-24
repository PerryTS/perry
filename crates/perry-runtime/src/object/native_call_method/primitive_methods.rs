use super::typed_array::*;
use super::*;

/// `C.m(args)` on a class function object (routed by the function-shape arm,
/// which proved the class ShapeId): the class arm of [`dispatch_primitive`]
/// with its own rooting. `None` falls back to the generic tower.
///
/// # Safety
/// `args_ptr` is valid for `args_len` reads (or null with `args_len == 0`).
#[cold]
#[optimize(size)]
#[inline(never)]
pub(crate) unsafe fn class_value_method_call(
    object: f64,
    name: &[u8],
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let method_name = std::str::from_utf8(name).ok()?;
    let root_scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = root_scope.root_nanbox_f64(object);
    // Declared after `root_scope` on purpose: locals drop in reverse order, so the cells are
    // dropped first and their root slots are truncated right after, with no collection in
    // between (a throw truncates them in the landing pad). Do not move it above `root_scope`,
    // shadow it, or drop it early.
    let arg_cells = crate::object::arg_cells::ArgCells::copy(args_ptr, args_len);
    let arg_handles = root_scope.root_arg_cells(arg_cells.cells()).handles();
    let (args_ptr, args_len) = (arg_cells.as_ptr(), arg_cells.len());
    let class_id = crate::object::class_value::class_value_id(object)?;
    // A static getter on the chain is read once, by the tower's one-[[Get]] arm.
    if super::member_get_code(object_handle.get_nanbox_f64(), name).is_some() {
        return None;
    }
    if let Some(r) = class_receiver_arm(
        class_id,
        &root_scope,
        &object_handle,
        &arg_handles,
        object_handle.get_nanbox_f64(),
        method_name,
        name.as_ptr() as *const i8,
        name.len(),
        args_ptr,
        args_len,
    ) {
        return Some(r);
    }
    dispatch_primitive(
        &root_scope,
        &object_handle,
        &arg_handles,
        object_handle.get_nanbox_f64(),
        &super::class_holder::MethodKey::bytes(name),
        method_name,
        name.as_ptr() as *const i8,
        name.len(),
        args_ptr,
        args_len,
    )
}

/// The class-constructor arm of the method tower: `C.m(args)` on a class
/// value (its function object, routed here by the function-shape arm, or the
/// legacy INT32 / `C.prototype` immediate from `dispatch_primitive`).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
unsafe fn class_receiver_arm(
    class_id: u32,
    root_scope: &crate::gc::RuntimeHandleScope,
    object_handle: &crate::gc::RuntimeHandle,
    arg_handles: &[crate::gc::RuntimeHandle],
    object: f64,
    method_name: &str,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
    let _ = (root_scope, &refreshed_args);
    if class_id != 0
        && crate::object::class_registry::lookup_static_method_in_chain(class_id, method_name)
            .is_some()
    {
        let args = refreshed_args();
        return Some(crate::object::class_registry::js_class_static_method_call(
            object_handle.get_nanbox_f64(),
            method_name_ptr as *const u8,
            method_name_len,
            args.as_ptr(),
            args.len(),
        ));
    } else if class_id != 0
        && matches!(
            method_name,
            "bind" | "call" | "apply" | "isPrototypeOf" | "toString"
        )
        && crate::object::class_registry::class_own_static_field_value(class_id, method_name)
            .is_none()
    {
        // These are inherited Function/Object prototype operations, not
        // static data members. Let `dispatch_common` handle them. Looking
        // them up as a class property here reifies a bound method whose
        // dispatch re-enters this same arm indefinitely (`C.call(...)`
        // exhausted the native stack instead of throwing TypeError).
        // A class function object reads the method off its chain first: a
        // class it extends may hold a static of that name (13.3.6.1).
        if matches!(method_name, "bind" | "call" | "apply")
            && JSValue::from_bits(object.to_bits()).is_pointer()
        {
            let args = refreshed_args();
            return super::function_shape::class_object_function_method_call(
                object_handle.get_nanbox_f64(),
                method_name,
                args.as_ptr(),
                args.len(),
            );
        }
        return match method_name {
            "bind" => Some(crate::closure::js_function_bind(object, args_ptr, args_len)),
            "call" | "apply" => super::proto_dispatch::throw_fn_proto_not_callable(method_name),
            _ => None,
        };
    } else if class_id != 0 && !method_name_ptr.is_null() && method_name_len > 0 {
        // #5437: `C.viaFn()` where `viaFn` is a static DATA property holding a
        // callable (`C.viaFn = fn` / `static viaFn = fn`), NOT a registered
        // static method. A class reference VALUE is an INT32-tagged class id,
        // not a heap object, so the generic object field-scan below can't deref
        // it; and these statics live in CLASS_DYNAMIC_PROPS, not the static-
        // method vtable, so the arm above misses them. The bug surfaced as a
        // method call on a class returned from / aliased through a function
        // (`const D = C; D.viaFn()`), where the static analyzer couldn't prove
        // the receiver is a class object and lowered it to this dynamic path.
        // Resolve the property exactly as the read-then-call path does
        // (`js_object_get_field_by_name` walks the class-ref static chain),
        // then invoke the callable with `this` bound to the class ref —
        // mirroring `const f = C.viaFn; f()`, which already worked.
        let key_ptr = crate::string::js_string_from_bytes(
            method_name_ptr as *const u8,
            method_name_len as u32,
        );
        let prop = js_object_get_field_by_name(object.to_bits() as *const ObjectHeader, key_ptr);
        let prop_bits = prop.bits();
        let raw = (prop_bits & crate::value::POINTER_MASK) as usize;
        if (prop_bits & crate::value::TAG_MASK) == crate::value::POINTER_TAG
            && crate::closure::is_closure_ptr(raw)
        {
            // Rebind the closure's reserved `this` slot to the class ref, as
            // the prototype/field method-dispatch arms above do. A static
            // data property holding an object-literal method (`captures_this`)
            // bakes `this` into a capture slot that the `this` argument alone
            // can't override; `clone_closure_rebind_this` is a no-op for
            // closures that don't capture `this`, so plain functions and
            // arrows are unaffected.
            let bound = crate::closure::clone_closure_rebind_this(
                prop_bits,
                object_handle.get_nanbox_f64(),
            );
            let prop_handle = root_scope.root_nanbox_f64(f64::from_bits(bound));
            let args = refreshed_args();
            let result = crate::closure::native_call_value_this(
                prop_handle.get_nanbox_f64(),
                crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            );
            return Some(result);
        }
    }
    None
}

pub(super) unsafe fn dispatch_primitive(
    root_scope: &crate::gc::RuntimeHandleScope,
    object_handle: &crate::gc::RuntimeHandle,
    arg_handles: &[crate::gc::RuntimeHandle],
    object: f64,
    key: &super::class_holder::MethodKey<'_>,
    method_name: &str,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if crate::hot_diag::receiver_repr_on() {
        crate::hot_diag::receiver_repr_note_value(object);
    }
    let jsval = JSValue::from_bits(object.to_bits());
    let raw_bits = object.to_bits();
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
    let _ = (root_scope, object_handle, &refreshed_args, raw_bits, jsval);
    let _ = (method_name_ptr, method_name_len);
    // Temporal cell (#4686): `duration.add(x)`, `instant.toString()`, etc. A
    // `Temporal.*` value is a NaN-boxed pointer to a custom cell with no
    // codegen fast-path, so every method call funnels through here. The router
    // throws `TypeError` for an unknown method name on a real Temporal receiver.
    if crate::temporal::is_temporal_value(object) {
        let args = refreshed_args();
        return Some(crate::temporal::hooked::call_method(
            object,
            method_name,
            &args,
        ));
    }

    // A flagged `C.prototype` reference; constructor function objects arrive
    // through `class_value_method_call`. INT32 numbers use primitive methods.
    if (object.to_bits() >> 48) == 0x7FFE {
        if let Some(class_id) = crate::object::class_value::class_ref_word(object.to_bits()) {
            if let Some(r) = class_receiver_arm(
                class_id,
                root_scope,
                object_handle,
                arg_handles,
                object,
                method_name,
                method_name_ptr,
                method_name_len,
                args_ptr,
                args_len,
            ) {
                return Some(r);
            }
        }
    }

    if method_name == "toString" && jsval.is_pointer() {
        // #4101: `fn.toString()` — reconstruct the function's source from the
        // codegen-registered text (or a synthesized native form), rather than
        // falling through to the generic `"[object Object]"`.
        let raw_addr = crate::value::js_nanbox_get_pointer(object) as usize;
        if crate::value::addr_class::is_above_handle_band(raw_addr)
            && crate::closure::is_closure_ptr(raw_addr)
        {
            if let Some(result) = crate::value::function_to_string_method_result(object) {
                return Some(result);
            }
            let s = crate::node_vm::function_source_for_closure(raw_addr);
            let str_ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
        }
        // Error instances continue through ordinary method lookup. Their
        // prototype's `toString` is replaceable, so hard-wiring the native
        // formatter here would ignore `Error.prototype.toString =
        // Object.prototype.toString`.
    }

    // Primitive-wrapper prototypes (`Number.prototype`, `Boolean.prototype`,
    // `BigInt.prototype`) carry a brand default value (+0 / false / 0n) for
    // valueOf/toString, matching V8. They are ordinary objects with no
    // [[*Data]] slot, so `boxed_primitive_payload` below misses them; without
    // this a fused `Number.prototype.valueOf()` returned the prototype object
    // itself (test262 Number/prototype/valueOf/S15.7.4.4_*).
    if jsval.is_pointer() && matches!(method_name, "valueOf" | "toString" | "toLocaleString") {
        use crate::object::builtin_prototype_value;
        let ob = object.to_bits();
        if ob == builtin_prototype_value("Number").to_bits() {
            match method_name {
                "valueOf" => return Some(0.0),
                _ => {
                    let radix = if args_len >= 1 && !args_ptr.is_null() {
                        *args_ptr
                    } else {
                        f64::from_bits(crate::value::TAG_UNDEFINED)
                    };
                    let s = crate::value::js_jsvalue_to_string_radix(0.0, radix);
                    return Some(f64::from_bits(JSValue::string_ptr(s).bits()));
                }
            }
        }
        if ob == builtin_prototype_value("Boolean").to_bits() {
            match method_name {
                "valueOf" => return Some(f64::from_bits(crate::value::TAG_FALSE)),
                _ => {
                    let s = crate::string::js_string_from_bytes(b"false".as_ptr(), 5);
                    return Some(f64::from_bits(JSValue::string_ptr(s).bits()));
                }
            }
        }
    }

    if let Some((_, payload)) = crate::builtins::boxed_primitive_payload(object) {
        // An own `valueOf`/`toString`/`toLocaleString` data property shadows the
        // intrinsic wrapper method: `var s = new String(); s.valueOf =
        // Number.prototype.valueOf; s.valueOf()` must run the *transferred*
        // method (which brand-checks its receiver and throws a TypeError),
        // not this boxed-primitive fast path that unwraps the [[StringData]]
        // (test262 Number/prototype/valueOf/S15.7.4.4_A2_*, Boolean/prototype/
        // valueOf/S15.6.4.3_A2_*). Fall through to the own-property dispatch in
        // `common_methods::dispatch_common` when such a shadow exists.
        if jsval.is_pointer() && matches!(method_name, "valueOf" | "toString" | "toLocaleString") {
            let own = crate::object::js_object_get_own_field_or_undef(
                object,
                method_name.as_ptr(),
                method_name.len(),
            );
            let own_jsv = JSValue::from_bits(own.to_bits());
            if own_jsv.is_pointer()
                && crate::closure::is_closure_ptr(
                    (own.to_bits() & crate::value::POINTER_MASK) as usize,
                )
            {
                return super::call_primitive_closure_value(object, own_jsv, args_ptr, args_len);
            }
        }
        match method_name {
            "valueOf" => return Some(payload),
            "toString" | "toLocaleString" => {
                let payload_jsv = JSValue::from_bits(payload.to_bits());
                match crate::builtins::boxed_primitive_to_string_tag(object) {
                    Some("String") => return Some(payload),
                    Some("Number") => {
                        let n = if payload_jsv.is_number() {
                            payload_jsv.as_number()
                        } else {
                            payload
                        };
                        // #9713: `NumberToString`, not Rust's `{}`. A bare
                        // `f64::to_string()` prints `inf` for Infinity and the
                        // full decimal expansion past the exponential
                        // thresholds (`1e21` → `1000000000000000000000`,
                        // `Number.EPSILON` → `0.000…0002220446049250313`).
                        // `js_number_to_string` carries the spec's
                        // `|n| >= 1e21 || |n| < 1e-6` switch and its own
                        // integer fast path, so the local one is redundant too.
                        //
                        // A boxed receiver takes a radix like an unboxed one
                        // (`new Number(255).toString(16)` is "ff"); this arm
                        // dropped the argument entirely and answered "255".
                        // `js_jsvalue_to_string_radix` already accepts a boxed
                        // Number receiver, so hand it the box, not the payload.
                        // `toLocaleString`'s argument is a locale, not a
                        // radix, so only `toString` consumes it here.
                        let radix_arg = if method_name == "toString" {
                            refreshed_args().first().copied()
                        } else {
                            None
                        };
                        if let Some(r) = radix_arg {
                            if !JSValue::from_bits(r.to_bits()).is_undefined() {
                                let str_ptr = crate::value::js_jsvalue_to_string_radix(object, r);
                                return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                            }
                        }
                        let str_ptr = crate::string::js_number_to_string(n);
                        return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                    }
                    Some("Boolean") => {
                        let s = if payload_jsv.is_bool() && payload_jsv.as_bool() {
                            b"true".as_slice()
                        } else {
                            b"false".as_slice()
                        };
                        let str_ptr =
                            crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
                        return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                    }
                    Some("BigInt") => {
                        let big = crate::value::JSValue::from_bits(payload.to_bits());
                        if big.is_bigint() {
                            let ptr = crate::bigint::clean_bigint_ptr(
                                (payload.to_bits() & 0x0000_FFFF_FFFF_FFFF)
                                    as *const crate::bigint::BigIntHeader,
                            );
                            let str_ptr = crate::bigint_hooks::js_bigint_to_string(ptr);
                            return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                        }
                    }
                    Some("Symbol") => {
                        let str_ptr =
                            crate::symbol::js_symbol_to_string(payload) as *mut crate::StringHeader;
                        return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    if crate::web_storage::is_storage_value(object_handle.get_nanbox_f64()) {
        let args = refreshed_args();
        if let Some(result) = crate::web_storage::dispatch_storage_method(
            object_handle.get_nanbox_f64(),
            method_name,
            &args,
        ) {
            return Some(result);
        }
    }

    // #1758 / epic #1785: a class-object VALUE reaching the *dynamic*
    // dispatcher is a STATIC method call. This happens when the static
    // analyzer couldn't prove the receiver is a class object — e.g.
    // `class X extends (make(...) as any).annotations(y) {}` where the
    // `make()` factory call wasn't inlined to a `ClassExprFresh` (so the
    // `.annotations` receiver lowers to a generic Call result), or any
    // `(expr-returning-a-class-object).staticMethod()`. The compile-time
    // static-dispatch tower (property_get.rs) binds `this` via
    // the `this` argument; the generic field-scan path below does NOT, so
    // `this.<staticField>` (effect's `annotations() { make(this.ast, ...) }`)
    // read `undefined`. Route to `js_class_static_method_call`, which binds
    // `this` to the receiver and walks the class_id parent chain — but only
    // when the method actually resolves in the static chain, so an own
    // function-valued static field still falls through to the generic path.
    if crate::object::class_registry::is_class_object_value(object) {
        let class_id = crate::object::js_object_get_class_id(jsval.as_pointer::<ObjectHeader>());
        if class_id != 0
            && unsafe {
                crate::object::class_object_registry_serves_static(
                    jsval.as_pointer::<ObjectHeader>(),
                    method_name,
                )
            }
        {
            let args = refreshed_args();
            return Some(crate::object::class_registry::js_class_static_method_call(
                object_handle.get_nanbox_f64(),
                method_name_ptr as *const u8,
                method_name_len,
                args.as_ptr(),
                args.len(),
            ));
        }
        // #9502: a fresh Promise subclass inherits reified builtin statics.
        // Read the property first so own fields/accessors keep their precedence,
        // then call with the evaluated subclass as the capability constructor.
        if crate::object::promise_parent_in_chain(class_id)
            && crate::object::promise_static_function_spec(method_name).is_some()
        {
            let key = crate::string::js_string_from_bytes(
                method_name_ptr as *const u8,
                method_name_len as u32,
            );
            let receiver = JSValue::from_bits(object_handle.get_nanbox_f64().to_bits())
                .as_pointer::<ObjectHeader>();
            let method = js_object_get_field_by_name(receiver, key);
            if method.is_pointer()
                && crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(
                    f64::from_bits(method.bits()),
                ) as usize)
            {
                let method = root_scope.root_nanbox_u64(method.bits());
                let receiver = object_handle.get_nanbox_f64();
                let bound =
                    crate::closure::clone_closure_rebind_this(method.get_nanbox_u64(), receiver);
                let args = refreshed_args();
                return Some(crate::closure::native_call_value_this(
                    f64::from_bits(bound),
                    crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                    args.as_ptr(),
                    args.len(),
                ));
            }
        }
        // #10210: the name may resolve where the static-method vtable cannot
        // see it — a static ACCESSOR whose getter returns a function
        // (`static get layer()`), a static of a per-evaluation parent class
        // object, or the swapped prototype of a FUNCTION-valued ancestor
        // (effect v4 `Context.Service<..>()(id)` is `function KeyClass(){}`
        // + `Object.setPrototypeOf(KeyClass, ServiceProto)`, and a static
        // getter on a subclass calls `this.of(x)` with `this` = this class
        // object). The read path already resolves all of these, so mirror
        // the class-ref arm (#5437): read the property exactly as
        // `const f = C.of; f.call(C, x)` would, then call it with `this`
        // bound to the receiver. Only a closure is dispatched here; anything
        // else keeps falling through to the generic scan and the normal
        // not-a-function error.
        if class_id != 0 && !method_name_ptr.is_null() && method_name_len > 0 {
            let key = crate::string::js_string_from_bytes(
                method_name_ptr as *const u8,
                method_name_len as u32,
            );
            let receiver = JSValue::from_bits(object_handle.get_nanbox_f64().to_bits())
                .as_pointer::<ObjectHeader>();
            let method = js_object_get_field_by_name(receiver, key);
            if method.is_pointer()
                && crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(
                    f64::from_bits(method.bits()),
                ) as usize)
            {
                let method = root_scope.root_nanbox_u64(method.bits());
                let receiver = object_handle.get_nanbox_f64();
                let bound =
                    crate::closure::clone_closure_rebind_this(method.get_nanbox_u64(), receiver);
                // Re-read: the clone above allocated (#10490).
                let args = refreshed_args();
                return Some(crate::closure::native_call_value_this(
                    f64::from_bits(bound),
                    crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                    args.as_ptr(),
                    args.len(),
                ));
            }
        }
    }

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
        // Closures arrive here in two shapes:
        //  - NaN-boxed `POINTER_TAG | (closure_ptr & 0x0000_FFFF_FFFF_FFFF)`
        //    (the codegen `js_closure_alloc_singleton` + OR-with-tag form)
        //  - Raw `*ClosureHeader` bit-cast to f64 — the convention used
        //    by `js_assimilate_thenable` when it propagates
        //    `then(resolve, reject)` callbacks through a user-defined
        //    `then` method's param slots (see `promise.rs:2438-2442`).
        // Accept both. TAG_UNDEFINED / null / non-pointer values stay
        // null so `js_promise_then` treats the handler as missing.
        let extract_closure = |v: f64| -> crate::promise::ClosurePtr {
            let b = v.to_bits();
            let candidate = if (b & 0xFFFF_0000_0000_0000) == 0x7FFD_0000_0000_0000 {
                b & 0x0000_FFFF_FFFF_FFFF
            } else if (b & 0xFFFF_0000_0000_0000) == 0 {
                b
            } else {
                0
            };
            if candidate < 0x10000 {
                std::ptr::null()
            } else {
                candidate as crate::promise::ClosurePtr
            }
        };
        let result = match method_name {
            "then" => crate::promise::js_promise_then(
                promise_handle.get_raw_mut_ptr(),
                extract_closure(arg0_box),
                extract_closure(arg1_box),
            ),
            "catch" => crate::promise::js_promise_catch(
                promise_handle.get_raw_mut_ptr(),
                extract_closure(arg0_box),
            ),
            "finally" => crate::promise::js_promise_finally(
                promise_handle.get_raw_mut_ptr(),
                extract_closure(arg0_box),
            ),
            _ => unreachable!(),
        };
        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
    }

    // #340/#341: a timer handle is an ordinary object linked to `Timeout.prototype` /
    // `Immediate.prototype`, so a fused dynamic call that `try_timer_method_fast_dispatch`
    // declined walks that prototype like any other object's: no timer arm here.
    // A `DateCell` is a NaN-boxed pointer but NOT an `ObjectHeader`, so a date
    // receiver must never reach the generic object dispatch below — that path
    // reinterprets the cell's bytes as an object and returns garbage. Every
    // `Date.prototype` method (getters, setters, `toISOString`, `toJSON`,
    // `toString`, …) is installed on `Date.prototype` and reads the
    // `this` receiver, so resolve the method there and dispatch with
    // `this` bound to the cell, for every dynamic/computed call (`date[m](...)`,
    // `Reflect.apply`): dayjs's `this.$d[l]($)` needs setters to mutate (#5133).
    if crate::date::is_date_value(object) {
        // An own callable expando shadows the intrinsic Date.prototype method:
        // `Object.defineProperty(d, "toString", {value: Number.prototype.toString});
        // d.toString()` must run the *transferred* method (which brand-checks its
        // receiver and throws a TypeError), not Date.prototype.toString (test262
        // Number/prototype/{toString,valueOf}/*_A*_T03 and Boolean/prototype/
        // {toString,valueOf}/*_A2_T3 — transfer-to-Date). Date instances are
        // DateCell exotics, so own props live in the exotic expando table, not
        // the ordinary object keys_array read by js_object_get_own_field_or_undef.
        let recv_bits = object.to_bits();
        let recv_addr = (recv_bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        if let Some(v) = super::exotic_expando::exotic_get_own_property(
            recv_addr,
            super::exotic_expando::ExoticKind::Date,
            method_name,
            object,
        ) {
            if (v.to_bits() & crate::value::TAG_MASK) == crate::value::POINTER_TAG
                && crate::closure::is_closure_ptr((v.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize)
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
        // The cell's own [[Prototype]], not the realm's `Date.prototype`: an
        // instance of `class D extends Date` links `D.prototype`, whose methods
        // override the intrinsic ones (`get` walks on to `Date.prototype`).
        let proto = crate::date_hook_slots::date_cell_prototype(object_handle.get_nanbox_f64());
        let proto_handle = root_scope.root_nanbox_f64(proto);
        if object_ptr_from_value(proto).is_some() {
            let key = crate::string::js_string_from_bytes(
                method_name_ptr as *const u8,
                method_name_len as u32,
            );
            // Re-read: the key allocation can move the prototype.
            if let Some(proto_ptr) = object_ptr_from_value(proto_handle.get_nanbox_f64()) {
                let value = crate::object::js_object_get_field_by_name(proto_ptr, key);
                if !value.is_undefined() {
                    let value_f64 = f64::from_bits(value.bits());
                    // Re-read: the key allocation and the prototype read can
                    // both move the cell.
                    let result = crate::closure::native_call_value_this(
                        value_f64,
                        crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                        args_ptr,
                        args_len,
                    );
                    return Some(result);
                }
            }
        }
        if method_name == "toString" {
            let string = crate::date_hook_slots::js_date_to_string(object);
            return Some(f64::from_bits(JSValue::string_ptr(string).bits()));
        }
    }

    // A symbol is answered here: the object probes below would read it as an
    // ordinary object. Any other name is a `Symbol.prototype` lookup, as for
    // the other primitives at the end of the dispatcher.
    if jsval.is_pointer() {
        let raw_ptr = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        if crate::symbol::is_registered_symbol(raw_ptr) {
            let sym_f64 = object;
            return Some(match method_name {
                "toString" => {
                    let s = crate::symbol::js_symbol_to_string(sym_f64);
                    f64::from_bits(JSValue::string_ptr(s as *mut crate::StringHeader).bits())
                }
                "valueOf" => sym_f64,
                "description" => {
                    f64::from_bits(crate::symbol::js_symbol_description(sym_f64).to_bits())
                }
                _ => {
                    let args = refreshed_args();
                    match super::call_primitive_builtin_prototype_method(
                        sym_f64,
                        b"Symbol",
                        method_name,
                        args.as_ptr(),
                        args.len(),
                    ) {
                        Some(result) => result,
                        None => super::throw_member_not_a_function(key, "symbol", method_name),
                    }
                }
            });
        }
    }

    // Handle BigInt method calls (NaN-boxed with BIGINT_TAG 0x7FFA)
    if jsval.is_bigint() {
        let bigint_ptr = crate::bigint::clean_bigint_ptr(
            (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const crate::bigint::BigIntHeader,
        );
        match method_name {
            "isZero" => {
                let result = crate::bigint_hooks::js_bigint_is_zero(bigint_ptr);
                return Some(f64::from_bits(JSValue::bool(result != 0).bits()));
            }
            "isNeg" | "isNegative" => {
                let result = crate::bigint_hooks::js_bigint_is_negative(bigint_ptr);
                return Some(f64::from_bits(JSValue::bool(result != 0).bits()));
            }
            "toNumber" => {
                return Some(crate::bigint_hooks::js_bigint_to_f64(bigint_ptr));
            }
            "toString" => {
                // #2864: ToNumber/ToInteger-coerce + validate the radix
                // (RangeError for out-of-range), `None`/no-arg → decimal.
                let radix = if args_len > 0 && !args_ptr.is_null() {
                    crate::value::coerce_validate_radix(*args_ptr)
                } else {
                    None
                };
                let result_ptr = match radix {
                    Some(r) => crate::bigint_hooks::js_bigint_to_string_radix(bigint_ptr, r),
                    None => crate::bigint_hooks::js_bigint_to_string(bigint_ptr),
                };
                return Some(f64::from_bits(JSValue::string_ptr(result_ptr).bits()));
            }
            "add" | "sub" | "mul" | "div" | "mod" | "umod" | "pow" | "and" | "or" | "xor"
            | "shln" | "shrn" | "maskn" | "eq" | "lt" | "lte" | "gt" | "gte" | "cmp"
            | "fromTwos" | "toTwos" => {
                let args = refreshed_args();
                return Some(dispatch_bigint_binary_method(
                    bigint_ptr,
                    method_name,
                    args.as_ptr(),
                    args.len(),
                ));
            }
            _ => {
                // Unknown BigInt method - fall through to general dispatch
            }
        }
    }

    let raw_bits = object.to_bits();

    // Issue #654: typed-array method dispatch. The codegen for
    // `new Float64Array(...)` (and the other typed-array constructors)
    // returns the raw heap pointer bitcast to f64 — no POINTER_TAG —
    // so neither `is_pointer()` nor the handle dispatch above catches
    // it. Detect via the typed array's own header and route
    // common methods (`sort`, `at`, `toSorted`, `toReversed`, `with`,
    // `findLast`, `findLastIndex`) to their `js_typed_array_*` runtime
    // helpers. Without this arm `(a: Float64Array).sort()` reached the
    // `(number).sort is not a function` catch-all because raw pointer
    // bits classify as `is_number()` (top16 outside the tagged range).
    {
        let top16 = raw_bits >> 48;
        // #10694: a raw word must be allocator-owned before the brand read.
        if top16 == 0 && raw_bits >= 0x10000 && crate::buffer::header_is_owned(raw_bits as usize) {
            let addr = raw_bits as usize;
            if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
                let ta = addr as *mut crate::typedarray_hook_slots::TypedArrayHeader;
                let call_args = crate::gc::RootedArgs::of(arg_handles);
                if let Some(r) = dispatch_typed_array_method(ta, method_name, call_args) {
                    return Some(r);
                }
                if typed_array_lacks_array_method(method_name) {
                    return Some(dispatch_absent_typed_array_array_method(
                        ta,
                        method_name,
                        arg_handles,
                    ));
                }
            }
        }
    }

    None
}
