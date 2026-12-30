//! Call wiring: a summarized call's arguments into its instance, and the
//! relative transfer of run results and arguments back to the call.
use super::*;

impl Model {
    pub(crate) fn bind_summarized(&mut self, call: CallId, ft: Tok) {
        if !self.has_this_term(self.tok_fn(ft)) {
            self.bind_layout(call, ft, None, 0);
        }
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
        let by_key = self.key_param(f).is_some();
        for i in 0..terms.len() {
            if i == vj && terms[i] != NO_NODE {
                match val {
                    // Rule REQLIT: the run's parameter holds its one
                    // Number (`fill_instance`), never the argument's values.
                    _ if by_num.is_some() => {}
                    // Rule R-KEY-RUN: the argument's primitives but its
                    // Strings, with what is known of them.
                    RunVal::Prim(_) if by_key && i < nargs => {
                        let a = self.calls[c].args[i];
                        self.cons(
                            a,
                            Cons::TypeIs {
                                mask: !prim::STR,
                                unknown: false,
                                dst: terms[i],
                            },
                        );
                    }
                    // Rule R-KEY-RUN: the argument's objects of that layout.
                    RunVal::Layout(lay) => {
                        if i < nargs {
                            let a = self.calls[c].args[i];
                            self.split_key(a, f, terms[i], lay);
                        }
                    }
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
                if let Some(mf) = merged_front
                    && (!exact || i == first)
                {
                    self.edge(a, mf);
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
        let cret = self.call_result_dst(call, f);
        if !self.funcs[f as usize].ret_own.is_empty() {
            let lives = self.sum.insts[inst as usize].own.clone();
            self.own_into(call, f, &terms, &lives, cret);
            if self.retown_sabotage {
                return;
            }
        }
        if r == NO_NODE {
            return;
        }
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

    /// Where a run of `f` bound at `call` returns: the call's result, or
    /// for a `new` of summarized `f` its body-result node (`Model::ctor_body`:
    /// the [[Call]] result is not the `new` result, ECMA-262 10.2.2).
    fn call_result_dst(&self, call: CallId, f: FnIdx) -> NodeId {
        match self.ctor_body.get(&(call, f)) {
            Some(&b) => b,
            None => self.calls[call as usize].ret,
        }
    }
}
