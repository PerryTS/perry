//! Call binding and constructor flow (escaping receivers are in `escape`).
use super::*;

impl Model {
    /// The native member `t` a named member-call site binds on its own
    /// receiver under the key it names (`Model::named_calls`): the site
    /// states that route itself. A borrowed, protocol or derived call has
    /// another call id or key and is no such binding.
    fn named_own_member(&self, call: CallId, t: Tok, this_tok: Option<Tok>) -> bool {
        let (Some(&(key, recv)), Some(r)) = (self.named_calls.get(&call), this_tok) else {
            return false;
        };
        let TokKind::BuiltinFn(Native::Member { identity, .. }) = self.toks[t as usize] else {
            return false;
        };
        identity
            .rsplit_once('.')
            .is_some_and(|(_, k)| k == self.atoms[key as usize])
            && self.nodes[recv as usize].pts.contains_tok(r)
    }

    /// Run `f` as the native `native` dispatched at `call`: a value it hands
    /// to unknown code may run there, throwing into the call's region
    /// (`Model::cur_native_call`); a STOP report names the native.
    pub(crate) fn native_frame<R>(
        &mut self,
        call: CallId,
        native: Option<Tok>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let prev = self.cur_native_call.replace(call);
        let saved = self.cur_native_callee;
        if let Some(t) = native {
            self.cur_native_callee = Some((call, t));
        }
        let pushed = native.is_some_and(|t| {
            self.stop_top
                .as_mut()
                .map(|s| s.natives.push((call, t)))
                .is_some()
        });
        let r = f(self);
        if pushed && let Some(s) = self.stop_top.as_mut() {
            s.natives.pop();
        }
        self.cur_native_callee = saved;
        self.cur_native_call = prev;
        r
    }

    pub fn call_tok(&mut self, call: CallId, t: Tok, this_tok: Option<Tok>) {
        self.call_tok_as(call, t, this_tok, false)
    }

    /// GeneratorResume / GeneratorResumeAbrupt (ECMA-262 27.5.3.3,
    /// 27.5.3.4; AsyncGeneratorResume 27.6.3.x) of generator object `t`,
    /// reached by its prototype's `next` / `return` / `throw` at `call`:
    /// the one run of its body, with the generator as receiver. Every
    /// other call of `t` is refused (R-GEN-NOT-CALLABLE, `call_tok`).
    pub(crate) fn resume_generator(&mut self, call: CallId, t: Tok) {
        self.call_tok_as(call, t, Some(t), true)
    }

    fn call_tok_as(&mut self, call: CallId, t: Tok, this_tok: Option<Tok>, resume: bool) {
        // Rule R-FAM: a call of a family summary is the call of each member
        // it denotes, on the same receiver and arguments (ECMA-262 7.3.14:
        // the [[Call]] of the one member the key named), each through its
        // own model: the union of their effects and results. The summary
        // itself is no unknown callee.
        if let TokKind::BuiltinFn(Native::Family(_)) = self.toks[t as usize] {
            if self
                .bind_done
                .insert((call, t, this_tok.unwrap_or(u32::MAX)))
            {
                for f in crate::builtins::family_member_toks(self, t) {
                    self.call_tok(call, f, this_tok);
                }
            }
            return;
        }
        // MATHB1B: the generic-arm call of a namespace pair does not bind
        // the original member: the pair's intrinsic arm is that call
        // (`Gen::namespace_pair`). Interpreted code replaces no namespace
        // member (R-INTERP-NS, owner 2026-12-13; the runtime refuses it); a
        // host object's (`console`, CWN Q2; the stdio streams) it may patch.
        if let Some((ns, key)) = self.ns_pair_of(call)
            && let TokKind::BuiltinFn(Native::Member { identity, .. }) = self.toks[t as usize]
            && identity.rsplit_once('.').is_some_and(|(n, k)| {
                crate::builtins::ns_by_name(n) == Some(ns) && k == self.atoms[key as usize]
            })
        {
            if crate::derive::callee::interp_patchable_host(ns, &self.atoms[key as usize]) {
                if self.interp_reachable() {
                    crate::builtins::interp_replaced_pair_call(self, call);
                } else if self.interp_linked {
                    self.ns_pair_replay.push(call);
                }
            }
            return;
        }
        if self.is_native_value(t) {
            return self.foreign_call(call, t, this_tok);
        }
        // Rule R-GEN-NOT-CALLABLE: a generator object has no [[Call]]
        // (`Model::generator_object`): the call throws a TypeError (7.3.13
        // Call step 2) whatever its receiver, the generator itself too
        // (`g.call(g)`); it binds nothing and its body does not run. Only
        // the protocol's own entry resumes it (`resume_generator`), and the
        // runtime's own run of a step (`Model::step_calls`).
        if !resume && self.generator_object(t) && !self.step_calls.contains(&call) {
            // Array.prototype.toString (23.1.3.36 step 3) calls `join`
            // only if IsCallable: otherwise a String, no throw.
            if self.tostring_join_calls.contains(&call) {
                let ret = self.calls[call as usize].ret;
                self.add_prim(ret, prim::STR);
            }
            return;
        }
        self.diagnostic_callee(call, t);
        self.note_has_instance_hook(call, t);
        if !self.named_own_member(call, t, this_tok) {
            crate::family_reach::callee(self, t);
        }
        // A builtin reads its arguments by position: with a spread, it
        // reads the positional view of the argument list (`with_native`
        // gives the same view to the models it runs).
        let call = if matches!(
            self.toks[t as usize],
            TokKind::BuiltinFn(_) | TokKind::Builtin(_)
        ) {
            self.builtin_args_view(call)
        } else {
            call
        };
        // A summarized parent's realm member called on a receiver: the
        // parent's summary (`summarized_member_call`).
        if let Some(o) = this_tok
            && self.with_b(|m| builtins::summarized_member_call(m, t, o, call))
        {
            return;
        }
        let native = self.native_frame(call, Some(t), |m| m.native_call(call, t, this_tok));
        if native {
            return;
        }
        if matches!(self.toks[t as usize], TokKind::Top | TokKind::BuiltinFn(_)) {
            if let Some(d) = self.diagnostic.as_mut() {
                let n = d.cause_node;
                d.unknown_calls.entry(call).or_insert((n, t == TOP));
                d.unknown_callee.entry(call).or_insert(t);
            }
            // An unknown callee sees only its own receiver token: that one
            // escapes; arguments and result are per call.
            if let Some(x) = this_tok {
                let r = if self.explain {
                    let ret = self.calls[call as usize].ret;
                    let f = self.node_fn[ret as usize];
                    let why = format!(
                        "receiver of a call of an unknown function value ({} callee in {}, call {call}{}, receiver {})",
                        self.callee_name(t),
                        self.funcs
                            .get(f as usize)
                            .map_or("(no function)", |f| f.name.as_str()),
                        if self.protocol_calls.contains(&call) {
                            ", protocol"
                        } else {
                            ""
                        },
                        self.tok_name(x)
                    );
                    self.reason(&why)
                } else if self.diagnostic.is_some() {
                    self.reason(&format!(
                        "receiver of a call of an unknown function value [call {call}]"
                    ))
                } else {
                    self.reason("receiver of a call of an unknown function value")
                };
                if self.keysnap.is_some() {
                    self.keysnap_note(call, t, x);
                }
                self.escape(x, r);
            }
            if !self.bind_done.insert((call, t, u32::MAX - 2)) {
                return;
            }
            self.unknown_callee_args(call, t, this_tok.is_none());
            return;
        }
        let key_this = this_tok.unwrap_or(u32::MAX);
        if !self.bind_done.insert((call, t, key_this)) {
            return;
        }
        if !self.inspect_hook_calls.is_empty() {
            self.inspect_hook_found(call, t);
        }
        match self.toks[t as usize] {
            TokKind::Top | TokKind::BuiltinFn(_) => unreachable!(),
            // Rule PXAPPLY: a direct call of a Proxy is its [[Call]]
            // (`proxy_call`: the apply trap or the forward, once its
            // target is callable).
            TokKind::Proxy(p) => {
                let c = match this_tok {
                    Some(this) => Cons::CallThis { call, this },
                    None => Cons::Call { call },
                };
                self.proxy_call(NO_NODE, c, p);
            }
            TokKind::Func(f, _) => {
                self.bind_args(call, t);
                if !self.funcs[f as usize].lexical_this {
                    self.this_into(call, t, this_tok);
                }
            }
            TokKind::Bound(_) => {
                // −0 tolerance: a bound function's arguments are observed.
                self.zs_call_args(call);
                self.call_bound(call, t)
            }
            TokKind::ClassObj(_) => {
                // Calling a class without `new` throws; nothing flows.
            }
            TokKind::Builtin(_) if self.protocol_calls.contains(&call) => {
                // The runtime's protocols (ToPrimitive, iteration, toJSON,
                // then) never call a constructor found under `constructor`.
            }
            TokKind::Builtin(ns) => self.with_b(|m| {
                let prev = std::mem::replace(&mut m.cur_this, this_tok);
                m.native_frame(call, Some(t), |m| {
                    builtins::call_builtin_tok(m, t, ns, call)
                });
                m.cur_this = prev;
            }),
            // The intrinsic Function prototype has [[Call]] and returns
            // undefined regardless of its receiver or arguments (20.2.3).
            TokKind::NativeProto(_, Some(BuiltinNs::Function)) => {
                self.add_prim(self.calls[call as usize].ret, prim::UNDEF);
            }
            TokKind::Obj(_, _)
            | TokKind::Proto(_)
            | TokKind::ObjectProto
            | TokKind::NativeProto(..)
            | TokKind::ModNs(_) => {
                // Not callable (TypeError) — unless it is a builtin object
                // that is a function (Proxy over a function etc., ⊤ anyway).
                // Array.prototype.toString (23.1.3.36 step 3): `join` is
                // called only if IsCallable; otherwise the result is the
                // String of Object.prototype.toString (20.1.3.6), no throw.
                if self.tostring_join_calls.contains(&call) {
                    let ret = self.calls[call as usize].ret;
                    self.add_prim(ret, prim::STR);
                }
            }
        }
    }

    /// ECMA-262 7.3.14 Call step 2 / 7.2.4 IsConstructor: token `t` is an
    /// ordinary object without [[Call]] and so without [[Construct]] (an
    /// object literal, an array, a plain instance, a class prototype object,
    /// a builtin prototype, a module namespace): calling it, or a builtin
    /// step that requires it to be a constructor, only throws a TypeError.
    pub(crate) fn no_call_tok(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::NativeProto(_, Some(BuiltinNs::Function)) => false,
            TokKind::NativeProto(..) | TokKind::ModNs(_) => true,
            _ => builtins::never_callable(self, t),
        }
    }

    /// Unknown callee (⊤ or an opaque builtin function value): arguments
    /// escape, the result is ⊤; with `sink_this` (no receiver token given),
    /// the call's own `this` escapes too.
    pub(super) fn unknown_callee_args(&mut self, call: CallId, t: Tok, sink_this: bool) {
        self.diagnostic_callee(call, t);
        if !self.realm_held && self.realm_nameable() && self.prov.is_some() {
            self.why_hold(
                if t == TOP {
                    "callee-top"
                } else {
                    "callee-builtin"
                },
                call,
                Some(t),
            );
        }
        if crate::unksrc::on() {
            let kind = if t == TOP {
                "callee-top"
            } else {
                "callee-builtin"
            };
            let why = format!("{:?}", self.toks[t as usize]);
            let f = crate::unksrc::call_fn(self, call);
            crate::unksrc::note(kind, &why, call, f);
            if !self.realm_held {
                crate::unksrc::held(kind, &why, call, f);
            }
        }
        // Unknown code runs, handed values or not: it holds the realm where
        // code beside the program may name it (`realm_nameable`).
        if !self.realm_held && self.realm_nameable() {
            let r = self.reason("an intrinsic of the realm: unknown code holds the realm");
            if self.keysnap.is_some() {
                self.keysnap_at(
                    true,
                    "unknown callee (unknown_callee_args)",
                    Some(call),
                    r,
                    Some(t),
                );
            }
            self.hold_realm(r);
        }
        // −0 tolerance: unknown code receives the arguments.
        self.zs_call_args(call);
        if t == TOP {
            self.top_calls += 1;
            crate::builtins::drain_ns_pair_replay(self);
        }
        let foreign = self.foreign_calls.contains(&call) || (t == TOP && self.foreign_fn_value);
        if t == TOP && !foreign {
            self.top_plain_calls.push((call, sink_this));
        }
        let r = if foreign && t == TOP && self.diagnostic.is_some() {
            // ROOTS2: the escape names its call, as below for a call of ⊤
            // that is not foreign code: the unknown callee decides.
            let r = self.reason(&format!(
                "passed to foreign code (a declared extern) [call {call}]"
            ));
            self.foreign_call_reasons.insert(r);
            r
        } else if foreign {
            match self.foreign_reason {
                Some(r) => r,
                None => {
                    let r = self.reason("passed to foreign code (a declared extern)");
                    self.foreign_reason = Some(r);
                    r
                }
            }
        } else if t == TOP && self.diagnostic.is_some() {
            let r = self.reason(&format!(
                "passed to a call of an unknown function value [call {call}]"
            ));
            self.family_reach.top_call_reasons.insert(r);
            r
        } else if t == TOP {
            let r = self.reason("passed to a call of an unknown function value");
            self.family_reach.top_call_reasons.insert(r);
            r
        } else {
            crate::builtins::anyfall(
                "opaque callee",
                &self.tok_name(t),
                &format!("call {call} this {:?}", self.calls[call as usize].this),
            );
            self.reason("passed to an opaque builtin function value")
        };
        let na = self.calls[call as usize].args.len();
        for i in 0..na {
            let a = self.calls[call as usize].args[i];
            self.sink_node(a, r);
        }
        let ns = self.calls[call as usize].spread.len();
        for i in 0..ns {
            let a = self.calls[call as usize].spread[i];
            self.sink_node(a, r);
        }
        if sink_this {
            match self.calls[call as usize].this {
                ThisArg::Node(n) => self.sink_node(n, r),
                ThisArg::Tok(x) => self.escape(x, r),
                ThisArg::Undef => {}
            }
        }
        let ret = self.calls[call as usize].ret;
        let region = self.calls[call as usize].region;
        // R-TOP-HOLDS: what a call of ⊤ throws or returns is a value ⊤
        // holds; an opaque builtin's is what its function value reaches.
        let bound = if t == TOP {
            Some(crate::family_reach::TopBound::Propagated)
        } else {
            crate::family_reach::tok_bound(self, t)
        };
        self.raise_top(
            region,
            ret,
            if t == TOP {
                "a call of an unknown function value may throw anything"
            } else {
                "an opaque builtin call may throw anything"
            },
            bound,
        );
        if t == TOP {
            self.add_tok(ret, TOP);
        } else {
            self.add_top_bounded(ret, bound, |_| {
                "result of an opaque builtin function value".into()
            });
        }
        self.add_prim(ret, prim::ALL);
    }

    /// Arguments and result of `call` into function token `t`: once per
    /// (call, function); only `this` differs between receivers.
    pub(crate) fn bind_args(&mut self, call: CallId, t: Tok) {
        let pc = self.prov_call;
        if self.prov.is_some() {
            self.prov_call = call + 1;
        }
        self.bind_args_bound(call, t);
        self.prov_call = pc;
    }

    pub(crate) fn bind_args_bound(&mut self, call: CallId, t: Tok) {
        self.diagnostic_callee(call, t);
        let TokKind::Func(f, _) = self.toks[t as usize] else {
            return;
        };
        self.activate(f, "call");
        if let Some(pat) = crate::model::why_act()
            && self.funcs[f as usize].name.contains(pat.as_str())
        {
            let c = &self.calls[call as usize];
            eprintln!(
                "perry: wpfacts: call {call} (result n{}, region n{}) binds {}",
                c.ret, c.region, self.funcs[f as usize].name
            );
        }
        if self.diagnostic.is_some() {
            self.diagnostic_reach(f, "call", call);
        }
        if !self.sum.ready {
            // Summaries do not exist yet: bind once they do.
            self.defer(crate::summary::Deferred::Bind(call, t));
            return;
        }
        if self.sum.templates.contains(&call) {
            // A summary's call: its instances bind.
            return;
        }
        if !self.bind_done.insert((call, t, u32::MAX - 1)) {
            return;
        }
        // What the callee's body throws reaches the call's region.
        let raise = self.raise_of(f);
        let region = self.calls[call as usize].region;
        self.edge(raise, region);
        if self.summarized(f) {
            self.bind_summarized(call, t);
            return;
        }
        let f = f as usize;
        let c = call as usize;
        // Rule ARGS-POS (ECMA-262 10.4.4.6 / 10.4.4.7 CreateDataProperty(obj,
        // ToString(index), args[index])): the `arguments` object holds this
        // call's argument `i` at index `i` when no spread hides the
        // positions; otherwise any argument at any index. A store either
        // way: an exact object's slot, or its elements, which end its
        // exactness (`index_slots_merge`). The HIR lowers `arguments` as the
        // rest local when the function has no rest parameter of its own:
        // it is no rest array then.
        let args_obj = self.funcs[f]
            .has_arguments
            .then_some(self.funcs[f].arguments)
            .flatten()
            .map(|a| a.0);
        let rest = self.funcs[f].rest.filter(|&r| Some(r) != args_obj);
        let args_any = match args_obj {
            Some(o) if !self.calls[c].spread.is_empty() => Some(self.rest_elem_node(o, None)),
            _ => None,
        };
        let args_all = args_obj.and(args_any);
        let nparams = self.funcs[f].params.len();
        let nargs = self.calls[c].args.len();
        if let Some(r) = rest {
            let (lo, hi) = self.rest_len_of_call(c, nparams);
            self.rest_len_bind(r, lo, hi);
        }
        debug_assert!(
            self.calls[c].arg_list != crate::model::ArgList::Complete
                || self.calls[c].spread.is_empty()
        );
        // A hidden capture parameter holds its class environment slot,
        // not what the call passes (DECISIONS 117, 127).
        let caps: Vec<Option<NodeId>> = (0..nparams)
            .map(|i| self.capture_param(f as FnIdx, i))
            .collect();
        let shifted = self.calls[c].has_shifted_args();
        if shifted {
            for (i, &cap) in caps.iter().enumerate() {
                let arg = cap.unwrap_or_else(|| self.argument_projection(call, i, false));
                self.edge(arg, self.funcs[f].params[i]);
            }
            for (arr, first) in [(rest, nparams), (args_obj, 0)] {
                if let Some(arr) = arr {
                    let tail = self.argument_projection(call, first, true);
                    let dst = self.rest_elem_node(arr, None);
                    self.edge(tail, dst);
                }
            }
        }
        for i in 0..if shifted { 0 } else { nargs } {
            let a = self.calls[c].args[i];
            if i < nparams {
                let p = self.funcs[f].params[i];
                self.edge(caps[i].unwrap_or(a), p);
            } else if let Some(rest) = rest {
                let exact = self.calls[c].spread.is_empty();
                let fa = self.rest_elem_node(rest, exact.then_some((i - nparams) as u32));
                self.edge(a, fa);
            }
            match (args_obj, args_all) {
                (_, Some(args_all)) => self.edge(a, args_all),
                (Some(o), None) => {
                    let d = self.rest_elem_node(o, Some(i as u32));
                    self.edge(a, d);
                }
                (None, None) => {}
            }
        }
        // Missing arguments are undefined.
        for i in (if shifted { nparams } else { nargs })..nparams {
            let p = self.funcs[f].params[i];
            match caps[i] {
                Some(env) => self.edge(env, p),
                None => {
                    self.add_prim(p, prim::UNDEF);
                    // R-UNSTATED: only the maker of this invocation can
                    // certify the end of its list. Do not pad the list:
                    // rest and arguments observe only supplied positions.
                    if self.chain_root.contains_key(&call)
                        && self.calls[c].arg_list != crate::model::ArgList::Complete
                    {
                        self.add_top(p, |_| "parameter past a model-made call".into());
                        self.add_prim(p, prim::ALL);
                    }
                }
            }
        }
        let nspread = self.calls[c].spread.len();
        for j in 0..if shifted { 0 } else { nspread } {
            let s = self.calls[c].spread[j];
            // Spread arrays: their elements may be any parameter. A spread
            // yields elements, never a method a computed key could name.
            let elems = self.binding_spread(s, self.read_region());
            let pos: Vec<(usize, NodeId)> = (0..nparams)
                .filter(|&i| caps[i].is_none())
                .map(|i| (i, self.funcs[f].params[i]))
                .collect();
            match self.calls[c].spread_pos.filter(|_| nspread == 1) {
                Some(sp) => self.spread_pos_bind(s, sp, &pos),
                None => {
                    for (_, p) in pos {
                        self.edge(elems, p);
                    }
                }
            }
            if let Some(rest) = rest {
                let fa = self.field_any_node_of_node(rest);
                self.edge(elems, fa);
            }
            if let Some(args_all) = args_all {
                self.edge(elems, args_all);
            }
        }
        // [[Construct]] (ECMA-262 10.2.2 steps 10-12): the `new` result is
        // the body's object result (`ctor_ret_objects`) or the this-object
        // (`ctor_this_result`), never the [[Call]] result with its
        // primitives. A class constructor is only ever constructed (its
        // [[Call]] throws, 10.2.1 step 2).
        if self.funcs[f].ctor_of.is_some() || self.construct_done.contains(&(call, t)) {
            return;
        }
        let cret = self.calls[c].ret;
        if self.funcs[f].foreign_params {
            // The parameter node a call binds lacks what is written there.
            self.edge(self.funcs[f].ret, cret);
            return;
        }
        let fret = self.funcs[f].rest_ret();
        let params = self.funcs[f].params.clone();
        let lives = self.own_lives(f as FnIdx);
        self.own_into(call, f as FnIdx, &params, &lives, cret);
        if self.retown_sabotage && !self.funcs[f].ret_own.is_empty() {
            return;
        }
        self.edge(fret, cret);
    }

    /// RULE R-RET-OWN (`gen/ret_own.rs`): `call`, bound to a run of `f`
    /// whose parameter nodes are `terms` and whose control nodes of
    /// `FuncInfo::ret_own` are `lives`, gets back what it passes at each
    /// position `f` yields (`FuncInfo::ret_own`), ECMA-262 10.2.1.3; the
    /// caller adds the run's rest. The binding is per callee: a call whose
    /// callee set holds other functions takes each one's result from its
    /// own binding. A hidden capture parameter holds its class environment
    /// slot. Where the call's list does not fix the position (a spread, a
    /// list the solver knows in part) or something outside the call
    /// protocol writes the parameter (`foreign_params`), the source is the
    /// run's own parameter node, which holds all of it. A position the
    /// caller itself returns (`CallSite::own_to`) is told to the caller,
    /// whose own calls add it.
    pub(crate) fn own_into(
        &mut self,
        call: CallId,
        f: FnIdx,
        terms: &[NodeId],
        lives: &[NodeId],
        cret: NodeId,
    ) {
        let c = call as usize;
        for (k, run) in lives.as_chunks::<2>().0.iter().enumerate() {
            let (live, part) = (run[0], run[1]);
            let i = self.funcs[f as usize].ret_own[k].0;
            let foreign = self.funcs[f as usize].foreign_params;
            let cap = self.capture_param(f, i as usize);
            let to = self.calls[c].own_to.as_ref().and_then(|to| {
                let p = to.iter().find(|&&(j, ..)| j == i)?;
                (!foreign && cap.is_none()).then_some((p.1, p.2))
            });
            if let Some((t, p)) = to {
                self.edge(live, t);
                self.edge(part, p);
                continue;
            }
            if cret == NO_NODE {
                continue;
            }
            self.rel(|| format!("retown {call} {f} {i}"));
            let cs = &self.calls[c];
            let term = terms.get(i as usize).copied().unwrap_or(NO_NODE);
            let from = if cap.is_some() {
                cap
            } else if foreign {
                Some(term)
            } else if cs.has_shifted_args() {
                Some(self.argument_projection(call, i as usize, false))
            } else if let Some(&a) = cs.args.get(i as usize) {
                Some(a)
            } else if cs.spread.is_empty() && cs.arg_list == crate::model::ArgList::Complete {
                None
            } else {
                Some(term)
            };
            let open = self.nodes[live as usize].prim != 0;
            let from = match from {
                Some(NO_NODE) => continue,
                Some(n) => n,
                None => {
                    let n = self.node_l("ret-own-missing");
                    self.add_prim(n, prim::UNDEF);
                    n
                }
            };
            if open {
                self.edge(from, cret);
            } else {
                self.cons(
                    live,
                    Cons::Guard {
                        test: crate::model::guard::NOT_UNDEF,
                        from,
                        dst: cret,
                    },
                );
            }
            // A narrowed return: the values of the argument it lets through.
            self.cons(
                part,
                Cons::Meet {
                    arg: from,
                    part,
                    dst: cret,
                },
            );
        }
    }

    /// `FuncInfo::ret_own`'s control nodes: the run's of an unsummarized `f`.
    fn own_lives(&self, f: FnIdx) -> Vec<NodeId> {
        self.funcs[f as usize]
            .ret_own
            .iter()
            .flat_map(|&(_, l, p)| [l, p])
            .collect()
    }

    /// Calling a bound function: its target with the bound this; bound +
    /// call args land in any parameter (positions shift).
    pub(super) fn call_bound(&mut self, call: CallId, t: Tok) {
        self.diagnostic_callee(call, t);
        let TokKind::Bound(b) = self.toks[t as usize] else {
            return;
        };
        if self.bound_synth.contains(&call) {
            self.join_merged(call, b, 0, None);
            return;
        }
        let c = self.calls[call as usize].clone();
        let (target, bthis, bargs, _) = self.bound[b as usize].clone();
        let mut args: Vec<NodeId> = bargs.clone();
        args.extend(c.args.iter().copied());
        let Some(call2) = self.solver_call_keyed(
            call,
            (crate::summary::MK_BOUND_CALL, b, 0),
            None,
            CallSite {
                arg_list: self.bound_arg_list(b, &c),
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Node(bthis),
                args,
                spread: self
                    .bound_list_spread
                    .get(&b)
                    .copied()
                    .into_iter()
                    .chain(c.spread.iter().copied())
                    .collect(),
                ret: c.ret,
                site: c.site,
                region: self.calls[call as usize].region,
                fwd_of: None,
                own_to: None,
            },
        ) else {
            return;
        };
        self.bound_synth.insert(call2);
        self.rel(|| format!("boundcall {call2} {call} {b}"));
        // PRIMB1: the argument list is `boundArgs ++ argumentsList`
        // (ECMA-262 10.4.1.1 step 4): the bound arguments are a prefix, so
        // each argument keeps its position shifted by the bound count and
        // the call's spreads stay spreads after them. Nothing else reaches
        // the target's parameters (no spread of the bound value itself,
        // whose computed read is its own `name`/`length` and
        // `Function.prototype`, not its arguments).
        self.cons(target, Cons::Call { call: call2 });
    }

    /// Bound value `b`'s merged call, per use `k` (0: a call, 1: `new`
    /// (`Cons::New`), 2: the construct of a built-in that makes its result
    /// with a constructor (`Cons::NewProgram`, `own` its own intrinsic)):
    /// bound args first, then every argument of every call routed here as a
    /// spread (the target may itself hold bound values, so these calls must
    /// not nest).
    fn bound_merged(&mut self, b: u32, k: u8, own: Option<BuiltinNs>) -> CallId {
        if let Some(&c) = self.bound_merged.get(&(b, k, own)) {
            return c;
        }
        let (target, bthis, bargs, _) = self.bound[b as usize].clone();
        let holder = self.tok(TokKind::Bound(b));
        let arr = self.node_l("bound-arr");
        self.add_tok(arr, holder);
        let sp = self.node_l("bound-spread");
        let ret = self.node_l("bound-ret");
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Projected,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: if k != 0 {
                ThisArg::Undef
            } else {
                ThisArg::Node(bthis)
            },
            args: bargs,
            spread: [arr, sp]
                .into_iter()
                .chain(self.bound_list_spread.get(&b).copied())
                .collect(),
            ret,
            site: 0,
            region: self.thrown,
            fwd_of: None,
            own_to: None,
        });
        self.bound_merged.insert((b, k, own), call);
        self.bound_synth.insert(call);
        self.rel(|| match own {
            None => format!("boundmerged {call} {b} {k}"),
            Some(own) => format!("boundmerged {call} {b} {k} {own:?}"),
        });
        self.cons(
            target,
            match k {
                0 => Cons::Call { call },
                1 => Cons::New { call },
                _ => Cons::NewProgram { call, own },
            },
        );
        call
    }

    /// A solver-made call `call` through bound value `b`: its arguments
    /// join the merged call's, its result is the merged call's.
    fn join_merged(&mut self, call: CallId, b: u32, k: u8, own: Option<BuiltinNs>) {
        let m = self.bound_merged(b, k, own);
        if m == call {
            return;
        }
        let c = self.calls[call as usize].clone();
        let (sp, ret) = (self.calls[m as usize].spread[1], self.calls[m as usize].ret);
        let holder = self.tok(TokKind::Bound(b));
        let fa = self.field_any(holder);
        for &a in &c.args {
            self.edge(a, fa);
        }
        for &s in &c.spread {
            self.edge(s, sp);
        }
        self.edge(ret, c.ret);
    }

    pub(super) fn bound_arg_list(&self, b: u32, c: &CallSite) -> crate::model::ArgList {
        use crate::model::ArgList;
        let bound = self.bound[b as usize].3;
        if self.bound_list_spread.contains_key(&b) {
            ArgList::Projected
        } else if c.arg_list == ArgList::Listed && bound == ArgList::Complete {
            // The bound arguments, then the list by index.
            ArgList::Listed
        } else if !c.spread.is_empty() {
            ArgList::Projected
        } else {
            c.arg_list.prepend(self.bound[b as usize].3)
        }
    }

    /// The argument list a builtin model reads for `call` (ECMA-262
    /// 13.3.8.1 ArgumentListEvaluation, 20.2.3.1 Function.prototype.apply
    /// with 7.3.19 CreateListFromArrayLike, 28.1.1 Reflect.apply): the
    /// models read positions, and a spread puts its elements at positions
    /// no one knows. Without a spread: `call` itself. With one: a call with
    /// the same receiver, spreads, result and region whose every position
    /// `i` holds each spread's elements (index keys and the any-index
    /// field: an array of unknown length can put any element anywhere) and
    /// every argument `args[j]` with `j <= i` (a spread before it shifts it
    /// right); a first argument no spread precedes stays alone at 0. The
    /// entries are the call's own positions, and one more when every own
    /// position is fixed; the last entry then holds the spread elements and
    /// every unfixed argument, which is what any later position holds, so
    /// `CallSite::arg` answers every position from it. The user-function binding reads
    /// a spread the same way (`bind_args`). One view per call; a view is
    /// its own view.
    pub(crate) fn builtin_args_view(&mut self, call: CallId) -> CallId {
        // `PERRY_FACTS_REACH_SPREAD_ARGS=0` (`reach::spread_args`): the
        // previous model, the call as it is.
        if self.calls[call as usize].spread.is_empty() || !self.reach_spread_args {
            return call;
        }
        if let Some(&v) = self.spread_view.get(&call) {
            return v;
        }
        let c = self.calls[call as usize].clone();
        let elems = match c.spread[..] {
            [s] => self.spread_elems_of(s),
            _ => {
                let elems = self.node_l("spread-view-elems");
                for &s in &c.spread {
                    let e = self.spread_elems_of(s);
                    self.edge(e, elems);
                }
                elems
            }
        };
        let fixed = (c.first_arg_fixed && !c.args.is_empty()) as usize;
        let n = c.args.len().max(fixed + 1);
        let mut args = Vec::with_capacity(n);
        for i in 0..n {
            if i < fixed {
                args.push(c.args[i]);
                continue;
            }
            let p = self.node_l("spread-view-arg");
            self.edge(elems, p);
            let hi = (i + 1).min(c.args.len());
            for &arg in &c.args[fixed.min(hi)..hi] {
                self.edge(arg, p);
            }
            args.push(p);
        }
        let v = self.solver_call_raw(
            call,
            CallSite {
                // No spread leads the list: `args[0]` is still the call's
                // own first argument, and the view says so.
                arg_list: crate::model::ArgList::Projected,
                ordered_spreads: Vec::new(),
                first_arg_fixed: fixed == 1,
                spread_pos: None,
                this: c.this.clone(),
                args,
                spread: c.spread.clone(),
                ret: c.ret,
                site: c.site,
                region: c.region,
                fwd_of: None,
                own_to: None,
            },
        );
        self.spread_view_source.insert(v, call);
        self.spread_view.insert(call, v);
        self.spread_view.insert(v, v);
        // A view of a solver-made bound call is solver-made too: a bound
        // value it reaches joins the merged call instead of nesting another.
        if self.bound_synth.contains(&call) {
            self.bound_synth.insert(v);
        }
        v
    }

    /// The elements of spread source `s` (a Load of the any-index key):
    /// one node per source, whichever call or model reads them. Every
    /// reader only reads it, so a solver-made call per callee or per
    /// receiver token adds no new load to `s`. Generation in an inert body
    /// (D2) makes its own: its load waits for the body's activation, and a
    /// reader outside it must not wait with it.
    pub(crate) fn spread_elems_of(&mut self, s: NodeId) -> NodeId {
        self.spread_read(SpreadProjection::Builtin(s))
    }

    /// Argument position `i` of `call` as a builtin that names its parameters
    /// reads it (ECMA-262 7.3.13 Call(F, V, argumentsList): the same list
    /// whatever way made the call). `None`: the call has no such argument.
    ///
    /// Without a spread: `args[i]`. With one, the position's own node: a list
    /// in index order (`ArgList::Listed`) and the one last spread of a source
    /// call (rule SPREAD-POS) are read under the position's index; any other
    /// spread gives every element and every argument it may shift there
    /// (`builtin_args_view`). Such a list may end before `i`: the node also
    /// holds undefined.
    pub(crate) fn builtin_arg_at(&mut self, call: CallId, i: usize) -> Option<NodeId> {
        if self.calls[call as usize].spread.is_empty() {
            return self.calls[call as usize].arg(i).copied();
        }
        let raw = self.spread_view_source.get(&call).copied().unwrap_or(call);
        let c = self.calls[raw as usize].clone();
        let listed = c.arg_list == crate::model::ArgList::Listed && c.spread.len() == 1;
        let fixed = match c.spread_pos {
            _ if listed => c.args.len(),
            Some(sp) if c.spread.len() == 1 => sp.fixed as usize,
            _ => 0,
        };
        if i < fixed {
            return c.args.get(i).copied();
        }
        if let Some(&n) = self.spread_arg_nodes.get(&(raw, i as u32)) {
            return Some(n);
        }
        let n = self.node_l("spread-arg-at");
        self.spread_arg_nodes.insert((raw, i as u32), n);
        self.add_prim(n, prim::UNDEF);
        match c.spread_pos {
            _ if listed => {
                let idx = self.index_literal((i - fixed) as u32);
                let region = self.thrown;
                self.cons(
                    c.spread[0],
                    Cons::IdxLoad {
                        idx,
                        dst: n,
                        shape: 0,
                        enumerable: false,
                        kept: false,
                        conv: false,
                        region,
                    },
                );
            }
            Some(sp) if c.spread.len() == 1 => {
                self.spread_pos_bind(c.spread[0], sp, &[(i, n)]);
            }
            _ => {
                let view = self.builtin_args_view(raw);
                if let Some(a) = self.calls[view as usize].arg(i).copied() {
                    self.edge(a, n);
                }
                // `PERRY_FACTS_REACH_SPREAD_ARGS=0`: the call as it is.
                if view == raw {
                    for &s in &c.spread {
                        let e = self.spread_elems_of(s);
                        self.edge(e, n);
                    }
                    for &a in &c.args {
                        self.edge(a, n);
                    }
                }
            }
        }
        Some(n)
    }

    pub(crate) fn binding_spread(&mut self, s: NodeId, region: NodeId) -> NodeId {
        self.spread_read(SpreadProjection::Elements(s, region))
    }

    fn share_spread(&self) -> bool {
        #[cfg(test)]
        if self.packet_scope.is_some() {
            return false;
        }
        !self.gen_inert(self.cur_fn)
    }

    fn spread_read(&mut self, projection: SpreadProjection) -> NodeId {
        let (s, exclude, region) = match projection {
            SpreadProjection::Builtin(s) => (s, None, self.read_region()),
            SpreadProjection::Elements(s, r) => (s, None, r),
            SpreadProjection::Foreign(s, tm, r) => (s, Some(tm), r),
            SpreadProjection::Suffix(..) | SpreadProjection::Argument(..) => {
                unreachable!("rest store input")
            }
        };
        let share = self.share_spread();
        if share && let Some(&e) = self.spread_elems.get(&projection) {
            return e;
        }
        let source = if let Some(tm) = exclude {
            let other = self.node_l("spread-foreign");
            self.cons(s, Cons::SpreadForeign { tm, dst: other });
            other
        } else {
            s
        };
        let e = self.node_l("spread-elems");
        let key = self.elem_key();
        self.cons(
            source,
            Cons::Load {
                key,
                dst: e,
                region,
            },
        );
        if share {
            self.spread_elems.insert(projection, e);
        }
        e
    }

    /// Rule SPREAD-POS (ECMA-262 13.3.8.1 ArgumentListEvaluation with
    /// 23.1.5.1): the one spread `s` of a call, its last argument after
    /// `sp.fixed` plain ones (`SpreadPosArgs`, carried by the call).
    /// Parameter `fixed + k` takes the `k`th value the spread's iteration
    /// yields: of a value whose iteration is the intrinsic one (`sp.src`),
    /// its read under the constant index `k`; of every other value, what
    /// iterating it yields (`sp.joined`); a parameter before the spread takes
    /// nothing from it. A token on `s` other than the call's own List
    /// (`Cons::SpreadForeign`) gives its elements to every parameter.
    /// `params`: (position, node) of each bound parameter.
    pub(crate) fn spread_pos_bind(
        &mut self,
        s: NodeId,
        sp: crate::model::SpreadPosArgs,
        params: &[(usize, NodeId)],
    ) {
        let region = self.read_region();
        let elems = self.spread_read(SpreadProjection::Foreign(s, sp.tm, region));
        for &(_, p) in params {
            self.edge(elems, p);
        }
        for &(i, p) in params {
            let Some(k) = (i as u32).checked_sub(sp.fixed) else {
                continue;
            };
            self.edge(sp.joined, p);
            let idx = self.index_literal(k);
            self.cons(
                sp.src,
                Cons::IdxLoad {
                    idx,
                    dst: p,
                    shape: 0,
                    enumerable: false,
                    kept: false,
                    conv: false,
                    region: self.read_region(),
                },
            );
        }
    }

    /// Rule R-SPREAD-REST (`solve/rest_spread.rs`): the one last spread `s`
    /// of a call (`sp`) into rest node `rest` of a run with `n` named
    /// parameters, `sp.fixed >= n`. `elems`: every value the spread yields;
    /// the rest array's elements take them by a store that moves no element
    /// (`rest_spread_sites`), its index slots their positions
    /// (`Cons::RestSpread`).
    pub(crate) fn rest_spread_bind(
        &mut self,
        rest: NodeId,
        s: NodeId,
        elems: NodeId,
        sp: crate::model::SpreadPosArgs,
        n: usize,
    ) {
        use crate::solve::rest_spread::sabotage;
        if self.rest_spread_sabotage != sabotage::ANY {
            let site = self.anon_store_site();
            self.rest_spread_sites.insert(site);
            let key = self.elem_key();
            self.cons(
                rest,
                Cons::Store {
                    key,
                    src: elems,
                    site,
                    region: self.thrown,
                },
            );
        }
        let region = self.read_region();
        let foreign = self.spread_read(SpreadProjection::Foreign(s, sp.tm, region));
        self.cons(
            rest,
            Cons::RestSpread {
                src: sp.src,
                joined: sp.joined,
                foreign,
                d: n as i32 - sp.fixed as i32,
                region,
            },
        );
    }

    /// Rule R-SPREAD-REST applies to a call with positional spread `sp`
    /// into a rest parameter after `n` named ones: no plain argument is
    /// missing before the spread (`d <= 0`: the demand of a slot never
    /// rises along a chain of forwards).
    pub(crate) fn rest_spread_applies(&self, sp: &crate::model::SpreadPosArgs, n: usize) -> bool {
        self.rest_spread_sabotage != crate::solve::rest_spread::sabotage::OFF
            && sp.fixed as usize >= n
    }

    pub(crate) fn field_any_node_of_node(&mut self, arr_node: NodeId) -> NodeId {
        self.rest_elem_node(arr_node, None)
    }

    /// The store relay of the rest array `arr_node` holds at index `at`
    /// (ECMA-262 10.2.11, 8.6.3 BindingRestElement: CreateArrayFromList of
    /// the remaining arguments in order): its index slot `at`
    /// (`Model::index_slot`), when the call has no spread argument before
    /// it; `None`: any element.
    pub(crate) fn rest_elem_node(&mut self, arr_node: NodeId, at: Option<u32>) -> NodeId {
        let ek = self.rest_key(at);
        // Elements of whatever array the node holds: a store relay. A rest
        // array is made from the arguments at indices 0..n: the store is an
        // element store (`elem_key`), which no named non-index key of the
        // array reads (`is_elem_array`), so an argument is never its
        // `indexOf` or `@@iterator`.
        let relay = self.node_named("elems-into", || format!("elems-into({arr_node})"));
        self.rest_store(arr_node, ek, relay);
        relay
    }

    /// One input per caller projection. An exact input has just args[i],
    /// regardless of the index i - first that the destination writes.
    /// A suffix has args[first..] and the spread elements, or the call's
    /// shifted argument projection at first. The call fixes which it is.
    /// Each destination keeps its own index, Store and anonymous site.
    pub(crate) fn binding_rest_input(
        &mut self,
        call: CallId,
        first: usize,
        argument: Option<usize>,
        rest: NodeId,
    ) -> NodeId {
        let at = argument.map(|i| (i - first) as u32);
        if !self.share_spread() {
            return self.rest_elem_node(rest, at);
        }
        let projection = match argument {
            Some(i) => SpreadProjection::Argument(call, i),
            None => SpreadProjection::Suffix(call, first),
        };
        let relay = match self.spread_elems.get(&projection) {
            Some(&n) => n,
            None => {
                let n = self.node_l("elems-into");
                self.spread_elems.insert(projection, n);
                n
            }
        };
        let key = self.rest_key(at);
        self.rest_store(rest, key, relay);
        relay
    }

    /// Rule R-REST-LEN: how many arguments call `c` leaves behind `n`
    /// formal parameters, as an interval. Only a complete list without a
    /// spread states its end (`ArgList::Complete`): exactly
    /// `max(0, argc - n)`. A call with one last spread passes its plain
    /// arguments and then any number more; every other list (a projection,
    /// a model-made call, shifted operands) states no count: `[0, 2^32-1]`.
    pub(crate) fn rest_len_of_call(&self, c: usize, n: usize) -> (i64, i64) {
        let call = &self.calls[c];
        if call.spread.is_empty()
            && call.arg_list == crate::model::ArgList::Complete
            && !call.has_shifted_args()
        {
            let k = call.args.len().saturating_sub(n) as i64;
            return (k, k);
        }
        let lo = match call.spread_pos {
            Some(sp) if call.spread.len() == 1 => (sp.fixed as usize).saturating_sub(n) as i64,
            _ => 0,
        };
        (lo, i64::from(u32::MAX))
    }

    fn rest_key(&mut self, at: Option<u32>) -> Key {
        match at {
            Some(i) => Key::Named(self.internal_atom(&format!("[[Index{i}]]"))),
            None => self.elem_key(),
        }
    }

    fn rest_store(&mut self, arr_node: NodeId, key: Key, relay: NodeId) {
        let site = self.anon_store_site();
        self.rest_bind_sites.insert(site);
        self.cons(
            arr_node,
            Cons::Store {
                key,
                src: relay,
                site,
                region: self.thrown,
            },
        );
    }

    pub fn anon_store_site(&mut self) -> SiteId {
        // A store performed by call binding (rest arrays): never a template
        // writer, because rest arrays are Arr templates.
        let id = self.stores.len() as SiteId;
        self.stores.push(StoreSite {
            proto_first: None,
            module: 0,
            func: 0,
            desc: "binding".into(),
            ctor_phase_of: None,
            birth: true,
            ctor_fn: None,
            key_value: None,
            in_loop: None,
            run_own: RunOwn::No,
            define_attrs: None,
            proto_named: false,
            assign: false,
            copy_define: false,
            reflect_receiver: false,
            proto_checked: false,
            proto_of: None,
        });
        id
    }

    /// `new t(args)`.
    /// `new Name(...)` of a builtin constructor, once per call.
    pub(crate) fn new_named(&mut self, name: Atom, call: CallId) {
        if !self.sum.ready {
            self.defer(crate::summary::Deferred::NewNamed(name, call));
            return;
        }
        if !self.construct_done.insert((call, TOP)) {
            return;
        }
        let a = name;
        let name = self.atoms[name as usize].clone();
        if name == proxy::PROXY_NEW {
            return self.proxy_new(call);
        }
        // `new K(...)` evaluates the global binding `K` (ECMA-262 13.3.5.1):
        // what the program stored over it (`program_global_fn`) is
        // constructed too. Perry lowers a literal builtin name to the
        // intrinsic (below), node constructs the stored value: the union
        // is true of both.
        if builtins::global_any_names(&name) {
            builtins::global_any_new(self, &name, call);
        }
        if builtins::program_global_fn(self, &name) {
            let g = self.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
            let f = builtins::global_field(self, g, a);
            self.cons(f, Cons::New { call });
        }
        // HOSTCTOR: a provider global whose value declares its [[Construct]]
        // (`new Element()`): `new` of every value the global holds
        // (`host::effects::global_load`: the provider's interface object and
        // what the program stored over it). Perry's by-name model does not
        // run: the provider declared the global.
        if crate::host::construct::global_entry(&name).is_some() {
            let v = self.node_l("host-global-new");
            crate::host::effects::global_load(self, &name, v);
            self.cons(v, Cons::New { call });
            return;
        }
        self.with_native(call, |m, call| builtins::construct_named(m, &name, call));
    }

    /// The token `new` at `call` gives template `tm`: one per birth site. A
    /// template-wide mark already on the template's own token holds for it.
    pub(crate) fn site_tok(&mut self, tm: TmplId, call: CallId) -> Tok {
        let k = TokKind::Obj(tm, call);
        if let Some(&t) = self.tok_index.get(&k) {
            return t;
        }
        let t = self.tok(k);
        if let Some(&w) = self.tok_index.get(&TokKind::Obj(tm, NO_CTX)) {
            if let Some(&r) = self.escaped.get(&w) {
                self.escape(t, r);
            }
            if let Some(&(kind, r)) = self.hard.get(&w) {
                self.mark_hard(t, kind, r);
            }
        }
        t
    }

    /// Birth-site tokens a template-wide mark on `t` also holds for.
    pub(super) fn wide_sites(&self, t: Tok) -> Vec<Tok> {
        match self.toks[t as usize] {
            TokKind::Obj(tm, NO_CTX) => self.site_toks.get(&tm).cloned().unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    pub fn construct(&mut self, call: CallId, t: Tok) {
        if self.is_native_value(t) {
            return self.foreign_call(call, t, None);
        }
        self.diagnostic_callee(call, t);
        if !self.sum.ready {
            self.defer(crate::summary::Deferred::Construct(call, t));
            return;
        }
        if !self.construct_done.insert((call, t)) {
            return;
        }
        // R-DV-READONLY (a): a watched `new DataView` runs another callee.
        crate::dv_watch::construct(self, call, t);
        let c = self.calls[call as usize].clone();
        // `new` of a `node:vm` function (`new vm.Script(src)`, its value
        // through the module object): it compiles source text its methods
        // run, so interpreted code runs where this construct runs (DECISIONS
        // 225/235), as at a call of one (`builtins::ns_method_inner`).
        if let TokKind::BuiltinFn(Native::Member { identity, .. }) = self.toks[t as usize]
            && builtins::vm_native(identity)
        {
            builtins::set_dyn_eval(self, "E14 node:vm");
        }
        match self.toks[t as usize].clone() {
            // Rule R-FAM: `new` of a family summary is `new` of each member.
            TokKind::BuiltinFn(Native::Family(_)) => {
                for f in crate::builtins::family_member_toks(self, t) {
                    self.construct(call, f);
                }
            }
            TokKind::ClassObj(tm) => {
                let ctx = self.birth_ctx(call);
                let inst = self.site_tok(tm, ctx);
                self.class_this_result(call, tm, inst, c.ret);
                self.run_ctor_chain(call, tm, inst);
            }
            // Rule R-GEN-NOT-CALLABLE: a generator object has no
            // [[Construct]] (7.3.15 Construct needs IsConstructor): `new`
            // of it throws a TypeError, no instance is made.
            TokKind::Func(..) if self.generator_object(t) => {}
            TokKind::Func(f, _) => {
                let tm = self.fn_inst_template(f);
                let ctx = self.birth_ctx(call);
                let inst = self.site_tok(tm, ctx);
                self.fn_inst_proto_from(t, inst);
                self.ctor_this_result(call, t, false, inst, c.ret);
                self.call_tok(call, t, Some(inst));
                // E12: a constructor function returning an object.
                self.ctor_ret_objects(call, t, c.ret);
            }
            // `new` of `%AsyncFunction%` or another kind's constructor:
            // dynamic code, as `new Function` (`Reflect.construct` and a
            // `super()` call of a class extending it construct here too).
            TokKind::BuiltinFn(Native::Member { .. })
                if builtins::dynamic_function_ctor(self, t) =>
            {
                self.with_native(call, |m, call| builtins::function_ctor_call(m, call, true));
            }
            // A method of an intrinsic prototype is no constructor
            // (TypeError): nothing flows.
            TokKind::BuiltinFn(Native::Member { .. })
                if !builtins::native_constructible(self, t) => {}
            TokKind::BuiltinFn(Native::Member {
                identity,
                holder: None,
            }) if builtins::declared_initializer(identity).is_some() => {
                let body = builtins::declared_initializer(identity).expect("guarded");
                let inst = builtins::native_new_instance(self, call);
                let held = self.node_l("native-constructor-receiver");
                self.add_tok(held, inst);
                let proto = self.new_target_proto(call, t);
                self.cons(held, Cons::ProtoFrom { src: proto });
                self.with_native(call, |m, call| {
                    builtins::run_initializer(m, body, call, inst)
                });
                self.add_tok(c.ret, inst);
            }
            // A realm constructor whose declaration says what `new` does
            // (declared at the body its dispatch arm calls): the declaration
            // runs, as for a global constructor by name. Any value of it
            // (`const S = inspector.Session; new S()`, `const FR =
            // global.FinalizationRegistry; new FR(cb)`) is that constructor:
            // perry-runtime constructs a global constructor's value with the
            // factory its by-name form calls (class_registry/construct/
            // builtin.rs, builtin_alias_construct.rs).
            TokKind::BuiltinFn(Native::Member { identity, .. })
                if builtins::declared_super_construct(identity).is_some() =>
            {
                let e = builtins::declared_super_construct(identity).expect("guarded");
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| builtins::run_construct(m, e, call));
            }
            // Rule NEWNATIVE: a constructible native function whose body the
            // runtime declares without naming `this` or the callee
            // (`constructible = true`, `Error.prepareStackTrace`): `new`
            // allocates an ordinary object with prototype `Get(F,
            // "prototype")` (ECMA-262 10.2.2 steps 3, 10.1.13), runs the
            // declared body, and yields the body's object result, else that
            // object (step 10-12).
            TokKind::BuiltinFn(Native::Member {
                identity,
                holder: None,
            }) if builtins::native_constructible(self, t)
                && builtins::declared_static(identity).is_some() =>
            {
                let e = builtins::declared_static(identity).expect("guarded");
                self.diagnostic_callee(call, t);
                let inst = builtins::native_new_instance(self, call);
                let held = self.node_l("native-new-instance");
                self.add_tok(held, inst);
                let pr = self.new_target_proto(call, t);
                self.cons(held, Cons::ProtoFrom { src: pr });
                self.add_tok(c.ret, inst);
                let made = self.node_l("native-new-body-result");
                if let Some(call2) = self.solver_call_keyed(
                    call,
                    (crate::summary::MK_NATIVE_NEW, t, 0),
                    None,
                    CallSite {
                        ret: made,
                        this: ThisArg::Tok(inst),
                        ..c.clone()
                    },
                ) {
                    self.with_native(call2, |m, call2| builtins::run_function(m, e, call2));
                    self.cons(made, Cons::Objects { dst: c.ret });
                }
            }
            // Rule W-VAL: the node:worker_threads Worker constructor as a
            // value (`const { Worker } = require("worker_threads")`,
            // `wt.Worker`): perry-runtime constructs it with the host Worker
            // construct `new Worker(..)` compiles to (class_registry/
            // construct.rs `worker_threads_construct`), the W-HOST model.
            TokKind::BuiltinFn(Native::Member { identity, .. })
                if builtins::is_worker_constructor(identity) && builtins::worker_value_on() =>
            {
                self.diagnostic_callee(call, t);
                self.with_native(call, builtins::worker_construct);
            }
            TokKind::Top | TokKind::BuiltinFn(_) => {
                // The realm's own global constructor as a value
                // (`new util.TextEncoder()`: node:util's export is the
                // global's value): its [[Construct]] is the intrinsic's, the
                // one `new TextEncoder()` runs (`construct_realm`).
                if let TokKind::BuiltinFn(Native::Member {
                    identity,
                    holder: None,
                }) = self.toks[t as usize]
                    && builtins::realm_global_constructor(identity)
                {
                    self.diagnostic_callee(call, t);
                    self.with_native(call, |m, call| {
                        builtins::construct_realm(m, identity, call, false)
                    });
                    return;
                }
                if t == TOP {
                    self.top_calls += 1;
                }
                if !self.realm_held && self.prov.is_some() {
                    self.why_hold(
                        if t == TOP { "new-top" } else { "new-builtin" },
                        call,
                        Some(t),
                    );
                }
                if crate::unksrc::on() {
                    let kind = if t == TOP { "new-top" } else { "new-builtin" };
                    let why = format!("{:?}", self.toks[t as usize]);
                    let f = crate::unksrc::call_fn(self, call);
                    crate::unksrc::note(kind, &why, call, f);
                    if !self.realm_held {
                        crate::unksrc::held(kind, &why, call, f);
                    }
                }
                if !self.realm_held && self.realm_nameable() {
                    let r = self.reason("an intrinsic of the realm: unknown code holds the realm");
                    if self.keysnap.is_some() {
                        self.keysnap_at(
                            true,
                            "new of an unknown constructor (construct)",
                            Some(call),
                            r,
                            Some(t),
                        );
                    }
                    self.hold_realm(r);
                }
                let r = self.reason("passed to `new` of an unknown constructor");
                // R-TOP-HOLDS: the constructor runs what its value reaches,
                // so the functions it is handed see nothing more.
                let b = if t == TOP {
                    Some(crate::family_reach::TopBound::Propagated)
                } else {
                    crate::family_reach::tok_bound(self, t)
                };
                crate::family_reach::top_origin(self, b, std::panic::Location::caller());
                self.family_reach.top_call_reasons.insert(r);
                self.zs_call_args(call);
                for &a in c.args.iter().chain(c.spread.iter()) {
                    self.sink_node(a, r);
                }
                if t == TOP {
                    self.add_tok(c.ret, TOP);
                } else {
                    self.add_top(c.ret, |m| {
                        format!(
                            "`new` of an opaque builtin function value {}",
                            m.tok_name(t)
                        )
                    });
                }
            }
            TokKind::Bound(b) => {
                self.zs_call_args(call);
                if self.bound_synth.contains(&call) {
                    self.join_merged(call, b, 1, None);
                    return;
                }
                let (target, _bthis, bargs, _) = self.bound[b as usize].clone();
                let mut args = bargs;
                args.extend(c.args.iter().copied());
                let Some(call2) = self.solver_call_keyed(
                    call,
                    (crate::summary::MK_BOUND_NEW, b, 0),
                    None,
                    CallSite {
                        arg_list: self.bound_arg_list(b, &c),
                        ordered_spreads: Vec::new(),
                        first_arg_fixed: false,
                        spread_pos: None,
                        this: ThisArg::Undef,
                        args,
                        spread: self
                            .bound_list_spread
                            .get(&b)
                            .copied()
                            .into_iter()
                            .chain(c.spread.iter().copied())
                            .collect(),
                        ret: c.ret,
                        site: c.site,
                        region: self.calls[call as usize].region,
                        fwd_of: None,
                        own_to: None,
                    },
                ) else {
                    return;
                };
                self.bound_synth.insert(call2);
                self.rel(|| format!("boundnew {call2} {call} {b}"));
                self.cons(target, Cons::New { call: call2 });
            }
            TokKind::Builtin(ns) => {
                self.with_native(call, |m, call| builtins::new_builtin_ns(m, ns, call))
            }
            // HOSTCTOR: a host interface object that declares its
            // [[Construct]]: a fresh platform object of `I.prototype`
            // (`host::construct`). Without a declaration nothing flows, as
            // before.
            TokKind::Obj(..) if crate::host::construct::entry(self, t).is_some() => {
                let e = crate::host::construct::entry(self, t).expect("guarded");
                if crate::host::construct::open(e) {
                    return self.construct(call, TOP);
                }
                self.diagnostic_callee(call, t);
                self.with_native(call, |m, call| {
                    crate::host::construct::construct(m, e, call)
                });
            }
            _ => {}
        }
    }

    /// `Cons::NewViewSpecies`: `subarray` of the view `view` constructs `t`
    /// (ECMA-262 23.2.3.30 step 19). An intrinsic typed-array constructor
    /// runs no program code on its arguments: `call` constructs it. Every
    /// other value receives the view's [[ViewedArrayBuffer]] first, as a
    /// `.buffer` read hands it out (B1), and is constructed by a call of its
    /// own with the clause's list.
    pub(crate) fn view_species(&mut self, call: CallId, view: Tok, t: Tok) {
        if self.view_species_sabotage
            || matches!(
                self.toks[t as usize],
                TokKind::Builtin(BuiltinNs::TypedArrayKind(_))
            )
        {
            self.construct(call, t);
            return;
        }
        let r = self.reason("B1 viewed buffer handed to a species constructor");
        self.mark_hard(view, crate::model::Hard::B1Exposed, r);
        let c = self.calls[call as usize].clone();
        let mut args = c.args.clone();
        args[0] = crate::builtins::viewed_buffer(self, view);
        let target = self.node_l("view-species");
        self.add_tok(target, t);
        let made = self.solver_call_keyed(
            call,
            (crate::summary::MK_VIEW_SPECIES, view, 0),
            Some(target),
            CallSite {
                args,
                region: self.calls[call as usize].region,
                ..c
            },
        );
        if let Some(made) = made {
            self.cons(target, Cons::New { call: made });
        }
    }

    /// `Cons::NewProgram`: `call` constructs `t` when `t` is a program
    /// constructor, a class or function of the program's code (a bound one
    /// through its target). Rule R-SPECIES-REALM: with `own` (the intrinsic
    /// the built-in's own result stands for, `%Array%` for
    /// ArraySpeciesCreate, `Array.from` and `Array.of`) that one token is
    /// the own result, already made, and every other value (another realm
    /// constructor, a builtin function value, ⊤) is constructed as `new`
    /// constructs it (ECMA-262 10.4.2.3 step 8, 23.1.2.1 steps 5.a and
    /// 11.a, 23.1.2.3 step 4.a); its result is the call's, which the
    /// built-in returns. Without `own` every realm constructor is the
    /// built-in's own result.
    pub fn construct_program(&mut self, call: CallId, t: Tok, own: Option<BuiltinNs>) {
        match self.toks[t as usize] {
            TokKind::ClassObj(tm)
                if self.promise_cap_calls.contains(&call)
                    && self.tmpls[tm as usize]
                        .ctor
                        .is_none_or(|f| self.funcs[f as usize].forwards_super)
                    && !self.runs_field_inits(tm)
                    && (self.tmpls[tm as usize]
                        .native_parent
                        .as_ref()
                        .is_some_and(|(_, name)| name == "Promise")
                        || self.tmpls[tm as usize].parent_value.is_some_and(|(pv, _)| {
                            self.tok_index
                                .get(&TokKind::Builtin(BuiltinNs::Promise))
                                .is_some_and(|&pt| {
                                    let pts = &self.nodes[pv as usize].pts;
                                    pts.len() == 1 && pts.contains_tok(pt)
                                })
                        })) =>
            {
                // The constructor runs no program code, but its instance is
                // still the capability's promise the static returns.
                let ctx = self.birth_ctx(call);
                let inst = self.site_tok(tm, ctx);
                let ret = self.calls[call as usize].ret;
                self.add_tok(ret, inst);
            }
            TokKind::ClassObj(_) | TokKind::Func(_, _) => self.construct(call, t),
            TokKind::Bound(b) => {
                if !self.construct_done.insert((call, t)) {
                    return;
                }
                // A call this construct made through a bound value: the
                // target may hold bound values again, so it joins `b`'s one
                // merged construct instead of nesting (as `Cons::New` does).
                if self.bound_synth.contains(&call) {
                    self.join_merged(call, b, 2, own);
                    return;
                }
                let (target, _bthis, bargs, _) = self.bound[b as usize].clone();
                let c = self.calls[call as usize].clone();
                let mut args = bargs;
                args.extend(c.args.iter().copied());
                let Some(call2) = self.solver_call_keyed(
                    call,
                    (crate::summary::MK_BOUND_NEW_PROGRAM, b, 0),
                    None,
                    CallSite {
                        arg_list: self.bound_arg_list(b, &c),
                        ordered_spreads: Vec::new(),
                        first_arg_fixed: false,
                        spread_pos: None,
                        this: ThisArg::Undef,
                        args,
                        spread: self
                            .bound_list_spread
                            .get(&b)
                            .copied()
                            .into_iter()
                            .chain(c.spread.iter().copied())
                            .collect(),
                        ret: c.ret,
                        site: c.site,
                        region: self.calls[call as usize].region,
                        fwd_of: None,
                        own_to: None,
                    },
                ) else {
                    return;
                };
                self.bound_synth.insert(call2);
                self.cons(target, Cons::NewProgram { call: call2, own });
            }
            TokKind::Builtin(ns) if own == Some(ns) => {}
            _ if own.is_some() && !self.species_realm_sabotage => self.construct(call, t),
            _ => {}
        }
    }

    /// `Cons::FromArrayLike` of token `t`: `Array.from` reads a program
    /// object whose `@@iterator` may be nullish as an array-like (ECMA-262
    /// 23.1.2.1 step 5): ToLength(Get(t, "length")), then Get(t, k) for each
    /// index, into `dst`. Only a program value (an object of a program
    /// template, a function, a class, a prototype): an Array, a builtin's
    /// object (a collection, an iterator, all of them iterable) or ⊤ is the
    /// iteration's (`load_from` under the iteration key).
    pub fn from_array_like(&mut self, t: Tok, dst: NodeId) {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _)
                if self.tmpls[tm as usize].kind.is_fact_unit() && !self.is_array_like(t) => {}
            TokKind::Func(_, _) | TokKind::Bound(_) | TokKind::ClassObj(_) | TokKind::Proto(_) => {}
            _ => return,
        }
        // GetMethod(t, @@iterator) is nullish when t's own value under the
        // key is, or when t holds none and its chain's is. Each half may be
        // nullish: the own fields under the key (stored values, no read of
        // the absence: an instance never holds a class's method), and the
        // read of the key from t's prototypes, which ends `undefined` where
        // no link holds it.
        let src = self.node_l("from-source");
        self.add_tok(src, t);
        let wk = self.atom(crate::builtins::WK_ITERATOR);
        let protos = self.node_l("from-prototypes");
        self.cons(src, Cons::ProtoOf { dst: protos });
        let inherited = self.node_l("from-inherited-iterator");
        self.cons(
            protos,
            Cons::Load {
                key: Key::Named(wk),
                dst: inherited,
                region: self.read_region(),
            },
        );
        let like = self.node_l("from-array-like");
        let own = self.field_r(t, wk);
        let any = self.field_any(t);
        for test in [inherited, own, any] {
            self.cons(
                test,
                Cons::Guard {
                    test: guard::NULLISH,
                    from: src,
                    dst: like,
                },
            );
        }
        let la = self.atom("length");
        let len = self.node_l("from-length");
        self.cons(
            like,
            Cons::Load {
                key: Key::Named(la),
                dst: len,
                region: self.read_region(),
            },
        );
        let r = self.reason("ToLength of an Array.from array-like length");
        self.cons(
            len,
            Cons::Implicit {
                reason: r,
                proto: Protocol::ToPrimitive,
                region: self.thrown,
            },
        );
        let ek = self.elem_key();
        self.cons(
            like,
            Cons::Load {
                key: ek,
                dst,
                region: self.read_region(),
            },
        );
    }

    /// Whether constructing class template `tm` runs a program field
    /// initializer (ECMA-262 7.3.33 InitializeInstanceElements): its class or
    /// a class of its parent chain (`parent`, and the `parent_links` the
    /// solve found through `extends` values) declares an instance field.
    pub(crate) fn runs_field_inits(&self, tm: TmplId) -> bool {
        let mut work = vec![tm];
        let mut seen: Vec<TmplId> = Vec::new();
        while let Some(x) = work.pop() {
            if seen.contains(&x) {
                continue;
            }
            seen.push(x);
            if self.fielded_tmpls.contains(&x) {
                return true;
            }
            let t = &self.tmpls[x as usize];
            work.extend(t.parent);
            work.extend(t.parent_links.iter().copied());
        }
        false
    }

    /// `super(...)` from a subclass constructor: the parent chain runs on
    /// the same instance; the `new` result is the subclass's.
    pub fn run_ctor_chain_this(&mut self, call: CallId, tm: TmplId, inst: Tok) {
        self.run_ctor_chain(call, tm, inst);
    }

    /// Run the constructor chain of class template `tm` for instance `inst`.
    pub fn run_ctor_chain(&mut self, call: CallId, tm: TmplId, inst: Tok) {
        if !self.constructor_this_done.insert((call, tm, inst)) {
            return;
        }
        let c = self.calls[call as usize].clone();
        if let Some(fi) = self.tmpls[tm as usize].field_init {
            // The field initializers run for this `new`, on its instance.
            let ft = self.funcs[fi as usize].token;
            self.this_into(call, ft, Some(inst));
        }
        let t = &self.tmpls[tm as usize];
        let parent_value = t.parent_value.is_some();
        match (t.ctor, t.parent, t.native_parent.clone()) {
            (Some(ctor), _, _) => {
                let ftok = self.funcs[ctor as usize].token;
                self.call_tok(call, ftok, Some(inst));
                self.ctor_ret_objects(call, ftok, c.ret);
                if self.funcs[ctor as usize].forwards_super {
                    // `constructor(...a) { super(...a) }`: the parent runs
                    // with this `new` call's arguments (DECISIONS 49).
                    self.emit_super_ctor(call, tm, inst, "forwarded-super-this");
                }
            }
            (None, Some(_), _) => {
                // Implicit `constructor(...a) { super(...a) }`.
                self.emit_super_ctor(call, tm, inst, "implicit-super-this");
            }
            (None, None, Some(_)) => self.with_native(call, |m, call| {
                builtins::native_parent_ctor(m, tm, call, inst)
            }),
            (None, None, None) if parent_value => {
                // The same, the parent being the value of `extends` (§17.2).
                self.emit_super_ctor(call, tm, inst, "implicit-super-this");
            }
            (None, None, None) => {}
        }
    }

    /// Emit `Cons::SuperCtor` for an implicit or forwarded `super(...)` call.
    /// When the derived class has instance fields, ECMA-262 13.3.7.1 / 7.3.33
    /// defines them on the object returned by `super()`, so objects returned by
    /// the parent constructor flow into `field_init`'s `this`.
    fn emit_super_ctor(&mut self, call: CallId, tm: TmplId, inst: Tok, label: &'static str) {
        let fields = self.fielded_tmpls.contains(&tm);
        let super_call = if let Some(fi) = self.tmpls[tm as usize].field_init.filter(|_| fields) {
            let c = self.calls[call as usize].clone();
            let super_ret = self.node_l("super-ret");
            self.edge(super_ret, c.ret);
            let key = (crate::summary::MK_SUPER_DERIVED, tm, 0);
            match self.solver_call_keyed_id(
                call,
                key,
                None,
                CallSite {
                    ret: super_ret,
                    ..c
                },
            ) {
                Ok(sc) => {
                    let objs = self.node_l("derived-field-this");
                    self.cons(super_ret, Cons::Objects { dst: objs });
                    let ft = self.funcs[fi as usize].token;
                    let fnode = self.node_l("derived-field-init");
                    self.add_tok(fnode, ft);
                    self.cons(fnode, Cons::ThisFrom { recv: objs });
                    sc
                }
                Err(sc) => sc,
            }
        } else {
            call
        };
        let receiver = self.node_l(label);
        self.cons(
            receiver,
            Cons::SuperCtor {
                class: tm,
                call: super_call,
            },
        );
        self.add_tok(receiver, inst);
    }

    /// Whether constructor `f` may return a value `new` keeps instead of its
    /// `this`: an object (or ⊤) other than the receiver itself. A primitive
    /// return is ignored by `new`.
    pub(crate) fn ctor_returns_object(&self, f: FnIdx) -> bool {
        let fi = &self.funcs[f as usize];
        if fi.ret == NO_NODE {
            return false;
        }
        let this = (fi.this != NO_NODE).then(|| self.nodes[fi.this as usize].pts.to_sorted());
        self.nodes[fi.ret as usize]
            .pts
            .to_sorted()
            .iter()
            .any(|t| !this.as_ref().is_some_and(|ts| ts.contains(t)))
    }

    /// The objects constructor `f` returns for `call` (its instance's
    /// result when summarized, so known once bindings run).
    pub(crate) fn ctor_ret_objects(&mut self, call: CallId, f: Tok, dst: NodeId) {
        if !self.sum.ready {
            self.defer(crate::summary::Deferred::RetObjects(call, f, dst));
            return;
        }
        let r = self.ret_for(call, f);
        if r != NO_NODE {
            self.ret_objects(r, dst);
        }
    }

    /// The `new` result's `this` part for class `tm` (ECMA-262 10.2.2):
    /// through its own constructor's result (`ctor_this_result`), a derived
    /// one when the class has heritage. Without an own constructor the
    /// implicit one completes normally: `this` always.
    pub(crate) fn class_this_result(&mut self, call: CallId, tm: TmplId, inst: Tok, dst: NodeId) {
        let t = &self.tmpls[tm as usize];
        let derived = t.parent.is_some() || t.parent_value.is_some() || t.native_parent.is_some();
        match t.ctor {
            Some(ctor) => {
                let ftok = self.funcs[ctor as usize].token;
                self.ctor_this_result(call, ftok, derived, inst, dst);
            }
            None => self.add_tok(dst, inst),
        }
    }

    /// The `this`-object `inst` of `new F(...)` is its result only on a
    /// path where F's body result is no Object (ECMA-262 10.2.2
    /// [[Construct]] steps 10-12): for a base constructor any primitive
    /// (`guard::NOT_OBJECT`), for a derived one `undefined` (`guard::UNDEF`;
    /// any other primitive throws a TypeError). F's return node holds every
    /// `return` value and the `undefined` of `return;` and of a body that
    /// may complete (`gen::walk`), so a body whose every path returns an
    /// object never lets `inst` reach the result. A summarized or unwalked
    /// body keeps `inst` (superset).
    pub(crate) fn ctor_this_result(
        &mut self,
        call: CallId,
        ftok: Tok,
        derived: bool,
        inst: Tok,
        dst: NodeId,
    ) {
        let mut r = if self.sum.ready {
            self.ret_for(call, ftok)
        } else {
            NO_NODE
        };
        // A summarized body: its runs bound at this call return into a
        // body-result node (`Model::call_result_dst`), which gives the
        // `new` result its objects; the guard reads it as F's ret.
        let f = self.tok_fn(ftok);
        if r == NO_NODE && self.sum.ready && inst != TOP && self.summarized(f) {
            r = match self.ctor_body.get(&(call, f)) {
                Some(&b) => b,
                None => {
                    let b = self.node_named("ctor-body", || format!("ctor-body({call},{f})"));
                    self.ctor_body.insert((call, f), b);
                    self.ret_objects(b, dst);
                    b
                }
            };
        }
        if r == NO_NODE || inst == TOP {
            self.add_tok(dst, inst);
            return;
        }
        let this = self.node_named("ctor-this", || format!("ctor-this({ftok})"));
        self.add_tok(this, inst);
        let test = if derived {
            guard::UNDEF
        } else {
            guard::NOT_OBJECT
        };
        self.cons(
            r,
            Cons::Guard {
                test,
                from: this,
                dst,
            },
        );
    }

    /// Objects a constructor returns replace `this` as the `new` result.
    pub fn ret_objects(&mut self, ret: NodeId, dst: NodeId) {
        // Object tokens only (ECMA-262 10.2.2 step 10: a primitive result,
        // `undefined` of a completing body included, is not the `new`
        // result; `ctor_this_result` gives the this-object there).
        let filt = self.node_named("objret", || format!("objret({ret})"));
        self.cons(ret, Cons::Objects { dst: filt });
        self.edge(filt, dst);
    }

    /// Rule R-FN-BIRTH: `new F()` of a function object born per run of its
    /// enclosing body (`Func(f, ctx)`, not the template token) takes its
    /// prototype from that object's own `prototype` (ECMA-262 10.2.2 step
    /// 5, 10.1.14 GetPrototypeFromConstructor), which a run's
    /// `F.prototype = P` replaced; `proto_node` links only the template
    /// token's. The default prototype object F was made with is
    /// `Proto(tm)`, whose `constructor` is F (rule R-FN-CTOR): what reaches
    /// the instance's chain reaches this F, the template token too.
    pub(crate) fn fn_inst_proto_from(&mut self, ftok: Tok, inst: Tok) {
        let TokKind::Func(f, _) = self.toks[ftok as usize] else {
            return;
        };
        let fp = self.fn_birth_prototype(ftok, f);
        if inst == TOP || ftok == self.funcs[f as usize].token {
            return;
        }
        let pn = self.proto_node(inst);
        self.edge(fp, pn);
    }

    /// Rule R-FN-CTOR: the prototype object the function object `ftok` of
    /// `f` is made with; the result is the node of `ftok.prototype`, which
    /// holds it. ECMA-262 10.2.5 MakeConstructor step 6:
    /// OrdinaryObjectCreate, then DefinePropertyOrThrow(prototype,
    /// "constructor", F). Called where the function object itself is at
    /// hand: every construction (`fn_inst_proto_from`) and every read of
    /// `F.prototype` (`builtins::loads`). `proto_node` knows the layout
    /// only, whose functions made per run are not the template token.
    pub(crate) fn fn_birth_prototype(&mut self, ftok: Tok, f: FnIdx) -> NodeId {
        let tm = self.fn_inst_template(f);
        let a = self.atom("prototype");
        let fp = self.field_r(ftok, a);
        let p = self.tok(TokKind::Proto(tm));
        self.add_tok(fp, p);
        if self.makes_constructor(f) {
            let ca = self.atom("constructor");
            let cf = self.field_r(p, ca);
            self.add_tok(cf, ftok);
        }
        fp
    }

    /// Does the evaluation of `f` run MakeConstructor (10.2.5)? The
    /// prototype object of a generator or an async generator is made by
    /// OrdinaryObjectCreate alone (15.5.3, 15.6.3) and has no own
    /// `constructor` (27.3.4.3, 27.4.4.3); an arrow (15.3.4), an async
    /// function (15.8.2) and a method or accessor (15.4.4) are made with no
    /// prototype object. A function of no known kind runs it.
    pub(crate) fn makes_constructor(&self, f: FnIdx) -> bool {
        use perry_hir::fn_proto::FnProtoKind as K;
        let fi = &self.funcs[f as usize];
        matches!(fi.proto, None | Some(K::Function))
            && !fi.lexical_this
            && !self.method_fns.contains(&f)
    }

    pub fn fn_inst_template(&mut self, f: FnIdx) -> TmplId {
        if let Some(&tm) = self.fn_inst.get(&f) {
            return tm;
        }
        let name = self.funcs[f as usize].name.clone();
        let id = self.tmpls.len() as TmplId;
        let (birth_keys, definite) = self.fn_birth.get(&f).cloned().unwrap_or_default();
        self.tmpls.push(Template {
            kind: TmplKind::FnInst { func: f },
            display: format!("new {name}"),
            birth_keys,
            definite,
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: Some(f),
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            named_writes: false,
            field_init: None,
            proto_members: vec![],
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        // R-FREEZE-OBJPROTO: a freeze met before this layout is made takes
        // out the keys a [[Set]] may fail to create (`objproto_set_fails`).
        if self.objproto_frozen.is_some() {
            let d: Vec<Atom> = self.tmpls[id as usize]
                .definite
                .iter()
                .copied()
                .filter(|&a| !self.objproto_set_fails(id, a))
                .collect();
            self.tmpls[id as usize].definite = d;
        }
        self.fn_inst.insert(f, id);
        // DECISIONS 210: a layout made for a function that already left.
        let ft = self.funcs[f as usize].token;
        if let Some(&r) = self.escaped.get(&ft) {
            self.construct_unknown(ft, f, r);
        }
        id
    }

    /// `recv.key(args)` on token `t`.
    pub(super) fn method_on(&mut self, t: Tok, key: Key, call: CallId) {
        if self.is_native_value(t) {
            return self.native_value_method(t, key, call);
        }
        // A name-keyed fold's dispatch (`Gen::name_fold_call`): the helper
        // serves a receiver of its own kind itself, with no lookup: the body
        // the prototype method calls too (`name_fold_own`).
        if let Some(&brand) = self.name_fold_calls.get(&call)
            && let TokKind::Obj(tm, _) = self.toks[t as usize]
            && matches!(self.tmpls[tm as usize].kind, TmplKind::BObj { what, .. } if what == brand)
        {
            crate::builtins::name_fold_own(self, t, brand, key, call);
            return;
        }
        // An array is never the iterator the iteration protocol steps or
        // closes: the step of the iterated value itself (`v.next()`,
        // `Gen::iterate`) is made only on a value `js_get_iterator` returns
        // unchanged, never an array (it gives a fresh array iterator); a
        // for-of record's payload holds the source array beside the
        // iterator, and closes it through a fresh array iterator
        // (`js_array_record_close`), not itself. The same predicate as
        // `Cons::IterNext`'s: the runtime makes no such call on an array,
        // whatever its chain holds.
        if let Key::Named(a) = key {
            // Negative control: omit the protocol through which a record iterates.
            if self.iter_record_sabotage
                && self.protocol_calls.contains(&call)
                && self.atoms[a as usize] == builtins::WK_ITERATOR
            {
                return;
            }
            if self.protocol_calls.contains(&call)
                && matches!(self.atoms[a as usize].as_str(), "next" | "return")
                && matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                    if matches!(self.tmpls[tm as usize].kind, TmplKind::Arr { .. }))
            {
                return;
            }
        }
        // Rule R-PRIV-CELL: a private field called on a receiver without a
        // field node of its own, the unknown value first of all, is
        // PrivateGet (ECMA-262 7.3.30): what the class's code stored under
        // the name (`private_field`), the answer of a plain read
        // (`load_from`). No prototype is asked.
        if let Key::Named(a) = key
            && self.is_private_atom(a)
            && !self.owns_private(t)
            && !self.private_call_off
        {
            let p = self.private_field(a);
            self.bind_via(p, call, t);
            return;
        }
        // DECISIONS 242(2): a call of a key the receiver may not own.
        if t != TOP {
            self.note_chain_miss(t, key);
        }
        // A method of a published receiver's class (DECISIONS 59).
        if t == TOP {
            self.call_tok(call, TOP, Some(TOP));
            return;
        }
        // Native own statics, fields and inherited methods are the same
        // ordinary read whether the source immediately calls the value or
        // saves it first. This also covers constructors without a specialized
        // namespace model.
        if matches!(self.toks[t as usize], TokKind::BuiltinFn(_)) && matches!(key, Key::Named(_)) {
            let callee = self.member_value(t, key);
            self.bind_via(callee, call, t);
            return;
        }
        // A described namespace method is the ordinary member value,
        // called with its receiver. Its aliases use the very same model.
        // (A host object's key no rule describes: `builtins::ns_method`'s
        // last arm, `call_read_member`.)
        if let (TokKind::Builtin(ns), Key::Named(a)) = (&self.toks[t as usize], key)
            && (builtins::namespace_native(self, t, *ns, &self.atoms[a as usize]).is_some()
                || builtins::namespace_receiver_getter(self, t, &self.atoms[a as usize]))
        {
            let callee = self.member_value(t, key);
            self.bind_via(callee, call, t);
            return;
        }
        if self.ns_prim_call_wrong
            && let (TokKind::Builtin(ns), Key::Named(a)) = (&self.toks[t as usize], key)
            && builtins::ns_prim_member(*ns, &self.atoms[a as usize])
        {
            return;
        }
        // The formatter's `[util.inspect.custom]` hook on a realm object
        // (`format_jsvalue`, perry-runtime builtins/formatting.rs): an own
        // entry under the `Symbol.for("nodejs.util.inspect.custom")` key, or
        // the `__perry_inspect_custom__` method of the object's class. No
        // realm object carries either, and the runtime declares no member
        // under that name: the hook is what the program stored on the
        // object under a key that may name it (a String key never does,
        // `key_shape`), the ordinary read's values. With none, nothing runs:
        // the runtime prints the object.
        if let Key::Named(a) = key
            && self.protocol_calls.contains(&call)
            && self.atoms[a as usize] == crate::model::INSPECT_CUSTOM_METHOD
            && matches!(self.toks[t as usize], TokKind::Builtin(_))
        {
            let callee = self.node_l("builtin-inspect-hook");
            self.load_from(t, t, key, callee);
            self.bind_via(callee, call, t);
            return;
        }
        // A missing intrinsic member calls exactly the ordinary read's
        // values, including program fields, getters and reopened chains.
        // No callable value means a TypeError, with no argument escape. The
        // global object under a key the program owns is such a member too
        // (`global_user_method`).
        if let Key::Named(a) = key
            && (builtins::undeclared(self, t, a) || builtins::global_user_method(self, t, a))
        {
            let callee = self.node_l("builtin-member-read");
            self.load_from(t, t, key, callee);
            self.bind_via(callee, call, t);
            return;
        }
        // Own function-valued fields, then the prototype chain.
        let own = match key {
            Key::Named(a) => self.field_r(t, a),
            Key::Any(_) => self.key_fields(t, key),
        };
        self.bind_via(own, call, t);
        self.builtin_field_use(t, key, ChainAct::Call(call));
        // DECISIONS 234: the callee lookup is a [[Get]]. A key every object
        // `t` denotes holds as an own data property stops it at the object,
        // as for a read: the call binds the program prototypes' methods (a
        // superset), not the builtin members, which it takes once the key
        // no longer shadows them (`flush_shadowed`).
        // ECMA-262 10.1.8.1 OrdinaryGet: a sure own data property is the
        // callee; the lookup ends at the object (`surely_own_data`).
        if let Key::Named(a) = key
            && self.surely_own_data(t, a)
        {
            self.note_own_stopped(t, t, a, ChainAct::Call(call));
            return;
        }
        match self.shadow_key(t, key) {
            Some(a) => {
                let cv = self.cv_of(t, key, false);
                self.bind_via(cv, call, t);
                self.note_shadowed(t, a, ChainAct::Call(call));
            }
            None => self.builtin_members(t, key, ChainAct::Call(call)),
        }
        // Getters returning functions (per receiver, accessor keys only).
        self.accessor_walk(t, t, key, ChainAct::Call(call));
    }
}
