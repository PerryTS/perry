//! Bound-method / bound-function dispatch, `Function.prototype.bind`, and the
//! `call`/`apply`/`bind`-as-value reification helpers.

use super::*;

/// Resolve a bound class-method value to the raw method body whose source was
/// registered by codegen. Ordinary instance methods carry an owner prototype
/// ref plus their string name; statics carry a constructor ref; symbol-keyed
/// methods carry the already-resolved function pointer directly.
///
/// Returns `None` for the many non-class users of the BOUND_METHOD sentinel
/// (native module methods, `Function.prototype.call` reifications, and so on),
/// which correctly retain synthesized native source text.
pub(crate) unsafe fn bound_method_source_func_ptr(closure: *const ClosureHeader) -> Option<usize> {
    if closure.is_null()
        || (*closure).code() != BOUND_METHOD_FUNC_PTR
        || crate::closure::real_capture_count((*closure).capture_count) < 3
    {
        return None;
    }

    #[cfg(feature = "native-host-objects")]
    if let Some(method) =
        crate::object::native_module::host_method::target(closure, &*(*closure).info)
    {
        return crate::object::class_method_value_target(method.to_bits()).map(|m| m.0);
    }
    let method_name_ptr = js_closure_get_capture_ptr(closure, 1) as *const u8;
    if method_name_ptr == crate::object::SYMBOL_BOUND_METHOD_NAME.as_ptr() {
        if crate::closure::real_capture_count((*closure).capture_count) < 5 {
            return None;
        }
        return (js_closure_get_capture_ptr(closure, 3) as usize != 0)
            .then(|| js_closure_get_capture_ptr(closure, 3) as usize);
    }

    let method_name_len = js_closure_get_capture_ptr(closure, 2) as usize;
    if method_name_ptr.is_null() || method_name_len == 0 {
        return None;
    }
    let name =
        std::str::from_utf8(std::slice::from_raw_parts(method_name_ptr, method_name_len)).ok()?;
    let receiver = js_closure_get_capture_f64(closure, 0);

    if let Some(class_id) = crate::object::class_prototype_object_id(receiver) {
        return crate::object::class_method_slot_target(class_id, name)
            .map(|(func_ptr, ..)| func_ptr);
    }

    let static_class_id = crate::object::class_ref_id(receiver).or_else(|| {
        crate::object::is_class_object_value(receiver).then(|| {
            let obj = crate::value::JSValue::from_bits(receiver.to_bits())
                .as_pointer::<crate::object::ObjectHeader>();
            crate::object::object_member_class_id(obj)
        })
    });
    static_class_id
        .filter(|class_id| *class_id != 0)
        .and_then(|class_id| crate::object::lookup_static_method_in_chain(class_id, name))
        .map(|(func_ptr, ..)| func_ptr)
}

/// The immutable constructor-info branch is uncommon in method dispatch.
/// Preserve its receiver/header/class checks outside the common inline body.
#[cold]
#[optimize(size)]
#[inline(never)]
unsafe fn init_bound_native_receiver(
    closure: *const ClosureHeader,
    namespace_obj: f64,
    this: crate::closure::JsThis,
    args: &[f64],
) -> Option<f64> {
    let receiver = this.as_f64();
    let receiver_object = crate::value::JSValue::from_bits(receiver.to_bits());
    if receiver_object.is_pointer() && receiver.to_bits() != namespace_obj.to_bits() {
        let address = receiver_object.as_pointer::<u8>() as usize;
        if matches!(crate::value::addr_class::try_read_gc_header(address), Some(header) if crate::gc_type_is_object!(header.obj_type))
            && crate::object::object_member_class_id(address as *const crate::object::ObjectHeader)
                != crate::object::NATIVE_MODULE_CLASS_ID
        {
            let class = js_closure_get_capture_f64(closure, 3) as u32;
            let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
            return Some(crate::object::js_net_subclass_init(
                receiver,
                args.first().copied().unwrap_or(undefined),
                args.get(1).copied().unwrap_or(undefined),
                u32::from(class == crate::native_class_ids::NET_SERVER),
            ));
        }
    }
    None
}

/// Dispatch a bound method call with the given arguments.
/// Extracts the namespace object and method name from the closure captures,
/// then calls js_native_call_method with the packed arguments.
#[inline]
pub unsafe fn dispatch_bound_method(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    args: &[f64],
) -> f64 {
    crate::stack_guard::check_native_stack();
    let mut namespace_obj = js_closure_get_capture_f64(closure, 0);
    #[cfg(feature = "native-host-objects")]
    if let Some(target) =
        crate::object::native_module::host_method::target(closure, &*(*closure).info)
    {
        let receiver = if crate::object::class_prototype_object_id(namespace_obj).is_some() {
            this
        } else {
            JsThis::from_f64(namespace_obj)
        };
        return crate::closure::body_call::call_value(target, receiver, args);
    }
    // A native module's function is a fixed function object: its call neither
    // reads the namespace member again (`const orig = fs[m]; fs[m] = wrap`)
    // nor walks the namespace's prototype chain. A constructor's call with an
    // instance of a subclass initializes that instance.
    let info = (*closure).info;
    let constructor = std::ptr::eq(info, &crate::closure::BOUND_NATIVE_CONSTRUCTOR_INFO);
    if constructor {
        if let Some(result) = init_bound_native_receiver(closure, namespace_obj, this, args) {
            return result;
        }
    }
    if constructor || std::ptr::eq(info, &crate::closure::BOUND_NATIVE_EXPORT_INFO) {
        return crate::object::call_bound_native_export(closure, args);
    }
    let method_name_ptr = js_closure_get_capture_ptr(closure, 1) as *const i8;
    let method_name_len = js_closure_get_capture_ptr(closure, 2) as usize;
    let private_brand = (crate::closure::real_capture_count((*closure).capture_count) >= 4)
        .then(|| js_closure_get_capture_f64(closure, 3));

    // #6173: a SYMBOL-keyed class method read as a value — there is no name to
    // re-resolve; the captures carry the already-resolved func_ptr + arity
    // meta (see `SYMBOL_BOUND_METHOD_NAME` for the layout). Discriminated by
    // pointer identity with the static marker, and it MUST run before any
    // name-based interpretation of the captures below (slots 3/4 are not part
    // of the name layout).
    if method_name_ptr == crate::object::SYMBOL_BOUND_METHOD_NAME.as_ptr() as *const i8 {
        return dispatch_symbol_bound_method(closure, namespace_obj, args);
    }

    // A receiver that is a class's prototype object names the method's OWNER
    // (`C.prototype.m` read as a value, an evaluation's by-name method), not
    // its `this`: the call-time `this` is the receiver.
    let owner_prototype_id = crate::object::class_prototype_object_id(namespace_obj);

    // Private-method value (`const f = this.#m; f.call(o)`): a `#`-named method
    // read off an instance yields the OWNER class's method function. Unlike a
    // public method, its invocation must dispatch the OWNER's `#m` body with the
    // call-time `this` — NOT re-resolve `#m` on the receiver's own class (a plain
    // object has no `#m`, so the by-name path throws "#m is not a function").
    // The brand check already happened at the READ site (`this.#m`), so here we
    // simply bind the owner's body to whatever `this` the call supplies (spec:
    // `PrivateMethodOrAccessorAdd` installs the shared function; calling it does
    // no brand check). The canonical closure captures the owner class's
    // prototype object in slot 0, which names the owner id.
    if method_name_len > 0 && !method_name_ptr.is_null() {
        if let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(
            method_name_ptr as *const u8,
            method_name_len,
        )) {
            if name.starts_with('#') {
                if let Some(owner_id) = owner_prototype_id {
                    if let Some((func_ptr, param_count, has_synth_args, has_rest)) =
                        crate::object::class_method_slot_target(owner_id, name)
                    {
                        // The call-time `this` is the receiver the private
                        // method body runs against — for `f.call(o)` it is
                        // `o`, for a bare `f()` it is undefined.
                        let call_this = this.as_f64();
                        crate::object::enter_borrowed_method(
                            owner_id,
                            func_ptr,
                            private_brand,
                            call_this,
                        );
                        return if let Some(brand) = private_brand {
                            crate::object::note_borrowed_receiver(call_this, brand);
                            crate::object::call_vtable_method_with_private_brand(
                                func_ptr,
                                call_this.to_bits() as i64,
                                args.as_ptr(),
                                args.len(),
                                param_count,
                                has_synth_args,
                                has_rest,
                                brand,
                            )
                        } else {
                            crate::object::call_vtable_method(
                                func_ptr,
                                call_this.to_bits() as i64,
                                args.as_ptr(),
                                args.len(),
                                param_count,
                                has_synth_args,
                                has_rest,
                            )
                        };
                    }
                }
                if owner_prototype_id.is_none() {
                    if let (Some(owner_id), Some(brand)) =
                        (crate::object::class_ref_id(namespace_obj), private_brand)
                    {
                        let call_this = this.as_f64();
                        if let Some(result) = crate::object::call_private_static_method_for_owner(
                            owner_id,
                            name,
                            call_this,
                            brand,
                            args.as_ptr(),
                            args.len(),
                        ) {
                            return result;
                        }
                    }
                }
            }
        }
    }

    // Canonical class method value (test262 method identity): a class method is
    // a single shared function object whose captured receiver is the OWNER
    // class's prototype-ref — a marker, not the real `this`. The actual receiver
    // is the call-site `this` (the `this` this dispatch was handed): for
    // `const f = c.m; f()` that is the spec `this`, and for
    // `this.m = this.m.bind(this)` the outer `dispatch_bound_function` passes
    // the instance so the rebind targets the right object. Ordinary `obj.method(args)` calls do
    // NOT reach here (they lower straight to `js_native_call_method`), so this
    // only governs method-as-value invocations.
    // The captured slot-0 prototype-ref names the OWNER class. A method value is a
    // FIXED function object (spec: reading `C.prototype.m` yields *that* function;
    // invoking it later does not re-resolve `m` against whatever receiver it is
    // called on), so dispatch the OWNER's body with the call-time `this` rather than
    // re-resolving the name on the RECEIVER's class below.
    //
    // Re-resolution breaks as soon as the value is COPIED onto another class's
    // prototype — `Execute.prototype.resultsetHeader = Query.prototype.resultsetHeader`,
    // the block copy mysql2's Command state machine performs. Invoking it on an
    // `Execute` then re-resolved "resultsetHeader" against Execute, found the copy
    // (this very closure), and recursed until the call-depth guard returned the null
    // object — user-visible as `[object Object]` instead of the method's result,
    // exactly the failure the comment below describes for the self-shadowing `bind`
    // case.
    let call_receiver = if owner_prototype_id.is_some() {
        this.as_f64()
    } else {
        namespace_obj
    };
    if method_name_len > 0 && !method_name_ptr.is_null() {
        if let Some(owner_id) = owner_prototype_id {
            if let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(
                method_name_ptr as *const u8,
                method_name_len,
            )) {
                if let Some((func_ptr, param_count, has_synth_args, has_rest)) =
                    crate::object::class_method_slot_target(owner_id, name)
                {
                    crate::object::enter_borrowed_method(
                        owner_id,
                        func_ptr,
                        private_brand,
                        call_receiver,
                    );
                    return crate::object::call_vtable_method_value(
                        func_ptr,
                        call_receiver,
                        args.as_ptr(),
                        args.len(),
                        param_count,
                        has_synth_args,
                        has_rest,
                        private_brand,
                    );
                }
            }
        }
    }

    namespace_obj = call_receiver;

    // A bound-method VALUE (`const f = obj.method`) is resolved at READ time and
    // must always invoke that method — even if `obj.method` is later reassigned.
    // The ubiquitous `this.m = this.m.bind(this)` (zod's `ZodType` constructor,
    // React class components, …) self-shadows: the own property `m` becomes the
    // bound function whose target is THIS value, so re-resolving `m` by name here
    // finds the own property and recurses until the call-depth guard returns the
    // null object — observed by user code as `obj.m()` yielding `[object Object]`.
    //
    // For a class-instance receiver, dispatch straight through the vtable,
    // bypassing any own data property of the same name (snapshot semantics).
    // Non-instances (namespace objects; functions captured by a `.bind`/`.call`/
    // `.apply` reify) yield None and fall through to the by-name path unchanged,
    // so this only affects reads of genuine prototype methods.
    if let Some(result) = crate::object::try_dispatch_instance_method_value(
        namespace_obj,
        method_name_ptr,
        method_name_len,
        args.as_ptr(),
        args.len(),
    ) {
        return result;
    }
    // The same snapshot rule for a native handle's method value: run the
    // handle's native method, not an own replacement of the same name.
    if let Some(result) = crate::object::try_dispatch_handle_method_value(
        namespace_obj,
        method_name_ptr,
        method_name_len,
        args.as_ptr(),
        args.len(),
    ) {
        return result;
    }

    crate::object::js_native_call_method(
        namespace_obj,
        method_name_ptr,
        method_name_len,
        args.as_ptr(),
        args.len(),
    )
}

/// #6173: invoke a symbol-bound class-method closure. `receiver` is capture
/// slot 0 (a NaN-boxed instance, or the class constructor for a static
/// method); the resolved func_ptr and packed param_count/has_rest/
/// is_static meta live in slots 3/4 (see `SYMBOL_BOUND_METHOD_NAME`).
/// Mirrors the direct-call symbol dispatch in `js_native_call_method_value`.
unsafe fn dispatch_symbol_bound_method(
    closure: *const ClosureHeader,
    receiver: f64,
    args: &[f64],
) -> f64 {
    let func_ptr = js_closure_get_capture_ptr(closure, 3) as usize;
    let meta = js_closure_get_capture_ptr(closure, 4) as u64;
    if func_ptr == 0 {
        // A mis-shaped closure (e.g. a 3-capture name closure whose name
        // pointer somehow aliased the marker) reads bounds-checked zeros here
        // — fail soft rather than calling a null fn pointer.
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let param_count = (meta & 0xFFFF_FFFF) as u32;
    let has_rest = (meta >> 32) & 1 == 1;
    let is_static = (meta >> 33) & 1 == 1;
    if is_static {
        // The static method runs with the class ref as `this`, exactly like
        // the direct-call path. The one-shot static-`this` override (armed by
        // the Function.prototype call/apply arms for a static bound-method
        // value) still wins in the static-method prologue.
        // A static body binds `this` in its own prologue
        // (`js_static_this_resolve`: this override, else its class ref), so
        // it takes no receiver parameter.
        crate::object::static_private_owner_push(receiver);
        let result = crate::object::call_registered_static_method(
            func_ptr,
            args.as_ptr(),
            args.len(),
            param_count,
            has_rest,
            // Computed symbol methods never synthesize an `arguments` object.
            0,
        );
        crate::object::static_private_owner_pop();
        result
    } else {
        // Computed symbol methods never synthesize an `arguments` object but
        // DO carry `has_rest` — mirrors the direct-call path.
        crate::object::call_vtable_method(
            func_ptr,
            receiver.to_bits() as i64,
            args.as_ptr(),
            args.len(),
            param_count,
            false,
            has_rest,
        )
    }
}

/// Dispatch a `Function.prototype.bind` result (BOUND_FUNCTION_FUNC_PTR
/// sentinel). Reads the bound target/this/partial-args from the closure
/// captures, prepends the bound args to the call-time args, and invokes the
/// target closure with the bound receiver as its `this`.
/// Refs #2840.
#[inline(never)]
pub unsafe fn dispatch_bound_function(closure: *const ClosureHeader, args: &[f64]) -> f64 {
    let slots = crate::closure::closure_capture_slots_mut(closure as *mut ClosureHeader);
    // Empty inline arguments need only the internal operand read. Keep the
    // partial-argument scratch buffer and adapter frame in one shared helper.
    if std::ptr::eq((*closure).info, &BOUND_FUNCTION_INFO)
        && *slots.add(2) & !1 == crate::value::INTERNAL_WORD_TAG
    {
        return call_bound_target(f64::from_bits(*slots), f64::from_bits(*slots.add(1)), args);
    }
    dispatch_bound_function_args(closure, args)
}

#[inline(never)]
unsafe fn dispatch_bound_function_args(closure: *const ClosureHeader, args: &[f64]) -> f64 {
    let slots = crate::closure::closure_capture_slots_mut(closure as *mut ClosureHeader);
    // Resolved call/apply adapters have an immutable info of their own. Inline
    // argument binds can also have six slots, so slot count is not authority.
    if !std::ptr::eq((*closure).info, &BOUND_FUNCTION_INFO) {
        if let Some(result) = super::bound_intrinsic::dispatch(closure, args) {
            return result;
        }
    }
    let target = f64::from_bits(*slots);
    let bound_this = f64::from_bits(*slots.add(1));
    let bound_args = bound_function_args(closure);
    if bound_args.is_empty() {
        return call_bound_target(target, bound_this, args);
    }
    let total = bound_args.len() + args.len();
    if total <= 16 {
        let mut combined = [0.0; 16];
        combined[..bound_args.len()].copy_from_slice(bound_args);
        combined[bound_args.len()..total].copy_from_slice(args);
        return call_bound_target(target, bound_this, &combined[..total]);
    }
    // The bound function may be a temporary: the copy holds its arguments.
    let mut combined = crate::gc::HeldValues::with_capacity(total);
    combined.extend(bound_args.iter().copied());
    combined.extend(args.iter().copied());
    call_bound_target(target, bound_this, &combined)
}

/// The bound target is an internal managed edge, already admitted at birth.
/// Ordinary bodies, nested binds and method values dispatch from that body's
/// info without re-entering generic value/proxy/native classification. A
/// captured-this method still uses the shared receiver forwarder.
#[inline(never)]
unsafe fn call_bound_target(target: f64, receiver: f64, args: &[f64]) -> f64 {
    let value = crate::value::JSValue::from_bits(target.to_bits());
    if value.is_pointer() {
        let closure = value.as_pointer::<ClosureHeader>();
        // Pointer bind targets are admitted closure or Proxy cells at birth
        // (native handles keep the observable helper's pass-through), told
        // apart by the shape word, which is zero in a Proxy cell. This
        // internal edge is traced and rewritten by GC, so it needs neither
        // another address-band check nor a second live-header validation.
        let info = if (*closure).shape_id.0 == 0 {
            None
        } else {
            (*closure).info.as_ref()
        };
        if let Some(info) = info {
            let captures = (*closure).capture_count;
            if captures & CAPTURES_THIS_FLAG == 0 || captures & NO_THIS_REBIND_FLAG != 0 {
                // Class constructors and no-op builtin adapters need their
                // existing value-call semantics; callable bodies do not.
                if crate::closure::has_direct_call_body(info)
                    || info.code == BOUND_FUNCTION_FUNC_PTR
                    || info.code == BOUND_METHOD_FUNC_PTR
                {
                    return super::calln::dispatch_body_slice(
                        closure,
                        info,
                        JsThis::from_f64(receiver),
                        args,
                    );
                }
            }
        }
    }
    super::explicit_this::call_with_explicit_this(
        target,
        receiver,
        args,
        super::explicit_this::ReceiverBinding::AsGiven,
    )
}

/// Slot 2 is an INT32 internal operand: argument count and immutable-metadata
/// bit. Partial values follow the three compact slots or five snapshot slots.
/// Legacy/resolved adapters retain their raw array-or-null slot.
pub(in crate::closure) fn inline_args_marker(count: usize, lazy: bool) -> u64 {
    crate::value::INTERNAL_WORD_TAG | ((count as u64) << 1) | u64::from(lazy)
}

unsafe fn inline_args_layout(closure: *const ClosureHeader) -> Option<(usize, bool)> {
    let slots = crate::closure::closure_capture_slots_mut(closure as *mut ClosureHeader);
    let marker = *slots.add(2);
    (marker & 0xFFFF_0000_0000_0000 == crate::value::INTERNAL_WORD_TAG)
        .then_some(((marker as u32 >> 1) as usize, marker & 1 != 0))
}

/// Internal bound argument slice. It is borrowed only until the target call;
/// it must never be retained across an allocation by the caller.
pub(crate) unsafe fn bound_function_args<'a>(closure: *const ClosureHeader) -> &'a [f64] {
    let slots = crate::closure::closure_capture_slots_mut(closure as *mut ClosureHeader);
    if let Some((count, lazy)) = inline_args_layout(closure) {
        return std::slice::from_raw_parts(slots.add(if lazy { 3 } else { 5 }).cast(), count);
    }
    let array = *slots.add(2) as *const crate::array::ArrayHeader;
    if array.is_null() {
        &[]
    } else {
        // Existing internal arrays are dense, born with exactly their length.
        let array = crate::array::clean_arr_ptr(array);
        std::slice::from_raw_parts(
            crate::array::array_elements_ptr(array).cast(),
            (*array).length as usize,
        )
    }
}

/// OrdinaryCallBindThis for the `call`/`apply`/`bind` entry points: box a
/// primitive `thisArg` to its wrapper object ONCE, up front, so writes the
/// callee makes through `this` land on the same object it later returns
/// (`Function("this.touched = true; return this;").apply(1)` must yield a
/// Number wrapper with `.touched`). Per-access boxing inside the callee
/// created a fresh wrapper per `this` expression, losing the writes.
///
/// Boxing is gated on the CALLEE: only a *sloppy user* function coerces its
/// `this`. A strict callee observes the raw primitive (`fun.call("")` under
/// `"use strict"` must see `this instanceof String === false`), and built-in
/// thunks (no registered source) do their own receiver coercion — handing
/// them a pre-boxed wrapper would change generic-`this` method semantics.
/// `undefined`/`null` pass through (sloppy global substitution happens
/// elsewhere), as do existing objects.
pub(crate) fn coerce_call_this(target: f64, this_arg: f64) -> f64 {
    let jv = crate::value::JSValue::from_bits(this_arg.to_bits());
    // A class ref (#5515) is an INT32-tagged class id but is the constructor
    // OBJECT, not a primitive — `f.call(C)` binds `this` to C, so leave it
    // unchanged rather than boxing it as a Number alongside undefined/null/ptr.
    // A Symbol is POINTER_TAG'd but is a primitive: a sloppy callee sees it
    // boxed like any other.
    if jv.is_undefined()
        || jv.is_null()
        || (jv.is_pointer() && unsafe { crate::symbol::js_is_symbol(this_arg) } == 0)
        || crate::object::class_ref_id(this_arg).is_some()
    {
        return this_arg;
    }
    if !callee_boxes_primitive_this(target) {
        return this_arg;
    }
    crate::object::js_object_coerce(this_arg)
}

/// Whether calling `target` with a primitive `this` boxes it
/// (OrdinaryCallBindThis of a sloppy user function). Strict code and
/// built-ins observe the primitive itself.
pub(crate) fn callee_boxes_primitive_this(target: f64) -> bool {
    let tj = crate::value::JSValue::from_bits(target.to_bits());
    if !tj.is_pointer() {
        return false;
    }
    let mut closure = tj.as_pointer::<ClosureHeader>();
    // Look through bound-function wrappers to the ultimate target — the
    // bound `this` is what reaches it, so its strictness decides.
    for _ in 0..8 {
        if closure.is_null() || !is_closure_ptr(closure as usize) {
            return false;
        }
        if std::ptr::eq(unsafe { (*closure).code() }, BOUND_FUNCTION_FUNC_PTR) {
            let inner = js_closure_get_capture_f64(closure, 0);
            let ij = crate::value::JSValue::from_bits(inner.to_bits());
            if !ij.is_pointer() {
                return false;
            }
            closure = ij.as_pointer::<ClosureHeader>();
            continue;
        }
        break;
    }
    let Some(info) = crate::closure::closure_info(closure) else {
        return false;
    };
    if info.flags & crate::codegen_abi::FN_BUILTIN != 0 {
        return false;
    }
    const PERMANENT_COMPILED: u32 =
        crate::codegen_abi::FN_PERMANENT_IMAGE | crate::codegen_abi::FN_COMPILED_BODY;
    let image_kind = info.flags & (PERMANENT_COMPILED | crate::codegen_abi::FN_NON_STRICT_ORDINARY);
    if image_kind & PERMANENT_COMPILED == PERMANENT_COMPILED {
        // Every permanent compiled user body carries its exact kind in the
        // info record. Synthetic bodies deliberately leave the ordinary bit
        // clear, so neither case needs a registry probe.
        return image_kind & crate::codegen_abi::FN_NON_STRICT_ORDINARY != 0;
    }
    // Runtime-created functions and unloadable images retain the owning
    // compatibility registry because their image metadata is not permanent.
    crate::builtins::function_is_non_strict_ordinary_for_info(info)
}

/// `call`/`apply`/`bind`/`Reflect.apply` supply an EXPLICIT `this`. A concise /
/// object-literal method (and object-literal accessor / symbol method) is
/// lowered with `captures_this` and its reserved (last) capture slot baked to
/// the *defining object* at construction time — so its body reads `this` from
/// that slot, NOT from its `this` parameter. Passing a receiver therefore can't
/// redirect such a method to an explicit receiver: the baked slot wins, and the
/// explicit `this` is silently ignored.
///
/// This is exactly the shape schema/validation libraries (zod's `$constructor`)
/// rely on: `inst[k] = proto[k].bind(inst)` over the prototype's own keys, and
/// `this.m = this.m.bind(this)` in a base-class constructor. Without rebinding,
/// every `inst.clone()` / `inst.check()` / `inst.optional()` ran with `this`
/// pinned to the prototype, dropping the instance — cascading to mis-built
/// schema values downstream.
///
/// Clone the target with its `this` slot rebound to `this_arg` so an explicit
/// receiver is honored. Returns `target` UNCHANGED for:
///   - arrow functions (lexical `this`: they must ignore an explicit receiver,
///     and are born without `CAPTURES_THIS_FLAG`);
///   - non-`captures_this` functions (they already read the `this` parameter);
///   - bound functions and non-closure values
///     (`clone_closure_rebind_this` no-ops on these — it only rewrites a
///     `CAPTURES_THIS` slot).
/// Does [`rebind_explicit_this`] ALLOCATE for this target?
///
/// Only the clone does, and it happens for one shape: a closure that carries
/// `CAPTURES_THIS_FLAG` (never an arrow) and may be re-bound. Everything else —
/// a plain function, an arrow, a bound function, a non-closure value — comes
/// back unchanged, allocation-free. A caller that has GC values in Rust locals
/// can therefore skip rooting them entirely for the common callee, and pay for
/// handles only on the shape that can collect underneath it.
///
/// Kept in step with `clone_closure_rebind_this`'s early-outs by
/// `rebind_predicate_tests` below, which asserts the two agree on every shape.
#[inline]
pub(crate) fn rebind_explicit_this_allocates(target: f64, this_arg: f64) -> bool {
    let bits = target.to_bits();
    if bits & 0xFFFF_0000_0000_0000 != 0x7FFD_0000_0000_0000 {
        return false;
    }
    let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    let header = ptr as *const ClosureHeader;
    // Use the same live-header/info proof as value-call dispatch; a separate shape +
    // page-ownership probe would duplicate its validation.
    let info = crate::closure::get_valid_info(header);
    if info.is_null() {
        return false;
    }
    let raw_count = unsafe { (*header).capture_count };
    if raw_count & CAPTURES_THIS_FLAG == 0 || raw_count & NO_THIS_REBIND_FLAG != 0 {
        return false;
    }
    unsafe { crate::closure::debug_assert_flagged_is_no_arrow(header) };
    let count = crate::closure::real_capture_count(raw_count) as usize;
    count > 0
        && crate::closure::js_closure_get_capture_bits(header, (count - 1) as u32)
            != this_arg.to_bits()
}

#[inline]
pub(crate) fn rebind_explicit_this(target: f64, this_arg: f64) -> f64 {
    // The forwarder is the only call-time rebind point. Once a method's
    // captured receiver matches, dispatch it without allocating another clone.
    if !rebind_explicit_this_allocates(target, this_arg) {
        return target;
    }
    let bits = target.to_bits();
    let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    // Reject the native-handle band BEFORE probing the pointer:
    // Fetch/http/axios/fastify ids (`0x40000+`) are NaN-boxed with POINTER_TAG
    // but are not heap pointers; `clone_closure_rebind_this` would
    // dereference one and SIGSEGV (#4740).
    if crate::value::addr_class::is_handle_band(ptr) {
        return target;
    }
    f64::from_bits(crate::closure::clone_closure_rebind_this(bits, this_arg))
}

/// Fallback target name for [`bound_function_lazy_name`]: the target-name
/// snapshot captured at bind time (capture slot 3) is the no-override sentinel,
/// proved by its untouched base shape (an explicit non-string name is captured
/// as an empty string), so fall back to the target's *declared* name — the func-ptr
/// registry for a closure, or the class registry for a class ref. Both
/// registries are immutable for the life of the program, so resolving them
/// lazily here instead of at bind time is observationally identical.
unsafe fn bound_target_declared_name(target_value: f64) -> String {
    use crate::value::JSValue;
    // A class function object's declared name is its class's.
    if let Some(class_id) = crate::object::class_value::class_value_id(target_value) {
        return crate::object::class_name_for_id(class_id).unwrap_or_default();
    }
    let target_jv = JSValue::from_bits(target_value.to_bits());
    if target_jv.is_pointer() {
        let target_closure = target_jv.as_pointer::<ClosureHeader>();
        if !target_closure.is_null() && is_closure_ptr(target_closure as usize) {
            return crate::builtins::function_name_for_closure(target_closure).unwrap_or_default();
        }
    }
    String::new()
}

/// Lazily synthesize and cache a bound function's `.name`. `ptr` must be a
/// live `BOUND_FUNCTION_FUNC_PTR` closure with no `"name"` entry in its own
/// dynamic-prop table yet (the caller — [`closure_get_dynamic_prop`],
/// `Object.getOwnPropertyDescriptor`, and the console-formatting path — all
/// check that first). Refs #10084: `js_function_bind` no longer builds
/// `"bound " + targetName` or writes it to the dynamic-prop table on every
/// call; that work happens here, once, on first actual `.name` read, and the
/// result is cached via `closure_set_dynamic_prop` so repeat reads are O(1).
///
/// Capture slot 3 holds the raw `Get(Target, "name")` value snapshotted at
/// bind time (a String value, or a non-String sentinel — see
/// `bound_target_declared_name`); capture slot 0 holds the original bind
/// target, used for the declared-name fallback and, transitively, for a
/// chained `f.bind().bind()` (reading slot 3 of an inner bound closure
/// recurses into this same function through `closure_get_dynamic_prop`).
///
/// GC safety: `ptr`'s address must not be trusted across the allocating
/// `js_string_coerce`/`js_string_from_bytes` calls below, so it is rooted and
/// re-derived afterward before the final cache write (mirrors
/// `js_object_get_own_property_descriptor`'s closure arm, #6943).
pub(crate) unsafe fn bound_function_lazy_name(ptr: usize) -> f64 {
    let (name_value, ptr) = bound_function_name_value(ptr);
    crate::closure::closure_define_dynamic_prop(ptr, "name", name_value);
    name_value
}

/// The bound function `ptr`'s `name` value (`"bound " + target name`),
/// built without recording it, and `ptr` after the allocation. For the
/// function's bag birth, which records it as the bag's intrinsic slot: a
/// define from inside the birth would be born a bag of its own first.
#[inline(never)]
pub(crate) unsafe fn bound_function_name_value(ptr: usize) -> (f64, usize) {
    use crate::value::JSValue;

    let scope = crate::gc::RuntimeHandleScope::new();
    let ptr_handle = scope.root_raw_mut_ptr(ptr as *mut u8);
    let (name_value, ptr_raw) = ptr_handle.across_mut::<u8, _>(|| {
        let closure = ptr as *const ClosureHeader;
        let name_hint = if !inline_args_layout(closure).is_some_and(|(_, lazy)| lazy)
            && crate::closure::real_capture_count((*closure).capture_count)
                >= BOUND_FUNCTION_CAPTURES
        {
            js_closure_get_capture_f64(closure, 3)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        let name_ptr = if JSValue::from_bits(name_hint.to_bits()).is_any_string() {
            // ECMA-262 SetFunctionName(F, targetName, "bound"): the prefix is
            // joined to the target name's code units. A name holding a lone
            // surrogate (WTF-8) or other text that is not a Rust `&str` must not read as "" here,
            // or `.name` would be just "bound ".
            let target = scope.root_string_ptr(crate::builtins::js_string_coerce(name_hint));
            let prefix =
                scope.root_string_ptr(crate::string::js_string_from_bytes(b"bound ".as_ptr(), 6));
            prefix.with_const_ptr(|a| {
                target.with_const_ptr(|b| crate::string::js_string_concat(a, b))
            })
        } else {
            let target_name = bound_target_declared_name(js_closure_get_capture_f64(closure, 0));
            let bound_name = format!("bound {target_name}");
            crate::string::js_string_from_bytes(bound_name.as_ptr(), bound_name.len() as u32)
        };
        f64::from_bits(JSValue::string_ptr(name_ptr).bits())
    });
    (name_value, ptr_raw as usize)
}

/// `Function.prototype.bind(thisArg, ...boundArgs)` — create a distinct bound
/// function closure. Captures the target closure value, the bound `this`, and
/// the partial-applied leading arguments in the same allocation. The returned closure uses
/// the BOUND_FUNCTION_FUNC_PTR sentinel; `js_closure_callN` /
/// `js_native_call_value` route it through `dispatch_bound_function`.
///
/// `.name` reads as `"bound " + target.name` and `.length` as
/// `max(0, target.length - boundArgs.length)`, matching Node — but neither is
/// built eagerly for untouched compiled targets. Observable target metadata
/// is snapshotted in the extended layout; `.name`'s `"bound "`
/// string and the `set_builtin_property_attrs` calls a prior version made
/// unconditionally for both are gone from this function entirely — absent a
/// dynamic-prop table entry, a closure's `name`/`length` already default to
/// `{writable:false, enumerable:false, configurable:true}` everywhere they're
/// observed (`enumerate_function`,
/// `js_object_get_own_property_descriptor`, `closure_set_field_by_name`), so
/// those calls were redundant. `.name`'s string is built lazily by
/// `bound_function_lazy_name`, on first actual read. Refs #2840.
/// Snapshot layout: target, bound `this`, inline-argument marker, observable
/// `.name` snapshot, bound length, then arguments. Compact immutable metadata
/// layout omits the two snapshot slots. Resolved intrinsic adapters retain
/// their five metadata slots and append the operand body info.
pub(crate) const BOUND_FUNCTION_CAPTURES: u32 = 5;
/// Untouched compiled targets need target, receiver and argument marker.
/// Their body info and declared name remain immutable after property edits.
const BOUND_FUNCTION_LAZY_CAPTURES: u32 = 3;

/// Derive compact `.length` from immutable target metadata and argument count,
/// or read the bind-time snapshot in slot 4. An exceptional non-u32 length
/// lives as an own property.
///
/// # Safety
/// `closure` is a closure address its caller already proved
/// (`is_closure_ptr`) — every `.length` reader reaches this from inside its
/// closure arm — or that address after the cell moved: the header byte (an
/// evacuated stub reads FORWARDED) is the only re-check.
pub(crate) unsafe fn bound_function_length(closure: usize) -> Option<u32> {
    if !crate::closure::closure_kind_probe(closure) {
        return None;
    }
    let c = closure as *const ClosureHeader;
    if (*c).code() != BOUND_FUNCTION_FUNC_PTR {
        return None;
    }
    bound_length_of(c)
}

/// [`bound_function_length`] of `c`, a live bound function (its body is
/// `BOUND_FUNCTION_FUNC_PTR`): the one reader of the bound layouts'
/// `.length`.
///
/// # Safety
/// `c` is a live, unforwarded bound closure cell.
#[inline]
pub(crate) unsafe fn bound_length_of(c: *const ClosureHeader) -> Option<u32> {
    let count = crate::closure::real_capture_count((*c).capture_count);
    if inline_args_layout(c).is_some_and(|(_, lazy)| lazy) || count == BOUND_FUNCTION_LAZY_CAPTURES
    {
        let target = crate::value::JSValue::from_bits(js_closure_get_capture_f64(c, 0).to_bits())
            .as_pointer::<ClosureHeader>();
        // This layout is born only from a proven compiled target. Its info is
        // immutable even if the target's own length/name change after bind.
        let info = (*target).info.as_ref()?;
        return Some(
            crate::closure::info_length(info)
                .or_else(|| crate::closure::info_arity(info))
                .unwrap_or(0)
                .saturating_sub(inline_args_layout(c).map_or(0, |(n, _)| n as u32)),
        );
    }
    if count < BOUND_FUNCTION_CAPTURES {
        return None;
    }
    let v = crate::value::JSValue::from_bits(js_closure_get_capture_f64(c, 4).to_bits());
    v.is_number().then(|| v.as_number() as u32)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_function_bind(
    target_value: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    use crate::value::JSValue;
    let target = JSValue::from_bits(target_value.to_bits());
    if args_len <= 1 && target.is_pointer() {
        let closure = target.as_pointer::<ClosureHeader>();
        // A boxed callable uses the same live-header/body admission as calls.
        // The property-bag probe additionally classified heap generation and
        // shape before this independent birth-shape proof.
        let info = crate::closure::get_valid_info(closure);
        if !info.is_null() {
            // The same birth-shape metadata proof used by the observable
            // path below, before any roots, receiver probes or allocations.
            // Object receivers also need no boxing for ordinary bodies.
            if info
                .as_ref()
                .is_some_and(|info| info.flags & crate::codegen_abi::FN_COMPILED_BODY != 0)
                && crate::closure::shape::is_plain_base_shape((*closure).shape_id)
            {
                let receiver = if args_len == 0 || args_ptr.is_null() {
                    crate::value::TAG_UNDEFINED
                } else {
                    (*args_ptr).to_bits()
                };
                let this = JSValue::from_bits(receiver);
                if (*info).flags & crate::codegen_abi::FN_NON_STRICT_ORDINARY != 0
                    && !(this.is_undefined()
                        || this.is_null()
                        || (this.is_pointer()
                            && crate::symbol::js_is_symbol(f64::from_bits(receiver)) == 0)
                        || crate::object::class_ref_id(f64::from_bits(receiver)).is_some())
                {
                    return function_bind_observable(target_value, args_ptr, args_len);
                }
                // The fixed birth shares the nursery bump and collecting
                // installer, and roots only when that bump refuses.
                let bound = crate::closure::alloc::closure_alloc_bound_function(
                    target_value.to_bits(),
                    receiver,
                    &[],
                );
                return f64::from_bits(JSValue::pointer(bound as *mut u8).bits());
            }
        }
    }
    function_bind_observable(target_value, args_ptr, args_len)
}

/// BoundFunctionCreate (10.4.1.3) of a callable Proxy, then `length` and `name`
/// (20.2.3.2 steps 4-10): every read of the target runs its traps. The bound
/// `this` stays as given: the target's own [[Call]] boxes it.
#[inline(never)]
unsafe fn bind_proxy(target: f64, args_ptr: *const f64, args_len: usize) -> f64 {
    use crate::value::JSValue;
    let args = if args_len == 0 || args_ptr.is_null() {
        &[][..]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let args = scope.root_nanbox_f64_slice(args);
    let partial = args.get(1..).unwrap_or_default();
    let prototype = crate::object::js_object_get_prototype_of(target.get_nanbox_f64());
    let prototype = scope.root_nanbox_f64(prototype);
    let read = |name: &str| {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = f64::from_bits(JSValue::string_ptr(key).bits());
        let target = target.get_nanbox_f64();
        crate::proxy::js_reflect_get(target, key, target)
    };
    let length_key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
    let length_key = f64::from_bits(JSValue::string_ptr(length_key).bits());
    let has_length = crate::object::js_object_has_own(target.get_nanbox_f64(), length_key);
    let length = if crate::value::js_is_truthy(has_length) != 0 {
        let length = JSValue::from_bits(read("length").to_bits());
        if length.is_number() && !length.as_number().is_nan() {
            (length.as_number().trunc() - partial.len() as f64).max(0.0)
        } else {
            0.0
        }
    } else {
        0.0
    };
    let mut name = read("name");
    if !JSValue::from_bits(name.to_bits()).is_any_string() {
        let empty = crate::string::js_string_from_bytes(b"".as_ptr(), 0);
        name = f64::from_bits(JSValue::string_ptr(empty).bits());
    }
    let mut captures = Vec::with_capacity(5 + partial.len());
    captures.extend_from_slice(&[
        target.get_nanbox_f64().to_bits(),
        args.first().map_or(crate::value::TAG_UNDEFINED, |this| {
            this.get_nanbox_f64().to_bits()
        }),
        inline_args_marker(partial.len(), false),
        name.to_bits(),
        JSValue::number(length).bits(),
    ]);
    captures.extend(partial.iter().map(|arg| arg.get_nanbox_f64().to_bits()));
    let bound = crate::closure::js_closure_alloc_init_boxed(
        &crate::closure::BOUND_FUNCTION_INFO,
        crate::codegen_abi::checked_closure_capture_count(captures.len()),
        captures.as_ptr(),
    );
    let bound = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(bound as i64));
    let cell = || crate::value::js_nanbox_get_pointer(bound.get_nanbox_f64()) as usize;
    if length > u32::MAX as f64 {
        crate::closure::closure_define_dynamic_prop(cell(), "length", length);
    }
    let own = crate::object::class_value::base_function_prototype(Some(cell()));
    let prototype = prototype.get_nanbox_f64().to_bits();
    if prototype != own.to_bits() {
        crate::closure::closure_set_static_prototype(cell(), prototype);
    }
    bound.get_nanbox_f64()
}

/// Observable metadata, partial arguments, built-ins and sloppy receiver
/// boxing retain the spec-ordered rooted birth. Kept out of the common frame.
#[inline(never)]
unsafe fn function_bind_observable(
    target_value: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    use crate::value::JSValue;

    let target_jv = JSValue::from_bits(target_value.to_bits());
    // One representation proof also answers callable for a closure. Do not
    // classify the same function again through value_is_callable below.
    let closure_target =
        target_jv.is_pointer() && is_closure_ptr(target_jv.as_pointer::<ClosureHeader>() as usize);
    // Spec brand check: `Function.prototype.bind` on a non-callable receiver
    // throws a TypeError. A callable Proxy is bound like a function; other
    // callable non-closures (small native function handles) keep the prior
    // conservative pass-through — they can't be wrapped in a BOUND_FUNCTION
    // closure yet.
    if !closure_target && !crate::object::value_is_callable(target_value) {
        let message = b"Bind must be called on a function";
        let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg));
    }
    // A target that is neither a closure (a class function object is one) nor
    // a Proxy is a callable native handle, which retains the existing
    // conservative pass-through until it uses the bound-closure
    // representation. A class is always its function object (P3 B4a: no
    // 0x7FFE class word reaches `bind`).
    if !closure_target {
        if crate::proxy_hooks::proxy_is_proxy(target_value) == 1 {
            return bind_proxy(target_value, args_ptr, args_len);
        }
        return target_value;
    }

    // Body metadata is immutable image data, so this descriptor survives
    // every moving collection below. Share it across metadata reads and
    // native-adapter admission; ordinary compiled and bound-method bodies
    // do not need to read a second receiver operand for resolution.
    let target_info = (*target_jv.as_pointer::<ClosureHeader>()).info;

    // Root the bind target across every allocating call below (`this`
    // boxing, `Get(Target, "name")` — which may run a user getter — the
    // partial-args array, and the bound closure itself) so none of them can
    // leave a stale address in the bound closure's own capture slots after a
    // copying minor.
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_h = scope.root_nanbox_f64(target_value);
    // The arguments (`thisArg, ...boundArgs`) are read after steps below that
    // can collect (receiver boxing, the `name` getter, the bound-arguments
    // array), and the caller's buffer is plain memory the collector never
    // rewrites: hold them in handles from the start. The common
    // `bind(thisArg)` has no partial arguments, so no list is allocated.
    let args = if args_len == 0 || args_ptr.is_null() {
        &[][..]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    let this_h = scope.root_nanbox_f64(
        args.first()
            .copied()
            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED)),
    );
    let partial_handles = if args.len() > 1 {
        scope.root_nanbox_f64_slice(&args[1..])
    } else {
        crate::gc::RootedSlice::new()
    };

    // BoundFunctionCreate snapshots [[Prototype]] before observable metadata.
    let prototype = target_h
        .across_nanbox(|| crate::object::js_object_get_prototype_of(target_h.get_nanbox_f64()))
        .0;
    let prototype_h = scope.root_nanbox_f64(prototype);

    // Coercion consumes the original thisArg; reuse its root for the result.
    // Partial arguments remain independent roots throughout.
    let bound_this = coerce_call_this(target_h.get_nanbox_f64(), this_h.get_nanbox_f64());
    this_h.set_nanbox_f64(bound_this);
    crate::gc::collection_point("function_bind.coerced");

    // The birth shape proves name and length are untouched own data
    // properties. For a compiled body their values are immutable body facts;
    // use those facts instead of probing its property bag and metadata readers.
    let declared_metadata = {
        let target =
            JSValue::from_bits(target_h.get_nanbox_f64().to_bits()).as_pointer::<ClosureHeader>();
        (*target).shape_id == crate::closure::shape::birth_shape_for_body(target_info)
            && !target_info.is_null()
            && (*target_info).flags & crate::codegen_abi::FN_COMPILED_BODY != 0
    };
    // Partial arguments share this helper, keeping the zero-argument entry a
    // constant-size bump. A plain birth shape still proves immutable metadata;
    // install the rooted partials directly without a JS array or metadata bag.
    if declared_metadata
        && partial_handles.len() <= 4
        && (*target_info).flags & (FN_ASYNC | FN_GENERATOR | FN_ASYNC_GENERATOR) == 0
    {
        let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&partial_handles);
        let bound = crate::closure::alloc::closure_alloc_bound_function(
            target_h.get_nanbox_f64().to_bits(),
            this_h.get_nanbox_f64().to_bits(),
            &args,
        );
        return f64::from_bits(JSValue::pointer(bound as *mut u8).bits());
    }
    // HasOwnProperty(length), then Get(length), precede Get(name). A getter
    // may change the target's name, so the name proof is checked again below.
    let target_len_f = if declared_metadata {
        crate::closure::info_length(&*target_info)
            .or_else(|| crate::closure::info_arity(&*target_info))
            .unwrap_or(0) as f64
    } else {
        let target =
            JSValue::from_bits(target_h.get_nanbox_f64().to_bits()).as_pointer::<ClosureHeader>();
        if crate::object::has_own_helpers::closure_own_key_present(target as usize, "length") {
            let value = crate::closure::closure_get_dynamic_prop(target as usize, "length");
            let value = JSValue::from_bits(value.to_bits());
            if value.is_number() {
                value.as_number()
            } else {
                0.0
            }
        } else {
            0.0
        }
    };

    // Spec step 12-13: `Get(Target, "name")` must run now, synchronously — a
    // target whose `name` getter throws must fail `bind()` itself (Test262
    // bind/instance-name-error.js), not a later `.name` read on the bound
    // function. A class target has no analogous accessor path, so
    // TAG_UNDEFINED (the "no override" sentinel `bound_function_lazy_name`
    // recognizes via `bound_target_declared_name`) is captured directly. This
    // is the ONLY work `.name` does at bind time now — see
    // `bound_function_lazy_name` for the deferred "bound " + name build.
    // An untouched base Function shape proves its intrinsic name has no
    // override, accessor or deletion. Its immutable body name can keep the
    // existing lazy snapshot; an actual own name still runs Get now.
    let declared_name = {
        let target =
            JSValue::from_bits(target_h.get_nanbox_f64().to_bits()).as_pointer::<ClosureHeader>();
        (*target).shape_id == crate::closure::shape::birth_shape_for_body(target_info)
            && target_info.as_ref().map(|info| info.code)
                != Some(crate::closure::BOUND_FUNCTION_FUNC_PTR)
    };
    let name_hint = if !declared_name {
        target_h
            .across_nanbox(|| {
                let tclosure =
                    JSValue::from_bits(target_h.get_nanbox_f64().to_bits()).as_pointer::<u8>();
                crate::closure::closure_get_dynamic_prop(tclosure as usize, "name")
            })
            .0
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    // `name_hint` may itself be a heap string pointer (a real `Get(Target,
    // "name")` result) — root it too, or it would go stale across the
    // partial-args array / bound-closure allocations below, and we'd write a
    // dangling capture slot 3 (exactly the "lazily-derived name retains a
    // stale address" failure mode this fix must avoid).
    // Get(Target, name) yields an empty bound-name suffix for a non-string.
    let name_hint = if !declared_name && !JSValue::from_bits(name_hint.to_bits()).is_any_string() {
        let empty = crate::string::js_string_from_bytes(b"".as_ptr(), 0);
        f64::from_bits(JSValue::string_ptr(empty).bits())
    } else {
        name_hint
    };
    let name_h = scope.root_nanbox_f64(name_hint);
    crate::gc::collection_point("function_bind.named");

    let bound_arg_count = partial_handles.len();

    let target_len_f = if target_len_f.is_nan() {
        0.0
    } else {
        target_len_f.trunc()
    };
    let bound_len = (target_len_f - bound_arg_count as f64).max(0.0);
    // The common case — a finite length that fits a u32 — rides in capture 4
    // (`bound_function_length`), so a bind leaves no side-table entry behind
    // for the next minor to prune. Anything else stays an own `length`.
    let len_in_capture = bound_len.is_finite() && bound_len <= u32::MAX as f64;

    let resolved = if target_info
        .as_ref()
        .is_some_and(|info| info.flags & crate::closure::FN_BUILTIN != 0)
    {
        super::bound_intrinsic::resolve(target_info, &this_h, bound_arg_count)
    } else {
        None
    };

    // Keep the shape's two internal-slot widths constant at their birth
    // sites. Ordinary binds retain their five-slot installer specialization.
    // Read rooted values after allocation, which may move their cells.
    let bound = if let Some(resolved) = resolved {
        let length = if len_in_capture {
            JSValue::number(bound_len).bits()
        } else {
            crate::value::TAG_UNDEFINED
        };
        super::bound_intrinsic::allocate(resolved, &target_h, &this_h, &name_h, length)
    } else {
        let len_bits = if len_in_capture {
            JSValue::number(bound_len).bits()
        } else {
            crate::value::TAG_UNDEFINED
        };
        // Snapshot metadata and all partial arguments in the same managed
        // allocation. The installer roots these initialized values on refusal.
        let mut captures = Vec::with_capacity(5 + bound_arg_count);
        captures.extend_from_slice(&[
            target_h.get_nanbox_f64().to_bits(),
            this_h.get_nanbox_f64().to_bits(),
            inline_args_marker(bound_arg_count, false),
            name_h.get_nanbox_f64().to_bits(),
            len_bits,
        ]);
        captures.extend(partial_handles.iter().map(|h| h.get_nanbox_f64().to_bits()));
        let bound = crate::closure::js_closure_alloc_init_boxed(
            &crate::closure::BOUND_FUNCTION_INFO,
            crate::codegen_abi::checked_closure_capture_count(captures.len()),
            captures.as_ptr(),
        ) as *mut ClosureHeader;
        bound
    };
    // Installing fresh captures cannot collect. The only remaining
    // allocation is the exceptional own length property, so only that arm
    // needs a root for the newly allocated bound closure.
    let bound = if !len_in_capture {
        let bound_h = scope.root_raw_mut_ptr(bound);
        bound_h.with_mut_ptr(|bound: *mut ClosureHeader| {
            crate::closure::closure_define_dynamic_prop(
                bound as usize,
                "length",
                f64::from_bits(JSValue::number(bound_len).bits()),
            )
        });
        bound_h.with_mut_ptr(|bound: *mut ClosureHeader| bound)
    } else {
        bound
    };
    let bound_h = scope.root_raw_mut_ptr(bound);
    let default_proto = crate::object::class_value::base_function_prototype(Some(
        bound_h.with_mut_ptr(|bound: *mut ClosureHeader| bound as usize),
    ))
    .to_bits();
    let prototype = prototype_h.get_nanbox_f64().to_bits();
    if prototype != default_proto {
        bound_h.with_mut_ptr(|bound: *mut ClosureHeader| {
            crate::closure::closure_set_static_prototype(bound as usize, prototype);
        });
    }
    let bound = bound_h.with_mut_ptr(|bound: *mut ClosureHeader| bound);
    f64::from_bits(JSValue::pointer(bound as *mut u8).bits())
}

/// Keepalive anchor for the `js_function_bind` symbol. The auto-optimize
/// whole-program LLVM rebuild dead-strips `#[unsafe(no_mangle)]` fns that are only
/// referenced from generated `.o` / other crates; this `#[used]` static
/// survives the bitcode pipeline. See project_auto_optimize_keepalive_3320.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_FUNCTION_BIND: unsafe extern "C" fn(f64, *const f64, usize) -> f64 =
    js_function_bind;

/// Read inherited function methods as ordinary, unbound property values.
/// `call`, `apply`, and `bind` must retain their Function.prototype identity
/// and accept a receiver supplied by the eventual call (#11175). Other
/// legacy function-method fallbacks still use a bound native-method wrapper.
pub(crate) unsafe fn reify_function_method_value(receiver: f64, method: &'static [u8]) -> f64 {
    if matches!(method, b"call" | b"apply" | b"bind") {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let proto = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
            receiver.get_nanbox_f64(),
        ));
        if proto.get_nanbox_u64() == crate::value::TAG_NULL {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let key = crate::string::js_string_from_bytes(method.as_ptr(), method.len() as u32);
        let key = crate::value::js_nanbox_string(key as i64);
        // Reflect.get preserves the original function as `this` if the
        // inherited slot has been replaced with an accessor.
        return crate::proxy::js_reflect_get(
            proto.get_nanbox_f64(),
            key,
            receiver.get_nanbox_f64(),
        );
    }
    let closure = js_closure_alloc(&crate::closure::BOUND_METHOD_INFO, 3);
    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    js_closure_set_capture_f64(closure, 0, receiver);
    crate::closure::closure_set_capture_word(closure, 1, method.as_ptr() as i64);
    crate::closure::closure_set_capture_word(closure, 2, method.len() as i64);
    // `.name` = the method name so `typeof v === "function"` and `v.name`
    // read back sensibly (e.g. `"bind"`).
    if let Ok(name) = std::str::from_utf8(method) {
        crate::object::set_bound_native_closure_name(closure, name);
        // Spec `.length` of the Function.prototype methods: call/bind take
        // `(thisArg, ...)` → 1, apply `(thisArg, argArray)` → 2. Built-in
        // methods are also not constructors — `new (f.apply)` is a TypeError
        // and they expose no own `.prototype`.
        let len = match name {
            "apply" => 2,
            "call" | "bind" => 1,
            _ => 0,
        };
        crate::object::set_builtin_closure_length(closure as usize, len);
        crate::object::set_builtin_closure_non_constructable(closure as usize);
    }
    f64::from_bits(crate::value::JSValue::pointer(closure as *mut u8).bits())
}

#[cfg(test)]
mod rebind_predicate_tests {
    use super::*;

    // Distinct bodies on purpose: two `extern "C"` bodies with identical
    // machine code can be folded to one address by the linker, and the test
    // wants genuinely different bodies.
    extern "C" fn arrow_probe(
        _closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        1.0
    }

    extern "C" fn method_probe(
        _closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        2.0
    }

    static ARROW_PROBE: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
        arrow_probe as crate::codegen_abi::JsBody0<ClosureHeader>,
    )
    .with_flags(crate::closure::FN_ARROW);
    static METHOD_PROBE: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
        method_probe as crate::codegen_abi::JsBody0<ClosureHeader>,
    );

    fn closure_value(body: &'static crate::closure::JsFunctionInfo, capture_count: u32) -> f64 {
        let closure = crate::closure::js_closure_alloc(body, capture_count);
        f64::from_bits(crate::value::JSValue::pointer(closure as *mut u8).bits())
    }

    /// The predicate exists to let `Reflect.apply` skip rooting when nothing
    /// can collect, so it has to answer exactly the question
    /// `rebind_explicit_this` answers with its clone: saying "no" where the
    /// rebind allocates is a rooting hole, and saying "yes" everywhere is the
    /// per-call cost it was written to avoid.
    #[test]
    fn the_predicate_agrees_with_what_the_rebind_actually_does() {
        let receiver = f64::from_bits(crate::value::TAG_UNDEFINED);
        let method_body = &METHOD_PROBE;
        let arrow_body = &ARROW_PROBE;

        // The one shape that clones, and the shapes that look like it but
        // return the target untouched.
        let method = closure_value(method_body, CAPTURES_THIS_FLAG | 1);
        let already_bound = closure_value(method_body, CAPTURES_THIS_FLAG | 1);
        {
            crate::closure::js_closure_set_capture_f64(
                crate::value::js_nanbox_get_pointer(method) as *mut ClosureHeader,
                0,
                42.0,
            );
            crate::closure::js_closure_set_capture_f64(
                crate::value::js_nanbox_get_pointer(already_bound) as *mut ClosureHeader,
                0,
                receiver,
            );
        }
        let cases = [
            (
                "method whose captured receiver already matches",
                already_bound,
                false,
            ),
            ("concise method with a reserved `this`", method, true),
            (
                // As codegen births it: the slot without the flag.
                "arrow with a captured this",
                closure_value(arrow_body, 1),
                false,
            ),
            (
                "generator step closure (no rebind)",
                closure_value(method_body, CAPTURES_THIS_FLAG | NO_THIS_REBIND_FLAG | 1),
                false,
            ),
            (
                "captures `this` but has no capture slots",
                closure_value(method_body, CAPTURES_THIS_FLAG),
                false,
            ),
            ("plain closure", closure_value(method_body, 0), false),
            ("a plain number", 42.0, false),
            (
                "undefined",
                f64::from_bits(crate::value::TAG_UNDEFINED),
                false,
            ),
        ];
        for (what, value, clones) in cases {
            let rebound_differs =
                rebind_explicit_this(value, receiver).to_bits() != value.to_bits();
            assert_eq!(
                rebound_differs,
                clones,
                "premise: {what} must {} clone",
                if clones { "" } else { "not" }
            );
            assert_eq!(
                rebind_explicit_this_allocates(value, receiver),
                rebound_differs,
                "{what}: the predicate and the rebind must agree"
            );
        }
    }
}

#[cfg(test)]
mod function_method_value_tests;
