//! Iteration, enumeration, `for-in`, and indexed own loads.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_enumerate(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::IterNext { dst } => {
                for &t in toks {
                    match self.toks[t as usize].clone() {
                        TokKind::Top => self.add_tok(dst, TOP),
                        TokKind::Func(_, _) | TokKind::Bound(_) => self.add_tok(dst, t),
                        // A realm value is not its own iterator here: GetIterator
                        // (ECMA-262 7.4.3) makes the record's [[Iterator]] the
                        // result of `Call(v[@@iterator], v)`, and its `next` is
                        // read off that result, which the method calls of
                        // `@@iterator` and of `next` on its result step (a realm
                        // `@@iterator` that returns `this`, a written one).
                        // Absent (Object.prototype, a function), GetIterator
                        // throws TypeError before any `next` is read (7.4.3,
                        // 7.3.14 Call step 2); Array.prototype's is `values`, a
                        // fresh ArrayIterator (23.1.3.40). Read off `v` itself,
                        // `next` would be the realm's, called on a receiver with
                        // no iterator slots (it throws, 23.1.5.2.1, 27.5.3.3),
                        // yet stepped as an opaque call that escapes `v`.
                        TokKind::ObjectProto
                        | TokKind::NativeProto(..)
                        | TokKind::Builtin(_)
                        | TokKind::BuiltinFn(_) => {}
                        TokKind::Obj(tm, _) => match self.tmpls[tm as usize].kind {
                            _ if self.is_array_like(t) => {}
                            _ => {
                                let a = self.atom("next");
                                self.load_from(t, t, Key::Named(a), dst);
                            }
                        },
                        _ => {
                            let a = self.atom("next");
                            self.load_from(t, t, Key::Named(a), dst);
                        }
                    }
                }
            }
            Cons::IdxLoad {
                idx,
                dst,
                shape,
                enumerable,
                kept,
                conv,
                ..
            } => {
                if conv {
                    self.conv_reads.insert(dst);
                }
                // Rule R-SHARED-RELAY: receivers of one set share the own
                // fields of a key (`load_relay_edge`).
                let relay = self.load_relay_begin(n, dst, toks);
                for &t in toks {
                    self.idx_load_tok(idx, t, dst, shape, enumerable, kept);
                }
                self.load_relay_end(relay);
                // A primitive receiver (7.3.2 GetV): ToObject, then the read
                // under every key the key may be (the rule of `Cons::Load`):
                // a String's index keys are its one-character Strings, its
                // `length` a Number (10.4.3.5), any other key a member of
                // the prototype chain of the kind. A for-in run's key is
                // that one name; any other key is decided by its values
                // (`Cons::IdxKey` with `obj` ⊤, rule NUM-KEY-PRIM). Under
                // F-A (`enumerable`) the key is an enumerable key of the
                // ToObject'ed subject (`enum_read_prim`).
                self.idx_load_prim(idx, prim, shape, enumerable, dst, Some(n));
            }
            Cons::EnumLoad { key, dst } => {
                for &t in toks {
                    if t != TOP
                        && (self.enum_free(t)
                            || self.enum_obj(t)
                            || builtins::enum_free_instance(self, t)
                            // SKINROOT20: a built-in instance whose
                            // enumerable own properties are the program's
                            // (plus a typed array's index elements, never
                            // "__proto__") and whose built-in chain holds no
                            // enumerable built-in property, the
                            // `Object.prototype.__proto__` accessor among
                            // them (clause 18, 20.1.3.8, 10.4.5.6): for-in
                            // yields "__proto__" only from a property the
                            // program made enumerable, so the read is the
                            // enumerable read, never the accessor.
                            || builtins::enum_free_link_obj(self, t))
                    {
                        self.enum_read_key(n, t, key, dst);
                    } else {
                        self.load_from(t, t, key, dst);
                    }
                }
            }
            Cons::EnumChain { key, dst, of, from } => {
                for &q in toks {
                    if q == TOP {
                        self.add_tok(dst, TOP);
                        continue;
                    }
                    // A prototype with enumerable built-in members (a host
                    // one, or one the seed of `from` does not name): its
                    // keys in full.
                    // B-del: a link a delete may have taken a key from
                    // (`enum_kept`): OrdinaryGet goes on past the deleted
                    // key to the builtin members above it.
                    if !self.enum_link(from, q) {
                        self.load_from(of, q, key, dst);
                        continue;
                    }
                    if !self.enum_kept(q) {
                        self.enum_chain_lost(of, q, key, dst);
                        continue;
                    }
                    self.enum_file(q, EnumFiled::Chain { of, key, dst });
                    // SKINROOT7: a typed-array link's enumerable own
                    // properties are its elements (10.4.5.1): a Number or
                    // BigInt under an index key.
                    if self.typed_array_elements(q)
                        && match key {
                            Key::Any(_) => true,
                            Key::Named(a) => {
                                let s = self.atoms[a as usize].as_str();
                                !s.is_empty()
                                    && s.len() <= 10
                                    && s.bytes().all(|b| b.is_ascii_digit())
                                    && (s == "0" || !s.starts_with('0'))
                            }
                        }
                    {
                        let p = self.typed_array_elem_prim(q);
                        self.add_prim(dst, p);
                    }
                    self.enum_fields(of, q, key, dst);
                    if self
                        .idx_done
                        .insert((n, q, dst, crate::model::IDX_ENUM_CHAIN))
                    {
                        self.accessor_walk(of, q, key, ChainAct::Load(dst, self.thrown));
                        // Rule OPROTO (M1): past an intrinsic prototype
                        // `from` was born with, the collapsed chain read
                        // (`Model::collapsed_end`) stands for the builtin
                        // members of every link up to `Object.prototype`;
                        // those links add what the program put there.
                        if !matches!(self.toks[q as usize], TokKind::ObjectProto)
                            && self.collapsed_end(from, q)
                        {
                            for p in builtins::born_links_above(self, q) {
                                if !self.enum_kept(p) {
                                    self.enum_chain_lost(of, p, key, dst);
                                    continue;
                                }
                                self.enum_file(p, EnumFiled::Chain { of, key, dst });
                                self.enum_fields(of, p, key, dst);
                                self.accessor_walk(of, p, key, ChainAct::Load(dst, self.thrown));
                            }
                            continue;
                        }
                        let up = self.proto_node(q);
                        let link = Cons::EnumChain {
                            key,
                            dst,
                            of,
                            from: q,
                        };
                        // SKINROOT27: one prototype level per replay queue
                        // entry (`Model::replay_q`), not per Rust frame group
                        // (55k levels overflowed r8).
                        self.cons(up, link);
                    }
                }
            }
            Cons::ForInAcc { key, setter, probe } => {
                for &t in toks {
                    if t == TOP {
                        self.add_tok(probe, TOP);
                        continue;
                    }
                    self.accessor_walk(t, t, key, ChainAct::Lookup { dst: probe, setter });
                }
            }
            Cons::DescriptorKey { object, fields } => {
                for key in self.descriptor_keys(n) {
                    self.cons(
                        object,
                        Cons::OwnDescriptor {
                            key: Some(key),
                            fields,
                        },
                    );
                }
            }
            Cons::ForInMeet { other, src, gate } => {
                let hit = toks.iter().any(|&t| {
                    t == TOP
                        || if other == NO_NODE {
                            !matches!(self.toks[t as usize], TokKind::BuiltinFn(..))
                        } else {
                            let p = &self.nodes[other as usize].pts;
                            p.contains_tok(t) || p.contains_tok(TOP)
                        }
                });
                if hit
                    && !self.forin_meet_sabotage
                    && !self.nodes[src as usize].succ.contains(&gate)
                {
                    if std::env::var_os("PERRY_FACTS_FORIN_PATH_COUNT").is_some() {
                        eprintln!("forin-path-open: gate {gate} at node {n}");
                    }
                    self.edge(src, gate);
                }
            }
            Cons::ElemUndef { obj, key, dst } => self.elem_undef(obj, key, dst),
            Cons::IdxOwnLoad {
                idx,
                dst,
                shape,
                enumerable,
                ..
            } => {
                for &t in toks {
                    self.idx_own_load_tok(idx, t, dst, shape, enumerable);
                }
                // A primitive receiver: the own properties of its wrapper
                // (10.4.3.5): a String's index keys (one-character Strings)
                // and `length` (a Number); no own property else.
                if prim != 0 {
                    let key = self.prim_index_key(idx, shape);
                    self.prim_own_load(prim, key, dst);
                }
            }
            Cons::IdxOwnKey {
                obj, dst, shape, ..
            } => self.idx_own_key(n, obj, dst, shape, toks, prim),
            // Refutation markers have their own replay path, not value deltas.
            Cons::OwnGate { .. } => {}
            Cons::OwnTest { dst, at } => self.own_test(dst, at, toks),
            _ => unreachable!(),
        }
    }

    /// `Cons::IdxLoad` on a primitive receiver: the read of its ToObject'ed
    /// value (the rule described at `Cons::IdxLoad`).
    pub(in crate::solve) fn idx_load_prim(
        &mut self,
        idx: NodeId,
        prim: u16,
        shape: KeyShapeId,
        enumerable: bool,
        dst: NodeId,
        recv: Option<NodeId>,
    ) {
        // Rule R-STR-FINITE (i): the index keys of a String receiver read
        // from node `recv` are answered by `Cons::StrAt` on that node and
        // on the key (`Model::str_at`), for this result.
        // A constant key that is no index is none of them.
        let index_key = self
            .key_nodes
            .get(&idx)
            .is_none_or(|&a| crate::solve::strs::index_string(&self.atoms[a as usize]));
        let at = match recv {
            Some(r)
                if prim & prim::STR != 0
                    && !enumerable
                    && index_key
                    && !self.str_finite_sabotage =>
            {
                if self.str_at_done.insert((r, idx, dst)) {
                    self.str_at_keys.insert((idx, dst));
                    let k = Cons::StrAt {
                        dst,
                        recv: r,
                        key: idx,
                    };
                    self.cons(r, k);
                    if idx != r {
                        self.cons(idx, k);
                    }
                }
                true
            }
            _ => false,
        };
        if prim != 0 && enumerable {
            let key = match self.key_nodes.get(&idx) {
                Some(&a) => Key::Named(a),
                None => Key::Any(shape),
            };
            self.enum_read_prim(idx, prim, key, dst);
        } else if prim != 0 {
            match self.key_nodes.get(&idx) {
                Some(&a) => {
                    // A String's own index key is `Cons::StrAt`'s.
                    let prim = if at { prim & !prim::STR } else { prim };
                    if prim != 0 {
                        self.with_b(|m| builtins::prim_load(m, prim, Key::Named(a), dst));
                    }
                }
                None => {
                    let p = prim & !(prim::NULL | prim::UNDEF);
                    if p != 0
                        && self
                            .idx_done
                            .insert((idx, TOP, dst, crate::model::IDX_PRIM_KEY | p))
                    {
                        self.cons(
                            idx,
                            Cons::IdxKey {
                                obj: TOP,
                                origin: TOP,
                                prim: p,
                                dst,
                                shape,
                                region: self.read_region(),
                            },
                        );
                    }
                }
            }
        }
    }
}
