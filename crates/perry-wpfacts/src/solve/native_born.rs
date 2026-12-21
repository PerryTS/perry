//! R-EXT-RESULT / R-EXT-CALLEE (owner 2026-12-18): native-born values.
//!
//! Premise P-NV (the native-extern assumption of 2026-11-16 applied to
//! results): a manifest extern receives program references only through
//! its `jsvalue` parameters. What native code returns, settles a promise
//! with or throws is therefore native-born or a value it was handed.
//!
//! A native-born token is no program object and no intrinsic. A read of
//! any key gives the token, the primitives and what foreign code holds
//! (ECMA-262 10.1.8 [[Get]] on an object whose slots native code filled);
//! a call or `new` of it runs native code; a store into it hands the value
//! to foreign code.
use crate::model::*;

impl Model {
    /// `t` is a native-born value (`Gen::native_value_tok`).
    #[inline]
    pub(crate) fn is_native_value(&self, t: Tok) -> bool {
        marker_top_bit(&self.native_value_bits, t)
    }

    /// The kind of `t` is not known to the analysis: the unknown value, a
    /// marker, or a native-born value (which native code made: a plain
    /// object, an Array, a closure, a Promise, an Error, a buffer). No
    /// rule may decide what such a value surely is or surely is not.
    #[inline]
    pub(crate) fn unknown_kind(&self, t: Tok) -> bool {
        t == TOP || self.is_marker(t) || self.is_native_value(t)
    }

    /// The node of what foreign code holds (`Model::foreign_held`).
    pub(crate) fn foreign_held_node(&mut self) -> NodeId {
        match self.foreign_held {
            Some(n) => n,
            None => {
                let n = self.node_l("foreign-held");
                self.foreign_held = Some(n);
                n
            }
        }
    }

    /// The escape reason of a value handed to foreign code.
    pub(crate) fn foreign_hand_reason(&mut self) -> u32 {
        match self.foreign_reason {
            Some(r) => r,
            None => {
                let r = self.reason("passed to foreign code (a declared extern)");
                self.foreign_reason = Some(r);
                r
            }
        }
    }

    /// Native code wrote every slot of a native-born value: the program
    /// knows none of its keys.
    pub(crate) fn native_value_born(&mut self, t: Tok) {
        let w = (t >> 6) as usize;
        if self.native_value_bits.len() <= w {
            self.native_value_bits.resize(w + 1, 0);
        }
        self.native_value_bits[w] |= 1 << (t & 63);
        let any = self.field_any(t);
        self.native_value_read(t, any);
    }

    /// What a native-born value `t` holds under any key, or gives as a
    /// result: itself, the primitives, and what foreign code was handed.
    pub(crate) fn native_value_read(&mut self, t: Tok, dst: NodeId) {
        self.add_tok(dst, t);
        self.add_prim(dst, prim::ALL);
        let held = self.foreign_held_node();
        self.edge(held, dst);
    }

    /// [[Get]] of `key` on native-born value `t` (ECMA-262 10.1.8): an own
    /// slot native code filled (`native_value_read`), or a property it
    /// inherits. Its prototype is an intrinsic one: an allowed runtime entry
    /// makes a value with %Object.prototype%, %Array.prototype%, an Error
    /// prototype, %Promise.prototype% or a byte-view prototype
    /// (`perry_api_manifest::handed_prototypes`), never with a program
    /// object. What a program wrote on any builtin prototype is a write of
    /// the `ObjectProto` token (`Model::native_proto_alias`), so the walk
    /// from that token, with `t` as the Receiver, is the walk of each of
    /// those chains (`tests::extres::
    /// a_native_value_inherits_from_every_prototype_an_allowed_entry_gives`
    /// holds it per prototype of the classification).
    pub(crate) fn native_value_get(&mut self, t: Tok, key: Key, dst: NodeId) {
        self.native_value_read(t, dst);
        let op = self.tok(TokKind::ObjectProto);
        self.load_from(t, op, key, dst);
    }

    /// [[Set]] of `key` on native-born value `t` (ECMA-262 10.1.9
    /// OrdinarySet with `t` the Receiver): the value becomes a slot of the
    /// native object (foreign code holds it), unless a setter the object
    /// inherits takes it. As for `native_value_get`, the chains a program
    /// can have written are the `ObjectProto` token: an accessor found there
    /// under `key` runs with `t` as `this` and the value as its argument
    /// (10.1.9.2 step 7), throwing into the store's region.
    pub(crate) fn native_value_set(&mut self, t: Tok, key: Key, src: NodeId, region: NodeId) {
        self.hand_to_foreign(src);
        let op = self.tok(TokKind::ObjectProto);
        self.accessor_walk(t, op, key, ChainAct::Store(src, region));
    }

    /// `v.m( ... )` / `v[k]( ... )` on native-born value `t`: [[Get]], then
    /// Call( f, v, args ).
    pub(crate) fn native_value_method(&mut self, t: Tok, key: Key, call: CallId) {
        let f = self.node_l("native-value-method");
        self.native_value_get(t, key, f);
        self.cons(f, Cons::CallThis { call, this: t });
    }

    /// `t` is a resolve or reject function of the runtime
    /// (`builtins::resolver`, `builtins::rejecter`): it has no property a
    /// program reads and no body but its settlement.
    pub(crate) fn is_settle_fn(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Func(f, _)
            if self.funcs[f as usize].func_id == u32::MAX)
            && self
                .resolvers
                .values()
                .chain(self.rejecters.values())
                .any(|&x| x == t)
    }

    /// Native code that was handed the arguments of foreign call `call`
    /// (callee native-born value `t`) may call each function among them:
    /// with what native code has, a native-born value of `t`, a primitive
    /// or a value it was handed (P-NV). This is how a native thenable
    /// settles the promise that awaits it: the resolve or reject function
    /// it was handed receives that payload, and what the function throws
    /// completes the foreign call.
    ///
    /// A call native code makes runs inside the program's foreign call
    /// that started it (its origin, `Model::foreign_cb_origin`): its
    /// arguments are `t`'s payload, which depends on `t` alone, and its
    /// throw completes the origin. So there is one such call per (origin,
    /// `t`) (`Model::foreign_cbs`), also when native code calls a
    /// native-born value it holds from inside another such call: a fresh
    /// call per nesting level would repeat the same arguments and throw
    /// without end (native code that holds a native-born value may call
    /// it, and hands that call its payload again).
    fn foreign_callback(&mut self, call: CallId, t: Tok) -> CallId {
        let origin = self.foreign_cb_origin.get(&call).copied().unwrap_or(call);
        if let Some(&cb) = self.foreign_cbs.get(&(origin, t)) {
            return cb;
        }
        let payload = self.node_l("native-callback-arg");
        self.native_value_read(t, payload);
        let ret = self.node_l("native-callback-ret");
        self.nodes[ret as usize].sink = true;
        let region = self.calls[origin as usize].region;
        let cb = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Unstated,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![payload; 4],
            spread: vec![],
            ret,
            site: 0,
            region,
            fwd_of: None,
        });
        self.foreign_cbs.insert((origin, t), cb);
        self.foreign_cb_origin.insert(cb, origin);
        cb
    }

    /// The values of `src` are handed to foreign code: it holds them and
    /// what they reach, and may hand them back.
    pub(crate) fn hand_to_foreign(&mut self, src: NodeId) {
        let r = self.foreign_hand_reason();
        self.sink_node(src, r);
        let held = self.foreign_held_node();
        self.edge(src, held);
    }

    /// Argument `src` of a foreign call is handed to foreign code, which
    /// may call a function among its values through the call's
    /// `foreign_callback` (`foreign_arg_reason`, `escape_at`).
    fn hand_arg_to_foreign(&mut self, src: NodeId) {
        let r = match self.foreign_arg_reason {
            Some(r) => r,
            None => {
                let r =
                    self.reason("passed to foreign code (a declared extern) as a call argument");
                self.foreign_arg_reason = Some(r);
                r
            }
        };
        self.sink_node(src, r);
        let held = self.foreign_held_node();
        self.edge(src, held);
    }

    /// A call or `new` of native-born value `t`, or a manifest call (whose
    /// callee is its site's token): native code runs. Arguments, spread and
    /// receiver are handed to it; the result and the throw are native-born.
    pub(crate) fn foreign_call(&mut self, call: CallId, t: Tok, this_tok: Option<Tok>) {
        if let Some(x) = this_tok {
            if self.bind_done.insert((call, t, x)) {
                let r = self.foreign_hand_reason();
                self.escape(x, r);
                let held = self.foreign_held_node();
                self.add_tok(held, x);
            }
        }
        if !self.bind_done.insert((call, t, u32::MAX - 7)) {
            return;
        }
        // −0 tolerance: foreign code receives the arguments.
        self.zs_call_args(call);
        let cb = self.foreign_callback(call, t);
        let na = self.calls[call as usize].args.len();
        for i in 0..na {
            let a = self.calls[call as usize].args[i];
            self.hand_arg_to_foreign(a);
            self.cons(a, Cons::Call { call: cb });
        }
        let ns = self.calls[call as usize].spread.len();
        for i in 0..ns {
            let a = self.calls[call as usize].spread[i];
            self.hand_to_foreign(a);
            self.cons(a, Cons::Call { call: cb });
        }
        if this_tok.is_none() {
            if let ThisArg::Node(n) = self.calls[call as usize].this {
                self.hand_to_foreign(n);
            }
        }
        let ret = self.calls[call as usize].ret;
        let region = self.calls[call as usize].region;
        self.native_value_read(t, ret);
        if region != u32::MAX {
            self.native_value_read(t, region);
        }
    }

    /// R-EXT-CALLEE: a native-born value reached unknown program code, so
    /// ⊤ may be a native function from now on: every call of ⊤, the ones
    /// that already ran included, is a foreign call.
    pub(crate) fn native_value_escapes(&mut self) {
        if self.foreign_fn_value || self.ext_callee_sabotage {
            return;
        }
        self.foreign_fn_value = true;
        let calls = std::mem::take(&mut self.top_plain_calls);
        for (call, sink_this) in calls {
            let na = self.calls[call as usize].args.len();
            for i in 0..na {
                let a = self.calls[call as usize].args[i];
                self.hand_to_foreign(a);
            }
            let ns = self.calls[call as usize].spread.len();
            for i in 0..ns {
                let a = self.calls[call as usize].spread[i];
                self.hand_to_foreign(a);
            }
            if sink_this {
                if let ThisArg::Node(n) = self.calls[call as usize].this {
                    self.hand_to_foreign(n);
                }
            }
        }
    }

    /// Every rule on a node reaches a native-born value `t` here and
    /// nowhere else (as a Proxy reaches `proxy_apply` only): the value has
    /// no template the program knows, so no rule may read it as the empty
    /// builtin object its token is made of.
    ///
    /// Exact arms: [[Get]] (any key gives `native_value_read`), [[Set]]
    /// (the value is handed to foreign code), [[Call]] / [[Construct]]
    /// (native code runs: `foreign_call`), a promise resolved with it (a
    /// native thenable settles with a native-born or handed value), strict
    /// identity (it may be any object foreign code holds), a kind test
    /// (any kind), a test of one of its fields (decided by its [[Get]]).
    /// Rules that carry a value without asking its kind run
    /// as for any token. Every other rule has no model for a native-born
    /// operand: the node holds the unknown value from then on, named by
    /// the rule (a seed `PERRY_FACTS_STOP_AT_UNKNOWN` reports).
    pub(crate) fn native_value_apply(&mut self, n: NodeId, c: &Cons, t: Tok) {
        match *c {
            Cons::Load { key, dst, .. } | Cons::ExportsLoad { key, dst, .. } => {
                self.native_value_get(t, key, dst)
            }
            Cons::IdxLoad { dst, .. } | Cons::IdxOwnLoad { dst, .. } => {
                self.native_value_get(t, Key::any(), dst)
            }
            Cons::MapEntryAt { dst, .. } | Cons::Fulfil { dst } => self.native_value_read(t, dst),
            Cons::Store {
                key, src, region, ..
            } => self.native_value_set(t, key, src, region),
            Cons::Call { call } | Cons::New { call } => self.foreign_call(call, t, None),
            Cons::CallThis { call, this } => self.foreign_call(call, t, Some(this)),
            // `v.m( ... )` / `v[k]( ... )`: [[Get]], then Call( f, v, args ).
            Cons::MCall { key, call } => self.native_value_method(t, key, call),
            Cons::IdxMCall { call, .. } => self.native_value_method(t, Key::any(), call),
            Cons::Guard { from, dst, .. } => self.edge(from, dst),
            Cons::SameObject { dst, .. } => self.add_prim(dst, prim::TRUE | prim::FALSE),
            Cons::CallableValues { dst } => self.add_tok(dst, t),
            // A builtin protocol touch (ToPrimitive, iteration, toJSON,
            // inspection ...): `Model::implicit_touch` reads and calls the
            // protocol's keys through the arms above, at a depth no kind
            // bounds (`unknown_kind`).
            Cons::Implicit { .. }
            | Cons::Identity { .. }
            | Cons::Detached
            | Cons::TopSink { .. }
            | Cons::Raise { .. }
            | Cons::HandRaise { .. }
            | Cons::TopIfAny { .. }
            | Cons::TopIfTop { .. }
            | Cons::WalkLive
            | Cons::CallArgs { .. }
            | Cons::RetInto { .. }
            | Cons::ArgInto { .. }
            | Cons::Defined { .. }
            | Cons::NotNullish { .. }
            | Cons::NotUndefined { .. }
            | Cons::NotNull { .. }
            | Cons::Falsy { .. }
            | Cons::TypeofValue { .. }
            | Cons::TypeofObject { .. }
            | Cons::TypeIs { .. }
            | Cons::Objects { .. }
            | Cons::PrimEqual { .. }
            | Cons::PrimNoneOf { .. }
            | Cons::IntegerEqual { .. } => self.native_value_carried(n, c, t),
            // An interval rule reads its operand node, not a token: a node
            // that holds any token has no Number interval
            // (`Model::range_input`), so the result is every Number.
            Cons::Range { .. } => self.native_value_carried(n, c, t),
            // `+` and the arithmetic operators ask an object operand no
            // kind: after ToPrimitive it is a String or a numeric value
            // (ECMA-262 13.15.3 ApplyStringOrNumericBinaryOperator). The
            // calls of ToPrimitive are the `Implicit` rule's, above.
            Cons::Plus { .. } | Cons::Arith { .. } => self.native_value_carried(n, c, t),
            // `x` where a test of `x.key` was decided (rule G2/G1): the
            // filter asks the token its own [[Get]] of `key` and nothing
            // else, and that read has the arm above (`native_value_get`:
            // an own slot native code filled, or an inherited property).
            // An allowed entry makes a record with the key names the
            // library passes (`js_object_alloc_with_shape`) and stores into
            // it by slot index (`js_object_set_field`) any value the
            // library holds, so no key is surely absent and no slot value
            // is surely truthy or surely falsy: the value passes each test
            // through the filter's own per-token read and guard.
            Cons::FieldTruthy { .. } => {
                // Negative control `nbtruthy`: the value is claimed to
                // pass no test of its field.
                if !self.nb_truthy_sabotage {
                    self.native_value_carried(n, c, t)
                }
            }
            _ => {
                let kind = c.kind_name();
                self.add_top(n, |_| {
                    format!("a native-born value under rule `{kind}`: no model")
                });
            }
        }
    }

    /// The site verdicts read a node that may hold a native-born value as
    /// one that holds the unknown value: no fact about what the node's
    /// value surely is can be given. Run once, at the final fixpoint; the
    /// solve itself keeps native-born values apart from the unknown value.
    /// No rule runs on what this adds: the solve is closed from here
    /// (`Model::verdict_view`; `solve_fixpoint` refuses to run again). An
    /// explanation or a dump names the origin: "native-born".
    pub(crate) fn native_values_unknown_to_verdicts(&mut self) {
        self.verdict_view = true;
        if self.native_value_bits.is_empty() {
            return;
        }
        const ORIGIN: &str = "native-born: a value native code made (a manifest extern's result, settlement or throw)";
        let why = match self.explain {
            true => Some(self.reason(ORIGIN)),
            false => None,
        };
        for n in 0..self.nodes.len() {
            let pts = &self.nodes[n].pts;
            if !pts.contains_tok(TOP)
                && pts.to_sorted().into_iter().any(|t| self.is_native_value(t))
            {
                let old = std::mem::take(&mut self.nodes[n].pts);
                self.nodes[n].pts = self.sets.extend(old, &[TOP]);
                if let Some(r) = why {
                    self.top_pred.entry(n as NodeId).or_insert((NO_NODE, r));
                }
                if let Some(d) = &mut self.diagnostic {
                    d.seeds
                        .entry(n as NodeId)
                        .or_insert_with(|| ORIGIN.to_string());
                }
            }
        }
    }
}
