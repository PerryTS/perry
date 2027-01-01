//! Dynamic value-call entry points, each taking the receiver after the
//! function: `js_native_call_value` (the generic NaN-boxed callee
//! dispatcher), `js_closure_call_array` (any argument count) and the
//! spread-apply bridge `js_closure_call_apply_with_spread`; plus the V8
//! trampoline adapter `js_closure_v8_callback`.

use super::*;

/// Call a JavaScript function value with variable arguments
/// This is the native implementation for dynamic function dispatch.
/// func_value: NaN-boxed f64 containing a closure pointer
/// args_ptr: pointer to array of f64 arguments
/// args_len: number of arguments
/// Returns the result as f64
///
/// NOTE: This function is named js_native_call_value to avoid symbol collision
/// with js_call_value in perry-jsruntime which handles V8 JavaScript values.
// A dynamically-dispatched closure can throw into a generated caller's catch
// landing pad. Keep this value-call bridge unwind-capable just like
// `js_native_call_method`; otherwise debug/static runtime builds install an
// abort-on-unwind guard here and Linux aborts before the landing pad is reached.
// #8479: NOT `C-unwind`. The runtime is built `panic=abort` and JS throws
// travel as a raw Itanium `_Unwind_Exception` that must step THROUGH these
// frames untouched (see `crate::eh` and the panic=abort rationale in the
// workspace Cargo.toml). Marking a frame `extern "C-unwind"` in a
// panic=abort crate does not enable that — it makes rustc wrap the call in
// an abort-on-unwind landing pad, which is exactly the RFC-2945 guard a JS
// throw trips ("panic in a function that cannot unwind"). #8416 introduced
// the first two such guards here; #8464 added ~40 more and measurably
// regressed main (+20 gap crashes, gc-stress) before being reverted.
/// Call function value `func_value` with receiver `this`
/// (`JsThis::UNDEFINED` for a plain call) and `args_len` arguments at
/// `args_ptr`: what `func.call(this, ...args)` does.
///
/// # Safety
/// `func_value` and `this` must be live JavaScript values, and `args_ptr` must point to
/// `args_len` live values.
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_native_call_value(
    func_value: f64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe { native_call_value_this_impl(func_value, this, args_ptr, args_len) }
}

// Debug/test static archives transport Perry exceptions with Rust unwinding,
// so this outer value-call boundary must permit them to reach an interpreted
// caller's catch handler. Production keeps the plain-C wrapper above (#8479).
#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_value(
    func_value: f64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe { native_call_value_this_impl(func_value, this, args_ptr, args_len) }
}

/// Call function value `func_value` with receiver `this` and `args_len`
/// arguments at `args_ptr`: the one value-call dispatcher, for runtime callers.
///
/// This calls the exported `js_native_call_value` instead of inlining the
/// dispatcher: the runtime has over a hundred callers, and inlining the whole
/// dispatch into each of them grew every linked program by ~190 KB.
#[inline(always)]
pub(crate) unsafe fn native_call_value_this(
    func_value: f64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe { js_native_call_value(func_value, this, args_ptr, args_len) }
}

/// [`native_call_value_this`] when `func_value` is a function that the
/// dispatcher enters directly: a body with a call entry, no rest or
/// `arguments` parameter, and no captured `this` to rebind. `None`, having
/// called nothing, for any other value.
///
/// # Safety
/// `args` holds live JS values.
#[inline]
pub(crate) unsafe fn call_direct_body(
    func_value: f64,
    this: crate::closure::JsThis,
    args: &[f64],
) -> Option<f64> {
    use crate::closure::{CAPTURES_THIS_FLAG, FN_REST_MASK};
    let value = crate::value::JSValue::from_bits(func_value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let closure = value.as_pointer::<ClosureHeader>();
    let info = crate::closure::closure_info(closure)?;
    if info.flags & FN_REST_MASK != 0
        || !crate::closure::has_direct_call_body(info)
        || (*closure).capture_count & CAPTURES_THIS_FLAG != 0
    {
        return None;
    }
    let entry = info.call_entry()?;
    Some(crate::closure::body_call::call_entry_plain_slice(
        closure, entry, this, args,
    ))
}

/// The dispatcher body, inlined only into the two `js_native_call_value`
/// definitions (one per panic strategy).
#[inline(always)]
unsafe fn native_call_value_this_impl(
    func_value: f64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let args = if args_ptr.is_null() || args_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    super::explicit_this::call_with_explicit_this(
        func_value,
        this.as_f64(),
        args,
        super::explicit_this::ReceiverBinding::AsGiven,
    )
}

/// Dispatch a call whose receiver and capture binding have already been
/// prepared by the single explicit-this forwarder.
pub(super) unsafe fn dispatch_explicit_this_call(
    func_value: f64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    use crate::value::JSValue;

    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if let Some(result) =
        crate::web_ffi::members::call_page(func_value, this.as_f64(), args_ptr, args_len, false)
    {
        return result;
    }

    let jsval = JSValue::from_bits(func_value.to_bits());

    // ES class constructors have [[Construct]] but no [[Call]]. ClassRefs use
    // Perry's INT32-tagged constructor representation, so letting one fall
    // into the legacy raw-pointer path below reinterprets the tag bits as a
    // ClosureHeader address. A direct `C()` must instead throw TypeError.
    if (func_value.to_bits() >> 48) == 0x7FFE {
        throw_not_callable();
    }

    // The body's own record excludes Proxy, native-export, no-op prototype
    // and constructor forwarding before any of those classifications.
    let value_info = if jsval.is_pointer() {
        crate::closure::closure_info(jsval.as_pointer::<ClosureHeader>())
    } else {
        None
    };
    if let Some(info) = value_info
        && crate::closure::has_direct_call_body(info)
    {
        return call_closure_body(
            jsval.as_pointer(),
            Some(info),
            info.code,
            this,
            args_ptr,
            args_len,
        );
    }

    if value_info.is_some_and(|info| info.code == BOUND_FUNCTION_FUNC_PTR) {
        let args = if args_ptr.is_null() || args_len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(args_ptr, args_len)
        };
        return dispatch_bound_function(jsval.as_pointer(), args);
    }

    // #3656: a Proxy value invoked as a function dispatches through its `apply`
    // trap (or, absent a trap, forwards to the target). The compiler emits a
    // `ProxyApply` node when it can statically prove the callee is a proxy, but
    // indirect callees (e.g. `record.proxy()` off a `Proxy.revocable` result)
    // reach this generic value-call path with no static hint. Proxy ids encode
    // to small pointers, so real heap closures early-out of `js_proxy_is_proxy`.
    if crate::proxy_hooks::proxy_is_proxy(func_value) == 1 {
        // The argument array's allocation and every push can collect: the
        // arguments, the receiver and the callee are rooted first, and each
        // argument is read from its root when it is pushed.
        let scope = crate::gc::RuntimeHandleScope::new();
        let _buffer = unsafe { scope.hold_buffer(args_ptr, args_len) };
        let args = unsafe { scope.root_args_raw(args_ptr, args_len) };
        let callee = scope.root_nanbox_f64(func_value);
        let receiver = scope.root_nanbox_f64(this.as_f64());
        // A collection in the array allocation happens before the array
        // exists: the named point stands for it.
        crate::gc::collection_point("value_call.proxy_args.alloc");
        let mut a = crate::array::js_array_alloc(0);
        for i in 0..args.len() {
            a = crate::array::js_array_push_f64(a, args.at(i));
        }
        let arr_box = f64::from_bits(0x7FFD_0000_0000_0000 | (a as u64 & 0x0000_FFFF_FFFF_FFFF));
        return crate::proxy_hooks::proxy_apply(
            callee.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            arr_box,
        );
    }

    // Dynamic `super()` for `class X extends <runtime value holding
    // events.EventEmitter>` (an import alias `import { EventEmitter as E }` or a
    // local `const E = EventEmitter`): the parent is a bound-native EventEmitter
    // export reached through a runtime value, so codegen's compile-time
    // extends-NAME machinery — which emits `js_event_emitter_subclass_init` for
    // the direct `class X extends EventEmitter` form (#5137) — never fires, and
    // `js_register_class_parent_dynamic` early-returns for bound native parents.
    // The dynamic super lowering (expr/this_super_call.rs) dispatches the parent
    // VALUE here with `this` = the fresh subclass instance. Run node's
    // `EventEmitter.init` on that instance, exactly as the direct form does;
    // `this.setMaxListeners(…)`/`.on`/`.emit` resolve on the shared prototype.
    // Routed through the armed ops table (see `nm_namespace_hooks`): the
    // probe can only match a bound native callable, which exists only once
    // `callable_exports` minted one (arming the table).
    if let Some(ops) = crate::object::nm_ee_ops()
        && let Some(result) =
            unsafe { (ops.ee_dynamic_super)(func_value, this, args_ptr, args_len) }
    {
        return result;
    }

    // Get the closure pointer from the value
    // For native compilation, function values are stored as NaN-boxed pointers
    let closure: *const ClosureHeader = if jsval.is_pointer() {
        jsval.as_pointer()
    } else if jsval.is_undefined() || jsval.is_null() {
        // TAG_UNDEFINED, TAG_NULL are not callable
        return f64::from_bits(JSValue::undefined().bits());
    } else if is_primitive_never_callable(func_value.to_bits()) {
        // A string (heap or inline), a boolean, a BigInt or a NaN is a
        // NaN-boxed word, so the `is_nan()` arm below used to answer
        // `undefined` for it: `Object.name(o)` (the value "Object") returned
        // undefined. EvaluateCall throws a TypeError for every value that is
        // not callable (ECMA-262 13.3.6.2 step 4, 7.2.3 IsCallable).
        throw_not_callable();
    } else if func_value.is_nan() {
        // Runtime-internal words (hole, TDZ, the by-name markers) and native
        // handles: not values a call of a primitive produces.
        return f64::from_bits(JSValue::undefined().bits());
    } else {
        // A genuine double (bits outside the NaN-box tag space) is never
        // callable — `fn.length()` must throw a TypeError, not get
        // reinterpreted as a raw pointer. Raw-i64 heap pointers (top 16 bits
        // zero) keep the legacy pointer treatment below.
        let bits = func_value.to_bits();
        let top = (bits >> 48) & 0x7FFF;
        if (top != 0 && (top & 0x7FF8) != 0x7FF8) || top == 0x7FFF || top == 0x7FFC {
            throw_not_callable();
        }
        // A subnormal Number has the shape of a raw pointer: the closure probe
        // proves ownership before anything reads the cell.
        if bits != 0 && !crate::closure::is_closure_ptr(bits as usize) {
            throw_not_callable();
        }
        bits as *const ClosureHeader
    };

    if closure.is_null() {
        // Return undefined for null/invalid closures
        return f64::from_bits(JSValue::undefined().bits());
    }

    // Refs #421: when the closure body declares more params than the call site
    // provides, pad with TAG_UNDEFINED before dispatch. Without this, the
    // dispatch transmutes func_ptr to a lower-arity signature and the closure
    // body reads garbage for the missing slots — `c.text('hi')` (1 arg)
    // dispatching to a `(text, arg, headers)` arrow read the `headers` slot
    // from random stack memory, which evaluated truthy and fell into the
    // slow-path `#newResponse` chain that ended in `(number).set is not a
    // function`. Closures with rest params (`(a, ...rest) => …`) have their
    // own path (`dispatch_rest_bundled`) which already pads.
    let info = if jsval.is_pointer() {
        value_info
    } else {
        crate::closure::closure_info(closure)
    };
    let func_ptr = info.map_or(std::ptr::null(), |info| info.code);
    // %Function.prototype% is itself callable: it accepts any arguments and
    // returns `undefined` (ECMA-262 20.2.3). It is stored as a plain object,
    // so it lands here with no valid func_ptr — short-circuit before the
    // not-callable throw.
    if func_ptr.is_null() && crate::object::is_function_prototype_object_value(func_value) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // W2 (Next.js app-page-turbo): a class-object (OBJECT_TYPE_CLASS) can reach
    // the value-call path — e.g. `new s.RequestCookies(headers)` where the
    // dynamic callee `s.RequestCookies` resolves (through a webpack lazy-export
    // getter) to a class object, but the construct site lowered to a call rather
    // than routing to `js_new_function_construct`. Calling a class object has
    // exactly one sensible meaning — construct it — so do that here instead of
    // `throw_not_callable` (which surfaces as "value is not a function").
    if func_ptr.is_null() && crate::object::is_class_object_value(func_value) {
        // W4 experiment: a 0-arg call of a class object is most likely a
        // new-expression CALLEE RESOLUTION (`new s.RequestCookies(headers)` whose
        // member callee eval'd as a 0-arg call). Returning the class object lets
        // the OUTER `new` construct it with the real args. A call WITH args is a
        // direct construct.
        if args_len == 0 {
            return f64::from_bits(func_value.to_bits());
        }
        return crate::object::js_new_function_construct(func_value, args_ptr, args_len);
    }
    call_closure_body(closure, info, func_ptr, this, args_ptr, args_len)
}

/// Is `bits` a primitive JS value that IsCallable (ECMA-262 7.2.3) rejects
/// whatever its payload: a string (heap or inline), a boolean, a BigInt or a
/// Number. A raw 64-bit heap pointer (top 16 bits zero) is no JS value and is
/// not answered here.
#[inline]
pub(crate) fn is_primitive_never_callable(bits: u64) -> bool {
    let v = crate::value::JSValue::from_bits(bits);
    v.is_any_string() || v.is_bool() || v.is_bigint() || (v.is_number() && bits >> 48 != 0)
}

/// [`call_compiled_closure_this`] for a caller that already holds the
/// closure's body `info` (a shape's ConstFn lane names it): no info read or
/// validation of the closure cell.
///
/// # Safety
/// `closure` is a live closure of `info`, with a compiled body or a real
/// non-constructor builtin body (see [`crate::closure::has_direct_call_body`]);
/// `args_ptr` holds `args_len` values.
#[inline]
pub(crate) unsafe fn call_compiled_body_this(
    closure: *const ClosureHeader,
    info: &'static crate::closure::JsFunctionInfo,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    call_closure_body(closure, Some(info), info.code, this, args_ptr, args_len)
}

/// The arity-padding / rest-bundling tail of a value call, once the callee is
/// known to be a closure with a body.
#[inline(always)]
unsafe fn call_closure_body(
    closure: *const ClosureHeader,
    info: Option<&crate::closure::JsFunctionInfo>,
    func_ptr: *const u8,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    #[cfg(perry_cteval_runner)]
    if let Some(info) = info {
        cteval_callee!("call_closure_body", info);
    }
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let arg_at = |i: usize| -> f64 {
        if i < args_len && !args_ptr.is_null() {
            *args_ptr.add(i)
        } else {
            undef
        }
    };

    if func_ptr == crate::object::global_this_array_thunk as *const u8 {
        if args_len == 1 {
            let arr = crate::array::js_array_constructor_single(arg_at(0));
            return crate::value::js_nanbox_pointer(arr as i64);
        }
        let arr = crate::array::js_array_alloc(args_len as u32);
        (*arr).length = args_len as u32;
        for i in 0..args_len {
            crate::array::js_array_set_f64(arr, i as u32, arg_at(i));
        }
        return crate::value::js_nanbox_pointer(arr as i64);
    }

    // Retain the legacy null-buffer padding contract. Ordinary callers hand
    // us a valid slice; that slice goes directly to the body's one dispatcher.
    if args_ptr.is_null() && args_len != 0 {
        let args = vec![undef; args_len];
        return dispatch_body_args(closure, info, this, &args);
    }
    let args = if args_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };
    dispatch_body_args(closure, info, this, args)
}

#[inline]
unsafe fn dispatch_body_args(
    closure: *const ClosureHeader,
    info: Option<&crate::closure::JsFunctionInfo>,
    this: crate::closure::JsThis,
    args: &[f64],
) -> f64 {
    match info {
        Some(info) => super::calln::dispatch_body_slice(closure, info, this, args),
        None => dispatch_proxy_callee_or_throw(closure, this, args),
    }
}

/// Call a closure with receiver `this` (`JsThis::UNDEFINED` for a plain
/// call) and `args_len` arguments at `args_ptr` — any count, including more
/// than the 16 `js_closure_callN` covers. Takes the closure pointer already
/// unboxed (an integer register), unlike [`js_native_call_value`].
///
/// # Safety
/// `closure_env` must be a live closure, and `args_ptr` must point to `args_len` live
/// values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_closure_call_array(
    closure_env: i64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: i64,
) -> f64 {
    call_array_this(
        closure_env as *const ClosureHeader,
        this,
        args_ptr,
        args_len,
    )
}

/// [`js_closure_call_array`] for a call site that names its callee: a value
/// that is not callable throws with `callee_text` (null or a static
/// NUL-terminated string) as the not-a-function TypeError's name.
///
/// # Safety
/// As [`js_closure_call_array`].
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_closure_call_array_text(
    closure_env: i64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    unsafe { call_array_text_impl(closure_env, this, args_ptr, args_len, callee_text) }
}

/// Unwind-capable twin for the non-abort test and debug static archives.
#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_closure_call_array_text(
    closure_env: i64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    unsafe { call_array_text_impl(closure_env, this, args_ptr, args_len, callee_text) }
}

#[inline(always)]
unsafe fn call_array_text_impl(
    closure_env: i64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let closure = closure_env as *const ClosureHeader;
    if crate::closure::closure_info(closure).is_none() {
        super::throw_unless_callable_named(closure, callee_text);
    }
    call_array_this(closure, this, args_ptr, args_len)
}

/// Adapter for V8's `native_callback_trampoline` (perry-jsruntime).
///
/// `js_create_callback(func_ptr, closure_env, param_count)` registers a JS
/// callable whose trampoline invokes `func_ptr(closure_env, args_ptr,
/// args_len)` — a contract with no receiver. The codegen arm for
/// `Expr::JsCreateCallback` (issue #248 Phase 2B) passes THIS function as
/// `func_ptr` and the raw `*const ClosureHeader` (NaN-boxing stripped) as
/// `closure_env`; it calls the closure as a plain call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_closure_v8_callback(
    closure_env: i64,
    args_ptr: *const f64,
    args_len: i64,
) -> f64 {
    call_array_this(
        closure_env as *const ClosureHeader,
        crate::closure::JsThis::UNDEFINED,
        args_ptr,
        args_len,
    )
}

unsafe fn call_array_this(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: i64,
) -> f64 {
    if closure.is_null() {
        throw_not_callable();
    }
    let n = if args_len < 0 { 0 } else { args_len as usize };

    let info = crate::closure::closure_info(closure);
    if args_ptr.is_null() {
        if n == 0 || info.and_then(crate::closure::info_rest).is_some() {
            return dispatch_body_args(closure, info, this, &[]);
        }
        // Preserve the legacy array bridge's null-buffer zero slots.
        return dispatch_body_args(closure, info, this, &vec![0.0; n]);
    }
    let args = std::slice::from_raw_parts(args_ptr, n);
    dispatch_body_args(closure, info, this, args)
}

/// [`js_closure_call_apply_with_spread`] for a call site that names its
/// callee: a value that is not a function throws with `callee_text` (null or
/// a static NUL-terminated string) as the not-a-function TypeError's name.
/// Plain `extern "C"` under `panic = "abort"`, like [`js_native_call_value`].
///
/// # Safety
/// As [`js_closure_call_apply_with_spread`].
#[cfg(panic = "abort")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_closure_call_apply_with_spread_text(
    closure_box: f64,
    this: crate::closure::JsThis,
    regular_args: *const f64,
    regular_count: i64,
    spread_arr_handle: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    unsafe {
        apply_with_spread_text_impl(
            closure_box,
            this,
            regular_args,
            regular_count,
            spread_arr_handle,
            callee_text,
        )
    }
}

/// Unwind-capable twin for the non-abort test and debug static archives.
#[cfg(not(panic = "abort"))]
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_closure_call_apply_with_spread_text(
    closure_box: f64,
    this: crate::closure::JsThis,
    regular_args: *const f64,
    regular_count: i64,
    spread_arr_handle: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    unsafe {
        apply_with_spread_text_impl(
            closure_box,
            this,
            regular_args,
            regular_count,
            spread_arr_handle,
            callee_text,
        )
    }
}

#[inline(always)]
unsafe fn apply_with_spread_text_impl(
    closure_box: f64,
    this: crate::closure::JsThis,
    regular_args: *const f64,
    regular_count: i64,
    spread_arr_handle: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if !matches!(
        closure_box.to_bits() & crate::value::TAG_MASK,
        crate::value::POINTER_TAG | crate::value::HANDLE_TAG
    ) {
        super::throw_not_callable_named(callee_text);
    }
    let closure = (closure_box.to_bits() & crate::value::POINTER_MASK) as *const ClosureHeader;
    if !callee_text.is_null() && crate::closure::closure_info(closure).is_none() {
        super::throw_unless_callable_named(closure, callee_text);
    }
    // The emitted call hands on what `js_array_like_to_array` answered: a heap
    // array, which its own header admits.
    let arr = crate::value::js_nanbox_pointer(spread_arr_handle).to_bits();
    let arr = crate::array::clean_arr_ptr(arr as *const crate::array::ArrayHeader);
    unsafe { apply_with_spread_array(closure_box, this, regular_args, regular_count, arr) }
}

/// Call `entry`, the compiled entry of `closure`, with `regular` and the
/// `spread` elements of `arr` in cells of this frame: the entry reads its
/// arguments from there, and roots the ones it keeps across a collection.
unsafe fn apply_through_entry(
    closure: *const ClosureHeader,
    entry: *const u8,
    this: crate::closure::JsThis,
    regular: &[f64],
    arr: *const crate::array::ArrayHeader,
    spread: u32,
) -> f64 {
    use std::cell::UnsafeCell;
    let total = regular.len() + spread as usize;
    crate::closure::body_call::call_entry_filled(closure, entry, this, total, |cells| {
        let (before, after) = cells.split_at_mut(regular.len());
        if let ([cell], [value]) = (&mut *before, regular) {
            // One store: the loop below becomes a call of `memcpy`.
            cell.write(UnsafeCell::new(*value));
        } else {
            for (cell, value) in before.iter_mut().zip(regular) {
                cell.write(UnsafeCell::new(*value));
            }
        }
        let mut plain = after.iter_mut();
        let done = crate::array::dense_value_prefix(arr, |value| {
            if let Some(cell) = plain.next() {
                cell.write(UnsafeCell::new(value));
            }
        });
        if done == spread {
            return;
        }
        // A hole, or an element that is no plain slot: its `Get` can run code
        // of the program, and nothing else names what this call still needs.
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr = scope.root_raw_const_ptr(arr);
        let _callee = scope.root_raw_const_ptr(closure);
        let _this = scope.root_nanbox_f64(this.as_f64());
        for (index, cell) in after.iter_mut().enumerate().skip(done as usize) {
            let value = arr.with_const_ptr(|arr| crate::array::js_array_get_f64(arr, index as u32));
            cell.write(UnsafeCell::new(value));
        }
    })
}

/// Closure call with regular + spread args: `cb(reg0, reg1, ..., ...spread_arr)`.
///
/// Codegen lowers `closure(...args)` (or `closure(a, b, ...rest)`) at the
/// CallSpread arm by collecting regular arg slots into a stack buffer,
/// unboxing the spread source to an array handle, and calling this helper.
/// A compiled callee is entered with `regular_args[0..regular_count]` and the
/// array's elements in its argument cells ([`apply_through_entry`]). For any
/// other, both go to a scratch buffer and through `js_closure_call_array`.
///
/// `closure_box` is a NaN-boxed closure value (the same shape that
/// `lower_expr` produces for a closure-typed expression). A null/undefined
/// box returns TAG_UNDEFINED.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_closure_call_apply_with_spread(
    closure_box: f64,
    this: crate::closure::JsThis,
    regular_args: *const f64,
    regular_count: i64,
    spread_arr_handle: i64,
) -> f64 {
    // #6518: resolve a push-grown array's forwarding stub (#233, the #6486
    // family) before reading length. In-tree codegen callsites pre-resolve
    // the spread source through `js_array_like_to_array` (whose real-Array
    // arm runs `clean_arr_ptr`), but this helper is `#[unsafe(no_mangle)]` and
    // declared to stdlib FFI — a caller passing a raw handle to a grown
    // array would read the forwarding pointer's bytes as the spread length.
    // Don't lean on upstream cleaning for memory safety here; the re-clean
    // on an already-resolved pointer is cheap.
    let arr = crate::array::clean_arr_ptr(spread_arr_handle as *const crate::array::ArrayHeader);
    apply_with_spread_array(closure_box, this, regular_args, regular_count, arr)
}

/// `arr` is what `clean_arr_ptr` answered for the array of the spread values.
#[inline(always)]
unsafe fn apply_with_spread_array(
    closure_box: f64,
    this: crate::closure::JsThis,
    regular_args: *const f64,
    regular_count: i64,
    arr: *const crate::array::ArrayHeader,
) -> f64 {
    let bits = closure_box.to_bits();
    let closure_ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as *const ClosureHeader;
    if closure_ptr.is_null()
        || !matches!(
            bits & crate::value::TAG_MASK,
            crate::value::POINTER_TAG | crate::value::HANDLE_TAG
        )
    {
        throw_not_callable();
    }

    let reg_n = if regular_count < 0 {
        0
    } else {
        regular_count as usize
    };

    let spread_n: usize = if arr.is_null() {
        0
    } else {
        (*arr).length as usize
    };

    let total = reg_n + spread_n;
    if let Some(info) = crate::closure::closure_info(closure_ptr)
        && let Some(entry) = info.call_entry()
    {
        let regular: &[f64] = if regular_args.is_null() || reg_n == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(regular_args, reg_n)
        };
        return apply_through_entry(closure_ptr, entry, this, regular, arr, spread_n as u32);
    }

    // Small fast path: stack buffer for up to 16 args (matches js_closure_call16).
    let mut stack_buf: [f64; 16] = [0.0; 16];
    // Neither the spread array nor `regular_args` need outlive the copy.
    let mut heap_buf: crate::gc::HeldValues;
    // Spread slots are read per element via `js_array_get_f64`, not a raw
    // memcpy: a sparse array (length > capacity, far slots in
    // the named properties) legally passes `clean_arr_ptr`, so copying `length`
    // raw slots reads out of bounds (same rule as #6517's from-array
    // constructors). The accessor resolves far-index slots and reads holes
    // as undefined.
    let buf_ptr: *const f64 = if total <= 16 {
        if !regular_args.is_null() && reg_n > 0 {
            // GC_STORE_AUDIT(STACK): spread-call regular args copy into a temporary stack buffer.
            std::ptr::copy_nonoverlapping(regular_args, stack_buf.as_mut_ptr(), reg_n);
        }
        for i in 0..spread_n {
            // GC_STORE_AUDIT(STACK): spread args copy into a temporary stack buffer.
            stack_buf[reg_n + i] = crate::array::js_array_get_f64(arr, i as u32);
        }
        stack_buf.as_ptr()
    } else {
        heap_buf = crate::gc::HeldValues::with_capacity(total);
        if !regular_args.is_null() && reg_n > 0 {
            heap_buf.extend(
                std::slice::from_raw_parts(regular_args, reg_n)
                    .iter()
                    .copied(),
            );
        } else {
            heap_buf.extend(std::iter::repeat_n(0.0, reg_n));
        }
        heap_buf.extend((0..spread_n).map(|i| crate::array::js_array_get_f64(arr, i as u32)));
        heap_buf.as_ptr()
    };

    js_closure_call_array(closure_ptr as i64, this, buf_ptr, total as i64)
}

#[cfg(test)]
mod slice_body_tests {
    use super::*;

    extern "C" fn probe(_: *const ClosureHeader, this: JsThis, a: f64, b: f64) -> f64 {
        assert_eq!(this.as_f64(), 42.0);
        assert_eq!(a, 3.0);
        b
    }

    #[test]
    fn slice_body_padding_and_surplus_use_the_declared_signature() {
        let info = crate::fn_info!(probe, 2; plain());
        let closure = js_closure_alloc(info, 0);
        let this = JsThis::from_f64(42.0);
        unsafe {
            assert_eq!(
                call_compiled_body_this(closure, &*info, this, [3.0].as_ptr(), 1).to_bits(),
                crate::value::TAG_UNDEFINED
            );
            let args = [3.0, 5.0, 9.0];
            for n in [2, 3] {
                assert_eq!(
                    call_compiled_body_this(closure, &*info, this, args.as_ptr(), n),
                    5.0
                );
            }
            let args = [3.0; 2048];
            assert_eq!(
                call_compiled_body_this(closure, &*info, this, args.as_ptr(), args.len()),
                3.0
            );
        }
    }

    #[test]
    fn array_bridge_keeps_legacy_int32_conversion() {
        let info = crate::fn_info!(probe, 2; plain());
        let closure = js_closure_alloc(info, 0);
        let args = [f64::from(3), f64::from(5)];
        assert_eq!(
            unsafe {
                js_closure_call_array(closure as i64, JsThis::from_f64(42.0), args.as_ptr(), 2)
            },
            5.0
        );
    }

    #[test]
    fn native_non_constructor_body_keeps_this_padding_and_surplus() {
        let info = crate::fn_info!(probe, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR));
        let closure = js_closure_alloc(info, 0);
        let value = crate::value::js_nanbox_pointer(closure as i64);
        let args = [3.0, 5.0, 9.0];
        unsafe {
            assert_eq!(
                native_call_value_this(value, JsThis::from_f64(42.0), args.as_ptr(), 1).to_bits(),
                crate::value::TAG_UNDEFINED
            );
            assert_eq!(
                native_call_value_this(value, JsThis::from_f64(42.0), args.as_ptr(), 3),
                5.0
            );
        }
    }
}
