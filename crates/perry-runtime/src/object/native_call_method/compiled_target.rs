/// `call` / `apply` on a compiled JavaScript body, or `call` on a real
/// non-constructor builtin body, whose explicit receiver
/// needs no boxing and that keeps no re-bindable `this` capture: exactly what
/// the intrinsic does for it, with none of its probes. The body's immutable
/// record excludes Proxy, bound/native-export, constructor and no-op method
/// forwarding (see [`crate::closure::has_direct_call_body`]). The call enters
/// that body with the arguments padded to its parameters.
/// `apply`'s argument list comes from a real Array, an `arguments` object,
/// or `null` / `undefined`; any other array-like (and everything else) is
/// `None`: the intrinsic's full arm runs.
///
/// # Safety
/// `recv` is a live closure; `args_ptr` holds `argc` values.
pub(crate) unsafe fn compiled_target_call(
    apply: bool,
    recv: f64,
    args_ptr: *const f64,
    argc: usize,
) -> Option<f64> {
    let bits = recv.to_bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(addr) {
        return None;
    }
    let closure = addr as *const crate::closure::ClosureHeader;
    let info = (*closure).info.as_ref()?;
    cteval_callee!("compiled_target_call", info);
    // Native `apply` keeps the intrinsic's rooted CreateListFromArrayLike
    // path, which can run getters. Native `call` already has its argument
    // list and enters the same body as value-call dispatch.
    if apply && info.flags & crate::codegen_abi::FN_COMPILED_BODY == 0 {
        return None;
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let arg = |i: usize| {
        if i < argc {
            *args_ptr.add(i)
        } else {
            undefined
        }
    };
    let this_arg = arg(0);
    if !receiver_passes_unchanged(recv, closure, info, this_arg) {
        return None;
    }
    let this = crate::closure::JsThis::from_f64(this_arg);
    if !apply {
        let rest = if argc > 1 {
            args_ptr.add(1)
        } else {
            std::ptr::null()
        };
        return Some(enter_compiled_body(
            closure,
            info,
            this,
            rest,
            argc.saturating_sub(1),
        ));
    }
    let list = arg(1).to_bits();
    if list & !crate::value::POINTER_MASK == crate::value::POINTER_TAG {
        let object = (list & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader;
        if let Some(values) = crate::object::arguments_object_born_slice(object) {
            return Some(enter_compiled_body(
                closure,
                info,
                this,
                values.as_ptr(),
                values.len(),
            ));
        }
    }
    // A packed ordinary Array (or `null` / `undefined`): its Gets run no
    // code, so the values are copied and the body entered with no
    // collection between. Sixteen, the closure stack-call width: a
    // forwarded `arguments` bundle (`js_arguments_bundle_call_spread`) of a
    // WebGL call carries up to eleven.
    let mut packed = [f64::from_bits(crate::value::TAG_UNDEFINED); 16];
    if let Some(n) = crate::closure::packed_apply_values(arg(1), &mut packed) {
        return Some(enter_compiled_body(closure, info, this, packed.as_ptr(), n));
    }
    // Mutated Arguments can run accessors in CreateListFromArrayLike.
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = scope.root_nanbox_f64(recv);
    let receiver = scope.root_nanbox_f64(this_arg);
    let values: crate::gc::HeldValues = if list == crate::value::TAG_UNDEFINED
        || list == crate::value::TAG_NULL
    {
        crate::gc::HeldValues::new()
    } else if list & !crate::value::POINTER_MASK == crate::value::POINTER_TAG {
        let addr = (list & crate::value::POINTER_MASK) as usize;
        if !crate::value::addr_class::is_above_handle_band(addr) {
            return None;
        }
        match crate::value::addr_class::try_read_gc_header(addr) {
            Some(h) if crate::gc_type_is_array!(h.obj_type) => {
                let arr = addr as *const crate::array::ArrayHeader;
                let n = crate::array::js_array_length(arr);
                (0..n)
                    .map(|i| crate::array::js_array_get_f64(arr, i))
                    .collect()
            }
            Some(h) if crate::gc_type_is_object!(h.obj_type) => {
                crate::object::arguments_object_to_vec(addr as *const crate::object::ObjectHeader)?
            }
            _ => return None,
        }
    } else {
        return None;
    };
    let (ptr, len) = if values.is_empty() {
        (std::ptr::null(), 0)
    } else {
        (values.as_ptr(), values.len())
    };
    let closure = crate::value::js_nanbox_get_pointer(callee.get_nanbox_f64())
        as *const crate::closure::ClosureHeader;
    let this = crate::closure::JsThis::from_f64(receiver.get_nanbox_f64());
    Some(enter_compiled_body(closure, info, this, ptr, len))
}

/// Enter a compiled body with `n` arguments: directly, padded with
/// `undefined` to the parameters it declares, when it has no rest parameter
/// and both counts are small (the per-arity dispatcher's direct case);
/// otherwise through the compiled-body call, which bundles rest arguments.
///
/// # Safety
/// `closure` is a live closure on `info`, a compiled body; `args_ptr` holds
/// `n` values.
#[inline]
pub(crate) unsafe fn enter_compiled_body(
    closure: *const crate::closure::ClosureHeader,
    info: &'static crate::closure::JsFunctionInfo,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    n: usize,
) -> f64 {
    const DIRECT: usize = 6;
    let params = usize::from(info.params);
    if info.flags & crate::closure::FN_REST_MASK != 0 || n > DIRECT || params > DIRECT {
        return crate::closure::call_compiled_body_this(closure, info, this, args_ptr, n);
    }
    let a = |i: usize| {
        if i < n {
            *args_ptr.add(i)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
    };
    let code = info.code;
    use crate::closure::body_call::js_body_call;
    match params {
        0 => js_body_call!(code, closure, this),
        1 => js_body_call!(code, closure, this, a(0)),
        2 => js_body_call!(code, closure, this, a(0), a(1)),
        3 => js_body_call!(code, closure, this, a(0), a(1), a(2)),
        4 => js_body_call!(code, closure, this, a(0), a(1), a(2), a(3)),
        5 => js_body_call!(code, closure, this, a(0), a(1), a(2), a(3), a(4)),
        _ => js_body_call!(code, closure, this, a(0), a(1), a(2), a(3), a(4), a(5)),
    }
}

/// A compiled body, an explicit receiver `coerce_call_this` returns
/// unchanged (an object, `undefined`, `null`, or any value for a strict
/// body), and no `this` capture `rebind_explicit_this` would clone.
#[inline(always)]
pub(crate) unsafe fn receiver_passes_unchanged(
    recv: f64,
    closure: *const crate::closure::ClosureHeader,
    info: &crate::closure::JsFunctionInfo,
    this_arg: f64,
) -> bool {
    use crate::closure::FN_STRICT;
    if !crate::closure::has_direct_call_body(info) {
        return false;
    }
    // The explicit-`this` forwarder's own boxing test, so a Symbol receiver
    // of a sloppy body is boxed here exactly as on every other path.
    let this_unchanged =
        info.flags & FN_STRICT != 0 || !crate::closure::receiver_may_box(recv, this_arg);
    let count = (*closure).capture_count;
    let rebinds = count
        & (crate::closure::CAPTURES_THIS_FLAG | crate::closure::NO_THIS_REBIND_FLAG)
        == crate::closure::CAPTURES_THIS_FLAG
        && crate::closure::real_capture_count(count) > 0;
    if rebinds {
        crate::closure::debug_assert_flagged_is_no_arrow(closure);
    }
    this_unchanged && !rebinds
}
