//! Rule ESC-POP (`Model::esc_target`, `Model::esc_split`): at a pop, the
//! escaped values of the delta are not sent to a successor that holds ⊤ and
//! has the `dropped` mark; the pop sets them apart once. Cost only: every
//! node's set and mark are the same with and without the rule. Negative
//! controls: `esc-pop-mark` (also at a ⊤ holder without the mark: the mark
//! is never set) and `esc-pop-top` (also at a node without ⊤: it loses the
//! values).

use super::copy_edge::set;
use super::*;
use crate::model::{Model, NodeId, TOP, Tok, TokKind, prim};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Arm {
    On,
    Off,
    Mark,
    Top,
}

fn model(arm: Arm) -> Model {
    let mut m = copy_solver_model();
    m.esc_pop_off = arm == Arm::Off;
    m.esc_pop_sabotage = match arm {
        Arm::Mark => 1,
        Arm::Top => 2,
        _ => 0,
    };
    m
}

fn toks(m: &mut Model, from: u32, n: u32) -> Vec<Tok> {
    (from..from + n).map(|i| m.tok(TokKind::ModNs(i))).collect()
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn escape_all(m: &mut Model, ts: &[Tok]) {
    let r = m.reason("esc pop test");
    for &t in ts {
        m.escape(t, r);
    }
}

/// What the readers of node `n` see: its members and its `dropped` mark.
fn state(m: &Model, n: NodeId) -> (Vec<Tok>, bool) {
    (set(m, n), m.nodes[n as usize].dropped())
}

fn states(m: &Model) -> Vec<(Vec<Tok>, bool)> {
    (0..m.nodes.len() as NodeId).map(|n| state(m, n)).collect()
}

/// One node with `succ` successors that hold ⊤; a first escaped value sets
/// their marks. Then `lists` times: the node takes `k` more escaped values
/// (and `plain` values that are not escaped, a Number, a String) and is
/// popped. The work of those pops, every node's state, the deliveries the
/// rule answered.
fn lists_by_successors(
    lists: u32,
    k: u32,
    plain: u32,
    succ: usize,
    arm: Arm,
) -> (u64, Vec<(Vec<Tok>, bool)>, u64) {
    let mut m = model(arm);
    let first = toks(&mut m, 900, 1);
    let esc = toks(&mut m, 1000, lists * k);
    let other = toks(&mut m, 500_000, lists * plain);
    escape_all(&mut m, &first);
    escape_all(&mut m, &esc);
    let f = m.node_l("f");
    let ds: Vec<NodeId> = (0..succ).map(|i| m.node_l(leak(format!("d{i}")))).collect();
    for &d in &ds {
        m.add_tok(d, TOP);
        m.edge(f, d);
    }
    m.add(f, &first, 0);
    m.solve_fixpoint();
    let (work, hits) = (m.work_total(), m.esc_pop_stats[0]);
    for i in 0..lists as usize {
        let (k, plain) = (k as usize, plain as usize);
        m.add(f, &esc[i * k..(i + 1) * k], prim::NUM | prim::STR);
        m.add(f, &other[i * plain..(i + 1) * plain], 0);
        m.solve_fixpoint();
    }
    let (work, hits) = (m.work_total() - work, m.esc_pop_stats[0] - hits);
    for &d in &ds {
        assert_eq!(m.nodes[d as usize].prim, prim::NUM | prim::STR, "{arm:?}");
    }
    m.solve();
    m.later_epoch_check();
    (work, states(&m), hits)
}

/// (1) The cost: lists of escaped values popped at a node with many
/// successors that hold ⊤. Without the rule every pop costs members x
/// successors; with it members + successors. Same sets and marks, and the
/// Numbers and Strings of the delivery still arrive.
#[test]
fn escaped_values_cost_members_plus_successors_at_a_pop() {
    let (n, k, s) = (6u32, 300u32, 80usize);
    let (on, a, hits) = lists_by_successors(n, k, 0, s, Arm::On);
    let (off, b, none) = lists_by_successors(n, k, 0, s, Arm::Off);
    let (on_k, _, _) = lists_by_successors(n, 2 * k, 0, s, Arm::On);
    let (on_s, a3, _) = lists_by_successors(n, k, 0, 2 * s, Arm::On);
    let (on_n, _, _) = lists_by_successors(2 * n, k, 0, s, Arm::On);
    let (off_s, b3, _) = lists_by_successors(n, k, 0, 2 * s, Arm::Off);
    eprintln!(
        "ESC-POP n={n} k={k} s={s} on={on} off={off} 2k={on_k} 2s={on_s} 2n={on_n} off 2s={off_s}"
    );
    assert_eq!(a, b);
    assert_eq!(a.last().unwrap(), &(vec![TOP], true));
    for (i, (x, y)) in a3.iter().zip(&b3).enumerate() {
        assert_eq!(x, y, "node {i}");
    }
    assert_eq!((hits, none), (n as u64 * s as u64, 0));
    let (n, k, s) = (n as u64, k as u64, s as u64);
    assert!(off >= n * k * s, "off {off}");
    assert!(off_s - off >= n * k * s, "off {off} -> {off_s}");
    assert!(on <= n * (2 * k + 6 * s), "on {on}");
    assert!(on_k - on <= n * 2 * k, "members: {on} -> {on_k}");
    assert!(on_s - on <= n * 6 * s, "successors: {on} -> {on_s}");
    assert!(on_n <= 2 * on + 64, "lists: {on} -> {on_n}");
}

/// (2) A delta with values that are not escaped: those arrive at every
/// successor, the escaped ones are set apart once.
#[test]
fn a_value_that_is_not_escaped_still_arrives() {
    let (n, k, s) = (4u32, 300u32, 60usize);
    let (on, a, hits) = lists_by_successors(n, k, 2, s, Arm::On);
    let (off, b, _) = lists_by_successors(n, k, 2, s, Arm::Off);
    eprintln!("ESC-POP mixed on={on} off={off}");
    assert_eq!(a, b);
    let d = a.last().unwrap();
    assert!(
        d.1 && d.0.len() == 1 + 2 * n as usize && d.0.contains(&TOP),
        "{d:?}"
    );
    assert_eq!(hits, n as u64 * s as u64);
    let (n, k, s) = (n as u64, k as u64, s as u64);
    assert!(off >= n * k * s, "off {off}");
    assert!(on <= n * (2 * k + 12 * s), "on {on}");
}

/// `d` holds ⊤ (`top`) and no mark; `f` is popped twice with two escaped
/// values each. `d` after each pop, and the deliveries the rule answered.
fn two_pops(top: bool, arm: Arm) -> ([(Vec<Tok>, bool); 2], u64) {
    let mut m = model(arm);
    let t = toks(&mut m, 900, 4);
    escape_all(&mut m, &t);
    let (f, d) = (m.node_l("f"), m.node_l("d"));
    if top {
        m.add_tok(d, TOP);
    }
    m.edge(f, d);
    m.add(f, &t[..2], 0);
    m.solve_fixpoint();
    let one = state(&m, d);
    m.add(f, &t[2..], 0);
    m.solve_fixpoint();
    ([one, state(&m, d)], m.esc_pop_stats[0])
}

/// (3) A ⊤ holder without the mark takes the first delivery in full (it
/// sets the mark); the next is answered. `esc-pop-mark` answers the first
/// too: the mark is never set.
#[test]
fn the_first_delivery_sets_the_mark() {
    let (on, hits) = two_pops(true, Arm::On);
    assert_eq!(on, two_pops(true, Arm::Off).0);
    assert_eq!(on[0], (vec![TOP], true));
    assert_eq!(hits, 1);
    let (bad, hits) = two_pops(true, Arm::Mark);
    assert_eq!((bad[1].clone(), hits), ((vec![TOP], false), 2));
}

/// (4) A node without ⊤ holds an escaped value like any other.
/// `esc-pop-top` sets the values apart there too: the node loses them.
#[test]
fn a_node_without_top_takes_escaped_values() {
    let (on, hits) = two_pops(false, Arm::On);
    assert_eq!(on, two_pops(false, Arm::Off).0);
    assert_eq!((on[1].0.len(), on[1].1, hits), (4, false, 0));
    let (bad, hits) = two_pops(false, Arm::Top);
    assert_eq!((bad[1].0.len(), hits), (0, 2));
}

/// The second pop of `two_pops` at a ⊤ holder with the mark, while a mode
/// records arrivals.
fn guarded(arm: Arm) -> ((Vec<Tok>, bool), u64) {
    let mut m = model(arm);
    let t = toks(&mut m, 900, 4);
    escape_all(&mut m, &t);
    let (f, d) = (m.node_l("f"), m.node_l("d"));
    m.add_tok(d, TOP);
    m.edge(f, d);
    m.add(f, &t[..2], 0);
    m.solve_fixpoint();
    m.relations = Some(Vec::new());
    m.add(f, &t[2..4], 0);
    m.solve_fixpoint();
    (state(&m, d), m.esc_pop_stats[0])
}

/// (5) In a mode that records every arrival, every delivery is made.
#[test]
fn a_recording_mode_sets_nothing_apart() {
    let on = guarded(Arm::On);
    assert_eq!(on.0, guarded(Arm::Off).0);
    assert_eq!(on, ((vec![TOP], true), 0));
}
