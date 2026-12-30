//! Rule R-KEY-PROGTEXT: a run per String constant (rules M1 and M3) opens
//! only for a text older than the solve. A run copies the `+` of its body, so
//! a function that calls itself with `p + "_"` would open a run per level
//! without end. Every other argument takes the shared run, joined with the
//! rest (ECMA-262 10.2.11), unless the body calls nothing, creates nothing and
//! makes no text: its runs lead to no further run.
//! `PERRY_FACTS_SABOTAGE=keyprogtext`: off; `keyprogleaf`: without "makes no
//! text".
use super::prim_eq::{never, runs};
use super::*;

/// The work every program below ends within.
const LIMIT: u64 = 400_000;

fn solve(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let cfg = FactsConfig {
        sabotage: sabotage.map(Into::into),
        max_work: Some(LIMIT),
        ..FactsConfig::default()
    };
    facts_with(src, cfg)
}

fn ends(src: &str) {
    let pf = solve(src, None);
    assert!(!pf.stats.aborted, "work {}\n{src}", pf.stats.work);
}

/// Ends with the rule, passes the limit without it.
pub(super) fn ends_by_the_rule(src: &str) {
    ends(src);
    assert!(solve(src, Some("keyprogtext")).stats.aborted, "{src}");
}

/// A switch on `p`; the function calls itself with `next`.
fn switched(next: &str) -> String {
    format!(
        r#"function f(p: any, i: any): any {{ switch (p) {{ case "a": console.log("A"); break; case "a_": console.log("B"); break; }} if (i > 3) return i; return f({next}, i + 1); }}
console.log(f("a", 0));"#
    )
}

/// `k` is only a key; the next level's key is `key`, and `q` grows by `next`.
fn keyed(key: &str, next: &str) -> String {
    format!(
        r#"const o: any = {{ a: 1, b: 2, b_: 3 }};
class T {{ f(k: any, q: any, i: any): any {{ const v = o[k]; if (i > 1) return v; return this.f({key}, {next}, i + 1); }} }}
console.log(new T().f("a", "b", 0));"#
    )
}

#[test]
fn a_switch_on_a_growing_text_ends() {
    ends_by_the_rule(&switched(r#"p + "_""#));
    ends_by_the_rule(&switched("`${p}_`"));
    // Several constants at one call: a made one among them.
    ends(&switched(r#"i % 2 ? p + "_" : "a""#));
}

#[test]
fn a_growing_key_ends() {
    ends_by_the_rule(&keyed("q", r#"q + "_""#));
    ends_by_the_rule(&keyed("q", "`${q}_`"));
}

/// A key with a known prefix is no exception by itself: its prefix is what
/// `q` holds, a text the run before made.
#[test]
fn a_growing_prefix_ends() {
    ends_by_the_rule(&keyed("q + process.argv[2]", r#"q + "_""#));
}

#[test]
fn other_recursions_with_a_growing_text_end() {
    for s in [
        // Own recursion, mutual, through a callback, through `super`.
        r#"class R { f(p: any, i: any): any { if (i > 3) return "x" + p; return this.f(p + "_", i + 1); } }
console.log(new R().f("a", 0));"#,
        r#"class R { f(p: any, i: any): any { if (i > 3) return "x" + p; return this.g(p + "_", i + 1); }
  g(p: any, i: any): any { if (i > 3) return "y" + p; return this.f(p + "-", i + 1); } }
console.log(new R().f("a", 0), new R().g("b", 0));"#,
        r#"function f(p: any, i: any, cb: any): any { if (i > 3) return "x" + p; return cb(p + "_", i + 1); }
const back = (q: any, i: any): any => f(q, i, back);
console.log(f("a", 0, back), ["b", "c"].map((s) => f(s, 0, back)).join());"#,
        r#"class B { f(p: any, i: any): any { if (i > 3) return "x" + p; return this.h(p + "_", i + 1); } h(p: any, i: any): any { return this.f(p, i); } }
class D extends B { h(p: any, i: any): any { return super.h(p + "d", i); } }
console.log(new D().f("a", 0), new B().f("b", 0));"#,
        // In a loop, by objects born per level, by closures per level.
        r#"function f(p: any): any { return p + "_"; }
let s: any = "a"; for (let i = 0; i < 4; i++) s = f(s);
const o: any = { t: "b" }; for (let i = 0; i < 4; i++) o.t = f(o.t);
console.log(s, o.t);"#,
        r#"class N { v: any; constructor(v: any) { this.v = v; }
  m(p: any, i: any): any { if (i > 3) return p + "."; const n = new N(p); return p + n.m(i % 2 ? "a" : "b", i + 1) + n.k("c", i + 1); }
  k(p: any, i: any): any { if (i > 3) return p + "!"; const n = new N(p + this.v); return n.m("a", i + 1) + p; } }
console.log(new N("s").m("a", 0));"#,
        r#"function mk(p: any, i: any): any { return (q: any): any => { if (i > 3) return p + q; return mk(p + q, i + 1)(q + "_"); }; }
console.log(mk("a", 0)("b"), mk("c", 2)("d"));"#,
    ] {
        ends(s);
    }
}

/// `arg` reaches the switch; `label` is the clause that stores `hit`.
fn clause(arg: &str, label: &str) -> String {
    format!(
        r#"const one: any = "l", two: any = "ong";
function f(p: any): any {{ switch (p) {{ case "{label}": holder.hit = {{ h: 1 }}; break; case "zz": holder.keep = {{ k: 2 }}; break; }} }}
f({arg});"#
    )
}

/// A literal beside a text the solve made: both arrive in the shared run.
#[test]
fn a_switch_keeps_a_made_text_beside_a_literal() {
    let arg = r#"process.argv.length > 5 ? "x" : one + two + process.argv.length"#;
    // `"long" + any`: a known prefix, any text behind it.
    runs(&clause(arg, "x"));
    runs(&clause(arg, "long1"));
    let made = r#"process.argv.length > 5 ? "x" : one + two"#;
    runs(&clause(made, "x"));
    runs(&clause(made, "long"));
    runs(&clause("one + two", "long"));
    // Program texts alone keep their runs: no clause of another text runs.
    never(&clause(r#"process.argv.length > 5 ? "x" : "y""#, "long"));
}

/// `f` reads `o` by the key `arg` holds; `x` is the result.
fn read(arg: &str, text: &str) -> String {
    format!(
        r#"const one: any = "l", two: any = "ong";
const o: any = {{ x: "X", long: "L", other: "O" }};
class T {{ f(k: any): any {{ return o[k]; }} }}
const x: any = new T().f({arg});
if (x === "{text}") {{ holder.hit = {{ h: 1 }}; }}"#
    )
}

#[test]
fn a_key_keeps_a_made_text_beside_a_literal() {
    let both = r#"process.argv.length > 5 ? "x" : one + two"#;
    runs(&read(both, "X"));
    runs(&read(both, "L"));
    runs(&read("one + two", "L"));
    runs(&read(r#"one + process.argv[2]"#, "L"));
    // A literal key reads its own field alone.
    runs(&read(r#""x""#, "X"));
    never(&read(r#""x""#, "L"));
}

/// A key that starts with a program text keeps its run: two callers with
/// two prefixes do not meet.
#[test]
fn a_program_prefix_keeps_its_run() {
    let s = |text: &str| {
        format!(
            r#"const o: any = {{}};
class T {{ get(k: any): any {{ return o[k]; }} }}
o["img:" + process.argv[2]] = "I"; o["snd:" + process.argv[3]] = "S";
const t = new T(); console.log(t.get("snd:" + process.argv[4]));
const x: any = t.get("img:" + process.argv[5]);
if (x === "{text}") {{ holder.hit = {{ h: 1 }}; }}"#
        )
    };
    runs(&s("I"));
    never(&s("S"));
}

/// A body that calls nothing, creates nothing and makes no text runs per made
/// text too: the recursion around it does not grow by it.
#[test]
fn a_leaf_under_a_made_key_has_its_own_run() {
    let s = |text: &str| {
        format!(
            r#"const one: any = "l", two: any = "ong", mid: any = "ot", end: any = "her";
const o: any = {{ x: "X", long: "L", other: "O" }};
class T {{ get(k: any): any {{ return o[k]; }} }}
const t = new T(); console.log(t.get(mid + end));
const x: any = t.get(one + two);
if (x === "{text}") {{ holder.hit = {{ h: 1 }}; }}"#
        )
    };
    runs(&s("L"));
    never(&s("O"));
}

#[test]
fn a_leaf_in_a_recursion_ends() {
    for s in [
        r#"const o: any = { a: 1, a_: 2 };
class T { get(k: any): any { return o[k]; } f(q: any, i: any): any { const v = this.get(q); if (i > 3) return v; return this.f(q + "_", i + 1); } }
console.log(new T().f("a", 0));"#,
        r#"const o: any = { a: 1, a_: 2 };
function g(k: any, q: any): any { o[k] = 1; return q + "_"; }
function f(q: any, i: any): any { if (i > 3) return q; return f(g(q, q), i + 1); }
console.log(f("a", 0));"#,
        // No call in the body: the setter runs itself through its store.
        r#"let n = 0;
const o: any = { set s(v: any) { switch (v) { case "a": console.log("A"); break; case "b": console.log("B"); break; } if (n++ < 4) o.s = v + "_"; } };
o.s = "a"; console.log(n);"#,
        r#"let n = 0;
const o: any = { set s(v: any) { switch (v) { case "a": n = n + 1; break; case "b": n = n + 2; break; } if (n < 4) { n = n + 1; o.s = v + "_"; } } };
o.s = "a"; console.log(n);"#,
    ] {
        ends(s);
    }
}

/// Each program ends with the rule and passes the limit when a body without
/// a call has a run per text it is given, also when it makes the next one
/// (`keyprogleaf`).
fn end_by_the_leaf_condition(all: &[(&str, &str)]) {
    let mut bad = Vec::new();
    for (name, src) in all {
        if solve(src, None).stats.aborted {
            bad.push(format!("{name}: does not end"));
        }
        if !solve(src, Some("keyprogleaf")).stats.aborted {
            bad.push(format!("{name}: ends without the condition"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The body calls nothing and creates nothing, but makes a text that leaves
/// it and comes back as the argument of the one call in the loop.
#[test]
fn a_leaf_that_makes_the_next_text_ends() {
    end_by_the_leaf_condition(&[
        (
            "result, switch",
            r#"function f(p: any): any { switch (p) { case "a": return p + "_"; case "a_": return p + "b"; } return p + "_"; }
let x: any = "a"; for (let i = 0; i < 5; i++) x = f(x); console.log(x);"#,
        ),
        (
            "result, template",
            r#"function f(p: any): any { switch (p) { case "a": return `${p}_`; case "a_": return `${p}b`; } return `${p}_`; }
let x: any = "a"; for (let i = 0; i < 5; i++) x = f(x); console.log(x);"#,
        ),
        (
            "prefix",
            r#"function f(p: any): any { switch (p) { case "a": return "_" + p; case "_a": return "b" + p; } return "_" + p; }
let x: any = "a"; for (let i = 0; i < 5; i++) x = f(x); console.log(x);"#,
        ),
        (
            "field",
            r#"class R { s: any = "a"; f(p: any) { switch (p) { case "a": this.s = p + "_"; break; case "a_": this.s = p + "b"; break; default: this.s = p + "_"; } } }
const r = new R(); for (let i = 0; i < 5; i++) r.f(r.s); console.log(r.s);"#,
        ),
        (
            "global",
            r#"const g: any = globalThis; g.s = "a";
function f(p: any): any { switch (p) { case "a": g.s = p + "_"; break; case "a_": g.s = p + "b"; break; default: g.s = p + "_"; } }
for (let i = 0; i < 5; i++) f(g.s); console.log(g.s);"#,
        ),
        (
            "captured variable",
            r#"function run(): any { let s: any = "a";
  const f = (p: any): any => { switch (p) { case "a": s = p + "_"; break; case "a_": s = p + "b"; break; default: s = p + "_"; } };
  for (let i = 0; i < 5; i++) f(s); return s; }
console.log(run());"#,
        ),
        (
            "two leaves",
            r#"function f(p: any): any { switch (p) { case "a": return p + "_"; case "b": return p + "b"; } return p + "_"; }
function g(p: any): any { switch (p) { case "a_": return p + "b"; case "c": return p; } return p + "-"; }
let x: any = "a"; for (let i = 0; i < 5; i++) x = i % 2 ? f(x) : g(x); console.log(x);"#,
        ),
        (
            "a leaf that makes, a leaf that passes on",
            r#"function f(p: any): any { switch (p) { case "a": return p + "_"; case "b": return p + "b"; } return p + "_"; }
const o: any = { a: 1 }; let s: any = "a"; function g(p: any): any { o[p] = 1; s = p; }
for (let i = 0; i < 5; i++) g(f(s)); console.log(s);"#,
        ),
        (
            "getter",
            r#"let s: any = "a"; const h: any = { get t(): any { return s; } };
function f(p: any): any { switch (p) { case "a": s = p + "_"; break; case "a_": s = p + "b"; break; default: s = p + "_"; } }
for (let i = 0; i < 5; i++) f(h.t); console.log(s);"#,
        ),
        (
            "setter",
            r#"let s: any = "a"; const h: any = { set t(v: any) { s = v; } };
function f(p: any): any { switch (p) { case "a": h.t = p + "_"; break; case "a_": h.t = p + "b"; break; default: h.t = p + "_"; } }
for (let i = 0; i < 5; i++) f(s); console.log(s);"#,
        ),
        (
            "callback of a built-in",
            r#"function f(p: any): any { switch (p) { case "a": return p + "_"; case "a_": return p + "b"; } return p + "_"; }
let x: any = "a"; for (let i = 0; i < 5; i++) [1].forEach(() => { x = f(x); }); console.log(x);"#,
        ),
    ]);
}

/// More ways back to the argument, which end without the condition too.
#[test]
fn a_leaf_beside_a_solver_made_call_ends() {
    for s in [
        // A setter that makes the text, run by a leaf's store.
        r#"let s: any = "a"; const h: any = { set t(v: any) { switch (v) { case "a": s = v + "_"; break; case "a_": s = v + "b"; break; default: s = v + "_"; } } };
function f(p: any): any { switch (p) { case "a": h.t = p; break; case "a_": h.t = p; break; default: h.t = p; } }
for (let i = 0; i < 5; i++) f(s); console.log(s);"#,
        // Under a key: a call whose argument holds several texts takes the
        // shared run (rule M3), so each call opens finitely many.
        r#"const o: any = { a: 1, a_: 2 };
class T { f(k: any, q: any): any { const v = o[k]; return v ? q + "_" : q + "x"; } }
const t = new T(); let x: any = "a"; for (let i = 0; i < 5; i++) x = t.f(x, x); console.log(x);"#,
        r#"class R { m: any = { a: 1, a_: 2 }; s: any = "a"; get(k: any, q: any) { const v = this.m[k]; this.s = q + "_"; return v; } }
const r = new R(); for (let i = 0; i < 5; i++) r.get(r.s, r.s); console.log(r.s);"#,
        r#"const o: any = { a: 1 };
class T { f(k: any, q: any): any { o[q + "_"] = 1; return o[k]; } }
const t = new T(); for (let i = 0; i < 3; i++) for (const k of Object.keys(o)) t.f(k, k); console.log(Object.keys(o).length);"#,
        // Under a switch, by the names an enumeration gives.
        r#"const o: any = { a: 1 };
function f(p: any): any { switch (p) { case "a": o[p + "_"] = 1; break; case "a_": o[p + "b"] = 1; break; default: o[p + "_"] = 1; } }
for (let i = 0; i < 3; i++) for (const k of Object.keys(o)) f(k); console.log(Object.keys(o).length);"#,
        // A thrown text.
        r#"function f(p: any): any { switch (p) { case "a": throw p + "_"; case "a_": throw p + "b"; } throw p + "_"; }
let x: any = "a"; for (let i = 0; i < 5; i++) { try { f(x); } catch (e) { x = e; } } console.log(x);"#,
        // Number keys of a method that only reads and stores by them.
        r#"class T { o: any = { 0: 1 }; f(k: any): any { const n = this.o[k]; this.o[n] = n - -1; } }
const t = new T(); for (let i = 0; i < 4; i++) for (const k of Object.keys(t.o)) t.f(k); console.log(Object.keys(t.o).length);"#,
        // The leaf itself as the callback.
        r#"function f(p: any): any { switch (p) { case "a": return p + "_"; case "a_": return p + "b"; } return p + "_"; }
let x: any = "a"; for (let i = 0; i < 5; i++) x = [x].map(f)[0]; console.log(x);"#,
        // A conversion a leaf's `+` runs.
        r#"let s: any = "a"; const h: any = { toString(): any { return s + "_"; } };
function f(p: any): any { switch (p) { case "a": s = p; break; case "a_": s = p; break; default: s = p; } }
for (let i = 0; i < 5; i++) f("" + h); console.log(s);"#,
        // Number keys: each run computes the next index, enumerated as text.
        r#"const o: any = { 0: 1 };
function f(k: any): any { const n = o[k]; o[n] = n - -1; }
for (let i = 0; i < 4; i++) for (const k in o) f(k); console.log(Object.keys(o).length);"#,
        r#"const o: any = { 0: 1 };
function f(k: any): any { let n = o[k]; n++; o[n] = n; }
for (let i = 0; i < 4; i++) for (const k of Object.keys(o)) f(k); console.log(Object.keys(o).length);"#,
    ] {
        ends(s);
    }
}
