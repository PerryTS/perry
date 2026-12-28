//! Rule SHARED-SITE-FN: the run a shared run's plain call takes
//! (SHARED-SITE-RUN, kind 9) is keyed by the call's template and by the
//! function value that keys the caller's run. Two closures of one function
//! text are two runs (one per function value), and both call a helper at
//! one template: keyed by the template alone the helper ran once for both,
//! so a helper that returns its argument returned to each closure what
//! every closure passed (three.js `ShaderNodeProxy`: `assignNode` ->
//! `nodeObject`; the result of `stack(..)` held every node any proxy made,
//! and `currentStack.assign` called itself on all of them).

use super::*;

/// The three.js shape, 60 lines: `nodeProxy(C)` makes a closure that makes
/// a `C` and passes it through `assignNode`, a nested function of the maker.
/// `ASSIGN` is `assignNode`'s body, `MAKE` the closure's call.
const PROXIES: &str = r#"
let currentStack: any = null;
const setCurrentStack = (s: any) => { currentStack = s; };
const getCurrentStack = () => currentStack;
let _id = 0;
class Node {
  nodeType: any; id: number;
  constructor(nodeType: any = null) { this.nodeType = nodeType; this.id = _id++; }
}
class ConstNode extends Node { value: any; isConstNode: boolean; constructor(v: any) { super("c"); this.value = v; this.isConstNode = true; } }
class AssignNode extends Node { t: any; s: any; constructor(t: any, s: any) { super(); this.t = t; this.s = s; } }
const nodeElement = (...params: any[]) => new AssignNode(params[0], params[1]);
class StackNode extends Node {
  nodes: any[]; parent: any; isStackNode: boolean;
  constructor(parent: any = null) { super("void"); this.nodes = []; this.parent = parent; this.isStackNode = true; }
  addToStack(n: any) { this.nodes.push(n); return this; }
}
(Node.prototype as any).assign = function (this: any, ...params: any[]) {
  if (this.isStackNode !== true) {
    if (currentStack !== null) {
      currentStack.assign(this, ...params);
    }
    return this;
  } else {
    return this.addToStack(nodeElement(...params));
  }
};
const ShaderNodeObject = function (obj: any) {
  const type = typeof obj;
  if (type === "number" || type === "string") return new ConstNode(obj);
  return obj;
};
const nodeObject = (val: any) => ShaderNodeObject(val);
const ShaderNodeArray: any = function (array: any) {
  const len = array.length;
  for (let i = 0; i < len; i++) { array[i] = nodeObject(array[i]); }
  return array;
};
const nodeArray = (val: any) => new ShaderNodeArray(val);
const ShaderNodeProxy: any = function (NodeClass: any) {
  function assignNode(node: any) { ASSIGN }
  function verifyParamsLimit(params: any) { return params; }
  const fn = (...params: any[]) => { return MAKE(new NodeClass(...nodeArray(verifyParamsLimit(params)))); };
  return fn;
};
const nodeProxy = (NodeClass: any) => new ShaderNodeProxy(NodeClass);
const stack = nodeProxy(StackNode);
const float = nodeProxy(ConstNode);
class Builder {
  stack: any; stacks: any[];
  constructor() { this.stack = null; this.stacks = []; }
  addStack() { this.stack = stack(this.stack); const previousStack = getCurrentStack(); this.stacks.push(previousStack); setCurrentStack(this.stack); return this.stack; }
  removeStack() { const lastStack = this.stack; this.stack = lastStack.parent; setCurrentStack(this.stacks.pop()); return lastStack; }
}
const b = new Builder(); b.addStack();
const a: any = float(1); const c: any = float("x");
a.assign(c);
const s = b.removeStack();
console.log(s.nodes.length);
"#;

/// The receivers of the two `.assign` calls of `PROXIES`: of
/// `currentStack.assign(this, ..)`, then of `a.assign(c)`.
fn assign_receivers(assign: &str, make: &str) -> [Vec<String>; 2] {
    let src = PROXIES.replace("ASSIGN", assign).replace("MAKE", make);
    let pf = facts(&src);
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    let mut calls: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "assign" && s.is_call)
        .collect();
    assert_eq!(calls.len(), 2, "{}", pf.dump_text());
    calls.sort_by_key(|s| s.byte_offset);
    [calls[0].receivers.clone(), calls[1].receivers.clone()]
}

fn holds(recv: &[String], class: &str) -> bool {
    recv.iter().any(|r| r.ends_with(&format!(":{class}")))
}

/// The stack proxy's result is a StackNode and the float proxy's a
/// ConstNode: `currentStack.assign` never runs on a ConstNode.
fn split(assign: &str, make: &str) {
    let [stack, a] = assign_receivers(assign, make);
    assert!(
        holds(&stack, "StackNode") && !holds(&stack, "ConstNode"),
        "currentStack.assign: {stack:?}"
    );
    assert!(
        holds(&a, "ConstNode") && !holds(&a, "StackNode"),
        "a.assign: {a:?}"
    );
}

/// `assignNode` runs once per proxy closure (one run per function value);
/// its call of `nodeObject`, and `nodeObject`'s of `ShaderNodeObject`, run
/// once per proxy too.
#[test]
fn a_helper_two_closures_call_at_one_site_runs_per_closure() {
    split("return nodeObject(node);", "assignNode");
}

/// Controls: the closure calls the helper itself (a nested site of its own
/// run), and the nested function returns its argument without a helper.
#[test]
fn the_same_shape_without_the_shared_site_is_split_too() {
    split("return nodeObject(node);", "nodeObject");
    split("return node;", "assignNode");
}

/// Two makers of one text, each closure passing what it makes through
/// `WRAP` (the body of a nested function of the maker, which the closure
/// calls): `x` is the first maker's object and `y` the second's.
const MAKERS: &str = r#"
class A { a: number = 1; }
class B { b: number = 2; }
const box: any = { f: null };
function id3(x: any): any { return x; }
function id2(x: any): any { return id3(x); }
function id1(x: any): any { return id2(x); }
function walk(n: any, d: number): any { return d > 0 ? walk(n, d - 1) : id1(n); }
function maker(C: any): any {
  let last: any = null;
  function wrap(n: any): any { WRAP }
  const f: any = (v: any) => wrap(new C(v));
  f.last = () => last;
  return f;
}
const mkA = maker(A);
const mkB = maker(B);
const x: any = mkA(1);
const y: any = mkB(2);
const la: any = mkA.last();
const lb: any = mkB.last();
console.log(x.a, y.b, la?.a, lb?.b);
"#;

/// The receivers of the reads `.a` and `.b` of `MAKERS`, in text order
/// (`x.a`, `y.b`, `la?.a`, `lb?.b`).
fn maker_reads(wrap: &str) -> Vec<Vec<String>> {
    let pf = facts(&MAKERS.replace("WRAP", wrap));
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    let mut reads: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| (s.key == "a" || s.key == "b") && !s.is_call)
        .collect();
    reads.sort_by_key(|s| s.byte_offset);
    assert_eq!(reads.len(), 4, "{}", pf.dump_text());
    reads.iter().map(|s| s.receivers.clone()).collect()
}

/// `x.a` reads an `A` alone and `y.b` a `B` alone.
fn makers_split(wrap: &str) {
    let r = maker_reads(wrap);
    assert!(
        holds(&r[0], "A") && !holds(&r[0], "B"),
        "{wrap}: x.a {:?}",
        r[0]
    );
    assert!(
        holds(&r[1], "B") && !holds(&r[1], "A"),
        "{wrap}: y.b {:?}",
        r[1]
    );
}

/// The function value is handed down unchanged through a chain of shared
/// runs: `wrap` -> `id1` -> `id2` -> `id3`, three kind-9 runs per closure.
#[test]
fn the_function_value_is_handed_down_a_chain_of_helpers() {
    makers_split("return id1(n);");
}

/// A helper that calls itself below a shared run: the recursion's runs
/// carry the same function value, so it folds per closure.
#[test]
fn a_recursion_below_a_shared_run_folds_per_closure() {
    makers_split("return walk(n, 3);");
}

/// R-ENV-RUN: the captured variable the nested function stores the helper's
/// result into is the maker call's own: `mkA.last()` is an `A` alone.
#[test]
fn a_store_into_a_captured_variable_stays_per_maker_call() {
    let r = maker_reads("last = id1(n); return last;");
    assert!(holds(&r[2], "A") && !holds(&r[2], "B"), "la.a {:?}", r[2]);
    assert!(holds(&r[3], "B") && !holds(&r[3], "A"), "lb.b {:?}", r[3]);
}

/// A callee reached through `call`, `apply` or a bound function is a call
/// the solver made, not a copy of a template: it runs the callee's shared
/// run as before, which holds every closure's argument (sound, not split).
#[test]
fn a_helper_reached_by_call_apply_or_bind_holds_every_argument() {
    for wrap in [
        "return id1.call(null, n);",
        "return id1.apply(null, [n]);",
        "const g = id1.bind(null); return g(n);",
    ] {
        let r = maker_reads(wrap);
        assert!(holds(&r[0], "A"), "{wrap}: x.a {:?}", r[0]);
        assert!(holds(&r[1], "B"), "{wrap}: y.b {:?}", r[1]);
    }
}

/// An async or generator helper: the Promise and the generator object are
/// born in the helper's run, and the runs of one site share one lexical
/// context, so one object stands for both closures' results; what the
/// Promise or the generator hands on holds every argument, or is unknown.
#[test]
fn an_async_or_generator_helper_holds_every_argument() {
    let src = r#"
class A { a: number = 1; }
class B { b: number = 2; }
async function aid(x: any): Promise<any> { return x; }
function* gid(x: any): any { yield x; }
function maker(C: any): any {
  function wrap(n: any): any { return [aid(n), gid(n)]; }
  return (v: any) => wrap(new C(v));
}
const mkA = maker(A);
const mkB = maker(B);
const pa: any = mkA(1);
const pb: any = mkB(2);
pa[0].then((x: any) => console.log(x.a));
pb[0].then((y: any) => console.log(y.b));
for (const x of pa[1]) console.log((x as any).a);
for (const y of pb[1]) console.log((y as any).b);
"#;
    let pf = facts(src);
    assert!(!pf.stats.aborted, "{}", pf.dump_text());
    for (key, class) in [("a", "A"), ("b", "B")] {
        let reads: Vec<_> = pf
            .sites
            .iter()
            .filter(|s| s.key == key && !s.is_call)
            .collect();
        assert_eq!(reads.len(), 2, "{}", pf.dump_text());
        for s in reads {
            assert!(
                holds(&s.receivers, class) || s.top,
                ".{key}@{}: {:?}",
                s.byte_offset,
                s.receivers
            );
        }
    }
}

/// The solved model of `src`.
fn solved(src: &str) -> crate::model::Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(super::foreign_code(
        perry_hir::lower_module(ast, "t", "t.ts").unwrap(),
    )));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.past_work_bound(), "the solve ends inside its bound");
    g.m
}

/// The closure tokens of the function named `name` (those made in a
/// context: the function's own token outside one is not counted), and its kind-9 runs
/// as (template site, handed-down function value).
fn tokens_and_shared_runs(
    m: &crate::model::Model,
    name: &str,
) -> (usize, Vec<(u32, Option<crate::model::Tok>)>) {
    let f = m
        .funcs
        .iter()
        .position(|f| {
            f.name
                .rsplit(':')
                .next()
                .is_some_and(|n| n.split('#').next() == Some(name))
        })
        .unwrap_or_else(|| {
            panic!(
                "function {name} in {:?}",
                m.funcs.iter().map(|f| &f.name).collect::<Vec<_>>()
            )
        }) as crate::model::FnIdx;
    let toks = m
        .toks
        .iter()
        .filter(|t| matches!(t, crate::model::TokKind::Func(g, c) if *g == f && *c != crate::model::NO_CTX))
        .count();
    let mut runs: Vec<_> = m
        .sum
        .inst_key
        .keys()
        .filter(|k| k.0 == 9 && m.tok_fn(k.2) == f)
        .map(|k| m.sum.shared_ctx[k.1 as usize])
        .collect();
    runs.sort();
    (toks, runs)
}

/// Finiteness, maker of makers: every run of `again` makes a new `again`
/// and a new arrow function through `make` (whose body its summary holds),
/// and the arrow calls `again` at one template. The handed-down value (the
/// arrow's) keys the run and nothing else: the run's lexical context is its
/// template, so every kind-9 run of `again` makes the SAME closures. Two
/// tokens (the program site's and the template's), two kind-9 runs (one per
/// arrow), and the solve ends. Were the value part of the lexical context,
/// each run would make a new arrow token, which keys a new run.
#[test]
fn a_closure_made_below_a_shared_run_is_one_token_per_site() {
    let m = solved(
        r#"
const box: any = { f: null, n: 0 };
function make(k: any): void {
  function again(): void { box.n++; make(again); }
  box.f = () => again();
}
make(null);
for (let i = 0; i < 4; i++) box.f();
console.log(box.n);
"#,
    );
    let (again, runs) = tokens_and_shared_runs(&m, "again");
    assert_eq!(again, 2, "again tokens");
    assert_eq!(runs.len(), 2, "kind-9 runs of again: {runs:?}");
    assert!(
        runs.iter().all(|r| r.0 == runs[0].0 && r.1.is_some()),
        "{runs:?}"
    );
}

/// Finiteness, a function that returns a closure of itself through a
/// helper: `mk` is a closure maker (one run per text site, rule C), so the
/// closures below the helper are the text site's: no run is keyed by a
/// closure of its own making.
#[test]
fn a_maker_of_makers_through_a_helper_folds_at_the_text_site() {
    let m = solved(
        r#"
function help(f: any): any { return f(); }
function mk(): any {
  function inner(): any { return help(mk); }
  return () => inner();
}
let w: any = mk();
for (let i = 0; i < 4; i++) w = w();
console.log(typeof w);
"#,
    );
    let (inner, _) = tokens_and_shared_runs(&m, "inner");
    let (_, help) = tokens_and_shared_runs(&m, "help");
    assert!(inner <= 2, "inner tokens: {inner}");
    assert!(help.len() <= inner, "kind-9 runs of help: {help:?}");
}

/// Finiteness, recursion: the runs of a helper that calls itself below a
/// shared run are (its templates) x (the closures that reach it): the
/// recursive call hands the same value on.
#[test]
fn a_recursive_helper_has_one_run_per_site_and_closure() {
    let m = solved(&MAKERS.replace("WRAP", "return walk(n, 3);"));
    let (wrap, _) = tokens_and_shared_runs(&m, "wrap");
    let (_, walk) = tokens_and_shared_runs(&m, "walk");
    assert_eq!(wrap, 2, "wrap tokens");
    assert!(!walk.is_empty(), "walk runs below the shared runs of wrap");
    let sites: std::collections::HashSet<u32> = walk.iter().map(|r| r.0).collect();
    assert_eq!(
        walk.len(),
        sites.len() * wrap,
        "kind-9 runs of walk: {walk:?}"
    );
    assert!(walk.iter().all(|r| r.1.is_some()), "{walk:?}");
}
