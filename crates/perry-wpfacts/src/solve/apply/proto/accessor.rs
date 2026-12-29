//! Accessor reads, Annex B accessors, and accessor installs.

use super::*;

impl Model {
    /// `Cons::NoGetter` on holder `t`: the `undefined` of `get` is a value
    /// of the property `key`. An index of an Array is one of its elements
    /// (`elems_in_any`). A computed key's fields hold everything already.
    /// Whether the key is one a copy and a for-in list is the definition's
    /// `enumerable` alone (`Cons::DefineKey`, `define_enum_key`), so the
    /// field is taken with `field_r`: an accessor with a getter function, or
    /// one that is not enumerable, lists nothing here. An unknown getter's
    /// result is `AccessorInstall`'s; its function value is no value of the
    /// property.
    fn getter_may_miss(&mut self, t: Tok, key: Atom, get: NodeId) {
        if t == TOP || self.atoms[key as usize] == crate::STAR_KEY || self.nogetter_sabotage {
            return;
        }
        let index = crate::solve::numeric_key(&self.atoms[key as usize])
            || self.atoms[key as usize] == NUM_KEY;
        let dst = match index && self.elems_in_any(t) {
            true => self.field_any(t),
            false => self.field_r(t, key),
        };
        self.cons(
            get,
            Cons::TypeIs {
                mask: prim::UNDEF,
                unknown: false,
                dst,
            },
        );
    }

    pub(in crate::solve::apply) fn apply_accessor(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::Accessor {
                holder,
                key,
                setter,
            } => {
                for &t in toks {
                    if builtins::accessor_callable(self, t) {
                        self.cons(
                            holder,
                            Cons::AccessorInstall {
                                key,
                                f: t,
                                setter,
                                from: n,
                            },
                        );
                    }
                }
            }
            Cons::NoGetter { key, get } => {
                for &t in toks {
                    self.getter_may_miss(t, key, get);
                }
            }
            // The Annex B rules run `Object.prototype`'s native for the
            // program call `call`, as its dispatch does (`call_tok`): in that
            // native's frame (`Model::native_frame`).
            Cons::CaptureStack { call } => {
                for &t in toks {
                    builtins::capture_stack_on(self, call, t);
                }
                if prim != 0 {
                    let err = self.runtime_error();
                    self.add_tok(self.calls[call as usize].region, err);
                }
            }
            Cons::AnnexBDefine { call, setter } => {
                let name = if setter {
                    "__defineSetter__"
                } else {
                    "__defineGetter__"
                };
                let (op, a) = (self.tok(TokKind::ObjectProto), self.atom(name));
                let native = builtins::proto_native(self, op, Key::Named(a));
                for &t in toks {
                    self.with_native(call, |m, call| {
                        m.native_frame(call, native, |m| {
                            builtins::annexb_define(m, t, call, setter)
                        })
                    });
                }
            }
            Cons::AnnexBLookup { call, setter } => {
                let name = if setter {
                    "__lookupSetter__"
                } else {
                    "__lookupGetter__"
                };
                let (op, a) = (self.tok(TokKind::ObjectProto), self.atom(name));
                let native = builtins::proto_native(self, op, Key::Named(a));
                for &t in toks {
                    self.with_native(call, |m, call| {
                        m.native_frame(call, native, |m| {
                            builtins::annexb_lookup(m, Some(t), call, setter)
                        })
                    });
                }
                if prim & !(prim::NULL | prim::UNDEF) != 0 {
                    self.with_native(call, |m, call| {
                        m.native_frame(call, native, |m| {
                            builtins::annexb_lookup_prim(m, prim, call, setter)
                        })
                    });
                }
            }
            Cons::AccessorInstall {
                key,
                f: installed,
                setter,
                from,
            } => {
                let star = self.atom(crate::STAR_KEY);
                let num_class = self.atoms[key as usize] == NUM_KEY;
                // Beside an unseen module ⊤ may be a built-in prototype
                // (P-N1 holds for the whole program alone): the lookups that
                // reach one run the accessor with their receiver (10.1.8.1
                // step 8, 10.1.9.2 step 7), so it is installed on
                // `ObjectProto` too, which stands for every one of them.
                let foreign = toks.contains(&TOP) && self.foreign_code();
                let op = foreign.then(|| self.tok(TokKind::ObjectProto));
                let holders = (toks.iter().map(|&t| (t, false))).chain(op.map(|t| (t, true)));
                for (t, of_top) in holders {
                    // Rule R-MAP-KEYS: an accessor of the numeric class
                    // (`NUM_KEY`) is one under a numeric name of unknown
                    // value; on a holder other than a program object or
                    // prototype (`num_class_holder`) it is one under a
                    // computed key, as before the rule.
                    let mut f = installed;
                    let mut key = match num_class && !self.num_class_holder(t) {
                        true => star,
                        false => key,
                    };
                    if f == TOP {
                        // An unknown function value is an opaque accessor:
                        // it shares the holder/key's existing accessor
                        // result. Repeated installs do not allocate another
                        // unknown value for the same accessor group. A known
                        // class, builtin or bound function is installed as a
                        // program function is, and runs as a call of that
                        // value (`group_call`).
                        let group = Key::Named(key);
                        self.acc_group(t, group);
                        let fa = self.acc_groups[&(t, group)].ar;
                        // Census only: the accessor's ⊤ and the holder's
                        // sink propagate the ⊤ its function value holds, so
                        // they are attributed to the node that held it, not
                        // to the holder whose rule runs.
                        let saved = match self.diagnostic.as_mut() {
                            Some(dg) if from != NO_NODE => Some(dg.cause_node.replace(from)),
                            _ => None,
                        };
                        self.add_top(fa, |_| "accessor of unknown function value".into());
                        if t == TOP {
                            // An unknown function installed on whatever ⊤
                            // is, a builtin prototype included.
                            builtins::note_native_write(
                                self,
                                TOP,
                                Some(Key::Named(key)),
                                "accessor of unknown function value",
                            );
                        }
                        let site = self.anon_post_site("unknown accessor");
                        let k = if self.atoms[key as usize] == crate::STAR_KEY {
                            Key::any()
                        } else {
                            group
                        };
                        // Rule R-ACC-RECV: the field holds what a
                        // [[Get]] of the key on the holder returns, the
                        // result of the holder's own sub-group: the
                        // unknown accessor's ⊤ and the result of each
                        // known getter of the group run on the holder.
                        let own = self.group_own_result(t, group);
                        self.cons(
                            n,
                            Cons::Store {
                                key: k,
                                src: own,
                                site,
                                region: self.thrown,
                            },
                        );
                        let reason = self.reason("accessor of unknown function value");
                        self.cons(n, Cons::TopSink { reason });
                        if let (Some(dg), Some(saved)) = (self.diagnostic.as_mut(), saved) {
                            dg.cause_node = saved;
                        }
                        // On an intrinsic prototype a lookup that reaches it
                        // runs the function with its receiver (10.1.8.1
                        // step 8, 10.1.9.2 step 7), as a known one's: the
                        // install goes on below. Any other holder is the
                        // program's and left with the sink above.
                        if !self.is_chain_proto(t) {
                            continue;
                        }
                    }
                    if t == TOP {
                        self.top_accessor(key);
                    } else if self.explain && self.shared_of(t).is_some() {
                        eprintln!(
                            "perry: wpfacts explain: accessor {} on shared {} key {:?}",
                            self.tok_name(f),
                            self.tok_name(t),
                            self.atoms[key as usize]
                        );
                    }
                    self.note_fnproto_write(t, Some(Key::Named(key)), "accessor");
                    self.note_array_member_write(t, Some(Key::Named(key)), None, "accessor");
                    let realm_proto = builtins::realm_proto_of(self, t).is_some();
                    if t == TOP || realm_proto || builtins::program_global_key(self, t, key) {
                        // A known function: an accessor query that may
                        // reach the install returns it (10.1.6.3). On the
                        // global object under a key only the program reads,
                        // its lookups run it (`note_native_accessor`).
                        builtins::note_native_accessor(self, t, Some(Key::Named(key)), f, setter);
                    } else {
                        builtins::note_native_write(self, t, Some(Key::Named(key)), "accessor");
                    }
                    if t == TOP || self.is_chain_proto(t) {
                        self.reshape(Some(key));
                    }
                    if t == TOP {
                        // An accessor installed on a value from unmodeled
                        // code (a native object, a built-in prototype the
                        // model gives as ⊤) is that code's to run, as a
                        // value stored there is (`store_into`): every read
                        // of the key there, by compiled code or by the
                        // runtime, may call it with any receiver.
                        let r = self.reason("accessor installed on a value from unmodeled code");
                        self.escape(f, r);
                        continue;
                    }
                    if realm_proto {
                        // On a realm prototype the runtime's own reads of
                        // the objects whose chain passes it (an emitter's,
                        // a stream's) may run it with such a receiver: it
                        // is the runtime's to call. The program lookups
                        // that walk the prototype run it too (`accessors`).
                        let r = self.reason("accessor installed on a realm prototype");
                        self.escape(f, r);
                    }
                    if key == star && !builtins::accessor_receiver(self, t, key) {
                        // A computed-key accessor: it may answer any key, so
                        // it runs as unknown code and every key read through
                        // this holder may yield anything (derive kills the
                        // templates that reach it).
                        let r = if self.explain {
                            let why = format!(
                                "accessor under a computed key ({} on {})",
                                self.tok_name(f),
                                self.tok_name(t)
                            );
                            self.reason(&why)
                        } else {
                            self.reason("accessor under a computed key")
                        };
                        self.escape(f, r);
                        let fa = self.any_key_node(t);
                        self.add_top(fa, |_| "accessor under a computed key".into());
                        self.add_prim(fa, prim::ALL);
                        let ks = self.accessor_keys.entry(t).or_default();
                        if !ks.contains(&star) {
                            ks.push(star);
                            self.note_proto_key_defined(t, star);
                        }
                        // The lookups that reach an intrinsic prototype run
                        // it with their receiver, whose fields it may write:
                        // under every key, or, where the runtime takes no
                        // new key and no other member is replaceable (DEC
                        // 250), under `constructor` alone.
                        if !self.is_chain_proto(t) {
                            continue;
                        }
                        // For ⊤ it stays every key: the holder may be a
                        // prototype that takes new ones.
                        if !of_top && builtins::add_locked_proto(self, t) {
                            key = self.atom("constructor");
                        }
                        // A native member, class or bound function under a
                        // key nobody knows is the unknown function there
                        // (`f` escaped above, the any-key field holds its
                        // unknown result): it takes the receiver as one
                        // does. Its own model would add nothing to that
                        // but a run per function and receiver, and a
                        // descriptor copied under an unknown key brings
                        // every member of the prototype.
                        if !matches!(self.toks[f as usize], TokKind::Func(..)) {
                            f = TOP;
                        }
                    }
                    if !self.accessors.contains_key(&(t, key)) {
                        builtins::note_global_holder(self, t);
                    }
                    let entry = self.accessors.entry((t, key)).or_default();
                    let list = if setter { &mut entry.1 } else { &mut entry.0 };
                    if list.contains(&f) {
                        continue;
                    }
                    list.push(f);
                    let ks = self.accessor_keys.entry(t).or_default();
                    if !ks.contains(&key) {
                        ks.push(key);
                        self.note_proto_key_defined(t, key);
                        // ENUM3: an accessor a literal or a definition
                        // installs may be enumerable (not a class body's:
                        // `gen.rs` puts those into `accessor_keys` itself).
                        let n = self.field_r(t, key);
                        self.enum_key_mark(n, t, key);
                    }
                    let objproto = matches!(self.toks[t as usize], TokKind::ObjectProto);
                    if objproto {
                        // E23: the lookups of this key that reached
                        // Object.prototype run it (`accessor_installed`
                        // replays them), and no other lookup does (10.1.8.1
                        // OrdinaryGet, 10.1.9.2 OrdinarySet): `reshape`
                        // revoked what the key shadowed, the derivation
                        // judges it by key (`template_facts`).
                        if self.explain {
                            eprintln!(
                                "perry: wpfacts explain: E23 accessor {} on Object.prototype key {}",
                                self.tok_name(f),
                                self.atoms[key as usize]
                            );
                        }
                        // `ObjectProto` stands for every built-in prototype:
                        // the lookups of a primitive (`prim_load`) and of an
                        // unknown value (⊤) end there too, and no walk runs
                        // for them. Any of them may call the accessor, with
                        // any receiver.
                        if self.reach_proto_accessors {
                            let r = self.reason("accessor on a built-in prototype");
                            self.escape(f, r);
                        }
                    }
                    if builtins::realm_reads_entry(self, t, Key::Named(key)) {
                        let r = self.reason("accessor on an object the runtime reads");
                        self.escape(f, r);
                    }
                    self.accessor_installed(t, key, f, setter, true);
                }
            }
            _ => unreachable!(),
        }
    }
}
