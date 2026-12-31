//! Ordinary functions and own descriptors for payload-backed classes.
use super::*;
use crate::closure::{self, JsFunctionInfo, JsThis};
use crate::object;
use crate::value::js_nanbox_pointer;

/// A fresh function. Its declared ABI and strictness come from the body.
/// Supplying a rest body does not change the exposed length.
pub fn ordinary_function(name: &str, info: *const JsFunctionInfo, length: u32) -> f64 {
    let _no_move = crate::gc::GcSuppressScope::new();
    let function = closure::js_closure_alloc(info, 0);
    if function.is_null() {
        return undefined();
    }
    object::native_module::set_bound_native_closure_metadata(function, name, length);
    js_nanbox_pointer(function as i64)
}

/// Check the actual receiver at method entry, including calls through `new`.
pub fn require_brand(this: JsThis, family: &NativePayloadFamily) -> f64 {
    let receiver = this.as_f64();
    if !is_instance(receiver, family) {
        type_error("Illegal invocation");
    }
    receiver
}

fn type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_str(message);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[cfg(test)]
#[path = "native_payload_class_tests.rs"]
mod tests;
