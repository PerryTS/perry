//! R-INTERP-NS (owner 2026-12-13): interpreted code replaces, deletes,
//! redefines and relinks no built-in member of a namespace holder, of the
//! realm global or of a node module namespace, and adds none to a built-in
//! prototype, namespace or constructor, whose `constructor` and prototype it
//! does not change either (owner 2026-12-28); it may add members to the realm
//! global and to its own objects. Compiled code keeps writing
//! them, also when a built-in runs it for interpreted code.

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
                   in a compiled program";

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
fn interpreted_add_to_a_builtin_object_throws() {
    for (stmt, member) in [
        ("Math.addIns = 5", "Math.addIns"),
        ("Map.addIns = 5", "Map.addIns"),
        ("Map.prototype.addIns = 5", "Map.prototype.addIns"),
        (
            "Array.prototype['add' + 'Ins'] = 5",
            "Array.prototype.addIns",
        ),
        (
            "TypeError.prototype.addIns = 5",
            "TypeError.prototype.addIns",
        ),
        (
            "Uint8Array.prototype.addIns = 5",
            "Uint8Array.prototype.addIns",
        ),
        (
            "Object.defineProperty(JSON, 'addIns', { value: 7 })",
            "JSON.addIns",
        ),
        (
            "Object.defineProperty.call(Object, JSON, 'addIns', { value: 7 })",
            "JSON.addIns",
        ),
        (
            "Reflect.apply(Object.assign, Object, [Set.prototype, { addIns: 7 }])",
            "Set.prototype.addIns",
        ),
        (
            "Object.defineProperty.bind(Object, JSON)('addIns', { value: 7 })",
            "JSON.addIns",
        ),
        (
            "Array.prototype.push.call(Set.prototype, 7)",
            "Set.prototype.0",
        ),
        (
            "Error.captureStackTrace(Set.prototype)",
            "Set.prototype.stack",
        ),
        (
            "Intl.NumberFormat.prototype.addIns = 5",
            "Intl.NumberFormat.prototype.addIns",
        ),
        ("Date.prototype.return = 5", "Date.prototype.return"),
        (
            "new Proxy(Set.prototype, {}).addIns = 5",
            "Set.prototype.addIns",
        ),
        ("console.addIns = 5", "console.addIns"),
    ] {
        assert_eq!(
            interp_message(stmt),
            format!("Cannot add member {member}{WHY}"),
            "{stmt}"
        );
    }
    let v = interp_value(
        "return [Math, Map, Map.prototype, Array.prototype, TypeError.prototype, \
         Uint8Array.prototype, JSON, Set.prototype, console].some(function (o) { \
         return 'addIns' in o; })",
    );
    assert_eq!(v.to_bits(), crate::value::TAG_FALSE);
    // `Reflect` reports a refused write of a prototype.
    let v = interp_value("return Reflect.set(Map.prototype, 'addIns', 1)");
    assert_eq!(v.to_bits(), crate::value::TAG_FALSE);
}

#[test]
fn interpreted_add_to_any_other_object_is_allowed() {
    for stmt in [
        "globalThis.addInsG = 1; globalThis.addInsG = 2; delete globalThis.addInsG",
        "var m = [1]; m.addIns = 1; if (m.addIns !== 1) throw new Error('lost')",
        "function A() {} A.prototype = Object.create(Map.prototype); \
         A.prototype.addIns = 1; if (new A().addIns !== 1) throw new Error('lost')",
        "function F() {} F.prototype.addIns = 1; F.addIns = 2",
        "var it = [1][Symbol.iterator](); it.addIns = 1",
        "Reflect.set(Map.prototype, 'addIns', 1, {})",
        // Replacing a member of a prototype whose own lock admits it.
        "var p = URL.prototype, f = p.toString; p.toString = f; \
         if (p.toString !== f) throw new Error('lost')",
    ] {
        assert_eq!(interp_message(stmt), "ok", "{stmt}");
    }
}

/// `constructor` of a built-in is what the compiled code takes it for: no way
/// of writing it from text, direct or not, changes it.
#[test]
fn interpreted_change_of_a_builtin_constructor_member_throws() {
    let kept = |object: &str| {
        let v = interp_value(&format!(
            "return {object}.prototype.constructor === {object}"
        ));
        assert_eq!(v.to_bits(), crate::value::TAG_TRUE, "{object}");
    };
    for object in [
        "Map",
        "Array",
        "Object",
        "Function",
        "TypeError",
        "Uint8Array",
        "URL",
    ] {
        for (stmt, verb) in [
            ("@.constructor = 1", "replace"),
            ("@['con' + 'structor'] = 1", "replace"),
            ("new Proxy(@, {}).constructor = 1", "redefine"),
            ("Object.assign(@, { constructor: 1 })", "replace"),
            (
                "Object.defineProperty(@, 'constructor', { value: 1 })",
                "redefine",
            ),
            (
                "Object.defineProperties(@, { constructor: { get: function () {} } })",
                "redefine",
            ),
            (
                "Object.defineProperty.call(Object, @, 'constructor', { value: 1 })",
                "redefine",
            ),
            (
                "@.__defineGetter__('constructor', function () {})",
                "redefine",
            ),
            (
                "@.__defineSetter__('constructor', function () {})",
                "redefine",
            ),
            ("delete @.constructor", "delete"),
        ] {
            assert_eq!(
                interp_message(&stmt.replace('@', &format!("{object}.prototype"))),
                format!("Cannot {verb} built-in member {object}.prototype.constructor{WHY}"),
                "{stmt}"
            );
        }
        let v = interp_value(&format!(
            "return Reflect.defineProperty({object}.prototype, 'constructor', {{ value: 1 }})"
        ));
        assert_eq!(v.to_bits(), crate::value::TAG_FALSE, "{object}");
        kept(object);
    }
    for (stmt, member) in [
        ("Math.constructor = 1", "Math.constructor"),
        ("Map.constructor = 1", "Map.constructor"),
        ("console.constructor = 1", "console.constructor"),
    ] {
        assert_eq!(
            interp_message(stmt),
            format!("Cannot add member {member}{WHY}")
        );
    }
}

#[test]
fn interpreted_relink_of_a_builtin_prototype_throws() {
    for object in [
        "Uint8Array.prototype",
        "TypeError.prototype",
        "URL.prototype",
    ] {
        for stmt in [
            format!("Object.setPrototypeOf({object}, {{}})"),
            format!("{object}.__proto__ = {{}}"),
            format!("Object.setPrototypeOf.call(Object, {object}, null)"),
        ] {
            assert_eq!(
                interp_message(&stmt),
                format!("Cannot change the prototype of built-in {object}{WHY}"),
                "{stmt}"
            );
        }
    }
}

/// Text reads and calls `constructor`, makes types that inherit from built-ins
/// and sets the `constructor` of their prototypes and of instances.
#[test]
fn interpreted_use_of_constructor_is_allowed() {
    for stmt in [
        "if (new Map.prototype.constructor([[1, 2]]).size !== 1) throw new Error('call')",
        "if ([].constructor.of(7)[0] !== 7) throw new Error('static')",
        "function A() {} A.prototype = Object.create(Array.prototype); \
         A.prototype.constructor = A; if (new A().constructor !== A) throw new Error('lost')",
        "function B() {} B.prototype = Object.create(Error.prototype, { constructor: { value: B } }); \
         Object.setPrototypeOf(B, Error); if (new B().constructor !== B) throw new Error('lost')",
        "var m = new Map(); m.constructor = 1; delete m.constructor; Object.setPrototypeOf(m, {})",
        "globalThis.constructor = Object; delete globalThis.constructor",
    ] {
        assert_eq!(interp_message(stmt), "ok", "{stmt}");
    }
}

/// The lock on replacing covers direct writes of a namespace holder; through
/// `call`, `bind`, `Reflect.apply`, a Proxy or an explicit receiver only adds
/// and changes of `constructor` are refused.
#[test]
fn interpreted_indirect_replace_is_allowed() {
    for write in [
        "Object.defineProperty.call(Object, Math, 'cosh', { value: f, configurable: true })",
        "Object.defineProperty.bind(Object, Math)('cosh', { value: f, configurable: true })",
        "Reflect.apply(Object.assign, Object, [Math, { cosh: f }])",
        "new Proxy(Math, {}).cosh = f",
        "Reflect.set({}, 'cosh', f, Math)",
    ] {
        let stmt = format!(
            "var d = Object.getOwnPropertyDescriptor(Math, 'cosh'), f = function () {{}}; \
             {write}; var ok = Math.cosh === f; \
             Object.defineProperty.call(Object, Math, 'cosh', d); \
             if (!ok || Math.cosh !== d.value) throw new Error('lost')"
        );
        assert_eq!(interp_message(&stmt), "ok", "{write}");
    }
    let direct = interp_message("Math.cosh = function () {}");
    assert_eq!(
        direct,
        format!("Cannot replace built-in member Math.cosh{WHY}")
    );
}

#[test]
fn interpreted_console_replace_keeps_todays_treatment() {
    assert_eq!(interp_message("console.log = console.log"), "ok");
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
