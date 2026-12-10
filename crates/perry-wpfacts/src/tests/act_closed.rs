//! R-ACT-CLOSED: the analysis after the activation pass counts every
//! transfer that reaches a body the pass classified and left inactive
//! (`ProgramFacts::activation_missed`). Any such transfer means the set is
//! not closed: the body reach is incomplete, no body is called inactive and
//! the solve claims no fact (it solved without what the missed body does).
//!
//! R-FB-WALK-SUM: the finite fallback's activation pass summarizes only the
//! bodies generation walked. A summary of a body not walked yet is an empty
//! snapshot: its `this` and parameters are observation nodes that apply no
//! rule, so the `super(...)` of a derived constructor (and a call on `this`
//! or a parameter) attached by the later walk ran in no run, and the pass
//! left the parent constructor inactive. The lexical ancestors of such a
//! body are not summarized either: the late walk records the closure's
//! captures of their variables only then. R-FB-SEED: the fallback pass starts
//! from the stopped precise pass's set (walked before the summaries, so
//! those bodies keep theirs).
//!
//! R-ACT-CLOSE-ITER: a final solve over the fixed set that misses bodies
//! solves again with them active, until it misses none (each round adds a
//! classified key not yet active: finitely many rounds). A precise solve past
//! its bound is not repeated: the D2 fallback replaces it, which generates
//! every body (inactive ones inert until they run) and so cannot miss.

use super::*;

/// Facts of `src` solved past a work bound of 1 (the finite fallback).
fn fallback(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    fallback_at(src, sabotage, 1)
}

/// Facts of `src` solved past a work bound of `max_work`.
fn fallback_at(src: &str, sabotage: Option<&str>, max_work: u64) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(max_work),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    two_pass(&hir, &cfg)
}

/// The compile's two passes: the activation pass, then the facts solve
/// over the set it fixed (the final solve that can miss a body).
fn two_pass(hir: &perry_hir::Module, cfg: &FactsConfig) -> ProgramFacts {
    let list = [("t.ts".to_string(), hir)];
    let given = crate::activation(&list, cfg);
    crate::compute_with(&list, cfg, Some(given))
}

/// The HIR ids of the bodies `name` (`f`, `C::constructor`, `C::m`) of `src`.
fn body_ids(src: &str, name: &str) -> Vec<u32> {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    match name.split_once("::") {
        None => hir
            .functions
            .iter()
            .filter(|f| f.name == name)
            .map(|f| f.id)
            .collect(),
        Some((c, m)) => hir
            .classes
            .iter()
            .filter(|k| k.name == c)
            .flat_map(|k| {
                if m == "constructor" {
                    k.constructor.iter().map(|f| f.id).collect::<Vec<_>>()
                } else {
                    k.methods
                        .iter()
                        .filter(|f| f.name == m)
                        .map(|f| f.id)
                        .collect()
                }
            })
            .collect(),
    }
}

/// Whether the activation pass classified the body `name` of `src` and
/// the reach calls it inactive (matched by HIR id).
fn inactive(pf: &ProgramFacts, src: &str, name: &str) -> bool {
    let ids = body_ids(src, name);
    let seen: Vec<_> = pf
        .body_reach
        .seen
        .iter()
        .filter(|(_, id, n)| n.is_empty() && ids.contains(id))
        .collect();
    assert!(
        !seen.is_empty(),
        "{name} classified: {:?}",
        pf.body_reach.seen
    );
    seen.iter().any(|id| pf.body_reach.inactive(id))
}

const F3: &str = r#"
class Base { _tag: string; constructor(t: string) { this._tag = t; } }
class Fail extends Base { error: any; constructor(error: any) { super("Fail"); this.error = error; } }
const exitFail = (e: any) => new Fail(e);
const doneVoid = exitFail("Done");
console.log(doneVoid._tag, doneVoid.error);
"#;

/// Each fixture and the bodies that run in it.
const FIXTURES: &[(&str, &str, &[&str])] = &[
    (
        "explicit super (SUPA3 f3)",
        F3,
        &["Base::constructor", "Fail::constructor"],
    ),
    (
        "derived default constructor",
        r#"
function hit() { return 1; }
class Base { v: number; constructor() { this.v = hit(); } }
class D extends Base {}
console.log(new D().v);
"#,
        &["Base::constructor", "hit"],
    ),
    (
        "forwarded super(...args)",
        r#"
function hit(x: any) { return x; }
class Base { v: any; constructor(x: any) { this.v = hit(x); } }
class D extends Base { constructor(...a: any[]) { super(...a); } }
console.log(new D(3).v);
"#,
        &["Base::constructor", "hit"],
    ),
    (
        "two-level chain",
        r#"
function hit() { return 2; }
class A { a: number; constructor() { this.a = hit(); } }
class B extends A { b: number; constructor() { super(); this.b = 1; } }
class C extends B { c: number; constructor() { super(); this.c = 3; } }
const x = new C();
console.log(x.a + x.b + x.c);
"#,
        &["A::constructor", "B::constructor", "hit"],
    ),
    (
        "parent field initializers",
        r#"
function hit() { return 4; }
class Base { f = hit(); constructor() {} }
class D extends Base { constructor() { super(); } }
console.log(new D().f);
"#,
        &["Base::constructor", "hit"],
    ),
    (
        "parent constructor returns an object",
        r#"
function hit() { return 5; }
class Base { constructor() { return { k: hit() }; } }
class D extends Base { constructor() { super(); } }
console.log((new D() as any).k);
"#,
        &["Base::constructor", "hit"],
    ),
    (
        "parent constructor throws",
        r#"
function boom() { return new Error("b"); }
class Base { constructor() { throw boom(); } }
class D extends Base { constructor() { super(); } }
try { new D(); } catch (e: any) { console.log(e.message); }
"#,
        &["Base::constructor", "boom"],
    ),
    (
        "class expression parent",
        r#"
function hit() { return 6; }
const P = class { v: number; constructor() { this.v = hit(); } };
class D extends P { constructor() { super(); } }
console.log(new D().v);
"#,
        &["hit"],
    ),
    (
        "Reflect.construct",
        r#"
function hit() { return 7; }
class Base { v: number; constructor() { this.v = hit(); } }
class D extends Base { constructor() { super(); } }
const o: any = Reflect.construct(D, []);
console.log(o.v);
"#,
        &["Base::constructor", "hit"],
    ),
    (
        "call on this in a constructor",
        r#"
function hit() { return 8; }
class K { v = 0; constructor() { this.init(); } init() { this.v = hit(); } }
console.log(new K().v);
"#,
        &["K::init", "hit"],
    ),
    (
        "call on a parameter",
        r#"
function hit() { return 9; }
class K { go() { return hit(); } }
function run(o: any) { return o.go(); }
console.log(run(new K()));
"#,
        &["K::go", "hit"],
    ),
];

#[test]
fn fallback_activation_runs_what_super_and_this_calls_run() {
    for (what, src, bodies) in FIXTURES {
        let pf = fallback(src, None);
        assert!(
            pf.stats.widened,
            "{what}: the fallback ran\n{}",
            pf.dump_text()
        );
        assert_eq!(pf.activation_missed, Some(0), "{what}\n{}", pf.dump_text());
        assert!(pf.body_reach.complete, "{what}: reach complete");
        for b in *bodies {
            assert!(
                !inactive(&pf, src, b),
                "{what}: {b} runs\n{}",
                pf.dump_text()
            );
        }
    }
}

/// The negative control of R-FB-WALK-SUM: the fallback activation pass with
/// the summaries of unwalked bodies leaves the parent constructor of f3
/// inactive; the final solve reaches it and R-ACT-CLOSED says so (with
/// R-ACT-CLOSE-ITER off: `close-iter`).
#[test]
fn fallback_summaries_control_fires_the_detector() {
    let pf = fallback(F3, Some("activation:fallback-summaries+close-iter"));
    assert!(
        pf.activation_missed.is_some_and(|n| n > 0),
        "{}",
        pf.dump_text()
    );
    assert!(!pf.body_reach.complete);
    assert!(!inactive(&pf, F3, "Base::constructor"));
    assert!(
        pf.stats.aborted && pf.sites.is_empty(),
        "{}",
        pf.dump_text()
    );
}

/// The negative control of R-ACT-CLOSED: with the summaries control and the
/// detector off (`act-closed` names no activation path) the fallback f3
/// calls the running parent constructor inactive.
#[test]
fn act_closed_control_calls_the_parent_inactive() {
    let pf = fallback(F3, Some("activation:fallback-summaries+act-closed"));
    assert_eq!(pf.activation_missed, Some(0));
    assert!(inactive(&pf, F3, "Base::constructor"), "{}", pf.dump_text());
}

/// A closed set: the precise pass of f3 never misses, and its reach is
/// complete.
#[test]
fn precise_f3_never_misses() {
    let module = perry_parser::parse_typescript(F3, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = two_pass(&hir, &FactsConfig::default());
    assert_eq!(pf.activation_missed, Some(0));
    assert!(pf.body_reach.complete && !inactive(&pf, F3, "Base::constructor"));
}

/// The witness for a late closure nested in a summarized parent: the
/// closure is walked after the summaries are built (it activates late) and
/// writes or reads a captured variable of its parent. Its captures are
/// recorded only when it is walked. Over a range of stop points of the
/// precise pass (so the parent is seeded and summarized at some of them),
/// the set stays closed and the constructors that run stay active.
#[test]
fn late_closure_in_a_summarized_parent_stays_closed() {
    const LATE: &str = r#"
class Base { tag: string; constructor() { this.tag = "B"; } }
class D extends Base { constructor() { super(); } }
function f(): any {
  let mk: any = null;
  const install = () => { mk = () => new D(); };
  install();
  return mk();
}
function g(): any {
  const mk = () => new D();
  const run = () => mk();
  return run();
}
function h(): any {
  let box: any = { go: () => 1 };
  const swap = (o: any) => { o.go = () => new D(); };
  swap(box);
  return box.go();
}
let cb: any = null;
const late = () => { cb = () => new D(); };
function call(k: any) { k(); }
call(late);
console.log(f().tag, g().tag, h().tag, cb().tag);
"#;
    for max_work in [1, 10, 30, 100, 300, 1000, 3000] {
        let pf = fallback_at(LATE, None, max_work);
        let what = format!("max_work={max_work} widened={}", pf.stats.widened);
        assert_eq!(pf.activation_missed, Some(0), "{what}\n{}", pf.dump_text());
        assert!(pf.body_reach.complete, "{what}");
        for b in ["Base::constructor", "D::constructor"] {
            assert!(
                !inactive(&pf, LATE, b),
                "{what}: {b} runs\n{}",
                pf.dump_text()
            );
        }
    }
}

/// R-ACT-CLOSE-ITER over the fallback activation pass with the summaries of
/// unwalked bodies (`fallback-summaries`, the pass that misses the bodies
/// `super()` and calls on `this` or a parameter run): the final solve adds
/// what it reached and solves again until it reaches nothing outside the set.
/// The facts are kept, the reach is complete, and the bodies that run are
/// active. The rounds end (at most one per classified body).
#[test]
fn close_iter_solves_again_until_closed() {
    let mut multi = Vec::new();
    for (what, src, bodies) in FIXTURES {
        let pf = fallback(src, Some("activation:fallback-summaries"));
        let dump = pf.dump_text();
        assert_eq!(pf.activation_missed, Some(0), "{what}\n{dump}");
        assert!(pf.body_reach.complete, "{what}: reach complete\n{dump}");
        assert!(!pf.stats.aborted, "{what}: facts kept\n{dump}");
        assert!(
            pf.activation_rounds >= 1 && pf.activation_rounds <= 1 + pf.body_reach.seen.len(),
            "{what}: rounds {}\n{dump}",
            pf.activation_rounds
        );
        for b in *bodies {
            assert!(!inactive(&pf, src, b), "{what}: {b} runs\n{dump}");
        }
        eprintln!("close-iter {what}: rounds {}", pf.activation_rounds);
        if pf.activation_rounds > 2 {
            multi.push(*what);
        }
    }
    // A body reached only from a missed body is missed one round later.
    assert!(!multi.is_empty(), "a fixture needs more than two rounds");
}

/// The fixtures over the fixed fallback activation pass: the first round
/// closes.
#[test]
fn close_iter_one_round_when_closed() {
    for (what, src, _) in FIXTURES {
        let pf = fallback(src, None);
        assert_eq!(pf.activation_rounds, 1, "{what}\n{}", pf.dump_text());
    }
}

const PARAM: &str = r#"
function hit() { return 9; }
class K { go() { return hit(); } }
function run(o: any) { return o.go(); }
console.log(run(new K()));
"#;

/// The compile's two passes with the activation pass leaving the bodies a
/// `call` reaches inactive (sabotage `activation:call` in that pass only),
/// and the facts solve bounded by `max_work` (`compute`: the sabotage of
/// the facts solve).
fn call_missed(max_work: u64, compute: Option<&str>) -> ProgramFacts {
    let module = perry_parser::parse_typescript(PARAM, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let list = [("t.ts".to_string(), &hir)];
    let pass = FactsConfig {
        sabotage: Some("activation:call".to_string()),
        ..FactsConfig::default()
    };
    let mut given = crate::activation(&list, &pass);
    assert!(!given.finite_fallback);
    given.act.as_mut().expect("a set").sabotage = None;
    let cfg = FactsConfig {
        max_work: Some(max_work),
        sabotage: compute.map(str::to_string),
        ..FactsConfig::default()
    };
    crate::compute_with(&list, &cfg, Some(given))
}

/// A precise facts solve that misses and is past its bound (SUPA10, the
/// supabase runner): the miss goes with that solve, and the D2 fallback that
/// replaces it generates every body, the missed one included: it is active,
/// nothing is missed, the facts are kept. Within the bound the rounds close
/// the set instead. Over a range of bounds both happen.
#[test]
fn precise_miss_past_the_bound_falls_back_to_d2() {
    let (mut abandoned, mut iterated) = (false, false);
    let bounds = [1, 10, 100]
        .into_iter()
        .chain((300..1000).step_by(20))
        .chain([3000, 100_000]);
    for max_work in bounds {
        let pf = call_missed(max_work, None);
        let dump = pf.dump_text();
        let what = format!(
            "max_work={max_work} widened={} rounds={} abandoned={}",
            pf.stats.widened, pf.activation_rounds, pf.missed_abandoned
        );
        eprintln!("d2 {what}");
        assert_eq!(pf.activation_missed, Some(0), "{what}\n{dump}");
        assert!(pf.body_reach.complete, "{what}\n{dump}");
        assert!(!pf.stats.aborted, "{what}: facts kept\n{dump}");
        for b in ["K::go", "hit"] {
            assert!(!inactive(&pf, PARAM, b), "{what}: {b} runs\n{dump}");
        }
        abandoned |= pf.stats.widened && pf.missed_abandoned > 0;
        iterated |= !pf.stats.widened && pf.activation_rounds > 1;
    }
    assert!(abandoned, "a precise solve missed past its bound");
    assert!(
        iterated,
        "a precise solve missed within its bound and closed"
    );
}

/// The negative control of the D2 argument: a D2 fallback whose transfers
/// activate nothing (every activation path sabotaged in the facts solve)
/// leaves the bodies `run` reaches inert and calls them inactive; the check
/// above catches that.
#[test]
fn d2_skip_control_calls_the_body_inactive() {
    let mut seen = false;
    for max_work in [1, 3, 10] {
        let pf = call_missed(
            max_work,
            Some("activation:call+this+instance+composed+escape+accessor+for-in"),
        );
        if pf.stats.widened {
            seen = true;
            assert!(inactive(&pf, PARAM, "hit"), "{}", pf.dump_text());
        }
    }
    assert!(seen, "the D2 fallback ran");
}
