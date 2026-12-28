//! Instance filling: an instance's nodes and constraints copied from its
//! summary, the closure contexts it makes and its rest templates.
use super::*;

impl Model {
    pub(super) fn closure_maker(&self, f: FnIdx, x: Option<Tok>) -> bool {
        let Some(s) = self.sum.of.get(&f) else {
            return false;
        };
        (x.is_none() || s.this == NO_NODE) && s.maker
    }

    /// E2: a rest parameter's array is born by each call (ECMA-262 10.2.11
    /// FunctionDeclarationInstantiation: CreateArrayFromList of that call's
    /// remaining arguments), so its elements are that call's arguments only.
    /// A run with no receiver layout (`LAY_NONE`) births the rest template
    /// every such run shares (`fill_instance`), merging the arguments of
    /// every call; the per-site run of rule C (kind 7, `LAY_SITE`) births one
    /// array per call site instead. Bounded as rule C: a site inside an
    /// instance is its template.
    pub(super) fn rest_per_site(&self, f: FnIdx, lay: u32) -> bool {
        lay == LAY_NONE && self.funcs[f as usize].rest.is_some()
    }

    /// Apply the entries of every pending instance (a worklist: instances
    /// these entries ask for are queued behind, never built recursively).
    pub(crate) fn fill_instances(&mut self) {
        let mut i = 0;
        while i < self.sum.pending.len() {
            // Instances queue more instances: the work bound holds here too,
            // not only between worklist pops.
            if self.past_work_bound() {
                self.sum.pending.clear();
                return;
            }
            let (inst, base) = std::mem::take(&mut self.sum.pending[i]);
            i += 1;
            self.fill_instance(inst, &base);
        }
        self.sum.pending.clear();
    }

    fn fill_instance(&mut self, inst: u32, base: &[NodeId]) {
        let f = self.sum.insts[inst as usize].f;
        let s = self.sum.of[&f].clone();
        let lay = self.sum.insts[inst as usize].lay;
        let vc = self.sum.insts[inst as usize].vc;
        // Rule M1: a run of one string constant runs the clauses that
        // constant reaches: the bit of the clause it enters (the first case
        // equal to it, else the default; bit 63: none, no clause runs). The
        // run of the other primitives (`RunVal::Prim`) equals no label.
        let val = self.sum.insts[inst as usize].val;
        // Rule REQLIT: a run of one Number: its parameter and the locals
        // only it writes hold that Number (ECMA-262 10.2.1), and a computed
        // access under one of them names the one key its ToPropertyKey
        // spells (7.1.19: the canonical numeric String; `key_nodes`).
        let num = self.num_run_of(val);
        if let Some(num) = num {
            let a = self.atom(&num.to_string());
            for &c in &s.key_copies {
                let n = base[(c & !SLOT) as usize];
                if self.nodes[n as usize].frame == inst + 1 {
                    let lit = self.index_literal(num);
                    self.edge(lit, n);
                    self.key_nodes.insert(n, a);
                }
            }
            // A gated copy gets the Number through its gate alone.
            for &c in &s.key_gated {
                let n = base[(c & !SLOT) as usize];
                if self.nodes[n as usize].frame == inst + 1 {
                    self.key_nodes.insert(n, a);
                }
            }
        }
        let bit = match &s.switch {
            Some((_, labels)) if val != RunVal::Any && !labels.is_empty() => {
                let e = match val {
                    RunVal::Atom(x) => labels.iter().position(|l| *l == Some(x)),
                    _ => None,
                }
                .or_else(|| labels.iter().position(|l| l.is_none()));
                1u64 << e.unwrap_or(63)
            }
            _ => REACH_ALL,
        };
        let tr = |x: NodeId| {
            if is_slot(x) {
                base[(x & !SLOT) as usize]
            } else {
                x
            }
        };
        let mut kmap = Vec::with_capacity(s.calls.len());
        for (t, cs) in s.calls.iter() {
            let id = self.calls.len() as CallId;
            self.calls.push(map_call(cs, tr));
            self.sum.tmpl_of.insert(id, *t);
            self.sum.call_inst.insert(id, inst);
            // Rule R-IDX-SELF: the copy of the right side's call, by its
            // result node.
            if self.idx_self.calls.contains_key(t) {
                let r = self.calls[id as usize].ret;
                self.idx_self.ret.insert(r, id);
            }
            // The copy is the template's operation in this context: a
            // runtime protocol's call (`Model::protocol_calls`: the step of
            // an iterated value, ToPrimitive ...) stays one, so every rule
            // that asks gets the template's answer.
            if self.protocol_calls.contains(t) {
                self.protocol_calls.insert(id);
            }
            // The runtime's own run of an async step (`Model::step_calls`)
            // is one in every context: it resumes the suspended body
            // (ECMA-262 27.7.5.3 Await steps 3-5, 27.6.3.5
            // AsyncGeneratorResume), no program call of the generator
            // object (R-GEN-NOT-CALLABLE).
            if self.step_calls.contains(t) {
                self.step_calls.insert(id);
            }
            if let Some(&brand) = self.name_fold_calls.get(t) {
                self.name_fold_calls.insert(id, brand);
            }
            if lay != LAY_NONE || vc != NO_VC {
                self.sum.call_lay.insert(id, (lay, vc));
            }
            if let Some(&a) = self.call_lit.get(t) {
                self.call_lit.insert(id, a);
            }
            if let Some(&l) = self.str_index_len.get(t) {
                self.str_index_len.insert(id, l);
            }
            if self.code_unit_calls.contains(t) {
                self.code_unit_calls.insert(id);
            }
            kmap.push(id);
        }
        for &(i, g) in &s.expanded {
            self.sum.composed.insert((kmap[i as usize], g));
            self.activate(g, "composed");
        }
        for &(slot, ref toks, prim, refuted, seed_strs) in &s.seeds {
            // The summary's own slot is where the instance's seed came from
            // (the dump follows it to the ⊤'s origin).
            let saved = (self.cur_src, self.cur_why);
            self.cur_src = s.orig.get(slot as usize).copied().unwrap_or(NO_NODE);
            self.cur_why = u32::MAX;
            // The seed's Numbers are values its original node held when the
            // summary was built: that node's interval covers them (it only
            // grows).
            let saved_range = self.cur_range;
            self.cur_range = (self.cur_src != NO_NODE).then(|| self.rg(self.cur_src));
            // Its Strings likewise: that node's constants cover them
            // (`Node::strs` only grows). A birth field's synthetic seed
            // carries its generation strings directly.
            let (strs, syms) = match self.cur_src {
                src if src != NO_NODE => {
                    let n = &self.nodes[src as usize];
                    (n.strs, n.syms)
                }
                _ => (seed_strs, STRS_TOP),
            };
            let pm = self.prov_mode;
            self.prov_mode = crate::provenance::PM_SEED;
            // Rule R-SYM-DEFINE (seeds): its Symbols likewise keep the
            // identities that node holds (rule SYM-ID, `Node::syms`, a union
            // that only grows): `Symbol.hasInstance` in a summarized body is
            // the one well-known Symbol in every run, not a Symbol of
            // unknown identity (which sent zod's `defineProperty(_,
            // Symbol.hasInstance, ..)` in each `$constructor` run down the
            // any-key path).
            match self.symdef_off {
                true => self.add_s(base[slot as usize], toks, prim, strs),
                false => self.add_sy(base[slot as usize], toks, prim, strs, syms),
            }
            self.prov_mode = pm;
            self.cur_range = saved_range;
            if refuted {
                self.refute_own_test(base[slot as usize]);
            }
            (self.cur_src, self.cur_why) = saved;
        }
        // Closures born here carry this instance's nodes for their outer
        // terms, in the context those cells differ by (design §14.2): its
        // lexical context when they include its own frame, its closure
        // context when they are its outer terms only, else one context.
        let ctx = match self.toks[self.sum.insts[inst as usize].tok as usize] {
            TokKind::Func(_, c) => c,
            _ => NO_CTX,
        };
        // Rule SINKBIRTH: the copies whose result reaches only nodes every
        // run shares, with their shared operands; an outer slot is one only
        // without a closure context (it is then the template's own node).
        let (sinks, free) = self.sink_calls_of(f, &s);
        for sc in sinks.iter() {
            if !sc.via_outer || ctx == NO_CTX {
                let ok = sc.abs | if ctx == NO_CTX { sc.outer } else { 0 };
                self.sum.sink_calls.insert(kmap[sc.k as usize], ok);
            }
        }
        for (slot, g, terms, cap) in &s.closures {
            if *cap == CAP_ACTIVE {
                // A body composed into this one has no outer terms: every
                // one of its function objects runs it alike.
                let t = match self.sum.insts[inst as usize].tok {
                    t if *g == f => t,
                    _ => self.funcs[*g as usize].token,
                };
                self.add_tok(base[*slot as usize], t);
                continue;
            }
            let nodes: Vec<NodeId> = terms.iter().map(|&x| tr(x)).collect();
            let (key, clay) = match *cap {
                CAP_OWN => (lay, lay),
                CAP_OUTER if ctx != NO_CTX => (CTX_KEY | ctx, self.sum.ctx_lay[ctx as usize]),
                _ => (CTX_KEY | NO_CTX, LAY_NONE),
            };
            let t = self.closure_tok(*g, key, clay, vc, &nodes);
            self.add_tok(base[*slot as usize], t);
        }
        // Literals born here: one token per (literal, maker object), or one
        // per literal in an instance no object is the context of.
        // A run's rest array or arguments object is its own birth too (8.6.3,
        // 10.4.4.6/10.4.4.7: each call makes a fresh one, `call_filled`).
        // Rule R-ARGS-RUN: in the run no site, object or value keys (the
        // escaped, widened or unknown callers' run) it is born per
        // (template, the run's function value) (`Maker::Run`): a real token
        // the run reads and whose escape sinks what it holds. Calls of
        // different function values never share it (10.2.11 steps 22/26).
        // Rule R-ARGS-FN: the same holds in every other run. A run a
        // receiver layout, a call site or a value keys is one run per
        // function value (`bind_layout_run`), and its rest array or
        // `arguments` object is born per (template, the run's birth
        // context, the run's function value): the closures of one function
        // literal, called on one receiver, each hold their own call's
        // arguments. As a maker the token stands in the run's birth context
        // (`run_ctx`), where the run's other births are.
        // It is never the template token `Obj(tm, NO_CTX)`: that one is the
        // body's observation of every call's arguments (build.rs
        // `obs_toks`), which no run escapes through and no effect moves.
        // Rule R-RUN-IMAGE: a literal of a per-site run whose contents at
        // birth are run-free (`free_births`) is born in the run's site-free
        // context: one object per birth site, as in a run no site keys.
        let site_run = lay & !LAY_MASK == LAY_SITE && !self.runimage_off;
        // The object each birth's template token stands for in this
        // instance (`map_cons_toks`).
        let mut born: FxHashMap<Tok, Tok> = FxHashMap::default();
        for (i, &(slot, tm)) in s.births.iter().enumerate() {
            let image = site_run
                && !self.born_per_run(tm)
                && match free[i] {
                    RUN_FREE => true,
                    RUN_FREE_OUTER => ctx == NO_CTX,
                    _ => false,
                };
            let ctx = self.made_ctx(BORN, if image { LAY_NONE } else { lay }, vc);
            let tt = self.tok_index.get(&TokKind::Obj(tm, NO_CTX)).copied();
            let t = match tt {
                Some(_)
                    if self.born_per_run(tm)
                        && !match ctx == BORN {
                            true => self.argsrun_off,
                            false => self.argsfn_off,
                        } =>
                {
                    let ft = self.sum.insts[inst as usize].tok;
                    let c = self.made_at(ctx, Maker::Run(ft), vc);
                    self.site_tok(tm, c)
                }
                // Negative control (`argsrun_off`): the template again.
                Some(tt) if ctx == BORN && self.born_per_run(tm) => tt,
                _ => self.site_tok(tm, ctx),
            };
            self.add_tok(base[slot as usize], t);
            if let Some(tt) = tt.filter(|&tt| tt != t && !self.birth_toks_off) {
                born.insert(tt, t);
            }
            // Rule R-OBS-BIRTH: the shared (observation) node of a birth slot
            // observes every instance's birth, as the shared result node
            // observes every instance's result (below). The template token
            // the shared node holds keeps its birth state: obs nodes run read
            // rules only, so no run's effect (a callee's push) reaches it.
            // The shared node feeds reads outside the birth's own body (the
            // shared bodies of closures made here, through their captures; a
            // default parameter's initialiser; every obs node downstream),
            // and a binding there has no instance copy to join
            // (`BindingNodes::of`). With the edge every such node holds the
            // instance tokens too, whose per-token facts carry every effect,
            // so no fact is read off the template alone. Joining the template
            // costs no precision a run could keep: every per-token fact is
            // for the token's whole life, and the birth state lies below the
            // life state in each of them. The edge runs from an instance node
            // to an obs node, never back, so no effect runs twice and nothing
            // leaves the observation layer.
            if !self.obsbirth_off {
                let own = base[slot as usize];
                if let Some(&o) = s.orig.get(slot as usize) {
                    if o != NO_NODE && o != own {
                        self.edge(own, o);
                    }
                }
            }
            // With R-ARGS-RUN off: R-ARGS-BIRTH's own born token beside the
            // template for `arguments` (as before the rule).
            if Some(t) == tt && !self.rest_param_tmpls.contains(&tm) {
                let own = self.site_tok(tm, ctx);
                self.add_tok(base[slot as usize], own);
            }
        }
        // Rule R-OBS-SUPERSET: every shared (observation) node observes
        // every instance's copy of it. Facts are read off the shared body
        // (`BindingNodes::of`, site facts, DEADARM arm liveness, never-run
        // verdicts), so each shared node must hold a superset of what any
        // run holds there. The shared body runs read rules only
        // (`sum_skip`): every other rule with an output (a call's result, a
        // birth, `in`, `instanceof`, a Proxy or getter read, a for-in body,
        // ...) computes its value in the runs alone, and without this edge
        // the shared node keeps its entry value (an arm tested on it stays
        // closed, a local updated in that arm keeps the range it entered
        // with). The edge runs from an instance node to an obs node, never
        // back, so no effect runs twice and nothing leaves the observation
        // layer; where the shared node already held a superset it adds
        // nothing. It subsumes the result edge (below) and R-OBS-BIRTH.
        if !self.obsall_off {
            for (&own, &o) in base.iter().zip(s.orig.iter()) {
                if o == NO_NODE || o == own || !self.nodes[o as usize].obs {
                    continue;
                }
                self.edge(own, o);
            }
        }
        for &(a, b) in &s.edges {
            if bit != REACH_ALL && s.edge_reach.get(&(a, b)).is_some_and(|&m| m & bit == 0) {
                continue;
            }
            // An edge sends what its source holds now (`register_copy`):
            // the bound holds inside one fill too.
            if self.past_work_bound() {
                return;
            }
            self.edge(tr(a), tr(b));
        }
        for (i, (t, cs)) in s.calls.iter().enumerate() {
            // The shared result node observes every instance's result.
            if is_slot(cs.ret) {
                let r = self.calls[kmap[i] as usize].ret;
                let orig = self.calls[*t as usize].ret;
                self.edge(r, orig);
            }
        }
        for (ci, (h, c)) in s.cons.iter().enumerate() {
            if s.cons_reach.get(ci).is_some_and(|&m| m & bit == 0) {
                continue;
            }
            // Each rule replays on what its node holds now (`replay_cons`).
            if self.past_work_bound() {
                return;
            }
            let mut c2 = map_cons(c, tr, |k| {
                if k != NO_NODE && k & CALL != 0 {
                    kmap[(k & !CALL) as usize]
                } else {
                    k
                }
            });
            if !born.is_empty() {
                map_cons_toks(&mut c2, |t| born.get(&t).copied().unwrap_or(t));
            }
            // The copy stands where the body's rule does.
            let p = s.cons_pos.get(ci).copied();
            let saved = match (self.stop_top.as_mut(), p) {
                (Some(st), Some(p)) => Some(st.replay_at(p)),
                _ => None,
            };
            self.cons(tr(*h), c2);
            if let (Some(st), Some(saved)) = (self.stop_top.as_mut(), saved) {
                st.replay_done(saved);
            }
        }
    }

    /// The token of closure `g` made by an instance whose captured cells
    /// are keyed `key` (`SumState::ctx_of`), under lexical context `lay`
    /// and value chain `vc` (a run keyed by a value makes its own),
    /// whose nodes for `g`'s outer terms are `nodes`. The context's own
    /// nodes are those terms for every instance of that key, both ways:
    /// what the closure writes into a captured local reaches the instance
    /// that made it.
    pub(crate) fn closure_tok(
        &mut self,
        g: FnIdx,
        key: u32,
        lay: u32,
        vc: u32,
        nodes: &[NodeId],
    ) -> Tok {
        // A lexical maker named by a program call has finitely many
        // environments: one per (closure definition, maker site). An
        // outer-only capture inherits the maker's lexical layout. Keep
        // synthetic layouts and value chains out of the finite key.
        let (key, lay, vc) = if self.finite_fallback {
            if lay & !LAY_MASK == LAY_SITE && self.call_place.contains_key(&(lay & LAY_MASK)) {
                (lay, lay, NO_VC)
            } else {
                (0, LAY_NONE, NO_VC)
            }
        } else {
            (key, lay, vc)
        };
        let ctx = match self.sum.ctx_of.get(&(g, key, vc)) {
            Some(&c) => c,
            None => {
                let c = self.sum.ctx_nodes.len() as CallId;
                let cn: Vec<NodeId> = (0..nodes.len())
                    .map(|j| self.node_named("ctx", || format!("ctx{c}.{j}")))
                    .collect();
                self.sum.ctx_of.insert((g, key, vc), c);
                for &x in &cn {
                    self.rest_front_watch(x, NO_FN);
                }
                self.sum.ctx_nodes.push(cn);
                self.sum.ctx_lay.push(lay);
                self.sum.ctx_vc.push(vc);
                c
            }
        };
        let cn = self.sum.ctx_nodes[ctx as usize].clone();
        for (&x, &c) in nodes.iter().zip(cn.iter()) {
            self.edge(x, c);
            self.edge(c, x);
        }
        let t = self.tok(TokKind::Func(g, ctx));
        // A generator function's per-context `prototype` is one its
        // generator objects may inherit from (`FuncInfo::gen_fn_protos`).
        if let Some(gp) = self.funcs[g as usize].gen_fn_protos {
            let pa = self.atom("prototype");
            let f = self.field_r(t, pa);
            self.edge(f, gp);
        }
        t
    }

    /// Arguments and result of `call` into summarized function token `ft`.
    /// A function with a `this` term binds per receiver (`this_into`), the
    /// others their one instance.
    /// The any-element node of `f`'s rest template token (gen: the rest
    /// local's `TokKind::Obj(rest, NO_CTX)`, or its `arguments` object's,
    /// `call_filled`): the body's observation of every call's arguments
    /// (the `merged` edges of the call binding), an observation token
    /// (build.rs `obs_toks`). No run holds it under rule R-ARGS-RUN: the
    /// no-context run's object is its own birth per function value.
    pub(super) fn rest_template_any(&mut self, f: FnIdx) -> Option<NodeId> {
        let t = self.rest_template_tok(f)?;
        Some(self.field_any(t))
    }

    /// The rest template token of `f` (`rest_template_any`).
    pub(super) fn rest_template_tok(&mut self, f: FnIdx) -> Option<Tok> {
        let r = self.funcs[f as usize].rest?;
        // An interned set's id names one content for ever, and whether a
        // token is a template's is fixed at generation: the answer for an
        // id stands.
        let id = self.nodes[r as usize].pts.set_id();
        if let (Some(id), Some(&(at, found))) = (id, self.rest_template_memo.get(&f)) {
            if at == id {
                return found;
            }
        }
        let found = self.nodes[r as usize].pts.min_where(
            |t| matches!(self.toks[t as usize], TokKind::Obj(tm, NO_CTX) if self.call_filled(tm)),
        );
        if let Some(id) = id {
            self.rest_template_memo.insert(f, (id, found));
        }
        found
    }
}
