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

unsafe fn array_of(values: &[f64]) -> f64 {
    let mut array = crate::array::js_array_alloc(values.len() as u32);
    for &value in values {
        array = crate::array::js_array_push_f64(array, value);
    }
    crate::value::js_nanbox_pointer(array as i64)
}

unsafe fn text(value: f64) -> String {
    let string = crate::value::js_jsvalue_to_string(value);
    let bytes = std::slice::from_raw_parts(
        crate::string::string_data(string),
        (*string).byte_len as usize,
    );
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn an_array_converts_through_its_own_method() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let array = array_of(&[5.0]);
        assert_eq!(text(array), "5");
        assert_eq!(crate::builtins::js_number_coerce(array), 5.0);

        // The string hint reads `toString` first, the number hint `valueOf`.
        with_own(array, b"valueOf", &SEVEN);
        assert_eq!(text(array), "5");
        assert_eq!(crate::builtins::js_number_coerce(array), 7.0);

        let array = array_of(&[5.0]);
        with_own(array, b"toString", &SEVEN);
        assert_eq!(text(array), "7");
        assert_eq!(text(array_of(&[1.0, array])), "1,7");
        assert_eq!(text(crate::object::js_to_property_key(array)), "7");
        assert_eq!(crate::builtins::js_number_coerce(array), 7.0);

        let array = array_of(&[5.0]);
        with_own(array, b"toString", &THROWS);
        let outcome = crate::exception::catch_js_throw(|| text(array));
        assert_eq!(outcome.err(), Some(13.0));
    }
}

#[test]
fn a_date_of_an_array_parses_its_text() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let time =
            |value| crate::date::date_cell_timestamp(crate::date::js_date_new_from_value(value));
        assert_eq!(time(array_of(&[key(b"2020-01-02")])), 1_577_923_200_000.0);
        assert!(time(array_of(&[])).is_nan());
        let array = array_of(&[5.0]);
        with_own(array, b"valueOf", &SEVEN);
        assert_eq!(time(array), 7.0);
    }
}
