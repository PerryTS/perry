//! Rule R-ARGS-KEY: a constant-index read `arguments[j]` of the function's
//! own index-exact `arguments` object keys the run under rule M3 / KEY-ARG
//! exactly as parameter j does. Effect's `Context.Reference(key, options)`
//! (`Reference = Service`) is a method call, so all its call sites share one
//! run of `Service`; its body reads `init(arguments[0], arguments[1])`, and
//! without the rule every Reference's values merge (the Effect app's
//! `Console` field flood). With named parameters M3 already splits them.
//!
//! Exactness (each with a test): the object is unmapped (strict code,
//! ECMA-262 10.4.4.6) or mapped with no formal at index j (j >= the formals'
//! count, 10.4.4.7); index j is a constant; nothing stores into the object
//! or its local copies, passes it to a call, returns it or captures it (an
//! arrow sees the enclosing function's object, 10.2.11 step 15, and can
//! write it). A call whose argument j holds more than one value, a spread
//! call and a call with fewer arguments run the shared run, as for M3.
//! `PERRY_FACTS_ARGSKEY=0` (`argskey_off`) turns the rule off: the
//! precision tests go red.

use super::*;

const INIT: &str = "const init: any = (k: any, o: any) => { const self: any = {}; self.key = k; if (o?.d) self.d = o.d; return self; };";

/// Two method calls of `Service` through a namespace object, then
/// `Out.v = <out>`; the fact of `Out.v`.
fn out_v(def: &str, calls: &str, out: &str, strict: bool) -> (crate::KindFact, String) {
    let src = format!(
        "{}class Tex {{ id = 1; }}
         class Out {{ v: any; constructor(v: any) {{ this.v = v; }} }}
         {INIT}
         {def}
         const NS: any = {{ Reference: Service }};
         {calls}
         const o = new Out({out});
         console.log(o.v, A.d, A.key);",
        if strict { "export {};\n" } else { "" }
    );
    let pf = facts(&src);
    (field(tmpl(&pf, "Out"), "v").kind.clone(), pf.dump_text())
}

const CALLS: &str = "const A = NS.Reference(\"x\", { d: new Tex() });
         const I = NS.Reference(\"y\", { d: 2 });";

/// `Out.v = I.d`: node prints `2` alone.
fn second(def: &str, strict: bool) -> (bool, String) {
    let (v, dump) = out_v(def, CALLS, "I.d", strict);
    let ok = v.objs.is_empty() && !v.top && v.prims & crate::model::prim::NUM != 0;
    (ok, format!("{v:?}\n{dump}"))
}

/// The second call's value only: the first call's Tex is not there.
#[test]
fn a_method_called_function_keys_its_run_by_arguments_j() {
    let (ok, d) = second(
        "const Service: any = function () { return init(arguments[0], arguments[1]); };",
        true,
    );
    assert!(ok, "{d}");
}

/// Effect's `Context.Service` shape (Context.js): a KeyClass function as
/// `self`, its prototype set, an `init` closure over it, called with
/// `arguments[0]`, `arguments[1]`.
#[test]
fn the_effect_service_shape_keeps_each_references_values() {
    let (ok, d) = second(
        "const SP: any = { pipe() { return this; } };
         const Service: any = function () { function KeyClass() {} const self: any = KeyClass;
           Object.setPrototypeOf(self, SP);
           const init = (key: any, options: any) => { self.key = key; if (options?.d) { self.d = options.d; } return self; };
           return init(arguments[0], arguments[1]); };",
        true,
    );
    assert!(ok, "{d}");
}

/// A local copy of the object that is only read is the same object.
#[test]
fn a_read_only_local_copy_of_arguments_keys_too() {
    let (ok, d) = second(
        "const Service: any = function () { const a: any = arguments; return init(a[0], a[1]); };",
        true,
    );
    assert!(ok, "{d}");
}

/// The named-parameter twin: rule M3 on parameters (on and off alike).
#[test]
fn named_parameters_give_the_same_facts() {
    let (ok, d) = second(
        "const Service: any = function (k0: any, o0: any) { return init(k0, o0); };",
        true,
    );
    assert!(ok, "{d}");
}

/// `arguments[0] = 5` before the read: the read is not the argument
/// (node: `function w() { arguments[0] = 5; return arguments[0]; } w("x")`
/// is 5). Not keyed: the calls still share the run.
#[test]
fn a_written_arguments_object_keys_nothing() {
    let (ok, d) = second(
        "const Service: any = function () { arguments[0] = 5; return init(arguments[0], arguments[1]); };",
        true,
    );
    assert!(!ok, "{d}");
}

/// The object passed to a call: the callee can write it (node: `g(a) {
/// a[0] = "z" }` then `arguments[0]` is "z").
#[test]
fn arguments_passed_to_a_call_keys_nothing() {
    let (ok, d) = second(
        "const touch: any = (a: any) => { a[2] = 1; };
         const Service: any = function () { touch(arguments); return init(arguments[0], arguments[1]); };",
        true,
    );
    assert!(!ok, "{d}");
}

/// An arrow's `arguments` is the enclosing function's object (node:
/// `function f() { (() => { arguments[0] = "z"; })(); return arguments[0]; }`
/// is "z"); captured, so not keyed (the arrow has no object of its own).
#[test]
fn arguments_captured_by_an_arrow_keys_nothing() {
    let (ok, d) = second(
        "const Service: any = function () { const r = () => init(arguments[0], arguments[1]); return r(); };",
        true,
    );
    assert!(!ok, "{d}");
}

/// Sloppy code with formals: `arguments[0]` is mapped to parameter `k`
/// (10.4.4.7; node: `function f(k) { k = "q"; return arguments[0]; }
/// f("x")` is "q"). An index below the formals' count never keys.
#[test]
fn a_mapped_index_below_the_formals_keys_nothing() {
    let (ok, d) = second(
        "const Service: any = function (k: any, o: any) { k = \"q\"; return init(arguments[0], arguments[1]); };",
        false,
    );
    assert!(!ok, "{d}");
}

/// A call whose argument 0 holds two strings runs the shared run: its own
/// result keeps its Tex (node: `A.d` is the Tex).
#[test]
fn a_call_with_two_strings_at_j_keeps_its_values() {
    let (v, d) = out_v(
        "const Service: any = function () { return init(arguments[0], arguments[1]); };",
        "const A = NS.Reference(process.argv.length > 9 ? \"x\" : \"z\", { d: new Tex() });
         const I = NS.Reference(\"y\", { d: 2 });",
        "A.d",
        true,
    );
    assert!(!v.objs.is_empty() || v.top, "{v:?}\n{d}");
}

/// A spread call has no constant argument 0: the shared run, sound (node:
/// `A.d` is the Tex).
#[test]
fn a_spread_call_keeps_its_values() {
    let (v, d) = out_v(
        "const Service: any = function () { return init(arguments[0], arguments[1]); };",
        "const A = NS.Reference(...[\"x\", { d: new Tex() }]);
         const I = NS.Reference(\"y\", { d: 2 });",
        "A.d",
        true,
    );
    assert!(!v.objs.is_empty() || v.top, "{v:?}\n{d}");
}

/// `arguments[1]` past the call's argument count reads undefined (node:
/// `function f() { return arguments[1]; } f("x")` is undefined): `I.d` is
/// never stored, the read is undefined.
#[test]
fn an_index_past_the_calls_arguments_reads_undefined() {
    let (v, d) = out_v(
        "const Service: any = function () { return init(arguments[0], arguments[1]); };",
        "const A = NS.Reference(\"x\", { d: new Tex() });
         const I = NS.Reference(\"y\");",
        "I.d",
        true,
    );
    assert!(
        v.prims & crate::model::prim::UNDEF != 0 || v.top,
        "{v:?}\n{d}"
    );
}
