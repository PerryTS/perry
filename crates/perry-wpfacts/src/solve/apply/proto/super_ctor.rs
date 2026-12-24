//! `super()` calls, the parent constructor, and birth fields.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_super_ctor(&mut self, c: &Cons, toks: Tokens<'_>) {
        match *c {
            Cons::SuperCtor { class, call } => {
                for &t in toks {
                    let owner_class = self.constructor_origin(class);
                    let owner = self.tok(TokKind::ClassObj(owner_class));
                    let parent = self.proto_node(owner);
                    self.cons(
                        parent,
                        Cons::SuperCtorParent {
                            class,
                            call,
                            origin: t,
                        },
                    );
                    if self.tmpls[class as usize].native_parent.is_some() {
                        self.with_native(call, |m, call| {
                            crate::builtins::native_parent_ctor(m, class, call, t)
                        });
                    }
                }
            }
            Cons::SuperCtorParent {
                class,
                call,
                origin,
            } => {
                let owner_class = self.constructor_origin(class);
                let owner = self.tok(TokKind::ClassObj(owner_class));
                if self.super_relink.contains(&owner) || self.is_escaped(owner) {
                    // The instance under construction follows the live
                    // superclass. An unknown one (⊤: another unit's
                    // subclass instance) is a fresh object or whatever the
                    // superclass returned, whose prototype construction
                    // never changes: no write of a builtin prototype.
                    if origin == TOP {
                        self.super_relink.insert(TOP);
                    } else {
                        let reason = self.reason("E6 constructor follows live superclass");
                        self.mark_hard(origin, Hard::E6SetPrototypeOf, reason);
                    }
                }
                // The realm's constructor the built-in parent names runs as
                // the native summary (`Cons::SuperCtor`); any other value of
                // the class's [[Prototype]] runs as itself.
                let native = crate::builtins::native_parent_value(self, class);
                for &parent in toks {
                    // The value is the realm constructor of a summarized
                    // native parent (`builtins::native_parent_of`) reached
                    // without a name link: a member heritage (`extends
                    // globalThis.Error`) evaluates the same value a bare name
                    // does (ECMA-262 9.1.1.2.6 GetBindingValue of the global
                    // object record is [[Get]] on the global object), so
                    // `super()` runs the same native summary. A name-linked
                    // class ran it already (`Cons::SuperCtor`).
                    let summarized = match native {
                        None => crate::builtins::native_parent_of(self, parent),
                        Some(_) => None,
                    };
                    match self.toks[parent as usize] {
                        _ if Some(parent) == native => {}
                        _ if summarized.is_some() => {
                            let name = summarized.expect("guarded");
                            self.with_native(call, |m, call| {
                                crate::builtins::native_parent_ctor_named(
                                    m,
                                    name,
                                    Some(parent),
                                    call,
                                    origin,
                                )
                            });
                        }
                        TokKind::ClassObj(tm) => {
                            // Record the link before the parent's stores
                            // reach the instance (§17.2 item 2).
                            let oc = &mut self.tmpls[owner_class as usize];
                            if oc.parent.is_none() && !oc.parent_links.contains(&tm) {
                                oc.parent_links.push(tm);
                            }
                            self.run_ctor_chain_this(call, tm, origin)
                        }
                        TokKind::Func(_, _) => self.call_tok(call, parent, Some(origin)),
                        TokKind::Bound(_) => self.construct(call, parent),
                        // HOSTCTOR: a host interface object whose manifest
                        // declares its [[Construct]] (WebIDL §3.7.1, HTML
                        // [HTMLConstructor]): the platform object is the
                        // instance under construction, whose prototype is
                        // new.target's (`host::construct`). An unknown
                        // instance (⊤) is `this` already: the construct runs
                        // on its own object, which is sunk.
                        TokKind::Obj(..)
                            if crate::host::construct::entry(self, parent).is_some() =>
                        {
                            let e = crate::host::construct::entry(self, parent).expect("guarded");
                            if crate::host::construct::open(e) {
                                // As the unknown parent (`TokKind::Top`).
                                self.call_tok(call, TOP, Some(origin));
                                let ret = self.calls[call as usize].ret;
                                self.add_tok(ret, TOP);
                            } else if origin != TOP {
                                self.with_native(call, |m, call| {
                                    crate::host::construct::super_construct(m, e, call, origin)
                                });
                            } else {
                                let c = self.calls[call as usize].clone();
                                let made = self.node_l("super-host-construct");
                                let key = (crate::summary::MK_SUPER_BUILTIN, parent, 0);
                                if let Some(call2) = self.solver_call_keyed(
                                    call,
                                    key,
                                    None,
                                    CallSite {
                                        ret: made,
                                        ..c.clone()
                                    },
                                ) {
                                    self.with_native(call2, |m, call2| {
                                        crate::host::construct::construct(m, e, call2)
                                    });
                                    let r = self.reason(
                                        "the object a host interface constructor makes for super() of an unknown instance",
                                    );
                                    self.sink_node(made, r);
                                }
                                self.add_tok(c.ret, TOP);
                            }
                        }
                        // ECMA-262 13.3.7.1 SuperCall step 6: Construct(func,
                        // argList, NewTarget): a realm constructor runs its
                        // [[Construct]] (the Promise executor, 27.2.3.1 step
                        // 9), never its [[Call]] (which throws for Promise,
                        // 27.2.3.1 step 1). The object it makes has
                        // NewTarget's prototype, which no builtin model
                        // gives: the model's object stays apart from the
                        // instance (the result is ⊤) and leaves, with what
                        // the construction put into it.
                        // A realm constructor that declares what it does
                        // (ECMA-262 10.1.13 OrdinaryCreateFromConstructor):
                        // its declaration runs on the instance under
                        // construction, whose prototype chain is NewTarget's.
                        TokKind::BuiltinFn(Native::Member { identity, .. })
                            if origin != TOP
                                && !self.unit_mode
                                && builtins::declared_super_construct(identity).is_some() =>
                        {
                            let e = builtins::declared_super_construct(identity).expect("guarded");
                            self.with_native(call, |m, call| {
                                builtins::run_super_construct(m, e, call, origin)
                            });
                        }
                        TokKind::BuiltinFn(_) | TokKind::Builtin(_) => {
                            if origin != TOP {
                                let what = match &self.toks[parent as usize] {
                                    TokKind::BuiltinFn(Native::Member { identity, .. }) => {
                                        identity.to_string()
                                    }
                                    _ => self.tok_name(parent),
                                };
                                let r = self.reason(&format!(
                                    "E21 realm parent constructor {what} declares no construct effects"
                                ));
                                self.mark_hard(origin, Hard::E21NativeParent, r);
                            }
                            let c = self.calls[call as usize].clone();
                            let made = self.node_l("super-builtin-construct");
                            let key = (crate::summary::MK_SUPER_BUILTIN, parent, 0);
                            if let Some(call2) = self.solver_call_keyed(
                                call,
                                key,
                                None,
                                CallSite {
                                    ret: made,
                                    ..c.clone()
                                },
                            ) {
                                self.construct(call2, parent);
                                let r = self.reason(
                                    "the object a builtin parent constructor makes for super()",
                                );
                                self.sink_node(made, r);
                            }
                            // Per origin: a second instance from this call
                            // joins the keyed construct above.
                            if origin != TOP
                                && let TokKind::Builtin(
                                    ns @ (BuiltinNs::Map
                                    | BuiltinNs::WeakMap
                                    | BuiltinNs::Set
                                    | BuiltinNs::WeakSet),
                                ) = self.toks[parent as usize]
                            {
                                self.with_native(call, |m, call| {
                                    builtins::super_collection_adder(m, ns, call, origin);
                                });
                            }
                            if origin != TOP && builtins::is_search_params_ctor(self, parent) {
                                self.with_native(call, |m, call| {
                                    let this = m.node_l("super-search-params-this");
                                    m.add_tok(this, origin);
                                    builtins::search_params_own_iterator(m, call, this);
                                });
                            }
                            self.add_tok(c.ret, TOP);
                        }
                        TokKind::Top => {
                            self.call_tok(call, parent, Some(origin));
                            let ret = self.calls[call as usize].ret;
                            self.add_tok(ret, TOP);
                        }
                        _ => {}
                    }
                }
            }
            Cons::BirthField { key, src, tm } => {
                for &t in toks {
                    // Only the literal's own tokens: the holder node may
                    // also hold values from an outer source.
                    if !matches!(self.toks[t as usize], TokKind::Obj(b, _) if b == tm) {
                        continue;
                    }
                    let f = match key {
                        // An index slot of the literal (rule LIT-POS) is
                        // born as one: it flows into the elements and
                        // merges with them if the token is merged.
                        Key::Named(a) => match self.index_slot_atom(a) {
                            Some(i) => self.index_slot(t, i),
                            None => self.field(t, a),
                        },
                        // A birth's `Key::Any` is the literal's elements
                        // (summary/build.rs): the element slot, never an
                        // array's named-key node.
                        Key::Any(_) => self.field_any(t),
                    };
                    self.edge(src, f);
                }
            }
            Cons::ThisFrom { recv } => {
                for &t in toks {
                    if let TokKind::Func(f, _) = self.toks[t as usize] {
                        if !self.funcs[f as usize].lexical_this {
                            let this = self.this_any(t);
                            self.edge(recv, this);
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
    }
}
