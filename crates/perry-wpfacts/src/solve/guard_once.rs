//! Rule GUARD-ONCE: a node's guards cost what they do.
//!
//! The guards of a node (`Cons::Guard { test, from, dst }`) share the node's
//! values and, per test, the verdict on them; they differ in the edge they
//! make. A read many runs test (`Cons::FieldTruthy`'s shared read node)
//! holds thousands of them.
//!
//! In a pop: a guard a pop fired has made its edge for every run, and can
//! only make it again (`Model::edge` of an existing edge that carries no
//! reach mask returns after its probe): it is not applied. The others are
//! decided once per test: the first token or primitive kind of the delta
//! that admits the test fires every open guard of it, each applied to
//! that one value; a test nothing admits applies none.
//!
//! At attach: the replay of a guard on the node's whole set
//! (`Model::replay_one`) keeps the test's verdict with the set's size and
//! the node's primitive kinds; the next guard of the test attached to the
//! unchanged node takes it.
//!
//! Both hold only of values whose verdict is fixed when their token is
//! made (`Model::guard_plain`). A marker admits a test only while no value
//! is beside it and leaves a wake per guard (DECISIONS 74, 75); a
//! native-born value, a Proxy and a builtin prototype taken as a value are
//! applied per guard before the test (`Model::apply_tokens`). A set that
//! holds one is replayed for every guard, as without the rule.
//!
//! Rule GUARD-SPLIT: a delta that holds such values beside plain ones is
//! split (`Model::guard_split`). A guard asks of its values only whether
//! one admits the test, and a plain token's answer reads that token alone:
//! not what is beside it, nor what the pop did before. So the plain part
//! has one verdict per test, and the one token that admitted stands for
//! all of it. Each guard is applied, in its place in the list, to the
//! values that are not plain and to that witness: they admit the test
//! exactly when the whole delta does, a marker finds the same answer
//! beside it (its wake is left when nothing admits), and what a guard does
//! per native-born value, Proxy or builtin prototype it does as before.
//! The pop costs guards + tokens, not their product.
//!
//! Cost only: every set, edge, reach mask and wake is the same with and
//! without the rule (`tests::guard_once`).
use super::*;
use crate::delta::Delta;
use crate::model::guard::{Admit, GuardOnceSabotage};
use crate::model::GuardSeen;

/// How a pop treats the entries of its node.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GuardPass {
    /// The node holds no member guard: every entry, in list order.
    Each,
    /// BLAST (no verdict is shared): every entry, on the whole delta.
    Whole,
    /// The delta holds a value no verdict can be shared on: every entry,
    /// the member guards on those values and one witness of the others.
    Split,
    /// Nothing a guard reads arrived: the entries that are no member guard.
    Idle,
    /// Those, and the open guards of each test the delta admits.
    Once,
}

/// A delta parted for the member guards of its node (rule GUARD-SPLIT).
pub(super) struct GuardSplit {
    /// The tokens whose verdict is fixed (`Model::guard_plain_tok`).
    plain: Vec<Tok>,
    /// The others, in the delta's order.
    special: Vec<Tok>,
    /// Per test reached: what its guards are applied to.
    tests: Vec<(u8, Vec<Tok>)>,
}

impl GuardSplit {
    /// What the guards of `tests[at]` are applied to.
    pub(super) fn values(&self, at: usize) -> &[Tok] {
        &self.tests[at].1
    }
}

/// The open guards of one test during a pop.
pub(super) struct GuardRun {
    /// The test's group in the node's `Guards`.
    pub(super) group: usize,
    /// The next of its open guards, and how many were open when the pop
    /// reached the rules.
    pub(super) cur: usize,
    pub(super) end: usize,
    /// The verdict of the test on the delta, once its first guard is reached.
    pub(super) by: Option<Admit>,
    /// The guards walked that stay open.
    pub(super) kept: Vec<u32>,
}

impl Model {
    /// The intrinsic constructor a failed `instanceof` narrows by
    /// (`Cons::NotBuffer`): any other value admits.
    pub(crate) fn guard_ctor(&mut self, test: u8) -> Option<Tok> {
        let ns = match test {
            guard::NOT_BUFFER_CTOR => BuiltinNs::ArrayBuffer,
            guard::NOT_SHARED_BUFFER_CTOR => BuiltinNs::SharedArrayBuffer,
            guard::NOT_OBJECT_CTOR => BuiltinNs::Object,
            guard::NOT_ERROR_CTOR => BuiltinNs::Error,
            guard::NOT_ARRAY_CTOR => BuiltinNs::Array,
            guard::NOT_DATE_CTOR => BuiltinNs::Date,
            _ => return None,
        };
        Some(self.tok(TokKind::Builtin(ns)))
    }

    /// Token `t` admits `test` (`ctor`: `guard_ctor` of the test).
    pub(crate) fn guard_admits(&self, test: u8, ctor: Option<Tok>, t: Tok) -> bool {
        // A marker beside its values is no value (DECISIONS 74): the test
        // waits for them, and fires if the marker leaves (75). A marker
        // with none beside it holds anything.
        t == TOP
            || if self.is_marker(t) {
                !self.beside_values(t)
            } else if let Some(c) = ctor {
                t != c
            } else if test == guard::NOT_CALLABLE {
                !crate::builtins::surely_callable(self, t)
            } else if matches!(test, guard::ITER_SELF | guard::PX_FORWARD) {
                !matches!(
                    self.toks[t as usize],
                    TokKind::Func(..) | TokKind::BuiltinFn(_) | TokKind::Bound(_)
                )
            } else if matches!(test, guard::TYPEOF_OBJ | guard::NOT_TYPEOF_FN) {
                // R-DEAD-REGION (A): any object but a sure function may
                // give "object". A Proxy's [[Call]] is found during the
                // solve: it admits both sides, so no edge waits on a fact
                // that may still change.
                matches!(self.toks[t as usize], TokKind::Proxy(_)) || !self.typeof_function_tok(t)
            } else if matches!(test, guard::NOT_TYPEOF_OBJ | guard::TYPEOF_FN) {
                // Any object but a sure non-callable one may give
                // "function".
                matches!(self.toks[t as usize], TokKind::Proxy(_))
                    || !crate::builtins::never_callable(self, t)
            } else {
                guard::objects(test)
            }
    }

    /// What admits `test`: a primitive kind of `prim`, or the first token
    /// of `toks` that does.
    pub(crate) fn guard_admit(&mut self, test: u8, toks: Tokens<'_>, prim: u16) -> Option<Admit> {
        let ctor = self.guard_ctor(test);
        if prim & guard::prims(test) != 0 {
            return Some(Admit::Prim);
        }
        toks.iter()
            .copied()
            .find(|&t| self.guard_admits(test, ctor, t))
            .map(Admit::Tok)
    }

    /// Every token of `toks` reaches a guard's test as itself, with a
    /// verdict fixed when the token was made: none is a marker, a
    /// native-born value, a Proxy or a builtin prototype taken as a value
    /// (`Model::apply_tokens`, `native_proto_alias`). Under BLAST ⊤ is
    /// applied apart, for its ledger: nothing is shared then.
    pub(crate) fn guard_plain(&self, toks: Tokens<'_>) -> bool {
        !crate::hold_ledger::blast() && toks.iter().all(|&t| self.guard_plain_tok(t))
    }

    /// `guard_plain` of one token.
    fn guard_plain_tok(&self, t: Tok) -> bool {
        let markers = self.guard_once_sabotage != GuardOnceSabotage::Marker;
        !(self.is_native_value(t)
            || markers && (self.is_marker(t) || self.beside_markers.contains(&t))
            || matches!(
                self.toks[t as usize],
                TokKind::Proxy(_) | TokKind::NativeProto(..)
            ))
    }

    /// The parts of `delta` for a `GuardPass::Split` pop.
    pub(super) fn guard_split(&self, delta: &Delta) -> GuardSplit {
        let (mut plain, mut special): (Vec<Tok>, Vec<Tok>) =
            (delta.iter().copied()).partition(|&t| self.guard_plain_tok(t));
        match self.guard_once_sabotage {
            GuardOnceSabotage::SplitDrop => special.clear(),
            GuardOnceSabotage::SplitPlain => plain.append(&mut special),
            _ => {}
        }
        GuardSplit {
            plain,
            special,
            tests: Vec::new(),
        }
    }

    /// The index in `split.tests` of `test`: what a guard of it is applied
    /// to in place of the delta. The first guard of a test decides it on
    /// the plain tokens; the visit is work.
    pub(super) fn guard_split_test(&mut self, split: &mut GuardSplit, test: u8) -> usize {
        if let Some(at) = split.tests.iter().position(|&(t, _)| t == test) {
            return at;
        }
        let mut values = split.special.clone();
        if !split.plain.is_empty() {
            self.guard_work(split.plain.len() as u64 + 1);
            if let Some(Admit::Tok(t)) = self.guard_admit(test, Tokens::Slice(&split.plain), 0) {
                values.push(t);
            }
        }
        split.tests.push((test, values));
        split.tests.len() - 1
    }

    /// Work a pop does to decide its guards.
    pub(super) fn guard_work(&mut self, work: u64) {
        self.charge_work(work);
        if let Some(p) = self.prof.as_mut() {
            p.step[0] += work;
        }
    }

    /// The edge a guard makes now is every run's and delivered: made
    /// outside every clause (rule M1, `note_edge_reach`) and by no inert
    /// body on a node it does not own (D2, `foreign_rule`). Only then has
    /// the guard nothing left to do.
    pub(crate) fn guard_every_run(&self, from: NodeId) -> bool {
        if self.guard_once_sabotage == GuardOnceSabotage::AttachFired {
            return true;
        }
        !self.foreign_rule(from) && !matches!(self.clause, Some((f, _)) if self.cur_fn == f)
    }

    /// The pass of a pop of `n` with `delta` over its `entries` entries,
    /// and the entries it charges the delta for: one per entry it applies
    /// to the whole delta, one for the scan of the delta (`guard_plain`);
    /// a split pop charges a member guard's values where it applies it.
    /// `idle`: the pop carries nothing a guard reads.
    pub(super) fn guard_pass(
        &self,
        n: NodeId,
        delta: &Delta,
        idle: bool,
        entries: usize,
    ) -> (GuardPass, u64) {
        let rest = match self.nodes[n as usize].cons.guards() {
            Some(g) if !self.guard_once_off => g.rest().len() as u64,
            _ => return (GuardPass::Each, entries as u64),
        };
        if idle {
            (GuardPass::Idle, rest)
        } else if self.guard_plain(Tokens::Pending(delta)) {
            (GuardPass::Once, rest + 1)
        } else if crate::hold_ledger::blast() {
            (GuardPass::Whole, entries as u64 + 1)
        } else {
            (GuardPass::Split, rest + 1)
        }
    }

    /// The tests of `n` with open guards, for a `GuardPass::Once` pop.
    pub(super) fn guard_runs(&self, n: NodeId) -> Vec<GuardRun> {
        let Some(g) = self.nodes[n as usize].cons.guards() else {
            return Vec::new();
        };
        (g.tests().iter().enumerate())
            .filter(|(_, t)| !t.open().is_empty())
            .map(|(group, t)| GuardRun {
                group,
                cur: 0,
                end: t.open().len(),
                by: None,
                kept: Vec::new(),
            })
            .collect()
    }

    /// The position of open guard `at` of test group `group` of `n`.
    pub(super) fn guard_open(&self, n: NodeId, group: usize, at: usize) -> usize {
        let g = self.nodes[n as usize].cons.guards().unwrap();
        g.tests()[group].open()[at] as usize
    }

    /// The kept verdict of `test` on what `n` holds now (`guard_learn`):
    /// `Some(None)` nothing admits it, `Some(Some(by))` `by` does. A set
    /// without ⊤ only grows, so one of the same size is the same set; one
    /// that holds ⊤ drops members beside it (`prune_beside_top`) and is
    /// never kept.
    pub(super) fn guard_seen(&self, n: NodeId, test: u8, prim: u16) -> Option<Option<Admit>> {
        if self.guard_once_off {
            return None;
        }
        let node = &self.nodes[n as usize];
        let seen = node.cons.guard_seen(test)?;
        let stale = self.guard_once_sabotage == GuardOnceSabotage::AttachStale && seen.by.is_none();
        (stale
            || seen.len as usize == node.pts.len()
                && seen.prim == prim
                && !node.pts.contains_tok(TOP))
        .then_some(seen.by)
    }

    /// A guard of `test` was replayed on `toks`, all `n` held (sorted),
    /// and `prim`. The verdict its arm took on them (`Model::guard_by`) is
    /// kept when it is fixed for that set (`guard_plain`); the scan of the
    /// set that tells is work. An arm that was not reached, or saw a part
    /// of the set, leaves nothing to keep.
    pub(super) fn guard_learn(&mut self, n: NodeId, test: u8, toks: &[Tok], prim: u16) {
        let Some(by) = self.guard_by.take() else {
            return;
        };
        if self.guard_once_off || toks.first() == Some(&TOP) {
            return;
        }
        self.charge_work(toks.len() as u64 + 1);
        if !self.guard_plain(Tokens::Slice(toks)) {
            return;
        }
        let seen = GuardSeen {
            len: toks.len() as u32,
            prim,
            by,
        };
        self.nodes[n as usize].cons.set_guard_seen(test, seen);
    }
}
