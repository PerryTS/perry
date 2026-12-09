use super::*;
use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis};
use std::cell::Cell;

thread_local! { static PROVIDER_CALLS: Cell<u32> = const { Cell::new(0) }; }

const PROVIDER_RESULT: f64 = 42.0;

extern "C" fn invocation(_: u64, _: u64, _: *const u64, _: u32) -> HostObjectResult {
    PROVIDER_CALLS.with(|c| c.set(c.get() + 1));
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits: PROVIDER_RESULT.to_bits(),
    }
}

extern "C" fn plus_one(_closure: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    value + 1.0
}

extern "C" fn throws(_closure: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    crate::exception::test_throw(value)
}

static PLUS_ONE: JsFunctionInfo = JsFunctionInfo::of(plus_one as perry_abi::JsBody1<ClosureHeader>)
    .with_flags(perry_abi::FN_STRICT);
static THROWS: JsFunctionInfo = JsFunctionInfo::of(throws as perry_abi::JsBody1<ClosureHeader>)
    .with_flags(perry_abi::FN_STRICT);

fn install() {
    crate::gc::initialize_runtime_fixture();
    assert!(perry_host_function_invocation_install_v1(Some(invocation)));
    PROVIDER_CALLS.with(|c| c.set(0));
}

fn provider_calls() -> u32 {
    PROVIDER_CALLS.with(Cell::get)
}

fn closure_value(info: &'static JsFunctionInfo, captures: u32) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, captures);
    f64::from_bits(crate::value::POINTER_TAG | closure as u64)
}

#[test]
fn perry_closure_is_an_ordinary_call() {
    install();
    let scope = RuntimeHandleScope::new();
    let f = scope.root_nanbox_f64(closure_value(&PLUS_ONE, 0));
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    assert_eq!(call_function(f.get_nanbox_f64(), undefined, &[1.0]), 2.0);
    assert_eq!(
        crate::object::global_this::host_reflect_intrinsics::call_with_native_invocation(
            f.get_nanbox_f64(),
            undefined,
            &[2.0]
        ),
        3.0
    );
    assert_eq!(
        provider_calls(),
        0,
        "a Perry closure must not enter the provider"
    );
}

#[test]
fn perry_closure_abrupt_completion_is_the_thrown_value() {
    install();
    let scope = RuntimeHandleScope::new();
    let f = scope.root_nanbox_f64(closure_value(&THROWS, 0));
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    assert_eq!(
        try_call_function(f.get_nanbox_f64(), undefined, &[7.0]),
        Err(7.0)
    );
    assert_eq!(provider_calls(), 0);
}

#[test]
fn native_binding_birth_enters_the_provider() {
    install();
    let scope = RuntimeHandleScope::new();
    let f = scope.root_nanbox_f64(closure_value(&PLUS_ONE, 0));
    unsafe {
        initialize_native_binding(
            (f.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut ClosureHeader,
            "native",
            1,
        );
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    assert_eq!(
        call_function(f.get_nanbox_f64(), undefined, &[1.0]),
        PROVIDER_RESULT
    );
    assert_eq!(provider_calls(), 1);
}

#[test]
fn bound_function_enters_the_provider() {
    install();
    let scope = RuntimeHandleScope::new();
    let f = scope.root_nanbox_f64(closure_value(&PLUS_ONE, 0));
    let this = [f64::from_bits(crate::value::TAG_UNDEFINED)];
    let bound = scope.root_nanbox_f64(unsafe {
        crate::closure::js_function_bind(f.get_nanbox_f64(), this.as_ptr(), 1)
    });
    assert_eq!(
        call_function(bound.get_nanbox_f64(), this[0], &[1.0]),
        PROVIDER_RESULT
    );
    assert_eq!(provider_calls(), 1);
}

#[test]
fn native_namespace_member_handle_is_a_runtime_call() {
    install();
    // `console.log` read as a value is a reified native-namespace handle: it has
    // no authored body, so the host provider (which cannot resolve it) is not
    // asked and the runtime dispatches it.
    crate::object::native_module_registry::js_nm_install_console();
    let scope = RuntimeHandleScope::new();
    let console = scope.root_nanbox_f64(unsafe {
        crate::object::method_call::spec_get_value(crate::object::js_get_global_this(), b"console")
    });
    let log = scope.root_nanbox_f64(unsafe {
        crate::object::method_call::spec_get_value(console.get_nanbox_f64(), b"log")
    });
    let info = crate::closure::closure_info(
        (log.get_nanbox_u64() & crate::value::POINTER_MASK) as *const ClosureHeader,
    )
    .expect("console.log is a closure");
    assert_eq!(info.code, crate::closure::BOUND_METHOD_FUNC_PTR);
    assert!(!call_enters_provider(log.get_nanbox_f64()));
    let _ = call_function(log.get_nanbox_f64(), console.get_nanbox_f64(), &[]);
    assert_eq!(provider_calls(), 0);
}

#[test]
fn blank_method_handle_is_a_runtime_call() {
    install();
    let scope = RuntimeHandleScope::new();
    let f = scope.root_nanbox_f64(closure_value(&crate::closure::BOUND_METHOD_INFO, 2));
    assert!(!call_enters_provider(f.get_nanbox_f64()));
}

#[test]
fn non_closure_callee_enters_the_provider() {
    install();
    for value in [f64::from_bits(crate::value::TAG_UNDEFINED), 1.5] {
        assert_eq!(try_call_function(value, 0.0, &[]), Ok(PROVIDER_RESULT));
    }
    let object = crate::object::js_object_alloc(0, 0);
    let value = f64::from_bits(crate::value::POINTER_TAG | object as u64);
    assert_eq!(try_call_function(value, 0.0, &[]), Ok(PROVIDER_RESULT));
    assert_eq!(provider_calls(), 3);
}
