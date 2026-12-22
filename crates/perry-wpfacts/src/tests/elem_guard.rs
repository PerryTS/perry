//! Rules G1 (false side), AND-JOIN and R-ELEM-GUARD (`gen/narrow.rs`): the
//! guard `p.length > 1 || (p[0] && p[0].isNode === true) ? A : B(p[0])` of
//! three.js's TSL `call` keeps every object whose `isNode` holds only
//! `true` out of `B`.
//! - G1: where `x.f === true` is false, `x` holds no object whose read of
//!   `f` holds only `true` (ECMA-262 7.2.16, 13.14).
//! - AND-JOIN: `a && b` false leaves a local the values `a` false leaves
//!   it or the values `b` false leaves it (13.13, 7.1.2).
//! - R-ELEM-GUARD: the subject may be the element `p[c]` of a rest array
//!   the body has not used yet (10.2.11: fresh per call).
//! Negative controls: `PERRY_FACTS_SABOTAGE=g1true`, `andjoin`, `elemguard`.
use super::*;
use crate::model::prim;

const CLASSES: &str = "
    class N { isNode: boolean; constructor() { this.isNode = true; } hit() { return 1; } }
    class Q { v: number; constructor() { this.v = 1; } hit() { return 2; } }
    const keep: any = new N();
";

fn sabotage(kind: &str) -> FactsConfig {
    FactsConfig {
        sabotage: Some(kind.into()),
        ..Default::default()
    }
}

/// The receiver classes and primitive kinds of the last `.hit()` call.
fn hit(pf: &ProgramFacts) -> (Vec<String>, u16) {
    let s = pf
        .sites
        .iter()
        .filter(|s| s.key == "hit" && s.is_call)
        .last()
        .expect("the hit call");
    let mut r: Vec<String> = s
        .receivers
        .iter()
        // A primitive receiver is listed by kind (`receiver_prims`).
        .filter(|r| !r.ends_with("(TypeError)"))
        .map(|r| r.rsplit(':').next().unwrap_or(r).to_string())
        .collect();
    r.sort();
    r.dedup();
    (r, s.receiver_prims)
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

// ---- G1, the false side ----

fn g1(extra: &str, calls: &str) -> String {
    format!(
        "{CLASSES}{extra}
         function pick(x: any) {{ if (x.isNode === true) {{ return 0; }} return x.hit(); }}
         pick(new N()); pick(new Q()); {calls}"
    )
}

#[test]
fn failed_true_test_drops_the_object_whose_field_is_only_true() {
    let pf = facts(&g1("", ""));
    assert_eq!(hit(&pf).0, names(&["Q"]));
}

#[test]
fn failed_true_test_keeps_a_field_that_may_be_missing() {
    let pf = facts(&g1(
        "class M { isNode: any; constructor(b: any) { if (b) { this.isNode = true; } } hit() { return 3; } }",
        "pick(new M(1)); pick(new M(0));",
    ));
    assert_eq!(hit(&pf).0, names(&["M", "Q"]));
}

const TRUTHY: &str =
    "class T { isNode: any; constructor() { this.isNode = { on: 1 }; } hit() { return 3; } }";

#[test]
fn failed_true_test_keeps_a_truthy_field_that_is_not_true() {
    let pf = facts(&g1(TRUTHY, "pick(new T());"));
    assert_eq!(hit(&pf).0, names(&["Q", "T"]));
}

#[test]
fn sabotage_g1true_drops_the_truthy_field() {
    let pf = facts_with(&g1(TRUTHY, "pick(new T());"), sabotage("g1true"));
    assert_eq!(
        hit(&pf).0,
        names(&["Q"]),
        "the negative control did not bite"
    );
}

#[test]
fn failed_true_test_keeps_an_object_an_alias_rewrites() {
    let pf = facts(&g1(
        "",
        "const al: any = keep; al.isNode = false; pick(keep);",
    ));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn failed_true_test_keeps_a_getter() {
    let pf = facts(&g1(
        "let flip = false;
         class G { get isNode() { flip = !flip; return flip; } hit() { return 3; } }",
        "pick(new G());",
    ));
    assert_eq!(hit(&pf).0, names(&["G", "Q"]));
}

// ---- AND-JOIN ----

fn join(test: &str) -> String {
    format!(
        "{CLASSES}
         function pick(x: any, y: any) {{ if ({test}) {{ return 0; }} else {{ return x.hit(); }} }}
         pick(new N(), 1); pick(new Q(), 0); pick(null, 1);"
    )
}

const AND: &str = "x && x.isNode === true";

#[test]
fn failed_and_joins_the_falsy_side_and_the_failed_test() {
    let pf = facts(&join(AND));
    let (r, prims) = hit(&pf);
    assert_eq!(r, names(&["Q"]));
    assert!(
        prims & prim::NULL != 0,
        "the falsy side is lost: {prims:#x}"
    );
}

#[test]
fn sabotage_andjoin_loses_the_falsy_side() {
    let pf = facts_with(&join(AND), sabotage("andjoin"));
    assert!(
        hit(&pf).1 & prim::NULL == 0,
        "the negative control did not bite"
    );
}

#[test]
fn passed_or_joins_the_same_two_sides() {
    let pf = facts(&join("!(!x || x.isNode !== true)"));
    let (r, prims) = hit(&pf);
    assert_eq!(r, names(&["Q"]));
    assert!(prims & prim::NULL != 0, "{prims:#x}");
}

#[test]
fn failed_and_of_another_local_tells_nothing() {
    let pf = facts(&join("y && x.isNode === true"));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn failed_and_keeps_a_write_in_the_right_operand() {
    // The right operand rebinds `x`: the left side's fact is of the old
    // value only where the right did not run.
    let pf = facts(&join("x && (x = keep, y)"));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}
