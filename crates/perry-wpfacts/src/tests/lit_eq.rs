//! Rule R-LIT-EQ: where `x === "s"` held (`!==` failed), the local `x` is
//! the String "s" and nothing else (ECMA-262 7.2.14 IsStrictlyEqual: values
//! of two types are never equal, Strings are equal only with the same code
//! units). `PERRY_FACTS_LIT_EQ=0`: off, and the fixtures of `only_text`
//! hand the object back again. Negative control
//! `PERRY_FACTS_SABOTAGE=liteq`: the outcome "not equal" narrows too.
use super::prim_eq::{hit_of, never, runs, src};
use super::*;

/// `pick` runs with an object, a constant and any String that one property
/// holds, so in one run; what it returns is stored into `holder.hit`. (A run
/// for the object alone never enters the arm by rule R-PRIM-EQ.)
fn pick(body: &str) -> String {
    format!(
        r#"
class P {{ go() {{ return 1; }} }}
function pick(type: any): any {{ {body} }}
const box: any = {{ v: new P() }};
box.v = "float"; box.v = process.argv[2];
holder.hit = pick(box.v);
"#
    )
}

/// No object comes back from `pick`.
fn only_text(body: &str) {
    let (top, n) = hit_of(&facts(&src(&pick(body))));
    assert!(!top && n == 0, "top {top} objs {n}\n{body}");
    let off = crate::provenance::with_env(&[("PERRY_FACTS_LIT_EQ", "0")], || {
        hit_of(&facts(&src(&pick(body))))
    });
    assert!(off.0 || off.1 > 0, "not the rule's work\n{body}");
}

/// The object comes back from `pick`.
fn keeps(body: &str) {
    let (top, n) = hit_of(&facts(&src(&pick(body))));
    assert!(top || n > 0, "the object is lost\n{body}");
}

#[test]
fn the_tested_value_is_the_literal_in_every_form() {
    for body in [
        r#"if (type === "float") return type; return "x";"#,
        r#"if ("float" === type) return type; return "x";"#,
        r#"if (type !== "float") return "x"; return type;"#,
        r#"if (!(type !== "float")) { return type; } return "x";"#,
        r#"if (type === "float" || type === "bool" || type === "int") return type; return "x";"#,
        r#"if (type === "float") return type; if (type === "bool") return type; return "x";"#,
        r#"if (type !== "float" && type !== "bool") return "x"; return type;"#,
        r#"if (type === "float" && process.argv.length > 1) return type; return "x";"#,
        r#"return type === "float" ? type : "x";"#,
        r#"return type === "float" && type;"#,
        r#"const F = "float"; if (type === F) return type; return "x";"#,
    ] {
        only_text(body);
    }
}

/// The value is the constant, not only a String: a second compare with
/// another literal never succeeds, one with the same literal may.
#[test]
fn the_value_is_the_constant() {
    let nested = |outer: &str, inner: &str, arg: &str| {
        format!(
            r#"
function f(x: any) {{ if ({outer}) {{ if (x === "{inner}") holder.hit = {{ h: 1 }}; }} }}
f({arg});
"#
        )
    };
    let two = r#"x === "a" || x === "b""#;
    for arg in [
        "process.argv[2]",
        r#""p" + process.argv[2]"#,
        r#"process.argv[2] + "s""#,
        r#"JSON.parse(process.argv[2])"#,
    ] {
        never(&nested(r#"x === "ps""#, "pt", arg));
        runs(&nested(r#"x === "ps""#, "ps", arg));
    }
    never(&nested(two, "c", "process.argv[2]"));
    runs(&nested(two, "a", "process.argv[2]"));
    runs(&nested(two, "b", "process.argv[2]"));
    // A known beginning or end that the literal does not have.
    never(&nested(r#"x === "a""#, "a", r#""p" + process.argv[2]"#));
    never(&nested(r#"x === "a""#, "a", r#"process.argv[2] + "s""#));
}

/// A value that arrives after the arm was looked at opens it: the object
/// first, the text later, through a field, a callback and unknown code.
#[test]
fn a_value_that_arrives_late_reaches_the_arm() {
    let late = |more: &str| {
        format!(
            r#"
class P {{ go() {{ return 1; }} }}
const box: any = {{ v: new P() }};
function f(x: any) {{ if (x === "s") {{ g(x); }} }}
function g(y: any) {{ if (y === "s") holder.hit = {{ h: 1 }}; }}
f(box.v);
{more}
f(box.v);
"#
        )
    };
    never(&late(r#"box.v = "t";"#));
    runs(&late(r#"box.v = "t"; box.v = "s";"#));
    runs(&late(r#"box.v = 1; box.v = process.argv[2];"#));
    runs(&late(r#"[1].forEach(() => { box.v = "s"; });"#));
    runs(&late(r#"box.v = JSON.parse(process.argv[2]);"#));
}

/// What says nothing of the value.
#[test]
fn other_tests_and_written_locals_keep_the_object() {
    for body in [
        // The other outcome.
        r#"if (type === "float") return "x"; return type;"#,
        r#"if (type !== "float") return type; return "x";"#,
        r#"if (type === "float" || type === "bool") return "x"; return type;"#,
        // Loose equality converts.
        r#"if (type == "float") return type; return "x";"#,
        // One operand does not speak of `type`.
        r#"if (type === "float" || process.argv.length > 1) return type; return "x";"#,
        // Written in the arm.
        r#"if (type === "float") { type = new P(); return type; } return "x";"#,
        r#"if (type === "float" && (type = new P())) return type; return "x";"#,
        r#"if (type === "float") { for (let i = 0; i < 2; i++) { if (i) return type; type = new P(); } } return "x";"#,
        // Written by a closure.
        r#"const w = () => { type = new P(); }; if (type === "float") { w(); return type; } return "x";"#,
    ] {
        keeps(body);
    }
}

/// An arm no value enters is claimed dead; it is not once a value may be
/// the literal, and a value written in it is seen there.
#[test]
fn a_dead_arm_opens_for_unknown_code() {
    let f = |arg: &str| {
        format!(
            r#"
class P {{ go() {{ return 1; }} }}
function f(x: any) {{ if (x === "s") {{ x = new P(); holder.hit = x; }} }}
f(new P()); f(new String("s"));
{arg}
"#
        )
    };
    never(&f(""));
    never(&f("f(1); f(null); f(undefined); f(true);"));
    runs(&f(r#"f("s");"#));
    runs(&f("f(JSON.parse(process.argv[2]));"));
    runs(&f("process.on('message', f);"));
}

/// A clause of a `switch` is never claimed dead by the rule, with or without
/// a value that is its literal, and a value written in it is seen there.
#[test]
fn a_clause_is_not_claimed_dead() {
    let f = |arg: &str| {
        format!(
            r#"
class P {{ go() {{ return 1; }} }}
function f(x: any) {{
  switch (x) {{
    case "t": return 0;
    case "s": x = new P(); holder.hit = x; return 1;
  }}
}}
f(new P()); f("t"); f(1);
{arg}
"#
        )
    };
    runs(&f(""));
    runs(&f(r#"f("s");"#));
    runs(&f("f(process.argv[2]);"));
    runs(&f("f(JSON.parse(process.argv[2]));"));
    runs(&f("process.on('message', f);"));
}

/// Clauses another way leads into, and a local that a test before the
/// clause writes after the `switch` read it (14.12.4 step 2).
#[test]
fn a_clause_entered_with_another_value_keeps_the_object() {
    for body in [
        r#"switch (type) { case "a": type = new P(); case "float": return type; } return "x";"#,
        r#"switch (type) { case "a": return 1; default: case "float": return type; }"#,
        r#"switch (type) { default: type = new P(); case "float": return type; }"#,
        r#"switch (type) { case (type = new P(), "q"): return 1; case "float": return type; } return "x";"#,
        r#"const w = () => { type = new P(); return "q"; }; switch (type) { case w(): return 1; case "float": return type; } return "x";"#,
        r#"const o = { get q() { type = new P(); return "q"; } }; switch (type) { case o.q: return 1; case "float": return type; } return "x";"#,
    ] {
        keeps(body);
    }
}

#[test]
fn sabotage_narrows_the_other_outcome() {
    let body = r#"if (type === "float") return "x"; return type;"#;
    let cfg = FactsConfig {
        sabotage: Some("liteq".into()),
        ..Default::default()
    };
    let (top, n) = hit_of(&facts_with(&src(&pick(body)), cfg));
    assert!(
        !top && n == 0,
        "the control does nothing: top {top} objs {n}"
    );
}

/// The clauses of `switch (x)` that only String literals enter.
#[test]
fn a_clause_holds_its_literals() {
    for body in [
        r#"switch (type) { case "float": return type; } return "x";"#,
        r#"switch (type) { case "float": case "bool": return type; } return "x";"#,
        r#"switch (type) { case 1: return "y"; case "float": return type; default: return "x"; }"#,
        r#"switch (type) { default: return "x"; case "float": return type; }"#,
    ] {
        only_text(body);
    }
    for body in [
        // Entered by another clause's end, by `default`, by another type.
        r#"switch (type) { case 1: process.argv.length; case "float": return type; } return type;"#,
        r#"let r: any = "x"; switch (type) { default: r = "y"; case "float": r = type; } return r;"#,
        r#"switch (type) { case "float": return "x"; default: return type; }"#,
        // Written by an earlier clause's test, and in the clause.
        r#"switch (type) { case (type = new P()): return "y"; case "float": return type; } return "x";"#,
        r#"switch (type) { case "float": type = new P(); return type; } return "x";"#,
    ] {
        keeps(body);
    }
}
