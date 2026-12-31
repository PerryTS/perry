//! Language factory kinds 6 Boolean, 7 BigInt and 8 WeakRef of a native-host
//! realm, and the WindowOrWorkerGlobalScope operations and value properties
//! the global function install adds.
//!
//! Each kind names an allocation-realm family pair: %Boolean.prototype% 56 /
//! Boolean 156, %BigInt.prototype% 57 / BigInt 157, %WeakRef.prototype% 58 /
//! WeakRef 158. The host creates the prototype first
//! (`perry_host_language_prototype_new_v1`), then the constructor
//! (`perry_host_language_intrinsic_new_v1`).
use super::{
    Identity, METHOD, Spec, define_data, factory_function, get_prototype_from_constructor, method,
    ordinary, symbol_data, text,
};
use crate::gc::RuntimeHandleScope;

pub(crate) const BOOLEAN_FAMILY: u32 = 56;
pub(crate) const BIGINT_FAMILY: u32 = 57;
pub(crate) const WEAKREF_FAMILY: u32 = 58;

/// The identity of language factory kinds 6..=8.
pub(super) fn identity(kind: u32) -> Option<Identity> {
    match kind {
        6 => Some(Identity::Boolean),
        7 => Some(Identity::BigInt),
        8 => Some(Identity::WeakRef),
        _ => None,
    }
}

/// The intrinsic prototype of kinds 6..=8. ECMA-262 20.3.3: %Boolean.prototype%
/// is itself a Boolean object whose [[BooleanData]] is false; 21.2.3
/// %BigInt.prototype% and 26.1.3 %WeakRef.prototype% are ordinary objects.
pub(super) fn prototype_new(kind: u32, object_proto: u64) -> Option<f64> {
    match kind {
        6 => Some(crate::builtins::native_boolean_object(
            false,
            f64::from_bits(object_proto),
        )),
        7 | 8 => Some(ordinary(object_proto)),
        _ => None,
    }
}

/// [[Construct]] of Boolean and WeakRef (BigInt is callable only).
pub(super) fn construct(identity: Identity, target: f64, args: &[f64]) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let args = scope.root_nanbox_f64_slice(args);
    match identity {
        Identity::Boolean => {
            // new Boolean(value): ToBoolean, then OrdinaryCreateFromConstructor.
            let value = args
                .first()
                .is_some_and(|arg| crate::value::js_is_truthy(arg.get_nanbox_f64()) != 0);
            let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
                target.get_nanbox_f64(),
                BOOLEAN_FAMILY,
            ));
            Some(crate::builtins::native_boolean_object(
                value,
                prototype.get_nanbox_f64(),
            ))
        }
        Identity::WeakRef => {
            // new WeakRef(target): CanBeHeldWeakly (TypeError) before
            // OrdinaryCreateFromConstructor. The instance is the runtime's
            // WeakRef cell (CLASS_ID_WEAKREF, weak field 0), which the host
            // collector reaches through the weak-collection adapter.
            let value = args
                .first()
                .map_or(f64::from_bits(crate::value::TAG_UNDEFINED), |arg| {
                    arg.get_nanbox_f64()
                });
            let weakref = scope.root_raw_mut_ptr(crate::weakref::js_weakref_new(value));
            let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
                target.get_nanbox_f64(),
                WEAKREF_FAMILY,
            ));
            weakref.with_mut_ptr(|raw: *mut crate::ObjectHeader| {
                crate::object::prototype_chain::object_set_static_prototype(
                    raw as usize,
                    prototype.get_nanbox_u64(),
                )
            });
            Some(weakref.with_mut_ptr(|raw: *mut crate::ObjectHeader| {
                crate::value::js_nanbox_pointer(raw as i64)
            }))
        }
        _ => None,
    }
}

/// The own members of kinds 6..=8 on the constructor and the prototype.
pub(super) fn install(kind: u32, constructor: u64, intrinsic_proto: u64, function_proto: u64) {
    let scope = RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_u64(constructor);
    let proto = scope.root_nanbox_u64(intrinsic_proto);
    let fp = scope.root_nanbox_u64(function_proto);
    let (statics, methods, tag): (&[Spec], &[Spec], Option<&str>) = match kind {
        6 => (&[], &boolean_methods(), None),
        7 => (&bigint_statics(), &bigint_methods(), Some("BigInt")),
        8 => (&[], &weakref_methods(), Some("WeakRef")),
        _ => unreachable!(),
    };
    for spec in statics {
        method(constructor.get_nanbox_u64(), fp.get_nanbox_u64(), *spec);
    }
    for spec in methods {
        method(proto.get_nanbox_u64(), fp.get_nanbox_u64(), *spec);
    }
    if let Some(tag) = tag {
        let tag = scope.root_nanbox_f64(text(tag));
        symbol_data(
            proto.get_nanbox_u64(),
            "toStringTag",
            tag.get_nanbox_u64(),
            false,
        );
    }
}

fn boolean_methods() -> [Spec; 2] {
    use crate::object::primitive_proto_thunks::*;
    [
        (
            "toString",
            unsafe { &*crate::fn_info!(boolean_proto_to_string_thunk, 0; with_flags(METHOD)) },
            0,
        ),
        (
            "valueOf",
            unsafe { &*crate::fn_info!(boolean_proto_value_of_thunk, 0; with_flags(METHOD)) },
            0,
        ),
    ]
}
fn bigint_methods() -> [Spec; 3] {
    use crate::object::primitive_proto_thunks::*;
    [
        (
            "toString",
            unsafe { &*crate::fn_info!(bigint_proto_to_string_thunk, 1; with_flags(METHOD)) },
            0,
        ),
        (
            "valueOf",
            unsafe { &*crate::fn_info!(bigint_proto_value_of_thunk, 0; with_flags(METHOD)) },
            0,
        ),
        (
            "toLocaleString",
            unsafe {
                &*crate::fn_info!(bigint_proto_to_locale_string_thunk, 1; with_rest(0), with_flags(METHOD))
            },
            0,
        ),
    ]
}
fn bigint_statics() -> [Spec; 2] {
    use super::super::bigint_promise::*;
    [
        (
            "asIntN",
            unsafe { &*crate::fn_info!(bigint_as_int_n_thunk, 2; with_flags(METHOD)) },
            2,
        ),
        (
            "asUintN",
            unsafe { &*crate::fn_info!(bigint_as_uint_n_thunk, 2; with_flags(METHOD)) },
            2,
        ),
    ]
}
fn weakref_methods() -> [Spec; 1] {
    [(
        "deref",
        unsafe {
            &*crate::fn_info!(crate::object::weakref_proto_thunks::weakref_proto_deref_thunk, 0; with_flags(METHOD))
        },
        0,
    )]
}

/// WindowOrWorkerGlobalScope operations the runtime implements (HTML 8.6,
/// 8.7, 2.7.8): Perry's FIFO is the realm's microtask queue in a native
/// host, so `queueMicrotask` shares it with Promise jobs.
fn window_function_specs() -> [Spec; 4] {
    use super::super::builtin_thunks::*;
    [
        (
            "queueMicrotask",
            unsafe {
                &*crate::fn_info!(super::super::array_error::global_this_queue_microtask_thunk, 1; with_declared(1), with_flags(METHOD))
            },
            1,
        ),
        (
            "structuredClone",
            unsafe {
                &*crate::fn_info!(native_args global_this_structured_clone_thunk, 2; with_declared(2), with_flags(METHOD))
            },
            1,
        ),
        (
            "atob",
            unsafe {
                &*crate::fn_info!(native_args global_this_atob_thunk, 1; with_declared(1), with_flags(METHOD))
            },
            1,
        ),
        (
            "btoa",
            unsafe {
                &*crate::fn_info!(native_args global_this_btoa_thunk, 1; with_declared(1), with_flags(METHOD))
            },
            1,
        ),
    ]
}

/// The Window operations (Web IDL: enumerable) and ECMA-262 19.1 NaN and
/// Infinity (non-writable, non-enumerable, non-configurable).
pub(super) fn install_window_globals(global: u64, function_proto: u64) {
    let scope = RuntimeHandleScope::new();
    let global = scope.root_nanbox_u64(global);
    let function_proto = scope.root_nanbox_u64(function_proto);
    for spec in window_function_specs() {
        let value = scope.root_nanbox_f64(factory_function(
            spec.0,
            spec.1,
            spec.2,
            false,
            function_proto.get_nanbox_u64(),
        ));
        define_data(
            global.get_nanbox_u64(),
            spec.0,
            value.get_nanbox_u64(),
            true,
            true,
            true,
        );
    }
    for (name, value) in [("NaN", f64::NAN), ("Infinity", f64::INFINITY)] {
        define_data(
            global.get_nanbox_u64(),
            name,
            value.to_bits(),
            false,
            false,
            false,
        );
    }
}

/// The member bodies of this module, for the intrinsic code check.
pub(super) fn specs() -> impl Iterator<Item = Spec> {
    boolean_methods()
        .into_iter()
        .chain(bigint_methods())
        .chain(bigint_statics())
        .chain(weakref_methods())
        .chain(window_function_specs())
}

#[cfg(test)]
#[path = "kinds_host_tests.rs"]
mod host_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_name_their_identities_and_families() {
        assert_eq!(identity(6), Some(Identity::Boolean));
        assert_eq!(identity(7), Some(Identity::BigInt));
        assert_eq!(identity(8), Some(Identity::WeakRef));
        assert_eq!(identity(5), None);
        assert_eq!(identity(9), None);
        assert_eq!(
            (BOOLEAN_FAMILY, BIGINT_FAMILY, WEAKREF_FAMILY),
            (56, 57, 58)
        );
        assert!(prototype_new(5, crate::value::TAG_NULL).is_none());
    }

    #[test]
    fn member_bodies_are_intrinsic_code() {
        for (name, info, _) in specs() {
            assert!(super::super::is_intrinsic_code(info.code), "{name}");
        }
        let names: Vec<_> = specs().map(|(name, _, _)| name).collect();
        for name in [
            "asIntN",
            "asUintN",
            "deref",
            "queueMicrotask",
            "structuredClone",
            "atob",
            "btoa",
        ] {
            assert!(names.contains(&name), "{name}");
        }
    }
}
