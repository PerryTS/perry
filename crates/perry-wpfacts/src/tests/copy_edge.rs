//! The copy edges' invariant (`Model::rest_was_sent`): during a pop the
//! target of an edge holds every member of the source that the pop does not
//! deliver to it. `try_copy_delivery` lets a target adopt the source's set
//! on it, by cardinality alone. It fails in two places, and there the
//! target must keep its own members: an edge an inert body set aside, and a
//! member that arrived after the pop took its delta. The negative controls
//! are `copyedge-foreign` and `copyedge-late`.
//!
//! A third place is closed by the solve loop: a body that was inert and is
//! activated registers the edges it made only in `Model::wake_activated`,
//! so no node is popped while such a body waits (`copyedge-woken`).

use super::*;
use crate::model::{
    Act, CopyEdgeSabotage, FN_ACTIVE, FN_INERT, FN_LIVE, Model, NO_FN, NodeId, Tok, TokKind,
    WlOrder,
};

pub(super) fn toks(m: &mut Model, from: u32, n: u32) -> Vec<Tok> {
    (from..from + n).map(|i| m.tok(TokKind::ModNs(i))).collect()
}

pub(super) fn set(m: &Model, n: NodeId) -> Vec<Tok> {
    m.nodes[n as usize].pts.to_sorted()
}

pub(super) fn sorted(mut v: Vec<Tok>) -> Vec<Tok> {
    v.sort_unstable();
    v
}

/// The edge a -> b made while generation is in the inert body 1, between
/// two observation nodes that body does not own: it stays in the graph,
/// unregistered (`Model::detach_foreign`).
pub(super) fn foreign_edge(m: &mut Model, a: NodeId, b: NodeId) {
    m.act = Some(Act {
        inert: true,
        state: vec![FN_LIVE, FN_INERT],
        ..Default::default()
    });
    m.cur_fn = 1;
    m.edge(a, b);
    m.cur_fn = NO_FN;
    for n in [a, b] {
        m.nodes[n as usize].obs = true;
    }
    m.detach_foreign();
    assert!(m.nodes[a as usize].succ.contains(&b), "the edge stays");
    assert!(m.act.as_ref().unwrap().foreign_edges.contains(&(a, b)));
}

/// A rest array whose elements read by `shift()` go to `n`, a node other
/// code shares: once the array arrives at `n`, every element does
/// (`Model::rest_front_arrived`), after the pop took its delta.
pub(super) fn late_member(m: &mut Model, n: NodeId, late: Tok) -> Tok {
    let tm = 0;
    m.rest_param_tmpls.insert(tm);
    let rest = m.tok(TokKind::Obj(tm, crate::model::NO_CTX));
    let elems = m.node_l("rest elements");
    m.field_any.insert(rest, elems);
    m.add_tok(elems, late);
    m.rest_front_reads.entry(rest).or_default().push(n);
    m.rest_front_watch(n, NO_FN);
    rest
}

/// `b` holds two members of its own and gets an unregistered edge from
/// `a`, which holds two others; then `a` gains one. What `b` holds after,
/// and what it must hold.
fn foreign_adoption(sabotage: CopyEdgeSabotage) -> (Vec<Tok>, Vec<Tok>) {
    let mut m = copy_solver_model();
    m.copy_edge_sabotage = sabotage;
    let t = toks(&mut m, 900, 5);
    let (a, b) = (m.node_l("a"), m.node_l("b"));
    m.add(a, &t[..2], 0);
    m.add(b, &t[3..], 0);
    foreign_edge(&mut m, a, b);
    m.add_tok(a, t[2]);
    m.solve();
    (set(&m, b), sorted(t[2..].to_vec()))
}

#[test]
fn a_target_of_an_unregistered_edge_keeps_its_members() {
    let (got, want) = foreign_adoption(CopyEdgeSabotage::None);
    assert_eq!(got, want);
    let (got, want) = foreign_adoption(CopyEdgeSabotage::Foreign);
    assert_ne!(got, want, "copyedge-foreign loses the target's members");
}

/// `s` holds what `n` holds and one member of its own; the rest array that
/// arrives at `n` brings one more member while `n` is popped.
fn late_adoption(sabotage: CopyEdgeSabotage) -> (Vec<Tok>, Vec<Tok>) {
    let mut m = copy_solver_model();
    m.copy_edge_sabotage = sabotage;
    let t = toks(&mut m, 900, 4);
    let (n, s) = (m.node_l("n"), m.node_l("s"));
    m.add(n, &t[..2], 0);
    m.edge(n, s);
    m.add_tok(s, t[2]);
    let rest = late_member(&mut m, n, t[3]);
    m.add_tok(n, rest);
    m.solve();
    assert_eq!(set(&m, n), sorted(vec![t[0], t[1], t[3], rest]));
    (set(&m, s), sorted(vec![t[0], t[1], t[2], t[3], rest]))
}

#[test]
fn a_member_that_arrives_during_the_pop_takes_no_targets_place() {
    let (got, want) = late_adoption(CopyEdgeSabotage::None);
    assert_eq!(got, want);
    let (got, want) = late_adoption(CopyEdgeSabotage::Late);
    assert_ne!(got, want, "copyedge-late loses the target's own member");
}

/// Node `a` of the inert body 1 holds two members and made its edge to `b`
/// (two members of its own) while inert. A fill then activates the body
/// and gives `a` one more member. What `b` holds after, what it must hold,
/// and the pops of `a` before its body's wake.
fn woken_adoption(sabotage: CopyEdgeSabotage) -> (Vec<Tok>, Vec<Tok>, u64) {
    let mut m = copy_solver_model();
    m.copy_edge_sabotage = sabotage;
    let t = toks(&mut m, 900, 5);
    let (a, b) = (m.node_l("a"), m.node_l("b"));
    m.act = Some(Act {
        inert: true,
        state: vec![FN_LIVE, FN_INERT],
        ..Default::default()
    });
    m.set_owner(a, 1);
    // `a` is the last node on the worklist: the first one LIFO pops.
    m.wl_order = WlOrder::Lifo;
    m.add(b, &t[3..], 0);
    m.add(a, &t[..2], 0);
    m.cur_fn = 1;
    m.edge(a, b);
    m.cur_fn = NO_FN;
    assert!(
        m.nodes[b as usize].pts.len() == 2,
        "an inert body's node sends nothing"
    );
    let late = t[2];
    m.after_fill = Some(Box::new(move |m: &mut Model| {
        // `Model::activate` of an inert body.
        let act = m.act.as_mut().unwrap();
        act.state[1] = FN_ACTIVE;
        act.woken.push(1);
        m.add_tok(a, late);
    }));
    m.solve();
    (set(&m, b), sorted(t.clone()), m.unwoken_pops)
}

#[test]
fn a_node_is_popped_only_after_its_bodys_edges_are_registered() {
    let (got, want, pops) = woken_adoption(CopyEdgeSabotage::None);
    assert_eq!((got, pops), (want, 0));
    // The suite run in one fixed order (`PERRY_FACTS_TEST_ORDER`) may pop
    // another node first.
    if WlOrder::test_override().is_some() {
        return;
    }
    let (got, want, pops) = woken_adoption(CopyEdgeSabotage::Woken);
    assert_eq!(pops, 1, "copyedge-woken pops the node before the wake");
    assert_ne!(got, want, "copyedge-woken loses the target's own members");
}

#[test]
fn a_node_that_dropped_an_escaped_value_keeps_its_own_set() {
    use crate::model::{TOP, TokKind};
    let mut m = copy_solver_model();
    let escaped = m.tok(TokKind::ModNs(900));
    let a = m.tok(TokKind::ModNs(901));
    let b = m.tok(TokKind::ModNs(902));
    let (s, d, e) = (m.node_l("s"), m.node_l("d"), m.node_l("e"));
    let r = m.reason("escape before delivery");
    m.escape(escaped, r);
    m.add(s, &[escaped, a], 0);
    m.add_tok(d, TOP);
    m.edge(s, d);
    m.edge(s, e);
    m.solve();
    let has = |m: &crate::model::Model, n, t| m.nodes[n as usize].pts.contains_tok(t);
    assert!(
        has(&m, d, TOP) && has(&m, d, a) && !has(&m, d, escaped),
        "copy_to"
    );
    assert!(
        has(&m, e, escaped) && has(&m, e, a),
        "no ⊤ beside: delivered"
    );
    m.add_tok(s, b);
    m.solve();
    assert!(has(&m, d, TOP) && has(&m, d, b), "try_copy_delivery");
}

#[test]
fn a_delivery_drops_a_value_that_escapes_before_it_arrives() {
    use crate::model::{TOP, TokKind};
    let mut m = copy_solver_model();
    let escaped = m.tok(TokKind::ModNs(900));
    let a = m.tok(TokKind::ModNs(901));
    let (x, s, d) = (m.node_l("x"), m.node_l("s"), m.node_l("d"));
    m.add(s, &[a], 0);
    m.add_tok(s, TOP);
    m.edge(s, d);
    m.edge(x, s);
    let r = m.reason("escape during delivery");
    m.sink_node(x, r);
    m.solve();
    m.add(x, &[escaped], 0);
    m.solve();
    let has = |m: &crate::model::Model, n, t| m.nodes[n as usize].pts.contains_tok(t);
    assert!(m.is_escaped_writer(escaped));
    assert!(
        has(&m, d, TOP) && has(&m, d, a) && !has(&m, d, escaped),
        "left out beside ⊤"
    );
}
