//! Rule GUARD-ONCE (`solve/guard_once.rs`): the guards of a node are
//! decided once per test and pop, a fired guard is not applied again, and
//! a guard attached to an unchanged node takes the kept verdict of its
//! test. Cost only: each fixture is solved with and without the rule
//! (`Model::guard_once_off`) and holds the same sets, edges, reach masks
//! and wakes. The negative controls are `guardonce-test`,
//! `guardonce-marker`, `guardonce-attach-fired` and `guardattach-stale`.

use super::*;
use crate::model::guard::{self, GuardOnceSabotage as Sabotage};
use crate::model::{BuiltinNs, Cons, GuardWake, Model, NO_FN, NodeId, Tok, TokKind, prim};

fn toks(m: &mut Model, from: u32, n: u32) -> Vec<Tok> {
    (from..from + n).map(|i| m.tok(TokKind::ModNs(i))).collect()
}

fn has(m: &Model, n: NodeId, t: Tok) -> bool {
    m.nodes[n as usize].pts.contains_tok(t)
}

/// What the solve decided: per node its set, primitive kinds and
/// successors, then the reach masks and the wakes left.
fn state(m: &Model) -> String {
    let mut out = String::new();
    for (i, n) in m.nodes.iter().enumerate() {
        let mut succ: Vec<NodeId> = n.succ.iter().copied().collect();
        succ.sort_unstable();
        out += &format!("{i} {:?} {} {succ:?}\n", n.pts.to_sorted(), n.prim);
    }
    let mut masks: Vec<_> = m.edge_reach.iter().map(|(k, v)| (*k, *v)).collect();
    masks.sort_unstable();
    let mut wakes: Vec<(Tok, Vec<(NodeId, NodeId)>)> = (m.beside_guard.iter())
        .map(|(t, w)| {
            let mut edges: Vec<_> = (w.iter())
                .filter_map(|w| match w {
                    GuardWake::Edge(a, b) => Some((*a, *b)),
                    GuardWake::Rule(..) => None,
                })
                .collect();
            edges.sort_unstable();
            (*t, edges)
        })
        .collect();
    wakes.sort_unstable();
    out + &format!("{masks:?}\n{wakes:?}\n")
}

/// A node `n` with `guards` guards of `test`, all from `from` (which holds
/// `x`), each into a node of its own.
struct Fix {
    m: Model,
    n: NodeId,
    from: NodeId,
    x: Tok,
    dsts: Vec<NodeId>,
}

fn fix(off: bool, sabotage: Sabotage) -> Fix {
    let mut m = copy_solver_model();
    m.guard_once_off = off;
    m.guard_once_sabotage = sabotage;
    let (n, from) = (m.node_l("tested"), m.node_l("from"));
    let x = m.tok(TokKind::ModNs(1));
    m.add_tok(from, x);
    Fix {
        m,
        n,
        from,
        x,
        dsts: Vec::new(),
    }
}

impl Fix {
    fn guards(&mut self, test: u8, count: usize) -> Vec<NodeId> {
        let from = self.from;
        let made: Vec<NodeId> = (0..count)
            .map(|_| {
                let dst = self.m.node_l("dst");
                self.m.cons(self.n, Cons::Guard { test, from, dst });
                dst
            })
            .collect();
        self.dsts.extend(&made);
        made
    }

    /// The work of the solve that follows.
    fn solve(&mut self) -> u64 {
        let before = self.m.work_total();
        self.m.solve();
        self.m.work_total() - before
    }

    fn holds(&self, dsts: &[NodeId]) -> usize {
        dsts.iter().filter(|&&d| has(&self.m, d, self.x)).count()
    }
}

/// `guards` guards of one test on a node, then `width` tokens in one pop.
fn one_pop(guards: usize, width: u32, off: bool) -> (u64, String) {
    let mut f = fix(off, Sabotage::None);
    f.guards(guard::TRUTHY, guards);
    let t = toks(&mut f.m, 1000, width);
    f.m.add(f.n, &t, 0);
    let work = f.solve();
    assert_eq!(f.holds(&f.dsts), guards, "every guard made its edge");
    (work, state(&f.m))
}

/// (1) N guards of one test and k tokens in one pop: the work grows as
/// k + N. Without the rule each guard is charged the delta.
#[test]
fn a_pop_decides_a_test_once() {
    let (n, k) = (200usize, 200u32);
    let (w1, s1) = one_pop(n, k, false);
    let (w2, _) = one_pop(2 * n, 2 * k, false);
    let (off, s_off) = one_pop(n, k, true);
    let product = n as u64 * k as u64;
    eprintln!("GUARDONCE pop n={n} k={k} work={w1}; 2n 2k work={w2}; off {off} (n x k {product})");
    assert!(w1 < product / 4, "{n} guards, {k} tokens: work {w1}");
    assert!(
        w2 < 3 * w1,
        "twice the guards and tokens: {w2} against {w1}"
    );
    assert!(off >= product, "without the rule: {off}");
    assert_eq!(s1, s_off);
}

/// (2) A fired guard is not applied in a later pop: new tokens cost the
/// scan, whatever the number of guards.
#[test]
fn a_fired_guard_is_not_applied_again() {
    let n = 300usize;
    let run = |off: bool| {
        let mut f = fix(off, Sabotage::None);
        f.guards(guard::TRUTHY, n);
        let t = toks(&mut f.m, 1000, 4);
        f.m.add(f.n, &t[..2], 0);
        f.solve();
        assert_eq!(f.holds(&f.dsts), n);
        f.m.add(f.n, &t[2..], 0);
        (f.solve(), state(&f.m))
    };
    let ((on, s_on), (off, s_off)) = (run(false), run(true));
    eprintln!("GUARDONCE second pop n={n} work={on} off={off}");
    assert!(on < n as u64 / 4, "the second pop: work {on}");
    assert!(off >= 2 * n as u64, "without the rule: {off}");
    assert_eq!(s_on, s_off);
}

/// Two tests on one node, their guards attached in turn; a pop of objects
/// (only `TRUTHY` admits them), then `true` (only `IS_TRUE` admits it).
fn two_tests(off: bool, sabotage: Sabotage) -> (usize, usize, usize, String) {
    let mut f = fix(off, sabotage);
    let (mut truthy, mut is_true) = (Vec::new(), Vec::new());
    for _ in 0..20 {
        truthy.extend(f.guards(guard::TRUTHY, 1));
        is_true.extend(f.guards(guard::IS_TRUE, 1));
    }
    let t = toks(&mut f.m, 1000, 3);
    f.m.add(f.n, &t, 0);
    f.solve();
    let first = (f.holds(&truthy), f.holds(&is_true));
    f.m.add_prim(f.n, prim::TRUE);
    f.solve();
    (first.0, first.1, f.holds(&is_true), state(&f.m))
}

/// (3) A verdict is one test's: the delta that admits the first test fires
/// its guards alone, a later one that admits the second fires the rest.
/// The negative control takes the first verdict for both.
#[test]
fn a_verdict_is_one_tests() {
    let (truthy, is_true, later, s_on) = two_tests(false, Sabotage::None);
    assert_eq!((truthy, is_true, later), (20, 0, 20));
    let (.., s_off) = two_tests(true, Sabotage::None);
    assert_eq!(s_on, s_off);
    let (truthy, is_true, _, _) = two_tests(false, Sabotage::Test);
    assert_eq!(truthy, 20);
    assert_ne!(is_true, 0, "guardonce-test fires the other test's guards");
}

/// A token that is an argument marker beside its values.
fn beside_marker(m: &mut Model, id: u32) -> Tok {
    let t = m.tok(TokKind::ModNs(id));
    let w = (t >> 6) as usize;
    if m.arg_bits.len() <= w {
        m.arg_bits.resize(w + 1, 0);
    }
    m.arg_bits[w] |= 1 << (t & 63);
    m.beside_markers.insert(t);
    t
}

/// A marker beside its values arrives at a node with guards, then leaves
/// beside: (guards that hold `x` before, wakes recorded, after, state).
fn marker_pop(off: bool, sabotage: Sabotage) -> (usize, usize, usize, String) {
    let mut f = fix(off, sabotage);
    f.guards(guard::TRUTHY, 12);
    let mk = beside_marker(&mut f.m, 500);
    f.m.add_tok(f.n, mk);
    f.solve();
    let before = f.holds(&f.dsts);
    let wakes = f.m.beside_guard.get(&mk).map_or(0, Vec::len);
    f.m.leave_beside(mk);
    f.solve();
    (before, wakes, f.holds(&f.dsts), state(&f.m))
}

/// (4) A marker in the delta: every guard is applied, records its wake and
/// fires when the marker leaves. The negative control shares the verdict:
/// no wake, and the edges never follow.
#[test]
fn a_marker_in_the_delta_is_applied_to_every_guard() {
    let (before, wakes, after, s_on) = marker_pop(false, Sabotage::None);
    assert_eq!((before, wakes, after), (0, 12, 12));
    let (.., s_off) = marker_pop(true, Sabotage::None);
    assert_eq!(s_on, s_off);
    let (before, wakes, after, _) = marker_pop(false, Sabotage::Marker);
    assert_eq!((before, wakes), (0, 0));
    assert_eq!(after, 0, "guardonce-marker loses the edges");
}

/// A marker and a value in one delta: the value admits every guard.
#[test]
fn a_marker_beside_a_value_in_one_delta() {
    let run = |off: bool| {
        let mut f = fix(off, Sabotage::None);
        f.guards(guard::TRUTHY, 12);
        let mk = beside_marker(&mut f.m, 500);
        let t = toks(&mut f.m, 1000, 1);
        f.m.add(f.n, &[mk, t[0]], 0);
        f.solve();
        assert_eq!(f.holds(&f.dsts), 12);
        state(&f.m)
    };
    assert_eq!(run(false), run(true));
}

/// A guard attached inside a clause to a node that holds a value (its edge
/// carries the clause's mask), then a pop that admits it: is the edge
/// still masked?
fn clause_guard(off: bool, sabotage: Sabotage) -> (bool, String) {
    let mut f = fix(off, sabotage);
    let t = toks(&mut f.m, 1000, 2);
    f.m.add_tok(f.n, t[0]);
    f.solve();
    (f.m.cur_fn, f.m.clause) = (7, Some((7, 0b10)));
    let dst = f.guards(guard::TRUTHY, 1)[0];
    (f.m.cur_fn, f.m.clause) = (NO_FN, None);
    assert_eq!(f.m.edge_reach.get(&(f.from, dst)), Some(&0b10));
    f.m.add_tok(f.n, t[1]);
    f.solve();
    assert!(has(&f.m, dst, f.x));
    (f.m.edge_reach.contains_key(&(f.from, dst)), state(&f.m))
}

/// (5) Rule M1: a guard that fires in a pop makes its edge every run's,
/// also when the attach replay made the edge inside a clause. The negative
/// control counts that replay as fired: the mask stays.
#[test]
fn a_guard_fired_in_a_pop_drops_the_clause_mask() {
    let (masked, s_on) = clause_guard(false, Sabotage::None);
    assert!(!masked, "the edge is every run's");
    let (_, s_off) = clause_guard(true, Sabotage::None);
    assert_eq!(s_on, s_off);
    let (masked, _) = clause_guard(false, Sabotage::AttachFired);
    assert!(masked, "guardonce-attach-fired keeps the mask");
}

/// `guards` guards of one test attached one by one to a node that holds
/// `width` tokens: the work of the attaches.
fn attach_work(guards: usize, width: u32, off: bool) -> (u64, String) {
    let mut f = fix(off, Sabotage::None);
    let t = toks(&mut f.m, 1000, width);
    f.m.add(f.n, &t, 0);
    f.solve();
    let before = f.m.work_total();
    f.guards(guard::TRUTHY, guards);
    let work = f.m.work_total() - before;
    f.solve();
    assert_eq!(f.holds(&f.dsts), guards);
    (work, state(&f.m))
}

/// (6) N guards of one test attached to a node of k tokens: the work grows
/// as k + N. Without the rule each attach replays the set.
#[test]
fn an_attach_takes_the_kept_verdict() {
    let (n, k) = (200usize, 200u32);
    let (w1, s1) = attach_work(n, k, false);
    let (w2, _) = attach_work(2 * n, 2 * k, false);
    let (off, s_off) = attach_work(n, k, true);
    let product = n as u64 * k as u64;
    eprintln!("GUARDONCE attach n={n} k={k} work={w1}; 2n 2k work={w2}; off {off}");
    assert!(w1 < product / 4, "{n} attaches to {k} tokens: work {w1}");
    assert!(
        w2 < 3 * w1,
        "twice the guards and tokens: {w2} against {w1}"
    );
    assert!(off >= product, "without the rule: {off}");
    assert_eq!(s1, s_off);
}

/// A node holds the intrinsic `Array` constructor, which `NOT_ARRAY_CTOR`
/// does not admit; two guards attach (the second takes the verdict), a
/// token that admits arrives and is popped, a third guard attaches.
fn grown_set(off: bool, sabotage: Sabotage) -> (usize, bool, String) {
    let mut f = fix(off, sabotage);
    let ctor = f.m.tok(TokKind::Builtin(BuiltinNs::Array));
    f.m.add_tok(f.n, ctor);
    f.solve();
    let two = f.guards(guard::NOT_ARRAY_CTOR, 2);
    assert_eq!(f.holds(&two), 0);
    let t = toks(&mut f.m, 1000, 1);
    f.m.add_tok(f.n, t[0]);
    f.solve();
    let third = f.guards(guard::NOT_ARRAY_CTOR, 1)[0];
    f.solve();
    (f.holds(&two), has(&f.m, third, f.x), state(&f.m))
}

/// A kept verdict is of one set: after the set grew, the next attach is
/// replayed on it. The negative control keeps "nothing admits it".
#[test]
fn a_kept_verdict_is_of_one_set() {
    let (two, third, s_on) = grown_set(false, Sabotage::None);
    assert_eq!((two, third), (2, true));
    let (.., s_off) = grown_set(true, Sabotage::None);
    assert_eq!(s_on, s_off);
    let (two, third, _) = grown_set(false, Sabotage::AttachStale);
    assert_eq!(two, 2);
    assert!(!third, "guardattach-stale loses the third guard's edge");
}

/// A marker in the set: no verdict is kept, each attach records its wake.
#[test]
fn a_marker_in_the_set_keeps_no_verdict() {
    let run = |off: bool| {
        let mut f = fix(off, Sabotage::None);
        let mk = beside_marker(&mut f.m, 500);
        f.m.add_tok(f.n, mk);
        f.solve();
        f.guards(guard::TRUTHY, 5);
        assert_eq!(f.m.beside_guard.get(&mk).map_or(0, Vec::len), 5);
        f.m.leave_beside(mk);
        f.solve();
        assert_eq!(f.holds(&f.dsts), 5);
        state(&f.m)
    };
    assert_eq!(run(false), run(true));
}

/// Guards among other rules, past the length a list is searched in place:
/// the set of rules still finds each, and the pop applies the others in
/// place.
#[test]
fn guards_among_other_rules() {
    let run = |off: bool| {
        let mut f = fix(off, Sabotage::None);
        let mut outs = Vec::new();
        for _ in 0..30 {
            f.guards(guard::TRUTHY, 1);
            let dst = f.m.node_l("defined");
            f.m.cons(f.n, Cons::Defined { dst });
            outs.push(dst);
        }
        let rules = f.m.nodes[f.n as usize].cons.len();
        let (from, dst) = (f.from, f.dsts[3]);
        let again = Cons::Guard {
            test: guard::TRUTHY,
            from,
            dst,
        };
        f.m.cons(f.n, again);
        assert_eq!(f.m.nodes[f.n as usize].cons.len(), rules, "a set");
        let t = toks(&mut f.m, 1000, 2);
        f.m.add(f.n, &t[..1], 0);
        f.solve();
        f.m.add(f.n, &t[1..], 0);
        f.solve();
        assert_eq!(f.holds(&f.dsts), 30);
        assert!(
            outs.iter()
                .all(|&d| has(&f.m, d, t[0]) && has(&f.m, d, t[1]))
        );
        state(&f.m)
    };
    assert_eq!(run(false), run(true));
}

/// The kinds of token a guard is applied to one by one.
const SPECIAL: [&str; 6] = [
    "marker beside",
    "bare marker",
    "native-born",
    "Proxy",
    "prototype",
    "Function.prototype",
];

/// The token of `SPECIAL[kind]`.
fn special_tok(m: &mut Model, kind: usize) -> Tok {
    match kind {
        0 => beside_marker(m, 500),
        1 => {
            let t = beside_marker(m, 501);
            m.beside_markers.remove(&t);
            t
        }
        2 => {
            let t = m.tok(TokKind::ModNs(502));
            m.native_value_born(t);
            t
        }
        3 => {
            let (target, handler) = (m.node_l("target"), m.node_l("handler"));
            m.proxies.push(crate::solve::proxy::ProxyRec {
                target,
                handler,
                ops: Default::default(),
                callable: false,
                on_callable: Vec::new(),
            });
            m.tok(TokKind::Proxy(m.proxies.len() as u32 - 1))
        }
        4 => m.tok(TokKind::native_proto("Array")),
        _ => m.tok(TokKind::native_proto("Function")),
    }
}

/// Every test, two guards each, on a node.
fn every_test(f: &mut Fix) -> Vec<Vec<NodeId>> {
    (0..=guard::PX_FORWARD).map(|t| f.guards(t, 2)).collect()
}

/// Special token `kind` in the middle of `beside` in one pop, before every
/// test's guards; the marker then leaves, and a last object arrives.
/// Returns the tests that admitted the first pop, and the state.
fn mixed_pop(
    kind: usize,
    beside: &[TokKind],
    prim: u16,
    off: bool,
    s: Sabotage,
) -> (Vec<bool>, String) {
    let mut f = fix(off, s);
    let tests = every_test(&mut f);
    let special = special_tok(&mut f.m, kind);
    let mut t: Vec<Tok> = beside.iter().map(|k| f.m.tok(k.clone())).collect();
    t.insert(t.len() / 2, special);
    f.m.add(f.n, &t, prim);
    f.solve();
    let first = tests.iter().map(|d| f.holds(d) == 2).collect();
    let mut out = state(&f.m);
    f.m.leave_beside(special);
    f.solve();
    out += &state(&f.m);
    let last = toks(&mut f.m, 3000, 1);
    f.m.add_tok(f.n, last[0]);
    f.solve();
    (first, out + &state(&f.m))
}

/// What stands beside the special token: nothing, objects, constructors
/// that a failed `instanceof` narrows by, functions, and primitives.
fn mixes() -> Vec<(Vec<TokKind>, u16)> {
    let objects: Vec<TokKind> = (1000..1006).map(TokKind::ModNs).collect();
    let ctor = |ns| vec![TokKind::Builtin(ns)];
    vec![
        (vec![], 0),
        (objects.clone(), 0),
        (ctor(BuiltinNs::Array), 0),
        (ctor(BuiltinNs::Object), 0),
        (vec![TokKind::ObjectProto], 0),
        (vec![], prim::TRUE),
        (objects, prim::NULL | prim::NUM),
    ]
}

/// Rule GUARD-SPLIT: a delta with a value that is not plain gives, for
/// every test, the edges, reach masks and wakes it gives without the rule,
/// whatever stands beside the value.
#[test]
fn a_split_delta_decides_as_the_whole_one() {
    for (kind, name) in SPECIAL.iter().enumerate() {
        for (at, (beside, prim)) in mixes().iter().enumerate() {
            let on = mixed_pop(kind, beside, *prim, false, Sabotage::None);
            let off = mixed_pop(kind, beside, *prim, true, Sabotage::None);
            assert_eq!(on, off, "{name}, mix {at}");
        }
    }
}

/// The negative controls: a split that loses its special values differs
/// for each kind of them; one that takes them for plain ones differs for
/// each kind a guard treats apart from its test (a Proxy is decided by the
/// test alone: `a_proxy_beside_plain_values_keeps_its_own_verdict`).
#[test]
fn a_split_keeps_each_special_value() {
    let differs = |kind: usize, s: Sabotage| {
        mixes().iter().any(|(beside, prim)| {
            mixed_pop(kind, beside, *prim, false, s)
                != mixed_pop(kind, beside, *prim, true, Sabotage::None)
        })
    };
    for (kind, name) in SPECIAL.iter().enumerate() {
        assert!(
            differs(kind, Sabotage::SplitDrop),
            "{name}: guardsplit-drop"
        );
    }
    for kind in [0, 2, 5] {
        let name = SPECIAL[kind];
        assert!(
            differs(kind, Sabotage::SplitPlain),
            "{name}: guardsplit-plain"
        );
    }
}

/// A Proxy in one pop with plain values that all fail a test: the Proxy
/// admits both sides of a `typeof` test and "is no function"
/// (`Model::guard_admits`), so each guard is made for it alone, wherever it
/// stands. A Proxy that took the verdict of the values beside it would make
/// none. Its verdict is fixed like theirs, so `guardsplit-plain` changes
/// nothing for a Proxy: it only moves who asks.
#[test]
fn a_proxy_beside_plain_values_keeps_its_own_verdict() {
    let objects = vec![
        TokKind::ObjectProto,
        TokKind::Builtin(BuiltinNs::Math),
        TokKind::Builtin(BuiltinNs::Json),
        TokKind::Builtin(BuiltinNs::Reflect),
    ];
    let functions = vec![
        TokKind::BuiltinFn(crate::model::Native::Any),
        TokKind::Builtin(BuiltinNs::Array),
        TokKind::Builtin(BuiltinNs::Object),
        TokKind::Builtin(BuiltinNs::Date),
    ];
    let pop = |plain: &[TokKind], at: Option<usize>, test: u8, off: bool, s: Sabotage| {
        let mut f = fix(off, s);
        let dsts = f.guards(test, 12);
        let mut t: Vec<Tok> = plain.iter().map(|k| f.m.tok(k.clone())).collect();
        if let Some(at) = at {
            let proxy = special_tok(&mut f.m, 3);
            t.insert(at, proxy);
        }
        f.m.add(f.n, &t, 0);
        f.solve();
        (f.holds(&dsts), state(&f.m))
    };
    let cases = [
        (&objects, guard::TYPEOF_FN),
        (&objects, guard::NOT_TYPEOF_OBJ),
        (&functions, guard::TYPEOF_OBJ),
        (&functions, guard::NOT_TYPEOF_FN),
        (&functions, guard::NOT_CALLABLE),
    ];
    for (plain, test) in cases {
        let (alone, _) = pop(plain, None, test, false, Sabotage::None);
        assert_eq!(alone, 0, "test {test}: no plain value admits it");
        for at in 0..=plain.len() {
            let on = pop(plain, Some(at), test, false, Sabotage::None);
            assert_eq!(on.0, 12, "test {test}, Proxy at {at}");
            assert_eq!(on, pop(plain, Some(at), test, true, Sabotage::None));
            let dropped = pop(plain, Some(at), test, false, Sabotage::SplitDrop);
            assert_eq!(dropped.0, 0, "test {test}, Proxy at {at}: dropped");
        }
    }
}

/// `guards` guards of each of two tests, then `width` objects and a marker
/// in one pop: `TRUTHY` is admitted, `IS_TRUE` leaves its wakes.
fn split_work(guards: usize, width: u32, off: bool) -> (u64, String) {
    let mut f = fix(off, Sabotage::None);
    let truthy = f.guards(guard::TRUTHY, guards);
    let is_true = f.guards(guard::IS_TRUE, guards);
    let mk = beside_marker(&mut f.m, 500);
    let mut t = toks(&mut f.m, 1000, width);
    t.push(mk);
    f.m.add(f.n, &t, 0);
    let work = f.solve();
    assert_eq!((f.holds(&truthy), f.holds(&is_true)), (guards, 0));
    assert_eq!(f.m.beside_guard.get(&mk).map_or(0, Vec::len), guards);
    f.m.leave_beside(mk);
    f.solve();
    (work, state(&f.m))
}

/// One marker beside k objects under N guards: the work grows as k + N.
/// Without the rule each guard is charged the delta.
#[test]
fn one_marker_does_not_multiply_guards_by_tokens() {
    let (n, k) = (200usize, 200u32);
    let (w1, s1) = split_work(n, k, false);
    let (w2, _) = split_work(2 * n, 2 * k, false);
    let (off, s_off) = split_work(n, k, true);
    let product = 2 * n as u64 * k as u64;
    eprintln!("GUARDSPLIT n=2x{n} k={k} work={w1}; 2n 2k work={w2}; off {off}");
    assert!(w1 < product / 8, "2 x {n} guards, {k} tokens: work {w1}");
    assert!(
        w2 < 3 * w1,
        "twice the guards and tokens: {w2} against {w1}"
    );
    assert!(off >= product, "without the rule: {off}");
    assert_eq!(s1, s_off);
}
