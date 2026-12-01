//! The last arm of the native method tower on a host heap.
//!
//! Native (WebIDL) interface methods are ordinary Perry function values on
//! per-realm prototypes, but a host-backed receiver may have no class vtable or
//! shape holder the tower can name. Once every specialized path has declined,
//! finish with the actual JS [[Get]] and Call, so the method still flows through
//! its native function peer. No-op-backed Perry builtins stay on the by-name
//! route, so the same receiver and method are not redispatched recursively.
use crate::value::JSValue;

/// `Some(result)` when `object[method_name]` is a callable that is not a
/// self-redispatching builtin; `None` leaves the tower's not-a-function error.
pub(super) unsafe fn call(
    object: f64,
    method_name: &str,
    refreshed_args: impl Fn() -> Vec<f64>,
) -> Option<f64> {
    if !crate::gc::host_active() || !JSValue::from_bits(object.to_bits()).is_pointer() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(object);
    let function = scope.root_nanbox_f64(crate::object::method_call::spec_get_value(
        receiver.get_nanbox_f64(),
        method_name.as_bytes(),
    ));
    let value = function.get_nanbox_f64();
    let bits = value.to_bits();
    let is_noop_builtin = bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr((bits & crate::value::POINTER_MASK) as usize)
        && super::proto_dispatch::is_self_redispatching_proto_method(value, method_name);
    if is_noop_builtin || !crate::collection_iter::is_callable(value) {
        return None;
    }
    let args = refreshed_args();
    Some(crate::object::method_call::js_method_call_value(
        function.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        args.as_ptr(),
        args.len(),
    ))
}
