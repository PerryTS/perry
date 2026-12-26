//! Rule R-GATE-CALLEE: a call, inside an `if` arm whose test is per run,
//! through a name that holds the same functions in every run is a site of
//! its caller's run, as the call outside the arm is (ECMA-262 14.6.2,
//! 13.3.6.1 EvaluateCall, 10.2.1.1 PrepareForOrdinaryCall: an activation is
//! named by the call and the function object; the cells a closure reads are
//! named by the function object, `F.[[Environment]]`, 10.2.3).
//!
//! A called parameter, a sibling closure with captures and a rule result (a
//! field load) stay as they were. `PERRY_FACTS_SABOTAGE=gatecallee` turns the
//! rule off: the positive tests see the mix, the controls do not change.

use super::*;
use crate::model::WlOrder;
use std::collections::BTreeSet;

/// The three.js TSL helper shape (`nodeObject` / `ShaderNodeProxy`): gated
/// calls of module bindings that recurse through each other.
const SHAPE: &str = r#"
class NodeA { isNode = true; a = 1; }
class TexB { isNode = true; b = 2; }
class Const { isNode = true; v: any; constructor(v: any) { this.v = v; } }
const kind = (o: any) => (o && o.isNode === true ? 'node' : typeof o);
const wrap = function (o: any, alt: any = null): any {
  const t = kind(o);
  if (t === 'node') { return o; } else if (t === 'number') { return obj(mk(o, alt)); }
  return o;
};
const mk = (v: any, t: any) => new Const(v);
const obj = (v: any, alt: any = null): any => wrap(v, alt);
const Proxy0 = function (Cls: any, settings: any = null) {
  function assign(node: any) {
    if (settings !== null) { node = obj(Object.assign(node, settings)); } else { node = obj(node); }
    return node;
  }
  let min: any;
  function check(params: any[]) {
    if (min !== undefined && params.length < min) return params.concat([0]);
    return params;
  }
  const fn: any = (...params: any[]) => assign(new Cls(...check(params)));
  fn.setMin = (n: number) => { min = n; return fn; };
  return fn;
};
const proxy = (Cls: any, s: any = null) => new (Proxy0 as any)(Cls, s);
const mkA = proxy(NodeA).setMin(0);
const mkB = proxy(TexB, { tag: 1 });
function run(n: number) {
  const x = mkA();
  const y = mkB();
  const z = obj(n);
  return [x.a, y.b, z.v];
}
console.log(run(3).join(","));
"#;

/// Negative controls: every value named here is real and stays.
const CTL: &str = r#"
class NodeA { a = 1; }
class TexB { b = 2; }
function maker() {
  let last: any = null;
  const set = (v: any) => { last = v; };
  const put = (v: any, twice: boolean) => { if (twice) { set(v); set(v); } else { set(v); } };
  const get = () => last;
  return { put, get };
}
const m = maker();
m.put(new NodeA(), false);
m.put(new TexB(), true);
const n1 = m.get();
function later() {
  let cur: any = new NodeA();
  const rd = () => cur;
  const use = (go: boolean) => { if (go) return rd(); return null; };
  cur = new TexB();
  return use;
}
const n2 = later()(true);
class K {
  v: any;
  constructor(v: any) { this.v = v; }
  m() { const h = () => this.v; const g = (go: boolean) => { if (go) return h(); return null; }; return g; }
}
function pick(k: K) { return k.m()(true); }
const n3 = [pick(new K(new NodeA())), pick(new K(new TexB()))];
let seen: any = null;
const cb = (v: any) => { seen = v; return v; };
function fire(f: any, v: any, go: boolean) { if (go) return f(v); return null; }
fire(cb, new NodeA(), true);
fire(cb, new TexB(), true);
const n4 = seen;
console.log(n1.p1, n2.p2, n3[0].p3, n3[1].p5, n4.p4);
"#;

const AB: &str = "class NodeA { a = 1; }\nclass TexB { b = 2; }\n";

/// A module binding called inside an arm whose
/// test is a parameter.
const GATE: &str = r#"
const idc = (v: any) => ({ w: v });
function pickg(o: any, go: boolean) { if (go) { return idc(o); } return null; }
const g1 = pickg(new NodeA(), true);
const g2 = pickg(new TexB(), true);
console.log(g1.w.qa, g2.w.qb);
"#;

/// A gated call inside a presence arm (`x === undefined`) in a gated arm:
/// a gate copy of a gate copy.
const GATE2: &str = r#"
const idd = (v: any) => ({ w: v });
function pickh(o: any, go: boolean, x: any) {
  if (go) { if (x === undefined) { return idd(o); } }
  return null;
}
const h1 = pickh(new NodeA(), true, undefined);
const h2 = pickh(new TexB(), true, undefined);
console.log(h1.w.ha, h2.w.hb);
"#;

/// A function of the module that calls itself in a gated arm.
const REC1: &str = r#"
const ra = (n: number, v: any): any => { if (n > 0) { return ra(n - 1, v); } return { w: v }; };
const r1 = ra(3, new NodeA());
const r2 = ra(3, new TexB());
console.log(r1.w.ra, r2.w.rb);
"#;

/// Two functions of the module that call each other in gated arms.
const REC2: &str = r#"
const rc = (n: number, v: any): any => { if (n > 0) { return rd(n - 1, v); } return { w: v }; };
const rd = (n: number, v: any): any => { if (n > 0) { return rc(n - 1, v); } return { w: v }; };
const r1 = rc(3, new NodeA());
const r2 = rc(4, new TexB());
console.log(r1.w.rc, r2.w.rd);
"#;

/// Closures over a cell of their maker, called through module bindings in a
/// gated arm. With `fnbirth` off they are tokens without a context: every run
/// of `setc` writes, and every run of `getc` reads, the shared cell.
const NOCTX: &str = r#"
function mkc() { let cur: any = null; return { setc: (v: any) => { cur = v; }, getc: () => cur }; }
const c1 = mkc();
const setc = c1.setc;
const getc = c1.getc;
function put(v: any, go: boolean) { if (go) { setc(v); } }
function take(go: boolean) { if (go) { return getc(); } return null; }
put(new NodeA(), true);
put(new TexB(), true);
console.log(take(true).ca);
"#;

/// A called parameter behind a local and a gate: class P, not this rule's.
const PARAM: &str = r#"
function fire2(cb: any, v: any, p: boolean) { let f = cb; if (p) return f(v); return null; }
const id1 = (v: any) => v;
const r1 = fire2(id1, new NodeA(), true);
const r2 = fire2(id1, new TexB(), true);
console.log(r1.q1, r2.q2);
"#;

fn pf(src: &str, sabotage: Option<&str>, order: WlOrder) -> ProgramFacts {
    facts_with(
        src,
        FactsConfig {
            sabotage: sabotage.map(|s| s.to_string()),
            wl_order: Some(order),
            ..FactsConfig::default()
        },
    )
}

/// The classes the receivers of every read of `key` are instances of (`TOP`
/// for an unknown receiver; primitives left out).
fn classes(pf: &ProgramFacts, key: &str) -> BTreeSet<String> {
    let v: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert!(!v.is_empty(), "site {key} in\n{}", pf.dump_text());
    let mut out = BTreeSet::new();
    for s in v {
        if s.top {
            out.insert("TOP".to_string());
        }
        for r in s.receivers.iter().filter(|r| !r.starts_with("primitive:")) {
            out.insert(r.rsplit(':').next().unwrap_or(r).to_string());
        }
    }
    out
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

/// The solved model of `src`, set up by `set`.
fn model(
    src: &str,
    fallback: bool,
    order: WlOrder,
    set: impl FnOnce(&mut crate::model::Model),
) -> crate::model::Model {
    let src = &format!("export {{}};\n{src}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g =
        crate::r#gen::Gen::new_observed(vec![("t.ts", &*hir)], false, false, false, fallback);
    g.m.max_work = 50_000_000;
    g.m.wl_order = order;
    set(&mut g.m);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// The runs of the function bound to `name`.
fn runs(m: &crate::model::Model, name: &str) -> usize {
    m.sum
        .insts
        .iter()
        .filter(|i| {
            let f = &m.funcs[i.f as usize].name;
            let f = f.rsplit(':').next().unwrap_or(f);
            f.split('#').next() == Some(name)
        })
        .count()
}

fn site_tmpls(m: &crate::model::Model) -> Vec<u32> {
    let mut v: Vec<u32> = m.sum.site_tmpls.iter().copied().collect();
    v.sort_unstable();
    v
}

/// SHAPE: `x` is a NodeA, `y` a TexB, `z` a Const; `obj` runs once per call
/// (the recursion `obj -> wrap -> obj` folds). Without the rule they mix.
/// `kind` has two runs at its call in `wrap`, one per proxy closure whose
/// call reaches it (SHARED-SITE-FN), beside the run of `wrap`'s site call.
#[test]
fn the_helper_shape_keeps_each_result_apart() {
    let p = pf(SHAPE, None, WlOrder::Fifo);
    assert_eq!(classes(&p, "a"), set(&["NodeA"]));
    assert_eq!(classes(&p, "b"), set(&["TexB"]));
    assert_eq!(classes(&p, "v"), set(&["Const"]));
    let p = pf(SHAPE, Some("gatecallee"), WlOrder::Fifo);
    assert_eq!(classes(&p, "a"), set(&["Const", "NodeA", "TexB"]));
    let on = model(SHAPE, false, WlOrder::Fifo, |_| {});
    let off = model(SHAPE, false, WlOrder::Fifo, |m| m.gate_callee_off = true);
    for (f, n_on, n_off) in [("obj", 3, 1), ("kind", 3, 1), ("mk", 1, 1), ("wrap", 1, 1)] {
        assert_eq!((runs(&on, f), runs(&off, f)), (n_on, n_off), "runs of {f}");
    }
}

/// One gate, and a presence gate inside it: each call has its own run, and
/// one shared run without the rule.
#[test]
fn a_gated_call_of_a_module_binding_runs_per_site() {
    for (src, f, ka, kb) in [(GATE, "idc", "qa", "qb"), (GATE2, "idd", "ha", "hb")] {
        let src = format!("{AB}{src}");
        let p = pf(&src, None, WlOrder::Fifo);
        assert_eq!(classes(&p, ka), set(&["NodeA"]), "{ka}");
        assert_eq!(classes(&p, kb), set(&["TexB"]), "{kb}");
        let p = pf(&src, Some("gatecallee"), WlOrder::Fifo);
        assert_eq!(classes(&p, ka), set(&["NodeA", "TexB"]), "{ka} off");
        assert_eq!(classes(&p, kb), set(&["NodeA", "TexB"]), "{kb} off");
        let on = model(&src, false, WlOrder::Fifo, |_| {});
        let off = model(&src, false, WlOrder::Fifo, |m| m.gate_callee_off = true);
        assert_eq!((runs(&on, f), runs(&off, f)), (2, 1), "runs of {f}");
        assert_eq!((site_tmpls(&on).len(), site_tmpls(&off).len()), (1, 0));
    }
}

/// A callee the work bound widened keeps its one shared run (`bind.rs`:
/// every key not named by program text falls to the function's own run).
#[test]
fn a_widened_callee_keeps_one_run() {
    let src = format!("{AB}{GATE}");
    let m = model(&src, true, WlOrder::Fifo, |_| {});
    assert_eq!(site_tmpls(&m).len(), 1);
    assert_eq!(runs(&m, "idc"), 1);
}

/// Recursion through a gated name: one run per call from outside, however
/// deep, and the results of the two calls stay apart.
#[test]
fn gated_recursion_folds() {
    for (src, ka, kb, fns) in [
        (REC1, "ra", "rb", &["ra"][..]),
        (REC2, "rc", "rd", &["rc", "rd"][..]),
    ] {
        let src = format!("{AB}{src}");
        let p = pf(&src, None, WlOrder::Fifo);
        assert_eq!(classes(&p, ka), set(&["NodeA"]), "{ka}");
        assert_eq!(classes(&p, kb), set(&["TexB"]), "{kb}");
        let m = model(&src, false, WlOrder::Fifo, |_| {});
        for f in fns {
            assert_eq!(runs(&m, f), 2, "runs of {f}");
        }
    }
}

/// A closure token without a context, run per call: every run writes the one
/// shared cell, so the read sees what both calls wrote.
#[test]
fn a_token_without_a_context_writes_the_shared_cell() {
    let src = format!("{AB}{NOCTX}");
    for sab in [None, Some("fnbirth"), Some("gatecallee")] {
        let p = pf(&src, sab, WlOrder::Fifo);
        assert_eq!(classes(&p, "ca"), set(&["NodeA", "TexB"]), "{sab:?}");
    }
    let m = model(&src, false, WlOrder::Fifo, |m| m.fnbirth_off = true);
    assert_eq!(runs(&m, "setc"), 2);
    for i in m.sum.insts.iter() {
        if m.funcs[i.f as usize].name.contains(":setc#") {
            let k = &m.toks[i.tok as usize];
            assert!(
                matches!(k, crate::model::TokKind::Func(_, c) if *c == crate::model::NO_CTX),
                "a context: {k:?}"
            );
        }
    }
}

/// N1-N4: a write to a capture from two sites, a capture written after the
/// closure was made, the maker's lexical `this`, a called parameter: every
/// value that flows in the program is seen, with the rule and without it.
#[test]
fn the_controls_keep_their_values() {
    for sab in [None, Some("gatecallee")] {
        let p = pf(CTL, sab, WlOrder::Fifo);
        for (key, want) in [
            ("p1", &["NodeA", "TexB"][..]),
            ("p2", &["NodeA", "TexB"][..]),
            ("p3", &["NodeA"][..]),
            ("p5", &["TexB"][..]),
            ("p4", &["NodeA", "TexB"][..]),
        ] {
            let c = classes(&p, key);
            assert!(
                c.contains("TOP") || set(want).is_subset(&c),
                "{sab:?} {key}: {c:?}"
            );
        }
    }
    // `set(v)` twice in one arm and once in the other: a run per call.
    let on = model(CTL, false, WlOrder::Fifo, |_| {});
    let off = model(CTL, false, WlOrder::Fifo, |m| m.gate_callee_off = true);
    assert_eq!((runs(&on, "set"), runs(&off, "set")), (3, 1));
}

/// A called parameter behind a local and a gate is no holder of this rule:
/// the site templates are the ones without it, and the mix stays.
#[test]
fn a_called_parameter_stays_keyed_by_value() {
    let src = format!("{AB}{PARAM}");
    let on = model(&src, false, WlOrder::Fifo, |_| {});
    let off = model(&src, false, WlOrder::Fifo, |m| m.gate_callee_off = true);
    assert_eq!(site_tmpls(&on), site_tmpls(&off));
    assert_eq!(on.sum.insts.len(), off.sum.insts.len());
}

/// The admission is decided before the first binding, from the slices: the
/// site templates and the facts do not depend on the worklist order.
#[test]
fn the_site_templates_do_not_depend_on_the_worklist_order() {
    let gate = format!("{AB}{GATE}");
    let rec2 = format!("{AB}{REC2}");
    for src in [SHAPE, CTL, &gate, &rec2] {
        let first =
            super::order_independence::order_free(&pf(src, None, WlOrder::Fifo).dump_text());
        let tm = site_tmpls(&model(src, false, WlOrder::Fifo, |_| {}));
        assert!(first.lines().any(|l| l.starts_with("S ")), "no sites");
        for order in [
            WlOrder::Lifo,
            WlOrder::Shuffle(1),
            WlOrder::Shuffle(2),
            WlOrder::Shuffle(3),
        ] {
            let d = super::order_independence::order_free(&pf(src, None, order).dump_text());
            assert!(first == d, "FIFO and {order:?} differ");
            assert_eq!(tm, site_tmpls(&model(src, false, order, |_| {})));
        }
    }
}
