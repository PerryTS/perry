//! Actual internal constructor dispatch. Native identities do not become
//! standalone global names and never authenticate by a code-pointer whitelist.
use super::{
    bridge,
    common::*,
    constructor_facts as facts, descriptors as d, ffi, owned_resource as owners,
    surface::{self, Family},
};
use crate::{
    closure::{ClosureHeader, JsThis},
    gc::RuntimeHandleScope,
    object::BuiltinConstructorIdentity as Identity,
};
const IDENTITIES: [Identity; 8] = [
    Identity::WasmModule,
    Identity::WasmInstance,
    Identity::WasmMemory,
    Identity::WasmTable,
    Identity::WasmGlobal,
    Identity::WasmCompileError,
    Identity::WasmLinkError,
    Identity::WasmRuntimeError,
];
pub(crate) fn identity(kind: u8) -> Identity {
    *IDENTITIES
        .get(kind as usize)
        .expect("Wasm constructor family")
}
pub(crate) fn is_constructor_identity(identity: Identity) -> bool {
    facts::family(identity).is_some()
}
pub(crate) unsafe fn call(
    kind: u8,
    closure: *const ClosureHeader,
    _receiver: JsThis,
    args: &[f64],
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(boxed(closure));
    let args = scope.root_nanbox_f64_slice(args);
    if kind < 5 {
        fail(b"WebAssembly constructor requires new")
    }
    construct_direct(
        function.get_nanbox_f64(),
        &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
        function.get_nanbox_f64(),
    )
    .expect("Wasm error identity")
}
fn limits(limits: d::Limits) -> ffi::Limits {
    ffi::Limits {
        initial: limits.initial,
        maximum: limits.maximum.unwrap_or(0),
        flags: u32::from(limits.maximum.is_some())
            | if limits.address == d::AddressType::I64 {
                2
            } else {
                0
            },
        reserved: 0,
    }
}
pub(crate) unsafe fn construct_direct(function: f64, args: &[f64], new_target: f64) -> Option<f64> {
    let identity = crate::object::constructor_identity(function)?;
    let kind = facts::family(identity)?;
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let target = scope.root_nanbox_f64(new_target);
    let args = scope.root_nanbox_f64_slice(args);
    let argument = |index: usize| {
        args.get(index)
            .map_or_else(undefined, |value| value.get_nanbox_f64())
    };
    // Pinned Node26.5.1 oracle: even invalid source/module/descriptors perform
    // Get(newTarget, "prototype") before any per-family validation or Gets.
    let proto = scope.root_nanbox_f64(
        crate::object::global_this::host_core_intrinsics::get_prototype_from_constructor(
            target.get_nanbox_f64(),
            30 + kind as u32,
        ),
    );
    if kind >= 5 {
        return Some(
            crate::object::global_this::host_error_intrinsics::construct_with_prototype(
                0,
                proto.get_nanbox_f64(),
                argument(0),
                argument(1),
            ),
        );
    }
    // Engine work never performs authored Gets; all descriptor/coercion steps
    // happen here after the single rooted prototype result.
    match kind {
        0 => Some(bridge::module(
            argument(0),
            function.get_nanbox_f64(),
            proto.get_nanbox_f64(),
        )),
        1 => {
            let module = scope.root_nanbox_f64(argument(0));
            surface::cell(module.get_nanbox_f64(), Family::Module);

            Some(bridge::instance(
                module.get_nanbox_f64(),
                argument(1),
                function.get_nanbox_f64(),
                proto.get_nanbox_f64(),
            ))
        }
        2 | 3 | 4 => {
            let mut reason = std::ptr::null_mut();
            let native = match kind {
                2 => {
                    let descriptor = d::memory(argument(0));
                    if descriptor.shared {
                        fail(b"This WebAssembly engine does not support shared memories")
                    }
                    let native =
                        ffi::perry_wasm_host_memory_new_v2(limits(descriptor), &mut reason);
                    (native, proto.get_nanbox_f64(), Family::Memory)
                }
                3 => {
                    let descriptor = d::table(argument(0));
                    let element = match descriptor.element {
                        d::RefType::Func => 5,
                        d::RefType::Extern => 4,
                        _ => fail(
                            b"This WebAssembly engine does not support GC proposal table elements",
                        ),
                    };
                    let initial = if args.len() < 2 {
                        if element == 5 {
                            f64::from_bits(crate::value::TAG_NULL)
                        } else {
                            undefined()
                        }
                    } else {
                        argument(1)
                    };
                    let initial = scope.root_nanbox_f64(initial);
                    let initial = bridge::encode(initial.get_nanbox_f64(), element);
                    let native = ffi::perry_wasm_host_table_new_v2(
                        limits(descriptor.limits),
                        element,
                        initial,
                        &mut reason,
                    );
                    (native, proto.get_nanbox_f64(), Family::Table)
                }
                4 => {
                    let descriptor = d::global(argument(0));
                    let value = if argument(1).to_bits() == crate::value::TAG_UNDEFINED {
                        match descriptor.value_type {
                            d::ValueType::I32 | d::ValueType::F32 | d::ValueType::F64 => 0.0,
                            d::ValueType::I64 => crate::value::js_nanbox_bigint(
                                crate::bigint::js_bigint_from_i64(0) as i64,
                            ),
                            d::ValueType::FuncRef if args.len() < 2 => {
                                f64::from_bits(crate::value::TAG_NULL)
                            }
                            _ => argument(1),
                        }
                    } else {
                        argument(1)
                    };
                    let value = scope.root_nanbox_f64(value);
                    let kind = match descriptor.value_type {
                        d::ValueType::I32 => 0,
                        d::ValueType::I64 => 1,
                        d::ValueType::F32 => 2,
                        d::ValueType::F64 => 3,
                        d::ValueType::ExternRef => 4,
                        d::ValueType::FuncRef => 5,
                        _ => fail(
                            b"This WebAssembly engine does not support GC proposal global types",
                        ),
                    };
                    let value = bridge::encode(value.get_nanbox_f64(), kind);
                    let native = ffi::perry_wasm_host_global_new_v2(
                        value,
                        u32::from(descriptor.mutable),
                        &mut reason,
                    );
                    (native, proto.get_nanbox_f64(), Family::Global)
                }
                _ => unreachable!(),
            };
            if native.0.is_null() {
                crate::exception::throw_open(engine_error(function.get_nanbox_f64(), 7, reason))
            }
            let cell = scope.root_raw_mut_ptr(owners::new(
                owners::Kind::External,
                undefined(),
                function.get_nanbox_f64(),
                ffi::perry_wasm_host_extern_drop,
            ));
            cell.with_mut_ptr(|cell| owners::adopt(cell, owners::Kind::External, native.0));
            let result = scope
                .root_nanbox_f64(cell.with_mut_ptr(|cell| surface::new(native.2, cell, native.1)));
            if kind == 2 {
                super::memory_buffer::initialize(result.get_nanbox_f64());
            }
            refresh();
            Some(result.get_nanbox_f64())
        }
        _ => unreachable!(),
    }
}
