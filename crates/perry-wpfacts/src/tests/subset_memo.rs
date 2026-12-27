//! Rule SUBSET-MEMO (`Model::subset_known`, `SetTable::subset_learn`): a
//! delivery from an interned set into an interned set known to hold all of
//! it is skipped for one probe of work. Cost only: every node's set is the
//! same with and without the memo. Each fixture names what it pins; the
//! negative controls are `submemo-stale` and `submemo-marker`. Rule
//! SUBSET-EDGE (`Model::subset_learn`): every clean delivery makes a pair,
//! whatever it carries; its negative controls are `submemo-dropped`,
//! `submemo-size`, `copyedge-foreign` and `copyedge-late`.

use super::copy_edge::{foreign_edge, late_member, set, sorted};
use super::*;
use crate::model::{Act, CopyEdgeSabotage, Model, NodeId, Tok, TokKind, TOP};
use crate::model::{FN_ACTIVE, FN_INERT, FN_LIVE};

fn toks(m: &mut Model, from: u32, n: u32) -> Vec<Tok> {
    (from..from + n).map(|i| m.tok(TokKind::ModNs(i))).collect()
}

/// A node label for the life of the test run.
fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn has(m: &Model, n: NodeId, t: Tok) -> bool {
    m.nodes[n as usize].pts.contains_tok(t)
}

/// Is (set of `a`, set of `b`) a learnt pair? `None`: not two interned sets.
fn known(m: &mut Model, a: NodeId, b: NodeId) -> Option<bool> {
    let (x, y) = (
        m.nodes[a as usize].pts.clone(),
        m.nodes[b as usize].pts.clone(),
    );
    m.sets.subset_known(&x, &y)
}

/// The work of `n` new edges, each from a node that holds a set A of
/// `width` members to a node that holds A and one more.
fn edges_work(n: usize, width: u32, off: bool) -> u64 {
    let mut m = copy_solver_model();
    m.sets.subset_off = off;
    let a = toks(&mut m, 1000, width);
    let one = m.tok(TokKind::ModNs(999));
    let mut pairs = Vec::new();
    for i in 0..n {
        let (s, d) = (
            m.node_l(leak(format!("s{i}"))),
            m.node_l(leak(format!("d{i}"))),
        );
        m.add(s, &a, 0);
        m.add(d, &a, 0);
        m.add_tok(d, one);
        pairs.push((s, d));
    }
    let before = m.work_total();
    for &(s, d) in &pairs {
        m.edge(s, d);
    }
    let work = m.work_total() - before;
    m.solve();
    for &(s, d) in &pairs {
        assert_eq!(m.nodes[s as usize].pts.len(), width as usize);
        assert_eq!(m.nodes[d as usize].pts.len(), width as usize + 1);
    }
    work
}

/// (1) Many edges between the same two sets: the set is sent once, every
/// later edge costs a probe. Twice the edges cost far less than one more
/// set each; without the memo every edge sends the set.
#[test]
fn an_edge_between_known_sets_costs_a_probe() {
    let (n, width) = (32usize, 200u32);
    let (w1, w2) = (edges_work(n, width, false), edges_work(2 * n, width, false));
    let sent = n as u64 * width as u64;
    eprintln!("SUBMEMO edges n={n} work={w1} 2n work={w2} (one set each: {sent})");
    assert!(w1 < sent / 4, "{n} edges: work {w1}");
    assert!(w2 - w1 < sent / 4, "{n} more edges: work {}", w2 - w1);
    let off = edges_work(n, width, true);
    assert!(
        off >= sent,
        "without the memo every edge sends the set: {off}"
    );
}

/// The node `b` after: a ⊆ b learnt at the edge a -> b, then `a` grows in
/// place (it holds its storage alone) and delivers the new member.
fn grown_in_place(stale: bool) -> (Model, NodeId, NodeId, Tok) {
    let mut m = copy_solver_model();
    m.sets.stale_id_sabotage = stale;
    let t = toks(&mut m, 900, 4);
    let (a, b, x) = (m.node_l("a"), m.node_l("b"), m.node_l("x"));
    m.add(a, &t[..2], 0);
    m.add(b, &t[..3], 0);
    m.edge(a, b);
    assert_eq!(known(&mut m, a, b), Some(true), "learnt at the edge");
    let before = m.nodes[a as usize].pts.set_id();
    m.add_tok(x, t[3]);
    m.edge(x, a);
    assert!(has(&m, a, t[3]));
    if !stale {
        assert_ne!(m.nodes[a as usize].pts.set_id(), before, "a new id");
        assert_eq!(known(&mut m, a, b), Some(false), "no pair for the new set");
    }
    m.solve();
    (m, a, b, t[3])
}

/// (2) A learnt pair is about content: the source's storage grows in place
/// and is a new set (a new id), so its new member is delivered. The
/// negative control keeps the id: the member is lost.
#[test]
fn a_set_grown_in_place_is_a_new_set() {
    let (m, _, b, t) = grown_in_place(false);
    assert!(has(&m, b, t), "the new member arrives");
    let (m, a, b, t) = grown_in_place(true);
    assert!(has(&m, a, t) && !has(&m, b, t), "submemo-stale loses it");
}

/// `d2` after an edge s2 -> d2 whose sets are a learnt pair, registered
/// while a member of both is a live parameter marker.
fn marker_edge(sabotage: bool) -> (Model, NodeId) {
    let mut m = copy_solver_model();
    m.submemo_marker_sabotage = sabotage;
    let t = toks(&mut m, 900, 3);
    let (mk, a, b) = (t[0], t[1], t[2]);
    let (s1, d1, s2, d2) = (
        m.node_l("s1"),
        m.node_l("d1"),
        m.node_l("s2"),
        m.node_l("d2"),
    );
    for s in [s1, s2] {
        m.add(s, &[mk, a], 0);
    }
    for d in [d1, d2] {
        m.add(d, &[mk, a, b], 0);
    }
    m.edge(s1, d1);
    assert_eq!(known(&mut m, s2, d2), Some(true), "one pair for equal sets");
    m.param_marker.insert(mk, (0, 0));
    assert!(m.crosses(d2, mk), "the marker crosses into storage (MRK)");
    m.edge(s2, d2);
    (m, d2)
}

/// (3) While a parameter marker is live no delivery is skipped: a token
/// the target holds can still cross into it as the target's own marker
/// (MRK), which marks the target as holding less than its sources. The
/// negative control skips the delivery: the target is not marked.
#[test]
fn a_live_marker_still_crosses_between_known_sets() {
    let (m, d2) = marker_edge(false);
    assert!(m.nodes[d2 as usize].dropped(), "the marker crossed");
    let (m, d2) = marker_edge(true);
    assert!(!m.nodes[d2 as usize].dropped(), "submemo-marker skips it");
}

/// (4) A target that leaves a token out is no superset: the pair is not
/// learnt. `d` holds ⊤, so the marker that reads as ⊤ stays out of it
/// (DECISIONS 42); `e` has no ⊤ and takes every token.
#[test]
fn a_target_that_leaves_a_token_out_is_not_learnt() {
    let mut m = copy_solver_model();
    let t = toks(&mut m, 900, 3);
    let (mk, a, c) = (t[0], t[1], t[2]);
    let (s, d, e) = (m.node_l("s"), m.node_l("d"), m.node_l("e"));
    m.set_marker_top(mk, "test");
    m.add(s, &[mk, a], 0);
    m.add(d, &[a, c], 0);
    m.add_tok(d, TOP);
    m.add(e, &[a, c], 0);
    m.edge(s, d);
    m.edge(s, e);
    assert!(has(&m, d, a) && !has(&m, d, mk), "left out beside ⊤");
    assert_eq!(known(&mut m, s, d), Some(false), "not learnt");
    assert!(has(&m, e, mk));
    assert_eq!(
        known(&mut m, s, e),
        Some(true),
        "learnt: e took every token"
    );
}

/// Every node's set after a graph of `nodes` nodes is built and solved in
/// three steps (xorshift edges and seeds), and (work, memo hits). Members
/// that reach a node over chains of different lengths come in several waves
/// within one solve: later ones are deltas of a set delivered before.
fn random_graph(seed: u64, off: bool) -> (Vec<Vec<Tok>>, u64, u64) {
    let mut m = copy_solver_model();
    m.sets.subset_off = off;
    let t = toks(&mut m, 2000, 70);
    let ns: Vec<NodeId> = (0..90).map(|i| m.node_l(leak(format!("n{i}")))).collect();
    let mut x = seed | 1;
    let mut next = |k: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % k as u64) as usize
    };
    // Thirds: a set A, A and a few more, anything.
    for (i, &n) in ns.iter().enumerate() {
        match i % 3 {
            0 => m.add(n, &t[..55], 0),
            1 => {
                m.add(n, &t[..55], 0);
                m.add(n, &t[55..58 + (i % 2)], 0);
            }
            _ => {
                let at = next(60);
                m.add(n, &t[at..at + 3], 0);
            }
        }
    }
    let waves = toks(&mut m, 3000, 36);
    for round in 0..3 {
        for _ in 0..120 {
            let (a, b) = (ns[next(ns.len())], ns[next(ns.len())]);
            if a != b {
                m.edge(a, b);
            }
        }
        for (i, wave) in waves[12 * round..12 * (round + 1)].chunks(2).enumerate() {
            let mut at = ns[3 * next(ns.len() / 3)];
            for hop in 0..=i {
                let c = m.node_l(leak(format!("c{round}.{i}.{hop}")));
                m.edge(c, at);
                at = c;
            }
            m.add(at, wave, 0);
        }
        if round < 2 {
            let (n, at) = (ns[next(ns.len())], next(70));
            m.add_tok(n, t[at]);
        }
        m.solve();
    }
    let sets = ns
        .iter()
        .map(|&n| m.nodes[n as usize].pts.to_sorted())
        .collect();
    (sets, m.work_total(), m.sets.subset_stats[1])
}

/// (5) Cost only: the same sets with and without the memo, on graphs with
/// cycles whose edges and seeds arrive in steps; the memo is used.
#[test]
fn the_memo_changes_no_set() {
    for seed in [3u64, 17, 4242, 99991] {
        let (on, work_on, hits) = random_graph(seed, false);
        let (off, work_off, none) = random_graph(seed, true);
        eprintln!("SUBMEMO graph seed={seed} work on={work_on} off={work_off} hits={hits}");
        assert_eq!(on, off, "seed {seed}");
        assert!(hits > 0 && none == 0, "seed {seed}: hits {hits} / {none}");
    }
}

/// The work of a second wave of `width` members that reaches `sources`
/// nodes of one set, each with an edge to the same 20 targets (which hold a
/// member of their own each), and every target's set.
fn second_wave(sources: usize, width: u32, off: bool) -> (u64, Vec<Vec<Tok>>) {
    let mut m = copy_solver_model();
    m.sets.subset_off = off;
    let t = toks(&mut m, 4000, 2 * width);
    let own = toks(&mut m, 5000, 20);
    let feed = m.node_l("feed");
    let targets: Vec<NodeId> = (0..20).map(|i| m.node_l(leak(format!("d{i}")))).collect();
    for (&d, &o) in targets.iter().zip(&own) {
        m.add_tok(d, o);
    }
    for i in 0..sources {
        let s = m.node_l(leak(format!("s{i}")));
        m.edge(feed, s);
        for &d in &targets {
            m.edge(s, d);
        }
    }
    m.add(feed, &t[..width as usize], 0);
    m.solve_fixpoint();
    let before = m.work_total();
    m.add(feed, &t[width as usize..], 0);
    m.solve_fixpoint();
    let work = m.work_total() - before;
    (work, targets.iter().map(|&d| set(&m, d)).collect())
}

/// (6) SUBSET-EDGE: many sources of one set take a second wave. The first
/// source's delivery of the wave (a delta) makes the pairs of the grown
/// sets, every other source costs a probe per target.
#[test]
fn a_delta_that_many_equal_sources_deliver_is_sent_once() {
    let (sources, width) = (40usize, 100u32);
    let (on, sets_on) = second_wave(sources, width, false);
    let (off, sets_off) = second_wave(sources, width, true);
    eprintln!("SUBEDGE wave work={on} without the memo={off}");
    assert_eq!(sets_on, sets_off);
    assert!(sets_on.iter().all(|s| s.len() == 2 * width as usize + 1));
    assert!(off >= sources as u64 * 20 * width as u64, "off: {off}");
    assert!(on < off / 8, "on: {on}, off: {off}");
}

/// Two new nodes with the sets of `a` and `b` and an edge between them:
/// what the second one lacks of the first one's set.
fn lost_between(m: &mut Model, a: NodeId, b: NodeId) -> Vec<Tok> {
    let (x, y) = (set(m, a), set(m, b));
    let (c, d) = (m.node_l("same as a"), m.node_l("same as b"));
    m.add(c, &x, 0);
    m.add(d, &y, 0);
    m.edge(c, d);
    let holds = set(m, d);
    x.into_iter().filter(|t| !holds.contains(t)).collect()
}

/// (7) A target that left a token out EARLIER takes a clean delta: it still
/// lacks that token, so there is no pair. (The marker is live no more when
/// the later edge comes: while it is, no pair is used at all.)
#[test]
fn a_target_that_left_a_token_out_earlier_is_not_learnt() {
    for (sabotage, pair) in [
        (CopyEdgeSabotage::None, false),
        (CopyEdgeSabotage::Dropped, true),
    ] {
        let mut m = copy_solver_model();
        m.copy_edge_sabotage = sabotage;
        let t = toks(&mut m, 900, 4);
        let (s, d) = (m.node_l("s"), m.node_l("d"));
        m.add(s, &t[..2], 0);
        m.add_tok(d, t[2]);
        m.param_marker.insert(t[0], (0, 0));
        m.edge(s, d);
        assert!(m.nodes[d as usize].dropped() && !has(&m, d, t[0]));
        m.param_marker.clear();
        m.add_tok(s, t[3]);
        m.solve_fixpoint();
        assert!(has(&m, d, t[3]) && !has(&m, d, t[0]));
        assert_eq!(known(&mut m, s, d), Some(pair), "{sabotage:?}");
        let lost = lost_between(&mut m, s, d);
        assert_eq!(!lost.is_empty(), pair, "{sabotage:?}: lost {lost:?}");
    }
}

/// (8) An edge an inert body set aside was never registered: a delta along
/// it makes no pair, the target lacks the older members.
#[test]
fn a_delta_along_an_unregistered_edge_is_not_learnt() {
    for (sabotage, pair) in [
        (CopyEdgeSabotage::None, false),
        (CopyEdgeSabotage::Foreign, true),
    ] {
        let mut m = copy_solver_model();
        m.copy_edge_sabotage = sabotage;
        let t = toks(&mut m, 900, 6);
        let (a, b) = (m.node_l("a"), m.node_l("b"));
        m.add(a, &t[..2], 0);
        m.add(b, &t[3..], 0);
        foreign_edge(&mut m, a, b);
        m.add_tok(a, t[2]);
        m.solve_fixpoint();
        assert_eq!(set(&m, b), sorted(t[2..].to_vec()));
        assert_eq!(known(&mut m, a, b), Some(pair), "{sabotage:?}");
        let lost = lost_between(&mut m, a, b);
        assert_eq!(!lost.is_empty(), pair, "{sabotage:?}: lost {lost:?}");
    }
}

/// (9) The popped node gains a member after the pop took its delta: the
/// delivery does not carry it, so there is no pair for the grown set.
/// `h` holds the target's set as it is right after that delivery.
#[test]
fn a_member_that_arrives_during_the_pop_makes_no_pair() {
    for (sabotage, pair) in [
        (CopyEdgeSabotage::None, false),
        (CopyEdgeSabotage::Late, true),
    ] {
        let mut m = copy_solver_model();
        m.copy_edge_sabotage = sabotage;
        let t = toks(&mut m, 900, 5);
        let (n, s, h) = (m.node_l("n"), m.node_l("s"), m.node_l("h"));
        m.add(n, &t[..2], 0);
        m.edge(n, s);
        m.add(s, &t[2..4], 0);
        let rest = late_member(&mut m, n, t[4]);
        m.add(h, &t[..4], 0);
        m.add_tok(h, rest);
        m.add_tok(n, rest);
        m.solve_fixpoint();
        assert!(has(&m, n, t[4]) && !has(&m, h, t[4]));
        // With the false pair the node's next pop skips `s` too.
        assert_eq!(!has(&m, s, t[4]), pair, "{sabotage:?}");
        assert_eq!(known(&mut m, n, h), Some(pair), "{sabotage:?}");
        let lost = lost_between(&mut m, n, h);
        assert_eq!(!lost.is_empty(), pair, "{sabotage:?}: lost {lost:?}");
    }
}

/// (10) An inert body's node delivers nothing, so it makes no pair before
/// the body activates; then its whole set is sent.
#[test]
fn an_inert_bodys_edge_is_not_learnt_before_it_activates() {
    let mut m = copy_solver_model();
    let t = toks(&mut m, 900, 5);
    m.act = Some(Act {
        inert: true,
        state: vec![FN_LIVE, FN_INERT],
        ..Default::default()
    });
    let (a, b) = (m.node_l("a"), m.node_l("b"));
    m.set_owner(a, 1);
    m.add(a, &t[..2], 0);
    m.add(b, &t[3..], 0);
    m.edge(a, b);
    m.add_tok(a, t[2]);
    m.solve_fixpoint();
    assert_eq!(set(&m, b), sorted(t[3..].to_vec()));
    assert_eq!(known(&mut m, a, b), Some(false));
    let act = m.act.as_mut().unwrap();
    act.state[1] = FN_ACTIVE;
    act.woken.push(1);
    m.solve_fixpoint();
    assert_eq!(set(&m, b), sorted(t.clone()));
    assert_eq!(known(&mut m, a, b), Some(true));
}

/// `d` after: `f` is popped with an escaped value, a plain one and a rest
/// array whose elements hold ⊤. ⊤ arrives at `f` after the pop took its
/// delta and the escaped value leaves the set: the delivery has as many
/// members as the set, and ⊤ is not among them.
fn exchanged_member(sabotage: CopyEdgeSabotage, off: bool) -> (Vec<Tok>, Vec<Tok>) {
    let mut m = copy_solver_model();
    m.sets.subset_off = off;
    m.copy_edge_sabotage = sabotage;
    let t = toks(&mut m, 900, 3);
    let r = m.reason("exchanged member test");
    m.escape(t[0], r);
    let (f, d) = (m.node_l("f"), m.node_l("d"));
    m.edge(f, d);
    m.add_tok(d, t[2]);
    m.solve_fixpoint();
    let rest = late_member(&mut m, f, TOP);
    m.add(f, &[t[0], t[1], rest], 0);
    m.solve();
    assert_eq!(set(&m, f), sorted(vec![t[1], rest, TOP]));
    (set(&m, d), sorted(vec![t[1], t[2], rest, TOP]))
}

/// (11) A delivery of the set's size is not the set when a member was
/// exchanged after the pop took its delta: it makes no pair, and the next
/// pop delivers the member that came in. The negative control goes by the
/// size: the target loses ⊤.
#[test]
fn a_member_exchanged_during_the_pop_makes_no_pair() {
    for off in [true, false] {
        let (got, want) = exchanged_member(CopyEdgeSabotage::None, off);
        assert_eq!(got, want, "memo off: {off}");
    }
    let (got, _) = exchanged_member(CopyEdgeSabotage::Size, false);
    assert!(!got.contains(&TOP), "submemo-size loses ⊤");
}
