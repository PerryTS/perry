//! FBRULES (owner 2026-12-08): rules that keep the finite fallback one
//! finite domain: one run per call site, receiver sets as inputs. Each
//! runs in the fallback only (`Model::finite_fallback`): a program the
//! precise solve finishes is untouched.
//!
//! - FB-RECV-BIND (`PERRY_FACTS_FBBIND=0` turns it off): the receivers a
//!   method lookup finds a summarized function on join that function
//!   value's one lookup node; a method call binds the function's run once
//!   per (call, function), its `this` fed by that node. No binding is per
//!   (call, function, receiver).
//!
//! - FB-ONE-RUN, builtin half (`PERRY_FACTS_FBONERUN=0` turns it off): a
//!   builtin model whose steps do not branch on the receiver (a realm
//!   accessor) runs once per (call, native, receiver class), the
//!   receivers joining its one `this` node.
//!
//! Key tests fail with the rule's switch off; the contract tests
//! (`*_same_*`) pass either way: the facts the fallback proves do not
//! change.

use super::*;
use crate::model::Model;
use std::cell::RefCell;

/// What a solve built (`record`, after the solve).
#[derive(Clone, Debug, Default)]
pub(crate) struct Built {
    pub fallback: bool,
    /// FB-RECV-BIND's lookup nodes, one per function value.
    pub lookup_nodes: usize,
    /// Receivers on those nodes (Σ function, receiver).
    pub lookup_recvs: usize,
    /// Realm accessor runs (their `this` nodes).
    pub realm_runs: usize,
}

thread_local! {
    static BUILT: RefCell<Built> = RefCell::new(Built::default());
}

pub(crate) fn record(m: &Model) {
    let b = Built {
        fallback: m.finite_fallback,
        lookup_nodes: m.fb_lookup_this.len(),
        lookup_recvs: m
            .fb_lookup_this
            .values()
            .map(|&n| m.nodes[n as usize].pts.len())
            .sum(),
        realm_runs: m.labels.iter().filter(|l| **l == "realm-accessor-this").count(),
    };
    BUILT.with_borrow_mut(|s| *s = b);
}

fn built() -> Built {
    BUILT.with_borrow(|s| s.clone())
}

fn fallback() -> FactsConfig {
    // Past the precise bound at once: the finite fallback domain.
    FactsConfig {
        max_work: Some(1),
        ..Default::default()
    }
}

/// Eight receivers of eight classes reach two method call sites, and an
/// Array method call site; each class's method reads its receiver.
const MANY_RECEIVERS: &str = "
class A0 { v = 0; m() { return this.v; } }
class A1 { v = 1; m() { return this.v; } }
class A2 { v = 2; m() { return this.v; } }
class A3 { v = 3; m() { return this.v; } }
class A4 { v = 4; m() { return this.v; } }
class A5 { v = 5; m() { return this.v; } }
class A6 { v = 6; m() { return this.v; } }
class A7 { v = 7; m() { return this.v; } }
const xs: any[] = [new A0(), new A1(), new A2(), new A3(), new A4(), new A5(), new A6(), new A7()];
let sum = 0;
for (const x of xs) { sum += x.m(); }
for (const x of xs) { sum += x.m(); }
const arrs: any[][] = [[1], [2, 3], [4, 5, 6]];
for (const a of arrs) { a.push(sum); }
console.log(sum, arrs.length);
";

/// FB-RECV-BIND: in the fallback each method's receivers are its lookup
/// node's, one receiver per method (Σ function, receiver), whatever the
/// number of calls.
#[test]
fn fb_bind_receivers_are_run_inputs() {
    let _ = facts_with(MANY_RECEIVERS, fallback());
    let b = built();
    assert!(b.fallback, "{b:?}");
    assert!(b.lookup_nodes >= 8, "{b:?}");
    assert_eq!(b.lookup_recvs, b.lookup_nodes, "{b:?}");
}

/// The precise solve keeps its per-receiver bindings (the rule is the
/// fallback's only).
#[test]
fn fb_bind_leaves_the_precise_solve_alone() {
    let _ = facts(MANY_RECEIVERS);
    let b = built();
    assert!(!b.fallback && b.lookup_nodes == 0, "{b:?}");
}

/// FB-RECV-BIND: the method sites' targets and verdicts are those of the
/// precise solve, and each method's `this` reads hold the same values.
#[test]
fn fb_bind_same_targets_as_precise() {
    let sites = |pf: &ProgramFacts| {
        let mut v: Vec<_> = pf
            .sites
            .iter()
            .filter(|s| s.key == "m" && s.is_call)
            .map(|s| (s.byte_offset, s.targets.clone(), s.target_fns.clone()))
            .collect();
        v.sort_by_key(|r| r.0);
        v
    };
    let full = facts(MANY_RECEIVERS);
    let cut = facts_with(MANY_RECEIVERS, fallback());
    assert!(cut.stats.widened);
    let (f, c) = (sites(&full), sites(&cut));
    assert_eq!(c, f);
    assert_eq!(f.len(), 2);
    assert_eq!(f[0].1.len(), 8);
    // Each class's `this.v` holds that class's receivers alone: the
    // receivers of one call that found another method do not reach it.
    let reads = |pf: &ProgramFacts| {
        let mut v: Vec<_> = pf
            .sites
            .iter()
            .filter(|s| s.key == "v" && !s.is_call)
            .map(|s| (s.byte_offset, s.verdict.clone(), s.targets.clone()))
            .collect();
        v.sort_by_key(|r| r.0);
        v
    };
    assert_eq!(reads(&cut), reads(&full));
    let push = |pf: &ProgramFacts| {
        pf.sites
            .iter()
            .find(|s| s.key == "push" && s.is_call)
            .map(|s| s.verdict.clone())
    };
    assert_eq!(push(&cut), push(&full));
}

/// `n` receivers of `n` classes, each passed to a realm accessor (`g`, an
/// any-key `__lookupGetter__` of a Map) at one call.
fn realm_receivers(n: usize) -> String {
    let mut s = String::from("const o: any = new Map();\nconst g = o.__lookupGetter__(process.argv[3]);\nconst xs: any[] = [");
    for i in 0..n {
        s += &format!("new (class C{i} {{ v = {i}; }})(), ");
    }
    s += "];\nlet k = 0;\nfor (const x of xs) { if (g.call(x)) { k += 1; } }\nconsole.log(k);\n";
    s
}

/// FB-ONE-RUN: in the fallback a realm accessor runs once per (call,
/// accessor), whatever the number of receivers.
#[test]
fn fb_one_run_realm_accessor_once_per_call() {
    let _ = facts_with(&realm_receivers(4), fallback());
    let lo = built();
    let _ = facts_with(&realm_receivers(8), fallback());
    let hi = built();
    assert!(lo.fallback && hi.fallback, "{lo:?} {hi:?}");
    assert!(lo.realm_runs > 0, "{lo:?}");
    assert_eq!(hi.realm_runs, lo.realm_runs, "{lo:?} {hi:?}");
}

/// FB-ONE-RUN: the program's sites keep the verdicts the precise solve
/// gives them.
#[test]
fn fb_one_run_same_verdicts_as_precise() {
    let src = realm_receivers(4);
    let v = |pf: &ProgramFacts| {
        let mut v: Vec<_> = pf
            .sites
            .iter()
            .map(|s| (s.byte_offset, s.key.clone(), format!("{:?}", s.verdict)))
            .collect();
        v.sort();
        v
    };
    let full = facts(&src);
    let cut = facts_with(&src, fallback());
    assert!(cut.stats.widened);
    assert_eq!(v(&cut), v(&full));
}
