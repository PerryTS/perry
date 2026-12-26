//! Copy edges subscribe to future deliveries; registration sends current values.
use crate::delta::{Batch, Delta, Tokens};
use crate::model::*;
impl Model {
    pub(crate) fn prune_successors(&mut self, n: NodeId, keep: &[bool]) {
        let node = &mut self.nodes[n as usize];
        self.pending.remap(&node.delta, keep);
        let mut it = keep.iter();
        node.succ.retain(|_| *it.next().unwrap());
        if node.succ_set.is_some() {
            node.succ_set = Some(std::rc::Rc::new(node.succ.iter().copied().collect()));
        }
    }

    /// Copy edge a → b (pts(a) ⊆ pts(b)).
    #[track_caller]
    pub fn edge(&mut self, a: NodeId, b: NodeId) {
        self.gen_units.set(self.gen_units.get() + 1);
        #[cfg(test)]
        if self.packet_emit(crate::summary::packet::Emission::Edge(a, b)) {
            return;
        }
        if self.clause.is_some() || !self.edge_reach.is_empty() {
            self.note_edge_reach(a, b);
        }
        self.edge_impl(a, b, true);
    }

    /// Rule M1: the reach mask of edge a -> b (`Model::edge_reach`): the
    /// clause generation is in, joined with the edge's earlier ones; an
    /// edge that exists already without a mask, or is made outside every
    /// clause, is every run's.
    fn note_edge_reach(&mut self, a: NodeId, b: NodeId) {
        match self.clause {
            Some((f, m)) if self.cur_fn == f => {
                let had = self.nodes[a as usize].succ.contains(&b);
                match self.edge_reach.get_mut(&(a, b)) {
                    Some(e) => *e |= m,
                    None if !had => {
                        self.edge_reach.insert((a, b), m);
                    }
                    None => {}
                }
            }
            _ => {
                self.edge_reach.remove(&(a, b));
            }
        }
    }

    /// `edge` without a relation line: internal relays the checker derives
    /// from a logged rule (`bind_via`).
    #[track_caller]
    pub(super) fn edge_quiet(&mut self, a: NodeId, b: NodeId) {
        self.edge_impl(a, b, false);
    }

    #[track_caller]
    fn edge_impl(&mut self, a: NodeId, b: NodeId, log: bool) {
        // R-WORK: the probe is the work, a duplicate edge included.
        self.charge_step(1);
        if a == b {
            return;
        }
        #[cfg(any(test, debug_assertions))]
        assert!(
            !self.nodes[b as usize].const_src(),
            "R-CONST-SRC: an edge into constant source node {b} ({})",
            self.labels[b as usize]
        );
        debug_assert!(!self.nodes[a as usize].sink, "an edge out of a sink node");
        // An observation node feeds only observation nodes.
        if self.nodes[a as usize].obs && !self.nodes[b as usize].obs {
            return;
        }
        if self.foreign_rule(a) {
            // D2: an inert body's edge out of a node it does not own: in the
            // graph for the summaries, never delivered until it activates.
            let f = self.cur_fn;
            if self.succ_insert(a, b) {
                self.act.as_mut().unwrap().foreign_edges.insert((a, b));
            }
            let a2 = self.act.as_mut().unwrap();
            a2.foreign
                .entry(f)
                .or_default()
                .push(crate::model::Foreign::Edge(a, b));
            return;
        }
        if !self.succ_insert(a, b) {
            // An equal edge an inert body set aside becomes this rule's.
            let claimed = self
                .act
                .as_mut()
                .is_some_and(|x| !x.foreign_edges.is_empty() && x.foreign_edges.remove(&(a, b)));
            if !claimed {
                return;
            }
        }
        self.edge_after_insert(a, b, log);
    }

    /// Adds `b` to `a`'s successors; false when it is there already.
    pub(crate) fn succ_insert(&mut self, a: NodeId, b: NodeId) -> bool {
        // Dedup against short successor lists only: a duplicate edge costs
        // a little propagation, a global edge set costs gigabytes.
        {
            let node = &mut self.nodes[a as usize];
            // Pending batches retain long-set mutation-attempt boundaries,
            // including duplicate insertions, so delivery work stays exact.
            if node.succ.len() > 16 {
                self.pending.split_tail(&node.delta);
            }
            match &mut node.succ_set {
                Some(set) => {
                    if !std::rc::Rc::make_mut(set).insert(b) {
                        return false;
                    }
                }
                None => {
                    if node.succ.contains(&b) {
                        return false;
                    }
                    if node.succ.len() >= 16 {
                        let mut set: crate::pts::FxHashSet<NodeId> =
                            node.succ.iter().copied().collect();
                        set.insert(b);
                        node.succ_set = Some(std::rc::Rc::new(set));
                    }
                }
            }
            node.succ.push(b);
        }
        true
    }

    /// Removes `b` from `a`'s successors (D2: a foreign edge set aside).
    pub(crate) fn succ_remove(&mut self, a: NodeId, b: NodeId) {
        let node = &mut self.nodes[a as usize];
        if let Some(set) = node.succ_set.as_mut() {
            std::rc::Rc::make_mut(set).remove(&b);
        }
        node.succ.retain(|&x| x != b);
    }

    #[track_caller]
    fn edge_after_insert(&mut self, a: NodeId, b: NodeId, log: bool) {
        // The edge's program position (the operation that made it).
        if self.stop_top.is_some() {
            let p = self.stop_top.as_ref().unwrap().cur_pos();
            if p == crate::topstop::NOPOS {
                self.note_nopos(std::panic::Location::caller(), "edge");
                let s = self.stop_top.as_mut().unwrap();
                let e = crate::topstop::NoposEdge {
                    line: std::panic::Location::caller(),
                    rule: s.rule.map(|(n, _)| (n, s.rule_ci)),
                    phase: s.phase,
                };
                s.origins.nopos_edge(a, b, e);
            } else {
                let s = self.stop_top.as_mut().unwrap();
                s.origins.edge(a, b, p);
            }
        }
        if let Some(tp) = self.term_preds.as_mut() {
            if let Some(v) = tp.get_mut(&b) {
                v.push(a);
            }
            if let Some(&(f, r)) = self.open_rets.get(&b) {
                if !self.callers_own(f, a) {
                    self.sink_node(a, r);
                }
            }
        }
        if self.prov.is_some() {
            self.prov_edge(a, b, std::panic::Location::caller());
        }
        if !self.cell_watch.is_empty() && self.cell_watch.remove(&a) {
            self.cell_woken.push(a);
        }
        if log {
            self.rel(|| format!("copy {a} {b}"));
        }
        // Over a bound the program gets no facts: nothing more to propagate.
        if self.aborted {
            return;
        }
        self.register_copy(a, b);
    }

    /// The registration of edge a -> b: `b` gets what `a` holds now (D2:
    /// nothing while `a` belongs to an inert body; its activation sends it).
    pub(crate) fn register_copy(&mut self, a: NodeId, b: NodeId) {
        if self.inert_node(a) {
            return;
        }
        let prim = self.nodes[a as usize].prim;
        let strs = self.nodes[a as usize].strs;
        let syms = self.nodes[a as usize].syms;
        // `copy_coverage` reads the members only when both hold the same
        // storage, and then only asks whether any would cross into `b`
        // (order-free): storage order, no sort.
        let mut toks = self.bufs.pop().unwrap_or_default();
        toks.clear();
        if self.nodes[a as usize]
            .pts
            .same_storage(&self.nodes[b as usize].pts)
            && !self.param_marker.is_empty()
        {
            self.nodes[a as usize].pts.members_into(&mut toks);
        }
        let covered = self.copy_coverage(a, b, Tokens::Slice(&toks)).0;
        self.bufs.push(toks);
        let covered = covered || self.subset_known(a, b);
        // Registration is a value-copy delivery: `a`'s Numbers arrive with
        // `a`'s interval.
        let saved_range = self.cur_range.replace(self.rg(a));
        if covered {
            self.add_sy(b, &[], prim, strs, syms);
            self.cur_range = saved_range;
            return;
        }
        if self.nodes[a as usize].pts.is_empty() && prim == 0 {
            self.cur_range = saved_range;
            return;
        }
        let mut toks = self.bufs.pop().unwrap_or_default();
        toks.clear();
        self.nodes[a as usize].pts.sorted_into(&mut toks);
        // Registration sends what `a` holds: solve work.
        self.charge_work(toks.len() as u64);
        let saved = (self.cur_src, self.cur_why);
        self.cur_src = a;
        self.cur_why = u32::MAX;
        let pm = self.prov_mode;
        self.prov_mode = crate::provenance::PM_COPY;
        // The whole set goes: `b` holding all of it afterwards is a subset
        // pair (rule SUBSET-EDGE).
        let whole = self.nodes[a as usize].pts.set_id();
        self.left_out = false;
        self.copy_to(a, b, Tokens::Slice(&toks), prim, strs, None, syms);
        if let Some(id) = whole {
            self.subset_learn(id, a, b, true);
        }
        self.prov_mode = pm;
        (self.cur_src, self.cur_why) = saved;
        self.cur_range = saved_range;
        self.bufs.push(toks);
    }

    /// Equal sets share storage through the solve's set table
    /// (`SetTable::extend`, `SetTable::intern`), not here.
    pub(super) fn copy_to(
        &mut self,
        _src: NodeId,
        dst: NodeId,
        toks: Tokens<'_>,
        prim: u16,
        strs: StrSet,
        sdelta: Option<&[Atom]>,
        syms: StrSet,
    ) -> u64 {
        self.add_tokens_vd(dst, toks, prim, strs, sdelta, syms);
        0
    }
    /// Points-to storage: (logical entries summed over nodes, entries
    /// stored, distinct stored sets of two or more members).
    pub fn pts_storage(&self) -> (u64, u64, u64) {
        let mut seen: crate::pts::FxHashSet<usize> = Default::default();
        let (mut logical, mut stored, mut distinct) = (0u64, 0u64, 0u64);
        for n in &self.nodes {
            let len = n.pts.len() as u64;
            logical += len;
            match n.pts.storage_id() {
                Some(id) if !seen.insert(id) => {}
                _ => {
                    stored += len;
                    distinct += (len >= 2) as u64;
                }
            }
        }
        (logical, stored, distinct)
    }
    /// `dst` holds every member of `src` (a singleton it holds, or the same
    /// interned set), so delivering `toks` (members of `src`) changes
    /// nothing there: skipped. Equal storage also needs that no token
    /// would cross into `dst` as its marker (`add_tokens`), the one effect a
    /// held token can still have.
    pub(super) fn copy_coverage(&self, src: NodeId, dst: NodeId, toks: Tokens<'_>) -> (bool, u64) {
        let (a, b) = (&self.nodes[src as usize].pts, &self.nodes[dst as usize].pts);
        let covered = a.covered_by(b)
            && (!a.same_storage(b)
                || self.param_marker.is_empty()
                || !toks.iter().any(|&t| self.crosses(dst, t)));
        (covered, 1)
    }
    /// Rule SUBSET-MEMO (cost only; the solver's own identity: a union with
    /// a subset changes nothing). `dst`'s set is known to hold every member
    /// of `src`'s: the two interned sets are a learnt pair
    /// (`SetTable::subset_learn`; an id names one content, so the pair holds
    /// for every two nodes with these sets). Delivering members of `src`
    /// then adds no token to `dst`: the caller skips them as it does for
    /// equal storage, for one probe of work. Not while a parameter marker is
    /// live (a held token may still cross into `dst` as its marker, MRK),
    /// and not into a set with ⊤ while a member can read as that ⊤
    /// (`add_tokens` then marks the node as having left a value out).
    pub(super) fn subset_known(&mut self, src: NodeId, dst: NodeId) -> bool {
        if !self.param_marker.is_empty() && !self.submemo_marker_sabotage {
            return false;
        }
        let (a, b) = (&self.nodes[src as usize].pts, &self.nodes[dst as usize].pts);
        if !(self.marker_top.is_empty() && self.escaped.is_empty()) && b.contains_tok(TOP) {
            return false;
        }
        let Some(hit) = self.sets.subset_known(a, b) else {
            return false;
        };
        self.charge_step(1);
        hit
    }

    /// Rule SUBSET-EDGE (cost only): after a delivery along `src` -> `dst`
    /// that left no token out, `dst` holds every member of `src`'s set (id
    /// `id` before it): a subset pair for rule SUBSET-MEMO. The delivery
    /// carried the `whole` set, or `dst` holds the rest already: it was sent
    /// the rest (`rest_was_sent`) and never left a member out or lost one
    /// (`Node::dropped`). Not when the source is another set by now.
    pub(super) fn subset_learn(&mut self, id: u64, src: NodeId, dst: NodeId, whole: bool) {
        use crate::model::CopyEdgeSabotage;
        if self.left_out || self.nodes[src as usize].pts.set_id() != Some(id) {
            return;
        }
        if !whole {
            let dropped = self.nodes[dst as usize].dropped()
                && self.copy_edge_sabotage != CopyEdgeSabotage::Dropped;
            if dropped || !self.rest_was_sent(src, dst) {
                return;
            }
        }
        #[cfg(any(test, debug_assertions))]
        if self.copy_edge_sabotage == CopyEdgeSabotage::None {
            let (a, b) = (&self.nodes[src as usize].pts, &self.nodes[dst as usize].pts);
            let mut members = Vec::new();
            a.members_into(&mut members);
            assert!(
                members.iter().all(|&t| b.contains_tok(t)),
                "SUBSET-EDGE: node {dst} ({}) lacks a member of node {src} ({})",
                self.labels[dst as usize],
                self.labels[src as usize]
            );
        }
        self.sets.subset_learn(id, &self.nodes[dst as usize].pts);
    }

    /// During a pop of `src`: was `dst` sent every member of `src` that the
    /// pop's delta does not address to it, at the edge's registration or in
    /// an older delivery? Not so for an edge an inert body set aside
    /// (`Act::foreign_edges`): it was never registered. Not so either once
    /// `src` gained a member after the pop took its delta: that member is in
    /// the set and waits in the node's new delta. (An inert body's own node
    /// is never popped, and no node is while an activated body waits for
    /// `wake_activated` to register its edges: `solve_fixpoint`.)
    fn rest_was_sent(&self, src: NodeId, dst: NodeId) -> bool {
        use crate::model::CopyEdgeSabotage::{Foreign, Late};
        debug_assert!(!self.inert_node(src), "a pop of an inert body's node");
        let sabotage = self.copy_edge_sabotage;
        #[cfg(any(test, debug_assertions))]
        assert!(
            sabotage == crate::model::CopyEdgeSabotage::Woken || !self.awaits_wake(src),
            "a pop of node {src}, whose body's edges are not registered yet"
        );
        let late = !self.nodes[src as usize].delta.is_empty();
        let foreign = self
            .act
            .as_ref()
            .is_some_and(|a| !a.foreign_edges.is_empty() && a.foreign_edges.contains(&(src, dst)));
        (!late || sabotage == Late) && (!foreign || sabotage == Foreign)
    }

    /// Every member not addressed by this pending delivery reached the
    /// destination at registration or in an older delivery
    /// (`rest_was_sent`). Cardinality then proves that these are all its old
    /// members, so only handles need move.
    pub(super) fn try_copy_delivery(
        &mut self,
        src: NodeId,
        dst: NodeId,
        successor: u32,
        delta: &Delta,
        prim: u16,
        strs: StrSet,
        sdelta: Option<&[Atom]>,
        syms: StrSet,
    ) -> bool {
        let count = delta.delivery_len(successor);
        let source = &self.nodes[src as usize];
        let target = &self.nodes[dst as usize];
        let len = source.pts.len();
        if count == 0
            || len.checked_sub(count) != Some(target.pts.len())
            || target.dropped()
            || !self.rest_was_sent(src, dst)
        {
            return false;
        }
        // A marker that reads as ⊤ is delivered by `add_tokens` (DECISIONS 42),
        // a marker crossing into the node too (MRK, `Model::crosses`).
        if !self.param_marker.is_empty()
            && Tokens::Delivery(delta, successor)
                .iter()
                .any(|&t| self.crosses(dst, t))
        {
            return false;
        }
        if (!self.marker_top.is_empty() || !self.escaped.is_empty())
            && Tokens::Delivery(delta, successor)
                .iter()
                .any(|&t| self.marker_is_top(t) || self.top_beside(t))
        {
            return false;
        }
        let batch = delta.batch_for(successor);
        let pts = self.nodes[src as usize].pts.clone();
        self.adopt_delivery(src, dst, pts, &batch, prim, strs, sdelta, syms);
        true
    }
    fn adopt_delivery(
        &mut self,
        src: NodeId,
        dst: NodeId,
        pts: crate::pts::Pts,
        batch: &Batch,
        prim: u16,
        strs: StrSet,
        sdelta: Option<&[Atom]>,
        syms: StrSet,
    ) {
        let top = (self.explain || self.diagnostic.is_some() || self.stop_top.is_some())
            && self.nodes[src as usize].pts.contains_tok(TOP)
            && !self.nodes[dst as usize].pts.contains_tok(TOP);
        if self.relations.is_some() {
            // `rel_generic_fn_arrival` for an adopted set (no `add_tokens_s`).
            if let Some(&bf) = self.tok_index.get(&TokKind::BuiltinFn(Native::Any)) {
                if pts.contains_tok(bf) && !self.nodes[dst as usize].pts.contains_tok(bf) {
                    let line =
                        format!("A addbf {dst} {bf} src={src} @solve/copy.rs:adopt_delivery");
                    if let Some(r) = self.relations.as_mut() {
                        r.push(line);
                    }
                }
            }
        }
        if self.prov.is_some() {
            let saved = self.cur_src;
            self.cur_src = src;
            let at = std::panic::Location::caller();
            self.prov_arrivals(dst, &mut batch.each_token(), true, at);
            self.cur_src = saved;
        }
        let boundary = self.nodes[dst as usize].succ.len() as u32;
        let old = std::mem::replace(&mut self.nodes[dst as usize].pts, pts);
        self.sets.release(old);
        if self.nodes[dst as usize].this_callee() {
            self.this_callable_join(dst, batch.each_token());
        }
        // The set is the source's, so it holds ⊤ when the source's does.
        if self.is_top_holder(src) {
            self.set_top_holder(dst);
        }
        let extra = self
            .pending
            .append_to(&mut self.nodes[dst as usize].delta, batch, boundary);
        self.charge_work(extra);
        let before = self.pts_entries;
        self.pts_entries += batch.len() as u64;
        if top && self.diagnostic.is_some() {
            self.diagnostic_predecessor(dst, src, self.cur_why);
        }
        if top && self.stop_top.is_some() {
            let saved = std::mem::replace(&mut self.cur_src, src);
            self.top_created(dst, std::panic::Location::caller());
            self.cur_src = saved;
        }
        if top && self.explain {
            self.top_pred
                .entry(dst)
                .or_insert((self.cur_src, self.cur_why));
            if let Some(l) = self.ledger.as_mut() {
                l.top_seed(dst, self.cur_why, std::panic::Location::caller());
            }
        }
        if before >> 20 != self.pts_entries >> 20 {
            if self
                .budget
                .is_some_and(|(start, limit)| start.elapsed() > limit)
                || (self.max_pts != 0 && self.pts_entries > self.max_pts)
            {
                self.aborted = true;
            }
        }
        self.add_syd(dst, &[], prim, strs, sdelta, syms);
        let node = &mut self.nodes[dst as usize];
        if !node.in_wl() {
            node.set_in_wl(true);
            self.wl.push_back(dst);
        }
    }
}
