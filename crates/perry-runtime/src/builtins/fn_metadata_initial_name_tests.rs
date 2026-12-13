//! [[InitialName]] of built-in functions in their NativeFunction text.
use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis};
use crate::codegen_abi::JsBody0;

extern "C" fn native(_: *const ClosureHeader, _: JsThis) -> f64 {
    0.0
}
static NATIVE: JsFunctionInfo = JsFunctionInfo::of(native as JsBody0<ClosureHeader>);

unsafe fn text(value: f64) -> String {
    let closure = crate::value::js_nanbox_get_pointer(value) as *const ClosureHeader;
    super::function_source_for_closure_info(closure, &*(*closure).info)
}

#[test]
fn a_constructor_is_named_by_its_construct_identity() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let map = crate::object::builtin_constructor_value("Map");
        assert_eq!(text(map), "function Map() { [native code] }");
    }
}

#[test]
fn a_native_method_is_named_by_the_name_of_its_birth() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let closure = crate::closure::js_closure_alloc(&NATIVE, 0);
        crate::object::native_module::set_bound_native_closure_metadata(closure, "push", 1);
        let value = crate::value::js_nanbox_pointer(closure as i64);
        assert_eq!(text(value), "function push() { [native code] }");
    }
}

#[test]
fn a_native_with_no_name_is_anonymous() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let closure = crate::closure::js_closure_alloc(&NATIVE, 0);
        let value = crate::value::js_nanbox_pointer(closure as i64);
        assert_eq!(text(value), "function () { [native code] }");
    }
}
