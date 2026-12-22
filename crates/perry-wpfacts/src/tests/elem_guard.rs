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

// ---- R-ELEM-GUARD ----

fn elem(body: &str, calls: &str) -> String {
    format!(
        "{CLASSES}
         function swap(a: any[]) {{ a[0] = keep; }}
         const call = (...p: any[]) => {{ {body} }};
         call(new N()); call(new Q()); call(); {calls}"
    )
}

const GUARD: &str = "p.length > 1 || (p[0] && p[0].isNode === true)";

#[test]
fn rest_element_is_narrowed_in_the_false_arm() {
    let pf = facts(&elem(&format!("return {GUARD} ? 0 : p[0].hit();"), ""));
    let (r, prims) = hit(&pf);
    assert_eq!(r, names(&["Q"]));
    assert!(prims & prim::UNDEF != 0, "{prims:#x}");
}

#[test]
fn rest_element_is_narrowed_after_an_early_exit() {
    let pf = facts(&elem(
        "if (p[0] && p[0].isNode === true) { return 0; } return p[0].hit();",
        "",
    ));
    assert_eq!(hit(&pf).0, names(&["Q"]));
}

#[test]
fn rest_element_guard_holds_while_the_other_arm_hands_the_array_on() {
    let pf = facts(&elem(
        &format!("(p as any) = {GUARD} ? swap(p) : p[0].hit(); return p;"),
        "",
    ));
    assert_eq!(hit(&pf).0, names(&["Q"]));
}

const STORE: &str =
    "if (p[0] && p[0].isNode === true) { return 0; } p[0] = keep; return p[0].hit();";

#[test]
fn a_store_into_the_rest_array_ends_the_guard() {
    let pf = facts(&elem(STORE, ""));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn sabotage_elemguard_narrows_past_the_store() {
    let pf = facts_with(&elem(STORE, ""), sabotage("elemguard"));
    assert_eq!(
        hit(&pf).0,
        names(&["Q"]),
        "the negative control did not bite"
    );
}

const ESCAPE: &str = "if (p[0] && p[0].isNode === true) { return 0; } swap(p); return p[0].hit();";

#[test]
fn handing_the_rest_array_on_ends_the_guard() {
    let pf = facts(&elem(ESCAPE, ""));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn sabotage_elemguard_narrows_past_the_escape() {
    let pf = facts_with(&elem(ESCAPE, ""), sabotage("elemguard"));
    assert_eq!(
        hit(&pf).0,
        names(&["Q"]),
        "the negative control did not bite"
    );
}

#[test]
fn a_rest_array_handed_on_before_the_test_is_not_narrowed() {
    let pf = facts(&elem(
        "swap(p); if (p[0] && p[0].isNode === true) { return 0; } return p[0].hit();",
        "",
    ));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn a_closure_naming_the_rest_array_is_not_narrowed() {
    let pf = facts(&elem(
        "const w = () => { p[0] = keep; };
         if (p[0] && p[0].isNode === true) { return 0; } w(); return p[0].hit();",
        "",
    ));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn a_loop_with_a_store_is_not_narrowed() {
    let pf = facts(&elem(
        "let r = 0;
         for (let i = 0; i < 2; i++) {
           if (!(p[0] && p[0].isNode === true)) { r = p[0].hit(); }
           p[0] = keep;
         }
         return r;",
        "",
    ));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn a_push_on_the_rest_array_ends_the_guard() {
    let pf = facts(&elem(
        "if (p[0] && p[0].isNode === true) { return 0; } p.unshift(keep); return p[0].hit();",
        "",
    ));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn another_element_is_not_narrowed() {
    let pf = facts(&elem(
        "return p[0] && p[0].isNode === true ? 0 : p[1].hit();",
        "call(new Q(), new N()); call(new Q(), new Q());",
    ));
    assert_eq!(hit(&pf).0, names(&["N", "Q"]));
}

#[test]
fn an_array_parameter_is_not_narrowed() {
    // The caller holds the array: the getter the test runs rewrites the
    // element between the test and the arm.
    let pf = facts(&format!(
        "{CLASSES}
         const shared: any[] = [];
         class W {{ get isNode() {{ shared[0] = keep; return false; }} hit() {{ return 4; }} }}
         shared[0] = new W();
         const call = (p: any[]) => {{ return p[0] && p[0].isNode === true ? 0 : p[0].hit(); }};
         call(shared);"
    ));
    assert_eq!(hit(&pf).0, names(&["N", "W"]));
}

#[test]
fn the_guard_keeps_nodes_out_of_the_for_in_rewrite() {
    // The three.js shape: without the guard every Node reaches `objs`,
    // whose for-in stores a wrapped value under every inherited key.
    let pf = facts(
        "class N { isNode: boolean; constructor() { this.isNode = true; } }
         (N.prototype as any).inv = function () { return 1; };
         (N.prototype as any).zw = function () { return 2; };
         const conv = (v: any) => (typeof v === \"function\" ? { wrapped: v } : v);
         const objs = (o: any) => { for (const k in o) o[k] = conv(o[k]); return o; };
         const arr = (a: any) => a;
         const call = (...p: any[]) => {
           (p as any) = p.length > 1 || (p[0] && p[0].isNode === true) ? arr(p) : objs(p[0]);
           return p;
         };
         const n: any = new N();
         call(n);
         const o: any = call({ a: 1, f() { return 3; } });
         console.log(n.inv(), n.zw(), Object.keys(o).join(\",\"));",
    );
    for key in ["inv", "zw"] {
        let s = pf
            .sites
            .iter()
            .filter(|s| s.key == key && s.is_call)
            .last()
            .expect("the call");
        assert_eq!(s.targets.len(), 1, "{key}: {:?}", s.targets);
        assert!(!s.top, "{key}");
    }
}
