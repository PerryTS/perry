//! Rule OFFERED (`Model::offered_known`, `Model::offered_learn`): a set
//! whose every member was offered to a node before is not offered to that
//! node again; the registration costs a probe. Cost only: every node's set
//! and `dropped` mark are the same with and without the rule. Each fixture
//! names what it pins. Negative controls: `offered-stale` (a set grown in
//! place keeps its id), `offered-marker` (asked while a parameter marker is
//! live), `offered-other-node` (a record keyed by the target's set),
//! `offered-epoch` (a ⊤ holder that left nothing out answers whatever
//! happened since the record) and `offered-pop-late` (a pop asks and learns
//! although the node's set changed after the pop took its delta).

use super::copy_edge::{late_member, set, sorted};
use super::*;
use crate::model::{prim, Model, NodeId, Tok, TokKind, TOP};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Arm {
    On,
    Off,
    Stale,
    Marker,
    OtherNode,
    Epoch,
    PopLate,
}

fn model(arm: Arm) -> Model {
    let mut m = copy_solver_model();
    // Rule SUBSET-MEMO is off: these fixtures pin rule OFFERED alone.
    m.sets.subset_off = true;
    m.sets.offered_off = arm == Arm::Off;
    m.sets.stale_id_sabotage = arm == Arm::Stale;
    m.offered_marker_sabotage = arm == Arm::Marker;
    m.offered_node_sabotage = arm == Arm::OtherNode;
    m.offered_epoch_sabotage = arm == Arm::Epoch;
    m.offered_pop_sabotage = arm == Arm::PopLate;
    m
}

fn toks(m: &mut Model, from: u32, n: u32) -> Vec<Tok> {
    (from..from + n).map(|i| m.tok(TokKind::ModNs(i))).collect()
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn escape_all(m: &mut Model, ts: &[Tok]) {
    let r = m.reason("offered memo test");
    for &t in ts {
        m.escape(t, r);
    }
}

/// What the readers of node `n` see: its members and its `dropped` mark.
fn state(m: &Model, n: NodeId) -> (Vec<Tok>, bool) {
    (set(m, n), m.nodes[n as usize].dropped())
}

fn hits(m: &Model) -> u64 {
    m.sets.offered_stats[1]
}

/// `n` nodes hold one set of `k` escaped values; each gets an edge to one
/// node that holds ⊤ (every member is left out there). The work of the
/// registrations, and the target after the solve.
fn beside_top(n: usize, k: u32, arm: Arm) -> (u64, (Vec<Tok>, bool)) {
    let mut m = model(arm);
    let a = toks(&mut m, 1000, k);
    escape_all(&mut m, &a);
    let d = m.node_l("d");
    m.add_tok(d, TOP);
    let sources: Vec<NodeId> = (0..n).map(|i| m.node_l(leak(format!("s{i}")))).collect();
    for &s in &sources {
        m.add(s, &a, 0);
    }
    let before = m.work_total();
    for &s in &sources {
        m.edge(s, d);
    }
    let work = m.work_total() - before;
    m.solve();
    m.later_epoch_check();
    (work, state(&m, d))
}

/// (1) Rule 1, the cost: a set offered again and again to a node that
/// holds ⊤ and leaves every member out. Today each edge sends the set
/// (work grows with edges x members); with the rule the set is sent once
/// and every later edge costs a probe. Same target either way.
#[test]
fn a_set_left_out_beside_top_is_offered_once() {
    let (n, k) = (40usize, 200u32);
    let (on1, s1) = beside_top(n, k, Arm::On);
    let (on2, s2) = beside_top(2 * n, k, Arm::On);
    let (off1, t1) = beside_top(n, k, Arm::Off);
    let (off2, t2) = beside_top(2 * n, k, Arm::Off);
    eprintln!("OFFERED beside-top n={n} k={k} on={on1}/{on2} off={off1}/{off2}");
    assert_eq!(s1, (vec![TOP], true));
    assert!(s1 == s2 && s1 == t1 && s1 == t2);
    assert!(off2 - off1 >= n as u64 * k as u64, "off: {off1} -> {off2}");
    assert!(on2 - on1 <= 4 * n as u64, "on: {on1} -> {on2}");
    assert!(on1 < off1 / 8, "on {on1}, off {off1}");
}

/// A target without ⊤ that takes a set, grows, and is offered the set again
/// by `n` other nodes: the work of those registrations, and the target.
fn grown_target(n: usize, k: u32, arm: Arm) -> (u64, (Vec<Tok>, bool)) {
    let mut m = model(arm);
    let a = toks(&mut m, 1000, k);
    let own = toks(&mut m, 5000, 2);
    let (first, d) = (m.node_l("first"), m.node_l("d"));
    m.add(first, &a, 0);
    m.add_tok(d, own[0]);
    m.edge(first, d);
    m.add_tok(d, own[1]);
    let sources: Vec<NodeId> = (0..n).map(|i| m.node_l(leak(format!("s{i}")))).collect();
    for &s in &sources {
        m.add(s, &a, 0);
    }
    let before = m.work_total();
    for &s in &sources {
        m.edge(s, d);
    }
    let work = m.work_total() - before;
    m.solve();
    (work, state(&m, d))
}

/// (2) Rule 2: the record is about the node, so it still answers after the
/// target grew (a pair of set ids is lost at every growth).
#[test]
fn a_target_that_grew_is_not_offered_the_set_again() {
    let (n, k) = (30usize, 150u32);
    let (on, s) = grown_target(n, k, Arm::On);
    let (off, t) = grown_target(n, k, Arm::Off);
    eprintln!("OFFERED grown-target on={on} off={off}");
    assert_eq!(s, t);
    assert_eq!(s.0.len(), k as usize + 2);
    assert!(off >= n as u64 * k as u64, "off: {off}");
    assert!(on <= 4 * n as u64, "on: {on}");
}

/// The target after: a record made while the target had no ⊤, then ⊤
/// arrives (the escaped member leaves), then the set is offered again.
fn top_after_record(arm: Arm) -> ((Vec<Tok>, bool), u64) {
    let mut m = model(arm);
    let a = toks(&mut m, 900, 3);
    escape_all(&mut m, &a[..1]);
    let (s1, s2, d) = (m.node_l("s1"), m.node_l("s2"), m.node_l("d"));
    m.add(s1, &a, 0);
    m.add(s2, &a, 0);
    m.edge(s1, d);
    assert!(set(&m, d) == set(&m, s1) && !m.nodes[d as usize].dropped());
    m.add_tok(d, TOP);
    assert!(m.nodes[d as usize].dropped(), "the escaped member left");
    let before = hits(&m);
    m.edge(s2, d);
    let hit = hits(&m) - before;
    m.solve();
    m.later_epoch_check();
    (state(&m, d), hit)
}

/// (3) ⊤ arrives after the record and prunes an escaped member: the second
/// offer would leave that member out again and add nothing, the mark is
/// set. Skipped, same target.
#[test]
fn top_arriving_after_the_record_keeps_it_true() {
    let (on, hit) = top_after_record(Arm::On);
    let (off, _) = top_after_record(Arm::Off);
    assert_eq!(on, off);
    assert_eq!(hit, 1, "the second offer is skipped");
    assert!(on.1 && on.0.len() == 3 && on.0.contains(&TOP));
}

/// The target after: a set is listed beside ⊤, a member escapes, the solve
/// prunes it (`prune_late_escaped`), the set is offered again.
fn escape_after_arrival(arm: Arm) -> ((Vec<Tok>, bool), u64) {
    let mut m = model(arm);
    let a = toks(&mut m, 900, 3);
    let (s1, s2, d) = (m.node_l("s1"), m.node_l("s2"), m.node_l("d"));
    m.add_tok(d, TOP);
    m.add(s1, &a, 0);
    m.add(s2, &a, 0);
    m.edge(s1, d);
    assert!(!m.nodes[d as usize].dropped() && set(&m, d).len() == 4);
    escape_all(&mut m, &a[..1]);
    // (`Model::solve` would end the solve and drop the set ids.)
    m.solve_fixpoint();
    assert!(m.nodes[d as usize].dropped() && set(&m, d).len() == 3);
    let before = hits(&m);
    m.edge(s2, d);
    let hit = hits(&m) - before;
    m.solve();
    m.later_epoch_check();
    (state(&m, d), hit)
}

/// (4) A member escapes after it arrived and is pruned: offered again it is
/// left out again. Skipped, same target.
#[test]
fn a_member_pruned_after_arrival_is_not_offered_again() {
    let (on, hit) = escape_after_arrival(Arm::On);
    let (off, _) = escape_after_arrival(Arm::Off);
    assert_eq!(on, off);
    assert_eq!(hit, 1);
    assert!(on.1 && on.0.len() == 3);
}

/// The three events after which a second offer still has an effect at a ⊤
/// holder that left nothing out: its `dropped` mark. The target right after
/// the second offer (no solve between: no prune).
fn mark_case(case: u8, arm: Arm) -> (Vec<Tok>, bool) {
    let mut m = model(arm);
    let a = toks(&mut m, 900, 2);
    let (s1, s2, d) = (m.node_l("s1"), m.node_l("s2"), m.node_l("d"));
    m.add(s1, &a, 0);
    m.add(s2, &a, 0);
    match case {
        // (a) a member listed beside ⊤ starts to read as ⊤ (a marker).
        0 => {
            m.add_tok(d, TOP);
            m.edge(s1, d);
            m.set_marker_top(a[0], "test");
        }
        // (b) a member listed beside ⊤ escapes, and no prune runs.
        1 => {
            m.add_tok(d, TOP);
            m.edge(s1, d);
            escape_all(&mut m, &a[..1]);
        }
        // (c) a marker that reads as ⊤ is listed without ⊤; ⊤ arrives.
        _ => {
            m.set_marker_top(a[0], "test");
            m.edge(s1, d);
            m.add_tok(d, TOP);
        }
    }
    assert!(!m.nodes[d as usize].dropped() && set(&m, d).len() == 3);
    m.edge(s2, d);
    m.later_epoch_check();
    state(&m, d)
}

/// (5) After each of the three events the offer is made as before: the
/// target is marked as holding less than its sources. The negative control
/// `offered-epoch` skips it and loses the mark (the flag itself is what the
/// readers after the solve take).
#[test]
fn an_event_beside_top_makes_the_offer_again() {
    for case in 0..3u8 {
        let on = mark_case(case, Arm::On);
        assert_eq!(on, mark_case(case, Arm::Off), "case {case}");
        assert!(on.1, "case {case}: the second offer marks the target");
        let bad = mark_case(case, Arm::Epoch);
        assert!(!bad.1, "case {case}: offered-epoch loses the mark");
        assert_eq!(on.0, bad.0);
    }
}

/// Both orders in which two sources of one set take a new member, before a
/// third node with the grown set is wired to the same target.
fn growth(first: usize, top: bool, arm: Arm) -> Vec<(Vec<Tok>, bool)> {
    let mut m = model(arm);
    let a = toks(&mut m, 900, 5);
    if top {
        escape_all(&mut m, &a[..2]);
    }
    let d = m.node_l("d");
    if top {
        m.add_tok(d, TOP);
    }
    let x = [m.node_l("x0"), m.node_l("x1")];
    let s = [m.node_l("s0"), m.node_l("s1")];
    for i in 0..2 {
        m.add(s[i], &a[..3], 0);
        m.edge(x[i], s[i]);
        m.edge(s[i], d);
    }
    m.solve_fixpoint();
    m.add_tok(x[first], a[3]);
    m.solve_fixpoint();
    m.add_tok(x[1 - first], a[3]);
    m.add_tok(x[1 - first], a[4]);
    m.solve_fixpoint();
    let late = m.node_l("late");
    m.add(late, &a[..4], 0);
    m.edge(late, d);
    let last = m.node_l("last");
    m.add(last, &a, 0);
    m.edge(last, d);
    m.solve();
    m.later_epoch_check();
    vec![state(&m, d), state(&m, s[0]), state(&m, s[1])]
}

/// (6) Source growth in both orders, with and without ⊤ at the target: a
/// grown source is a new set (a new id), so its new member is delivered.
#[test]
fn sources_growing_in_either_order_give_the_same_target() {
    for top in [false, true] {
        let want = growth(0, top, Arm::Off);
        for first in 0..2 {
            let (on, off) = (growth(first, top, Arm::On), growth(first, top, Arm::Off));
            assert_eq!(on, off, "first {first} top {top}");
            assert_eq!(on[0], want[0], "first {first} top {top}");
        }
        let n = if top { 4 } else { 5 };
        assert_eq!(want[0].0.len(), n, "top {top}");
    }
}

/// `d` after: the set of `a` is offered to it, `a` grows in place (it holds
/// its storage alone), `a` is offered again.
fn grown_in_place(arm: Arm) -> (Model, NodeId, Tok) {
    let mut m = model(arm);
    let t = toks(&mut m, 900, 4);
    let (a, d, x) = (m.node_l("a"), m.node_l("d"), m.node_l("x"));
    m.add(a, &t[..2], 0);
    m.add_tok(d, t[2]);
    m.register_copy(a, d);
    m.add_tok(x, t[3]);
    m.edge(x, a);
    assert!(m.nodes[a as usize].pts.contains_tok(t[3]));
    m.register_copy(a, d);
    (m, d, t[3])
}

/// (7) A record names a content: the grown source is a new set and its new
/// member is delivered. `offered-stale` keeps the id: the member is lost.
#[test]
fn a_source_grown_in_place_is_offered() {
    let (m, d, t) = grown_in_place(Arm::On);
    assert!(m.nodes[d as usize].pts.contains_tok(t));
    let (m, d, t) = grown_in_place(Arm::Stale);
    assert!(
        !m.nodes[d as usize].pts.contains_tok(t),
        "offered-stale loses it"
    );
}

/// `d` after a second offer of a recorded set, made while a member of it
/// is a live parameter marker.
fn marker_live(arm: Arm) -> (Vec<Tok>, bool) {
    let mut m = model(arm);
    let t = toks(&mut m, 900, 3);
    let (mk, a, b) = (t[0], t[1], t[2]);
    let (s1, s2, d) = (m.node_l("s1"), m.node_l("s2"), m.node_l("d"));
    m.add(s1, &[mk, a], 0);
    m.add(s2, &[mk, a], 0);
    m.add(d, &[mk, a, b], 0);
    m.edge(s1, d);
    m.param_marker.insert(mk, (0, 0));
    assert!(m.crosses(d, mk), "the marker crosses into storage (MRK)");
    m.edge(s2, d);
    state(&m, d)
}

/// (8) While a parameter marker is live nothing is skipped: the marker
/// crosses into the target as the target's own marker and marks it.
/// `offered-marker` skips the offer: no mark.
#[test]
fn a_live_marker_still_crosses_into_an_offered_node() {
    let on = marker_live(Arm::On);
    assert_eq!(on, marker_live(Arm::Off));
    assert!(on.1, "the marker crossed");
    let bad = marker_live(Arm::Marker);
    assert!(!bad.1, "offered-marker skips it");
    assert_ne!(on.0, bad.0, "the target's own marker is not listed");
}

/// Two nodes with one set {⊤, x, y}; a set of escaped values is offered to
/// the first, then to the second. The second node after.
fn other_node(arm: Arm) -> (Vec<Tok>, bool) {
    let mut m = model(arm);
    let a = toks(&mut m, 900, 2);
    let own = toks(&mut m, 5000, 2);
    escape_all(&mut m, &a);
    let (s, d1, d2) = (m.node_l("s"), m.node_l("d1"), m.node_l("d2"));
    m.add(s, &a, 0);
    for d in [d1, d2] {
        m.add(d, &own, 0);
        m.add_tok(d, TOP);
    }
    assert_eq!(
        m.nodes[d1 as usize].pts.set_id(),
        m.nodes[d2 as usize].pts.set_id()
    );
    assert!(m.nodes[d1 as usize].pts.set_id().is_some());
    m.edge(s, d1);
    assert!(m.nodes[d1 as usize].dropped() && !m.nodes[d2 as usize].dropped());
    m.edge(s, d2);
    state(&m, d2)
}

/// (9) A record is about the node that was offered the set, not about a
/// content: a second node with the same set was never offered it and its
/// mark is not set. `offered-other-node` keys by the target's set and
/// loses the second node's mark.
#[test]
fn a_record_is_about_the_node_not_its_set() {
    let on = other_node(Arm::On);
    assert_eq!(on, other_node(Arm::Off));
    assert!(on.1, "the second node left the members out too");
    assert!(
        !other_node(Arm::OtherNode).1,
        "offered-other-node loses the mark"
    );
}

/// (10) A mode that records every arrival skips none.
#[test]
fn a_recording_mode_skips_no_offer() {
    let mut m = model(Arm::On);
    m.relations = Some(Vec::new());
    let a = toks(&mut m, 900, 3);
    let own = toks(&mut m, 5000, 1);
    let (s1, s2, d) = (m.node_l("s1"), m.node_l("s2"), m.node_l("d"));
    m.add(s1, &a, 0);
    m.add(s2, &a, 0);
    m.add_tok(d, own[0]);
    let before = m.work_total();
    m.edge(s1, d);
    m.edge(s2, d);
    assert!(m.work_total() - before >= 6);
    assert_eq!(m.sets.offered_stats, [0; 5]);
}

/// Hits made at pops.
fn pop_hits(m: &Model) -> u64 {
    m.sets.offered_stats[4]
}

/// `n` fields, each wired to one reader that holds ⊤ while the fields hold
/// `before` members (0: they are empty); then all take the same `k` escaped
/// values, a Number and a String. The work of the pops, the reader, and the
/// hits at pops.
fn many_fields(n: usize, k: u32, before: usize, arm: Arm) -> (u64, (Vec<Tok>, bool), u64) {
    let mut m = model(arm);
    let a = toks(&mut m, 1000, k);
    escape_all(&mut m, &a);
    let d = m.node_l("d");
    m.add_tok(d, TOP);
    let first = m.node_l("first");
    let fields: Vec<NodeId> = (0..n).map(|i| m.node_l(leak(format!("f{i}")))).collect();
    m.edge(first, d);
    for &f in &fields {
        m.add(f, &a[..before], 0);
        m.edge(f, d);
    }
    m.solve_fixpoint();
    m.add(first, &a, 0);
    m.solve_fixpoint();
    let hits = pop_hits(&m);
    for &f in &fields {
        m.add(f, &a, prim::NUM | prim::STR);
    }
    let work = m.work_total();
    m.solve_fixpoint();
    let (work, hits) = (m.work_total() - work, pop_hits(&m) - hits);
    assert_eq!(m.nodes[d as usize].prim, prim::NUM | prim::STR, "{arm:?}");
    m.solve();
    m.later_epoch_check();
    (work, state(&m, d), hits)
}

/// (11) A pop asks too: one set stored into many fields goes to their
/// common reader once. The delta may be the whole set or a part of it (the
/// fields held some members before). Without the rule the work grows with
/// fields x members. Numbers and Strings of the delivery still arrive.
#[test]
fn a_set_popped_at_many_fields_is_delivered_once() {
    let (n, k) = (40usize, 200u32);
    for before in [0usize, 50] {
        let part = k as u64 - before as u64;
        let (on1, s1, h1) = many_fields(n, k, before, Arm::On);
        let (on2, s2, h2) = many_fields(2 * n, k, before, Arm::On);
        let (off1, t1, _) = many_fields(n, k, before, Arm::Off);
        let (off2, t2, g2) = many_fields(2 * n, k, before, Arm::Off);
        eprintln!("OFFERED pops before={before} on={on1}/{on2} off={off1}/{off2}");
        assert_eq!(s1, (vec![TOP], true));
        assert!(s1 == s2 && s1 == t1 && s1 == t2);
        assert_eq!((h1, h2, g2), (n as u64, 2 * n as u64, 0));
        assert!(off2 - off1 >= n as u64 * part, "off: {off1} -> {off2}");
        assert!(on2 - on1 <= 6 * n as u64, "on: {on1} -> {on2}");
    }
}

/// `f` holds a set that was offered to `d`, takes two members more, and is
/// popped again. `d` holds a member of its own (no adoption).
fn grown_between_pops(top: bool, arm: Arm) -> ((Vec<Tok>, bool), Tok) {
    let mut m = model(arm);
    let t = toks(&mut m, 900, 5);
    let (f, d) = (m.node_l("f"), m.node_l("d"));
    m.add_tok(d, t[2]);
    if top {
        m.add_tok(d, TOP);
    }
    m.edge(f, d);
    m.add(f, &t[..2], 0);
    m.solve_fixpoint();
    m.add(f, &t[3..], 0);
    m.solve_fixpoint();
    (state(&m, d), t[3])
}

/// (12) The set grows between two pops: it is a new set, its new members
/// are delivered. `offered-stale` answers from the old set's record and
/// loses them.
#[test]
fn a_set_grown_between_two_pops_is_delivered() {
    for top in [false, true] {
        let (on, t) = grown_between_pops(top, Arm::On);
        assert_eq!(on, grown_between_pops(top, Arm::Off).0, "top {top}");
        assert!(on.0.contains(&t));
        let (bad, t) = grown_between_pops(top, Arm::Stale);
        assert!(!bad.0.contains(&t), "top {top}: offered-stale loses it");
    }
}

/// `d` holds ⊤ and the members of a set it left nothing out of; one of them
/// starts to read as ⊤; a second field takes the set and is popped.
fn mark_at_pop(arm: Arm) -> (Vec<Tok>, bool) {
    let mut m = model(arm);
    let a = toks(&mut m, 900, 3);
    let (f1, f2, d) = (m.node_l("f1"), m.node_l("f2"), m.node_l("d"));
    m.add_tok(d, TOP);
    m.edge(f1, d);
    m.edge(f2, d);
    m.add(f1, &a, 0);
    m.solve_fixpoint();
    assert!(!m.nodes[d as usize].dropped() && set(&m, d).len() == 4);
    m.set_marker_top(a[0], "test");
    m.add(f2, &a, 0);
    m.solve_fixpoint();
    m.later_epoch_check();
    state(&m, d)
}

/// (13) The epoch at a pop: the second field's delivery marks the reader.
/// `offered-epoch` skips it and loses the mark.
#[test]
fn an_event_between_two_pops_makes_the_delivery_again() {
    let on = mark_at_pop(Arm::On);
    assert_eq!(on, mark_at_pop(Arm::Off));
    assert!(on.1);
    assert!(!mark_at_pop(Arm::Epoch).1, "offered-epoch loses the mark");
}

/// `d` holds a set; a second field with that set is popped while a member
/// of it is a live parameter marker.
fn marker_at_pop(arm: Arm) -> (Vec<Tok>, bool) {
    let mut m = model(arm);
    let t = toks(&mut m, 900, 3);
    let (f1, f2, d) = (m.node_l("f1"), m.node_l("f2"), m.node_l("d"));
    m.add_tok(d, t[2]);
    m.edge(f1, d);
    m.edge(f2, d);
    m.add(f1, &t[..2], 0);
    m.solve_fixpoint();
    m.add(f2, &t[..2], 0);
    m.param_marker.insert(t[0], (0, 0));
    assert!(m.crosses(d, t[0]), "the marker crosses into storage (MRK)");
    m.solve_fixpoint();
    state(&m, d)
}

/// (14) While a parameter marker is live a pop skips nothing: the marker
/// crosses into the reader. `offered-marker` skips it.
#[test]
fn a_live_marker_still_crosses_at_a_pop() {
    let on = marker_at_pop(Arm::On);
    assert_eq!(on, marker_at_pop(Arm::Off));
    assert!(on.1, "the marker crossed");
    assert!(!marker_at_pop(Arm::Marker).1, "offered-marker skips it");
}

/// Field `f` takes two escaped values, another value and a rest array. The
/// pop takes these four; then the rest array's elements, ⊤ and one value,
/// come back into `f` (a `shift()` whose result `f` holds), and the escaped
/// values leave the set. The set again has four members, but ⊤ is not one
/// that this pop delivers. `cycle`: `d` flows back into `f`.
fn top_during_the_pop(cycle: bool, subset: bool, arm: Arm) -> [(Vec<Tok>, bool); 2] {
    let mut m = model(arm);
    m.sets.subset_off = !subset;
    let t = toks(&mut m, 900, 5);
    escape_all(&mut m, &t[..2]);
    let (f, d) = (m.node_l("f"), m.node_l("d"));
    m.edge(f, d);
    if cycle {
        m.edge(d, f);
        m.edge(f, f);
    }
    m.add_tok(d, t[2]);
    m.solve_fixpoint();
    let rest = late_member(&mut m, f, TOP);
    m.add_tok(m.field_any[&rest], t[4]);
    m.add(f, &[t[0], t[1], t[3], rest], 0);
    m.solve_fixpoint();
    let mut want = vec![TOP, t[3], t[4], rest];
    if cycle {
        want.push(t[2]);
    }
    assert_eq!(set(&m, f), sorted(want), "{arm:?}");
    m.later_epoch_check();
    [state(&m, f), state(&m, d)]
}

/// (15) ⊤ arrives at the popped node after the pop took its delta: the
/// delivery has as many members as the set and still is not the set. No
/// record and no subset pair may be made of it, or the next pop, which
/// brings ⊤, is skipped. `offered-pop-late` makes it: the reader loses ⊤.
#[test]
fn a_set_changed_during_its_pop_is_not_recorded_as_offered() {
    for cycle in [false, true] {
        for subset in [false, true] {
            let on = top_during_the_pop(cycle, subset, Arm::On);
            let off = top_during_the_pop(cycle, subset, Arm::Off);
            assert_eq!(on, off, "cycle {cycle} subset {subset}");
            assert!(on[1].0.contains(&TOP), "cycle {cycle} subset {subset}");
        }
    }
    let bad = top_during_the_pop(false, false, Arm::PopLate);
    assert!(!bad[1].0.contains(&TOP), "offered-pop-late loses ⊤");
}
