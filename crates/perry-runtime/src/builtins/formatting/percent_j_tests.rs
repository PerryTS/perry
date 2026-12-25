//! `%j` is node's `tryStringify` (lib/internal/util/inspect.js): the text of
//! `JSON.stringify`; the circular-structure TypeError gives `[Circular]`,
//! every other throw goes on to the caller.
use crate::closure::{ClosureHeader, JsThis};
use crate::exception::catch_js_throw;
use crate::string::js_string_from_bytes;

fn text(s: &str) -> f64 {
    crate::value::js_nanbox_string(js_string_from_bytes(s.as_ptr(), s.len() as u32) as i64)
}

fn object() -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 1) as i64)
}

fn set(obj: f64, key: &str, value: f64) {
    crate::object::js_object_set_field_by_name(
        crate::value::js_nanbox_get_pointer(obj) as *mut crate::ObjectHeader,
        js_string_from_bytes(key.as_ptr(), key.len() as u32),
        value,
    );
}

/// `util.format("%j", value)`.
fn percent_j(value: f64) -> String {
    let args = crate::array::js_array_alloc(2);
    let args = crate::array::js_array_push_f64(args, text("%j"));
    let args = crate::array::js_array_push_f64(args, value);
    let out = super::js_util_format(args);
    crate::builtins::formatting::jsvalue_string_content(out).expect("a string")
}

fn with_json(test: impl FnOnce()) {
    let _global = crate::gc::global_side_table_test_lock();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    super::install_json_format();
    test();
}

extern "C" fn forty_two(_: *const ClosureHeader, _: JsThis) -> f64 {
    42.0
}

extern "C-unwind" fn throws_seven(_: *const ClosureHeader, _: JsThis) -> f64 {
    crate::exception::test_throw(7.0)
}

/// Throws `new Error( <the circular message> )`: the message, not the name.
extern "C-unwind" fn throws_plain_error(_: *const ClosureHeader, _: JsThis) -> f64 {
    let message = "Converting circular structure to JSON";
    let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::js_error_new_with_message(message);
    crate::exception::test_throw(crate::value::js_nanbox_pointer(error as i64))
}

/// Throws `new TypeError( <the circular message>\nmore )`.
extern "C-unwind" fn throws_circular_text(_: *const ClosureHeader, _: JsThis) -> f64 {
    let message = "Converting circular structure to JSON\nmore";
    let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::js_typeerror_new(message);
    crate::exception::test_throw(crate::value::js_nanbox_pointer(error as i64))
}

macro_rules! function {
    ($($info:tt)*) => {
        crate::value::js_nanbox_pointer(
            crate::closure::js_closure_alloc(crate::fn_info!($($info)*), 0) as i64,
        )
    };
}

#[test]
fn a_cycle_is_circular() {
    with_json(|| {
        let o = object();
        set(o, "self", o);
        assert_eq!(percent_j(o), "[Circular]");
        let holder = object();
        set(holder, "in", o);
        assert_eq!(percent_j(holder), "[Circular]");
    });
}

/// The result of `toJSON` replaces the object: its cycle is never seen.
#[test]
fn to_json_answers_for_a_cyclic_object() {
    with_json(|| {
        let o = object();
        set(o, "self", o);
        set(o, "toJSON", function!(forty_two, 0));
        assert_eq!(percent_j(o), "42");
    });
}

#[test]
fn a_throwing_to_json_is_thrown_on() {
    with_json(|| {
        let o = object();
        set(o, "toJSON", function!(unwind throws_seven, 0));
        assert_eq!(catch_js_throw(|| percent_j(o)), Err(7.0));
        let o = object();
        set(o, "toJSON", function!(unwind throws_plain_error, 0));
        assert!(catch_js_throw(|| percent_j(o)).is_err());
    });
}

/// Node decides by the name and the first line of the message.
#[test]
fn a_thrown_type_error_with_the_circular_text_is_circular() {
    with_json(|| {
        let o = object();
        set(o, "toJSON", function!(unwind throws_circular_text, 0));
        assert_eq!(percent_j(o), "[Circular]");
    });
}

#[test]
fn a_throwing_getter_is_thrown_on() {
    with_json(|| {
        let o = object();
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        crate::object::js_object_define_accessor(
            o,
            text("x"),
            function!(unwind throws_seven, 0),
            undefined,
        );
        assert_eq!(catch_js_throw(|| percent_j(o)), Err(7.0));
    });
}

#[test]
fn a_bigint_type_error_is_thrown_on() {
    with_json(|| {
        let o = object();
        let one = crate::bigint::js_bigint_from_i64(1);
        set(o, "b", crate::value::js_nanbox_bigint(one as i64));
        let thrown = catch_js_throw(|| percent_j(o)).expect_err("node throws the TypeError");
        let error = crate::value::js_nanbox_get_pointer(thrown) as *const crate::error::ErrorHeader;
        let message = unsafe { (*error).message };
        assert_eq!(
            crate::builtins::formatting::jsvalue_string_content(crate::value::js_nanbox_string(
                message as i64
            ))
            .as_deref(),
            Some("Do not know how to serialize a BigInt")
        );
    });
}

/// `JSON.stringify` answers `undefined` for these; a `null` stays a `null`.
#[test]
fn a_value_without_json_text_is_undefined() {
    with_json(|| {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        assert_eq!(percent_j(undefined), "undefined");
        assert_eq!(percent_j(function!(forty_two, 0)), "undefined");
        let o = object();
        set(o, "toJSON", function!(gives_undefined, 0));
        assert_eq!(percent_j(o), "undefined");
        assert_eq!(percent_j(f64::from_bits(crate::value::TAG_NULL)), "null");
    });
}

extern "C" fn gives_undefined(_: *const ClosureHeader, _: JsThis) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
