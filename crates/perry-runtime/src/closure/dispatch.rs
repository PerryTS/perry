//! Closure dispatch: per-arity `js_closure_callN` entry points,
//! validation (`get_valid_func_ptr`), the not-callable error path,
//! `js_native_call_value`, and the V8 trampoline bridges
//! `js_closure_call_array` / `js_closure_call_apply_with_spread`.
//!
//! The implementation is split across sibling modules under `dispatch/`:
//! - `bound`: bound-method/bound-function dispatch + `Function.prototype.bind`
//! - `errors`: the not-callable throw path + #922 circuit breaker
//! - `explicit_this`: forwarding a call with an explicit `this` (call/apply,
//!   bound functions, `Reflect.apply`)
//! - `validate`: closure-pointer validation (`get_valid_func_ptr`, GC stubs)
//! - `calln`: per-arity `js_closure_callN` FFI entry points
//! - `direct`: hoisted per-arity dispatch for callback loops (#8180)
//! - `value_call`: the dynamic value-call / V8-trampoline / spread bridges

use super::*;

#[cfg(test)]
mod bind_creation_tests;
pub(super) mod bound;
pub(super) mod bound_intrinsic;
mod calln;
mod calln_text;
mod direct;
mod errors;
mod explicit_this;
mod validate;
mod value_call;

pub(crate) use bound::{
    bound_function_args, bound_function_lazy_name, bound_function_length, bound_length_of,
    bound_method_source_func_ptr, callee_boxes_primitive_this, coerce_call_this,
    rebind_explicit_this, rebind_explicit_this_allocates, reify_function_method_value,
};
pub(crate) use bound::{dispatch_bound_function, dispatch_bound_method, js_function_bind};

pub(crate) use errors::reset_throw_not_callable_counter;
pub use errors::{throw_not_callable, throw_not_callable_named};
pub(crate) use explicit_this::{
    ReceiverBinding, call_with_explicit_this, forward_with_explicit_this, receiver_may_box,
};

pub use validate::{
    clean_closure_ptr, dispatch_proxy_callee_or_throw, dispatch_proxy_callee_or_throw_named,
    get_valid_func_ptr, get_valid_info, throw_unless_callable_named,
};

pub use calln::{
    js_closure_call0, js_closure_call1, js_closure_call2, js_closure_call3, js_closure_call4,
    js_closure_call5, js_closure_call6, js_closure_call7, js_closure_call8, js_closure_call9,
    js_closure_call10, js_closure_call11, js_closure_call12, js_closure_call13, js_closure_call14,
    js_closure_call15, js_closure_call16,
};
pub(crate) use direct::call_loop_callback;
pub use direct::{DirectCall1, DirectCall2, DirectCall3, DirectCall4};

#[cfg(test)]
pub(crate) use value_call::js_closure_call_apply_with_spread;
pub(crate) use value_call::{
    call_compiled_body_this, call_direct_body, is_primitive_never_callable, native_call_value_this,
};
pub use value_call::{js_closure_call_array, js_native_call_value};

/// Whether a body declaring `declared` parameters must go through
/// `dispatch_with_arity` instead of the caller's `n`-argument signature.
///
/// On native C ABIs a body simply reads the first `declared` of `n` arguments,
/// so only a shortfall (`declared > n`) needs the padded path. A wasm
/// `call_indirect` must match its target's type exactly (a mismatch traps), so
/// on WASI any difference goes through the body's own signature, which drops
/// the surplus arguments (#11379).
#[inline(always)]
pub(crate) const fn arity_needs_dispatch(declared: u32, n: u32) -> bool {
    #[cfg(not(target_os = "wasi"))]
    {
        declared > n
    }
    #[cfg(target_os = "wasi")]
    {
        declared != n
    }
}
