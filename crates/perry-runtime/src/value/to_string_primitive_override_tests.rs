//! ToPrimitive of exotic built-in instances calls their own overrides, and a
//! user method that throws does not use up the conversion depth.
use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis};
use crate::codegen_abi::{JsBody0, JsBodyUnwind0};

extern "C" fn seven(_: *const ClosureHeader, _: JsThis) -> f64 {
    7.0
}
static SEVEN: JsFunctionInfo = JsFunctionInfo::of(seven as JsBody0<ClosureHeader>);

extern "C-unwind" fn throws(_: *const ClosureHeader, _: JsThis) -> f64 {
    crate::exception::test_throw(13.0)
}
static THROWS: JsFunctionInfo = JsFunctionInfo::of(throws as JsBodyUnwind0<ClosureHeader>);

fn key(name: &[u8]) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ) as i64)
}

unsafe fn with_own(target: f64, name: &[u8], info: &'static JsFunctionInfo) {
    let method = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(info, 0) as i64);
    crate::proxy::js_reflect_set(target, key(name), method, target);
}

#[test]
fn a_buffer_with_its_own_value_of_converts_through_it() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let buffer = crate::value::js_nanbox_pointer(crate::buffer::js_buffer_alloc(2, 0) as i64);
        with_own(buffer, b"valueOf", &SEVEN);
        assert_eq!(super::exotic_instance_to_primitive(buffer, 1, false), 7.0);
    }
}

#[test]
fn a_caught_throw_from_to_string_leaves_no_conversion_level() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let base = super::to_primitive_levels_depth();
        let object = crate::object::js_object_alloc(0, 0);
        let object = crate::value::js_nanbox_pointer(object as i64);
        with_own(object, b"toString", &THROWS);
        for _ in 0..3 {
            let outcome =
                crate::exception::catch_js_throw(|| super::ordinary_to_primitive_string(object));
            assert_eq!(outcome.err(), Some(13.0));
            assert_eq!(
                super::to_primitive_levels_depth(),
                base,
                "the landing pad pops the level"
            );
        }
        with_own(object, b"toString", &SEVEN);
        assert_eq!(super::ordinary_to_primitive_string(object), Some(7.0));
        assert_eq!(super::to_primitive_levels_depth(), base);
    }
}
