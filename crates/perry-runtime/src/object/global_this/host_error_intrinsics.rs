//! Realm-owned Error constructors over current Error cells and declaration facts.
use super::host_core_intrinsics::{
    completion, define_data, factory_function, get_prototype_from_constructor,
    intrinsic_default_prototype, protected,
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
    object::{
        global_this_tables::{self, BuiltinConstructorIdentity as Identity},
        host_objects::HostObjectResult,
    },
};

mod extras;

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
fn boxed<T>(ptr: *const T) -> f64 {
    crate::value::js_nanbox_pointer(ptr as i64)
}
fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}
fn fail(message: &[u8]) -> ! {
    crate::object::throw_object_type_error(message)
}
fn object(value: f64) -> bool {
    unsafe { crate::object::value_is_object_like(value) }
}
pub(crate) fn identity_kind(identity: Identity) -> Option<u32> {
    Some(match identity {
        Identity::Error => crate::error::ERROR_KIND_ERROR,
        Identity::TypeError => crate::error::ERROR_KIND_TYPE_ERROR,
        Identity::RangeError => crate::error::ERROR_KIND_RANGE_ERROR,
        Identity::ReferenceError => crate::error::ERROR_KIND_REFERENCE_ERROR,
        Identity::SyntaxError => crate::error::ERROR_KIND_SYNTAX_ERROR,
        Identity::EvalError => crate::error::ERROR_KIND_EVAL_ERROR,
        Identity::URIError => crate::error::ERROR_KIND_URI_ERROR,
        Identity::AggregateError => crate::error::ERROR_KIND_AGGREGATE_ERROR,
        _ => return None,
    })
}
fn identity_for_kind(kind: u32) -> Identity {
    match kind {
        crate::error::ERROR_KIND_ERROR => Identity::Error,
        crate::error::ERROR_KIND_TYPE_ERROR => Identity::TypeError,
        crate::error::ERROR_KIND_RANGE_ERROR => Identity::RangeError,
        crate::error::ERROR_KIND_REFERENCE_ERROR => Identity::ReferenceError,
        crate::error::ERROR_KIND_SYNTAX_ERROR => Identity::SyntaxError,
        crate::error::ERROR_KIND_EVAL_ERROR => Identity::EvalError,
        crate::error::ERROR_KIND_URI_ERROR => Identity::URIError,
        crate::error::ERROR_KIND_AGGREGATE_ERROR => Identity::AggregateError,
        _ => fail(b"Unknown native Error constructor kind"),
    }
}
pub(crate) fn is_constructor_identity(identity: Identity) -> bool {
    identity_kind(identity).is_some()
}
fn invoke(function: f64, receiver: f64, arguments: &[f64]) -> f64 {
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    crate::object::host_global::call_function(function, receiver, arguments)
}
fn get(receiver: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(text(name));
    crate::proxy::js_reflect_get(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    )
}
// Abstract ToString must reject Symbols and enter the actual callee realm for
// every user conversion callback. The ordinary fallback shares main's exact
// method-selection algorithm, with a native invocation continuation.
fn to_string(value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let primitive = if object(value.get_nanbox_f64()) {
        let symbol = scope.root_nanbox_f64(boxed(crate::symbol::well_known_symbol("toPrimitive")));
        let method = scope.root_nanbox_f64(crate::proxy::js_reflect_get(
            value.get_nanbox_f64(),
            symbol.get_nanbox_f64(),
            value.get_nanbox_f64(),
        ));
        if !matches!(
            method.get_nanbox_u64(),
            crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
        ) {
            if !crate::collection_iter::is_callable(method.get_nanbox_f64()) {
                fail(b"Symbol.toPrimitive is not callable");
            }
            let hint = scope.root_nanbox_f64(text("string"));
            let result = invoke(
                method.get_nanbox_f64(),
                value.get_nanbox_f64(),
                &[hint.get_nanbox_f64()],
            );
            if !crate::value::to_string_primitive::is_primitive_value(result) {
                fail(b"Cannot convert object to primitive value");
            }
            result
        } else {
            unsafe {
                crate::value::to_string_primitive::ordinary_to_primitive_with_invoker(
                    value.get_nanbox_f64(),
                    true,
                    |method, receiver| invoke(method, receiver, &[]),
                )
            }
        }
    } else {
        value.get_nanbox_f64()
    };
    let primitive = scope.root_nanbox_f64(primitive);
    crate::builtins::reject_symbol_to_string(primitive.get_nanbox_f64());
    crate::value::js_nanbox_string(
        crate::builtins::js_string_coerce(primitive.get_nanbox_f64()) as i64,
    )
}

fn construct(kind: u32, new_target: f64, message: f64, options: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(new_target);
    let message = scope.root_nanbox_f64(message);
    let options = scope.root_nanbox_f64(options);
    // GetPrototypeFromConstructor precedes message conversion and cause reads.
    let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
        target.get_nanbox_f64(),
        17 + kind,
    ));
    construct_with_prototype_impl(
        kind,
        prototype.get_nanbox_f64(),
        message.get_nanbox_f64(),
        options.get_nanbox_f64(),
    )
}
#[cfg(feature = "native-host-wasm")]
pub(crate) use construct_with_prototype_impl as construct_with_prototype;
pub(crate) fn construct_with_prototype_impl(
    kind: u32,
    prototype: f64,
    message: f64,
    options: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(prototype);
    let message = scope.root_nanbox_f64(message);
    let options = scope.root_nanbox_f64(options);
    if message.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
        message.set_nanbox_f64(to_string(message.get_nanbox_f64()));
    }
    let error = scope.root_nanbox_f64(boxed(crate::error::js_error_new_kind_from_value(
        kind,
        message.get_nanbox_f64(),
    )));
    crate::object::prototype_chain::object_set_static_prototype(
        (error.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        prototype.get_nanbox_u64(),
    );
    if object(options.get_nanbox_f64()) {
        let key = scope.root_nanbox_f64(text("cause"));
        // HasProperty and Get are separate, observable operations. Inherited
        // and explicitly undefined causes both create an own cause property.
        if crate::proxy::js_reflect_has(options.get_nanbox_f64(), key.get_nanbox_f64()).to_bits()
            == crate::value::TAG_TRUE
        {
            let cause = scope.root_nanbox_f64(crate::proxy::js_reflect_get(
                options.get_nanbox_f64(),
                key.get_nanbox_f64(),
                options.get_nanbox_f64(),
            ));
            unsafe {
                crate::error::error_set_cause(
                    (error.get_nanbox_u64() & crate::value::POINTER_MASK)
                        as *mut crate::error::ErrorHeader,
                    cause.get_nanbox_f64(),
                );
            }
        }
    }
    error.get_nanbox_f64()
}

pub(crate) unsafe fn construct_direct(function: f64, args: &[f64], new_target: f64) -> Option<f64> {
    let identity = global_this_tables::constructor_identity(function)?;
    let kind = identity_kind(identity)?;
    if kind == crate::error::ERROR_KIND_AGGREGATE_ERROR {
        return Some(extras::construct_aggregate_args(new_target, args));
    }
    Some(construct(
        kind,
        new_target,
        args.first().copied().unwrap_or_else(undefined),
        args.get(1).copied().unwrap_or_else(undefined),
    ))
}

extern "C" fn call(
    closure: *const ClosureHeader,
    _this: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    assert!(count == 0 || !arguments.is_null());
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(boxed(closure));
    let input = if count == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(arguments, count) }
    };
    let arguments = scope.root_nanbox_f64_slice(input);
    let identity = global_this_tables::constructor_identity(function.get_nanbox_f64())
        .expect("Error call requires its immutable constructor declaration");
    let kind = identity_kind(identity).expect("Error call declaration kind");
    let arg = |index: usize| {
        arguments
            .get(index)
            .map_or_else(undefined, |arg| arg.get_nanbox_f64())
    };
    let standalone = !crate::gc::host_active();
    if kind == crate::error::ERROR_KIND_AGGREGATE_ERROR {
        if standalone {
            return boxed(crate::error::js_aggregateerror_new_full(
                arg(0),
                arg(1),
                arg(2),
            ));
        }
        let arguments: Vec<f64> = arguments.iter().map(|arg| arg.get_nanbox_f64()).collect();
        return extras::construct_aggregate_args(function.get_nanbox_f64(), &arguments);
    }
    if standalone {
        return boxed(crate::error::js_error_new_kind_with_options_from_value(
            kind,
            arg(0),
            arg(1),
        ));
    }
    construct(kind, function.get_nanbox_f64(), arg(0), arg(1))
}

pub(crate) const fn call_info() -> *const JsFunctionInfo {
    crate::fn_info!(native_args call, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
}

extern "C" fn to_string_method(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    if !object(receiver.get_nanbox_f64()) {
        fail(b"Error.prototype.toString called on non-object");
    }
    let name = scope.root_nanbox_f64(get(receiver.get_nanbox_f64(), "name"));
    name.set_nanbox_f64(if name.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
        text("Error")
    } else {
        to_string(name.get_nanbox_f64())
    });
    let message = scope.root_nanbox_f64(get(receiver.get_nanbox_f64(), "message"));
    message.set_nanbox_f64(if message.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
        text("")
    } else {
        to_string(message.get_nanbox_f64())
    });
    // `name` and `message` may be inline (SSO) strings, which have no
    // StringHeader: measure them through the SSO-aware byte view.
    let length =
        |value: f64| crate::string::with_string_value_bytes(value, |b| b.len()).unwrap_or(0);
    if length(name.get_nanbox_f64()) == 0 {
        return message.get_nanbox_f64();
    }
    if length(message.get_nanbox_f64()) == 0 {
        return name.get_nanbox_f64();
    }
    let separator = scope.root_nanbox_f64(text(": "));
    let prefix = scope.root_nanbox_f64(crate::string::js_string_concat_box(
        name.get_nanbox_f64(),
        separator.get_nanbox_f64(),
    ));
    crate::string::js_string_concat_box(prefix.get_nanbox_f64(), message.get_nanbox_f64())
}

pub(crate) fn is_intrinsic_code(code: *const u8) -> bool {
    code == to_string_method as *const u8 || code == extras::capture_stack_trace_info().code
}

/// No family decision may read an Error payload before proving exact ownership.
pub(crate) fn owned_error(value: f64) -> Option<*mut crate::error::ErrorHeader> {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::gc::host_owns_payload(raw) {
        return None;
    }
    let header = unsafe { crate::gc::header_from_trusted_user_ptr(raw as *const u8) };
    if unsafe { (*header).obj_type } != crate::gc::GC_TYPE_ERROR
        || unsafe { (*header).size as usize }
            < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::error::ErrorHeader>()
        || unsafe { (*header).gc_flags } & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    Some(raw as *mut crate::error::ErrorHeader)
}

pub(crate) fn default_prototype(value: f64) -> Option<f64> {
    let error = owned_error(value)?;
    let kind = unsafe { (*error).error_kind };
    // DOMException is a separate platform family; AggregateError is family 22.
    let family = if matches!(kind, 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7) {
        17 + kind
    } else {
        17
    };
    intrinsic_default_prototype(value, family)
}

pub(crate) fn prototype_of(value: f64) -> Option<f64> {
    let error = owned_error(value)?;
    crate::object::prototype_chain::object_static_prototype(error as usize)
        .map(f64::from_bits)
        .or_else(|| default_prototype(value))
}

/// The fixed payload contributes only properties whose presence bit is live.
/// Metadata data/accessor overrides are handled before this by own_property.
pub(crate) unsafe fn builtin_own(error: *mut crate::error::ErrorHeader, name: &str) -> Option<f64> {
    if !crate::error::js_error_has_builtin_own_property(error, name) {
        return None;
    }
    Some(match name {
        "message" => {
            crate::value::js_nanbox_string(crate::error::js_error_get_message(error) as i64)
        }
        "stack" => crate::value::js_nanbox_string(crate::error::js_error_get_stack(error) as i64),
        "cause" => (*error).cause,
        "errors" => boxed((*error).errors),
        _ => return None,
    })
}

/// A complete Error Get: a miss continues through the actual prototype, never
/// through a process-global constructor or a payload name/message fallback.
pub(crate) fn get_property(target: f64, key: f64, receiver: f64) -> Option<f64> {
    owned_error(target)?;
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let receiver = scope.root_nanbox_f64(receiver);
    if let Some(property) = unsafe {
        crate::object::descriptors::own_property(target.get_nanbox_f64(), key.get_nanbox_f64())
    } {
        let (value, flags) = unsafe { property.value_and_flags() };
        if flags & crate::object::key_attrs::ENTRY_ACCESSOR == 0 {
            return Some(f64::from_bits(value));
        }
        if value == 0 || value == crate::value::TAG_UNDEFINED {
            return Some(undefined());
        }
        let getter = scope.root_nanbox_u64(value);
        return Some(invoke(
            getter.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            &[],
        ));
    }
    let prototype = prototype_of(target.get_nanbox_f64())
        .unwrap_or_else(|| fail(b"Error lacks its creation-realm prototype"));
    if prototype.to_bits() == crate::value::TAG_NULL {
        return Some(undefined());
    }
    let prototype = scope.root_nanbox_f64(prototype);
    Some(crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ))
}

pub(crate) fn property(target: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(text(name));
    get_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        target.get_nanbox_f64(),
    )
    .expect("native Error property receiver")
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_error_constructor_new_v1(
    kind: u32,
    function_prototype: u64,
    constructor_parent: u64,
    error_prototype: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let identity = identity_for_kind(kind);
        let scope = RuntimeHandleScope::new();
        let function = scope.root_nanbox_u64(function_prototype);
        let parent = scope.root_nanbox_u64(constructor_parent);
        let prototype = scope.root_nanbox_u64(error_prototype);
        let constructor =
            scope.root_raw_mut_ptr(global_this_tables::alloc_builtin_constructor(identity));
        constructor.with_mut_ptr(|raw: *mut ClosureHeader| {
            crate::closure::closure_set_static_prototype(raw as usize, parent.get_nanbox_u64())
        });
        let value =
            scope.root_nanbox_f64(constructor.with_mut_ptr(|raw: *mut ClosureHeader| boxed(raw)));
        let name = scope.root_nanbox_f64(text(identity.name()));
        define_data(
            value.get_nanbox_u64(),
            "name",
            name.get_nanbox_u64(),
            false,
            false,
            true,
        );
        define_data(
            value.get_nanbox_u64(),
            "length",
            extras::constructor_length(kind).to_bits(),
            false,
            false,
            true,
        );
        define_data(
            value.get_nanbox_u64(),
            "prototype",
            prototype.get_nanbox_u64(),
            false,
            false,
            false,
        );
        define_data(
            prototype.get_nanbox_u64(),
            "constructor",
            value.get_nanbox_u64(),
            true,
            false,
            true,
        );
        define_data(
            prototype.get_nanbox_u64(),
            "name",
            name.get_nanbox_u64(),
            true,
            false,
            true,
        );
        let empty = scope.root_nanbox_f64(text(""));
        define_data(
            prototype.get_nanbox_u64(),
            "message",
            empty.get_nanbox_u64(),
            true,
            false,
            true,
        );
        if kind == crate::error::ERROR_KIND_ERROR {
            let info = unsafe {
                &*crate::fn_info!(to_string_method, 0;
                with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT))
            };
            let method = scope.root_nanbox_f64(factory_function(
                "toString",
                info,
                0,
                false,
                function.get_nanbox_u64(),
            ));
            define_data(
                prototype.get_nanbox_u64(),
                "toString",
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
            extras::install_error_statics(value.get_nanbox_u64(), function.get_nanbox_u64());
        }
        value.get_nanbox_f64()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_call_preserves_cause_for_all_error_kinds() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        assert!(!crate::gc::host_active());
        let scope = RuntimeHandleScope::new();

        let kinds = [
            (Identity::Error, crate::error::ERROR_KIND_ERROR),
            (Identity::TypeError, crate::error::ERROR_KIND_TYPE_ERROR),
            (Identity::RangeError, crate::error::ERROR_KIND_RANGE_ERROR),
            (
                Identity::ReferenceError,
                crate::error::ERROR_KIND_REFERENCE_ERROR,
            ),
            (Identity::SyntaxError, crate::error::ERROR_KIND_SYNTAX_ERROR),
            (Identity::EvalError, crate::error::ERROR_KIND_EVAL_ERROR),
            (Identity::URIError, crate::error::ERROR_KIND_URI_ERROR),
        ];

        let opts_with_cause = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 0)));
        let cause_key = scope.root_nanbox_f64(text("cause"));
        // [[Set]] by value: "cause" is short enough to be an inline string,
        // which has no header to mask out.
        crate::object::property_ops::reflect::js_reflect_set(
            opts_with_cause.get_nanbox_f64(),
            cause_key.get_nanbox_f64(),
            42.0,
            opts_with_cause.get_nanbox_f64(),
        );

        let opts_empty = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 0)));
        let msg = scope.root_nanbox_f64(text("m"));

        for (identity, expected_kind) in kinds {
            let ctor =
                scope.root_raw_mut_ptr(global_this_tables::alloc_builtin_constructor(identity));

            let args = [msg.get_nanbox_f64(), opts_with_cause.get_nanbox_f64()];
            let result = ctor.with_mut_ptr(|raw: *mut ClosureHeader| {
                call(
                    raw,
                    JsThis::from_f64(undefined()),
                    args.as_ptr(),
                    args.len(),
                )
            });
            let err =
                (result.to_bits() & crate::value::POINTER_MASK) as *mut crate::error::ErrorHeader;
            unsafe {
                assert_eq!((*err).error_kind, expected_kind);
                assert!(
                    crate::error::js_error_has_builtin_own_property(err, "cause"),
                    "{:?} call without host must preserve options.cause",
                    identity
                );
                assert_eq!((*err).cause.to_bits(), 42.0_f64.to_bits());
            }

            let args_empty = [msg.get_nanbox_f64(), opts_empty.get_nanbox_f64()];
            let result_empty = ctor.with_mut_ptr(|raw: *mut ClosureHeader| {
                call(
                    raw,
                    JsThis::from_f64(undefined()),
                    args_empty.as_ptr(),
                    args_empty.len(),
                )
            });
            let err_empty = (result_empty.to_bits() & crate::value::POINTER_MASK)
                as *mut crate::error::ErrorHeader;
            unsafe {
                assert!(!crate::error::js_error_has_builtin_own_property(
                    err_empty, "cause"
                ));
            }
        }
    }
}
