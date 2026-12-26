//! Rule R-IDX-SELF: `a[i] = f(.., a[i], ..)` keeps the positions of a rest
//! array apart.
//!
//! ECMA-262 13.15.2 AssignmentExpression: the reference `a[i]` is evaluated
//! first (13.3.3: `a`, then `i`), then the right side, then PutValue. 13.3.8.1
//! ArgumentListEvaluation reads the argument `a[i]` (7.3.2 Get) before the
//! callee runs. 7.1.19 ToPropertyKey of a Number runs no program code, so
//! the same Number names the same key both times. 10.4.2.1 Array
//! [[DefineOwnProperty]]: an index store writes that one element.
//!
//! So when `a` and `i` are locals of the function that nothing writes between
//! the two evaluations (gen: no write of either in the right side, no
//! closure captures either), the value this store puts at index `k` is the
//! call's result for the value index `k` held. In the model: for each index
//! slot `j` of a rest array (`Model::index_slot`) the call runs once more
//! with the read bound to slot `j`, and its result flows into slot `j`. The
//! old contents of the slot stay (no pass of the loop is proven), and the
//! array's elements take the call over the joined read as before.
//!
//! Nothing is asked of the callee or of other holders of the array: a store
//! they make is a store of its own (one fixed index writes that slot, any
//! other merges the slots, `Model::arr_written`), and so is every operation
//! that moves elements. A key that may be anything but a Number stores under
//! an unknown key as before, which merges the slots.
//!
//! The copy of the call is the instance's call again (`SumState::tmpl_of`,
//! `call_inst`), so it runs where a call of the text at that place runs:
//! in a run of its own under the bounds every nested site has
//! (`Model::nested_site`). A call of the program's top level gets no copies:
//! its store merges the slots as before.
//!
//! The call is one generation made as a plain call of a value (`Gen::expr_call`:
//! one `Cons::Call` on the callee's node and nothing else feeds its result),
//! so the copy on the same node runs every callee the call runs, a callee a
//! summary composed into the instance included (`Model::composed_away` asks
//! by call, and the copy is another call).
//!
//! Negative control `PERRY_FACTS_SABOTAGE=idxself`: slot `j`'s copy reads
//! the next slot.

use crate::model::*;
use crate::pts::{FxHashMap, FxHashSet};

#[derive(Default)]
pub(crate) struct IdxSelf {
    /// Gen: the store sites of the form.
    pub(crate) sites: FxHashSet<SiteId>,
    /// Gen: the right side's call and the argument positions that are the read.
    pub(crate) calls: FxHashMap<CallId, Vec<u32>>,
    /// Gen: the last plain call made (`Gen::call_value`).
    pub(crate) last_call: Option<CallId>,
    /// The result node of such a call (an instance's copy of it) and the call.
    pub(crate) ret: FxHashMap<NodeId, CallId>,
    /// The callee node of a call, known once its call constraint ran.
    pub(crate) callee: FxHashMap<CallId, NodeId>,
    /// The rest arrays a call's store reached, and back.
    pub(crate) toks: FxHashMap<CallId, Vec<Tok>>,
    pub(crate) of: FxHashMap<Tok, Vec<CallId>>,
    /// The index slots born on a rest array.
    pub(crate) slots: FxHashMap<Tok, Vec<u32>>,
    pub(crate) made: FxHashSet<(CallId, Tok, u32)>,
    pub(crate) sabotage: bool,
}

impl Model {
    /// The element store of `src` at `site` into rest array `t` is the store
    /// of the form: the slots take the call per slot, no element moves.
    pub(crate) fn idx_self_store(&mut self, t: Tok, elem: bool, src: NodeId, site: SiteId) -> bool {
        if !self.idx_self.sites.contains(&site)
            || !elem
            || !self.is_rest_arr(t)
            || self.index_merged.contains(&t)
        {
            return false;
        }
        let Some(&c) = self.idx_self.ret.get(&src) else {
            return false;
        };
        if !self.sum.tmpl_of.contains_key(&c) {
            return false;
        }
        let l = self.idx_self.toks.entry(c).or_default();
        if !l.contains(&t) {
            l.push(t);
            self.idx_self.of.entry(t).or_default().push(c);
            for j in self.idx_self.slots.get(&t).cloned().unwrap_or_default() {
                self.idx_self_copy(c, t, j);
            }
        }
        true
    }

    /// Index slot `i` of `t` was born.
    pub(crate) fn idx_self_slot_born(&mut self, t: Tok, i: u32) {
        if !self.is_rest_arr(t) {
            return;
        }
        self.idx_self.slots.entry(t).or_default().push(i);
        for c in self.idx_self.of.get(&t).cloned().unwrap_or_default() {
            self.idx_self_copy(c, t, i);
        }
    }

    /// The call constraint of `call` runs on node `n`.
    pub(crate) fn idx_self_callee(&mut self, call: CallId, n: NodeId) {
        if self.idx_self.calls.is_empty() || self.idx_self.callee.contains_key(&call) {
            return;
        }
        let Some(tm) = self.sum.tmpl_of.get(&call) else {
            return;
        };
        if !self.idx_self.calls.contains_key(tm) {
            return;
        }
        self.idx_self.callee.insert(call, n);
        // A call no store reached yet is asked again when one does.
        for t in self.idx_self.toks.get(&call).cloned().unwrap_or_default() {
            for j in self.idx_self.slots.get(&t).cloned().unwrap_or_default() {
                self.idx_self_copy(call, t, j);
            }
        }
    }

    fn idx_self_copy(&mut self, c: CallId, t: Tok, j: u32) {
        let Some(&callee) = self.idx_self.callee.get(&c) else {
            return;
        };
        let Some(&tm) = self.sum.tmpl_of.get(&c) else {
            return;
        };
        let Some(pos) = self.idx_self.calls.get(&tm).cloned() else {
            return;
        };
        if !self.idx_self.made.insert((c, t, j)) {
            return;
        }
        let from = match self.idx_self.sabotage {
            true => {
                let l = &self.idx_self.slots[&t];
                let at = l.iter().position(|&x| x == j).unwrap_or(0);
                l[(at + 1) % l.len()]
            }
            false => j,
        };
        let read = self.index_slot(t, from);
        let slot = self.index_slot(t, j);
        let mut cs = self.calls[c as usize].clone();
        for p in pos {
            cs.args[p as usize] = read;
        }
        let ret = self.node_l("idx-self-ret");
        self.nodes[ret as usize].frame = self.nodes[cs.ret as usize].frame;
        cs.ret = ret;
        let id = self.calls.len() as CallId;
        self.calls.push(cs);
        self.sum.tmpl_of.insert(id, tm);
        if let Some(&i) = self.sum.call_inst.get(&c) {
            self.sum.call_inst.insert(id, i);
        }
        if let Some(&l) = self.sum.call_lay.get(&c) {
            self.sum.call_lay.insert(id, l);
        }
        if let Some(&a) = self.call_lit.get(&c) {
            self.call_lit.insert(id, a);
        }
        self.edge(ret, slot);
        self.cons(callee, Cons::Call { call: id });
    }
}
