//! Rule R-ARGS-FN: the rest array or `arguments` object of a run is born
//! per (template, the run's birth context, the run's function value).
//! FunctionDeclarationInstantiation creates it anew in each call from that
//! call's argumentsList (ECMA-262 10.2.11 steps 22 / 26, 10.4.4.6 step 6,
//! 10.4.4.7 step 17, 8.6.3), so two calls of different function objects
//! never share it: the closures a maker returns, called on one receiver,
//! each read their own arguments. R-ARGS-RUN gave this to the run nothing
//! keys; a run keyed by a receiver layout, a call site or a value shared
//! one token among every closure of the function.
//! `PERRY_FACTS_SABOTAGE=argsfn` (`argsfn_off`) restores the shared token:
//! the two-closure tests go red.

use super::*;

fn facts(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    crate::compute(&[(path, &hir)], &cfg)
}

/// The object receivers of the `k` read on the line marked `// <tag>`,
/// sorted; `TOP` beside them when the site is not closed. The `undefined`
/// arm is left out: a spread rest array has no known length, so every
/// position it fills may be absent (not this rule's subject).
fn recv(pf: &ProgramFacts, src: &str, tag: &str) -> Vec<String> {
    let m = src.find(&format!("// {tag}\n")).expect("marker");
    let start = src[..m].rfind('\n').map_or(0, |i| i + 1) as u32;
    let s: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == "k" && (start..m as u32).contains(&s.byte_offset))
        .collect();
    assert!(
        !s.is_empty(),
        "no `k` read on the line of {tag}\n{}",
        pf.dump_text()
    );
    let mut v: Vec<String> = (s.iter())
        .flat_map(|s| s.receivers.iter())
        .filter(|r| !r.starts_with("primitive:undefined"))
        .map(|r| r.trim_start_matches("t.ts:").to_string())
        .collect();
    if s.iter().any(|s| s.top) {
        v.push("TOP".to_string());
    }
    v.sort();
    v.dedup();
    v
}

/// An ES module (`export {}`): strict code, so `arguments` is the unmapped
/// object of 10.4.4.6.
const HEAD: &str = "export {};
class Nd { n = 0; kept: any; }
class A { k = 1; } class B { k = 2; } class C { k = 3; } class W { k = 4; }
class HA { v: any; constructor(s: any, v: any) { this.v = v; } }
class HB { v: any; constructor(s: any, v: any) { this.v = v; } }
class HC { v: any; constructor(s: any, v: any) { this.v = v; } }
const ha = (s: any, v: any) => new HA(s, v);
const hb = (s: any, v: any) => new HB(s, v);
const hc = (s: any, v: any) => new HC(s, v);
function mk(el: any): any { return function (this: any, ...p: any[]): any { return el(this, ...p); }; }
";

fn run(body: &str, sabotage: Option<&str>) -> (ProgramFacts, String) {
    let src = format!("{HEAD}{body}");
    (facts(&src, sabotage), src)
}

const TWO: &str = "(Nd.prototype as any).one = mk(ha);
(Nd.prototype as any).two = mk(hb);
const c: any = new Nd();
const x = c.one(new A());
const y = c.two(new B());
console.log(x.v.k); // xa
console.log(y.v.k); // yb
";

/// Two closures of one maker, called on the same receiver: each run's rest
/// array holds its own call's arguments.
#[test]
fn two_closures_on_one_receiver_keep_their_own_rest_arrays() {
    let (pf, src) = run(TWO, None);
    assert_eq!(recv(&pf, &src, "xa"), ["A"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["B"], "{}", pf.dump_text());
}

/// Negative control: with the rule off the closures share one rest array.
#[test]
fn sabotage_argsfn_joins_the_rest_arrays_of_two_closures() {
    let (pf, src) = run(TWO, Some("argsfn"));
    assert_eq!(recv(&pf, &src, "xa"), ["A", "B"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["A", "B"], "{}", pf.dump_text());
}

/// One closure leaks its rest array into a field of the receiver. A read
/// through the field sees that closure's arguments only, and a store
/// through the field reaches the closure that made the array (its spread
/// reads the stored value), never the other closure.
#[test]
fn a_leaked_rest_array_stays_its_closures() {
    let (pf, src) = run(
        "function mkLeak(el: any): any { return function (this: any, ...p: any[]): any { this.kept = p; return el(this, ...p); }; }
(Nd.prototype as any).one = mkLeak(ha);
(Nd.prototype as any).two = mk(hb);
const c: any = new Nd();
const x = c.one(new A());
const y = c.two(new B());
console.log(c.kept[0].k); // kept
c.kept[0] = new W();
console.log(x.v.k); // xa
console.log(y.v.k); // yb
",
        None,
    );
    assert_eq!(recv(&pf, &src, "kept"), ["A", "W"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "xa"), ["A", "W"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["B"], "{}", pf.dump_text());
}

/// The same closure called twice on one receiver: one function value, one
/// run, its calls joined as before.
#[test]
fn one_closure_called_twice_joins_its_calls() {
    let (pf, src) = run(
        "(Nd.prototype as any).one = mk(ha);
const c: any = new Nd();
const x = c.one(new A());
const y = c.one(new B());
console.log(x.v.k); // xa
console.log(y.v.k); // yb
",
        None,
    );
    assert_eq!(recv(&pf, &src, "xa"), ["A", "B"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["A", "B"], "{}", pf.dump_text());
}

/// The `arguments` form.
#[test]
fn two_closures_on_one_receiver_keep_their_own_arguments_objects() {
    let (pf, src) = run(
        "function mkArgs(el: any): any { return function (this: any): any { return el(this, arguments[0]); }; }
(Nd.prototype as any).one = mkArgs(ha);
(Nd.prototype as any).two = mkArgs(hb);
const c: any = new Nd();
const x = c.one(new A());
const y = c.two(new B());
console.log(x.v.k); // xa
console.log(y.v.k); // yb
",
        None,
    );
    assert_eq!(recv(&pf, &src, "xa"), ["A"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["B"], "{}", pf.dump_text());
}

/// A closure that calls itself: the levels of one function value share its
/// rest array (one run), the other closure's stays apart.
#[test]
fn recursion_of_one_function_value_stays_in_its_rest_array() {
    let (pf, src) = run(
        "function mkRec(el: any): any { const f: any = function (this: any, ...p: any[]): any { if (p.length > 1) return f.call(this, p[1]); return el(this, ...p); }; return f; }
(Nd.prototype as any).one = mkRec(ha);
(Nd.prototype as any).two = mkRec(hb);
const c: any = new Nd();
const x = c.one(new A(), new C());
const y = c.two(new B());
console.log(x.v.k); // xa
console.log(y.v.k); // yb
",
        None,
    );
    assert_eq!(recv(&pf, &src, "xa"), ["A", "C"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["B"], "{}", pf.dump_text());
}

/// A closure that calls itself with its own rest array as receiver: the
/// array is born in the run's birth context whatever the level, so the
/// contexts end (the solve does) and the other closure's stays apart.
#[test]
fn a_rest_array_as_the_receiver_of_its_own_function_folds() {
    let (pf, src) = run(
        "function mkSelf(el: any): any { const f: any = function (this: any, ...p: any[]): any { if (p.length > 1) return f.call(p, p[1]); return el(this, ...p); }; return f; }
(Nd.prototype as any).one = mkSelf(ha);
(Nd.prototype as any).two = mkSelf(hb);
const c: any = new Nd();
const x = c.one(new A(), new C());
const y = c.two(new B());
console.log(x.v.k); // xa
console.log(y.v.k); // yb
",
        None,
    );
    assert_eq!(recv(&pf, &src, "xa"), ["A", "C"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["B"], "{}", pf.dump_text());
}

/// Bound functions: the target's call makes the array (10.4.1.1 calls the
/// target with the bound `this`).
#[test]
fn bound_closures_keep_their_own_rest_arrays() {
    let (pf, src) = run(
        "const c: any = new Nd();
const one = mk(ha).bind(c);
const two = mk(hb).bind(c);
const x = one(new A());
const y = two(new B());
console.log(x.v.k); // xa
console.log(y.v.k); // yb
",
        None,
    );
    assert_eq!(recv(&pf, &src, "xa"), ["A"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["B"], "{}", pf.dump_text());
}

/// `call`, `apply` and `Reflect.apply` with one receiver.
#[test]
fn call_apply_and_reflect_apply_keep_their_own_rest_arrays() {
    let (pf, src) = run(
        "const c: any = new Nd();
const one = mk(ha), two = mk(hb), three = mk(hc);
const x = one.call(c, new A());
const y = two.apply(c, [new B()]);
const z = Reflect.apply(three, c, [new C()]);
console.log(x.v.k); // xa
console.log(y.v.k); // yb
console.log(z.v.k); // zc
",
        None,
    );
    assert_eq!(recv(&pf, &src, "xa"), ["A"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "yb"), ["B"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "zc"), ["C"], "{}", pf.dump_text());
}

/// A class method with a rest parameter that two classes inherit: one
/// function value, a run per receiver layout, as before.
#[test]
fn an_inherited_rest_method_is_per_receiver() {
    let (pf, src) = run(
        "class Base { held: any; m(...p: any[]): any { this.held = p; return this; } }
class P extends Base {} class Q extends Base {}
const p: any = new P(), q: any = new Q();
p.m(new A());
q.m(new B());
console.log(p.held[0].k); // pa
console.log(q.held[0].k); // qb
",
        None,
    );
    assert_eq!(recv(&pf, &src, "pa"), ["A"], "{}", pf.dump_text());
    assert_eq!(recv(&pf, &src, "qb"), ["B"], "{}", pf.dump_text());
}
