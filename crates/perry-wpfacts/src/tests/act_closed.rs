//! R-ACT-CLOSED: the analysis after the activation pass counts every
//! transfer that reaches a body the pass classified and left inactive
//! (`ProgramFacts::activation_missed`). Any such transfer means the set is
//! not closed: the body reach is incomplete, no body is called inactive and
//! the solve claims no fact (it solved without what the missed body does).
//!
//! The finite fallback's activation pass walks a body only once it
//! activates, after the summaries are built. A summary of such a body is
//! the snapshot of a body not walked yet: its `this` and parameters are
//! observation nodes that apply no rule, so the `super(...)` of a derived
//! constructor (and a call on `this` or a parameter) attached by the later
//! walk runs in no run, and the pass leaves the parent constructor
//! inactive. The detector turns that false proof into an incomplete reach
//! and no facts.

use super::*;

/// Facts of `src` solved past a work bound of 1 (the finite fallback).
fn fallback(src: &str, sabotage: Option<&str>) -> ProgramFacts {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(1),
        sabotage: sabotage.map(str::to_string),
        ..FactsConfig::default()
    };
    let pf = two_pass(&hir, &cfg);
    assert!(pf.stats.widened, "the fallback ran\n{}", pf.dump_text());
    pf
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

/// No fixture calls a body that runs inactive: either the set is closed
/// (missed 0) or the reach is incomplete.
#[test]
fn fallback_reach_never_calls_a_running_body_inactive() {
    for (what, src, bodies) in FIXTURES {
        let pf = fallback(src, None);
        let missed = pf.activation_missed.expect("whole program");
        assert_eq!(
            missed == 0,
            pf.body_reach.complete,
            "{what}\n{}",
            pf.dump_text()
        );
        assert_eq!(
            missed > 0,
            pf.stats.aborted,
            "{what}: a miss claims nothing"
        );
        for b in *bodies {
            assert!(
                !inactive(&pf, src, b),
                "{what}: {b} runs\n{}",
                pf.dump_text()
            );
        }
        eprintln!("{what}: activation-missed={missed}");
    }
}

/// The fallback pass of f3 leaves `Base::constructor` inactive (its
/// summaries are built before the derived constructor is walked); the
/// final solve reaches it, and the detector says so.
#[test]
fn act_closed_fires_on_the_fallback_f3() {
    let pf = fallback(F3, None);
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

/// The negative control: with the detector off (`act-closed` names no
/// activation path) the fallback f3 calls the running parent constructor
/// inactive.
#[test]
fn act_closed_control_calls_the_parent_inactive() {
    let pf = fallback(F3, Some("activation:act-closed"));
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
