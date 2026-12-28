//! Rule R-PRIM-EQ: `x === lit` / `x !== lit` with `lit` a String, Boolean,
//! `null` or `undefined` literal is decided by the values `x` can hold
//! (IsStrictlyEqual, ECMA-262 7.2.15; `!==` 13.11.1). An arm whose test
//! never gets `true` runs nothing in the solve, and opens for good when a
//! value that may equal the literal arrives (a store, a callback, an
//! unknown call). Each fixture that asserts `never` has a twin in which the
//! value does arrive and the arm runs, so `never` is the rule and not a
//! fixture that never calls the function.
use super::*;

pub(super) fn objs(pf: &ProgramFacts, key: &str) -> (bool, usize) {
    let fs: Vec<_> = pf
        .templates
        .iter()
        .flat_map(|t| &t.fields)
        .filter(|f| f.key == key)
        .collect();
    assert!(!fs.is_empty(), "no field {key}\n{}", pf.dump_text());
    let k = &fs[0].kind;
    (k.top, k.objs.len())
}

pub(super) fn src(head: &str) -> String {
    format!(
        r#"
const holder: any = {{ hit: null, keep: null, a: null, b: null }};
{head}
holder.keep = {{ k: 1 }};
console.log(holder.hit, holder.keep, holder.a, holder.b);
"#
    )
}

pub(super) fn hit_of(pf: &ProgramFacts) -> (bool, usize) {
    objs(pf, "hit")
}

/// The arm that stores into `holder.hit` never runs in the solve.
pub(super) fn never(head: &str) {
    let (top, n) = hit_of(&facts(&src(head)));
    assert!(!top && n == 0, "the arm ran: top {top} objs {n}\n{head}");
}

/// The arm that stores into `holder.hit` runs in the solve.
pub(super) fn runs(head: &str) {
    let (top, n) = hit_of(&facts(&src(head)));
    assert!(top || n > 0, "the arm did not run\n{head}");
}

const NODE_TYPE: &str = r#"
class A { isNode: any; constructor() { this.isNode = true; } }
function gvt(v: any) { return "node"; }
function sno(o: any) { const type = gvt(o); if (type === "node") { return o; } else if (type === "shader") { holder.hit = { h: 1 }; } return o; }
sno(new A());
"#;

#[test]
fn a_string_constant_decides_a_string_literal() {
    never(NODE_TYPE);
    runs(&NODE_TYPE.replace(
        r#"return "node"; }"#,
        r#"return Math.random() < 0.5 ? "node" : "shader"; }"#,
    ));
}

#[test]
fn the_literal_may_stand_on_the_left() {
    never(
        r#"
function f(t: any) { if ("shader" === t) { holder.hit = { h: 1 }; } }
f("node");
"#,
    );
    runs(
        r#"
function f(t: any) { if ("shader" === t) { holder.hit = { h: 1 }; } }
f("node"); f("shader");
"#,
    );
}

#[test]
fn a_true_field_equals_true_and_only_true() {
    let head = r#"
class A { isNode: any; constructor() { this.isNode = true; } }
function f(v: any) { if (v.isNode === true) { return 1; } else { holder.hit = { h: 1 }; } return 2; }
f(new A());
"#;
    never(head);
    // `false === true` is false, so the else arm runs for the second class.
    runs(&format!(
        "{head}\nclass B {{ isNode: any; constructor() {{ this.isNode = false; }} }}\nf(new B());"
    ));
    never(
        r#"
class A { isNode: any; constructor() { this.isNode = true; } }
function f(v: any) { if (v.isNode === false) { holder.hit = { h: 1 }; } }
f(new A());
"#,
    );
}

#[test]
fn an_object_and_a_string_are_never_null() {
    never(
        r#"
class A { }
function f(v: any) { const u = v === null; if (u) { holder.hit = { h: 1 }; } }
f(new A()); f("x");
"#,
    );
    runs(
        r#"
class A { }
function f(v: any) { const u = null === v; if (u) { holder.hit = { h: 1 }; } }
f(new A()); f(null);
"#,
    );
}

#[test]
fn undefined_is_decided_as_a_value() {
    never(
        r#"
class A { }
function f(v: any) { const u = v === undefined; if (u) { holder.hit = { h: 1 }; } }
f(new A()); f(0);
"#,
    );
    runs(
        r#"
class A { }
function f(v?: any) { const u = v === undefined; if (u) { holder.hit = { h: 1 }; } }
f(new A()); f();
"#,
    );
    // `!==`: an object and 0 are both not undefined.
    runs(
        r#"
class A { }
function f(v: any) { if (v !== undefined) { holder.hit = { h: 1 }; } }
f(new A());
"#,
    );
}

#[test]
fn ne_is_the_negation() {
    never(
        r#"
function gvt(v: any) { return "node"; }
function f(o: any) { const type = gvt(o); if (type !== "node") { holder.hit = { h: 1 }; } }
f(1);
"#,
    );
    runs(
        r#"
function gvt(v: any) { return "node"; }
function f(o: any) { const type = gvt(o); if (type !== "shader") { holder.hit = { h: 1 }; } }
f(1);
"#,
    );
}

#[test]
fn any_string_keeps_both_outcomes() {
    runs(
        r#"
function f(s: any) { if (s === "x") { holder.hit = { h: 1 }; } }
f(process.argv[2]);
"#,
    );
    runs(
        r#"
function f(s: any) { if (s !== "x") { holder.hit = { h: 1 }; } }
f(process.argv[2]);
"#,
    );
}

/// `(globalThis as any)[k]()`: an unknown global called, its result ⊤.
#[test]
fn the_unknown_value_keeps_both_outcomes() {
    for test in [
        r#"v === "x""#,
        r#"v !== "x""#,
        "v === null",
        "v !== undefined",
        "v === true",
    ] {
        runs(&format!(
            r#"
const v: any = (globalThis as any)[process.argv[2]]();
if ({test}) {{ holder.hit = {{ h: 1 }}; }}
"#
        ));
    }
}

#[test]
fn an_unresolved_call_opens_the_arm() {
    runs(
        r#"
const r: any = (globalThis as any)[process.argv[2]]();
if (r === "b") { holder.hit = { h: 1 }; }
"#,
    );
}

#[test]
fn a_value_that_arrives_later_through_a_store_opens_the_arm() {
    let head = r#"
const o: any = { v: "a" };
function g() { if (o.v === "b") { holder.hit = { h: 1 }; } }
g();
"#;
    never(head);
    runs(&format!("{head}\no.v = \"b\"; g();"));
}

#[test]
fn a_value_that_arrives_through_a_callback_opens_the_arm() {
    let head = |arg: &str| {
        format!(
            r#"
function each(f: any) {{ f("a"); f({arg}); }}
each((x: any) => {{ if (x === "b") {{ holder.hit = {{ h: 1 }}; }} }});
"#
        )
    };
    never(&head(r#""c""#));
    runs(&head(r#""b""#));
}

#[test]
fn a_number_is_never_a_string_and_nan_too() {
    never(
        r#"
function f(v: any) { if (v === "NaN") { holder.hit = { h: 1 }; } }
f(NaN); f(0 / 0); f(-0); f(1.5);
"#,
    );
    runs(
        r#"
function f(v: any) { if (v !== "NaN") { holder.hit = { h: 1 }; } }
f(NaN);
"#,
    );
    never(
        r#"
function f(v: any) { if (v === "0") { holder.hit = { h: 1 }; } }
f(-0); f(0);
"#,
    );
}

/// Number literals are out of the rule (the interval lattice does not
/// track NaN and the sign of zero for `===`): a compare that is true at
/// run time keeps its arm.
#[test]
fn number_literals_keep_the_arm_that_runs() {
    // NaN is not equal to itself: `!==` is true.
    runs(
        r#"
function f(v: any) { if (v !== NaN) { holder.hit = { h: 1 }; } }
f(NaN);
"#,
    );
    // `-0 === 0` and `0 === -0` are true (7.2.15 -> Number::equal).
    runs(
        r#"
function f(v: any) { if (v === 0) { holder.hit = { h: 1 }; } }
f(-0);
"#,
    );
    runs(
        r#"
function f(v: any) { if (v === -0) { holder.hit = { h: 1 }; } }
f(0);
"#,
    );
}

#[test]
fn a_bigint_and_a_symbol_are_never_a_string_or_null() {
    for test in [
        r#"v === "10""#,
        "v === null",
        "v === undefined",
        "v === true",
    ] {
        never(&format!(
            r#"
function f(v: any) {{ if ({test}) {{ holder.hit = {{ h: 1 }}; }} }}
f(10n); f(Symbol("10"));
"#
        ));
    }
    runs(
        r#"
function f(v: any) { if (v !== "10") { holder.hit = { h: 1 }; } }
f(10n);
"#,
    );
}

#[test]
fn an_object_is_never_a_primitive() {
    for test in [
        r#"v === "[object Object]""#,
        r#"v === "x""#,
        "v === null",
        "v === undefined",
        "v === true",
    ] {
        never(&format!(
            r#"
class A {{ toString() {{ return "x"; }} valueOf() {{ return true; }} }}
function f(v: any) {{ if ({test}) {{ holder.hit = {{ h: 1 }}; }} }}
f({{}}); f(new A()); f(() => "x"); f(new String("x")); f([]);
f(new Proxy({{}}, {{ get() {{ return "x"; }} }}));
"#
        ));
    }
}

#[test]
fn a_comparison_result_is_an_operand_too() {
    let head = |arg: &str, test: &str| {
        format!(
            r#"
function f(a: any) {{ const c = a === "x"; if ({test}) {{ holder.hit = {{ h: 1 }}; }} }}
f({arg});
"#
        )
    };
    never(&head(r#""y""#, "c === true"));
    runs(&head(r#""x""#, "c === true"));
    runs(&head(r#""y""#, "c === false"));
    never(&head(r#""y""#, "(a === \"x\") !== false"));
}

/// three r186 `getValueType` + `ShaderNodeObject`, reduced: a node
/// argument never gives 'shader', so the `Fn( obj )` arm never runs.
const GVT: &str = r#"
class Node { isNode: any; constructor() { this.isNode = true; } }
class N2 extends Node { constructor() { super(); } }
function getValueType(value: any) {
  if (value === undefined || value === null) return null;
  const typeOf = typeof value;
  if (value.isNode === true) { return 'node'; }
  else if (typeOf === 'number') { return 'float'; }
  else if (typeOf === 'function') { return 'shader'; }
  return null;
}
function sno(obj: any) {
  const type = getValueType(obj);
  if (type === 'node') { return obj; }
  else if (type === 'shader') { holder.hit = { h: 1 }; }
  return obj;
}
sno(new N2()); sno(new Node());
"#;

#[test]
fn get_value_type_of_a_node_never_gives_shader() {
    never(GVT);
    runs(&format!("{GVT}\nsno(() => 1);"));
}

/// The per-run Boolean is in the summary language (`gen_kind`,
/// `sum_skip`): each run of `sno` decides its own arm, so the node site's
/// result is the node alone while the function site's run takes the arm.
#[test]
fn each_run_decides_its_own_arm() {
    let pf = facts(&src(r#"
class Node { isNode: any; constructor() { this.isNode = true; } }
function getValueType(value: any) {
  if (value === undefined || value === null) return null;
  if (value.isNode === true) { return 'node'; } else { return 'shader'; }
}
function sno(obj: any) {
  const type = getValueType(obj);
  if (type === 'node') { return obj; }
  else if (type === 'shader') { return { wrapped: obj }; }
  return obj;
}
holder.a = sno(new Node());
holder.b = sno(() => 1);
"#));
    assert_eq!(
        objs(&pf, "a"),
        (false, 1),
        "the node run holds the node alone\n{}",
        pf.dump_text()
    );
    assert_eq!(
        objs(&pf, "b").1,
        1,
        "the function run holds the wrapper\n{}",
        pf.dump_text()
    );
}

/// `String(number)`: a solver entry whose texts hold no letter but those
/// of NaN / Infinity. "x" is none of them; "0.5" may be one.
#[test]
fn a_solver_string_entry_may_be_the_literal() {
    runs(
        r#"
function f() { if (String(Math.random()) === "0.5") { holder.hit = { h: 1 }; } }
f();
"#,
    );
    never(
        r#"
function f() { if (String(Math.random()) === "x") { holder.hit = { h: 1 }; } }
f();
"#,
    );
}

/// Negative control: `PERRY_FACTS_SABOTAGE=primeq` never finds a String
/// equal, so an arm that runs is declared dead (a verify-facts build stops
/// there with exit 86).
#[test]
fn sabotage_closes_an_arm_that_runs() {
    let s = src(r#"
function f(s: any) { if (s === "x") { holder.hit = { h: 1 }; } }
f("y"); f("x");
"#);
    let (top, n) = hit_of(&facts(&s));
    assert!(top || n > 0, "the arm runs without the sabotage");
    let pf = facts_with(
        &s,
        FactsConfig {
            sabotage: Some("primeq".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        hit_of(&pf),
        (false, 0),
        "the sabotage declares the arm dead"
    );
}

#[test]
fn strict_presence_distinguishes_a_missing_field_from_a_number() {
    never(
        r#"
class Background { color = 1; }
const mode = 302;
function build(b: any) {
    if (b.mapping === mode) holder.hit = { h: 1 };
}
build(new Background());
"#,
    );
    never(
        r#"
const mode = 302;
function build(b: any) {
    if (mode !== b.mapping) { holder.a = { ok: 1 }; }
    else { holder.hit = { h: 1 }; }
}
build({mapping: null});
"#,
    );
}

#[test]
fn strict_presence_accepts_both_pairs_and_late_fields() {
    runs(
        r#"
const mode = 302;
function build(b: any) {
    if (b.mapping === mode) holder.hit = { h: 1 };
}
const b: any = { mapping: null };
build(b);
b.mapping = mode;
build(b);
"#,
    );
    runs(
        r#"
function build(b: any, other: any) {
    if (b.mapping === other.mapping) holder.hit = { h: 1 };
}
build({}, {});
"#,
    );
    runs(
        r#"
function build(b: any, other: any) {
    if (b.mapping !== other.mapping) holder.hit = { h: 1 };
}
build({mapping: 2}, {mapping: 3});
"#,
    );
}

#[test]
fn strict_presence_does_not_decide_loose_equality() {
    runs(
        r#"
function build(b: any, other: any) {
    if (b.mapping == other.mapping) holder.hit = { h: 1 };
}
build({}, {mapping: null});
"#,
    );
}

#[test]
fn strict_presence_sabotage_loses_a_real_match() {
    let code = src(r#"
const mode = 302;
function build(b: any) {
    if (b.mapping === mode) holder.hit = { h: 1 };
}
build({mapping: 302});
"#);
    assert_ne!(hit_of(&facts(&code)), (false, 0));
    let broken = facts_with(
        &code,
        FactsConfig {
            sabotage: Some("eqpresence".into()),
            ..FactsConfig::default()
        },
    );
    assert_eq!(hit_of(&broken), (false, 0));
}
