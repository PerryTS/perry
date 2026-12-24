//! Construction separates the body being run from its allocation's class.
use super::*;

impl Model {
    /// A class object unknown code can construct once it escapes. The class
    /// of a closed object literal (`Class::is_literal_shape`) is a layout,
    /// not a runtime value: no code reaches it as a constructor (the
    /// literal reads `constructor` from `Object.prototype`), so none constructs it.
    pub(crate) fn unknown_constructible(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::ClassObj(tm) => !matches!(
                self.tmpls[tm as usize].kind,
                TmplKind::Class {
                    literal_shape: true,
                    ..
                }
            ),
            _ => false,
        }
    }

    /// The object `Reflect.construct(T, args, new_target)` makes has
    /// `new_target.prototype` as its [[Prototype]]
    /// (OrdinaryCreateFromConstructor, GetPrototypeFromConstructor), and the
    /// model holds that object as ⊤ (a built-in `T`'s own allocation, a
    /// function `new_target` that names no class layout). What the new
    /// target's `prototype` holds is then on the chain of a ⊤ value: it
    /// goes to ⊤ with it, so the members a call on that value finds there
    /// can run.
    /// The objects `Get(new_target, "prototype")` reads at `call`
    /// (GetPrototypeFromConstructor, ECMA-262 10.1.14 steps 3-4): a
    /// primitive there selects the target's default prototype, which its
    /// own construct already gives.
    pub(crate) fn new_target_proto(&mut self, call: CallId, new_target: Tok) -> NodeId {
        let run = self.call_run(call);
        let nt = self.node_l("reflect-new-target");
        self.nodes[nt as usize].frame = run;
        self.add_tok(nt, new_target);
        let pr = self.node_l("reflect-new-target-prototype");
        self.nodes[pr as usize].frame = run;
        let key = Key::Named(self.atom("prototype"));
        self.cons(
            nt,
            Cons::Load {
                key,
                dst: pr,
                region: self.read_region(),
            },
        );
        let out = self.node_l("reflect-new-target-proto-objects");
        self.nodes[out as usize].frame = run;
        self.cons(pr, Cons::Objects { dst: out });
        out
    }

    /// Rules PXNEWT and NEWTB, after the prototype: a `Map`, `Set`,
    /// `WeakMap` or `WeakSet` constructor fills the object it made through
    /// the `set` / `add` it reads on it (24.1.1.1 steps 5-7), which is the
    /// new target's when its prototype has one. A `URLSearchParams`
    /// constructor reads that object's `Symbol.iterator`.
    fn new_target_adder(&mut self, call: CallId, target: Tok, made: NodeId) {
        if crate::builtins::is_search_params_ctor(self, target) {
            self.with_native(call, |m, call| {
                crate::builtins::search_params_own_iterator(m, call, made);
            });
            return;
        }
        let TokKind::Builtin(
            ns @ (BuiltinNs::Map | BuiltinNs::WeakMap | BuiltinNs::Set | BuiltinNs::WeakSet),
        ) = self.toks[target as usize]
        else {
            return;
        };
        if self.new_target_adder_sabotage {
            return;
        }
        self.with_native(call, |m, call| {
            crate::builtins::new_target_collection_adder(m, ns, target, call, made);
        });
    }

    fn new_target_unknown(&mut self, call: CallId, new_target: Tok) {
        if !self.reach_new_target || new_target == TOP {
            return;
        }
        let run = self.call_run(call);
        let nt = self.node_l("reflect-new-target");
        self.nodes[nt as usize].frame = run;
        self.add_tok(nt, new_target);
        let protos = self.node_l("reflect-new-target-prototype");
        self.nodes[protos as usize].frame = run;
        let key = Key::Named(self.atom("prototype"));
        self.cons(
            nt,
            Cons::Load {
                key,
                dst: protos,
                region: self.read_region(),
            },
        );
        let r = self.reason(
            "Reflect.construct: prototype of the new target of an object the model holds as unknown",
        );
        self.sink_node(protos, r);
    }

    pub(crate) fn reflect_construct(&mut self, call: CallId, target: Tok, new_target: Tok) {
        if !self.sum.ready {
            self.defer(crate::summary::Deferred::ReflectConstruct(
                call, target, new_target,
            ));
            return;
        }
        self.add_tok(self.reflect_new_targets, new_target);
        if target == TOP {
            // TOP may denote a retained program constructor. Its actual
            // Reflect call supplies both the allocation and the arguments.
            let targets: Vec<_> = self
                .escaped
                .keys()
                .copied()
                .filter(|&t| self.unknown_constructible(t))
                .collect();
            for t in targets {
                self.reflect_construct(call, t, new_target);
            }
            self.construct(call, TOP);
            return;
        }
        if target == new_target {
            self.construct(call, target);
            return;
        }
        self.diagnostic_callee(call, target);
        let c = self.calls[call as usize].clone();
        if let TokKind::Bound(b) = self.toks[target as usize] {
            // Reuse the existing bound-call expansion boundary. A recursive
            // bound relay cannot merge distinct new targets into ordinary new.
            if self.bound_synth.contains(&call) {
                let r = self.reason(
                    "Reflect.construct through an unknown constructor (recursive bound target)",
                );
                self.escape(target, r);
                self.construct(call, TOP);
                return;
            }
            let (callee, _, mut args, _) = self.bound[b as usize].clone();
            args.extend(c.args.iter().copied());
            let Some(call2) = self.solver_call_keyed(
                call,
                (crate::summary::MK_BOUND_REFLECT, b, new_target),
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
                },
            ) else {
                return;
            };
            self.bound_synth.insert(call2);
            let nt = self.node_l("bound-construct-new-target");
            self.add_tok(nt, new_target);
            self.cons(
                callee,
                Cons::ReflectNew {
                    call: call2,
                    new_target: nt,
                },
            );
            return;
        }
        // Native/exotic constructors need their own allocation rule. An
        // unknown target cannot establish a nominal allocation class either.
        if !matches!(
            self.toks[target as usize],
            TokKind::ClassObj(_) | TokKind::Func(_, _)
        ) {
            if self.bare_marker(target) {
                self.mark_escape_why(target, &|_| {
                    "Reflect.construct: unknown constructor target".into()
                });
                self.reflect_construct(call, TOP, new_target);
                return;
            }
            // Rule PXNEWT: a builtin target with a Proxy newTarget: the
            // builtin's own construct, its object given the prototype
            // Get(newTarget, "prototype") returns (a superset: the
            // builtin's default prototype stays).
            if let TokKind::Proxy(np) = self.toks[new_target as usize] {
                self.construct(call, target);
                let pr = self.proxy_nt_proto(np);
                self.cons(c.ret, Cons::ProtoFrom { src: pr });
                self.new_target_adder(call, target, c.ret);
                return;
            }
            // Rule NEWTB: a builtin target with a program function or class
            // as newTarget (React's `Reflect.construct(fn, [], Fake)`):
            // the target's own [[Construct]] (ECMA-262 28.1.2 step 5,
            // Construct(target, args, newTarget)) makes its object, given the
            // prototype OrdinaryCreateFromConstructor reads
            // (GetPrototypeFromConstructor, 10.1.14: Get(newTarget,
            // "prototype"), the target's default when that is no object;
            // a superset: the default stays). A target that is no
            // constructor throws (step 1) before anything is made.
            if matches!(
                self.toks[new_target as usize],
                TokKind::ClassObj(_) | TokKind::Func(_, _)
            ) {
                self.construct(call, target);
                let pr = self.new_target_proto(call, new_target);
                self.cons(c.ret, Cons::ProtoFrom { src: pr });
                self.new_target_adder(call, target, c.ret);
                return;
            }
            self.new_target_unknown(call, new_target);
            self.construct(call, TOP);
            return;
        }
        let inst = match self.toks[new_target as usize] {
            TokKind::ClassObj(tm) => {
                let ctx = self.birth_ctx(call);
                self.site_tok(tm, ctx)
            }
            // Rule PXNEWT: a Proxy new target: an object of target's layout
            // with the prototype the Proxy's `prototype` [[Get]] returns.
            TokKind::Proxy(np) => match self.proxy_nt_inst(call, np, target) {
                Some(i) => i,
                None => {
                    self.new_target_unknown(call, new_target);
                    TOP
                }
            },
            // Rule NEWTFN: a program function new target F (React's
            // `Reflect.construct(fn, [], Fake)`): the target's [[Construct]]
            // allocates OrdinaryCreateFromConstructor(F, "%Object.prototype%")
            // (ECMA-262 28.1.2 step 5, 7.3.15, 10.2.2 step 3), an ordinary
            // object whose [[Prototype]] is Get(F, "prototype") (10.1.14):
            // the object `new F()` allocates before F's body runs, of the
            // `new F` layout (its prototype read from F's `prototype`
            // field). F's body does not run; the new target's instances
            // are E11 (`Cons::NewTargetHard`), so no layout fact of F's
            // body is claimed for them. Another unit's contract function
            // has its owner's layout, which this unit cannot allocate.
            // `PERRY_FACTS_NEWTFN=0` turns the rule off.
            TokKind::Func(f, _) if newtfn_on() && !self.foreign_ctor.contains_key(&f) => {
                let tm = self.fn_inst_template(f);
                let ctx = self.birth_ctx(call);
                let inst = self.site_tok(tm, ctx);
                self.fn_inst_proto_from(new_target, inst);
                inst
            }
            // Another unit's function or an unknown new target need not
            // select a registered layout. Its result and the body's this
            // stay unknown; a provisional instance of target would be false.
            _ => {
                self.new_target_unknown(call, new_target);
                TOP
            }
        };
        match self.toks[target as usize] {
            TokKind::ClassObj(tm) => self.class_this_result(call, tm, inst, c.ret),
            TokKind::Func(..) => self.ctor_this_result(call, target, false, inst, c.ret),
            _ => self.add_tok(c.ret, inst),
        }
        match self.toks[target as usize] {
            TokKind::ClassObj(tm) => {
                self.run_ctor_chain(call, tm, inst);
                if self.chain_has_foreign_returning_ctor(tm) {
                    self.add_top(c.ret, |_| {
                        "Reflect.construct of a class whose constructor (another unit's) returns an object".into()
                    });
                }
            }
            TokKind::Func(f, _) => {
                self.call_tok(call, target, Some(inst));
                self.ctor_ret_objects(call, target, c.ret);
                if self.foreign_ctor.contains_key(&f) {
                    self.add_top(c.ret, |_| {
                        "Reflect.construct of another unit's constructor function that returns an object".into()
                    });
                }
            }
            _ => unreachable!("constructor target checked above"),
        }
    }
}

fn newtfn_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_NEWTFN").as_deref() != Ok("0"))
}
