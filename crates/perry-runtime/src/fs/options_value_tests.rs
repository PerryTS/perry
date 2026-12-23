//! Reading an fs option from a source of every kind.
use super::*;

extern "C" fn answers(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn boxed(cell: usize) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(cell as *const u8).bits())
}

fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(js_string_from_bytes(value.as_ptr(), value.len() as u32) as i64)
}

/// A function with `count` own properties, the last of them `flag`.
fn function(count: usize) -> f64 {
    let cell =
        crate::closure::js_closure_alloc(crate::fn_info!(answers, 0; with_declared(0)), 0) as usize;
    for i in 1..count {
        crate::closure::closure_set_dynamic_prop(cell, &format!("p{i}"), i as f64);
    }
    crate::closure::closure_set_dynamic_prop(cell, "flag", text("a"));
    boxed(cell)
}

#[test]
fn an_option_of_a_function_is_its_property() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    for count in 1..5 {
        let options = function(count);
        unsafe {
            assert_eq!(options_string_field(options, b"flag").as_deref(), Some("a"));
            assert!(options_field_value(options, b"mode").is_none());
            assert!(options_bool_field(options, b"flag"));
        }
    }
}

#[test]
fn a_function_is_no_options_where_node_takes_a_string_or_an_object() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let ignored = validate::validate_string_or_object_options("options", function(1));
    assert_eq!(ignored.to_bits(), crate::value::TAG_UNDEFINED);
    for kept in [
        text("utf8"),
        boxed(crate::object::js_object_alloc_plain(0) as usize),
    ] {
        let options = validate::validate_string_or_object_options("options", kept);
        assert_eq!(options.to_bits(), kept.to_bits());
    }
}

#[test]
fn a_number_is_neither_options_nor_a_string_option() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let object = crate::object::js_object_alloc_plain(0);
    let name = js_string_from_bytes(b"flag".as_ptr(), 4);
    for number in [5.0, 0.5, -0.0, 1e300] {
        crate::object::js_object_set_field_by_name(object, name, number);
        unsafe {
            assert_eq!(options_string_field(boxed(object as usize), b"flag"), None);
            assert!(options_field_value(number, b"flag").is_none());
        }
    }
}
