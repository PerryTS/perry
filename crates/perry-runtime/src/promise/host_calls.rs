//! Promise authored entry keeps explicit JsThis and enters the callback's native realm.
use crate::closure::{ClosureHeader, JsThis};

#[inline]
pub(crate) unsafe fn call_value_this(
    target: f64,
    receiver: JsThis,
    args: *const f64,
    count: usize,
) -> f64 {
    #[cfg(feature = "native-host-jobs")]
    if super::host_jobs::active() && !perry_host_promise_is_internal_callback_v1(target.to_bits()) {
        assert!(count == 0 || !args.is_null());
        let args = if count == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(args, count)
        };
        // The provider roots target/receiver/arguments and enters the actual
        // callback realm. Do not inherit a property-resolution receiver frame
        // into arbitrary authored then/executor/reaction code.
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        return match crate::object::host_global::invoke_function(target, receiver.as_f64(), args) {
            Ok(value) => value,
            Err(reason) => crate::exception::throw_open(reason),
        };
    }
    crate::closure::native_call_value_this(target, receiver, args, count)
}
#[inline]
pub(crate) fn call0(callback: *const ClosureHeader, receiver: JsThis) -> f64 {
    #[cfg(feature = "native-host-jobs")]
    if super::host_jobs::active()
        && !perry_host_promise_is_internal_callback_v1(crate::value::POINTER_TAG | callback as u64)
    {
        return unsafe {
            call_value_this(
                crate::value::js_nanbox_pointer(callback as i64),
                receiver,
                std::ptr::null(),
                0,
            )
        };
    }
    crate::closure::js_closure_call0(callback, receiver)
}
#[inline]
pub(crate) fn call1(callback: *const ClosureHeader, receiver: JsThis, value: f64) -> f64 {
    #[cfg(feature = "native-host-jobs")]
    if super::host_jobs::active()
        && !perry_host_promise_is_internal_callback_v1(crate::value::POINTER_TAG | callback as u64)
    {
        return unsafe {
            call_value_this(
                crate::value::js_nanbox_pointer(callback as i64),
                receiver,
                [value].as_ptr(),
                1,
            )
        };
    }
    crate::closure::js_closure_call1(callback, receiver, value)
}
#[inline]
pub(crate) fn call2(
    callback: *const ClosureHeader,
    receiver: JsThis,
    first: f64,
    second: f64,
) -> f64 {
    #[cfg(feature = "native-host-jobs")]
    if super::host_jobs::active()
        && !perry_host_promise_is_internal_callback_v1(crate::value::POINTER_TAG | callback as u64)
    {
        return unsafe {
            call_value_this(
                crate::value::js_nanbox_pointer(callback as i64),
                receiver,
                [first, second].as_ptr(),
                2,
            )
        };
    }
    crate::closure::js_closure_call2(callback, receiver, first, second)
}

#[cfg(feature = "native-host-jobs")]
fn actual_closure(bits: u64) -> Option<*const ClosureHeader> {
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::gc::host_owns_payload(raw) || !crate::closure::is_closure_ptr(raw) {
        return None;
    }
    let closure = raw as *const ClosureHeader;
    unsafe {
        let header = crate::gc::header_from_trusted_user_ptr(closure.cast());
        let captures = crate::closure::real_capture_count((*closure).capture_count);
        if ((*header).size as usize)
            < crate::gc::GC_HEADER_SIZE
                + std::mem::size_of::<ClosureHeader>()
                + captures as usize * 8
        {
            return None;
        }
    }
    Some(closure)
}

#[cfg(feature = "native-host-jobs")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_promise_is_native_endpoint_v1(
    bits: u64,
    expected_code: *const u8,
    expected_captures: u32,
) -> bool {
    let Some(closure) = actual_closure(bits) else {
        return false;
    };
    !expected_code.is_null()
        && crate::closure::get_valid_func_ptr(closure) == expected_code
        && unsafe { (*closure).capture_count } == expected_captures
}

#[cfg(feature = "native-host-jobs")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_promise_is_internal_callback_v1(bits: u64) -> bool {
    let Some(closure) = actual_closure(bits) else {
        return false;
    };
    let code = crate::closure::get_valid_func_ptr(closure);
    let captures = unsafe { (*closure).capture_count };
    super::assimilate::native_promise_internal_shape(code, captures)
        || super::async_step::native_promise_internal_shape(code, captures)
        || super::combinators::native_promise_internal_shape(code, captures)
        || super::spec_combinators::native_promise_internal_shape(code, captures)
        || super::then::native_promise_internal_shape(code, captures)
        || super::scanners::native_promise_internal_shape(code, captures)
        || crate::array::async_from_sync_internal_shape(code, captures)
        || crate::object::global_this::async_generator_internal_shape(code, captures)
}

/// Resolve the actual method then invoke it with its exact receiver in its realm.
pub(crate) unsafe fn call_method(
    receiver: f64,
    name: *const i8,
    len: usize,
    args: *const f64,
    count: usize,
) -> f64 {
    #[cfg(feature = "native-host-jobs")]
    if super::host_jobs::active() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let roots: crate::gc::RootedSlice<'_> = (0..count)
            .map(|i| scope.root_nanbox_f64(*args.add(i)))
            .collect();
        let target =
            crate::value::js_dynamic_object_get_property(receiver.get_nanbox_f64(), name, len);
        let target = scope.root_nanbox_f64(target);
        let values: Vec<_> = roots.iter().map(|root| root.get_nanbox_f64()).collect();
        return call_value_this(
            target.get_nanbox_f64(),
            JsThis::from_f64(receiver.get_nanbox_f64()),
            values.as_ptr(),
            values.len(),
        );
    }
    crate::object::js_native_call_method(receiver, name, len, args, count)
}
