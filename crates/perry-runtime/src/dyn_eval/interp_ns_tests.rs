//! R-INTERP-NS (owner 2026-12-13): interpreted code replaces, deletes,
//! redefines and relinks no built-in member of a namespace holder, of the
//! realm global or of a node module namespace; it may add members. Compiled
//! code keeps writing them, also when a built-in runs it for interpreted code.

use super::*;

fn dyn_fn(args: &[&str]) -> f64 {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    dyn_function_from_strings(&owned)
}

fn call(f: f64, args: &[f64]) -> f64 {
    unsafe {
        crate::closure::js_native_call_value(
            f,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        )
    }
}

fn as_str(v: f64) -> String {
    super::bridge::read_string(v).expect("expected a string value")
}

/// The caught message of interpreted `stmt` ("ok" when it does not throw).
fn interp_message(stmt: &str) -> String {
    let body =
        format!("try {{ {stmt}; return 'ok'; }} catch (e) {{ return String(e && e.message); }}");
    as_str(call(dyn_fn(&[&body]), &[]))
}

fn interp_value(body: &str) -> f64 {
    call(dyn_fn(&[body]), &[])
}

const WHY: &str = ": interpreted code (eval, new Function, vm) does not change built-in objects \
                   in a compiled program (adding a new member is allowed)";

#[test]
fn interpreted_replace_of_a_namespace_member_throws() {
    assert_eq!(
        interp_message("JSON.stringify = function () { return 'x'; }"),
        format!("Cannot replace built-in member JSON.stringify{WHY}")
    );
    // Nothing changed.
    assert_eq!(
        as_str(interp_value("return JSON.stringify({a: 1})")),
        r#"{"a":1}"#
    );
}

#[test]
fn interpreted_delete_of_a_constructor_static_throws() {
    assert_eq!(
        interp_message("delete Object.keys"),
        format!("Cannot delete built-in member Object.keys{WHY}")
    );
    assert_eq!(
        as_str(interp_value("return typeof Object.keys")),
        "function"
    );
}

#[test]
fn interpreted_define_property_of_a_namespace_member_throws() {
    assert_eq!(
        interp_message("Object.defineProperty(Math, 'max', { value: function () { return 0; } })"),
        format!("Cannot redefine built-in member Math.max{WHY}")
    );
    assert_eq!(
        interp_message("Reflect.defineProperty(Math, 'min', { value: 1 })"),
        format!("Cannot redefine built-in member Math.min{WHY}")
    );
    assert_eq!(
        interp_message("Reflect.deleteProperty(Math, 'abs')"),
        format!("Cannot delete built-in member Math.abs{WHY}")
    );
    assert!(
        interp_message("Object.freeze(Atomics)")
            .starts_with("Cannot redefine built-in member Atomics."),
        "{}",
        interp_message("Object.freeze(Atomics)")
    );
    assert_eq!(
        interp_message("Reflect.set(Reflect, 'get', 1)"),
        format!("Cannot replace built-in member Reflect.get{WHY}")
    );
}

#[test]
fn interpreted_replace_of_a_global_binding_throws() {
    assert_eq!(
        interp_message("globalThis.Symbol = 1"),
        format!("Cannot replace built-in member globalThis.Symbol{WHY}")
    );
    assert_eq!(as_str(interp_value("return typeof Symbol")), "function");
}

#[test]
fn interpreted_relink_of_a_namespace_throws() {
    assert_eq!(
        interp_message("Object.setPrototypeOf(Math, null)"),
        format!("Cannot change the prototype of built-in Math{WHY}")
    );
    assert_eq!(
        interp_message("Atomics.__proto__ = {}"),
        format!("Cannot change the prototype of built-in Atomics{WHY}")
    );
}

#[test]
fn interpreted_add_of_a_new_member_is_allowed() {
    let v = interp_value("Math.clampIns = 5; Math.clampIns = 6; return Math.clampIns");
    assert_eq!(v, 6.0);
    let v =
        interp_value("Object.defineProperty(JSON, 'insAdded', { value: 7 }); return JSON.insAdded");
    assert_eq!(v, 7.0);
    let v = interp_value("delete Math.clampIns; return typeof Math.clampIns");
    assert_eq!(as_str(v), "undefined");
}

#[test]
fn interpreted_console_patch_keeps_todays_treatment() {
    assert_eq!(
        interp_message("console.insProbe = console.log; console.log = console.insProbe"),
        "ok"
    );
}

fn math_key(name: &str) -> (f64, f64) {
    let global = crate::object::js_get_global_this();
    let math = super::bridge::get_member(global, "Math");
    (math, super::bridge::make_string(name))
}

#[test]
fn compiled_write_of_a_namespace_member_is_allowed() {
    let (math, key) = math_key("fround");
    crate::proxy::js_put_value_set(math, key, 1.0, math, 0);
    assert_eq!(interp_value("return Math.fround"), 1.0);
}

/// A program (compiled) function body: writes `Math.hypot = 7`.
extern "C" fn compiled_writer(
    _closure: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    let (math, key) = math_key("hypot");
    crate::proxy::js_put_value_set(math, key, 7.0, math, 0);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn compiled_callback_run_for_interpreted_code_writes_as_compiled_code() {
    let cb = crate::closure::js_closure_alloc(crate::fn_info!(compiled_writer, 1), 0);
    let cb = crate::value::js_nanbox_pointer(cb as i64);
    // A built-in runs it for interpreted code (CWN Q1, exact form) ...
    let f = dyn_fn(&["cb", "[1].forEach(cb); return Math.hypot"]);
    assert_eq!(call(f, &[cb]), 7.0);
    // ... and interpreted code calls it directly.
    let (math, key) = math_key("hypot");
    crate::proxy::js_put_value_set(math, key, 1.0, math, 0);
    let f = dyn_fn(&["cb", "cb(0); return Math.hypot"]);
    assert_eq!(call(f, &[cb]), 7.0);
}
