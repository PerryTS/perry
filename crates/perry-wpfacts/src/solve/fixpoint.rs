//! Running the solve: the worklist fixpoint, the late-escape prune, and
//! the inert bodies' detach and wake.

use super::*;
use crate::solve::copy::Scalars;

/// Work between two checks of the time budget (beside every 1024 pops).
const BUDGET_WORK_STEP: u64 = 1 << 22;

impl Model {
    /// Activation can resume after any intermediate fixpoint. Only the final
    /// verdict view can shed the indexes that drive propagation.
    pub(crate) fn release_solver_storage(&mut self) {
        assert!(self.verdict_view);
        let interrupted = self.aborted || !self.wl.is_empty() || self.pending.retained_bytes() != 0;
        for node in &mut self.nodes {
            node.succ.release_index();
            node.cons.release_indexes();
            if interrupted {
                node.delta = Default::default();
                node.set_in_wl(false);
            }
        }
        self.pending = Default::default();
        self.wl = Default::default();
        self.bufs = Default::default();
        self.fresh = Default::default();
        self.fresh_seen = Default::default();
        self.strs_scratch = Default::default();

        // Verdicts read the interned values directly. Adding TOP for
        // native-born values can repopulate the set index after solve().
        self.sets.clear();
        self.str_set_index = Default::default();
        self.sum_memo = Default::default();
        self.sum.ctx_of = Default::default();
        self.sum.vctx_of = Default::default();
        self.sum.shared_ctx_of = Default::default();
        self.sum.trap_ctx_of = Default::default();

        self.visits = Default::default();
        self.visits_named = Default::default();
        self.visits_any = Default::default();
        self.chain_done = Default::default();
        self.chain_has_done = Default::default();
        self.chain_recv_done = Default::default();
        self.walk_nodes = Default::default();
        self.walk_store_pending = Default::default();
        self.holder_nodes = Default::default();
        self.acc_groups = Default::default();
        self.this_done = Default::default();
        self.callthis_done = Default::default();
        self.callee_sites = Default::default();
        self.via_calls = Default::default();
        self.this_callable = Default::default();
        self.idx_done = Default::default();
        self.idx_atom_done = Default::default();
        self.idx_call_atom_done = Default::default();
        self.index_store_done = Default::default();
        self.const_index_done = Default::default();
        self.str_store_done = Default::default();
    }

    /// Queued bindings can reach parameters before the first worklist pop.
    pub(crate) fn mark_params(&mut self) {
        for f in 0..self.funcs.len() {
            for i in 0..self.funcs[f].params.len() {
                let p = self.funcs[f].params[i];
                if p != NO_NODE {
                    self.nodes[p as usize].set_param(true);
                }
            }
        }
    }

    /// D2: once the summaries are built, the rules inert bodies attached
    /// to nodes they do not own leave the graph (an observation holder's
    /// stay: a summary template, delivering nothing outside instances).
    pub(crate) fn detach_foreign(&mut self) {
        let Some(a) = self.act.as_mut().filter(|a| a.inert) else {
            return;
        };
        let mut foreign = std::mem::take(&mut a.foreign);
        let mut edges = Vec::new();
        for (&f, list) in foreign.iter_mut() {
            if !self.fn_inert(f) {
                continue;
            }
            for e in list.iter_mut() {
                match e {
                    crate::model::Foreign::Cons(h, ci, _, det) => {
                        if !self.nodes[*h as usize].obs {
                            if let Cons::HandRaise { region } =
                                self.nodes[*h as usize].cons[*ci as usize]
                                && let Some(k) = self.hand_raise.get_mut(&(*h, region))
                            {
                                *k -= 1;
                            }
                            self.nodes[*h as usize].cons[*ci as usize] = Cons::Detached;
                            *det = true;
                        }
                    }
                    crate::model::Foreign::Edge(x, y) => edges.push((*x, *y)),
                    crate::model::Foreign::Effect(_) => {}
                }
            }
        }
        for (x, y) in edges {
            let set_aside = self
                .act
                .as_ref()
                .is_some_and(|a| a.foreign_edges.contains(&(x, y)));
            if set_aside && !self.nodes[x as usize].obs {
                self.succ_remove(x, y);
            }
        }
        self.act.as_mut().unwrap().foreign = foreign;
    }

    /// D2: the inert bodies activated since the last fill: each node they
    /// own sends what it holds along its edges and through its rules (as
    /// registration and attachment would have, had the body been active),
    /// the rules they set aside are attached again, and a summarized one's
    /// generation-fed `this` gets its shared instance.
    pub(crate) fn wake_activated(&mut self) {
        loop {
            let q = match self.act.as_mut() {
                Some(a) if !a.woken.is_empty() => std::mem::take(&mut a.woken),
                _ => return,
            };
            for f in q {
                if self.aborted {
                    return;
                }
                let a = self.act.as_mut().unwrap();
                let nodes = a
                    .fn_nodes
                    .get_mut(f as usize)
                    .map(std::mem::take)
                    .unwrap_or_default();
                let foreign = a.foreign.remove(&f).unwrap_or_default();
                for &n in &nodes {
                    let mut i = 0;
                    while i < self.nodes[n as usize].succ.len() {
                        let b = self.nodes[n as usize].succ[i];
                        self.register_copy(n, b);
                        i += 1;
                    }
                    let mut ci = 0;
                    while ci < self.nodes[n as usize].cons.len() {
                        let c = self.nodes[n as usize].cons[ci];
                        self.replay_cons(n, c, ci as u32);
                        ci += 1;
                    }
                    let node = &mut self.nodes[n as usize];
                    if !node.in_wl() {
                        node.set_in_wl(true);
                        self.wl.push_back(n);
                    }
                }
                let saved = self.cur_fn;
                self.cur_fn = f;
                for e in foreign {
                    match e {
                        crate::model::Foreign::Cons(h, ci, c, det) => {
                            if det {
                                if let Cons::HandRaise { region } = c {
                                    *self.hand_raise.entry((h, region)).or_default() += 1;
                                }
                                self.nodes[h as usize].cons[ci as usize] = c;
                            }
                            self.own_refuted_cons(h, c);
                            self.replay_cons(h, c, ci);
                        }
                        crate::model::Foreign::Edge(x, y) => self.edge_quiet(x, y),
                        crate::model::Foreign::Effect(e) => self.apply_effect(e),
                    }
                }
                self.cur_fn = saved;
                if self.sum.of.contains_key(&f) {
                    self.eager_this(f);
                }
            }
        }
    }

    pub fn solve(&mut self) {
        self.solve_fixpoint();
        // The interned sets stay with their nodes; their index is the solve's.
        self.sets.clear();
    }

    /// R-ESCLATE (DECISIONS 42, `Model::top_beside`): an escaped value
    /// beside ⊤ is that ⊤. A node that held ⊤ and a value before the value
    /// escaped drops the value, as it does when ⊤ arrives after the escape
    /// (`add_tokens_s`) or the escaped value after ⊤. The prune visits every
    /// node and rebuilds each set that holds such a value, so the next one is
    /// due once the work since the last one ended reaches the node count and
    /// what that one cost: a solve's prunes cost at most its other work and
    /// one prune more. A prune's own work counts toward no prune. The work
    /// counter so sets when a prune runs, and that is not neutral: until
    /// its prune a covered value stays a member and the rules that read
    /// the set still use it, so a later prune leaves weaker facts (more
    /// writers and receivers listed), never false ones, and a change to
    /// what work is charged moves the prunes. The solve ends without a
    /// last prune. A dropped member leaves the node's delta too. One that escapes between two prunes may still
    /// be delivered: the node delivered ⊤ beside it, so the receiver holds
    /// ⊤ and drops it on arrival (`add_tokens_s`).
    pub(crate) fn prune_late_escaped(&mut self) {
        let late = std::mem::take(&mut self.late_esc);
        let start = self.work_total();
        #[cfg(any(test, debug_assertions))]
        self.later_epoch_check();
        let mut members = Vec::new();
        #[cfg(debug_assertions)]
        for n in 0..self.nodes.len() {
            debug_assert!(!self.nodes[n].pts.contains_tok(TOP) || self.is_top_holder(n as NodeId));
        }
        // Only a node holding ⊤ has a member to drop: the ⊤ holders, in node
        // order. The prune adds no node and no ⊤.
        for wi in 0..self.top_holders.len() {
            if self.stopped() {
                break;
            }
            let mut bits = self.top_holders[wi];
            while bits != 0 {
                let n = wi * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                self.prune_beside_top(n, &late, &mut members);
            }
        }
        self.late_esc_at = self.work_total();
        self.late_esc_cost = self.late_esc_at - start;
    }

    /// Node `n` holds ⊤ (`top_holders`).
    pub(crate) fn set_top_holder(&mut self, n: NodeId) {
        let w = n as usize / 64;
        if w >= self.top_holders.len() {
            self.top_holders.resize(w + 1, 0);
        }
        if self.top_holders[w] & (1 << (n % 64)) == 0 {
            self.later_changed();
        }
        self.top_holders[w] |= 1 << (n % 64);
    }

    pub(crate) fn is_top_holder(&self, n: NodeId) -> bool {
        self.top_holders
            .get(n as usize / 64)
            .is_some_and(|w| w & (1 << (n % 64)) != 0)
    }

    /// Node `n` of `prune_late_escaped`.
    fn prune_beside_top(&mut self, n: usize, late: &[Tok], members: &mut Vec<Tok>) {
        let esc = &self.esc_writer_bits;
        let st = &self.source_text_bits;
        let cover = |t: Tok| escaped_beside_top(esc, st, t);
        let node = &mut self.nodes[n];
        if !node.pts.contains_tok(TOP) {
            return;
        }
        // Every other member that escaped before this prune left at an
        // earlier one, or when it or ⊤ arrived.
        let holds = if late.len() < node.pts.len() {
            late.iter().any(|&t| cover(t) && node.pts.contains_tok(t))
        } else {
            members.clear();
            node.pts.sorted_into(members);
            members.iter().any(|&t| cover(t))
        };
        if !holds {
            return;
        }
        if self.ledger.is_some() || self.k3_held.is_some() {
            members.clear();
            node.pts.sorted_into(members);
            let gone: Vec<Tok> = members.iter().copied().filter(|&t| cover(t)).collect();
            self.ledger_again_beside_top(n as NodeId, &gone);
        }
        let esc = &self.esc_writer_bits;
        let st = &self.source_text_bits;
        let cover = |t: Tok| escaped_beside_top(esc, st, t);
        let node = &mut self.nodes[n];
        let old = std::mem::take(&mut node.pts);
        let before = old.len() as u64;
        node.pts = self.sets.retain(old, |t| !cover(t));
        let pending = self.pending.len(&node.delta) as u64;
        self.pending.retain(&mut node.delta, |t| !cover(t));
        node.set_dropped(true);
        self.charge_work(before + pending);
    }

    pub(crate) fn solve_fixpoint(&mut self) {
        assert!(
            !self.verdict_view,
            "wpfacts: a solve after the verdict view (native_values_unknown_to_verdicts)"
        );
        self.rel_phase = b'S';
        if self.spelled_atoms.is_none() {
            // A Number key's names that are no digit string are spelled
            // names (`strs::NUMBER_KEY_NAMES`): a program writes them.
            for name in strs::NUMBER_KEY_NAMES {
                self.atom(name);
            }
        }
        self.spelled_atoms.get_or_insert(self.atoms.len());
        self.mark_params();
        let mut delta = crate::delta::Delta::default();
        loop {
            self.prof_mark(NO_NODE, "activations");
            self.wake_activated();
            self.prof_mark(NO_NODE, "instances");
            self.fill_instances();
            #[cfg(test)]
            if let Some(f) = self.after_fill.take() {
                f(self);
            }
            self.prof_mark(NO_NODE, "settle");
            let gap = self.late_esc_cost.max(self.nodes.len() as u64);
            if !self.late_esc.is_empty()
                && self.work_total() >= self.late_esc_at.saturating_add(gap)
            {
                self.prof_mark(NO_NODE, "late escapes");
                self.prune_late_escaped();
            }
            // D2: a body activated above is no longer inert. Its earlier edges
            // are registered only by `wake_activated`: no node is
            // popped before that, so a popped node's edges are all
            // registered or set aside (`Model::rest_was_sent`).
            let woken = self.act.as_ref().is_some_and(|a| !a.woken.is_empty());
            if woken && self.copy_edge_sabotage != crate::model::CopyEdgeSabotage::Woken {
                continue;
            }
            let Some(n) = self.wl_pop() else {
                if self.sum.pending.is_empty()
                    && self.act.as_ref().is_none_or(|a| a.woken.is_empty())
                    && !self.settle_own_descs()
                    && !self.settle_enum_defs()
                    && !self.settle_for_in()
                    && !self.settle_val_runs()
                    && !self.settle_define()
                    && !self.settle_proto_first()
                    && !self.settle_null_end()
                    && !self.settle_own_stopped()
                    && !self.settle_realm_set()
                    && !self.settle_record_entry()
                    && !self.settle_spread_other()
                    && !self.settle_args_copies()
                    && !self.settle_argument_projections()
                    && !self.settle_bound_literals()
                    && !self.settle_not_error()
                    && !self.settle_plain_proto()
                    && !self.settle_ta_len()
                    && !self.settle_ta_len_chain()
                    && !self.settle_has_prop()
                    && !crate::builtins::settle_native_given(self)
                    && !self.settle_deleted_keys()
                    && !self.settle_birth_steps()
                    && !self.settle_index_copies()
                    && !self.settle_rest_len()
                {
                    break;
                }
                continue;
            };
            self.pops += 1;
            self.unwoken_pops += (woken && self.awaits_wake(n)) as u64;
            self.prof_mark(n, "");
            if self.aborted {
                return;
            }
            if self.inert_node(n) {
                // D2: an inert body's node keeps what it holds; its
                // activation re-delivers it (`wake_activated`).
                self.nodes[n as usize].set_in_wl(false);
                continue;
            }
            if self.profile.is_some() && self.pops & 0x3ffff == 0 {
                eprintln!("perry: wpfacts progress {}", self.size_line());
            }
            // The time budget is checked every 1024 pops, and also once the
            // work counter has advanced by `BUDGET_WORK_STEP` since the last
            // check: a pop can cost millions of work units, and then 1024
            // pops outlast any budget.
            if self.pops & 0x3ff == 0
                || self.work_total() >= self.budget_work_at.saturating_add(BUDGET_WORK_STEP)
            {
                self.budget_work_at = self.work_total();
                let over_time = self
                    .budget
                    .is_some_and(|(start, limit)| start.elapsed() > limit);
                if over_time || (self.max_pts != 0 && self.pts_entries > self.max_pts) {
                    self.aborted = true;
                    return;
                }
            }
            let (dprim, dstrs, dsyms, drange) = {
                let node = &mut self.nodes[n as usize];
                node.set_in_wl(false);
                self.pending.take(&mut node.delta, &mut delta);
                let taken = (
                    std::mem::take(&mut node.dprim),
                    node.dstrs(),
                    node.dsyms(),
                    node.drange() && node.prim & (prim::NUM | prim::STR) != 0,
                );
                node.set_dstrs(false);
                node.set_dsyms(false);
                node.set_drange(false);
                taken
            };
            if delta.is_empty() && dprim == 0 && !dstrs && !dsyms && !drange {
                continue;
            }
            // Is every member of the delta in the node's set? Each arrival
            // put it in both, and a prune takes it out of both. Not so once
            // the front of a rest array brought ⊤ here: an escaped member
            // left the set and stays in the delta taken above.
            let mut in_set = true;
            if self.nodes[n as usize].front_watch() && !delta.is_empty() {
                let ts: Vec<Tok> = delta.iter().copied().collect();
                let before = self.nodes[n as usize].pts.set_id();
                self.rest_front_arrived(n, &ts);
                in_set = before.is_some() && before == self.nodes[n as usize].pts.set_id();
            }
            // Only a node's string constants (`Node::strs`) and/or its
            // intervals (`model::range`: a Number's, a String's code) grew:
            // re-deliver them along the edges (STR with the constants, the
            // interval's kinds with it) and re-run only the rules that read
            // them (`Cons::carries_strs`, `Cons::carries_range`). Each lattice
            // keeps its own predicate.
            let meta_only = delta.is_empty() && dprim == 0;
            let rprim = if drange {
                self.nodes[n as usize].prim & (prim::NUM | prim::STR)
            } else {
                0
            };
            // Rule SYM-ID: grown Symbol identities (`Node::syms`) re-deliver
            // the Symbol with them and re-run the rules that read them
            // (`Cons::carries_syms`).
            let sprim = dprim
                | rprim
                | if dstrs { prim::STR } else { 0 }
                | if dsyms { prim::SYMBOL } else { 0 };
            let sstrs = self.nodes[n as usize].strs;
            let ssyms = self.nodes[n as usize].syms;
            // STRDELTA: every successor holds what the node delivered last
            // (`Node::strs_sent`; a new edge got the whole set at
            // registration), so the atoms gained since suffice
            // (`Model::join_strs_delta`). An inert body's foreign edge got
            // no registration: it takes the whole set, as before.
            let mut sdelta = std::mem::take(&mut self.strs_scratch);
            let use_sdelta =
                dstrs && self.strs_delta(self.nodes[n as usize].strs_sent, sstrs, &mut sdelta);
            self.strs_src_at = self.nodes[n as usize].strs_sent_at;
            if sprim & prim::STR != 0 {
                self.strs_epoch = self.strs_epoch.saturating_add(1);
                let node = &mut self.nodes[n as usize];
                node.strs_sent = sstrs;
                node.strs_sent_at = self.strs_epoch;
            }
            // Sets change interned (`SetTable::extend`); one made outside
            // this solve (an earlier solve, whose index is gone) is interned
            // here, so covering below stays a pointer test.
            let own = std::mem::take(&mut self.nodes[n as usize].pts);
            self.nodes[n as usize].pts = self.sets.intern(own);
            // The set this pop's delta is a part of.
            let held = self.nodes[n as usize].pts.set_id().filter(|_| in_set);
            delta.prepare();
            let delivery_overhead = delta.delivery_overhead();
            // Index loops (no clone of the lists): successors and
            // constraints appended while this runs already saw the full set.
            self.cur_src = n;
            self.cur_why = u32::MAX;
            let ncons0 = self.nodes[n as usize].cons.len();
            // Rule GUARD-ONCE (`solve/guard_once.rs`): the guards of a node
            // are charged for what the pop does with them: the scan of the
            // delta here, a test's verdict where its first open guard is
            // reached, an edge's probe per guard that fires. A guard reads
            // the delta and the primitive kinds, no interval or atoms.
            let gprim = dprim | if meta_only { 0 } else { rprim };
            let (gpass, entries0) = self.guard_pass(n, &delta, meta_only, ncons0);
            self.charge_work((delta.len() as u64 + 1) * entries0);
            if let Some(p) = self.prof.as_mut() {
                p.step[0] += (delta.len() as u64 + 1) * entries0;
            }
            if self.profile.is_some() {
                let e = self.label_work.entry(self.labels[n as usize]).or_default();
                e.1 += delta.len() as u64 * entries0;
                e.2 += 1;
            }
            if self.past_work_bound() {
                return;
            }
            // A value-copy edge delivers the source's Numbers with their
            // interval (`add_tokens`).
            self.cur_range = Some(self.rg(n));
            if self.prov.is_some() {
                (self.prov_mode, self.prov_rule) = (crate::provenance::PM_COPY, None);
                self.prov_in_set(0);
            }
            // Rule ESC-POP (`Model::esc_target`): the delta without its
            // escaped values, made when the first successor asks.
            let mut esc_rest: Option<Option<crate::delta::Delta>> = None;
            let mut i = 0;
            while i < self.nodes[n as usize].succ.len() {
                let s = self.nodes[n as usize].succ[i];
                let sd = (use_sdelta
                    && !self.act.as_ref().is_some_and(|a| {
                        !a.foreign_edges.is_empty() && a.foreign_edges.contains(&(n, s))
                    }))
                .then_some(&sdelta[..]);
                if self.try_copy_delivery(
                    n,
                    s,
                    i as u32,
                    &delta,
                    Scalars {
                        prim: sprim,
                        strs: sstrs,
                        sdelta: sd,
                        syms: ssyms,
                    },
                ) {
                    self.charge_work(1 + delivery_overhead);
                    if let Some(p) = self.prof.as_mut() {
                        p.step[1] += 1 + delivery_overhead;
                    }
                    if self.past_work_bound() {
                        return;
                    }
                    i += 1;
                    continue;
                }
                let covered = delta.is_empty() || self.copy_coverage(n, s);
                let covered = covered
                    || self.subset_known(n, s)
                    || self.offered_known_pop(held, n, s, Tokens::Delivery(&delta, i as u32));
                let full = Tokens::Delivery(&delta, i as u32);
                if !covered && esc_rest.is_none() && self.esc_target(s) {
                    esc_rest = Some(self.esc_split(&delta));
                    if self.past_work_bound() {
                        return;
                    }
                }
                let toks = match &esc_rest {
                    _ if covered => Tokens::Slice(&[]),
                    Some(Some(rest)) if self.esc_target(s) => Tokens::Delivery(rest, i as u32),
                    _ => full,
                };
                let visits = toks.len() as u64;
                // What the delivery carries; rule ESC-POP sends less.
                let sent = if covered { visits } else { full.len() as u64 };
                if sent != visits {
                    #[cfg(any(test, debug_assertions))]
                    self.esc_pop_check(s, full, toks);
                    self.esc_pop_stats[0] += 1;
                    self.esc_pop_stats[1] += sent - visits;
                }
                self.charge_work(visits + 1 + delivery_overhead);
                if let Some(p) = self.prof.as_mut() {
                    p.step[2] += visits + 1 + delivery_overhead;
                }
                if self.profile.is_some() {
                    self.label_work
                        .entry(self.labels[n as usize])
                        .or_default()
                        .0 += visits;
                }
                if self.past_work_bound() {
                    return;
                }
                if covered {
                    self.add_tokens_vd(s, toks, sprim, sstrs, sd, ssyms);
                } else {
                    // A delivery that leaves no token out makes a subset
                    // pair (rule SUBSET-EDGE). It is whole when the delta is
                    // the whole set: a part of it, of the same size.
                    let pts = &self.nodes[n as usize].pts;
                    let (id, all) = (pts.set_id(), sent == pts.len() as u64);
                    let by_size = self.copy_edge_sabotage == crate::model::CopyEdgeSabotage::Size;
                    let whole = all && (id == held || by_size);
                    self.left_out = false;
                    let extra = self.copy_to(
                        n,
                        s,
                        toks,
                        Scalars {
                            prim: sprim,
                            strs: sstrs,
                            sdelta: sd,
                            syms: ssyms,
                        },
                    );
                    // A value set apart was left out, as its arrival does.
                    self.left_out |= sent != visits;
                    if let Some(id) = id {
                        self.subset_learn(id, n, s, whole);
                        if whole || all && self.offered_pop_sabotage {
                            self.offered_learn(id, n, s);
                        }
                    }
                    self.charge_work(extra);
                    if let Some(p) = self.prof.as_mut() {
                        p.step[3] += extra;
                    }
                    if self.past_work_bound() {
                        return;
                    }
                }
                i += 1;
            }
            self.cur_range = None;
            self.strs_scratch = sdelta;
            let ncons = self.nodes[n as usize].cons.len();
            // The entries in list order (rules attached while this runs
            // already saw the full set). Rule GUARD-ONCE: where the guards
            // are kept apart, the entries that are no member guard, merged
            // by position with the open guards of each test the delta
            // admits; a fired guard and a test nothing admits are not
            // walked.
            let apart = matches!(
                gpass,
                guard_once::GuardPass::Idle | guard_once::GuardPass::Once
            );
            let mut runs = match gpass {
                guard_once::GuardPass::Once => self.guard_runs(n),
                _ => Vec::new(),
            };
            // Rule GUARD-SPLIT: every entry in list order; a member guard
            // is applied to its test's part of the delta.
            let mut split =
                (gpass == guard_once::GuardPass::Split).then(|| self.guard_split(&delta));
            let mut split_rest = 0;
            let rest_end = match self.nodes[n as usize].cons.guards() {
                Some(g) if apart => g.rest().len(),
                _ => ncons,
            };
            let mut ri = 0;
            let mut first_verdict = None;
            loop {
                let (mut i, mut run) = (usize::MAX, usize::MAX);
                if ri < rest_end {
                    i = match self.nodes[n as usize].cons.guards() {
                        Some(g) if apart => g.rest()[ri] as usize,
                        _ => ri,
                    };
                }
                for (k, r) in runs.iter().enumerate() {
                    if r.cur < r.end {
                        let at = self.guard_open(n, r.group, r.cur);
                        if at < i {
                            (i, run) = (at, k);
                        }
                    }
                }
                if i == usize::MAX {
                    break;
                }
                let c = self.nodes[n as usize].cons[i];
                let mut split_test = None;
                if let (Some(split), Cons::Guard { test, .. }) = (split.as_mut(), c) {
                    let rest = self.nodes[n as usize]
                        .cons
                        .guards()
                        .map_or(&[][..], |g| g.rest());
                    while rest.get(split_rest).is_some_and(|&r| (r as usize) < i) {
                        split_rest += 1;
                    }
                    // A set-aside guard is of the rest, charged for the delta.
                    if rest.get(split_rest) != Some(&(i as u32)) {
                        let at = self.guard_split_test(split, test);
                        self.guard_work(split.values(at).len() as u64 + 1);
                        split_test = Some(at);
                    }
                }
                let witness;
                let (toks, p) = if let Some(at) = split_test {
                    ri += 1;
                    let values = split.as_ref().unwrap().values(at);
                    (Tokens::Slice(values), gprim)
                } else if run == usize::MAX {
                    ri += 1;
                    let mut p = dprim;
                    let dropped = self.rerun_sabotage && c.rerun_added();
                    if !meta_only || (c.carries_range() && !dropped) {
                        p |= rprim;
                    }
                    if dstrs && c.carries_strs() && !dropped {
                        p |= prim::STR;
                    }
                    if dsyms && c.carries_syms() && !dropped {
                        p |= prim::SYMBOL;
                    }
                    if meta_only && p == 0 {
                        continue;
                    }
                    (Tokens::Pending(&delta), p)
                } else {
                    let Cons::Guard { test, from, dst } = c else {
                        unreachable!("an open guard is a member guard");
                    };
                    runs[run].cur += 1;
                    // The shared body skips a rule into no observation
                    // node (`sum_skip`): it decides nothing.
                    if self.sum_skip(n, &c) {
                        runs[run].kept.push(i as u32);
                        continue;
                    }
                    let by = match runs[run].by {
                        Some(by) => by,
                        None => {
                            self.guard_work(delta.len() as u64 + 1);
                            let mut by = self.guard_admit(test, Tokens::Pending(&delta), gprim);
                            if self.guard_once_sabotage == guard::GuardOnceSabotage::Test {
                                by = *first_verdict.get_or_insert(by);
                            }
                            let Some(by) = by else {
                                // Nothing admits the test: its guards stay
                                // open, none is applied.
                                runs.swap_remove(run);
                                continue;
                            };
                            runs[run].by = Some(by);
                            by
                        }
                    };
                    // The negative control: the guard fires on the first
                    // test's verdict, whatever its own test says.
                    if self.guard_once_sabotage == guard::GuardOnceSabotage::Test {
                        self.edge(from, dst);
                    }
                    // Each open guard of an admitted test is applied to
                    // what admitted it: it makes its edge, as on the delta.
                    match by {
                        guard::Admit::Prim => (Tokens::Slice(&[]), gprim),
                        guard::Admit::Tok(t) => {
                            witness = [t];
                            (Tokens::Slice(&witness), gprim)
                        }
                    }
                };
                self.cur_src = n;
                self.cur_why = u32::MAX;
                if self.prov.is_some() {
                    (self.prov_mode, self.prov_rule) = (crate::provenance::PM_RULE, Some((n, c)));
                    self.prov_in_set(0);
                }
                let rule0 = self.stop_top.as_mut().map(|s| s.enter_rule(n, c, i as u32));
                self.guard_fired = false;
                self.apply_tokens(n, &c, toks, p);
                if let (Some(r0), Some(s)) = (rule0, self.stop_top.as_mut()) {
                    s.leave_rule(r0);
                }
                if run != usize::MAX && !self.guard_fired {
                    runs[run].kept.push(i as u32);
                }
            }
            for r in runs {
                if r.by.is_some() {
                    self.nodes[n as usize]
                        .cons
                        .guards_fired(r.group, r.cur, &r.kept);
                }
            }
            delta.clear();
        }
        self.cur_src = NO_NODE;
        self.cur_why = u32::MAX;
        (self.prov_mode, self.prov_rule) = (crate::provenance::PM_ADD, None);
        if self.prov.is_some() {
            self.prov_in_set(0);
        }
        #[cfg(any(test, debug_assertions))]
        self.later_epoch_check();
        #[cfg(debug_assertions)]
        self.assert_shadowed_complete();
    }
}

impl Model {
    /// The next node off the worklist, in `wl_order`: FIFO unless a test
    /// (`FactsConfig::wl_order`) or `PERRY_FACTS_ORDER` asks for another.
    /// The fixpoint is the same under every order (`tests::order_independence`).
    fn wl_pop(&mut self) -> Option<NodeId> {
        // The unit suite in another order: `PERRY_FACTS_TEST_ORDER`
        // (as `PERRY_FACTS_ORDER`) replaces every test's own order.
        #[cfg(test)]
        if let Some(o) = crate::model::WlOrder::test_override() {
            self.wl_order = o;
        }
        match self.wl_order {
            crate::model::WlOrder::Fifo => self.wl.pop_front(),
            crate::model::WlOrder::Lifo => self.wl.pop_back(),
            crate::model::WlOrder::Shuffle(seed) => {
                if self.wl.is_empty() {
                    return None;
                }
                // xorshift64, seeded once per solve: one seed, one order.
                let mut x = self.wl_rng;
                if x == 0 {
                    x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
                }
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                self.wl_rng = x;
                let i = (x % self.wl.len() as u64) as usize;
                self.wl.swap_remove_back(i)
            }
        }
    }
}
