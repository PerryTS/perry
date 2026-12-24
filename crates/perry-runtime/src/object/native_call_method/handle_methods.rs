use super::typed_array::*;
use super::*;

/// Wall 10 — resolve and invoke a method that a framework attached to a native
/// registry handle via `Object.setPrototypeOf(handle, proto)` (Express's
/// augmented `res.send` / `req.accepts` / …). The link was recorded in the
/// owner property bag for the handle id (see
/// `js_object_set_prototype_of`). Walk it via `resolve_inherited_field`; if the
/// resolved member is a callable closure, invoke it with `this` bound to the
/// handle value (`object`) so the method's internal `this.end(...)` /
/// `this.statusCode = …` route back to the native handle dispatch.
///
/// Returns `None` when no recorded prototype yields a callable for `method_name`
/// — the caller then falls back to JS `undefined`, preserving prior behavior for
/// genuinely-unknown handle methods.
unsafe fn dispatch_handle_proto_method(
    handle_id: usize,
    object: f64,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    crate::object::prototype_chain::object_static_prototype(handle_id)?;
    let key = crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
    let key = key as *const crate::StringHeader;
    let resolved = crate::object::prototype_chain::resolve_inherited_field(handle_id, key)?;
    let resolved_bits = resolved.bits();
    if (resolved_bits >> 48) != 0x7FFD {
        return None;
    }
    let closure_ptr = (resolved_bits & crate::value::POINTER_MASK) as usize;
    if closure_ptr == 0 || !crate::closure::is_closure_ptr(closure_ptr) {
        return None;
    }
    // An inherited prototype method may be a closure that BAKED `this` into a
    // capture slot at definition time (object-literal methods are lowered with
    // `captures_this`). Passing `this` alone can't override that slot, so
    // rebind the closure's `this` to the handle receiver first —
    // `clone_closure_rebind_this` is a no-op for closures that don't capture
    // `this` and for non-closure values. Mirrors the class-prototype fallback.
    let _ = closure_ptr;
    let bound = crate::closure::clone_closure_rebind_this(resolved_bits, object);
    Some(crate::closure::native_call_value_this(
        f64::from_bits(bound),
        crate::closure::JsThis::from_f64(object),
        args_ptr,
        args_len,
    ))
}

/// Call an own property of a native handle (`res.writeHead = hook;
/// res.writeHead(200)`) with `this` bound to the handle, throwing when it is
/// no function. `None` when the handle has no such own property.
unsafe fn dispatch_handle_own_method(
    object: f64,
    handle_id: usize,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let own = crate::object::handle_expando::handle_own_property_get(
        handle_id as i64,
        method_name.as_ptr(),
        method_name.len(),
    )?;
    let bits = own.to_bits();
    if crate::builtins::arithmetic::js_value_typeof_tag(own)
        != crate::builtins::arithmetic::ValueTypeofTag::Function as u32
    {
        crate::error::js_throw_type_error_not_a_function(
            std::ptr::null(),
            0,
            method_name.as_ptr(),
            method_name.len(),
        );
    }
    let bound = crate::closure::clone_closure_rebind_this(bits, object);
    Some(crate::closure::native_call_value_this(
        f64::from_bits(bound),
        crate::closure::JsThis::from_f64(object),
        args_ptr,
        args_len,
    ))
}

/// Whether `handle_id` is a `perry/ui` window or state that has no method `method_name`.
/// Their methods can answer `undefined`, so the result of the call cannot tell.
unsafe fn is_missing_ui_method(handle_id: usize, method_name: &str) -> bool {
    crate::value::addr_class::is_ui_object_band(handle_id)
        && crate::object::handle_property_dispatch().is_some_and(|read| {
            read(handle_id as i64, method_name.as_ptr(), method_name.len()).to_bits()
                == crate::value::TAG_UNDEFINED
        })
}

/// Call the method `method_name` that a native object inherits and its own
/// tables do not list: one the program added to its prototype, or one of
/// `%Object.prototype%` (`request.toString()`). `None` when its prototype
/// chain has no such method.
///
/// # Safety
/// `args_ptr` names `args_len` rooted values; `method_name` is no heap
/// string's bytes.
pub(super) unsafe fn call_inherited_method(
    object: f64,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    use crate::object::prototype_chain;
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let address = || (object.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    let proto = match prototype_chain::object_static_prototype(address()) {
        Some(replaced) => f64::from_bits(replaced),
        None => {
            let proto = crate::object::js_object_get_prototype_of(object.get_nanbox_f64());
            // `null` here is a kind of handle whose prototype nothing gives.
            if JSValue::from_bits(proto.to_bits()).is_null() {
                crate::object::builtin_prototype_value("Object")
            } else {
                proto
            }
        }
    };
    let proto = scope.root_nanbox_f64(proto);
    let key = crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
    let method = prototype_chain::resolve_inherited_field_from_prototype(
        address(),
        proto.get_nanbox_u64(),
        key,
    )?;
    let method = f64::from_bits(method.bits());
    if !crate::object::value_is_callable(method) {
        return None;
    }
    Some(crate::object::method_call::js_method_call_value(
        method,
        object.get_nanbox_f64(),
        args_ptr,
        args_len,
    ))
}

/// The native method `method_name` of the handle `raw_ptr` (the method its
/// prototype supplies), never an own property of the handle.
/// `key` is `None` for a method VALUE: it was read as a function, so it is no
/// missing method, whatever internal spelling it calls by.
pub(in crate::object) unsafe fn dispatch_handle_native_method(
    raw_ptr: usize,
    object: f64,
    method_name: &str,
    key: Option<&class_holder::MethodKey<'_>>,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    // The name can be a heap string's bytes, and the method can collect.
    let kept = match key {
        Some(key) => key.keep(method_name),
        None => class_holder::KeptName::new(method_name, false),
    };
    let method_name = kept.as_str();
    // This is a handle, not a real memory pointer - dispatch to stdlib
    if let Some(dispatch) = handle_method_dispatch() {
        let r = dispatch(
            raw_ptr as i64,
            method_name.as_ptr(),
            method_name.len(),
            args_ptr,
            args_len,
        );
        let not_run = crate::object::class_handles::is_handle_method_not_run(r);
        let r = crate::object::class_handles::handle_method_result(r);
        // Wall 10 — when the native handle dispatch doesn't recognise the
        // method (returns `undefined`), the call may target a method that
        // a framework attached via `Object.setPrototypeOf(handle, proto)`
        // (Express's `res.send` / `req.accepts`, …). Walk the recorded
        // handle prototype; if it yields a callable, invoke it with
        // `this` bound to the handle so the method's internal
        // `this.end(...)` / `this.statusCode = …` route back to us.
        if r.to_bits() == crate::value::TAG_UNDEFINED
            && !crate::object::http_handle_prototype::is_http_handle(raw_ptr)
        {
            if let Some(v) =
                dispatch_handle_proto_method(raw_ptr, object, method_name, args_ptr, args_len)
            {
                return v;
            }
            let lacks = not_run
                && key.is_some()
                && crate::object::class_handles::handle_lacks_method(raw_ptr as i64, method_name);
            if lacks {
                if let Some(v) = call_inherited_method(object, method_name, args_ptr, args_len) {
                    return v;
                }
            }
            if lacks || is_missing_ui_method(raw_ptr, method_name) {
                if let Some(key) = key.filter(|key| !key.callee_text.is_null()) {
                    crate::closure::throw_not_callable_named(key.callee_text);
                }
                crate::error::js_throw_type_error_not_a_function(
                    std::ptr::null(),
                    0,
                    method_name.as_ptr(),
                    method_name.len(),
                );
            }
        }
        return r;
    }
    // No dispatcher registered: still try a setPrototypeOf'd method.
    if let Some(v) = dispatch_handle_proto_method(raw_ptr, object, method_name, args_ptr, args_len)
    {
        return v;
    }
    // Return JS `undefined`. Must be TAG_UNDEFINED (0x7FFC_..._0001); the
    // bit pattern 0x7FF8_..._0001 a prior copy used is a signaling NaN (a
    // JS number), which leaks out as a non-object and trips
    // `js_iterator_result_validate`.
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Bound-method VALUE dispatch on a native handle (`const orig = res.writeHead;
/// res.writeHead = hook; orig.apply(res, a)`): the value read names the
/// handle's native method, so invoking it runs that method and never
/// re-resolves the name against the handle's own properties (which would
/// find `hook` again). `None` for a receiver that is not a handle.
pub(crate) unsafe fn try_dispatch_handle_method_value(
    receiver: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let jsval = JSValue::from_bits(receiver.to_bits());
    if method_name_ptr.is_null() || method_name_len == 0 || !jsval.is_handle() {
        return None;
    }
    let name = std::str::from_utf8(std::slice::from_raw_parts(
        method_name_ptr as *const u8,
        method_name_len,
    ))
    .ok()?;
    let raw_ptr = (jsval.bits() & crate::value::POINTER_MASK) as usize;
    Some(dispatch_handle_native_method(
        raw_ptr, receiver, name, None, args_ptr, args_len,
    ))
}

pub(super) unsafe fn dispatch_handle(
    root_scope: &crate::gc::RuntimeHandleScope,
    object_handle: &crate::gc::RuntimeHandle,
    arg_handles: &[crate::gc::RuntimeHandle],
    object: f64,
    method_name: &str,
    key: &class_holder::MethodKey<'_>,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let jsval = JSValue::from_bits(object.to_bits());
    let raw_bits = object.to_bits();
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
    let _ = (root_scope, object_handle, &refreshed_args, raw_bits, jsval);
    // Check if this is a handle-based object (small integer, not a real heap pointer)
    // Handles are used by Fastify and other native modules that store
    // objects in a registry and use integer IDs to reference them.
    if jsval.is_reference() {
        let raw_ptr = (jsval.bits() & crate::value::POINTER_MASK) as usize;
        if jsval.is_handle() {
            // `handle.name(args)` is [[Get]] then [[Call]]: an own callable in
            // the handle's bag (`res.writeHead = hook`) shadows the native
            // method, called with `this` = the handle.
            if let Some(v) =
                dispatch_handle_own_method(object, raw_ptr, method_name, args_ptr, args_len)
            {
                return Some(v);
            }
            if crate::object::http_handle_prototype::is_http_handle(raw_ptr) {
                let key = crate::string::js_string_from_bytes(
                    method_name.as_ptr(),
                    method_name.len() as u32,
                ) as *const crate::StringHeader;
                let value = crate::object::http_handle_prototype::field(raw_ptr, key)
                    .unwrap_or_else(JSValue::undefined);
                let value = root_scope.root_nanbox_f64(f64::from_bits(value.bits()));
                let args = refreshed_args();
                return Some(crate::closure::native_call_value_this(
                    value.get_nanbox_f64(),
                    crate::closure::JsThis::from_f64(object),
                    args.as_ptr(),
                    args.len(),
                ));
            }
            return Some(dispatch_handle_native_method(
                raw_ptr,
                object,
                method_name,
                Some(key),
                args_ptr,
                args_len,
            ));
        }

        // Guard: null pointer (raw_ptr == 0) means null POINTER_TAG (0x7FFD_0000_0000_0000)
        // Produced by codegen bugs (uninitialized I64 NaN-boxed). Return undefined instead of crashing.
        if raw_ptr == 0 {
            eprintln!(
                "[NULL_PTR_METHOD_CALL] js_native_call_method: null pointer object for method '{}'",
                method_name
            );
            return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
        }

        // Buffer / Uint8Array dispatch — buffers are allocated raw without
        // a GcHeader, so the GC type check below would read random bytes
        // before the buffer storage and may accidentally match GC_TYPE_OBJECT.
        // Detect buffers via the BUFFER_REGISTRY first and route through the
        // dedicated dispatcher.
        if crate::buffer::is_registered_buffer(raw_ptr) {
            return Some(dispatch_buffer_method(
                raw_ptr,
                method_name,
                args_ptr,
                args_len,
            ));
        }

        // TypedArray method dispatch for NaN-boxed (POINTER_TAG) receivers.
        // The raw-pointer path above (#654) only fires when codegen leaves the
        // typed-array pointer untagged; a `Uint8Array` local loaded as a value
        // is NaN-boxed with POINTER_TAG and reaches here instead. Route the
        // callback-bearing + immutable methods to the shared helper before the
        // GC_TYPE_ARRAY check below (which only matches plain arrays).
        // Issues #2797 / #2798 / #2799.
        if crate::typedarray_hook_slots::lookup_typed_array_kind(raw_ptr).is_some() {
            let ta = raw_ptr as *mut crate::typedarray_hook_slots::TypedArrayHeader;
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

        // Builtin-prototype borrowing is lowered to a direct receiver call
        // (`[].slice.call(arguments, 1)` -> `arguments.slice(1)`). Arguments
        // objects do not expose Array methods as properties, but this dynamic
        // dispatch path preserves the borrowed Array.prototype.slice behavior.
        if method_name == "slice" {
            if let Some(args_arr) =
                crate::object::arguments_object_to_array(raw_ptr as *const ObjectHeader)
            {
                let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
                let arg_value = |i: usize| -> f64 {
                    if i < args_len && !args_ptr.is_null() {
                        *args_ptr.add(i)
                    } else {
                        undefined
                    }
                };
                let result =
                    crate::array::js_array_slice_values(args_arr, arg_value(0), arg_value(1));
                return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
            }
        }

        // Array method dispatch: when the object is a real or lazy array at runtime,
        // dispatch callback-bearing array methods directly to the array runtime helpers.
        // This covers the `anyTypedVar.map(fn)` / `anyTypedVar.filter(fn)` pattern where
        // the HIR lowering conservatively skipped Expr::ArrayMap/Filter because the
        // receiver's static type was `any` and the method name overlaps with user-class
        // method names — see the `is_class_overlapping_method` guard in expr_call.rs
        // (issue #267). The GC type check here ensures we only intercept when the
        // value is actually an array; user-class instances with a `.map` closure field
        // fall through to the object-field scan below unchanged.
        if raw_ptr >= crate::gc::GC_HEADER_SIZE + 0x1000 {
            let arr_gc_hdr =
                (raw_ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            let arr_obj_type = (*arr_gc_hdr).obj_type;
            if crate::gc_type_is_array!(arr_obj_type)
                || arr_obj_type == crate::gc::GC_TYPE_LAZY_ARRAY
            {
                // A user-stored callable own property on the array
                // (`arr.getClass = Object.prototype.toString; arr.getClass()`,
                // `arr.myFn = function(){...}; arr.myFn()`) must win over the
                // built-in array method arms below. Array named properties live
                // among the array's named properties, NOT in `keys_array`, so
                // the generic own-field scan further down never finds them and
                // `arr.<name>()` wrongly fell through to a built-in (e.g.
                // `arr.toString()` shadowed by a stored `getClass` resolved as
                // the array's own toString). Check the side table first and, if
                // the stored value is callable, invoke it with `this` = arr.
                let arr = raw_ptr as *const crate::array::ArrayHeader;
                if let Some(stored) =
                    crate::array::array_named_property_get_by_name(arr, method_name)
                {
                    let stored_ptr = crate::value::js_nanbox_get_pointer(stored) as usize;
                    if crate::closure::is_closure_ptr(stored_ptr) {
                        let result = crate::closure::native_call_value_this(
                            stored,
                            crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                            args_ptr,
                            args_len,
                        );
                        return Some(result);
                    }
                }
                // #9192: `Object.setPrototypeOf(arr, p)` REPLACES the implicit
                // `Array.prototype` chain, so a method that lives on `p` — the
                // ES5 subclass idiom `MyList.prototype = Object.create(
                // Array.prototype); MyList.prototype.first = …` — is the one
                // `arr.first()` must call. Without this the built-in arms below
                // never matched the name and the call fell through to the
                // tower's non-object tail, which answers the null-object stub.
                // Same walker Wall 10 uses for `Object.setPrototypeOf(handle,
                // proto)`; it costs one side-table probe that answers `None`
                // for every array with the default prototype.
                if let Some(result) = dispatch_handle_proto_method(
                    crate::array::clean_arr_ptr(arr) as usize,
                    f64::from_bits(jsval.bits()),
                    method_name,
                    args_ptr,
                    args_len,
                ) {
                    return Some(result);
                }
                // #6658: an explicit `thisArg` (2nd argument) must bind the
                // callback's `this`. The dense helpers the arms below dispatch
                // to deliberately bind `undefined` (spec: absent thisArg) and
                // take no thisArg parameter, so routing a 2-arg call through
                // them silently DROPS the thisArg — an extracted builtin
                // method used as the callback (`arr.forEach(set.add, set)`,
                // @babel/types' alias-expansion loop) then brand-checks
                // `this === undefined` and throws "Method Set.prototype.add
                // called on incompatible receiver". Mirror the static lowering
                // rule (lower_array_method.rs): with a thisArg present, route
                // through the spec-generic array-like engine, which binds it
                // for each callback call (real-array receivers keep a fast
                // element path there).
                if args_len >= 2
                    && !args_ptr.is_null()
                    && matches!(
                        method_name,
                        "forEach"
                            | "map"
                            | "filter"
                            | "some"
                            | "every"
                            | "find"
                            | "findIndex"
                            | "findLast"
                            | "findLastIndex"
                            | "flatMap"
                    )
                {
                    if let Some(result) = crate::array::dispatch_arraylike_read_method(
                        object,
                        method_name,
                        args_ptr,
                        args_len,
                    ) {
                        return Some(result);
                    }
                }
                match method_name {
                    "toString" => {
                        return Some(crate::value::call_array_prototype_to_string_method(
                            object_handle.get_nanbox_f64(),
                            arg_handles,
                        ));
                    }
                    "map" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr =
                            crate::array::js_validate_array_map_callback(arr as i64, *args_ptr)
                                as *const crate::closure::ClosureHeader;
                        let result = crate::array::js_array_map(arr, cb_ptr);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "filter" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        let result = crate::array::js_array_filter(arr, cb_ptr);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    // Issue #493 followup: dispatch `forEach` on any-typed
                    // arrays the same way as map/filter. Codegen's HIR-level
                    // `Expr::ArrayForEach` only fires for receivers it can
                    // statically prove are arrays — rest params and other
                    // dynamically-typed receivers fall through to the runtime
                    // dispatch tower, where this arm now intercepts. Without
                    // it, `args.forEach(cb)` (where `args` is a closure rest
                    // param threaded across module boundaries) silently
                    // no-op'd, breaking hono's route-registration loop and
                    // any other code that does the same arrow-rest-forEach
                    // pattern.
                    "forEach" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        crate::array::js_array_forEach(arr, cb_ptr);
                        return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
                    }
                    // Issue #291: defensive `slice` arm for arrays that
                    // reach the generic dispatch tower (e.g. when the
                    // receiver is `Expr::Logical` / `Expr::Conditional` /
                    // `any`-typed `Expr::Call` and codegen's
                    // `is_array_expr` returned false). Without this arm
                    // the fallthrough returned the static `NULL_OBJECT_BYTES`
                    // sentinel and the next chained operation segfaulted.
                    "slice" => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
                        let arg_value = |i: usize| -> f64 {
                            if i < args_len && !args_ptr.is_null() {
                                *args_ptr.add(i)
                            } else {
                                undefined
                            }
                        };
                        let result = if let Some(args_arr) =
                            crate::object::arguments_object_to_array(
                                raw_ptr as *const crate::object::ObjectHeader,
                            ) {
                            crate::array::js_array_slice_values(
                                args_arr,
                                arg_value(0),
                                arg_value(1),
                            )
                        } else {
                            crate::array::js_array_slice_values(arr, arg_value(0), arg_value(1))
                        };
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    // Issue #321 (effect Context/Layer): defensive `splice`
                    // arm for any-typed arrays that reach the generic dispatch
                    // tower. The sibling `slice`/`sort`/`reverse` arms exist
                    // but `splice` was missing, so effect's FiberRuntime op
                    // queue (`(arr as any).splice(start, deleteCount)`) threw
                    // "splice is not a function". Mirrors JS semantics:
                    // mutates the receiver in place and returns a new array of
                    // the removed elements. Extra args after deleteCount are
                    // inserted at `start`.
                    "splice" => {
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        let recv = f64::from_bits(JSValue::pointer(raw_ptr as *const u8).bits());
                        if let Some(result) =
                            crate::array::splice_with_object_operand(recv, args_ptr, args_len)
                        {
                            return Some(result);
                        }
                        // ToIntegerOrInfinity with i32 clamping: NaN → 0,
                        // +Infinity → i32::MAX (clamps to len downstream),
                        // -Infinity → i32::MIN (relative-from-end → 0). The
                        // old `is_infinite() → 0` made `splice(Infinity, 3)`
                        // delete from the front (test262 S15.4.4.12_A2.1_T3).
                        let arg_i32 = |i: usize| -> i32 {
                            if i < args_len && !args_ptr.is_null() {
                                crate::array::js_array_splice_delete_count(*args_ptr.add(i))
                            } else {
                                0
                            }
                        };
                        let start = if args_len >= 1 { arg_i32(0) } else { 0 };
                        // Per spec: splice() deletes nothing, while
                        // splice(start) deletes through the end.
                        let delete_count = if args_len == 0 {
                            0
                        } else if args_len == 1 {
                            i32::MAX
                        } else {
                            arg_i32(1)
                        };
                        // Items to insert are args[2..].
                        let items: Vec<f64> = if args_len > 2 && !args_ptr.is_null() {
                            std::slice::from_raw_parts(args_ptr.add(2), args_len - 2).to_vec()
                        } else {
                            Vec::new()
                        };
                        let items_ptr = if items.is_empty() {
                            std::ptr::null()
                        } else {
                            items.as_ptr()
                        };
                        let mut out_arr: *mut crate::array::ArrayHeader = std::ptr::null_mut();
                        let deleted = crate::array::js_array_splice(
                            arr,
                            start,
                            delete_count,
                            items_ptr,
                            items.len() as u32,
                            &mut out_arr,
                        );
                        return Some(f64::from_bits(JSValue::pointer(deleted as *mut u8).bits()));
                    }
                    "pop" => {
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        return Some(crate::array::js_array_pop_f64(arr));
                    }
                    "push" => {
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        crate::array::push_guard(arr, args_len as u32);
                        let mut a = arr;
                        for i in 0..args_len {
                            let v = if !args_ptr.is_null() {
                                unsafe { *args_ptr.add(i) }
                            } else {
                                f64::from_bits(crate::value::TAG_UNDEFINED)
                            };
                            a = crate::array::js_array_push_f64_spec(a, v);
                        }
                        return Some(crate::array::js_array_length(a) as f64);
                    }
                    "shift" => {
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        return Some(crate::array::js_array_shift_f64(arr));
                    }
                    "unshift" => {
                        // #2814: zero-arg returns current length (no mutation);
                        // 1+ args insert all items at the front in source order.
                        // Route the zero-arg case through `js_array_unshift_variadic`
                        // (count 0) as well, so a non-writable `length` still throws
                        // the spec TypeError (`Set(O,"length",…)` always runs).
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        let count = if args_ptr.is_null() {
                            0
                        } else {
                            args_len as u32
                        };
                        let result = crate::array::js_array_unshift_variadic(arr, args_ptr, count);
                        return Some(crate::array::js_array_length(result) as f64);
                    }
                    // Issue #515 followup: defensive `with` arm for arrays that
                    // reach the generic dispatch tower because the HIR fold
                    // bailed (untyped receiver, chained call returning Array,
                    // etc.). Without this arm, tightening the HIR fold to
                    // ignore unknown-type receivers would silently break
                    // legitimate `(arr: any).with(idx, val)` callers.
                    "with" if args_len >= 2 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let index = *args_ptr;
                        let value = *args_ptr.add(1);
                        let result = crate::array::js_array_with(arr, index, value);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    // Issue #546 followup: defensive `some` / `every` /
                    // `find` / `findIndex` / `findLast` / `findLastIndex`
                    // arms for any-typed receivers that escape the HIR
                    // fast-path. The `is_class_overlapping_method` guard
                    // (expr_call.rs ~2621) bails on Any-typed locals — so
                    // a destructured `const { arr } = entry; arr.some(cb)`
                    // (where `arr` lost its `EntityId<any>[]` type through
                    // destructuring) silently fell through to the object
                    // field-scan and returned the array itself, producing
                    // `typeof = object` instead of a boolean. The hooks
                    // module in @codehz/ecs hits this exact pattern in
                    // `triggerMultiComponentHooks`, so on_set never fired.
                    "some" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        return Some(crate::array::js_array_some(arr, cb_ptr));
                    }
                    "every" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        return Some(crate::array::js_array_every(arr, cb_ptr));
                    }
                    "find" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        return Some(crate::array::js_array_find(arr, cb_ptr));
                    }
                    "findIndex" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        let idx = crate::array::js_array_findIndex(arr, cb_ptr);
                        return Some(idx as f64);
                    }
                    "findLast" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        return Some(crate::array::js_array_find_last(arr, cb_ptr));
                    }
                    "findLastIndex" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        let idx = crate::array::js_array_find_last_index(arr, cb_ptr);
                        return Some(idx as f64);
                    }
                    // Issue #587: `str.split(sep).map(fn).sort()` returned ""
                    // because chained `.sort()` falls through HIR's array-fold
                    // (the `"sort" if !args.is_empty()` arm in expr_call.rs
                    // requires a comparator) and lands here. Without these
                    // arms the very-end fallthrough returns NULL_OBJECT_BYTES,
                    // which JSON.stringify renders as "". The s3-lite-client
                    // SigV4 canonical-query-string builder
                    // (`.split("&").map(...).sort().join("&")`) was the
                    // load-bearing user impact. Same gap for `.reverse()` —
                    // tracked by issue #587's regressions list. Adding
                    // `reduce` / `reduceRight` / `flat` / `flatMap` / `concat`
                    // / `indexOf` / `includes` / `at` / `fill` while we're
                    // here defensively, since they have the same shape and
                    // share the HIR-fold escape risk for chained-call
                    // receivers.
                    "sort" => {
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        // #2796: validate comparator (function | undefined) before sorting.
                        let result = if args_len >= 1 && !args_ptr.is_null() {
                            let cb_ptr = crate::array::js_validate_array_comparator(*args_ptr)
                                as *const crate::closure::ClosureHeader;
                            crate::array::js_array_sort_with_comparator(arr, cb_ptr)
                        } else {
                            crate::array::js_array_sort_default(arr)
                        };
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "reverse" => {
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        let result = crate::array::js_array_reverse(arr);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "reduce" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        let (has_init, init) = if args_len >= 2 {
                            (1i32, *args_ptr.add(1))
                        } else {
                            (0i32, f64::from_bits(crate::value::TAG_UNDEFINED))
                        };
                        return Some(crate::array::js_array_reduce(arr, cb_ptr, has_init, init));
                    }
                    "reduceRight" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        let (has_init, init) = if args_len >= 2 {
                            (1i32, *args_ptr.add(1))
                        } else {
                            (0i32, f64::from_bits(crate::value::TAG_UNDEFINED))
                        };
                        return Some(crate::array::js_array_reduce_right(
                            arr, cb_ptr, has_init, init,
                        ));
                    }
                    "flat" => {
                        // #2800: honor the optional depth argument. Omitted →
                        // depth 1 (legacy `js_array_flat`); supplied → route to
                        // the depth-aware helper, which applies JS number
                        // coercion (NaN/≤0 → 0, +Infinity → fully flat).
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let result = if args_len >= 1 && !args_ptr.is_null() {
                            crate::array::js_array_flat_depth(arr, *args_ptr)
                        } else {
                            crate::array::js_array_flat(arr)
                        };
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "flatMap" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #4091: throw TypeError for a non-callable callback.
                        let cb_ptr = crate::array::js_validate_array_callback(*args_ptr)
                            as *const crate::closure::ClosureHeader;
                        let result = crate::array::js_array_flatMap(arr, cb_ptr);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "concat" => {
                        // #2805: non-mutating, variadic concat with
                        // Symbol.isConcatSpreadable handling.
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let result =
                            crate::array::js_array_concat_variadic(arr, args_ptr, args_len as i32);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "indexOf" if args_len >= 1 && !args_ptr.is_null() => {
                        // #2804: honor the optional fromIndex (2nd arg).
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let value = *args_ptr;
                        let (from_index, has_from) = if args_len >= 2 {
                            (*args_ptr.add(1), 1)
                        } else {
                            (0.0, 0)
                        };
                        return Some(crate::array::js_array_indexOf_jsvalue(
                            arr, value, from_index, has_from,
                        ) as f64);
                    }
                    "includes" if args_len >= 1 && !args_ptr.is_null() => {
                        // #2804: honor the optional fromIndex (2nd arg).
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let value = *args_ptr;
                        let (from_index, has_from) = if args_len >= 2 {
                            (*args_ptr.add(1), 1)
                        } else {
                            (0.0, 0)
                        };
                        let r = crate::array::js_array_includes_jsvalue(
                            arr, value, from_index, has_from,
                        );
                        return Some(f64::from_bits(JSValue::bool(r != 0).bits()));
                    }
                    "lastIndexOf" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let value = *args_ptr;
                        // Optional fromIndex (2nd arg); absent → has_from=0.
                        let (from_index, has_from) = if args_len >= 2 {
                            (*args_ptr.add(1), 1)
                        } else {
                            (0.0, 0)
                        };
                        return Some(crate::array::js_array_last_index_of_jsvalue(
                            arr, value, from_index, has_from,
                        ) as f64);
                    }
                    "at" if args_len >= 1 && !args_ptr.is_null() => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        return Some(crate::array::js_array_at(arr, *args_ptr));
                    }
                    "fill" if args_len >= 1 && !args_ptr.is_null() => {
                        // #2801: honor the optional start/end range. One arg →
                        // whole-array fill; 2+ args → range fill with the
                        // supplied start and (defaulting to +Infinity →
                        // clamps to length) end, mirroring the static path.
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        let value = *args_ptr;
                        let result = if args_len >= 2 {
                            let start = *args_ptr.add(1);
                            let end = if args_len >= 3 {
                                *args_ptr.add(2)
                            } else {
                                f64::INFINITY
                            };
                            crate::array::js_array_fill_range(arr, value, start, end)
                        } else {
                            crate::array::js_array_fill(arr, value)
                        };
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "copyWithin" if args_len >= 1 && !args_ptr.is_null() => {
                        // #2802: dynamic dispatch for Array.prototype.copyWithin.
                        // Mirrors the static codegen path: require `target`,
                        // default omitted `start` to 0, pass has_end=0 when
                        // `end` is omitted. Mutates and returns the receiver.
                        let arr = raw_ptr as *mut crate::array::ArrayHeader;
                        let target = *args_ptr;
                        let start = if args_len >= 2 { *args_ptr.add(1) } else { 0.0 };
                        let (has_end, end) = if args_len >= 3 {
                            (1, *args_ptr.add(2))
                        } else {
                            (0, 0.0)
                        };
                        let result =
                            crate::array::js_array_copy_within(arr, target, start, has_end, end);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "join" => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let separator = if args_len >= 1 && !args_ptr.is_null() {
                            *args_ptr
                        } else {
                            f64::from_bits(crate::value::TAG_UNDEFINED)
                        };
                        let s = crate::array::js_array_join_value(arr, separator);
                        return Some(f64::from_bits(JSValue::string_ptr(s).bits()));
                    }
                    // #321: a value-level `arr[Symbol.iterator]()` resolves to
                    // the array's bound `values` method (see symbol.rs), and
                    // `arr.values()`/`.keys()`/`.entries()` reaching the runtime
                    // dispatch tower (not codegen's eager `Expr::ArrayValues`
                    // fast path) must return a real `.next()`-bearing iterator,
                    // not an eager array clone. Effect's `Chunk[Symbol.iterator]`
                    // delegates to `backing.array[Symbol.iterator]()` and then
                    // `Array.from`/`Arr.reduce` drive `.next()` on the result;
                    // without this the call returned `undefined` and surfaced as
                    // `Cannot read properties of undefined (reading '_tag')`.
                    "values" | "Symbol.iterator" | "@@iterator" => {
                        return Some(crate::array::array_values_iter(object));
                    }
                    "keys" => {
                        return Some(crate::array::array_keys_iter(object));
                    }
                    "entries" => {
                        return Some(crate::array::array_entries_iter(object));
                    }
                    // #2803: ES2023 immutable methods reaching the dynamic
                    // dispatch tower (`(arr as any).toSorted()`, computed
                    // `arr[m]()`, chained-call receivers that escape the HIR
                    // fold). Each returns a NEW array and leaves the receiver
                    // unchanged, mirroring the static codegen helpers.
                    "toReversed" => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let result = crate::array::js_array_to_reversed(arr);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "toSorted" => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // #2796: validate comparator (function | undefined);
                        // a null/undefined comparator routes to the default
                        // (string) sort inside js_array_to_sorted_with_comparator.
                        let cmp_ptr = if args_len >= 1 && !args_ptr.is_null() {
                            crate::array::js_validate_array_comparator(*args_ptr)
                                as *const crate::closure::ClosureHeader
                        } else {
                            std::ptr::null()
                        };
                        let result = crate::array::js_array_to_sorted_with_comparator(arr, cmp_ptr);
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    "toSpliced" => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        // Per spec / #2794: toSpliced() inserts/deletes nothing,
                        // toSpliced(start) deletes through the end. NaN-coercion
                        // for the f64 start/deleteCount is handled in the helper.
                        let start = if args_len >= 1 { *args_ptr } else { 0.0 };
                        let delete_count = if args_len == 0 {
                            0.0
                        } else if args_len == 1 {
                            f64::INFINITY
                        } else {
                            *args_ptr.add(1)
                        };
                        let items: Vec<f64> = if args_len > 2 && !args_ptr.is_null() {
                            std::slice::from_raw_parts(args_ptr.add(2), args_len - 2).to_vec()
                        } else {
                            Vec::new()
                        };
                        let items_ptr = if items.is_empty() {
                            std::ptr::null()
                        } else {
                            items.as_ptr()
                        };
                        let result = crate::array::js_array_to_spliced(
                            arr,
                            start,
                            delete_count,
                            items_ptr,
                            items.len() as u32,
                        );
                        return Some(f64::from_bits(JSValue::pointer(result as *mut u8).bits()));
                    }
                    // #2808: Array.prototype.toLocaleString — calls each
                    // non-nullish element's own toLocaleString(locales, options),
                    // renders nullish/hole elements as empty fields, and joins
                    // with commas. Routed here for any-typed / computed receivers.
                    "toLocaleString" => {
                        let arr = raw_ptr as *const crate::array::ArrayHeader;
                        let locales = if args_len >= 1 && !args_ptr.is_null() {
                            *args_ptr
                        } else {
                            f64::from_bits(crate::value::TAG_UNDEFINED)
                        };
                        let options = if args_len >= 2 && !args_ptr.is_null() {
                            *args_ptr.add(1)
                        } else {
                            f64::from_bits(crate::value::TAG_UNDEFINED)
                        };
                        let s = crate::array::js_array_to_locale_string(arr, locales, options);
                        return Some(f64::from_bits(JSValue::string_ptr(s).bits()));
                    }
                    _ => {} // not a handled array method — fall through to object dispatch
                }
            }
        }

        // Check if this is a native module namespace object (e.g., fs, os, path)
        let obj = jsval.as_pointer::<ObjectHeader>();
        // Validate GcHeader to confirm this is actually an object before reading class_id
        let gc_header =
            (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_object!((*gc_header).obj_type) {
            // The inherited property predicates run on the namespace object
            // itself (`buffer.hasOwnProperty(k)`, #13963); its module's bucket
            // has no arm for them.
            if (*obj).class_id == NATIVE_MODULE_CLASS_ID
                && !matches!(
                    method_name,
                    "hasOwnProperty" | "propertyIsEnumerable" | "isPrototypeOf"
                )
            {
                return Some(
                    crate::object::native_module::call_native_module_dispatch_hook(
                        obj,
                        method_name,
                        args_ptr,
                        args_len,
                    ),
                );
            }
            // #9068: Array/Map/Set/String iterator objects expose lazy helper
            // methods through Iterator.prototype. Their class-id dispatchers
            // only implement protocol methods (`next`, `return`, ...), so route
            // helper names through the wrapper before those early-return arms.
            if crate::array::is_builtin_iterator_class_id(obj as usize) {
                if let Some(result) = crate::iterator_helpers::hooks::on_builtin(
                    obj as *mut ObjectHeader,
                    method_name,
                    args_ptr,
                    args_len,
                ) {
                    return Some(result);
                }
            }
            // Issue #1206: Buffer iterators returned from `buf.values()` etc.
            // have a dedicated class id so `.next()` lands here and dispatches
            // to the iterator-protocol helper without paying the generic
            // closure-field scan below.
            if (*obj).class_id == crate::buffer::BUFFER_ITERATOR_CLASS_ID {
                return Some(crate::buffer::dispatch_buffer_iterator_method(
                    obj as *mut ObjectHeader,
                    method_name,
                ));
            }
            // #321: array iterators returned from a value-level
            // `arr.values()`/`.keys()`/`.entries()`/`[Symbol.iterator]()`
            // carry a dedicated class id so `.next()` lands in the iterator
            // dispatcher (matching the Buffer iterator above).
            if (*obj).class_id == crate::array::ARRAY_ITERATOR_CLASS_ID {
                return Some(crate::array::dispatch_array_iterator_method(
                    obj as *mut ObjectHeader,
                    method_name,
                ));
            }
            if let Some(result) =
                crate::node_test_hook_slots::dispatch_object_method((*obj).class_id, method_name)
            {
                return Some(result);
            }
            // #2856: Map/Set iterators returned from a value-level
            // `m.entries()`/`.keys()`/`.values()` / `s.entries()` etc. carry
            // dedicated class ids so intrinsic protocol methods land in the
            // matching iterator dispatcher (mirroring the array iterator
            // above). #9098: do not claim `return`, `throw`, or another
            // non-intrinsic method here. They must reach the ordinary field /
            // prototype scans below so a user-installed method is invoked.
            if (*obj).class_id == crate::collection_iter_object::MAP_ITERATOR_CLASS_ID
                && crate::collection_iter_object::is_intrinsic_iterator_method(method_name)
            {
                return Some(crate::collection_iter_object::dispatch_map_iterator_method(
                    obj as *mut ObjectHeader,
                    method_name,
                ));
            }
            if (*obj).class_id == crate::collection_iter_object::SET_ITERATOR_CLASS_ID
                && crate::collection_iter_object::is_intrinsic_iterator_method(method_name)
            {
                return Some(crate::collection_iter_object::dispatch_set_iterator_method(
                    obj as *mut ObjectHeader,
                    method_name,
                ));
            }
            if (*obj).class_id == crate::string::STRING_ITERATOR_CLASS_ID {
                return Some(crate::string::dispatch_string_iterator_method(
                    obj as *mut ObjectHeader,
                    method_name,
                ));
            }
            #[cfg(feature = "regex-engine")]
            if (*obj).class_id == crate::regex::REGEXP_STRING_ITERATOR_CLASS_ID
                && crate::collection_iter_object::is_intrinsic_iterator_method(method_name)
            {
                return crate::regex::hooked_iterator_method(obj as *mut ObjectHeader, method_name);
            }
            // #2874: lazy iterator-helper objects (`Iterator.from(x)` and the
            // chain it produces: `.map`/`.filter`/`.take`/`.drop`/`.flatMap`/
            // `.toArray`/`.forEach`/`.reduce`/`.some`/`.every`/`.find`/`.next`).
            if (*obj).class_id == crate::iterator_helpers::ITERATOR_HELPER_CLASS_ID {
                return Some(crate::iterator_helpers::hooks::DISPATCH.installed()(
                    obj as *mut ObjectHeader,
                    method_name,
                    args_ptr,
                    args_len,
                ));
            }

            // #2874: an iterator-helper method (`map`/`filter`/`take`/…) on an
            // ordinary object. The builtin runs directly only when the name
            // resolves to it; an override falls through to the scans below.
            if let Some(result) = crate::iterator_helpers::hooks::on_iterator(
                obj as *mut ObjectHeader,
                method_name,
                args_ptr,
                args_len,
            ) {
                return Some(result);
            }

            // Scan object fields for a callable property (closure stored via IndexSet)
            let keys_view = crate::object::object_keys(obj);
            let keys = keys_view.arr();
            if !keys.is_null() {
                let keys_ptr = keys as usize;
                if (keys_ptr as u64) >> 48 == 0 && keys_ptr >= 0x10000 {
                    let key_count = keys_view.count() as usize;
                    if key_count <= 65536 {
                        if let Some(slot) = super::own_slot::find_method_slot(
                            keys_view,
                            key_count as u32,
                            method_name.as_bytes(),
                        ) {
                            let field_val = crate::object::field_get_set::js_object_get_key_field(
                                obj as *const _,
                                slot,
                            );
                            // A hole falls through to the prototype. For a present
                            // field, preserve the caller's name on the same error
                            // path as a computed key. Rebox legacy bare closures
                            // before testing callability.
                            if field_val.bits() != crate::value::TAG_HOLE {
                                let field =
                                    canonicalize_bare_gc_receiver(f64::from_bits(field_val.bits()));
                                return Some(call_field_this(
                                    field,
                                    object_handle.get_nanbox_f64(),
                                    args_ptr,
                                    args_len,
                                    key.callee_text,
                                ));
                            }
                        }
                    }
                }
            }

            // A class instance's method: the property its prototype chain's
            // shapes name (`class_holder`), the class's prototype object built
            // first if no read has built it yet. A runtime assignment
            // (`C.prototype.m = f`) or delete is a property write on that
            // object, so the chain sees it like any other key.
            let class_id = (*obj).class_id;
            // #11919 P0: a native-payload family's prototype method, for a
            // call that did not come through a method site (the site miss
            // answers those before the tower).
            if crate::native_class_ids::is_native_payload_class_id(class_id) {
                let args = refreshed_args();
                if let Some(result) = crate::native_payload::try_payload_method_fast_dispatch(
                    object_handle.get_nanbox_f64(),
                    method_name.as_bytes(),
                    args.as_ptr(),
                    args.len(),
                ) {
                    return Some(result);
                }
            }
            if class_id != 0 {
                if !super::class_holder::name_is_not_a_prototype_method(method_name.as_bytes()) {
                    let key = super::class_holder::MethodKey {
                        text: Some(method_name),
                        ..super::class_holder::MethodKey::bytes(method_name.as_bytes())
                    };
                    if let Some(value) =
                        super::class_holder::class_instance_method_value(object_handle, &key)
                    {
                        let args = refreshed_args();
                        return Some(super::class_holder::call_chain_value(
                            value,
                            object_handle,
                            args.as_ptr(),
                            args.len(),
                        ));
                    }
                } else if let Some(result) = super::class_holder::call_non_property_member(
                    object_handle.get_nanbox_f64(),
                    class_id,
                    method_name,
                    args_ptr,
                    args_len,
                ) {
                    return Some(result);
                }
            }
        }
    }

    None
}
