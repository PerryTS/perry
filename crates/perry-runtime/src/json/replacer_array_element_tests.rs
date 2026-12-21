use super::*;
use crate::closure::{js_closure_alloc, ClosureHeader, JsFunctionInfo, JsThis};
use crate::codegen_abi::{JsBody0, JsBody2};
use crate::value;

fn parsed(json: &str) -> f64 {
    let source = js_string_from_bytes(json.as_ptr(), json.len() as u32);
    f64::from_bits(unsafe { super::super::test_json_parse_direct(source) }.bits())
}

fn text_of(word: f64) -> String {
    crate::string::with_string_value_bytes(word, |bytes| String::from_utf8(bytes.to_vec()).unwrap())
        .expect("a string")
}

fn closure(info: &'static JsFunctionInfo) -> f64 {
    value::js_nanbox_pointer(js_closure_alloc(info, 0) as i64)
}

fn arr_of(list: f64) -> *mut crate::ArrayHeader {
    value::js_nanbox_get_pointer(list) as *mut crate::ArrayHeader
}

fn indented(value: f64) -> String {
    let null = f64::from_bits(TAG_NULL);
    text_of(f64::from_bits(
        unsafe { js_json_stringify_full(value, null, 1.0) } as u64,
    ))
}

extern "C" fn identity(_: *const ClosureHeader, _: JsThis, _key: f64, value: f64) -> f64 {
    value
}
static IDENTITY: JsFunctionInfo =
    JsFunctionInfo::of(identity as JsBody2<ClosureHeader>).with_declared(2);

extern "C" fn shorten(_: *const ClosureHeader, this: JsThis) -> f64 {
    let arr = value::js_nanbox_get_pointer(f64::from_bits(this.bits())) as *mut _;
    crate::array::js_array_set_length(arr, 0.0);
    1.0
}
static SHORTEN: JsFunctionInfo = JsFunctionInfo::of(shorten as JsBody0<ClosureHeader>);

extern "C" fn forty_two(_: *const ClosureHeader, _: JsThis) -> f64 {
    42.0
}
static FORTY_TWO: JsFunctionInfo = JsFunctionInfo::of(forty_two as JsBody0<ClosureHeader>);

/// `[, ,]` whose prototype's getter `0` empties the array and returns 1, and
/// whose `1` is 9: the walk keeps its starting length and reads index 1 there.
fn shortened_by_its_prototype() -> f64 {
    let list = parsed("[0,0]");
    let hole = f64::from_bits(crate::value::TAG_HOLE);
    crate::array::js_array_set_f64(arr_of(list), 0, hole);
    crate::array::js_array_set_f64(arr_of(list), 1, hole);
    let proto = parsed(r#"{"1":9}"#);
    let bag = crate::object::js_object_alloc(0, 1);
    let get = js_string_from_bytes(b"get".as_ptr(), 3);
    crate::object::js_object_set_field_by_name(bag, get, closure(&SHORTEN));
    crate::object::js_object_define_property(
        proto,
        nanbox_string_f64(js_string_from_bytes(b"0".as_ptr(), 1)),
        value::js_nanbox_pointer(bag as i64),
    );
    crate::object::js_object_set_prototype_of(list, proto);
    list
}

#[test]
fn an_index_past_a_shortened_length_reads_the_prototype() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();

    let replacer = js_closure_alloc(&IDENTITY, 0);
    let replaced = unsafe {
        js_json_stringify_with_replacer(shortened_by_its_prototype(), 0, replacer as i64)
    };
    assert_eq!(text_of(value::js_nanbox_string(replaced as i64)), "[1,9]");
    assert_eq!(indented(shortened_by_its_prototype()), "[\n 1,\n 9\n]");
}

#[test]
fn an_indented_symbol_or_bigint_element_serializes_as_json_does() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();

    let list = parsed("[0]");
    let symbol = unsafe { crate::symbol::js_symbol_new_empty() };
    crate::array::js_array_set_f64(arr_of(list), 0, symbol);
    assert_eq!(indented(list), "[\n null\n]");

    let bigint = value::js_nanbox_bigint(crate::bigint::js_bigint_from_i64(1) as i64);
    crate::array::js_array_set_f64(arr_of(list), 0, bigint);
    let thrown = crate::exception::catch_js_throw(|| indented(list))
        .expect_err("a BigInt without toJSON is not serializable");
    let err = value::js_nanbox_get_pointer(thrown) as *const crate::error::ErrorHeader;
    let message = unsafe { (*err).message };
    assert_eq!(
        text_of(value::js_nanbox_string(message as i64)),
        "Do not know how to serialize a BigInt"
    );
}

#[test]
fn a_callable_proxy_inherited_as_an_array_to_json_is_called() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();

    crate::object::js_get_global_this();
    let handler = value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let to_json = crate::proxy::js_proxy_new(closure(&FORTY_TWO), handler);
    crate::object::js_object_set_field_by_name(
        crate::array::array_prototype_addr() as *mut crate::ObjectHeader,
        js_string_from_bytes(b"toJSON".as_ptr(), 6),
        to_json,
    );
    let json = unsafe { js_json_stringify(parsed("[1]"), 0) };
    assert_eq!(text_of(value::js_nanbox_string(json as i64)), "42");
}
