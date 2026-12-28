//! Immutable internal WebAssembly constructor birth facts. These declarations
//! are namespace members, never additions to globalThis's public constructor list.
//! Actual call/construct behavior belongs to constructors, not this metadata layer.
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    object::{BuiltinConstructorDeclaration, BuiltinConstructorIdentity as Identity},
};
unsafe fn arguments_slice<'a>(arguments: *const f64, count: usize) -> &'a [f64] {
    assert!(count <= (isize::MAX as usize) / std::mem::size_of::<f64>());
    if count == 0 {
        return &[];
    }
    assert!(!arguments.is_null());
    std::slice::from_raw_parts(arguments, count)
}
extern "C" fn module_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(0, closure, receiver, args) }
}
const fn module_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args module_call, 1;
        with_declared(1), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}
extern "C" fn instance_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(1, closure, receiver, args) }
}
const fn instance_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args instance_call, 2;
        with_declared(2), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}
extern "C" fn memory_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(2, closure, receiver, args) }
}
const fn memory_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args memory_call, 1;
        with_declared(1), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}
extern "C" fn table_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(3, closure, receiver, args) }
}
const fn table_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args table_call, 2;
        with_declared(2), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}
extern "C" fn global_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(4, closure, receiver, args) }
}
const fn global_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args global_call, 2;
        with_declared(2), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}
extern "C" fn compileerror_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(5, closure, receiver, args) }
}
const fn compileerror_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args compileerror_call, 2;
        with_declared(2), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}
extern "C" fn linkerror_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(6, closure, receiver, args) }
}
const fn linkerror_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args linkerror_call, 2;
        with_declared(2), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}
extern "C" fn runtimeerror_call(
    closure: *const ClosureHeader,
    receiver: JsThis,
    arguments: *const f64,
    count: usize,
) -> f64 {
    // NativeArgs are rooted in constructors::call before its first allocation.
    let args = unsafe { arguments_slice(arguments, count) };
    unsafe { super::constructors::call(7, closure, receiver, args) }
}
const fn runtimeerror_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(native_args runtimeerror_call, 2;
        with_declared(2), with_length(1),
        with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
    }
}

pub(crate) const fn family(identity: Identity) -> Option<u8> {
    match identity {
        Identity::WasmModule => Some(0),
        Identity::WasmInstance => Some(1),
        Identity::WasmMemory => Some(2),
        Identity::WasmTable => Some(3),
        Identity::WasmGlobal => Some(4),
        Identity::WasmCompileError => Some(5),
        Identity::WasmLinkError => Some(6),
        Identity::WasmRuntimeError => Some(7),
        _ => None,
    }
}
const fn make_declaration(
    identity: Identity,
    name: &'static str,
    info: &'static JsFunctionInfo,
) -> BuiltinConstructorDeclaration {
    BuiltinConstructorDeclaration {
        identity,
        name,
        info,
        // Native ordinary wrappers carry their actual private metadata brand;
        // do not impersonate another builtin's reserved class/prototype serial.
        prototype_class: None,
        prototype_serial: None,
        prototype_callable: false,
        sealed_serial: None,
        named_serial: None,
        instance_identity: None,
        lazy: false,
        external: false,
        no_prototype: false,
        statics: &[],
        lock: None,
        phase_b: false,
        realm_seals_prototype: false,
        realm_seals_namespace: false,
    }
}
const DECLARATIONS: [BuiltinConstructorDeclaration; 8] = [
    make_declaration(Identity::WasmModule, "Module", module_info()),
    make_declaration(Identity::WasmInstance, "Instance", instance_info()),
    make_declaration(Identity::WasmMemory, "Memory", memory_info()),
    make_declaration(Identity::WasmTable, "Table", table_info()),
    make_declaration(Identity::WasmGlobal, "Global", global_info()),
    make_declaration(
        Identity::WasmCompileError,
        "CompileError",
        compileerror_info(),
    ),
    make_declaration(Identity::WasmLinkError, "LinkError", linkerror_info()),
    make_declaration(
        Identity::WasmRuntimeError,
        "RuntimeError",
        runtimeerror_info(),
    ),
];
pub(crate) fn identity_from_id(id: u32) -> Option<Identity> {
    let index = id.checked_sub(Identity::WasmModule as u32)?;
    DECLARATIONS.get(index as usize).map(|facts| facts.identity)
}
pub(crate) fn declaration(identity: Identity) -> Option<&'static BuiltinConstructorDeclaration> {
    family(identity).map(|kind| &DECLARATIONS[kind as usize])
}
/// Authenticate an actual current host-owned declared constructor. Matching a
/// code address alone never grants native intrinsic invocation privileges.
pub(crate) fn is_intrinsic_code(closure: *const ClosureHeader) -> bool {
    let address = closure as usize;
    if !address.is_multiple_of(std::mem::align_of::<ClosureHeader>())
        || !crate::gc::host_owns_payload(address)
    {
        return false;
    }
    unsafe {
        let header = crate::gc::header_from_trusted_user_ptr(closure.cast::<u8>());
        let required = crate::gc::GC_HEADER_SIZE + crate::closure::closure_payload_size(1);
        if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE
            || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
            || ((*header).size as usize) < required
        {
            return false;
        }
        let word = (*closure).capture_count;
        if word & crate::codegen_abi::CLOSURE_CAPTURE_COUNT_MASK != 1
            || word & crate::closure::NO_THIS_REBIND_FLAG == 0
        {
            return false;
        }
        let encoded = (word & crate::codegen_abi::CLOSURE_CONSTRUCT_MASK)
            >> crate::codegen_abi::CLOSURE_CONSTRUCT_SHIFT;
        for fact in &DECLARATIONS {
            if encoded == fact.identity as u32
                && std::ptr::eq((*closure).info, fact.info)
                && crate::closure::js_closure_get_capture_bits(closure, 0)
                    == crate::object::builtin_constructor_identity_word(fact.identity as u32)
            {
                return true;
            }
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wasm_constructor_facts_preserve_internal_identity_and_native_args() {
        let declared = [1, 2, 1, 2, 2, 2, 2, 2];
        for (kind, fact) in DECLARATIONS.iter().enumerate() {
            assert_eq!(family(fact.identity), Some(kind as u8));
            let word = (fact.identity as u32) << crate::codegen_abi::CLOSURE_CONSTRUCT_SHIFT;
            assert_eq!(Identity::from_header(word), Some(fact.identity));
            assert!(std::ptr::eq(fact.identity.declaration().info, fact.info));
            assert_eq!(identity_from_id(112 + kind as u32), Some(fact.identity));
            assert_eq!(fact.info.declared, declared[kind]);
            assert_eq!(crate::closure::info_length(fact.info), Some(1));
            assert_ne!(fact.info.flags & crate::codegen_abi::FN_REST_NATIVE_ARGS, 0);
            assert_ne!(fact.info.flags & crate::closure::FN_BUILTIN, 0);
            assert_ne!(fact.info.flags & crate::closure::FN_STRICT, 0);
            assert_eq!(fact.info.flags & crate::closure::FN_NON_CONSTRUCTOR, 0);
            assert!(
                !crate::object::GLOBAL_THIS_BUILTIN_CONSTRUCTORS
                    .iter()
                    .any(|public| public.identity == fact.identity)
            );
        }
        assert_eq!(identity_from_id(111), None);
        assert_eq!(identity_from_id(120), None);
        assert_eq!(family(Identity::TypedArray), None);
        assert!(declaration(Identity::TypedArray).is_none());
    }
}
