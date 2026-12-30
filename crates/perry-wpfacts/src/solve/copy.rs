//! Copy edges subscribe to future deliveries; registration sends current values.
use crate::delta::{Batch, Delta, Tokens};
use crate::model::*;
/// The part of a delivery that is no token.
#[derive(Clone, Copy)]
pub(super) struct Scalars<'a> {
    pub(super) prim: u16,
    pub(super) strs: StrSet,
    pub(super) sdelta: Option<&'a [Atom]>,
    pub(super) syms: StrSet,
}

impl Model {
    pub(crate) fn prune_successors(&mut self, n: NodeId, keep: &[bool]) {
        let node = &mut self.nodes[n as usize];
        self.pending.remap(&node.delta, keep);
        let mut it = keep.iter();
        node.succ.retain(|_| *it.next().unwrap());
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
            node.succ.insert(b)
        }
    }

    /// Removes `b` from `a`'s successors (D2: a foreign edge set aside).
    pub(crate) fn succ_remove(&mut self, a: NodeId, b: NodeId) {
        let node = &mut self.nodes[a as usize];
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
            if let Some(&(f, r)) = self.open_rets.get(&b)
                && !self.callers_own(f, a)
            {
                self.sink_node(a, r);
            }
        }
        if self.prov.is_some() {
            self.prov_edge(a, b, std::panic::Location::caller());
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
        let covered = self.copy_coverage(a, b);
        let covered = covered || self.subset_known(a, b) || self.offered_known(a, b);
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
        self.copy_to(
            a,
            b,
            Tokens::Slice(&toks),
            Scalars {
                prim,
                strs,
                sdelta: None,
                syms,
            },
        );
        if let Some(id) = whole {
            self.subset_learn(id, a, b, true);
            self.offered_learn(id, a, b);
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
        Scalars {
            prim,
            strs,
            sdelta,
            syms,
        }: Scalars<'_>,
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
    /// A singleton already held or an identical interned set needs no delivery.
    pub(super) fn copy_coverage(&self, src: NodeId, dst: NodeId) -> bool {
        let (a, b) = (&self.nodes[src as usize].pts, &self.nodes[dst as usize].pts);
        a.covered_by(b)
    }
    /// An interned set names one content, so a known subset pair applies to any
    /// nodes holding those sets. A destination with TOP can still drop an escaped
    /// writer and set its dropped flag.
    pub(super) fn subset_known(&mut self, src: NodeId, dst: NodeId) -> bool {
        let (a, b) = (&self.nodes[src as usize].pts, &self.nodes[dst as usize].pts);
        if !self.escaped.is_empty() && b.contains_tok(TOP) {
            return false;
        }
        let Some(hit) = self.sets.subset_known(a, b) else {
            return false;
        };
        self.charge_step(1);
        hit
    }

    /// Rule OFFERED (cost only; the solver's own identity: an arrival that
    /// was made before changes nothing). Every member of `src`'s interned
    /// set was offered to the NODE `dst` before, by a registration or a
    /// whole pop delivery (`offered_learn`), so offering them again adds no
    /// token: the caller skips them as it does for equal storage, for one
    /// probe of work. Unlike SUBSET-MEMO the record is about the node, not
    /// about its content, so it also answers when `dst` grew since and when
    /// the target holds TOP. Only escaped writers can be dropped, and the set of writers can
    /// only grow. A new escape can still affect the dropped flag, so the record
    /// tracks the epoch of the last offer.
    pub(super) fn offered_known(&mut self, src: NodeId, dst: NodeId) -> bool {
        if self.sets.offered_off || self.offer_observed() {
            return false;
        }
        let Some(a) = self.nodes[src as usize].pts.set_id() else {
            return false;
        };
        self.charge_step(1);
        let Some(at) = self.sets.offered_at(a, self.offered_key(dst)) else {
            return false;
        };
        let d = &self.nodes[dst as usize];
        let hit = !d.pts.contains_tok(TOP)
            || d.dropped()
            || at == self.later_epoch as u32
            || self.offered_epoch_sabotage;
        self.sets.offered_stats[1] += hit as u64;
        hit
    }

    /// Rule OFFERED at a pop of `src`: `toks`, what the pop delivers to
    /// `dst`, is a part of the set with id `held` (`None`: of no known set).
    /// While `src` still is that set, a record of it answers for the part as
    /// for the whole: every member was offered to `dst` before. One member
    /// is delivered unasked: the probe costs as much.
    pub(super) fn offered_known_pop(
        &mut self,
        held: Option<u64>,
        src: NodeId,
        dst: NodeId,
        toks: Tokens<'_>,
    ) -> bool {
        let changed = self.nodes[src as usize].pts.set_id() != held;
        if toks.len() < 2 || changed && !self.offered_pop_sabotage {
            return false;
        }
        let hit = self.offered_known(src, dst);
        self.sets.offered_stats[4] += hit as u64;
        #[cfg(any(test, debug_assertions))]
        if hit && !self.offered_sabotaged() {
            let d = &self.nodes[dst as usize];
            assert!(
                d.dropped() || toks.iter().all(|&t| d.pts.contains_tok(t)),
                "OFFERED: node {dst} ({}) lacks a member of node {src} ({}) and has no mark",
                self.labels[dst as usize],
                self.labels[src as usize]
            );
        }
        hit
    }

    /// Rule ESC-POP (cost only; the solver's own identity: an arrival that
    /// does nothing is not made). At a node that holds ⊤ and has the
    /// `dropped` mark, an escaped value (`escaped_beside_top`) arriving does
    /// nothing: `add_tokens` decides it after the other tokens, finds ⊤,
    /// and leaves it out: no member, no delta entry, no successor queued;
    /// the mark it would set is set. So a pop sets the escaped values of
    /// its delta apart once (`esc_split`) and such a successor is sent the
    /// rest: per pop the delta and one unit a successor instead of the
    /// delta for every successor. The verdict cannot change later: which
    /// values are escaped only grows, a node never loses ⊤, the mark is
    /// never cleared. Not while a mode records each arrival
    /// (`offer_observed`).
    pub(super) fn esc_target(&self, dst: NodeId) -> bool {
        let d = &self.nodes[dst as usize];
        let holds = match self.esc_pop_sabotage {
            0 => d.dropped() && d.pts.contains_tok(TOP),
            1 => d.pts.contains_tok(TOP),
            _ => true,
        };
        holds && !self.esc_pop_off && !self.esc_writer_bits.is_empty() && !self.offer_observed()
    }

    /// Rule ESC-POP: the pop's delta without its escaped values (`None`: it
    /// has none). One scan of the delta, charged.
    pub(super) fn esc_split(&mut self, delta: &Delta) -> Option<Delta> {
        self.charge_work(delta.len() as u64);
        if let Some(p) = self.prof.as_mut() {
            p.step[0] += delta.len() as u64;
        }
        let esc = &self.esc_writer_bits;
        let st = &self.source_text_bits;
        delta.without(|t| super::escaped_beside_top(esc, st, t))
    }

    /// Rule ESC-POP left `full` less `rest` out of a delivery to `dst`:
    /// exactly the escaped values, at a node that holds ⊤ and the mark.
    #[cfg(any(test, debug_assertions))]
    pub(super) fn esc_pop_check(&self, dst: NodeId, full: Tokens<'_>, rest: Tokens<'_>) {
        if self.esc_pop_sabotage != 0 {
            return;
        }
        let d = &self.nodes[dst as usize];
        let esc = &self.esc_writer_bits;
        let st = &self.source_text_bits;
        let apart = full
            .iter()
            .filter(|&&t| super::escaped_beside_top(esc, st, t))
            .count();
        assert!(
            d.pts.contains_tok(TOP)
                && d.dropped()
                && apart == full.len() - rest.len()
                && !rest.iter().any(|&t| super::escaped_beside_top(esc, st, t)),
            "ESC-POP: node {dst} ({}) is sent {} of {} values, {apart} of them escaped",
            self.labels[dst as usize],
            rest.len(),
            full.len()
        );
    }

    #[cfg(any(test, debug_assertions))]
    fn offered_sabotaged(&self) -> bool {
        self.sets.stale_id_sabotage
            || self.offered_node_sabotage
            || self.offered_epoch_sabotage
            || self.offered_pop_sabotage
    }

    /// Rule OFFERED: every member of `src`'s set (id `id` before the offer)
    /// was just offered to `dst` (`offered_known`). Left-out members count:
    /// the record says what was offered, not what is held.
    pub(super) fn offered_learn(&mut self, id: u64, src: NodeId, dst: NodeId) {
        if self.sets.offered_off
            || self.offer_observed()
            || src == dst
            || self.nodes[src as usize].pts.set_id() != Some(id)
        {
            return;
        }
        // A record names a set some node holds and a node: bounded by what
        // exists (16 bytes a record).
        let bound = self.nodes.len().max(1 << 20);
        let (key, epoch) = (self.offered_key(dst), self.later_epoch as u32);
        self.sets.offered_learn(id, key, epoch, bound);
    }

    fn offered_key(&self, dst: NodeId) -> u32 {
        match self.nodes[dst as usize].pts.set_id() {
            Some(b) if self.offered_node_sabotage => b as u32 | 1 << 31,
            _ => dst,
        }
    }

    /// A mode that records something at every arrival, also one that adds
    /// no token (the census of ⊤ edges by source, the relations lines, the
    /// filter check, the hold ledger and the k3 census, which read the
    /// node's sinks of that moment): rule OFFERED skips no arrival then.
    fn offer_observed(&self) -> bool {
        self.ledger.is_some()
            || self.k3_held.is_some()
            || self.relations.is_some()
            || self.ft_check.is_some()
            || self.diagnostic.as_ref().is_some_and(|d| d.census.is_some())
    }

    /// An escaped writer or a new TOP holder can change whether a repeated offer
    /// sets the dropped flag.
    pub(crate) fn later_changed(&mut self) {
        self.later_epoch += 1;
        if self.later_epoch as u32 == 0 {
            self.sets.offered_clear();
        }
    }

    /// The epoch counted every bit of the three sets (debug and test
    /// solves, at each late-escape prune and at the end of the solve).
    #[cfg(any(test, debug_assertions))]
    pub(crate) fn later_epoch_check(&self) {
        let ones = |v: &[u64]| v.iter().map(|w| w.count_ones() as u64).sum::<u64>();
        let bits = ones(&self.esc_writer_bits) + ones(&self.top_holders);
        assert_eq!(
            self.later_epoch, bits,
            "OFFERED: an escaped-writer or ⊤-holder bit was set past `later_changed`"
        );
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
            a.sorted_into(&mut members);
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
        let late = self.pending.len(&self.nodes[src as usize].delta) != 0;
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
        scalars: Scalars<'_>,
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
        if !self.escaped.is_empty()
            && Tokens::Delivery(delta, successor)
                .iter()
                .any(|&t| self.top_beside(t))
        {
            return false;
        }
        let batch = delta.batch_for(successor);
        let pts = self.nodes[src as usize].pts.clone();
        self.adopt_delivery(src, dst, pts, &batch, scalars);
        true
    }
    fn adopt_delivery(
        &mut self,
        src: NodeId,
        dst: NodeId,
        pts: crate::pts::Pts,
        batch: &Batch,
        Scalars {
            prim,
            strs,
            sdelta,
            syms,
        }: Scalars<'_>,
    ) {
        let top = (self.explain || self.diagnostic.is_some() || self.stop_top.is_some())
            && self.nodes[src as usize].pts.contains_tok(TOP)
            && !self.nodes[dst as usize].pts.contains_tok(TOP);
        if self.relations.is_some() {
            // `rel_generic_fn_arrival` for an adopted set (no `add_tokens_s`).
            if let Some(&bf) = self.tok_index.get(&TokKind::BuiltinFn(Native::Any))
                && pts.contains_tok(bf)
                && !self.nodes[dst as usize].pts.contains_tok(bf)
            {
                let line = format!("A addbf {dst} {bf} src={src} @solve/copy.rs:adopt_delivery");
                if let Some(r) = self.relations.as_mut() {
                    r.push(line);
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
        if before >> 20 != self.pts_entries >> 20
            && (self
                .budget
                .is_some_and(|(start, limit)| start.elapsed() > limit)
                || (self.max_pts != 0 && self.pts_entries > self.max_pts))
        {
            self.aborted = true;
        }
        self.add_syd(dst, &[], prim, strs, sdelta, syms);
        let node = &mut self.nodes[dst as usize];
        if !node.in_wl() {
            node.set_in_wl(true);
            self.wl.push_back(dst);
        }
    }
}
