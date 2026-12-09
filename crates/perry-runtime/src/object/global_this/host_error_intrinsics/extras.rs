//! AggregateError (Error factory kind 5, families 22 / 122) and the V8
//! statics of the realm's %Error% in a native host.
use super::{construct, define_data, factory_function, undefined};
use crate::gc::RuntimeHandleScope;

/// ECMA-262 20.5.7.1.1 AggregateError(errors, message, options): the
/// prototype from NewTarget, the message (ToString) and InstallErrorCause,
/// and only then IterableToList(errors) into the own `errors` data property
/// (writable, non-enumerable, configurable).
pub(super) fn construct_aggregate(new_target: f64, errors: f64, message: f64, options: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let errors = scope.root_nanbox_f64(errors);
    let error = scope.root_nanbox_f64(construct(
        crate::error::ERROR_KIND_AGGREGATE_ERROR,
        new_target,
        message,
        options,
    ));
    let list =
        match crate::promise::combinators::combinator_iterable_to_array(errors.get_nanbox_f64()) {
            Ok(list) => list,
            Err(reason) => crate::exception::throw_open(reason),
        };
    let list = scope.root_raw_mut_ptr(list);
    unsafe {
        list.with_mut_ptr(|list| {
            crate::error::error_set_errors(
                (error.get_nanbox_u64() & crate::value::POINTER_MASK)
                    as *mut crate::error::ErrorHeader,
                list,
            )
        });
    }
    error.get_nanbox_f64()
}

/// [[Construct]] / [[Call]] arguments of AggregateError.
pub(super) fn construct_aggregate_args(new_target: f64, args: &[f64]) -> f64 {
    let arg = |i: usize| args.get(i).copied().unwrap_or_else(undefined);
    construct_aggregate(new_target, arg(0), arg(1), arg(2))
}

/// `length` of a host Error constructor: AggregateError(errors, message) 2.
pub(super) fn constructor_length(kind: u32) -> f64 {
    if kind == crate::error::ERROR_KIND_AGGREGATE_ERROR {
        2.0
    } else {
        1.0
    }
}

pub(super) fn capture_stack_trace_info() -> &'static crate::closure::JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(super::super::builtin_thunks::global_this_error_capture_stack_trace_thunk, 2;
            with_declared(2),
            with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT))
    }
}

/// The V8 statics the Electron baseline exposes on %Error%: captureStackTrace
/// (the runtime's `Error.captureStackTrace`) and a writable stackTraceLimit
/// (V8 default 10).
pub(super) fn install_error_statics(constructor: u64, function_proto: u64) {
    let scope = RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_u64(constructor);
    let function_proto = scope.root_nanbox_u64(function_proto);
    let capture = scope.root_nanbox_f64(factory_function(
        "captureStackTrace",
        capture_stack_trace_info(),
        2,
        false,
        function_proto.get_nanbox_u64(),
    ));
    define_data(
        constructor.get_nanbox_u64(),
        "captureStackTrace",
        capture.get_nanbox_u64(),
        true,
        false,
        true,
    );
    define_data(
        constructor.get_nanbox_u64(),
        "stackTraceLimit",
        10.0f64.to_bits(),
        true,
        true,
        true,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregate_error_is_kind_five_with_length_two() {
        use super::super::{identity_for_kind, identity_kind, Identity};
        let kind = crate::error::ERROR_KIND_AGGREGATE_ERROR;
        assert_eq!(kind, 5);
        assert_eq!(identity_for_kind(kind), Identity::AggregateError);
        assert_eq!(identity_kind(Identity::AggregateError), Some(kind));
        assert_eq!(constructor_length(kind), 2.0);
        assert_eq!(constructor_length(crate::error::ERROR_KIND_TYPE_ERROR), 1.0);
        assert!(super::super::is_intrinsic_code(
            capture_stack_trace_info().code
        ));
    }
}
