//! Realm-owned async / generator function intrinsics for a native host.
//!
//! A host realm's graph (NativeCorePrototypes) allocates the ordinary objects
//! and these entry points populate them, so every node carries the realm's
//! creation metadata and the chains end at that realm's own intrinsics:
//!
//! ```text
//! async function          -> %AsyncFunction.prototype%          (39) -> %Function.prototype%
//! function*               -> %GeneratorFunction.prototype%      (40) -> %Function.prototype%
//! async function*         -> %AsyncGeneratorFunction.prototype% (41) -> %Function.prototype%
//! g.prototype             -> %GeneratorPrototype%               (42) -> %IteratorPrototype%
//! ag.prototype            -> %AsyncGeneratorPrototype%          (43) -> %AsyncIteratorPrototype% (44)
//! ```
//!
//! Constructors are families 139..141. Calling one is string code generation,
//! which a native AOT realm denies through the same policy as `Function`.
use super::host_core_intrinsics::{completion, define_data, factory_function, protected};
use crate::{gc::RuntimeHandleScope, object::host_objects::HostObjectResult, value::JSValue};

pub(crate) const ASYNC_FUNCTION_PROTOTYPE_FAMILY: u32 = 39;
pub(crate) const GENERATOR_FUNCTION_PROTOTYPE_FAMILY: u32 = 40;
pub(crate) const ASYNC_GENERATOR_FUNCTION_PROTOTYPE_FAMILY: u32 = 41;
pub(crate) const GENERATOR_PROTOTYPE_FAMILY: u32 = 42;
pub(crate) const ASYNC_GENERATOR_PROTOTYPE_FAMILY: u32 = 43;

/// The creation realm's intrinsic `family` for a host-owned `owner`, or
/// `None` outside a native host (or for a graph without that family), where
/// the per-agent stock towers stay authoritative.
pub(crate) fn realm_intrinsic(owner: usize, family: u32) -> Option<f64> {
    if !crate::gc::host_active() {
        return None;
    }
    super::host_core_intrinsics::intrinsic_default_prototype(
        crate::value::js_nanbox_pointer(owner as i64),
        family,
    )
}

fn boxed(raw: usize) -> f64 {
    crate::value::js_nanbox_pointer(raw as i64)
}

fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}

/// `[[DefineOwnProperty]]` of a well-known-symbol-keyed data property.
pub(crate) fn define_symbol_data(target: u64, symbol: &str, value: u64, writable: bool) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let value = scope.root_nanbox_u64(value);
    let key = scope.root_nanbox_f64(boxed(crate::symbol::well_known_symbol(symbol) as usize));
    let descriptor = scope.root_nanbox_f64(boxed(
        crate::object::js_object_alloc_null_proto(0, 0) as usize
    ));
    for (field, bits) in [
        ("value", value.get_nanbox_u64()),
        ("writable", JSValue::bool(writable).bits()),
        ("enumerable", crate::value::TAG_FALSE),
        ("configurable", crate::value::TAG_TRUE),
    ] {
        define_data(descriptor.get_nanbox_u64(), field, bits, true, true, true);
    }
    let result = crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
    assert_eq!(
        result.to_bits(),
        target.get_nanbox_u64(),
        "Intrinsic symbol property definition failed"
    );
}

fn set_parent(target: u64, parent: u64) {
    let result =
        crate::object::js_object_set_prototype_of(f64::from_bits(target), f64::from_bits(parent));
    assert_eq!(result.to_bits(), target, "Intrinsic parent link failed");
}

/// Populate one instance-side prototype the host graph allocated:
/// kind 0 %GeneratorPrototype% (parent %IteratorPrototype%), kind 1
/// %AsyncIteratorPrototype% (parent %Object.prototype%), kind 2
/// %AsyncGeneratorPrototype% (parent %AsyncIteratorPrototype%).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_generator_prototype_initialize_v1(
    kind: u32,
    prototype: u64,
    parent: u64,
    function_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(kind < 3 && crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let prototype = scope.root_nanbox_u64(prototype);
        let parent = scope.root_nanbox_u64(parent);
        let function = scope.root_nanbox_u64(function_proto);
        set_parent(prototype.get_nanbox_u64(), parent.get_nanbox_u64());
        if kind == 1 {
            let method = scope.root_nanbox_f64(factory_function(
                "[Symbol.asyncIterator]",
                super::generator::async_iterator_self_info(),
                0,
                false,
                function.get_nanbox_u64(),
            ));
            define_symbol_data(
                prototype.get_nanbox_u64(),
                "asyncIterator",
                method.get_nanbox_u64(),
                true,
            );
            return prototype.get_nanbox_f64();
        }
        let infos = super::generator::generator_method_infos(kind == 2);
        for (name, info) in ["next", "return", "throw"].into_iter().zip(infos) {
            let method = scope.root_nanbox_f64(factory_function(
                name,
                info,
                1,
                false,
                function.get_nanbox_u64(),
            ));
            define_data(
                prototype.get_nanbox_u64(),
                name,
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
        }
        let tag = scope.root_nanbox_f64(text(if kind == 2 {
            "AsyncGenerator"
        } else {
            "Generator"
        }));
        define_symbol_data(
            prototype.get_nanbox_u64(),
            "toStringTag",
            tag.get_nanbox_u64(),
            false,
        );
        prototype.get_nanbox_f64()
    }))
}

extern "C" fn function_kind_constructor(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    super::super::host_global::reject_codegen(1, crate::value::POINTER_TAG | closure as u64)
}

static FUNCTION_KIND_CONSTRUCTORS: [crate::closure::JsFunctionInfo; 3] = [
    crate::closure::JsFunctionInfo::of(
        function_kind_constructor as perry_abi::JsBody0<crate::closure::ClosureHeader>,
    ),
    crate::closure::JsFunctionInfo::of(
        function_kind_constructor as perry_abi::JsBody0<crate::closure::ClosureHeader>,
    ),
    crate::closure::JsFunctionInfo::of(
        function_kind_constructor as perry_abi::JsBody0<crate::closure::ClosureHeader>,
    ),
];

/// Whether `info` is one of this module's realm intrinsic method/constructor
/// bodies (native-intrinsic authentication is by exact info identity).
pub(crate) fn is_method_info(info: &crate::closure::JsFunctionInfo) -> bool {
    FUNCTION_KIND_CONSTRUCTORS
        .iter()
        .any(|entry| std::ptr::eq(entry, info))
        || std::ptr::eq(super::generator::async_iterator_self_info(), info)
        || [false, true]
            .into_iter()
            .flat_map(super::generator::generator_method_infos)
            .any(|entry| std::ptr::eq(entry, info))
}

/// The generator prototype methods by code: a realm that installs them
/// through the ordinary builtin path carries its own infos.
pub(crate) fn is_method_code(code: *const u8) -> bool {
    !code.is_null()
        && (super::generator::async_iterator_self_info().code == code
            || [false, true]
                .into_iter()
                .flat_map(super::generator::generator_method_infos)
                .any(|entry| entry.code == code))
}

/// Populate %AsyncFunction.prototype% (kind 0), %GeneratorFunction.prototype%
/// (kind 1) or %AsyncGeneratorFunction.prototype% (kind 2), allocated by the
/// host graph, and return its new constructor. `instance_proto` is the
/// generator kinds' %GeneratorPrototype% / %AsyncGeneratorPrototype% and is
/// ignored for kind 0.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_function_kind_initialize_v1(
    kind: u32,
    prototype: u64,
    function_proto: u64,
    instance_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(kind < 3 && crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let prototype = scope.root_nanbox_u64(prototype);
        let function = scope.root_nanbox_u64(function_proto);
        let instance = scope.root_nanbox_u64(instance_proto);
        let name = [
            "AsyncFunction",
            "GeneratorFunction",
            "AsyncGeneratorFunction",
        ][kind as usize];
        set_parent(prototype.get_nanbox_u64(), function.get_nanbox_u64());
        let constructor = scope.root_nanbox_f64(factory_function(
            name,
            &FUNCTION_KIND_CONSTRUCTORS[kind as usize],
            1,
            true,
            function.get_nanbox_u64(),
        ));
        define_data(
            constructor.get_nanbox_u64(),
            "prototype",
            prototype.get_nanbox_u64(),
            false,
            false,
            false,
        );
        define_data(
            prototype.get_nanbox_u64(),
            "constructor",
            constructor.get_nanbox_u64(),
            false,
            false,
            true,
        );
        if kind != 0 {
            define_data(
                prototype.get_nanbox_u64(),
                "prototype",
                instance.get_nanbox_u64(),
                false,
                false,
                true,
            );
            define_data(
                instance.get_nanbox_u64(),
                "constructor",
                prototype.get_nanbox_u64(),
                false,
                false,
                true,
            );
        }
        let tag = scope.root_nanbox_f64(text(name));
        define_symbol_data(
            prototype.get_nanbox_u64(),
            "toStringTag",
            tag.get_nanbox_u64(),
            false,
        );
        constructor.get_nanbox_f64()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realm_method_infos_are_pointer_stable_and_authenticated() {
        for is_async in [false, true] {
            let first = super::super::generator::generator_method_infos(is_async);
            let second = super::super::generator::generator_method_infos(is_async);
            for (a, b) in first.iter().zip(second.iter()) {
                assert!(std::ptr::eq(*a, *b));
                assert!(is_method_info(a));
            }
        }
        let sync = super::super::generator::generator_method_infos(false);
        let async_ = super::super::generator::generator_method_infos(true);
        for (a, b) in sync.iter().zip(async_.iter()) {
            assert!(
                !std::ptr::eq(*a, *b),
                "sync and async generator methods differ"
            );
        }
        assert!(is_method_info(
            super::super::generator::async_iterator_self_info()
        ));
        for constructor in &FUNCTION_KIND_CONSTRUCTORS {
            assert!(is_method_info(constructor));
            assert_eq!(constructor.flags & crate::closure::FN_NON_CONSTRUCTOR, 0);
        }
        static OTHER: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
            function_kind_constructor as perry_abi::JsBody0<crate::closure::ClosureHeader>,
        );
        assert!(!is_method_info(&OTHER));
    }

    #[test]
    fn families_do_not_collide_with_existing_graph_kinds() {
        let families = [
            ASYNC_FUNCTION_PROTOTYPE_FAMILY,
            GENERATOR_FUNCTION_PROTOTYPE_FAMILY,
            ASYNC_GENERATOR_FUNCTION_PROTOTYPE_FAMILY,
            GENERATOR_PROTOTYPE_FAMILY,
            ASYNC_GENERATOR_PROTOTYPE_FAMILY,
        ];
        assert_eq!(families, [39, 40, 41, 42, 43]);
    }

    #[test]
    fn outside_a_host_the_stock_towers_stay_authoritative() {
        // No native host is active in unit tests: no realm family resolves.
        assert!(!crate::gc::host_active());
        assert!(realm_intrinsic(0x1000, GENERATOR_PROTOTYPE_FAMILY).is_none());
    }
}
