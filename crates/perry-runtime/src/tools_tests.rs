use super::*;
use crate::gc::RuntimeHandleScope;
use crate::object::ObjectHeader;
use crate::value::js_nanbox_pointer;

extern "C" fn add(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    a + b
}

extern "C" fn later(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
) -> f64 {
    js_nanbox_pointer(crate::promise::js_promise_resolved(a * 10.0) as i64)
}

extern "C" fn count_undefined(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
) -> f64 {
    [a, b, c, d]
        .iter()
        .filter(|v| v.to_bits() == crate::value::TAG_UNDEFINED)
        .count() as f64
}

fn dispatch(id: &str, args: &str) -> String {
    let id = CString::new(id).unwrap();
    let args = CString::new(args).unwrap();
    unsafe {
        let json = perry_intent_dispatch(id.as_ptr(), args.as_ptr());
        let out = CStr::from_ptr(json).to_string_lossy().into_owned();
        perry_intent_free(json);
        out
    }
}

/// Registers `Calc.add`, `Calc.later` and `Calc.probe` as static tools of a fresh object
/// that only the table keeps alive.
fn register_calc() {
    let scope = RuntimeHandleScope::new();
    let calc = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 3));
    for (name, method) in [
        (
            "probe",
            crate::closure::js_closure_alloc(crate::fn_info!(count_undefined, 4), 0),
        ),
        (
            "add",
            crate::closure::js_closure_alloc(crate::fn_info!(add, 2), 0),
        ),
        (
            "later",
            crate::closure::js_closure_alloc(crate::fn_info!(later, 1), 0),
        ),
    ] {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        calc.with_mut_ptr(|p: *mut ObjectHeader| {
            crate::object::js_object_set_field_by_name(p, key, js_nanbox_pointer(method as i64))
        });
    }
    let class = calc.with_mut_ptr(|p: *mut ObjectHeader| js_nanbox_pointer(p as i64));
    js_perry_tool_register(
        js_string("Calc.add"),
        class,
        js_string("add"),
        js_string("a,b"),
        f64::from_bits(TAG_TRUE),
    );
    js_perry_tool_register(
        js_string("Calc.later"),
        class,
        js_string("later"),
        js_string("n"),
        f64::from_bits(TAG_TRUE),
    );
    js_perry_tool_register(
        js_string("Calc.probe"),
        class,
        js_string("probe"),
        js_string("toString,constructor,valueOf,__proto__"),
        f64::from_bits(TAG_TRUE),
    );
}

#[test]
fn the_c_entry_calls_registered_tools_by_id() {
    register_calc();
    crate::gc::js_gc_collect();
    assert_eq!(dispatch("Calc.add", r#"{"a":2,"b":3}"#), r#"{"result":5}"#);
    assert_eq!(dispatch("Calc.later", r#"{"n":4}"#), r#"{"result":40}"#);
}

#[test]
fn the_c_entry_reports_errors_as_json() {
    register_calc();
    assert_eq!(
        dispatch("Calc.nope", "{}"),
        r#"{"error":"Error: unknown tool `Calc.nope`"}"#
    );
    assert_eq!(
        dispatch("Calc.add", "[1, 2]"),
        r#"{"error":"Error: tool arguments must be a JSON object"}"#
    );
    assert!(dispatch("Calc.add", "{bad").starts_with(r#"{"error":"SyntaxError: "#));
}

#[test]
fn arguments_come_only_from_own_properties() {
    register_calc();
    assert_eq!(dispatch("Calc.probe", "{}"), r#"{"result":4}"#);
    assert_eq!(
        dispatch("Calc.probe", r#"{"valueOf":1,"__proto__":2}"#),
        r#"{"result":2}"#
    );
}
