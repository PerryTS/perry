//! Callee binding: `this` and arguments of the calls a lookup's callee reaches.

use crate::model::*;

impl Model {
    /// Bind `call` to every function that shows up in `callee`, with `this`
    /// fixed to `origin` (the relation `callthis callee call origin`).
    ///
    /// The rule splits in two so a megamorphic site does not pay
    /// receivers × methods per call: `this` binds once per (method node,
    /// receiver), shared by every site that looks the same key up on that
    /// receiver (`ThisTo`), and arguments/result bind once per (call,
    /// function) through the call's relay node (`CallArgs`). A builtin
    /// namespace value runs per (call, receiver) as before (`BuiltinCallee`).
    /// The result is the same as one `CallThis` per (callee, call, origin).
    pub(crate) fn bind_via(&mut self, callee: NodeId, call: CallId, origin: Tok) {
        let pc = self.prov_call;
        if self.prov.is_some() {
            self.prov_call = call + 1;
        }
        self.bind_via_bound(callee, call, origin);
        self.prov_call = pc;
    }

    pub(super) fn bind_via_bound(&mut self, callee: NodeId, call: CallId, origin: Tok) {
        if !self.callthis_done.insert((callee, call, origin)) {
            return;
        }
        self.rel(|| format!("callthis {callee} {call} {origin}"));
        self.via_calls
            .entry((callee, origin))
            .or_default()
            .push(call);
        if self.this_done.insert((callee, origin)) {
            self.this_callee_open(callee);
            self.cons(callee, Cons::ThisTo { origin });
        } else {
            let mut toks = self.bufs.pop().unwrap_or_default();
            toks.clear();
            // R-THIS-CALLABLE: the functions of the set, in the set's order;
            // every other value is a no-op of `this_calls`.
            self.this_callable_into(callee, &mut toks);
            // A replay per new call is solve work.
            self.charge_work(toks.len() as u64);
            for &t in &toks {
                // Each token's binding replays rules: the bound holds here.
                if self.past_work_bound() {
                    break;
                }
                self.this_calls(t, origin, &[call]);
            }
            self.bufs.push(toks);
        }
        let relay = match self.relays.get(&call) {
            Some(&r) => r,
            None => {
                let r = self.node_l("callee-relay");
                self.nodes[r as usize].frame = self.call_run(call);
                self.relays.insert(call, r);
                self.cons(r, Cons::CallArgs { call });
                r
            }
        };
        if self.relay_done.insert((call, callee)) {
            self.edge_quiet(callee, relay);
        }
        let sites = self.callee_sites.entry(callee).or_default();
        let first = sites.is_empty();
        sites.push((call, origin));
        if first {
            self.cons(callee, Cons::BuiltinCallee);
        } else if self.builtin_callee.contains(&callee) {
            let mut toks = self.bufs.pop().unwrap_or_default();
            toks.clear();
            self.nodes[callee as usize].pts.sorted_into(&mut toks);
            // A replay per new call is solve work.
            self.charge_work(toks.len() as u64);
            for &t in &toks {
                if self.past_work_bound() {
                    break;
                }
                if self.per_receiver_callee(t) {
                    self.call_tok(call, t, Some(origin));
                }
            }
            self.bufs.push(toks);
        }
    }

    /// Rule R-THIS-CALLABLE: the values the `this` half acts on, a
    /// function, ⊤ and the any-native (`this_to`, `this_calls`,
    /// `fb_lookup_recv`). For every other value all three are no-ops.
    pub(super) fn this_acts_on(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            // R-GEN-NOT-CALLABLE: a generator object is no function.
            TokKind::Func(..) => !self.thiscallable_sabotage && !self.generator_object(t),
            TokKind::Top | TokKind::BuiltinFn(Native::Any) => true,
            _ => false,
        }
    }

    /// R-THIS-CALLABLE: the values of the instance half (`this_calls`),
    /// listed on the method node.
    fn this_listed(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Func(..))
            && !self.thiscallable_sabotage
            && !self.generator_object(t)
    }

    /// R-THIS-CALLABLE: the `this` half of method node `n` runs from now
    /// on: list the functions its set holds (`Model::this_callable`).
    fn this_callee_open(&mut self, n: NodeId) {
        if self.nodes[n as usize].this_callee() {
            return;
        }
        self.nodes[n as usize].set_this_callee(true);
        let mut fns = Vec::new();
        self.nodes[n as usize].pts.sorted_into(&mut fns);
        fns.retain(|&t| self.this_listed(t));
        self.this_callable.insert(n, fns);
    }

    /// R-THIS-CALLABLE: values `toks` joined method node `n`'s set.
    pub(crate) fn this_callable_join(&mut self, n: NodeId, toks: impl Iterator<Item = Tok>) {
        for t in toks {
            if !self.this_listed(t) {
                continue;
            }
            let fns = self
                .this_callable
                .get_mut(&n)
                .expect("a method node is listed when its this half opens");
            if let Err(i) = fns.binary_search(&t) {
                fns.insert(i, t);
            }
        }
    }

    /// R-THIS-CALLABLE: the functions method node `n`'s set holds now,
    /// ascending: the set's own order (`Pts::sorted_into`) less the values
    /// `this_calls` does nothing with. A function the set dropped (beside
    /// ⊤, `escaped_beside_top`) stays listed and is skipped here.
    fn this_callable_into(&self, n: NodeId, out: &mut Vec<Tok>) {
        let pts = &self.nodes[n as usize].pts;
        if let Some(fns) = self.this_callable.get(&n) {
            out.extend(fns.iter().copied().filter(|&t| pts.contains_tok(t)));
        }
        #[cfg(debug_assertions)]
        if !self.thiscallable_sabotage {
            let mut all = Vec::new();
            pts.sorted_into(&mut all);
            all.retain(|&t| self.this_listed(t));
            debug_assert_eq!(&all, out, "R-THIS-CALLABLE: the list of method node {n}");
        }
    }

    /// The `this` half of `call_tok(_, t, Some(origin))`.
    pub(super) fn this_to(&mut self, t: Tok, origin: Tok, calls: &[CallId]) {
        match self.toks[t as usize] {
            // It runs per (call, receiver) (`BuiltinCallee`).
            TokKind::BuiltinFn(n) if n != Native::Any => {}
            TokKind::Top | TokKind::BuiltinFn(_) => {
                if let Some(d) = self.diagnostic.as_mut() {
                    let n = d.cause_node;
                    for &c in calls {
                        d.unknown_calls.entry(c).or_insert((n, t == TOP));
                        d.unknown_callee.entry(c).or_insert(t);
                    }
                }
                let r = if self.explain {
                    let fs: Vec<String> = calls
                        .iter()
                        .map(|&c| {
                            let f = self.node_fn[self.calls[c as usize].ret as usize];
                            let p = if self.protocol_calls.contains(&c) {
                                " protocol"
                            } else {
                                ""
                            };
                            let name = self
                                .funcs
                                .get(f as usize)
                                .map_or("(no function)", |f| f.name.as_str());
                            format!("{name}#{c}{p}")
                        })
                        .collect();
                    let why = format!(
                        "receiver of a call of an unknown function value ({} callee, receiver {}, calls [{}])",
                        self.callee_name(t),
                        self.tok_name(origin),
                        fs.join(", ")
                    );
                    self.reason(&why)
                } else if self.diagnostic.is_some() {
                    let cs: Vec<String> = calls.iter().map(|c| c.to_string()).collect();
                    self.reason(&format!(
                        "receiver of a call of an unknown function value [call {}]",
                        cs.join(",")
                    ))
                } else {
                    self.reason("receiver of a call of an unknown function value")
                };
                if self.keysnap.is_some() {
                    if let Some(&c) = calls.first() {
                        self.keysnap_note(c, t, origin);
                    }
                }
                self.escape(origin, r);
            }
            TokKind::Func(..) if self.generator_object(t) => {}
            TokKind::Func(f, _) => {
                if !self.funcs[f as usize].lexical_this {
                    self.this_lookup(t, origin);
                }
            }
            _ => {}
        }
    }

    /// The instance half of `this_to`: each call bound through the method
    /// node binds its instance of `t` with this receiver.
    pub(super) fn this_calls(&mut self, t: Tok, origin: Tok, calls: &[CallId]) {
        if let TokKind::Func(f, _) = self.toks[t as usize] {
            if !self.funcs[f as usize].lexical_this
                && self.summarized(f)
                && !self.generator_object(t)
            {
                for &call in calls {
                    self.this_into(call, t, Some(origin));
                }
            }
        }
    }

    /// FB-RECV-BIND: receiver `origin` of function value `t` found by a
    /// method lookup joins `t`'s lookup node, the `this` input of every
    /// run a lookup's call binds (`fb_bind_run`).
    pub(super) fn fb_lookup_recv(&mut self, t: Tok, origin: Tok) {
        if let TokKind::Func(f, _) = self.toks[t as usize] {
            if !self.funcs[f as usize].lexical_this && !self.generator_object(t) {
                let n = self.fb_lookup_node(t);
                self.add_tok(n, origin);
            }
        }
    }

    /// FB-RECV-BIND: the lookup node of function value `t`.
    pub(crate) fn fb_lookup_node(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.fb_lookup_this.get(&t) {
            return n;
        }
        let n = self.node_l("fb-lookup-this");
        self.fb_lookup_this.insert(t, n);
        n
    }

    /// The argument half of `call_tok(call, t, Some(_))` (builtin namespace
    /// values excepted: they run per receiver, `BuiltinCallee`).
    pub(super) fn call_args(&mut self, call: CallId, t: Tok) {
        self.diagnostic_callee(call, t);
        if !self.inspect_hook_calls.is_empty() {
            self.inspect_hook_found(call, t);
        }
        match self.toks[t as usize] {
            TokKind::BuiltinFn(n) if n != Native::Any => {}
            TokKind::Top | TokKind::BuiltinFn(_) => {
                if self.bind_done.insert((call, t, u32::MAX - 2)) {
                    self.unknown_callee_args(call, t, false);
                }
            }
            // R-GEN-NOT-CALLABLE: the call of a generator object throws.
            TokKind::Func(..) if self.generator_object(t) => {}
            TokKind::Func(_, _) => self.bind_args(call, t),
            TokKind::Bound(_) => {
                if self.bind_done.insert((call, t, u32::MAX)) {
                    self.call_bound(call, t);
                }
            }
            // A bare marker under a key of this unit's object (`o.k()` with
            // `k` holding a parameter's own marker, DECISIONS 119): both
            // halves at once. `call_tok` records the call for the caller's
            // unit with the receiver described as its `this` (DECISIONS
            // 140), or escapes marker, receiver and arguments as a call of
            // an unknown function value, as whole does. (`this_to` has no
            // arm for a marker.)
            _ if self.bare_marker(t) => self.call_tok(call, t, None),
            _ => {}
        }
    }
}
