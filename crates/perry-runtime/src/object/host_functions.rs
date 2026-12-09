//! Native function bridges use the closure's normal traced property holder.
use crate::gc::RuntimeHandleScope;

fn direct(value: u64) -> Option<usize> {
    if value >> 48 != 0x7ffd {
        return None;
    }
    let raw = (value & crate::value::POINTER_MASK) as usize;
    (crate::gc::host_owns_payload(raw) && crate::closure::is_closure_ptr(raw)).then_some(raw)
}

/// 2 denotes a non-direct or unsupported callable representation.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_direct_function_constructibility_v1(value: u64) -> u32 {
    let Some(raw) = direct(value) else {
        return 2;
    };
    let closure = raw as *const crate::closure::ClosureHeader;
    let code = crate::closure::get_valid_func_ptr(closure);
    if code.is_null()
        || code == crate::closure::BOUND_FUNCTION_FUNC_PTR
        || code == crate::closure::BOUND_METHOD_FUNC_PTR
    {
        return 2;
    }
    if crate::closure::closure_info(closure).is_some_and(|info| {
        info.flags
            & (perry_abi::FN_ARROW
                | perry_abi::FN_ASYNC
                | perry_abi::FN_GENERATOR
                | perry_abi::FN_ASYNC_GENERATOR
                | perry_abi::FN_NON_CONSTRUCTOR)
            != 0
    }) || super::native_module::builtin_closure_is_non_constructable_value(f64::from_bits(value))
    {
        0
    } else {
        1
    }
}

/// Birth-time linkage; both values remain rooted across property-holder allocation.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_function_link_prototype_v1(function: u64, prototype: u64) -> bool {
    let Some(raw) = direct(function) else {
        return false;
    };
    if crate::closure::closure_static_prototype(raw).is_some() {
        return false;
    }
    if prototype != crate::value::TAG_NULL {
        let parent = (prototype & crate::value::POINTER_MASK) as usize;
        if prototype >> 48 != 0x7ffd
            || parent == raw
            || !crate::gc::host_owns_payload(parent)
            || !unsafe { super::value_is_object_like(f64::from_bits(prototype)) }
        {
            return false;
        }
    }
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_u64(function);
    let prototype = scope.root_nanbox_u64(prototype);
    crate::closure::closure_set_static_prototype(
        (function.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        prototype.get_nanbox_u64(),
    );
    true
}

fn prepare_this(target: f64, receiver: f64, rebind: bool) -> super::host_objects::HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let result = crate::exception::catch_js_throw(|| {
        if direct(target.get_nanbox_u64()).is_none() {
            super::throw_object_type_error(
                b"Native receiver preparation requires an actual managed closure",
            );
        }
        if rebind {
            crate::closure::rebind_explicit_this(target.get_nanbox_f64(), receiver.get_nanbox_f64())
        } else {
            crate::closure::coerce_call_this(target.get_nanbox_f64(), receiver.get_nanbox_f64())
        }
    });
    let (status, value) = match result {
        Ok(value) => (0, value),
        Err(reason) => (1, reason),
    };
    let value = scope.root_nanbox_f64(value);
    super::host_objects::HostObjectResult {
        status,
        reserved: 0,
        bits: value.get_nanbox_u64(),
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_function_coerce_this_v1(
    target: f64,
    receiver: f64,
) -> super::host_objects::HostObjectResult {
    prepare_this(target, receiver, false)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_function_rebind_this_v1(
    target: f64,
    receiver: f64,
) -> super::host_objects::HostObjectResult {
    prepare_this(target, receiver, true)
}

/// Concrete current-main implementations; arbitrary builtin flags do not grant
/// entry. Each later intrinsic family adds its own arm here.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_function_is_native_intrinsic_v1(value: u64) -> bool {
    let Some(raw) = direct(value) else {
        return false;
    };
    let closure = raw as *const crate::closure::ClosureHeader;
    if super::global_this_tables::constructor_identity(f64::from_bits(value)).is_some()
        && super::global_this::host_core_intrinsics::perry_host_intrinsic_is_constructor_v1(value)
    {
        return true;
    }
    if super::global_this_tables::constructor_identity(f64::from_bits(value))
        .is_some_and(super::global_this::host_language_intrinsics::is_callable_identity)
    {
        return true;
    }
    #[cfg(feature = "native-host-wasm")]
    if unsafe { crate::native_wasm_v2::authenticates(closure) } {
        return true;
    }
    // Intl's per-instance methods capture their instance; the info alone
    // names the body, so this family is checked before the capture rule.
    #[cfg(feature = "intl-namespace")]
    if crate::closure::closure_info(closure).is_some_and(crate::intl::host_auth::is_method_info) {
        return true;
    }
    {
        let code = crate::closure::get_valid_func_ptr(closure);
        let captures = unsafe { (*closure).capture_count };
        if crate::array::is_async_from_sync_method(code, captures)
            || crate::error::is_stack_accessor_closure(code, captures)
            || crate::error::is_subclass_stack_accessor_closure(code, captures)
        {
            return true;
        }
    }
    if unsafe { (*closure).capture_count } != 0 {
        return false;
    }
    if crate::closure::closure_info(closure).is_some_and(|info| {
        std::ptr::eq(info, super::global_this::host_function_source::TO_STRING)
            || super::global_this::host_string_intrinsics::is_method_info(info)
    }) {
        return true;
    }
    #[cfg(feature = "regex-engine")]
    if crate::closure::closure_info(closure)
        .is_some_and(super::global_this::host_regexp_intrinsics::is_method_info)
    {
        return true;
    }
    if crate::closure::closure_info(closure)
        .is_some_and(super::global_this::host_collection_intrinsics::is_method_info)
    {
        return true;
    }
    if crate::closure::closure_info(closure)
        .is_some_and(super::global_this::host_binary_intrinsics::is_method_info)
    {
        return true;
    }
    if crate::closure::closure_info(closure)
        .is_some_and(super::global_this::host_reflect_intrinsics::is_method_info)
    {
        return true;
    }
    if crate::closure::closure_info(closure)
        .is_some_and(super::global_this::host_function_kind_intrinsics::is_method_info)
    {
        return true;
    }
    if crate::closure::closure_info(closure).is_some_and(|info| {
        super::global_this::host_atomics_intrinsics::is_method_info(info)
            || super::global_this::host_iterator_intrinsics::is_method_info(info)
            || super::global_this::host_finalization_registry::is_method_info(info)
    }) {
        return true;
    }
    let code = crate::closure::get_valid_func_ptr(closure);
    super::global_this::host_core_intrinsics::is_intrinsic_code(code)
        || super::global_this::host_function_kind_intrinsics::is_method_code(code)
        || super::global_this::host_collection_intrinsics::is_method_code(code)
        || super::iterator_ctor::is_prototype_accessor_code(code)
        || super::global_this::host_promise_intrinsics::is_intrinsic_code(code)
        || code == super::global_this::builtin_species_getter_thunk as *const u8
        || super::global_this::function_prototype_intrinsic_of(code).is_some()
        || super::global_this::is_object_prototype_value_of_code(code)
        || super::host_global::is_codegen_endpoint(closure)
}
