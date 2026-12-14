//! An escaped value beside ⊤ is that ⊤ (`Model::top_beside`; MERGE1 fix A,
//! 2026-11-10). Unknown code holds the value, so every rule does to ⊤ at
//! least what it does to the value: a node that holds ⊤ does not list it.
//! The arrival rule (`add_tokens_s`) covered a value that arrives at a ⊤
//! node; the solver also covers it at the two other moments: when ⊤
//! arrives at a node that lists it (A1), and when it escaped after it was
//! listed beside ⊤, at the pop that would deliver it (A2). A ⊤-free node
//! keeps its values.

use super::*;
use crate::model::{TokKind, TOP};

fn holds(m: &crate::model::Model, n: u32, t: u32) -> bool {
    m.nodes[n as usize].pts.contains_tok(t)
}

/// A1: ⊤ arrives at a node that lists a value escaped since: the value
/// leaves the node with ⊤ (and the node reads as dropped).
#[test]
fn escaped_value_listed_before_top_leaves_when_top_arrives() {
    let mut m = copy_solver_model();
    let a = m.tok(TokKind::ModNs(1));
    let b = m.tok(TokKind::ModNs(2));
    let n = m.node_l("listed");
    m.add_tok(n, a);
    m.add_tok(n, b);
    m.solve();
    assert!(holds(&m, n, a) && holds(&m, n, b));
    let r = m.reason("escaped beside top test");
    m.escape(a, r);
    m.add_tok(n, TOP);
    m.solve();
    assert!(holds(&m, n, TOP));
    assert!(!holds(&m, n, a), "escaped value still listed beside ⊤");
    assert!(holds(&m, n, b), "a value that did not escape stays");
    assert!(m.nodes[n as usize].dropped());
}

/// A2: a value listed beside ⊤ while it had not escaped, escaped before
/// the pop that delivers it: it is not delivered, and leaves the node.
#[test]
fn value_escaping_after_listed_beside_top_is_not_delivered() {
    let mut m = copy_solver_model();
    let a = m.tok(TokKind::ModNs(1));
    let b = m.tok(TokKind::ModNs(2));
    let n = m.node_l("holder");
    let d = m.node_l("reader");
    m.edge(n, d);
    m.add_tok(n, TOP);
    m.solve();
    assert!(holds(&m, d, TOP));
    m.add_tok(n, a);
    m.add_tok(n, b);
    assert!(holds(&m, n, a), "listed before it escaped");
    let r = m.reason("escaped beside top test");
    m.escape(a, r);
    m.solve();
    assert!(!holds(&m, d, a), "escaped value delivered beside ⊤");
    assert!(!holds(&m, n, a), "escaped value still listed beside ⊤");
    assert!(
        holds(&m, d, b) && holds(&m, n, b),
        "a value that did not escape is delivered"
    );
    assert!(holds(&m, d, TOP));
}

/// Control: without ⊤ an escaped value is a value like any other: listed,
/// delivered and kept.
#[test]
fn top_free_node_keeps_escaped_values() {
    let mut m = copy_solver_model();
    let a = m.tok(TokKind::ModNs(1));
    let b = m.tok(TokKind::ModNs(2));
    let n = m.node_l("holder");
    let d = m.node_l("reader");
    m.edge(n, d);
    m.add_tok(n, a);
    m.solve();
    let r = m.reason("escaped beside top test");
    m.escape(a, r);
    m.add_tok(n, b);
    m.solve();
    for x in [n, d] {
        assert!(holds(&m, x, a) && holds(&m, x, b));
        assert!(!holds(&m, x, TOP));
    }
    assert!(!m.nodes[n as usize].dropped());
}

/// Guard control (MERGE1 §3 A): an escaped instance beside ⊤ reaches an
/// `instanceof` guard. Covering it by ⊤ is sound only if the guard keeps
/// ⊤ wherever it keeps the instance: a guard that drops ⊤ but keeps listed
/// instances would lose `c` here, and `v.x` would read no receiver. The
/// read is not proven: unknown code holds `c` (it may delete `x`) and may
/// pass any object whose chain holds `C.prototype`.
#[test]
fn instanceof_guard_keeps_top_beside_escaped_instance() {
    let pf = facts(
        r#"
class C { x = 1; }
const c = new C();
const u: any = new Function(process.argv[2])(c);
const w = process.argv.length > 3;
const v: any = w ? u : c;
if (v instanceof C) {
  console.log(v.x);
}
"#,
    );
    let s = site(&pf, "x");
    // The guard keeps ⊤: the verdict is the one base 71926f2080 gives
    // (before the covering at ⊤'s arrival and at pop). A guard that kept
    // `c` but dropped ⊤ would leave the read no receiver once `c` is
    // covered, and the verdict would change.
    assert_eq!(
        format!("{:?}", s.verdict),
        r#"No("receiver from unmodeled code (TOP)")"#,
        "v.x verdict changed beside an escaped instance under an instanceof guard"
    );
    // `c` is ⊤ there: it is no longer listed beside ⊤ (base listed
    // ["t.ts:C"], an order effect of the arrival rule).
    assert!(
        s.receivers.is_empty(),
        "escaped instance listed beside ⊤: {:?}",
        s.receivers
    );
}

/// Late escapes, one per pop: `HOLDERS` nodes list ⊤ beside `VALUES` values
/// that have not escaped, and each value waits at its own sink, whose pop
/// lets it escape. Returns the model, the holders, the values and the work
/// of the solve that lets them escape. `top` = false is the same model with
/// no ⊤ at the holders: its work is the solve's work without a prune.
const HOLDERS: u32 = 50;
const VALUES: u32 = 300;

fn late_escapes(top: bool, one_by_one: bool) -> (crate::model::Model, Vec<u32>, Vec<u32>, u64) {
    let mut m = copy_solver_model();
    let values: Vec<u32> = (0..VALUES).map(|i| m.tok(TokKind::ModNs(i))).collect();
    let kept = m.tok(TokKind::ModNs(VALUES));
    let mut holders = Vec::new();
    for i in 0..HOLDERS {
        let h = m.node_l("holder");
        // Half of them read another holder, so a value also reaches a ⊤
        // node by delivery.
        if i % 2 == 1 {
            m.edge(holders[i as usize - 1], h);
        } else {
            for &t in &values {
                m.add_tok(h, t);
            }
            m.add_tok(h, kept);
        }
        if top {
            m.add_tok(h, TOP);
        }
        holders.push(h);
    }
    m.solve();
    for &h in &holders {
        assert_eq!(holds(&m, h, TOP), top);
        assert!(values.iter().all(|&t| holds(&m, h, t)), "values listed");
    }
    let before = m.work_total();
    let reason = m.reason("late escape test");
    for &t in &values {
        let sink = m.node_l("sink");
        m.cons(sink, crate::model::Cons::TopSink { reason });
        m.add_tok(sink, t);
        if one_by_one {
            m.solve();
            m.prune_late_escaped();
        }
    }
    m.solve();
    let work = m.work_total() - before;
    assert!(values.iter().all(|&t| m.is_escaped(t)));
    assert!(!m.is_escaped(kept));
    holders.push(m.top_tok_node);
    (m, holders, values, work)
}

/// The cadence (R-ESCLATE): the prunes of a solve cost at most its other
/// work and one prune more, however many values each one scans and however
/// few it drops. A prune whose own cost counted toward the next one's due
/// time ran again at the next pop once it cost more than the node count.
#[test]
fn late_escape_prunes_cost_at_most_the_other_work_and_one_prune() {
    let (_, _, _, other) = late_escapes(false, false);
    let (_, _, _, work) = late_escapes(true, false);
    // A prune retains each holder's set: the values, `kept` and ⊤.
    let one = u64::from(HOLDERS) * u64::from(VALUES + 2);
    let prunes = work.saturating_sub(other);
    assert!(prunes > 0, "no prune ran: the fixture tests nothing");
    assert!(
        prunes <= other + one,
        "prunes cost {prunes}, the other work {other}, one prune {one}"
    );
}

/// The cadence moves no fact: the solve ends with the same ⊤ and the same
/// values that did not escape as one that prunes after every escape. What
/// differs is only an escaped value still listed beside ⊤, which ⊤ covers.
#[test]
fn late_escape_cadence_keeps_the_fixpoint() {
    let (a, holders, values, _) = late_escapes(true, false);
    let (b, holders_b, _, _) = late_escapes(true, true);
    assert_eq!(holders, holders_b[..holders.len()]);
    let uncovered = |m: &crate::model::Model, n: u32| -> Vec<u32> {
        let node = &m.nodes[n as usize];
        let top = node.pts.contains_tok(TOP);
        let mut ts = node.pts.to_sorted();
        ts.retain(|&t| !(top && m.is_escaped(t)));
        ts
    };
    for &n in &holders {
        assert_eq!(uncovered(&a, n), uncovered(&b, n), "node {n}");
        assert!(holds(&a, n, TOP) && holds(&b, n, TOP));
        assert!(values.iter().all(|&t| !holds(&b, n, t)), "pruned each time");
    }
}
