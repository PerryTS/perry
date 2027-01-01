use super::object_proto::*;
use super::proto_dispatch::*;
use super::*;

/// The handles that keep the receiver and the arguments of a call.
pub(super) struct CallRoots<'a> {
    pub(super) root_scope: &'a crate::gc::RuntimeHandleScope,
    pub(super) object_handle: &'a crate::gc::RuntimeHandle<'a>,
    pub(super) arg_handles: &'a [crate::gc::RuntimeHandle<'a>],
}

pub(super) unsafe fn dispatch_common(
    CallRoots {
        root_scope,
        object_handle,
        arg_handles,
    }: CallRoots<'_>,
    object: f64,
    method_name: &str,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let jsval = JSValue::from_bits(object.to_bits());
    let raw_bits = object.to_bits();
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
    let _ = (root_scope, object_handle, &refreshed_args, raw_bits, jsval);
    let _ = (method_name_ptr, method_name_len);
    // These arms answer with a builtin body, whose own errors (ToObject of the
    // `this` value) are for `Object.prototype.m.call(undefined)`. The method
    // read off a nullish receiver throws before any body runs.
    if (jsval.is_undefined() || jsval.is_null())
        && matches!(
            method_name,
            "hasOwnProperty"
                | "propertyIsEnumerable"
                | "isPrototypeOf"
                | "valueOf"
                | "toLocaleString"
                | "__defineGetter__"
                | "__defineSetter__"
                | "__lookupGetter__"
                | "__lookupSetter__"
        )
    {
        crate::error::js_throw_type_error_property_access(
            jsval.is_null() as u32,
            method_name.as_ptr(),
            method_name.len(),
        );
    }
    // Handle common method calls
    match method_name {
        // Function.prototype.bind(thisArg, ...boundArgs) — create a distinct
        // bound function with a fixed `this`, prepended partial args, and an
        // adjusted `.name`/`.length` (#2840). For closure receivers route to
        // the runtime bind helper; non-closure receivers fall back to the
        // prior conservative behavior of returning the receiver unchanged.
        "bind" | "call" | "apply" => {
            // A class object reads the method off its chain first: a class it
            // extends may hold a static of that name (ECMA-262 13.3.6.1).
            if crate::object::class_registry::is_class_object_value(object) {
                return super::function_shape::class_object_function_method_call(
                    object,
                    method_name,
                    args_ptr,
                    args_len,
                );
            }
            if let Some(result) =
                dispatch_function_proto_method(object, method_name, args_ptr, args_len)
            {
                return Some(result);
            }
        }

        // `obj.hasOwnProperty(key)` / `obj.propertyIsEnumerable(key)`: the
        // method is read off the receiver like any method. Own properties and
        // class methods were consulted above; an ordinary object's prototype
        // chain decides next (a replaced `Object.prototype` method runs, a
        // chain ending in `null` has none). A receiver whose chain is not
        // modeled here answers with the builtin.
        "hasOwnProperty" | "propertyIsEnumerable" => {
            if let Some(called) =
                call_ordinary_receiver_inherited_method(object_handle, method_name, arg_handles)
            {
                return called;
            }
            return Some(call_builtin_object_proto_method(
                object_handle.get_nanbox_f64(),
                method_name,
                &refreshed_args(),
            ));
        }

        // `obj.isPrototypeOf(v)` — true iff `obj` appears in `v`'s modeled
        // prototype chain. Object.create links live in Perry's synthetic
        // class/prototype side table; closure/static prototype links use
        // `Object.getPrototypeOf` state. Primitive/nullish receivers or
        // arguments are never a match.
        "isPrototypeOf" => {
            // Read off the receiver like `hasOwnProperty` above.
            if let Some(called) =
                call_ordinary_receiver_inherited_method(object_handle, method_name, arg_handles)
            {
                return called;
            }
            let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
            let arg = refreshed_args().first().copied().unwrap_or(undef);
            let object = object_handle.get_nanbox_f64();
            return Some(f64::from_bits(
                JSValue::bool(js_object_is_prototype_of_value(object, arg)).bits(),
            ));
        }

        // Annex B §B.2.2 Object.prototype accessor helpers.
        "__defineGetter__" | "__defineSetter__" => {
            // Read off the receiver like any method (13.3.6.1, GetV 7.3.2): an
            // ordinary object's chain decides. One that ends in `null`
            // (`Object.create(null)`) has none, a TypeError.
            if let Some(called) =
                call_ordinary_receiver_inherited_method(object_handle, method_name, arg_handles)
            {
                return called;
            }
            let args = refreshed_args();
            let object = object_handle.get_nanbox_f64();
            let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
            let key = args.first().copied().unwrap_or(undef);
            let func = args.get(1).copied().unwrap_or(undef);
            return Some(if method_name == "__defineGetter__" {
                super::js_object_define_getter(object, key, func)
            } else {
                super::js_object_define_setter(object, key, func)
            });
        }
        "__lookupGetter__" | "__lookupSetter__" => {
            // Read off the receiver like any method (13.3.6.1, GetV 7.3.2): an
            // ordinary object's chain decides. One that ends in `null`
            // (`Object.create(null)`) has none, a TypeError.
            if let Some(called) =
                call_ordinary_receiver_inherited_method(object_handle, method_name, arg_handles)
            {
                return called;
            }
            let args = refreshed_args();
            let object = object_handle.get_nanbox_f64();
            let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
            let key = args.first().copied().unwrap_or(undef);
            return Some(if method_name == "__lookupGetter__" {
                super::js_object_lookup_getter(object, key)
            } else {
                super::js_object_lookup_setter(object, key)
            });
        }

        // `Object.prototype.valueOf` returns the receiver after ToObject.
        // Perry does not box primitives here; preserving the existing
        // primitive return keeps #2058's bound primitive method reads working,
        // while ordinary objects now get the inherited default instead of
        // falling through to "valueOf is not a function".
        "valueOf" => {
            // A user-defined own `valueOf` wins over the default, mirroring the
            // `toLocaleString` arm below. `Object(x)` returns `x` unchanged, so
            // `Object(x).valueOf()` must run x's own `valueOf`
            // (test262 built-ins/Object/S9.9_A6). The explicit-base form
            // `Object.prototype.valueOf.call(x)` goes through
            // `object_prototype_value_of_thunk` instead and correctly skips this
            // own-property lookup.
            let own =
                crate::object::js_object_get_own_field_or_undef(object, b"valueOf".as_ptr(), 7);
            if let Some(result) = call_primitive_closure_value(
                object,
                JSValue::from_bits(own.to_bits()),
                args_ptr,
                args_len,
            ) {
                return Some(result);
            }
            // An ordinary object reads `valueOf` off its prototype chain like
            // any method: a replaced `Object.prototype.valueOf` (or a class or
            // `Object.create` prototype's) runs, a chain ending in `null`
            // without one throws. The builtin body itself is answered below.
            if let Some(called) = call_ordinary_receiver_inherited_method_unless(
                object_handle,
                method_name,
                arg_handles,
                Some(crate::object::global_this::is_object_prototype_value_of_code),
            ) {
                return called;
            }
            // A direct primitive-wrapper call resolves through
            // Number/Boolean/BigInt.prototype and returns the primitive's
            // internal value. The explicit Object.prototype.valueOf.call(x)
            // form uses object_prototype_value_of_thunk instead, where ToObject
            // intentionally produces a wrapper.
            let object = object_handle.get_nanbox_f64();
            let jsval = JSValue::from_bits(object.to_bits());
            if !jsval.is_pointer() {
                return Some(object);
            }
            return Some(js_object_default_value_of(object));
        }

        // `Object.prototype.toLocaleString` invokes the receiver's
        // `toString`. If no custom method is present, fall back to the
        // default `[object Tag]` string. Primitive receivers delegate to
        // their existing `toString` behavior.
        //
        // #5845: a `BigInt` receiver has its own more-specific
        // `BigInt.prototype.toLocaleString` (ECMA-402), which must win over
        // this generic `Object.prototype` fallback. Returning `None` here
        // lets dispatch fall through to the primitive-builtin-prototype
        // lookup further down `js_native_call_method`, which resolves the
        // real installed method (and honors a user override, same as every
        // other primitive-wrapper method).
        //
        // #9414: a NUMBER receiver carrying an actual `(locales, options)`
        // argument needs the same escape. `js_object_default_to_locale_string`
        // takes no arguments AT ALL, so this arm silently dropped every locale
        // and every option a number was formatted with —
        // `(1234.5).toLocaleString("de-DE")` printed the en-US default
        // `1,234.5`, and `{ style: "percent" }` / `{ notation: "compact" }`
        // never reached a formatter. That is also what made
        // `[0.5, 0.25].toLocaleString("en-US", { style: "percent" })` wrong:
        // `Array.prototype.toLocaleString` forwards its arguments to each
        // element correctly, and they died one level down, here.
        //
        // Falling through resolves the installed
        // `Number.prototype.toLocaleString` thunk with its arguments intact
        // (and honors a user override of it, like every other primitive-wrapper
        // method). The ZERO-argument call keeps this direct arm: it is the
        // form the codegen fast path already answers inline, and it must not
        // start paying for a prototype walk plus an `Intl.NumberFormat`
        // construction.
        // NOTE `is_number()` excludes the whole perry tag band 0x7FF9..=0x7FFF,
        // so an INT32-tagged receiver fails it — and int32-tagged values do
        // reach this dispatch (the `call` arm below guards `class_ref_id` for
        // exactly that reason). Without the `is_int32()` half, an int32 number
        // with a locale argument would still take the arg-less default arm.
        // A *registered ClassRef* shares INTERNAL_WORD_TAG and must stay on the
        // default arm: `Object.prototype.toLocaleString` ignores its
        // arguments per spec, and falling through would resolve
        // `Number.prototype.toLocaleString` against a class reference.
        "toLocaleString"
            if !jsval.is_bigint()
                && !(jsval.is_number() && args_len > 0 && !args_ptr.is_null()) =>
        {
            // An ordinary object reads `toLocaleString` off its prototype
            // chain like any method: a function-constructor, replaced or
            // `Object.create` prototype that defines it wins over
            // `Object.prototype`'s, whose no-op body is answered below.
            if let Some(called) =
                call_ordinary_receiver_inherited_method(object_handle, method_name, arg_handles)
            {
                return called;
            }
            return Some(js_object_default_to_locale_string(object));
        }

        // Function.prototype.call(thisArg, ...args) — invoke the receiver
        // closure with `thisArg` bound as `this` and the remaining args
        // passed positionally. Ramda's curry helpers (`_curry1`, `_curry2`,
        // `_curry3`) build their dispatch chain around
        // `fn.apply(this, arguments)` / `fn.call(this, x)`, so without these
        // arms ramda fails immediately on the first curried export.

        // Common string methods on string values
        "toString" => {
            // A class constructor (a class function object) is a
            // function value: `C.toString()` must produce the class source,
            // not the numeric rendering of its class id ("1"). #9413 retains
            // that source at compile time; classes perry synthesized (no
            // registered source) still get the NativeFunction form, which
            // Test262's assertToStringOrNativeFunction accepts.
            if let Some(cid) = super::native_module::class_ref_id(object) {
                let s = super::class_registry::class_ref_to_string(cid);
                let str_ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
                return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
            }
            // A per-evaluation class object (`ClassExprFresh`) is a function too.
            if let Some(source) = super::field_get_set::class_object_default_to_string(object) {
                let str_ptr =
                    crate::string::js_string_from_bytes(source.as_ptr(), source.len() as u32);
                return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
            }
            if let Some((_, payload)) = crate::builtins::boxed_primitive_payload(object) {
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
                        let radix_arg = refreshed_args().first().copied();
                        if let Some(r) = radix_arg
                            && !JSValue::from_bits(r.to_bits()).is_undefined()
                        {
                            let str_ptr = crate::value::js_jsvalue_to_string_radix(object, r);
                            return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                        }
                        let str_ptr = crate::string::js_number_to_string(n);
                        return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                    }
                    Some("Boolean") => {
                        let s = if payload_jsv.is_bool() && payload_jsv.as_bool() {
                            "true"
                        } else {
                            "false"
                        };
                        let str_ptr =
                            crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
                        return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                    }
                    Some("BigInt") if payload_jsv.is_bigint() => {
                        let radix = refreshed_args()
                            .first()
                            .copied()
                            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
                        let str_ptr = crate::value::js_jsvalue_to_string_radix(payload, radix);
                        return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                    }
                    Some("Symbol") => {
                        let str_ptr = crate::symbol::js_symbol_to_string(payload);
                        return Some(f64::from_bits(
                            JSValue::string_ptr(str_ptr as *mut _).bits(),
                        ));
                    }
                    _ => {}
                }
            }
            if jsval.is_string() {
                return Some(object);
            } else if jsval.is_bigint() {
                let ptr = jsval.as_bigint_ptr();
                let str_ptr = crate::bigint_hooks::js_bigint_to_string(ptr);
                return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
            } else if jsval.is_number() {
                let n = jsval.as_number();
                // #3146 + #2864: honour an explicit radix argument. With no
                // argument (or an explicit `undefined`) use the default decimal
                // formatting; otherwise delegate to the canonical radix path,
                // which ToNumber/ToInteger-coerces + validates the radix (spec
                // `RangeError` outside 2..=36) and formats via the shortest-
                // round-trip V8 algorithm (`double_to_radix_string`).
                let radix_arg = refreshed_args().first().copied();
                let has_radix = match radix_arg {
                    None => false,
                    Some(r) => !JSValue::from_bits(r.to_bits()).is_undefined(),
                };
                if has_radix {
                    let str_ptr =
                        crate::value::js_jsvalue_to_string_radix(object, radix_arg.unwrap());
                    return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
                }
                // #9713: same as the boxed-Number arm above — `NumberToString`,
                // not Rust's `f64` Display. This is the arm a dynamic
                // `x["toString"]()` on a plain number reaches.
                let str_ptr = crate::string::js_number_to_string(n);
                return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
            } else if jsval.is_bool() {
                let s = if jsval.as_bool() { "true" } else { "false" };
                let str_ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
                return Some(f64::from_bits(JSValue::string_ptr(str_ptr).bits()));
            }
            // #3146: `undefined.toString()` / `null.toString()` must throw a
            // TypeError (property read on a nullish base), not return the
            // string "undefined"/"null". Falling through this arm without a
            // `return` reaches the nullish-receiver throw below, which raises
            // `Cannot read properties of <undefined|null> (reading 'toString')`.
        }

        // Array methods - delegate to array runtime. An ordinary object that
        // is not an Array (nor an object-backed Array subclass) is not one:
        // its `push`/`pop` is whatever its prototype chain holds (a stream's
        // `Readable.prototype.push`), found by the object arm below.
        "push" | "pop" | "length" if jsval.is_pointer() && is_plain_non_array_object(object) => {}
        "push" if jsval.is_pointer() => {
            let arr_ptr =
                jsval.as_pointer::<crate::array::ArrayHeader>() as *mut crate::array::ArrayHeader;
            crate::array::push_guard(arr_ptr, args_len as u32);
            let mut arr = arr_ptr;
            if !args_ptr.is_null() {
                for i in 0..args_len {
                    let val = *args_ptr.add(i);
                    arr = crate::array::js_array_push_f64_spec(arr, val);
                }
            }
            return Some(crate::array::js_array_length(arr) as f64);
        }
        "pop" if jsval.is_pointer() => {
            let arr =
                jsval.as_pointer::<crate::array::ArrayHeader>() as *mut crate::array::ArrayHeader;
            return Some(crate::array::js_array_pop_f64(arr));
        }
        "length" if jsval.is_pointer() => {
            let arr = jsval.as_pointer::<crate::array::ArrayHeader>();
            return Some(crate::array::js_array_length(arr) as f64);
        }

        _ => {}
    }

    None
}

/// `Function.prototype.bind` / `call` / `apply` applied to `object`: the
/// behaviour the by-name tower has always had for these three names, as one
/// callable unit, so the shape-proven method path (`function_shape_call`)
/// runs EXACTLY the same semantics once it has proven that the receiver's
/// prototype slot still holds the intrinsic. `None` = not handled here.
pub(crate) unsafe fn dispatch_function_proto_method(
    object: f64,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    #[cfg(feature = "native-host-objects")]
    if let Some(result) = crate::object::global_this::native_function_proto_intrinsic(
        object,
        method_name,
        args_ptr,
        args_len,
    ) {
        return Some(result);
    }

    let jsval = JSValue::from_bits(object.to_bits());
    let _ = jsval;
    match method_name {
        "bind" => {
            if crate::object::value_is_callable(object) {
                return Some(crate::closure::js_function_bind(object, args_ptr, args_len));
            }
            // #3662: a non-callable `this` (primitive or recognized plain
            // object) is a spec `TypeError` — `Function.prototype.bind.call(x)`.
            // Ambiguous pointers (possible native callables) keep the prior
            // conservative return-unchanged behavior.
            if fn_proto_receiver_not_callable(object) {
                throw_fn_proto_not_callable("bind");
            }
            return Some(object);
        }
        "call" => {
            // Class constructors have no [[Call]] slot. `C.call(...)` must
            // reject instead of treating the INT32-tagged ClassRef payload as
            // a closure pointer in the generic Function.prototype path. (A
            // class FUNCTION OBJECT needs no gate: its code is the throwing
            // [[Call]] `js_class_constructor_called`.)
            if (object.to_bits() >> 48) == 0x7FFE && super::class_ref_id(object).is_some() {
                throw_fn_proto_not_callable("call");
            }
            // Proxy receiver (#3656): `p.call(thisArg, ...args)` routes through
            // the proxy `apply` trap (or, absent a trap, forwards to the target).
            if crate::proxy_hooks::proxy_is_proxy(object) == 1 {
                let this_arg = if args_len >= 1 && !args_ptr.is_null() {
                    *args_ptr
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                if !crate::proxy::is_callable_function(object) {
                    crate::closure::throw_not_callable();
                }
                let args = if args_len > 1 && !args_ptr.is_null() {
                    std::slice::from_raw_parts(args_ptr.add(1), args_len - 1)
                } else {
                    &[]
                };
                return Some(crate::proxy_hooks::call_proxy_value_with_this(
                    object, this_arg, args,
                ));
            }
            let raw_ptr = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
            if crate::closure::is_closure_ptr(raw_ptr) {
                let this_arg = if args_len >= 1 && !args_ptr.is_null() {
                    *args_ptr
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                let rest = if args_len > 1 && !args_ptr.is_null() {
                    std::slice::from_raw_parts(args_ptr.add(1), args_len - 1)
                } else {
                    &[]
                };
                return Some(call_function_with_explicit_this(object, this_arg, rest));
            }
            // #3662: `Function.prototype.call.call(x, …)` on a non-callable
            // `this` throws a `TypeError`; ambiguous pointers fall through.
            if fn_proto_receiver_not_callable(object) {
                throw_fn_proto_not_callable("call");
            }
        }
        "apply" => {
            let this_arg = if args_len >= 1 && !args_ptr.is_null() {
                *args_ptr
            } else {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            };
            let list = if args_len >= 2 && !args_ptr.is_null() {
                *args_ptr.add(1)
            } else {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            };
            if let Some(result) = crate::closure::try_native_apply(object, this_arg, list) {
                return Some(result);
            }
            if (object.to_bits() >> 48) == 0x7FFE && super::class_ref_id(object).is_some() {
                throw_fn_proto_not_callable("apply");
            }
            // Proxy receiver (#3656): `p.apply(thisArg, argsArray)` routes
            // through the proxy `apply` trap (or forwards to the target).
            if crate::proxy_hooks::proxy_is_proxy(object) == 1 {
                let this_arg = if args_len >= 1 && !args_ptr.is_null() {
                    *args_ptr
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                let supplied = if args_len >= 2 && !args_ptr.is_null() {
                    *args_ptr.add(1)
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                return Some(super::super::global_this::function_apply_proxy(
                    object, this_arg, supplied,
                ));
            }
            let raw_ptr = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
            if crate::closure::is_closure_ptr(raw_ptr) {
                let this_arg = if args_len >= 1 && !args_ptr.is_null() {
                    *args_ptr
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                let args_arr_val = if args_len >= 2 && !args_ptr.is_null() {
                    *args_ptr.add(1)
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                let (object, this_arg, args) = apply_argument_list(object, this_arg, args_arr_val);
                return Some(call_function_with_explicit_this(object, this_arg, &args));
            }
            // #3662: `Function.prototype.apply.call(x, …)` on a non-callable
            // `this` throws a `TypeError`; ambiguous pointers fall through.
            if fn_proto_receiver_not_callable(object) {
                throw_fn_proto_not_callable("apply");
            }
        }
        _ => {}
    }
    None
}

/// `CreateListFromArrayLike(argArray)` for `apply`, returning the callee and
/// receiver re-read after it: the generic walk runs `length` / index getters
/// and Proxy traps, which can collect, so the two are held in handles across
/// that walk only. A real Array or an `arguments` object runs no user code.
pub(crate) unsafe fn apply_argument_list(
    callee: f64,
    receiver: f64,
    args_arr_val: f64,
) -> (f64, f64, crate::gc::HeldValues) {
    let mut callee = callee;
    let mut receiver = receiver;
    fn rooted(
        callee: &mut f64,
        receiver: &mut f64,
        gather: impl FnOnce() -> crate::gc::HeldValues,
    ) -> crate::gc::HeldValues {
        let scope = crate::gc::RuntimeHandleScope::new();
        let callee_h = scope.root_nanbox_f64(*callee);
        let receiver_h = scope.root_nanbox_f64(*receiver);
        let values = gather();
        *callee = callee_h.get_nanbox_f64();
        *receiver = receiver_h.get_nanbox_f64();
        values
    }
    let args_arr_jsval = JSValue::from_bits(args_arr_val.to_bits());
    // The argArray may arrive NaN-boxed (POINTER_TAG) or as a
    // legacy RAW i64 pointer bit-cast to f64 (a function's
    // synthetic `arguments` array local) — top 16 bits zero.
    let args_arr_bits = args_arr_val.to_bits();
    let arr_raw: usize = if args_arr_jsval.is_handle() {
        args_arr_jsval.as_handle()
    } else if args_arr_jsval.is_pointer() {
        // A Symbol is POINTER_TAG'd but is a primitive, not an
        // Object — Type(argArray) is not Object, so reject it
        // below rather than treating its payload as an array
        // pointer (test262 apply/argarray-not-object `Symbol()`).
        if crate::symbol::js_is_symbol(args_arr_val) != 0 {
            0
        } else {
            (args_arr_bits & 0x0000_FFFF_FFFF_FFFF) as usize
        }
    } else {
        0
    };
    // Spec CreateListFromArrayLike: a non-nullish, non-object
    // argArray (`fn.apply(null, true)` / `NaN` / `'1,2,3'` /
    // `Symbol()`) is a TypeError. null/undefined mean "no
    // arguments".
    if arr_raw == 0 && !args_arr_jsval.is_undefined() && !args_arr_jsval.is_null() {
        throw_type_error_message(b"CreateListFromArrayLike called on non-object");
    }
    // IsArray follows proxy targets; their handles must never be
    // interpreted as ArrayHeader pointers, even for wrapped arrays.
    let buf: crate::gc::HeldValues = if crate::proxy_hooks::proxy_is_proxy(args_arr_val) == 1 {
        rooted(&mut callee, &mut receiver, || {
            generic_array_like_to_vec(args_arr_val)
        })
    } else if arr_raw != 0 {
        if let Some(values) =
            crate::object::arguments_object_to_vec(arr_raw as *const crate::object::ObjectHeader)
        {
            values
        } else {
            let is_array =
                JSValue::from_bits(crate::array::js_array_is_array(args_arr_val).to_bits());
            if is_array.is_bool() && is_array.as_bool() {
                let arr_ptr = arr_raw as *const crate::array::ArrayHeader;
                let n = crate::array::js_array_length(arr_ptr) as usize;
                (0..n)
                    .map(|i| crate::array::js_array_get_f64(arr_ptr, i as u32))
                    .collect()
            } else {
                // #5846: a plain array-like object or Proxy (not a
                // real Array, not an arguments object) —
                // `arr_raw` is NOT a genuine `ArrayHeader*` here,
                // so reading it as one is a type-confusion bug.
                // Fall through to the generic `Get("length")` +
                // indexed-`Get` walk, which also correctly
                // propagates a throwing `length`/indexed trap
                // (test262 apply/get-index-abrupt).
                rooted(&mut callee, &mut receiver, || {
                    generic_array_like_to_vec(args_arr_val)
                })
            }
        }
    } else {
        crate::gc::HeldValues::new()
    };
    (callee, receiver, buf)
}

/// `Function.prototype.call` / `apply` on a function: the one body both
/// intrinsics (as methods and as values) run once the argument list is in
/// hand. The explicit receiver is bound and a `this`-capturing method rebound
/// by the shared forwarder; the native construction aliases run first.
pub(crate) unsafe fn call_function_with_explicit_this(
    object: f64,
    this_arg: f64,
    args: &[f64],
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        // Both extracted Function.prototype methods and the proven intrinsic
        // method path reach this forwarder after argument-list construction.

        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        return crate::object::host_global::call_function(object, this_arg, args);
    }
    let raw_ptr = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    // Constructor-export alias shims recognize native export metadata in both
    // the legacy bound-method and export-specific body representations.
    // The callee's own body record decides this before a shim probes captures. An unknown body keeps the conservative
    // dispatch path.
    let construction_alias = crate::closure::closure_info(
        raw_ptr as *const crate::closure::ClosureHeader,
    )
    .is_none_or(|info| {
        info.code == crate::closure::BOUND_METHOD_FUNC_PTR
            || info.flags & crate::codegen_abi::FN_NATIVE_EXPORT != 0
    });
    // Static bound-method value (`C.m.call(x)`): arm the one-shot static-`this`
    // override so the method body sees `x` instead of the lexical class-ref
    // (static private brand checks). Only a bound-method body can be one.
    let static_target =
        construction_alias && super::native_module::is_static_bound_method_value(object);
    crate::closure::forward_with_explicit_this(
        object,
        this_arg,
        args,
        crate::closure::ReceiverBinding::Coerce,
        |call| {
            let (args_ptr, args_len) = if call.args.is_empty() {
                (std::ptr::null::<f64>(), 0_usize)
            } else {
                (call.args.as_ptr(), call.args.len())
            };
            if construction_alias {
                // #10454: `Readable.call(this, opts)` (util.inherits' classic
                // explicit-this construction) must mutate `this` in place via
                // the same subclass-init shim `super()` uses, not run the
                // ordinary call below — see
                // `maybe_run_stream_subclass_init_via_this`'s doc comment.
                if let Some(result) =
                    super::native_this_alias::maybe_run_stream_subclass_init_via_this(
                        call.target,
                        call.this,
                        args_ptr,
                        args_len,
                    )
                {
                    return result;
                }
                // #10454: `http.ServerResponse.call(this, req)` reached
                // through an aliased heritage — see
                // `maybe_construct_http_class_with_this`'s doc comment.
                if let Some(result) = super::native_this_alias::maybe_construct_http_class_with_this(
                    call.target,
                    call.this,
                    args_ptr,
                    args_len,
                ) {
                    return result;
                }
                if let Some(result) = super::native_this_alias::init_string_decoder_with_this(
                    call.target,
                    call.this,
                    call.args,
                ) {
                    return result;
                }
            }
            if static_target {
                super::static_this_arm(call.this);
            }
            let result = crate::closure::native_call_value_this(
                call.target,
                crate::closure::JsThis::from_f64(call.this),
                args_ptr,
                args_len,
            );
            if static_target {
                super::static_this_disarm();
            }
            result
        },
    )
}

/// An ordinary object (GC_TYPE_OBJECT) that is not an Array subclass
/// instance: it has no Array storage for the array arms to act on.
fn is_plain_non_array_object(object: f64) -> bool {
    let addr = (object.to_bits() & crate::value::POINTER_MASK) as usize;
    // SAFETY: the reader validates the address before reading.
    let Some(header) = (unsafe { crate::value::addr_class::try_read_gc_header(addr) }) else {
        return false;
    };
    crate::gc_type_is_object!(header.obj_type) && !crate::array::is_array_subclass_instance(object)
}
