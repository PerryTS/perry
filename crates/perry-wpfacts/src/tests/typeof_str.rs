//! Rule R-TYPEOF-STR: `typeof x` (ECMA-262 13.5.3) is the set of type
//! names of the values `x` can hold, not any String. Compared with a
//! literal later (rule R-PRIM-EQ), it decides the arms of a stored
//! `typeof` result: an object is never "function", a function never
//! "object" when its [[Call]] is sure. Each `never` has a twin that runs.
use super::*;

fn objs(pf: &ProgramFacts, key: &str) -> (bool, usize) {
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

fn src(head: &str) -> String {
    format!(
        r#"
const holder: any = {{ hit: null, keep: null }};
{head}
holder.keep = {{ k: 1 }};
console.log(holder.hit, holder.keep);
"#
    )
}

fn ran(head: &str) -> bool {
    let (top, n) = objs(&facts(&src(head)), "hit");
    top || n > 0
}

/// `const t = typeof <arg>; if (t === "<name>")`: does the arm run for
/// each `(arg, name)`?
fn arm(arg: &str, name: &str) -> bool {
    ran(&format!(
        r#"
function f(o: any) {{ const t = typeof o; if (t === "{name}") {{ holder.hit = {{ h: 1 }}; }} }}
f({arg});
"#
    ))
}

/// Every name the arm runs for, in the 13.5.3 table order.
fn names(arg: &str) -> Vec<&'static str> {
    [
        "undefined",
        "object",
        "boolean",
        "number",
        "string",
        "symbol",
        "function",
        "bigint",
    ]
    .into_iter()
    .filter(|n| arm(arg, n))
    .collect()
}

#[test]
fn an_object_is_never_a_function() {
    let head = r#"
class A { }
function f(o: any) { const t = typeof o; if (t === "function") { holder.hit = { h: 1 }; } }
f(new A()); f(1);
"#;
    assert!(!ran(head), "an object and a number gave \"function\"");
    assert!(
        ran(&format!("{head}\nf(() => 1);")),
        "a function gives \"function\""
    );
}

#[test]
fn each_primitive_has_its_own_name() {
    assert_eq!(names("undefined"), ["undefined"]);
    assert_eq!(names("null"), ["object"]);
    assert_eq!(names("true"), ["boolean"]);
    assert_eq!(names("NaN"), ["number"]);
    assert_eq!(names("-0"), ["number"]);
    assert_eq!(names(r#""s""#), ["string"]);
    assert_eq!(names(r#"Symbol("s")"#), ["symbol"]);
    assert_eq!(names("10n"), ["bigint"]);
}

#[test]
fn objects_functions_and_classes() {
    assert_eq!(names("{}"), ["object"]);
    assert_eq!(names("[]"), ["object"]);
    assert_eq!(names(r#"new String("s")"#), ["object"]);
    assert_eq!(names("() => 1"), ["function"]);
    assert_eq!(names("function () {}"), ["function"]);
    assert_eq!(names("class C {}"), ["function"]);
    assert_eq!(names("Math.max"), ["function"]);
}

/// A Proxy's [[Call]] is its target's (10.5.14): a callable Proxy is
/// "function". The solve keeps both names for every Proxy (the same split
/// as rule R-DEAD-REGION (A)): "function" must be among them.
#[test]
fn a_callable_proxy_may_be_a_function() {
    assert!(names("new Proxy(function () {}, {})").contains(&"function"));
    assert!(names("new Proxy({}, {})").contains(&"object"));
}

#[test]
fn the_unknown_value_is_every_name() {
    assert_eq!(
        names("(globalThis as any)[process.argv[2]]()"),
        [
            "undefined",
            "object",
            "boolean",
            "number",
            "string",
            "symbol",
            "function",
            "bigint"
        ]
    );
}

/// `typeof` of a name no declaration binds is "undefined" (13.5.3 step 2.a),
/// not a ReferenceError.
#[test]
fn an_undeclared_name_is_undefined() {
    assert!(ran(r#"
const t = typeof (undeclaredNamePrimEq as any);
if (t === "undefined") { holder.hit = { h: 1 }; }
"#));
}

/// three r186 `getValueType` when `isNode` is a getter whose read may also
/// be undefined in the solve: `typeof` then decides that a node is no
/// "function", so `ShaderNodeObject`'s shader arm never runs.
#[test]
fn typeof_decides_get_value_type_of_a_getter_node() {
    let head = r#"
class Node { get isNode(): any { return (holder as any).flag; } }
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
  if (type === 'shader') { holder.hit = { h: 1 }; }
  return obj;
}
sno(new Node()); sno(1);
"#;
    assert!(!ran(head), "a node or a number gave 'shader'");
    assert!(
        ran(&format!("{head}\nsno(() => 1);")),
        "a function gives 'shader'"
    );
}

/// Negative control: `PERRY_FACTS_SABOTAGE=typeofstr` never gives
/// "function", so an arm that runs is declared dead.
#[test]
fn sabotage_closes_an_arm_that_runs() {
    let s = src(r#"
function f(o: any) { const t = typeof o; if (t === "function") { holder.hit = { h: 1 }; } }
f(() => 1);
"#);
    let (top, n) = objs(&facts(&s), "hit");
    assert!(top || n > 0, "the arm runs without the sabotage");
    let pf = facts_with(
        &s,
        FactsConfig {
            sabotage: Some("typeofstr".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        objs(&pf, "hit"),
        (false, 0),
        "the sabotage declares the arm dead"
    );
}
