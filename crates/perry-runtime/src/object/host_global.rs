//! The entered native realm owns its outer; these slots contain code only.
mod binding_read;
mod call;
pub use binding_read::js_global_binding_probe;
pub(crate) use call::{
    call_enters_provider, call_function, initialize_native_binding, try_call_function,
};
#[cfg(test)]
#[path = "host_global_binding_tests.rs"]
mod binding_tests;
#[cfg(test)]
#[path = "host_global_hostcall_tests.rs"]
mod hostcall_tests;

use super::host_objects::HostObjectResult;
use crate::gc::RuntimeHandleScope;
type Provider = extern "C" fn() -> HostObjectResult;
type Invocation = extern "C" fn(u64, u64, *const u64, u32) -> HostObjectResult;
type CodeGeneration = extern "C" fn(u32, u64) -> HostObjectResult;
crate::perry_thread_local! {
    static GLOBAL: std::cell::Cell<Option<Provider>> = const { std::cell::Cell::new(None) };
    static GLOBAL_OBJECT: std::cell::Cell<Option<Provider>> = const { std::cell::Cell::new(None) };
    static INVOCATION: std::cell::Cell<Option<Invocation>> = const { std::cell::Cell::new(None) };
    static CODE_GENERATION: std::cell::Cell<Option<CodeGeneration>> = const { std::cell::Cell::new(None) };
}
macro_rules! install {
    ($name:ident, $ty:ty, $slot:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(callback: Option<$ty>) -> bool {
            let Some(callback) = callback else {
                return false;
            };
            $slot.with(|slot| {
                if let Some(old) = slot.get() {
                    return old as usize == callback as usize;
                }
                slot.set(Some(callback));
                true
            })
        }
    };
}
install!(perry_host_global_install_v1, Provider, GLOBAL);
install!(perry_host_global_object_install_v1, Provider, GLOBAL_OBJECT);
install!(
    perry_host_function_invocation_install_v1,
    Invocation,
    INVOCATION
);
install!(
    perry_host_codegen_install_v1,
    CodeGeneration,
    CODE_GENERATION
);

pub(crate) fn current() -> Option<f64> {
    let provider = GLOBAL.with(|slot| slot.get())?;
    let result = provider();
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1);
    if result.status == 1 {
        crate::exception::throw_open(f64::from_bits(result.bits));
    }
    assert!(
        super::perry_host_object_is_v1(result.bits),
        "entered global must be a live native outer"
    );
    Some(f64::from_bits(result.bits))
}

/// The entered realm's [[GlobalObject]]: the global Environment Record's
/// object record [[BindingObject]] (ES GlobalEnv; HTML: the inner Window, or
/// a worker's WorkerGlobalScope). Identifier resolution through the global
/// environment reads it, receiver included; `globalThis` stays [[GlobalThisValue]]
/// (`current`). The provider is asked on every call: the slot holds code only.
/// `None` when no provider is installed or no realm is entered (status 1): the
/// caller then resolves on `current`, exactly as without the provider.
pub(crate) fn binding_object() -> Option<f64> {
    let provider = GLOBAL_OBJECT.with(|slot| slot.get())?;
    let result = provider();
    debug_assert_eq!(result.reserved, 0);
    debug_assert!(result.status <= 1);
    (result.status == 0).then(|| f64::from_bits(result.bits))
}

pub(crate) fn invoke_function(target: f64, receiver: f64, arguments: &[f64]) -> Result<f64, f64> {
    let callback = INVOCATION
        .with(|slot| slot.get())
        .expect("native invocation provider not installed");
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = unsafe { super::host_objects::root_native_callback_value(&scope, receiver) };
    let roots: crate::gc::RootedSlice<'_> = arguments
        .iter()
        .map(|&arg| unsafe { super::host_objects::root_native_callback_value(&scope, arg) })
        .collect();
    let words: Vec<_> = roots.iter().map(|arg| arg.get_nanbox_u64()).collect();
    let result = callback(
        target.get_nanbox_u64(),
        receiver.get_nanbox_u64(),
        words.as_ptr(),
        words.len().try_into().expect("too many native arguments"),
    );
    assert_eq!(result.reserved, 0);
    let value = scope.root_nanbox_u64(result.bits);
    match result.status {
        0 => Ok(value.get_nanbox_f64()),
        1 => Err(value.get_nanbox_f64()),
        _ => panic!("invalid native invocation completion"),
    }
}

pub(crate) fn reject_codegen(kind: u32, function: u64) -> ! {
    let callback = CODE_GENERATION.with(|slot| slot.get());
    let Some(callback) = callback else {
        super::throw_object_type_error(b"Native AOT renderer cannot generate code from strings");
    };
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_u64(function);
    let result = callback(kind, function.get_nanbox_u64());
    assert_eq!(result.reserved, 0);
    assert_eq!(
        result.status, 1,
        "native AOT code generation must return a denial"
    );
    let reason = scope.root_nanbox_u64(result.bits).get_nanbox_f64();
    drop(scope);
    crate::exception::throw_open(reason)
}
extern "C" fn native_eval(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    source: f64,
) -> f64 {
    if !crate::value::JSValue::from_bits(source.to_bits()).is_any_string() {
        return source;
    }
    reject_codegen(0, crate::value::POINTER_TAG | closure as u64)
}
extern "C" fn native_function(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    reject_codegen(1, crate::value::POINTER_TAG | closure as u64)
}
static EVAL: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
    native_eval as perry_abi::JsBody1<crate::closure::ClosureHeader>,
)
.with_flags(perry_abi::FN_STRICT | perry_abi::FN_NON_CONSTRUCTOR);
static FUNCTION: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
    native_function as perry_abi::JsBody0<crate::closure::ClosureHeader>,
)
.with_flags(perry_abi::FN_STRICT);

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_codegen_function_new_v1(
    kind: u32,
    prototype: u64,
) -> HostObjectResult {
    assert!(kind <= 1);
    let scope = RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_u64(prototype);
    let closure = crate::closure::js_closure_alloc(if kind == 0 { &EVAL } else { &FUNCTION }, 0);
    let function = scope.root_nanbox_u64(crate::value::POINTER_TAG | closure as u64);
    assert!(super::perry_host_function_link_prototype_v1(
        function.get_nanbox_u64(),
        prototype.get_nanbox_u64()
    ));
    let publish = if kind == 0 {
        super::perry_host_function_metadata_v1
    } else {
        super::perry_host_constructor_metadata_v1
    };
    assert!(unsafe {
        publish(
            function.get_nanbox_u64(),
            1,
            if kind == 0 {
                b"eval".as_ptr()
            } else {
                b"Function".as_ptr()
            },
            if kind == 0 { 4 } else { 8 },
        )
    });
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits: function.get_nanbox_u64(),
    }
}

pub(super) fn is_codegen_endpoint(closure: *const crate::closure::ClosureHeader) -> bool {
    crate::closure::closure_info(closure)
        .is_some_and(|info| std::ptr::eq(info, &EVAL) || std::ptr::eq(info, &FUNCTION))
}

/// OrdinaryToPrimitive(value, string) reads each method on the actual receiver.
pub(crate) unsafe fn ordinary_to_primitive_string(value: f64) -> Option<f64> {
    if !crate::builtins::arithmetic::js_value_is_object(value)
        && super::class_ref_id(value).is_none()
    {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    for name in [b"toString".as_slice(), b"valueOf".as_slice()] {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
        let method = crate::proxy::js_reflect_get_with_explicit_receiver(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
        );
        let method = scope.root_nanbox_f64(method);
        if !super::value_is_callable(method.get_nanbox_f64()) {
            continue;
        }
        let _boundary = super::prototype_chain::UserCodeResolutionBoundary::enter();
        let result = call_function(method.get_nanbox_f64(), receiver.get_nanbox_f64(), &[]);
        if !crate::builtins::arithmetic::js_value_is_object(result)
            && super::class_ref_id(result).is_none()
        {
            return Some(result);
        }
    }
    super::throw_object_type_error(b"Cannot convert object to primitive value");
}
