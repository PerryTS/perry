//! Rule SUBSET-MEMO (`Model::subset_known`, `SetTable::subset_learn`): a
//! delivery from an interned set into an interned set known to hold all of
//! it is skipped for one probe of work. Cost only: every node's set is the
//! same with and without the memo. Each fixture names what it pins; the
//! negative controls are `submemo-stale` and `submemo-marker`.

use super::*;
use crate::model::{Model, NodeId, Tok, TokKind, TOP};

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
/// three steps (xorshift edges and seeds), and (work, memo hits).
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
    for round in 0..3 {
        for _ in 0..120 {
            let (a, b) = (ns[next(ns.len())], ns[next(ns.len())]);
            if a != b {
                m.edge(a, b);
            }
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
