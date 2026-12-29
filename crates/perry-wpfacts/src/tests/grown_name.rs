//! Rule GROWN-NAME (`SetTable::grown`): a set that grows by one token gets
//! the name of its new content, and an interned set of that name is equal
//! without a scan. Cost only: every node's set, the work and the pops are
//! the same with and without the rule. `SetTable::holds_all` scans in a test
//! build too, and fails when two contents have one name.

use super::summary::single_function_model;
use crate::model::{ArgList, CallSite, Cons, Model, NO_CTX, NodeId, ThisArg, Tok, TokKind};
use crate::pts::{Pts, SetTable};
use std::collections::BTreeSet;

const FUNCS: usize = 120;

/// `FUNCS` functions of one parameter each, and their values.
fn functions(m: &mut Model) -> (Vec<Tok>, Vec<NodeId>) {
    let (mut values, mut params) = (Vec::new(), Vec::new());
    for i in 0..FUNCS {
        if i > 0 {
            let one = single_function_model().funcs.pop().unwrap();
            m.funcs.push(one);
        }
        let token = m.tok(TokKind::Func(i as u32, NO_CTX));
        let nodes = ["this", "ret", "args", "param"].map(|l| m.node_l(l));
        let f = &mut m.funcs[i];
        f.func_id = i as u32;
        f.token = token;
        [f.this, f.ret, f.args_all] = [nodes[0], nodes[1], nodes[2]];
        f.params = vec![nodes[3]];
        values.push(token);
        params.push(nodes[3]);
    }
    (values, params)
}

/// A call of what `callee` holds, with one argument of its own.
fn call_site(m: &mut Model, callee: NodeId, arg: Tok) {
    let (a, ret) = (m.node_l("arg"), m.node_l("callret"));
    m.add_tok(a, arg);
    let call = m.calls.len() as u32;
    m.calls.push(CallSite {
        arg_list: ArgList::Complete,
        ordered_spreads: Vec::new(),
        first_arg_fixed: false,
        spread_pos: None,
        this: ThisArg::Undef,
        args: vec![a],
        spread: vec![],
        ret,
        site: 0,
        region: m.thrown,
        fwd_of: None,
        own_to: None,
    });
    m.cons(callee, Cons::Call { call });
}

struct Solved {
    sets: Vec<Vec<Tok>>,
    work: u64,
    pops: u64,
    scanned: u64,
}

/// Four nodes receive the same callees one at a time, the odd ones the last
/// half in another order; a call site arrives at each of them before every
/// 30th callee, and one after the last solve.
fn late_calls(off: bool) -> Solved {
    let mut m = single_function_model();
    m.sets.grown_off = off;
    let (funcs, params) = functions(&mut m);
    m.summarize_and_replay();
    let args: Vec<Tok> = (0..20).map(|i| m.tok(TokKind::ModNs(i))).collect();
    let callees = ["c0", "c1", "c2", "c3"].map(|l| m.node_l(l));
    let mut sites = args.iter();
    for i in 0..FUNCS {
        for (k, &c) in callees.iter().enumerate() {
            if i % 30 == 0 {
                call_site(&mut m, c, *sites.next().unwrap());
            }
            let swapped = k % 2 == 1 && i >= FUNCS / 2;
            m.add_tok(c, funcs[if swapped { i ^ 1 } else { i }]);
        }
        if i % 7 == 0 {
            m.solve_fixpoint();
        }
    }
    m.solve_fixpoint();
    for &c in &callees {
        call_site(&mut m, c, *sites.next().unwrap());
    }
    m.solve_fixpoint();
    let scanned = m.sets.scanned.get();
    for (i, &p) in params.iter().enumerate() {
        for &a in &args {
            let held = m.nodes[p as usize].pts.contains_tok(a);
            assert!(held, "function {i} misses the argument {a}, off={off}");
        }
    }
    Solved {
        sets: m.nodes.iter().map(|n| n.pts.to_sorted()).collect(),
        work: m.work_total(),
        pops: m.pops,
        scanned,
    }
}

#[test]
fn late_callees_and_late_call_sites_are_all_applied() {
    let (on, off) = (late_calls(false), late_calls(true));
    assert_eq!(on.sets, off.sets);
    assert_eq!((on.work, on.pops), (off.work, off.pops));
    assert!(
        on.scanned * 3 < off.scanned,
        "members scanned: {} with the rule, {} without",
        on.scanned,
        off.scanned
    );
}

/// Sets that grow by one or more tokens in random order, are shared, are
/// filtered and leave the table: each holds what it was given.
#[test]
fn a_named_set_holds_what_was_added_to_it() {
    let mut table = SetTable::default();
    let mut x = 88172645463325252u64;
    let mut next = |k: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % k as u64) as usize
    };
    let mut sets: Vec<(Pts, BTreeSet<u32>)> = vec![Default::default(); 12];
    for step in 0..30_000 {
        let i = next(sets.len());
        let (p, mut want) = std::mem::take(&mut sets[i]);
        let p = match next(400) {
            0 => {
                table.release(p);
                let from = next(sets.len());
                want = sets[from].1.clone();
                sets[from].0.clone()
            }
            1 => {
                want.retain(|t| t % 5 != 0);
                table.retain(p, |t| t % 5 != 0)
            }
            _ => {
                let mut new: Vec<u32> = Vec::new();
                for _ in 0..1 + next(8) / 7 {
                    // Mostly the least token that is missing: the sets pass
                    // through the same contents.
                    let t = match next(4) {
                        0 => next(300) as u32,
                        _ => (0..).find(|t| !want.contains(t)).unwrap(),
                    };
                    if want.insert(t) {
                        new.push(t);
                    }
                }
                table.extend(p, &new)
            }
        };
        assert!(p.to_sorted().iter().eq(want.iter()), "step {step}, set {i}");
        sets[i] = (p, want);
        if step % 10_000 == 9_999 {
            table.clear();
        }
    }
}
