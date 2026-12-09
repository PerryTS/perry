//! A call from running JS binds an ordinary Perry closure's receiver in the
//! current realm. Native bindings, bound functions and authored method handles enter the host provider.
use crate::closure::{self, ClosureHeader, ReceiverBinding};
use crate::value::{addr_class::pointer_value_header, POINTER_MASK};

// A birth fact on closures. The array meaning of bit 6 is kind-specific.
const GC_CLOSURE_NATIVE_BINDING: u16 = 0x40;

/// The host metadata ABIs publish native functions and constructors here.
///
/// # Safety
/// The host owns the live closure and has not published it yet.
pub(crate) unsafe fn initialize_native_binding(
    closure: *mut ClosureHeader,
    name: &str,
    length: u32,
) {
    // Set the bit before installing metadata, which can move the closure.
    let header = unsafe { crate::gc::header_from_trusted_user_ptr(closure.cast()).cast_mut() };
    // GC_STORE_AUDIT(INIT): closure kind at birth, no managed edge.
    unsafe { (*header)._reserved |= GC_CLOSURE_NATIVE_BINDING };
    crate::object::native_module::set_bound_native_closure_metadata(closure, name, length);
}

pub(crate) fn call_enters_provider(target: f64) -> bool {
    let bits = target.to_bits();
    let Some(header) = pointer_value_header(bits) else {
        return true;
    };
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || header._reserved & GC_CLOSURE_NATIVE_BINDING != 0
    {
        return true;
    }
    // A live closure's info word names its immutable body record.
    let closure = (bits & POINTER_MASK) as *const ClosureHeader;
    let Some(info) = (unsafe { (*closure).info.as_ref() }) else {
        return true;
    };
    if info.code == closure::BOUND_FUNCTION_FUNC_PTR {
        return true;
    }
    // A reified method handle enters the provider only when it names an authored
    // body the host can authenticate. A native namespace member (`console.log`)
    // has none: the runtime dispatches it itself.
    info.code == closure::BOUND_METHOD_FUNC_PTR
        && unsafe { crate::object::bound_method_authored_code_v1(closure) }.is_some()
}

fn call_direct(target: f64, receiver: f64, arguments: &[f64]) -> f64 {
    unsafe {
        closure::forward_with_explicit_this(
            target,
            receiver,
            arguments,
            ReceiverBinding::Coerce,
            |call| {
                crate::object::property_ops::dispatch_with_explicit_this(
                    call.target,
                    call.this,
                    call.args,
                )
            },
        )
    }
}

pub(crate) fn call_function(target: f64, receiver: f64, arguments: &[f64]) -> f64 {
    if call_enters_provider(target) {
        return match super::invoke_function(target, receiver, arguments) {
            Ok(value) => value,
            Err(reason) => crate::exception::throw_open(reason),
        };
    }
    call_direct(target, receiver, arguments)
}

pub(crate) fn try_call_function(target: f64, receiver: f64, arguments: &[f64]) -> Result<f64, f64> {
    if call_enters_provider(target) {
        return super::invoke_function(target, receiver, arguments);
    }
    crate::exception::js_call_catching(|| call_direct(target, receiver, arguments))
}
