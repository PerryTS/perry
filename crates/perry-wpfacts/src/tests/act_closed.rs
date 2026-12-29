//! R-ACT-CLOSED: the analysis after the activation pass counts every
//! transfer that reaches a body the pass classified and left inactive
//! (`ProgramFacts::activation_missed`). Any such transfer means the set is
//! not closed: the body reach is incomplete, no body is called inactive and
//! the solve claims no fact (it solved without what the missed body does).
//!
//! R-ACT-CLOSE-ITER: activate missed bodies in the same solve.
//! A solve stopped at an explicit limit names it: the driver then compiles
//! without facts.

use super::*;

/// Facts of `src` through the compile's two passes, unlimited.
fn precise(src: &str) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    two_pass(&hir, &FactsConfig::default())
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
/// recorded only when it is walked. The set stays closed and the
/// constructors that run stay active.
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
    let pf = precise(LATE);
    assert_eq!(pf.activation_missed, Some(0), "{}", pf.dump_text());
    assert!(pf.body_reach.complete);
    for b in ["Base::constructor", "D::constructor"] {
        assert!(!inactive(&pf, LATE, b), "{b} runs\n{}", pf.dump_text());
    }
}

/// The fixtures over the fixed activation pass: the first round closes,
/// and the bodies that run are active.
#[test]
fn close_iter_one_round_when_closed() {
    for (what, src, bodies) in FIXTURES {
        let pf = precise(src);
        assert!(pf.body_reach.complete, "{what}: reach complete");
        for b in *bodies {
            assert!(
                !inactive(&pf, src, b),
                "{what}: {b} runs\n{}",
                pf.dump_text()
            );
        }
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
/// and the facts solve limited by `max_work` (`None`: unlimited).
fn call_missed(max_work: Option<u64>) -> ProgramFacts {
    let module = perry_parser::parse_typescript(PARAM, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let list = [("t.ts".to_string(), &hir)];
    let pass = FactsConfig {
        sabotage: Some("activation:call".to_string()),
        ..FactsConfig::default()
    };
    let mut given = crate::activation(&list, &pass);
    assert!(given.bound_error().is_none());
    given.act.as_mut().expect("a set").sabotage = None;
    let cfg = FactsConfig {
        max_work,
        ..FactsConfig::default()
    };
    crate::compute_with(&list, &cfg, Some(given))
}

/// A facts solve that misses closes the set in place (R-ACT-CLOSE-ITER):
/// nothing is missed, the facts are kept. Under an explicit limit it stops
/// and names it (the driver then compiles without facts).
#[test]
fn precise_miss_closes_in_place_or_fails_at_a_limit() {
    let pf = call_missed(None);
    let dump = pf.dump_text();
    assert_eq!(pf.activation_missed, Some(0), "{dump}");
    assert!(pf.body_reach.complete && !pf.stats.aborted, "{dump}");
    assert_eq!(pf.activation_rounds, 1);
    assert!(pf.bound_error.is_none());
    for b in ["K::go", "hit"] {
        assert!(!inactive(&pf, PARAM, b), "{b} runs\n{dump}");
    }
    let cut = call_missed(Some(10));
    assert!(cut.stats.aborted && cut.sites.is_empty());
    let e = cut.bound_error.as_deref().unwrap_or_default();
    assert!(
        e.contains("precise solve") && e.contains("PERRY_FACTS_MAX_WORK"),
        "{e}"
    );
}

#[test]
fn unclassified_closure_waits_for_its_parent() {
    const SRC: &str = r#"
function cold(arg: any) {
  return () => {
    const a = arg.ghost;
    for (var k in arg) if (arg.hasOwnProperty(k)) console.log(arg[k]);
    return () => a.nestedGhost;
  };
}
function choose(x: string) {
  if (x === "cold") console.log(cold({ghost: 1}));
}
choose("hot");
"#;
    let pf = precise(SRC);
    assert!(pf.body_reach.complete);
    for key in ["nestedGhost", "hasOwnProperty"] {
        assert!(!pf.sites.iter().any(|s| s.key == key), "{key}");
    }
}

#[test]
fn missed_method_matches_full_activation() {
    let module = perry_parser::parse_typescript(PARAM, "t.ts").unwrap();
    let hir = perry_hir::lower_module(&module, "t", "t.ts").unwrap();
    let list = [("t.ts".to_string(), &hir)];
    let cfg = FactsConfig::default();
    let full = two_pass(&hir, &cfg);
    let mut given = crate::activation(&list, &cfg);
    let a = given.act.as_mut().unwrap();
    for name in ["K::go", "hit"] {
        let key = (0, body_ids(PARAM, name)[0], String::new());
        assert!(a.seen.contains(&key) && a.on.remove(&key));
    }
    let late = crate::compute_with(&list, &cfg, Some(given));
    assert_eq!(late.activation_rounds, 1);
    assert!(late.body_reach.complete);
    assert_eq!(late.body_reach.bodies, full.body_reach.bodies);
    // Compare all rows except timing and work counters. Diagnostics
    // such as per-function instance counts can arrive in either order.
    let facts = |pf: &ProgramFacts| {
        let mut rows: Vec<_> = pf
            .dump_text()
            .lines()
            .filter(|line| !line.starts_with("# stats "))
            .map(str::to_owned)
            .collect();
        rows.sort_unstable();
        rows
    };
    assert_eq!(facts(&late), facts(&full));
}

/// The factory's field keeps its literal in every run, even when a
/// conditional spread prevents lowering to a fixed-shape constructor.
#[test]
fn birth_field_keeps_generation_strings() {
    const SRC: &str = r#"
function options(input: any) {
  return { layout: "grouped", ...(input.f ? { extra: 1 } : {}) };
}
function render(opts: any) {
  const layout = opts.layout;
  if (layout === "ordered") return opts.orderedOnly;
  return opts.extra;
}
function run(input: any) { console.log(render(options(input))); }
run({f:true});
"#;
    let pf = precise(SRC);
    let at = |pf: &ProgramFacts, key: &str| {
        pf.sites
            .iter()
            .find(|s| s.key == key)
            .unwrap()
            .verdict
            .clone()
    };
    assert_eq!(at(&pf, "orderedOnly"), Verdict::Dead);
    assert_ne!(at(&pf, "extra"), Verdict::Dead);
    let live = precise(&SRC.replace("\"grouped\"", "\"ordered\""));
    assert_ne!(at(&live, "orderedOnly"), Verdict::Dead);
}

#[test]
fn work_budget_covers_activation_and_the_solve() {
    let full = call_missed(None);
    assert_eq!(full.activation_rounds, 1);
    assert!(full.stats.phase_work > full.stats.work);
    let exact = call_missed(Some(full.stats.phase_work));
    assert!(!exact.stats.aborted);
    let last = call_missed(Some(full.stats.phase_work - 1));
    assert_eq!(last.activation_rounds, full.activation_rounds);
    assert!(last.stats.aborted && last.sites.is_empty());
    assert!(last.bound_error.is_some());

    // The passes after the solve count too: `last` ended its solve inside the
    // budget, and one step of a later pass ended the phase.
    assert_eq!(last.stats.work, full.stats.work);

    // The amount charged to the next round must match the activation
    // pass's own bound, including generation.
    let parsed = perry_parser::parse_typescript(PARAM, "t.ts").unwrap();
    let hir = perry_hir::lower_module(&parsed, "t", "t.ts").unwrap();
    let list = [("t.ts".to_owned(), &hir)];
    let work = crate::activation(&list, &FactsConfig::default()).work();
    for (limit, stopped) in [(work, false), (work - 1, true)] {
        let cfg = FactsConfig {
            max_work: Some(limit),
            ..Default::default()
        };
        let pass = crate::activation(&list, &cfg);
        assert_eq!(pass.bound_error().is_some(), stopped);
        if !stopped {
            let pf = crate::compute_with(&list, &cfg, Some(pass));
            assert!(pf.stats.aborted && pf.stats.phase_work > limit);
        }
    }
}

/// The caller's stop flag ends either pass with nothing claimed, whatever
/// the limits are; a flag that is not set changes nothing.
#[test]
fn a_set_stop_flag_ends_both_passes_without_facts() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STOP: AtomicBool = AtomicBool::new(false);
    let parsed = perry_parser::parse_typescript(PARAM, "t.ts").unwrap();
    let hir = perry_hir::lower_module(&parsed, "t", "t.ts").unwrap();
    let list = [("t.ts".to_owned(), &hir)];
    let cfg = FactsConfig {
        stop: Some(&STOP),
        ..Default::default()
    };
    let plain = crate::compute_with(&list, &FactsConfig::default(), None);
    let pass = crate::activation(&list, &cfg);
    assert!(pass.bound_error().is_none());
    let unset = crate::compute_with(&list, &cfg, None);
    assert!(!unset.stats.aborted && !unset.sites.is_empty());
    assert_eq!(
        unset.dump_text().lines().count(),
        plain.dump_text().lines().count()
    );
    STOP.store(true, Ordering::Relaxed);
    // The solve after a whole activation pass, and the activation pass.
    let cut = crate::compute_with(&list, &cfg, Some(pass));
    assert!(cut.stats.aborted && cut.sites.is_empty() && cut.templates.is_empty());
    assert!(cut.bound_error.unwrap().contains("stopped by its caller"));
    assert!(crate::activation(&list, &cfg).bound_error().is_some());
}
