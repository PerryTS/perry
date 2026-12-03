//! Genuine realm-owned namespace/constructor graph for C++ startup. The caller
//! roots its graph as each completion returns; no standalone singleton is used.
use super::{common::*, constructors, methods};
use crate::{
    gc::RuntimeHandleScope,
    object::{global_this::host_core_intrinsics as core, host_objects::HostObjectResult},
    value::JSValue,
};
const NAMES: [&str; 8] = [
    "Module",
    "Instance",
    "Memory",
    "Table",
    "Global",
    "CompileError",
    "LinkError",
    "RuntimeError",
];
pub(super) fn method(id: u8, function_proto: u64) -> f64 {
    let spec = methods::spec(id);
    core::factory_function(spec.name, spec.info, spec.length, false, function_proto)
}
fn data_method(target: f64, name: &'static str, id: u8, function_proto: u64) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let value = scope.root_nanbox_f64(method(id, function_proto));
    define(
        target.get_nanbox_f64(),
        name,
        value.get_nanbox_f64(),
        true,
        false,
        true,
    )
}
fn accessor(
    target: f64,
    name: &'static str,
    get: Option<u8>,
    set: Option<u8>,
    function_proto: u64,
) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let getter = scope.root_nanbox_f64(get.map_or_else(undefined, |id| method(id, function_proto)));
    let setter = scope.root_nanbox_f64(set.map_or_else(undefined, |id| method(id, function_proto)));
    let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    let descriptor = scope.root_nanbox_f64(
        descriptor.with_mut_ptr::<crate::ObjectHeader, _>(|descriptor| boxed(descriptor)),
    );
    define(
        descriptor.get_nanbox_f64(),
        "get",
        getter.get_nanbox_f64(),
        true,
        true,
        true,
    );
    define(
        descriptor.get_nanbox_f64(),
        "set",
        setter.get_nanbox_f64(),
        true,
        true,
        true,
    );
    define(
        descriptor.get_nanbox_f64(),
        "enumerable",
        boolean(true),
        true,
        true,
        true,
    );
    define(
        descriptor.get_nanbox_f64(),
        "configurable",
        boolean(true),
        true,
        true,
        true,
    );
    let key = scope.root_nanbox_f64(text(name));
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
}
fn tag(target: f64, name: &str) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let name = scope.root_nanbox_f64(text(name));
    let symbol = scope.root_nanbox_u64(
        JSValue::pointer(crate::symbol::well_known_symbol("toStringTag").cast::<u8>()).bits(),
    );
    let descriptor = scope.root_nanbox_f64(unsafe {
        crate::object::build_data_descriptor(name.get_nanbox_f64(), false, false, true)
    });
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        symbol.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_wasm_intrinsic_new_v2(
    kind: u32,
    prototype: u64,
    function_proto: u64,
    constructor_parent: u64,
) -> HostObjectResult {
    core::completion(core::protected(|| {
        assert!(crate::gc::host_active() && kind < 8);
        let scope = RuntimeHandleScope::new();
        let prototype = scope.root_nanbox_u64(prototype);
        let function_proto = scope.root_nanbox_u64(function_proto);
        let parent = scope.root_nanbox_u64(constructor_parent);
        let constructor = scope.root_raw_mut_ptr(crate::object::alloc_builtin_constructor(
            constructors::identity(kind as u8),
        ));
        constructor.with_mut_ptr::<crate::closure::ClosureHeader, _>(|constructor| {
            crate::closure::closure_set_static_prototype(
                constructor as usize,
                parent.get_nanbox_u64(),
            )
        });
        let constructor = scope.root_nanbox_f64(
            constructor
                .with_mut_ptr::<crate::closure::ClosureHeader, _>(|constructor| boxed(constructor)),
        );
        define(
            constructor.get_nanbox_f64(),
            "name",
            text(NAMES[kind as usize]),
            false,
            false,
            true,
        );
        define(
            constructor.get_nanbox_f64(),
            "length",
            1.0,
            false,
            false,
            true,
        );
        define(
            constructor.get_nanbox_f64(),
            "prototype",
            prototype.get_nanbox_f64(),
            false,
            false,
            false,
        );
        define(
            prototype.get_nanbox_f64(),
            "constructor",
            constructor.get_nanbox_f64(),
            true,
            false,
            true,
        );
        match kind {
            0 => {
                for (name, id) in [("exports", 10), ("imports", 11), ("customSections", 12)] {
                    data_method(
                        constructor.get_nanbox_f64(),
                        name,
                        id,
                        function_proto.get_nanbox_u64(),
                    )
                }
            }
            1 => accessor(
                prototype.get_nanbox_f64(),
                "exports",
                Some(20),
                None,
                function_proto.get_nanbox_u64(),
            ),
            2 => {
                accessor(
                    prototype.get_nanbox_f64(),
                    "buffer",
                    Some(30),
                    None,
                    function_proto.get_nanbox_u64(),
                );
                data_method(
                    prototype.get_nanbox_f64(),
                    "grow",
                    31,
                    function_proto.get_nanbox_u64(),
                )
            }
            3 => {
                accessor(
                    prototype.get_nanbox_f64(),
                    "length",
                    Some(40),
                    None,
                    function_proto.get_nanbox_u64(),
                );
                for (name, id) in [("get", 41), ("set", 42), ("grow", 43)] {
                    data_method(
                        prototype.get_nanbox_f64(),
                        name,
                        id,
                        function_proto.get_nanbox_u64(),
                    )
                }
            }
            4 => {
                accessor(
                    prototype.get_nanbox_f64(),
                    "value",
                    Some(50),
                    Some(51),
                    function_proto.get_nanbox_u64(),
                );
                data_method(
                    prototype.get_nanbox_f64(),
                    "valueOf",
                    52,
                    function_proto.get_nanbox_u64(),
                )
            }
            5..=7 => {
                define(
                    prototype.get_nanbox_f64(),
                    "name",
                    text(NAMES[kind as usize]),
                    true,
                    false,
                    true,
                );
                define(
                    prototype.get_nanbox_f64(),
                    "message",
                    text(""),
                    true,
                    false,
                    true,
                )
            }
            _ => unreachable!(),
        }
        if kind < 5 {
            tag(
                prototype.get_nanbox_f64(),
                &format!("WebAssembly.{}", NAMES[kind as usize]),
            );
        }
        constructor.get_nanbox_f64()
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_wasm_namespace_new_v2(
    object_proto: u64,
    function_proto: u64,
    constructors: *const u64,
    count: u32,
) -> HostObjectResult {
    core::completion(core::protected(|| {
        assert!(crate::gc::host_active() && count == 8 && !constructors.is_null());
        let scope = RuntimeHandleScope::new();
        let object_proto = scope.root_nanbox_u64(object_proto);
        let function_proto = scope.root_nanbox_u64(function_proto);
        let input = unsafe { std::slice::from_raw_parts(constructors, 8) };
        let constructors: Vec<_> = input
            .iter()
            .map(|bits| scope.root_nanbox_u64(*bits))
            .collect();
        let namespace = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        let namespace = scope.root_nanbox_f64(
            namespace.with_mut_ptr::<crate::ObjectHeader, _>(|namespace| boxed(namespace)),
        );
        crate::object::js_object_set_prototype_of(
            namespace.get_nanbox_f64(),
            object_proto.get_nanbox_f64(),
        );
        for (i, name) in NAMES.iter().enumerate() {
            define(
                namespace.get_nanbox_f64(),
                name,
                constructors[i].get_nanbox_f64(),
                true,
                false,
                true,
            )
        }
        for (name, id) in [
            ("compile", 0),
            ("instantiate", 1),
            ("validate", 2),
            ("compileStreaming", 3),
            ("instantiateStreaming", 4),
        ] {
            data_method(
                namespace.get_nanbox_f64(),
                name,
                id,
                function_proto.get_nanbox_u64(),
            )
        }
        tag(namespace.get_nanbox_f64(), "WebAssembly");
        namespace.get_nanbox_f64()
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_wasm_native_install_v2() -> bool {
    if !crate::gc::host_active() {
        return false;
    }
    unsafe extern "C" {
        fn perry_wasm_host_register();
    }
    unsafe {
        perry_wasm_host_register();
        if super::ffi::perry_wasm_host_install_custody_v2(&super::custody::BRIDGE) != 1 {
            return false;
        }
    }
    crate::gc::gc_register_mutable_root_scanner_named_once(
        super::custody::SCANNER,
        super::custody::scan,
    );
    INSTALLED.with(|flag| flag.set(true));
    true
}

thread_local! {static INSTALLED:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
pub(super) fn installed() -> bool {
    INSTALLED.with(std::cell::Cell::get)
}
pub(super) fn mark_finished() {
    INSTALLED.with(|flag| flag.set(false));
}
