//! Prototypes a value is given or read from.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_proto_given(
        &mut self,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::ProtoFrom { src } => {
                for &t in toks {
                    self.given_prototype(t, src);
                }
            }
            // `ObjectProto` given as a prototype may be any builtin
            // prototype, `Function.prototype` included: `seed_proto` no
            // longer says what the chain's `ObjectProto` is.
            Cons::ProtoGiven { protos } => {
                if toks
                    .iter()
                    .any(|&t| matches!(self.toks[t as usize], TokKind::ObjectProto))
                {
                    self.add_tok(protos, TOP);
                }
            }
            // A class given as the parent of class object `of`: `of`'s
            // `super()` runs its constructor on `of`'s instances. A class of
            // this unit given to a class it constructs runs there
            // (`Cons::SuperCall` follows the live superclass); given to
            // another unit's class or to ⊤, the code running `super()` is
            // unknown here, so the class escapes to it. Another unit's class
            // is that unit's to run on the receiver: the census reports it
            // (`extends <class>`), and its unit publishes its constructor
            // as it does for an `extends` naming it (DECISIONS 57).
            Cons::ParentGiven { of } => {
                let theirs = |m: &Self, t: Tok| match m.toks[t as usize] {
                    TokKind::ClassObj(tm) => m.foreign.contains_key(&tm),
                    _ => t == TOP,
                };
                for &p in toks {
                    let TokKind::ClassObj(tm) = self.toks[p as usize] else {
                        continue;
                    };
                    if self.foreign.contains_key(&tm) {
                        self.relinked_parents.insert(tm);
                    } else if theirs(self, of) {
                        let reason = self
                            .reason("class given as the parent of a class unknown code constructs");
                        self.escape(p, reason);
                    }
                }
            }
            Cons::ProtoOf { dst } => {
                let pk = self.atom("__proto__");
                for &t in toks {
                    // A parameter marker has no prototype here (DECISIONS
                    // 119): the read is a `__proto__` step its reader
                    // replays on the argument.
                    if self.is_marker(t) && !self.virt_protos.contains_key(&t) {
                        self.load_from(t, t, Key::Named(pk), dst);
                        continue;
                    }
                    self.proto_value(t, dst);
                }
            }
            Cons::ProtoValues { dst } => {
                self.add_prim(dst, prim & prim::NULL);
                for &p in toks {
                    match self.toks[p as usize] {
                        TokKind::Proto(tm)
                            if matches!(
                                self.tmpls[tm as usize].kind,
                                TmplKind::Class {
                                    literal_shape: true,
                                    ..
                                }
                            ) =>
                        {
                            self.proto_value(p, dst)
                        }
                        _ => self.add_tok(dst, p),
                    }
                }
            }
            Cons::PlainKey { origin, act } => {
                for &q in toks {
                    match self.toks[q as usize] {
                        TokKind::Top => match act {
                            ChainAct::Load(dst, _) | ChainAct::Lookup { dst, .. } => {
                                self.add_tok(dst, TOP)
                            }
                            ChainAct::Call(call) => self.call_tok(call, TOP, Some(origin)),
                            ChainAct::Store(_, _) => {}
                        },
                        TokKind::ObjectProto
                        | TokKind::NativeProto(..)
                        | TokKind::Builtin(_)
                        | TokKind::BuiltinFn(_) => {
                            self.with_b(|m| builtins::plain_key(m, origin, act));
                        }
                        _ => {
                            let f = self.num_fields(q);
                            match act {
                                ChainAct::Load(dst, _) => self.edge(f, dst),
                                ChainAct::Call(call) => self.bind_via(f, call, origin),
                                ChainAct::Store(_, _) | ChainAct::Lookup { .. } => {}
                            }
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
    }
    /// What of `src` a prototype change gives: its objects (⊤ included) and
    /// `null`, never another primitive ([`Cons::ProtoObjects`]). One node per
    /// `src` (DESIGN key 8: a node only on a new key): the filter is a
    /// function of `src` alone, and a prototype change runs once per
    /// receiver token and again per re-run, so a node per run was a new
    /// node, a new constraint and a new `(src, proto)` pair each time,
    /// without end.
    pub(in crate::solve) fn proto_objects(&mut self, src: NodeId) -> NodeId {
        if let Some(&objs) = self.proto_objects_of.get(&src) {
            return objs;
        }
        let objs = self.node_l("given-prototype-objects");
        self.proto_objects_of.insert(src, objs);
        self.cons(src, Cons::ProtoObjects { dst: objs });
        objs
    }
    /// GP1: `t` is one built-in object (not ⊤, not a built-in prototype
    /// every object of a family inherits from): a prototype given to it
    /// is read through its lookups exactly. Not one whose entries the
    /// runtime reads too.
    pub(crate) fn gives_exactly(&self, t: Tok) -> bool {
        t != TOP
            && matches!(self.toks[t as usize], TokKind::Builtin(_))
            && !builtins::realm_reads_every_key(self, t)
    }
    /// Both prototype-change spellings contribute the same chain relation.
    /// Only an object (or `null`) is given: `src` is filtered first.
    pub(crate) fn given_prototype(&mut self, t: Tok, given: NodeId) {
        let src = self.proto_objects(given);
        if t == TOP || matches!(self.toks[t as usize], TokKind::ClassObj(_)) {
            self.cons(src, Cons::ParentGiven { of: t });
        }
        // A runtime object (⊤ may be one; `ObjectProto` stands for
        // every builtin prototype) takes `src` as its prototype:
        // its lookups may reach the keys of `src`'s chain.
        // Such a lookup of a key `src`'s chain holds reads the opaque member
        // (`settle_native_given` writes every key of that chain on `t`): the
        // value it stands for, what `src`'s chain holds under the key, is
        // handed to code the model does not follow, so each member escapes.
        // `src` itself does not: a lookup on `t` finds what `src` holds,
        // never `src`. A builtin function value keeps the `proto_node` link
        // below, which the model walks.
        if (t == TOP || self.shared_of(t).is_some_and(|s| s != Shared::BuiltinFn))
            && !self.native_given.contains(&(t, given))
        {
            self.native_given.push((t, given));
            builtins::note_global_holder(self, t);
            self.census_given(t, given);
            // GP1: setting a built-in's [[Prototype]] reads and calls
            // nothing (ECMA-262 10.1.2); a later [[Get]] on it continues at
            // `src` (10.1.8.1). Program lookups read `src`'s chain
            // (`settle_native_given` writes those values on `t`), and only a
            // key of that chain the runtime's own protocol lookups name hands
            // a member to code the model does not follow (sunk there). ⊤ and
            // the built-in prototypes keep every member.
            if !self.gives_exactly(t) {
                let members = self.node_l("given-prototype-members");
                self.cons(
                    src,
                    Cons::Load {
                        key: Key::Any(0),
                        dst: members,
                        region: self.read_region(),
                    },
                );
                let r = self.reason("E6 member of a prototype given to a runtime object");
                self.sink_node(members, r);
            }
        }
        // `%Object.prototype%` is an immutable prototype exotic
        // object: setting its [[Prototype]] to anything but its
        // own (null) throws.
        if t == TOP || matches!(self.toks[t as usize], TokKind::ObjectProto) {
            return;
        }
        let pn = self.proto_node(t);
        self.edge(src, pn);
        if self.given_proto.insert((src, pn)) {
            self.cons(src, Cons::ProtoGiven { protos: pn });
        }
        if let TokKind::ClassObj(tm) = self.toks[t as usize] {
            let instance = self.tok(TokKind::Obj(tm, NO_CTX));
            let reason = self.reason("E6 live superclass may change constructor birth fields");
            self.mark_hard(instance, Hard::E6SetPrototypeOf, reason);
        }
    }
}
