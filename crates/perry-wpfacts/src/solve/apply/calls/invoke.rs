//! Calls, constructs, raises and the runtime sinks values leave into.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_invoke(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        let pv = self.prov.is_some();
        match *c {
            Cons::Call { call } => {
                // RTREAD14: the runtime's message event is born when a value
                // first reaches a handler field it reads by name.
                if !self.runtime_event_born
                    && toks.len() > 0
                    && self.runtime_global_calls.iter().any(|&(_, c)| c == call)
                {
                    self.with_b(|m| builtins::runtime_global_event(m, call));
                }
                for &t in toks {
                    if self.past_work_bound() {
                        return;
                    }
                    // R-TOP-ARM: a builtin beside ⊤ is the ⊤ arm here.
                    if self.top_arm_skips(n, t, call) {
                        continue;
                    }
                    self.prov_tok(pv, t);
                    self.call_tok(call, t, None);
                }
            }
            Cons::CallThis { call, this } => {
                for &t in toks {
                    if self.past_work_bound() {
                        return;
                    }
                    if self.top_arm_skips(n, t, call) {
                        continue;
                    }
                    self.prov_tok(pv, t);
                    self.call_tok(call, t, Some(this));
                }
            }
            Cons::New { call } => {
                for &t in toks {
                    if self.past_work_bound() {
                        return;
                    }
                    // R-TOP-ARM at [[Construct]]: a builtin constructor
                    // beside ⊤ makes no native instance here.
                    if self.top_arm_skips(n, t, call) {
                        continue;
                    }
                    self.prov_tok(pv, t);
                    self.construct(call, t);
                }
            }
            Cons::NewProgram { call } => {
                for &t in toks {
                    self.construct_program(call, t);
                }
            }
            Cons::FromArrayLike { dst } => {
                for &t in toks {
                    self.from_array_like(t, dst);
                }
            }
            Cons::ReflectNew { call, new_target } => {
                for &target in toks {
                    self.cons(new_target, Cons::ReflectNewTarget { call, target });
                    // An unknown target may be any escaped class: each one,
                    // now or later, arrives here as an ordinary target.
                    if target == TOP && !self.sum.templates.contains(&call) {
                        let esc = self.escaped_classes;
                        self.cons(esc, Cons::ReflectNew { call, new_target });
                    }
                }
            }
            Cons::ReflectNewTarget { call, target } => {
                // HIR uses undefined for the omitted third argument, as the
                // runtime does: the target then also selects the allocation.
                if prim & prim::UNDEF != 0 {
                    self.construct(call, target);
                }
                for &new_target in toks {
                    self.reflect_construct(call, target, new_target);
                }
            }
            Cons::NewNamed { name, call } => {
                if !toks.is_empty() {
                    self.new_named(name, call);
                }
            }
            Cons::MCall { key, call } => {
                // R-TOP-ARM: a receiver holding ⊤ makes the call's implicit
                // callee ⊤ (`⊤.k` is ⊤): from now on no site of this call
                // runs a builtin's native model, whichever member node it
                // goes through (`top_arm_skips`). Set before this delta's
                // receivers bind, never cleared (monotone).
                if !self.topcallee_off
                    && !self.calls[call as usize].top_recv
                    && self.nodes[n as usize].pts.contains_tok(TOP)
                {
                    self.calls[call as usize].top_recv = true;
                }
                // The primitive kinds beside ⊤ add nothing to the call: the
                // call of the unknown value escapes the arguments and returns
                // ⊤ with every kind, which covers the primitive method's touch,
                // its primitive result and its container of primitives
                // (DECISIONS 42's reason, for a receiver's kinds). Made anyway,
                // the container is a value of its own at every ⊤ site the
                // result reaches: one per call site, each with field storage.
                if prim != 0 && !self.nodes[n as usize].pts.contains_tok(TOP) {
                    self.with_native(call, |m, call| builtins::prim_method(m, prim, key, call));
                }
                for &t in toks {
                    // BOUND1 R-WORK: one receiver's call charges its own
                    // steps past the replay's one per token: the bound is
                    // checked per receiver (WBOUND), as in every receiver
                    // loop of a call rule.
                    if self.past_work_bound() {
                        return;
                    }
                    self.prov_tok(pv, t);
                    self.method_on(t, key, call);
                }
            }
            Cons::Chain { origin, key, act } => {
                for &p in toks {
                    if self.past_work_bound() {
                        return;
                    }
                    self.prov_tok(pv, p);
                    self.chain_step(n, origin, p, key, act);
                }
            }
            Cons::Raise { region } => {
                if toks.contains(&TOP) {
                    self.raise_top(
                        region,
                        n,
                        "unknown code may throw in the region (an operation on ⊤)",
                        Some(crate::family_reach::TopBound::Propagated),
                    );
                }
            }
            Cons::HandRaise { region } => {
                if !toks.is_empty() {
                    self.raise_top(
                        region,
                        n,
                        "a native hands a value to unknown code, which may throw",
                        Some(crate::family_reach::TopBound::Propagated),
                    );
                }
            }
            Cons::InterpRuns { reason } => {
                if !toks.is_empty() {
                    let why = self.reasons[reason as usize].clone();
                    crate::builtins::set_dyn_eval(self, &why);
                }
            }
            Cons::TopSink { reason } | Cons::RuntimeStore { reason, .. } => {
                let retained = if let Cons::RuntimeStore { retained, .. } = c {
                    Some(*retained)
                } else {
                    None
                };
                let chain = self.chain_sinks.contains(&n);
                let saved = std::mem::replace(&mut self.chain_escape, chain);
                let root = self.ledger.as_mut().map(|l| l.enter_sink(n));
                for &t in toks {
                    if retained != Some(t) {
                        self.escape(t, reason);
                    }
                }
                if let (Some(l), Some(r)) = (self.ledger.as_mut(), root) {
                    l.leave(r);
                }
                self.chain_escape = saved;
            }
            Cons::OwnOnly { f, dst } => {
                self.add_prim(dst, prim);
                for &t in toks {
                    let flow = self.is_arg_marker(t)
                        || self
                            .param_marker
                            .get(&t)
                            .is_some_and(|&(g, j)| g == f && j != u32::MAX);
                    if !flow {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::CallerValue { dst, reason } => {
                self.add_prim(dst, prim);
                for &t in toks {
                    if self.is_marker(t) {
                        self.add_top(dst, |m| m.reasons[reason as usize].clone());
                        self.add_prim(dst, prim::ALL);
                    } else {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::HandOver { reason, ctor, arg } => {
                for &t in toks {
                    if self.is_marker(t) {
                        self.handed.insert((t, ctor, arg));
                        self.hand_over_marker(t, reason);
                        continue;
                    }
                    let stand_in = matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                        if self.foreign.contains_key(&tm));
                    // DECISIONS 149e: an array leaves by its element cell,
                    // a primitive method's container too (184).
                    let arr = self.is_cell_arr(t);
                    // A literal layout of this unit is handed over as one
                    // handed to a closed function is: the argument contract
                    // describes it key by key (`ctor_args_out`); it escapes
                    // once a census report broke its layout
                    // (`Gen::closed_ctor_literals`).
                    let lit = !stand_in
                        && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                            if matches!(self.tmpls[tm as usize].kind,
                                TmplKind::Class { literal_shape: true, .. }));
                    if !stand_in && !arr && !lit {
                        self.escape(t, reason);
                    }
                }
            }
            _ => unreachable!(),
        }
    }
}
