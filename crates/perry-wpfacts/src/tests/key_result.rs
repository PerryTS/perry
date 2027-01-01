//! Rule R-KEY-RESULT (ECMA-262 10.2.11: a call binds the parameter to its
//! own argument): a function that builds its result from a parameter with a
//! sum runs once per String constant of that parameter, and once for an
//! absent or `undefined` argument; every other argument runs the shared run.
//! `PERRY_FACTS_SABOTAGE=keyresult`: off; `keyresult-nodefault`, `-first`,
//! `-late`, `-undef`: `RetKeySabotage`.
use super::prim_eq::{hit_of, never, runs, src};
use super::*;

/// Does the arm that stores into `holder.hit` run under sabotage `s`?
fn hit_under(head: &str, s: &str) -> bool {
    let cfg = FactsConfig {
        sabotage: Some(s.into()),
        ..FactsConfig::default()
    };
    let (top, n) = hit_of(&facts_with(&src(head), cfg));
    top || n > 0
}

/// A method that returns its argument, or a sum of a field and it. One
/// caller passes a string of unknown value.
const HEAD: &str = r#"
class Builder {
  sub: any = null;
  prop(property: any): any { let r; if (this.sub) { r = this.sub + "_" + property; } else { r = property; } return r; }
}
const b = new Builder();
if (process.argv.length > 90) b.sub = "V";
const any: any = b.prop(process.argv[0]);
"#;

/// `body`, then: may the String `x` be `text`?
fn is(head: &str, body: &str, x: &str, text: &str) -> String {
    format!("{head}{body}\nif ({x} === {text:?}) {{ holder.hit = {{ h: 1 }}; }}")
}

/// `x` may be each text of `at` and none of `not`.
fn texts(head: &str, body: &str, x: &str, at: &[&str], not: &[&str]) {
    for t in at {
        runs(&is(head, body, x, t));
    }
    for t in not {
        never(&is(head, body, x, t));
    }
}

#[test]
fn a_constant_has_its_own_result() {
    let body = r#"const k = b.prop("out"); const l = b.prop("in");"#;
    texts(HEAD, body, "k", &["out", "V_out"], &["in", "V_in", "x"]);
    texts(HEAD, body, "l", &["in", "V_in"], &["out", "V_out", "x"]);
    assert!(hit_under(&is(HEAD, body, "k", "x"), "keyresult"));
}

#[test]
fn any_other_argument_runs_the_shared_run() {
    texts(HEAD, "", "any", &["out", "x"], &[]);
    texts(HEAD, "const k = b.prop(7);", "k", &["V_7"], &[]);
    // Several constants at one call: each is a result.
    let body = r#"const k = b.prop(process.argv.length > 5 ? "a" : "b");"#;
    texts(HEAD, body, "k", &["a", "b", "V_a", "V_b"], &[]);
    assert!(
        !hit_under(&is(HEAD, body, "k", "a"), "keyresult-first")
            || !hit_under(&is(HEAD, body, "k", "b"), "keyresult-first")
    );
}

/// The other operand is any string: so is what stands before the constant.
#[test]
fn an_unknown_operand_stays_unknown() {
    let body = r#"b.sub = process.argv[1]; const k = b.prop("out");"#;
    texts(HEAD, body, "k", &["out", "zz_out"], &[]);
}

#[test]
fn a_constant_that_arrives_late_is_a_result() {
    let body = r#"
const n: any = { v: "first" };
function go(): any { return b.prop(n.v); }
const k0 = go();
function later(o: any, f: any) { o.v = f(); }
later(n, () => "late");
const k = go();"#;
    texts(HEAD, body, "k", &["first", "late", "V_late"], &[]);
}

/// `HEAD` with a default text and a second parameter: the shape of a
/// bundled node builder.
const HEAD_D: &str = r#"
class Builder {
  sub: any = null; last: any = null;
  prop(property: any = "d", node: any = null): any { let s; if (node !== null) { s = node.sub; } else { s = this.sub; } let r; if (s) { r = property ? (s + "_" + property) : s; } else { r = property; } this.last = r; return r; }
  out(node: any): any { return this.prop("outputNode", node); }
}
const b = new Builder(), none: any = "";
if (process.argv.length > 90) b.sub = "V";
const any: any = b.prop(process.argv[0]);
"#;

/// `texts`, and one of `not` arrives without the rule.
fn own(head: &str, body: &str, x: &str, at: &[&str], not: &[&str]) {
    texts(head, body, x, at, not);
    for t in not {
        let src = is(head, body, x, t);
        assert!(hit_under(&src, "keyresult"), "without the rule: {src}");
    }
}

#[test]
fn a_parameter_with_a_default_has_a_run_per_constant() {
    let body = r#"const k = b.prop("out"); const l = b.prop("in", b);"#;
    own(
        HEAD_D,
        body,
        "k",
        &["out", "V_out"],
        &["d", "V_d", "in", "x"],
    );
    own(HEAD_D, body, "l", &["V_in"], &["V_d", "V_out", "x"]);
    assert!(hit_under(
        &is(HEAD_D, body, "k", "x"),
        "keyresult-nodefault"
    ));
}

#[test]
fn an_absent_or_undefined_argument_takes_the_default() {
    for call in ["b.prop()", "b.prop(undefined)", "b.prop(void 0, null)"] {
        let body = format!(r#"const k = {call}; const l = b.prop("out");"#);
        own(HEAD_D, &body, "k", &["d", "V_d"], &["out", "V_out", "x"]);
        let wrong = is(HEAD_D, &body, "k", "d");
        assert!(!hit_under(&wrong, "keyresult-undef"), "{wrong}");
    }
    // `null` is no absent argument (8.6.3): no default, the shared run.
    let head = r#"function f(p: any = "d"): any { return "x_" + p; }"#;
    texts(head, "const k = f(null);", "k", &["x_null"], &[]);
}

#[test]
fn a_nullish_fallback_is_followed() {
    let head = r#"
class T { last: any = null; f(p: any): any { const q = p ?? "d"; this.last = q; return "x_" + q; } }
const t: any = new T(); const any: any = t.f(process.argv[0]);"#;
    let body = r#"const k = t.f("a"); const l = t.f(); const m = t.f(null);"#;
    own(head, body, "k", &["x_a"], &["x_d"]);
    own(head, body, "l", &["x_d"], &["x_a"]);
    texts(head, body, "any", &["x_b", "x_d"], &[]);
    texts(head, body, "m", &["x_d"], &[]);
    assert!(hit_under(
        &is(head, body, "k", "x_d"),
        "keyresult-nodefault"
    ));
}

/// The first call binds a run while its argument holds one value; the
/// others arrive only through that run's result.
#[test]
fn a_value_that_arrives_after_the_run_is_bound_is_a_result() {
    let head = r#"
function f(p: any = "d"): any { return p + "_"; }
const o: any = { v: START };
for (let i = 0; i < 4; i++) o.v = f(o.v);
const k = o.v;"#;
    for (start, at) in [
        (r#""a""#, ["a", "a_", "a__"]),
        ("undefined", ["d_", "d__", "d___"]),
    ] {
        let head = head.replace("START", start);
        texts(&head, "", "k", &at, &[]);
        let wrong = is(&head, "", "k", at[2]);
        assert!(!hit_under(&wrong, "keyresult-late"), "{wrong}");
    }
}

/// The first of two such parameters keys the run; the second is joined over
/// the calls that share it.
#[test]
fn the_first_of_two_parameters_keys_the_run() {
    let head = r#"
class T { last: any = null; f(p: any, q: any = "d"): any { this.last = q; return p + "_" + q; } }
const t: any = new T(); const any: any = t.f(process.argv[0], "z");"#;
    let body = r#"const k = t.f("a", "b"); const l = t.f("c", "e"); const m = t.f("a"); const n = t.f(undefined, "u");"#;
    own(head, body, "k", &["a_b"], &["c_b", "a_e"]);
    texts(head, body, "any", &["w_z"], &[]);
    own(head, body, "l", &["c_e"], &["a_e", "c_b", "c_d"]);
    own(head, body, "m", &["a_d"], &["c_d", "a_e"]);
    own(head, body, "n", &["undefined_u"], &["a_u"]);
}

#[test]
fn a_result_through_a_field_a_closure_or_a_second_call() {
    let body = r#"const k = b.prop("out"); const l = b.last; const m = b.out(null);"#;
    own(HEAD_D, body, "k", &["out", "V_out"], &["outputNode", "x"]);
    texts(HEAD_D, body, "l", &["out", "V_out", "outputNode", "x"], &[]);
    own(
        HEAD_D,
        body,
        "m",
        &["outputNode", "V_outputNode"],
        &["out", "x"],
    );
    let head = r#"
const c: any = { get: null };
class T { f(p: any = "d"): any { const r = "x_" + p; c.get = () => r; return r; } }
const t: any = new T(); const any: any = t.f(process.argv[0]);"#;
    let body = r#"const k = t.f("a"); const g = c.get(); const l = t.f(); const h = c.get();"#;
    own(head, body, "k", &["x_a"], &["x_d", "x_b"]);
    texts(head, body, "g", &["x_a"], &[]);
    own(head, body, "l", &["x_d"], &["x_a", "x_b"]);
    texts(head, body, "h", &["x_d"], &[]);
}

/// A write in the body is a value of every run (ECMA-262 9.1.1.1.5).
#[test]
fn a_parameter_the_body_writes_holds_both() {
    let head = r#"
class T {
  last: any = null;
  f(p: any = "d"): any { if (process.argv.length > 5) p = "w"; const r = "x_" + p; this.last = r; return r; }
  g(p: any): any { p += "!"; const r = "x_" + p; this.last = r; return r; }
}
const t: any = new T(); const any: any = t.f(process.argv[0]), other: any = t.g(process.argv[0]);"#;
    let body = r#"const k = t.f("a"); const l = t.f(); const m = t.g("a");"#;
    own(head, body, "k", &["x_a", "x_w"], &["x_d"]);
    own(head, body, "l", &["x_d", "x_w"], &["x_a"]);
    texts(head, body, "any", &["x_b", "x_w"], &[]);
    texts(head, body, "other", &["x_b!"], &[]);
    own(head, body, "m", &["x_a!"], &["x_b!"]);
}

#[test]
fn arguments_and_a_spread_call() {
    let head = r#"
function f(p: any = "d"): any { return "x_" + p; }
function g(p: any): any { return "x_" + p + arguments[0] + arguments.length; }
const any: any = f(process.argv[0]), other: any = g(process.argv[0]);
const s: any = ["s"], e: any = [];"#;
    let body = r#"const k = f(...s); const l = f(...e); const m = g("a"); const n = f("a", ...s); const p = f(...e, "t");"#;
    texts(head, body, "k", &["x_s"], &[]);
    texts(head, body, "l", &["x_d"], &[]);
    texts(head, body, "m", &["x_aa1"], &[]);
    texts(head, body, "n", &["x_a"], &[]);
    texts(head, body, "p", &["x_t"], &[]);
}

/// Their result is an iterator or a promise, not the text: no split, and
/// every text arrives.
#[test]
fn a_generator_and_an_async_function() {
    let head = r#"
function* g(p: any = "d"): any { yield "x_" + p; return "y_" + p; }
async function f(p: any = "d"): Promise<any> { await null; return "x_" + p; }
const any: any = [...g(process.argv[0])];
let k: any = null, l: any = null;"#;
    let body = r#"const it = g("a"); const m = it.next().value, n = it.next().value; const o = g().next().value;
f("a").then((v: any) => { k = v; if (k === "x_a") holder.a = { a: 1 }; });"#;
    texts(head, body, "m", &["x_a"], &[]);
    texts(head, body, "n", &["y_a"], &[]);
    texts(head, body, "o", &["x_d"], &[]);
    let pf = facts(&src(&format!("{head}{body}")));
    let (top, n) = super::prim_eq::objs(&pf, "a");
    assert!(top || n > 0, "the async result does not arrive");
}

/// A captured variable of a class method is no argument of the call.
#[test]
fn a_captured_variable_is_no_argument() {
    let head = r#"
function mk(pre: any): any { class C { f(): any { return "x_" + pre; } } return new C(); }
const c: any = mk("a");"#;
    let body = r#"const k = c.f("b");"#;
    texts(head, body, "k", &["x_a"], &[]);
}

/// A recursion that makes a longer text at each level ends in the shared run
/// (R-KEY-PROGTEXT), also through a default value.
#[test]
fn a_growing_argument_ends() {
    let head = r#"
class R { f(p: any, i: any): any { if (i > 3) return "x" + p; return this.f(p + "_", i + 1); } }
const r = new R();
"#;
    texts(head, r#"const k = r.f("a", 0);"#, "k", &["xa____"], &[]);
    for s in [
        r#"class R { f(p: any, i: any): any { if (i > 3) return "x" + p; return this.f(p + "_", i + 1); } }
console.log(new R().f("a", 0));"#,
        r#"class R { f(i: any, p: any = "a"): any { if (i > 3) return "x" + p; return this.f(i + 1, p + "_"); } }
console.log(new R().f(0), new R().f(0, "b"));"#,
        r#"class R { f(p: any = "a", i: any = 0): any { if (i > 3) return "x" + p; return this.g(p + "_", i + 1); }
  g(p: any = "b", i: any = 0): any { if (i > 3) return "y" + p; return this.f(p + "-", i + 1); } }
console.log(new R().f(), new R().g(undefined, 1));"#,
    ] {
        super::key_progtext::ends_by_the_rule(s);
    }
}

/// The closure a run makes holds that run's argument, and a write through it
/// reaches the text.
#[test]
fn a_captured_parameter_is_the_runs_own() {
    let head = r#"
class C {
  get: any = null; set: any = null;
  f(p: any): any { this.get = () => p; this.set = (v: any) => { p = v; }; if (process.argv.length > 5) this.set("w"); return "x" + p; }
}
const c = new C();
c.f(process.argv[0]);
"#;
    let body = r#"const k = c.f("a"); const g = c.get(); c.set("later"); const h = c.get();"#;
    texts(head, body, "k", &["xa", "xw"], &[]);
    texts(head, body, "g", &["a"], &[]);
    texts(head, body, "h", &["later"], &[]);
}

/// A record found under the returned key keeps its class.
#[test]
fn the_returned_key_names_one_field() {
    let head = format!(
        r#"{HEAD}
class Out {{ v = 1; build(x: any, o: any): any {{ if (o !== "float") {{ holder.hit = {{ h: 1 }}; }} return 1; }} }}
class Other {{ v = 2; build(x: any, o: any): any {{ return 3; }} }}
const d: any = {{ other: new Other() }};
"#
    );
    let body = r#"
const key = b.prop("outputNode");
d[key] = d[key] || new Out();
d[key].build(b, "float");"#;
    never(&format!("{head}{body}"));
    runs(&format!("{head}{}", body.replace("\"float\"", "\"int\"")));
}
