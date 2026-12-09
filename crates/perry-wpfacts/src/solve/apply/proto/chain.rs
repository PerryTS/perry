//! The prototype-chain union, `super` lookups, and holder walks.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_proto_chain(&mut self, c: &Cons, toks: Tokens<'_>) {
        let pv = self.prov.is_some();
        match *c {
            Cons::ChainUnion {
                key,
                dst,
                of,
                builtin,
            } => {
                for &q in toks {
                    self.prov_tok(pv, q);
                    if !builtin && self.is_builtin_proto(q) {
                        continue;
                    }
                    if q == TOP {
                        self.add_tok(dst, TOP);
                        if self.is_constructor_key(key) {
                            let f = self.tok(TokKind::Builtin(BuiltinNs::Function));
                            self.add_tok(dst, f);
                        }
                        continue;
                    }
                    if self.is_array_length(q, key) {
                        self.arr_len_into(q, dst);
                        continue;
                    }
                    // The same final-read decision as chain_load: the
                    // collapsed token also holds stores onto add-open
                    // prototypes, which this receiver's chain never sees.
                    if let Key::Named(a) = key {
                        let ql = builtins::chain_link(self, of, q);
                        if matches!(self.toks[ql as usize], TokKind::ObjectProto)
                            && builtins::locked_chain_read(self, of, a)
                        {
                            self.with_b(|m| builtins::chain_load(m, of, q, key, dst));
                            continue;
                        }
                    }
                    let f = match key {
                        Key::Named(a) => self.field_r(q, a),
                        Key::Any(_) => self.key_fields(q, key),
                    };
                    self.edge(f, dst);
                    for x in self.class_id_holders(of, q) {
                        let f = match key {
                            Key::Named(a) => self.field_r(x, a),
                            Key::Any(_) => self.key_fields(x, key),
                        };
                        self.edge(f, dst);
                    }
                    if self.json_key_optimistic(of, key) {
                        // OPTIMISTIC (`json_key_optimistic`): no built-in
                        // member of the link, only what a store into ⊤ may
                        // have written there.
                        self.with_b(|m| builtins::chain_written_only(m, q, dst));
                    } else {
                        self.with_b(|m| builtins::chain_load(m, of, q, key, dst));
                    }
                    let parent_key = self.unshadowed_chain_key(q, key);
                    if parent_key != Some(key) {
                        self.stopped_shared
                            .entry(q)
                            .or_default()
                            .push((key, dst, builtin));
                    }
                    let Some(key) = parent_key else { continue };
                    if builtins::chain_link(self, of, q) != q {
                        // Rule OPROTO (M1): `q` is a link of `of`'s birth
                        // chain, read above as the collapsed chain read
                        // (`chain_link`), which stands for the builtin
                        // members of every link up to `Object.prototype`:
                        // the links above add the program's stores there.
                        for p in builtins::born_links_above(self, q) {
                            let f = match key {
                                Key::Named(a) => self.field_r(p, a),
                                Key::Any(_) => self.key_fields(p, key),
                            };
                            self.edge(f, dst);
                        }
                    } else {
                        let up = self.cv_up(q, key, builtin);
                        self.edge(up, dst);
                    }
                }
            }
            Cons::ProtoClosure { dst } => {
                for &q in toks {
                    self.add_tok(dst, q);
                    if q != TOP {
                        let up = self.cp(q);
                        self.edge(up, dst);
                    }
                }
            }
            Cons::AnyAccessors { origin, key, act } => {
                for &q in toks {
                    self.symbol_access(origin, q, key, act);
                    if q != TOP {
                        self.any_walk_holders
                            .entry(q)
                            .or_default()
                            .push((origin, key, act));
                    }
                    // A realm prototype's setters run for a computed-key
                    // store the key may name (`realm_setter_hit`).
                    let realm_store = matches!(act, ChainAct::Store(..))
                        && builtins::realm_proto_of(self, q).is_some();
                    if q != TOP
                        && (realm_store
                            || self.accessor_keys.get(&q).is_some_and(|k| !k.is_empty()))
                    {
                        self.accessor_hit(origin, q, key, act);
                    }
                }
            }
            Cons::ProtoMethods { origin, key, call } => {
                for &q in toks {
                    if matches!(
                        self.toks[q as usize],
                        TokKind::ObjectProto | TokKind::NativeProto(..)
                    ) {
                        // The method found on `q` runs in its native frame,
                        // as its dispatch does (`Model::native_frame`).
                        let native = builtins::proto_native(self, q, key);
                        self.with_native(call, |m, call| {
                            m.native_frame(call, native, Some(q), |m| {
                                builtins::proto_method(m, q, origin, key, call)
                            })
                        });
                    }
                }
            }
            Cons::StoreTopProto { origin, src } => {
                if toks.contains(&TOP) {
                    if let Some(d) = &mut self.diagnostic {
                        if let Some(pn) = d.cause_node {
                            d.store_top.entry(src).or_insert(pn);
                        }
                    }
                    let r = self.reason("store through an unknown prototype chain");
                    self.sink_node(src, r);
                    self.escape(origin, r);
                }
            }
            Cons::Super { start, key, act } => {
                for &t in toks {
                    self.super_lookup(t, start, key, act);
                }
            }
            Cons::SuperFrom { recv, key, act } => {
                for &start in toks {
                    self.cons(recv, Cons::Super { start, key, act });
                }
            }
            // 28.1.5 step 3: target.[[Get]]( key, Receiver ), one forward
            // per receiver token (a Proxy target runs its own [[Get]] with
            // that Receiver, `proxy_get_r`).
            Cons::ReflectRecv {
                target,
                idx,
                dst,
                region,
            } => {
                for &recv in toks {
                    self.cons(
                        target,
                        Cons::FwdLoad {
                            key: Key::any(),
                            idx,
                            dst,
                            recv,
                            region,
                        },
                    );
                }
            }
            Cons::HolderStep { key, pass, stop } => {
                for &q in toks {
                    if q == TOP {
                        self.add(pass, &[TOP], 0);
                    } else if self.stops_at(q, key) {
                        self.add(stop, &[q], 0);
                        self.stopped_holders
                            .entry(q)
                            .or_default()
                            .push((key, pass, stop));
                    } else {
                        let (p2, s2) = self.holders(q, key);
                        self.edge_quiet(p2, pass);
                        self.edge_quiet(s2, stop);
                    }
                }
            }
            Cons::VisitHolders { origin, key, act } => {
                for &h in toks {
                    if h == TOP {
                        self.chain_step(0, origin, TOP, key, act);
                        continue;
                    }
                    if !matches!(self.toks[h as usize], TokKind::ObjectProto) {
                        self.visit_insert(h, (origin, key, act));
                    }
                    // Rule SYM-ID: a Symbol of known identity is a named
                    // key; on a holder whose Symbol-keyed accessors were
                    // defined under a key of unknown identity (the
                    // any-Symbol descriptor, `install_symbol_accessors`) it
                    // meets them as a computed Symbol key does
                    // (`accessor_walk`, `chain_step`).
                    self.symbol_access(origin, h, key, act);
                    self.accessor_hit(origin, h, key, act);
                }
            }
            Cons::VisitStop { origin, key, act } => {
                for &h in toks {
                    self.symbol_access(origin, h, key, act);
                    self.accessor_hit(origin, h, key, act);
                }
            }
            _ => unreachable!(),
        }
    }
}
