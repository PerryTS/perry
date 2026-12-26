//! Call wiring: a summarized call's arguments into its instance, and the
//! relative transfer of run results and arguments back to the call.
use super::*;

impl Model {
    pub(crate) fn bind_summarized(&mut self, call: CallId, ft: Tok) {
        if !self.has_this_term(self.tok_fn(ft)) {
            self.bind_layout(call, ft, None, 0);
        } else if self.fb_bind && !self.unit_mode && self.relays.contains_key(&call) {
            self.fb_bind_run(call, ft);
        }
    }

    /// Rule FB-RECV-BIND (`Model::fb_bind`): a method call binds the run
    /// of summarized `ft` once per (call, function): arguments and result
    /// as any call's, its `this` term fed by `ft`'s lookup node (the
    /// receivers every method lookup found `ft` on). In the fallback a run
    /// is keyed by its call site, never by a receiver (`bind_layout`), so
    /// the receivers are the run's inputs.
    fn fb_bind_run(&mut self, call: CallId, ft: Tok) {
        let src = self.fb_lookup_node(ft);
        let saved = self.fb_run_this.replace(src);
        self.bind_layout(call, ft, None, 0);
        self.fb_run_this = saved;
    }

    /// Arguments and result of `call` into instance `inst`.
    pub(super) fn wire_args(&mut self, call: CallId, inst: u32) {
        let pc = self.prov_call;
        if self.prov.is_some() {
            self.prov_call = call + 1;
        }
        self.wire_args_bound(call, inst);
        self.prov_call = pc;
    }

    fn wire_args_bound(&mut self, call: CallId, inst: u32) {
        let f = self.sum.insts[inst as usize].f;
        let terms = self.sum.insts[inst as usize].params.clone();
        let fparams = self.funcs[f as usize].params.clone();
        let c = call as usize;
        let nargs = self.calls[c].args.len();
        let shifted = self.calls[c].has_shifted_args();
        // A hidden capture parameter holds its class environment slot,
        // not what the call passes (DECISIONS 117, 127).
        let caps: Vec<Option<NodeId>> =
            (0..terms.len()).map(|i| self.capture_param(f, i)).collect();
        // A run of one function value: its called parameter holds that
        // value, whatever else the argument gains (`settle_val_runs`
        // binds the shared run then).
        let val = self.sum.insts[inst as usize].val;
        let vj = match val {
            RunVal::Any => usize::MAX,
            _ => {
                let s = &self.sum.of[&f];
                s.called
                    .or(s.switch.as_ref().map(|w| w.0))
                    .or(s.numkey)
                    .map_or(usize::MAX, |j| j as usize)
            }
        };
        let by_num = self.num_run_of(val);
        for i in 0..terms.len() {
            if i == vj && terms[i] != NO_NODE {
                match val {
                    // Rule REQLIT: the run's parameter holds its one
                    // Number (`fill_instance`), never the argument's values.
                    _ if by_num.is_some() => {}
                    // Rule M1: the parameter is one of those primitives.
                    RunVal::Prim(kinds) => {
                        self.add_s(terms[i], &Vec::new(), kinds, crate::model::STRS_NONE);
                    }
                    // Rule M1: the parameter is that string constant.
                    // The run is keyed by the text: a caller may pass a
                    // String born at run time (`STRS_RUN`).
                    RunVal::Atom(x) => {
                        let ss = self.str_set(&[x]);
                        let ss = self.run_born(ss);
                        self.add_s(terms[i], &Vec::new(), crate::model::prim::STR, ss);
                    }
                    RunVal::Func(t) => self.add_tok(terms[i], t),
                    RunVal::Any => unreachable!("the shared run has no keyed parameter"),
                }
                if self.nodes[fparams[i] as usize].obs && i < nargs {
                    let a = self.calls[c].args[i];
                    self.edge(a, fparams[i]);
                }
                continue;
            }
            let mut dsts = Vec::with_capacity(2);
            if terms[i] != NO_NODE {
                dsts.push(terms[i]);
            }
            if self.nodes[fparams[i] as usize].obs {
                dsts.push(fparams[i]);
            }
            for &d in &dsts {
                if let Some(env) = caps[i] {
                    self.edge(env, d);
                } else if shifted {
                    let a = self.argument_projection(call, i, false);
                    self.edge(a, d);
                } else if i < nargs {
                    let a = self.calls[c].args[i];
                    self.edge(a, d);
                } else {
                    self.add_prim(d, prim::UNDEF);
                }
            }
        }
        // This run's rest array holds this call's arguments after the
        // parameters (8.6.3 BindingRestElement), its `arguments` object every
        // argument (10.4.4.6), and none of another call.
        // A summary run's rest array keeps its elements merged: index
        // slots on its instance token lost the stored argument (OVMB39,
        // rest_instances: the run's read did not see the run's slot store).
        let rest = self.sum.insts[inst as usize].rest;
        let has_arguments = self.funcs[f as usize].has_arguments;
        // Rule ARGS-POS: an `arguments` object holds argument `i` at index
        // `i` as a rest array does (10.4.4.6 / 10.4.4.7 CreateDataProperty),
        // when the run's rest node is that object (not a user rest
        // parameter beside it).
        let rest_is_args = self.funcs[f as usize]
            .arguments
            .is_some_and(|a| self.funcs[f as usize].rest == Some(a.0));
        let exact = self.calls[c].spread.is_empty() && (!has_arguments || rest_is_args);
        let first = if has_arguments { 0 } else { terms.len() };
        // Rule R-REST-LEN: this call's count, for the run's rest array and
        // for the template's observation of every call.
        if rest != NO_NODE {
            let (lo, hi) = self.rest_len_of_call(c, terms.len());
            self.rest_len_bind(rest, lo, hi);
            if let Some(t) = self.rest_template_tok(f) {
                self.rest_len_join(t, crate::model::Iv::int(lo, hi));
            }
        }
        // Rule R-SPREAD-REST (`solve/rest_spread.rs`): the call's one last
        // spread binds the rest array by position; its plain arguments
        // keep their own index.
        let rest_pos = self.calls[c]
            .spread_pos
            .filter(|_| rest != NO_NODE && !shifted && !has_arguments)
            .filter(|_| self.calls[c].spread.len() == 1)
            .filter(|sp| self.rest_spread_applies(sp, terms.len()));
        let rest_fa = (rest != NO_NODE && !exact && rest_pos.is_none())
            .then(|| self.binding_rest_input(call, first, None, rest));
        let merged = (rest != NO_NODE)
            .then(|| self.rest_template_any(f))
            .flatten();
        // DEADFN15: the template's front gets this call's first rest
        // argument (any argument where positions are not known).
        let merged_front = match merged {
            Some(_) => self.rest_template_tok(f).map(|t| self.rest_front(t)),
            None => None,
        };
        // C3 (c): a rest array of `f` in a parameter or `this` of a run of
        // `f` may be another activation's.
        for &p in &terms {
            self.rest_front_watch(p, f);
        }
        let this_term = self.sum.insts[inst as usize].this;
        self.rest_front_watch(this_term, f);
        if rest != NO_NODE {
            if shifted {
                let tail = self.argument_projection(call, first, true);
                for d in [rest_fa, merged].into_iter().flatten() {
                    self.edge(tail, d);
                }
                if let Some(front) = merged_front {
                    let a = self.argument_projection(call, first, false);
                    self.edge(a, front);
                }
            }
            for i in first..if shifted { first } else { nargs } {
                let a = self.calls[c].args[i];
                let d = match rest_fa {
                    Some(fa) => fa,
                    None => self.binding_rest_input(call, first, Some(i), rest),
                };
                self.edge(a, d);
                if let Some(m) = merged {
                    self.edge(a, m);
                }
                if let Some(mf) = merged_front {
                    if !exact || i == first {
                        self.edge(a, mf);
                    }
                }
            }
        }
        let nspread = self.calls[c].spread.len();
        for j in 0..if shifted { 0 } else { nspread } {
            let s = self.calls[c].spread[j];
            let elems = self.binding_spread(s, self.thrown);
            if let Some(fa) = rest_fa {
                self.edge(elems, fa);
            }
            if let Some(sp) = rest_pos {
                self.rest_spread_bind(rest, s, elems, sp, terms.len());
            }
            if let Some(m) = merged {
                self.edge(elems, m);
            }
            if let Some(mf) = merged_front {
                self.edge(elems, mf);
            }
            let mut pos = Vec::new();
            for i in 0..terms.len() {
                if caps[i].is_some() {
                    continue;
                }
                if terms[i] != NO_NODE {
                    pos.push((i, terms[i]));
                }
                if self.nodes[fparams[i] as usize].obs {
                    pos.push((i, fparams[i]));
                }
            }
            match self.calls[c].spread_pos.filter(|_| nspread == 1) {
                Some(sp) => self.spread_pos_bind(s, sp, &pos),
                None => {
                    for (_, d) in pos {
                        self.edge(elems, d);
                    }
                }
            }
        }
        let r = self.sum.insts[inst as usize].ret;
        if r == NO_NODE {
            return;
        }
        let cret = self.call_result_dst(call, f);
        if self.ret_param_into(call, f) {
            return;
        }
        if !self.rel_into(call, inst + 1, &terms) {
            // A summary consisting only of an unwritten parameter copied
            // to its return passes this call's value back. Its shared
            // instance still observes every argument, but the caller must
            // not receive other calls' values (e.g. an identity helper
            // returning two distinct function arguments).
            let s = &self.sum.of[&f];
            let copy = match s.edges.as_slice() {
                [(from, to)]
                    if *to == s.ret
                        && is_slot(*from)
                        && is_slot(*to)
                        && s.seeds.is_empty()
                        && s.cons.is_empty()
                        && s.calls.is_empty()
                        && s.births.is_empty()
                        && s.closures.is_empty()
                        && self.calls[c].spread.is_empty() =>
                {
                    s.params
                        .iter()
                        .position(|p| p == from)
                        .filter(|&i| s.rel[i] && caps[i].is_none())
                }
                _ => None,
            };
            if let Some(i) = copy {
                match self.calls[c].args.get(i).copied() {
                    Some(a) => self.edge(a, cret),
                    None => self.add_prim(cret, prim::UNDEF),
                }
            } else {
                self.edge(r, cret);
            }
        }
    }

    /// Relative transfer (DECISIONS 44 (b)): with markers in the unit and
    /// no spread argument, what run `run`'s result returns of a relative
    /// parameter's marker family is `call`'s argument there. False when
    /// the call takes the result as it is (a copy edge).
    pub(crate) fn rel_into(&mut self, call: CallId, run: u32, params: &[NodeId]) -> bool {
        let c = call as usize;
        let n = params.len().min(self.calls[c].args.len());
        let rel: Vec<usize> = (0..n)
            .filter(|&i| params[i] != NO_NODE && self.nodes[params[i] as usize].rel())
            .collect();
        if self.param_marker.is_empty() || !self.calls[c].spread.is_empty() || rel.is_empty() {
            return false;
        }
        let r = self.run_ret(run);
        let cret = self.call_result_dst(call, self.run_fn(run));
        self.rel(|| format!("copy {r} {cret}"));
        self.cons(r, Cons::RetInto { call, run });
        for i in rel {
            let a = self.calls[c].args[i];
            self.cons(
                a,
                Cons::ArgInto {
                    call,
                    run,
                    i: i as u32,
                },
            );
        }
        true
    }

    /// The result node and the parameters of run `run`.
    fn run_ret(&self, run: u32) -> NodeId {
        match run & FN_RUN {
            0 => self.sum.insts[(run - 1) as usize].ret,
            _ => self.funcs[(run & !FN_RUN) as usize].ret,
        }
    }

    fn run_params(&self, run: u32) -> &[NodeId] {
        match run & FN_RUN {
            0 => &self.sum.insts[(run - 1) as usize].params,
            _ => &self.funcs[(run & !FN_RUN) as usize].params,
        }
    }

    /// `Cons::RetInto`: run `run`'s result values `toks` reach `call`'s
    /// result. A token of the family of the run's argument marker for
    /// parameter i (while it stays in its run) is that parameter's value at
    /// this call: for each marker `m` of the call's argument i, the same
    /// token of `m` (`Model::lift`). Every other token arrives as itself.
    pub(crate) fn ret_into(&mut self, call: CallId, run: u32, toks: Tokens<'_>, prim: u16) {
        let cret = self.call_result_dst(call, self.run_fn(run));
        let mut raw: Vec<Tok> = Vec::new();
        let mut lifted: Vec<Tok> = Vec::new();
        let mut args: Vec<Option<Vec<Tok>>> = Vec::new();
        for &t in toks {
            let (b, h) = self.fam.get(t as usize).copied().unwrap_or((0, 0));
            if h != run {
                raw.push(t);
                continue;
            }
            let Some(i) = self.param_of(run, b) else {
                raw.push(t);
                continue;
            };
            if args.len() <= i {
                args.resize(i + 1, None);
            }
            if args[i].is_none() {
                args[i] = Some(self.arg_markers(call, i));
            }
            for &m in args[i].as_ref().unwrap() {
                // Each lifted token is solve work, as a delivery is.
                self.charge_work(1);
                let x = self.lift(m, b, t);
                lifted.push(x);
            }
        }
        raw.extend(lifted);
        self.add(cret, &raw, prim);
    }

    /// `Cons::ArgInto`: argument i of `call` gains `toks`; each marker
    /// among them is what run `run`'s result returns of the parameter's
    /// marker family so far (`ret_into` lifts the later ones).
    pub(crate) fn arg_into(&mut self, call: CallId, run: u32, i: u32, toks: Tokens<'_>) {
        let ms: Vec<Tok> = toks
            .iter()
            .copied()
            .filter(|&t| self.is_marker(t))
            .collect();
        if ms.is_empty() {
            return;
        }
        let p = self.run_params(run)[i as usize];
        let Some(&b) = self.arg_marker_of.get(&p) else {
            return;
        };
        if self.fam_home(b) != run {
            return;
        }
        let r = self.run_ret(run);
        let held: Vec<Tok> = self
            .family(b)
            .into_iter()
            .filter(|&t| self.nodes[r as usize].pts.contains_tok(t))
            .collect();
        if held.is_empty() {
            return;
        }
        let mut out = Vec::with_capacity(ms.len() * held.len());
        for &m in &ms {
            for &t in &held {
                self.charge_work(1);
                out.push(self.lift(m, b, t));
            }
        }
        let cret = self.call_result_dst(call, self.run_fn(run));
        self.add(cret, &out, 0);
    }

    /// Where a run of `f` bound at `call` returns: the call's result, or
    /// for a `new` of summarized `f` its body-result node (`Model::ctor_body`:
    /// the [[Call]] result is not the `new` result, ECMA-262 10.2.2).
    fn call_result_dst(&self, call: CallId, f: FnIdx) -> NodeId {
        match self.ctor_body.get(&(call, f)) {
            Some(&b) => b,
            None => self.calls[call as usize].ret,
        }
    }

    /// The function of run `run`.
    fn run_fn(&self, run: u32) -> FnIdx {
        match run & FN_RUN {
            0 => self.sum.insts[(run - 1) as usize].f,
            _ => run & !FN_RUN,
        }
    }

    /// The parameter of run `run` whose argument marker is `b`.
    fn param_of(&self, run: u32, b: Tok) -> Option<usize> {
        self.run_params(run)
            .iter()
            .position(|p| self.arg_marker_of.get(p) == Some(&b))
    }

    /// The markers argument i of `call` holds now (none for an argument
    /// the call does not pass: the parameter is `undefined` there).
    fn arg_markers(&self, call: CallId, i: usize) -> Vec<Tok> {
        let Some(&a) = self.calls[call as usize].args.get(i) else {
            return Vec::new();
        };
        let mut v = Vec::new();
        self.nodes[a as usize].pts.sorted_into(&mut v);
        v.retain(|&t| self.is_marker(t));
        v
    }
}
