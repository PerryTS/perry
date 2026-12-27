//! Indexed stores and computed-key accessors.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_indexed(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::StoreIndexed {
                o,
                src,
                site,
                shape,
                region,
            } => {
                // DECISIONS 217(c) for stores: a Number key (ToPropertyKey:
                // its ToString, a numeric name, `numeric_key`) writes an
                // holder's numeric properties, never a nonnumeric name.
                // A key's string constants (`Node::strs`, DESIGN SEEDKV)
                // and `true`, `false`, `null`, `undefined` are the names
                // they spell, an index string the numeric properties;
                // any string, a symbol, a BigInt or an object retains an
                // Any store.
                let strs = self.nodes[n as usize].strs;
                let mut index = prim & prim::NUM != 0;
                let mut names: Vec<Atom> = Vec::new();
                let mut index_strs: Vec<i64> = Vec::new();
                // Rule M3: a known prefix writes the names it admits
                // (`prefix_key_shape`); one that may spell a Number key is
                // any string.
                let mut prefixed: Vec<(Atom, KeyShapeId)> = Vec::new();
                let mut any_prefix = false;
                if prim & prim::STR != 0 {
                    // R-SUBSTR-SPAN: each member (listed).
                    let strs = self.flat_strs(strs);
                    for i in 0..self.str_atoms(strs).len() {
                        let a = self.str_atoms(strs)[i];
                        if self.atom_is_mark(a) {
                            // Rule STORE-ENTRY: an entry writes the names it
                            // may spell, as its read reads them.
                            match self.entry_key_shape(a) {
                                0 => any_prefix = true,
                                s => prefixed.push((a, s)),
                            }
                        } else if super::strs::index_string(&self.atoms[a as usize]) {
                            index = true;
                            index_strs.push(self.atoms[a as usize].parse::<i64>().unwrap_or(-1));
                        } else {
                            names.push(a);
                        }
                    }
                }
                for (bit, keys) in [
                    (prim::BOOL, &["true", "false"][..]),
                    (prim::NULL, &["null"][..]),
                    (prim::UNDEF, &["undefined"][..]),
                ] {
                    if prim & bit != 0 {
                        names.extend(keys.iter().map(|k| self.atom(k)));
                    }
                }
                // Every index store names its index interval before the
                // element store below reaches the holders (`Cons::LenIndex`,
                // `arr_len`): a Number key its interval, an index string
                // its value.
                let mut len_ivs: Vec<Iv> = Vec::new();
                if prim & prim::NUM != 0 {
                    len_ivs.push(self.range_input(n));
                }
                len_ivs.extend(index_strs.iter().map(|&v| Iv::int(v, v)));
                for iv in len_ivs {
                    self.indexed_store_sites.insert(site);
                    self.len_index_stores.insert(o);
                    if self.len_index_done.insert((site, o, iv.lo, iv.hi)) {
                        self.cons(
                            o,
                            Cons::LenIndex {
                                lo: iv.lo,
                                hi: iv.hi,
                            },
                        );
                    }
                }
                // Rule R-NUM-KEY: a constant index is one property key,
                // whatever type it was written with (ECMA-262 7.1.19: the
                // index string "3" and the Number 3 are the key "3"): each
                // index string of the key and the key's one Number store
                // under that index (`[[Index i]]`, decided per receiver by
                // `store_into`: an ordinary object's own property "i", any
                // other holder's elements); a Number of any other value is
                // the element store below.
                let num_one = match prim & prim::NUM != 0 {
                    true => self.num_literal_index(n).or_else(|| self.num_run_key(n)),
                    false => None,
                };
                let consts = !self.numkey_sabotage && (num_one.is_some() || !index_strs.is_empty());
                if consts {
                    let ixs: Vec<u32> = index_strs
                        .iter()
                        .map(|&v| v as u32)
                        .chain(num_one)
                        .collect();
                    for i in ixs {
                        if self.const_index_done.insert((n, o, src, site, i)) {
                            let ek = Key::Named(self.internal_atom(&format!("[[Index{i}]]")));
                            self.cons(
                                o,
                                Cons::Store {
                                    key: ek,
                                    src,
                                    site,
                                    region,
                                },
                            );
                        }
                    }
                }
                let elem_index = match consts {
                    true => prim & prim::NUM != 0 && num_one.is_none(),
                    false => index,
                };
                if elem_index && self.index_store_done.insert((n, o, src, site, 1)) {
                    // A key that is one numeric literal and nothing else
                    // writes that index alone: a rest array's index slot
                    // (`store_into`), an ordinary object's own property of
                    // that name, any other holder's elements. So does the
                    // key of a run of one Number (rule REQLIT, `key_nodes`).
                    let one = self
                        .num_literal_index(n)
                        .or_else(|| self.num_run_key(n))
                        .filter(|_| prim == prim::NUM && index_strs.is_empty());
                    let ek = match one {
                        Some(i) => Key::Named(self.internal_atom(&format!("[[Index{i}]]"))),
                        None => self.elem_key(),
                    };
                    self.cons(
                        o,
                        Cons::Store {
                            key: ek,
                            src,
                            site,
                            region,
                        },
                    );
                }
                if index {
                    // `a[i] = v` may write past the end; `push` appends. At
                    // a site whose key is at most the length
                    // (`inbounds_sites`) it does not, while the key is a
                    // Number and nothing else (a key that may be anything
                    // else was not what gen compared).
                    let node = &self.nodes[n as usize];
                    let kept = self.inbounds_store
                        && (self.inbounds_sabotage || self.inbounds_sites.contains(&site))
                        && node.prim == prim::NUM
                        && node.pts.is_empty()
                        && index_strs.is_empty();
                    // A key of Numbers only: its interval against the
                    // length decides the hole (`index_hole_in`).
                    let num =
                        node.prim == prim::NUM && node.pts.is_empty() && index_strs.is_empty();
                    let (kind, c) = match (kept, num) {
                        (true, _) => (3, Cons::IndexKept),
                        (false, true) => (5, Cons::IndexHoleIn { key: n }),
                        (false, false) => (4, Cons::IndexHole),
                    };
                    if self.index_store_done.insert((n, o, src, site, kind)) {
                        self.cons(o, c);
                    }
                }
                // A key that may be no String (an object to ToPrimitive, a
                // symbol, a BigInt) keeps the any-key store; any String
                // stores under the any-String shape, which never names a
                // symbol-keyed property (`key_may_name_str`).
                // ECMA-262 7.1.19 ToPropertyKey: an object key is
                // ToPrimitive(key, string) (7.1.1): what its `@@toPrimitive` /
                // `toString` / `valueOf` returns (`to_prim_ret`; an object
                // result is no key: TypeError or the next method). It
                // stores under that result's key (this rule on that node).
                // ⊤, a marker or a token without the protocol's result keep
                // the any-key store. For every receiver (R-INSPKEY): a
                // String result never writes a symbol-keyed property such as
                // the inspect hook. In a result node, ⊤ or a marker (no
                // primitive bits: `add_top_inner`) may be a Symbol and keeps
                // the any-key store.
                let ret_node = self.to_prim_ret_nodes.contains(&n);
                let mut obj_key = false;
                if ret_node {
                    obj_key = toks.iter().any(|&t| t == TOP || self.is_marker(t));
                } else {
                    let r = self.reason("ToPropertyKey");
                    for &t in toks {
                        let ret = match t != TOP && !self.is_marker(t) {
                            true => {
                                self.implicit(
                                    t,
                                    r,
                                    crate::model::Protocol::ToPrimitive,
                                    self.thrown,
                                );
                                self.to_prim_ret.get(&t).copied()
                            }
                            false => None,
                        };
                        match ret {
                            Some(ret) => {
                                if self.to_prim_key_done.insert((ret, o, site)) {
                                    self.cons(
                                        ret,
                                        Cons::StoreIndexed {
                                            o,
                                            src,
                                            site,
                                            shape,
                                            region,
                                        },
                                    );
                                }
                            }
                            None => obj_key = true,
                        }
                    }
                }
                // Rule KEY-SYM: a key that may be a Symbol and is otherwise
                // String constants (no any-String entry) or `true`, `false`,
                // `null`, `undefined` (no Number, no BigInt, no object, not
                // ⊤) stays that Symbol or is that name (ECMA-262 7.1.19);
                // OrdinarySet (10.1.9) writes the one property: each name
                // as above, the Symbol-keyed one, which no String name
                // spells, under the any-Symbol shape (`any_symbol_shape`).
                // ORDERFIX3: OrdinarySet (10.1.9) writes the one property
                // ToPropertyKey (7.1.19) gives, so a key of several kinds
                // writes, kind by kind, what a key of each kind alone writes:
                // the Symbol part, the BigInt part (digits), the String part
                // (names, entries, the any-String shape) are separate stores,
                // never one any-key store for their union. A delta that
                // brings Symbol and String together then stores what two
                // deltas bringing them one by one store (worklist order).
                // Only an object key without a known ToPrimitive result (⊤,
                // a marker) keeps the any-key store.
                let sym_part = shape == 0 && !obj_key && prim & prim::SYMBOL != 0;
                let not_str = obj_key || (shape != 0 && prim & prim::SYMBOL != 0);
                // ECMA-262 7.1.19: a BigInt key is ToString of one: decimal
                // digits, never a non-digit name. Its store is the `DIGITS`
                // key's (`store_into`), whatever else the key holds.
                let digits = prim & prim::BIGINT != 0;
                let any =
                    not_str || (prim & prim::STR != 0 && strs_unrestricted(strs)) || any_prefix;
                // An Any store under no shape or the any-String shape (this
                // pop's or an earlier one's) is every name's.
                if shape == 0
                    && (any
                        || self.index_store_done.contains(&(n, o, src, site, 0))
                        || self.index_store_done.contains(&(n, o, src, site, 2)))
                {
                    names.clear();
                    prefixed.clear();
                }
                for (a, s) in prefixed {
                    if self.str_store_done.insert((n, o, src, site, a)) {
                        self.cons(
                            o,
                            Cons::Store {
                                key: Key::Any(s),
                                src,
                                site,
                                region,
                            },
                        );
                    }
                }
                for a in names {
                    if self.str_store_done.insert((n, o, src, site, a)) {
                        self.cons(
                            o,
                            Cons::Store {
                                key: Key::Named(a),
                                src,
                                site,
                                region,
                            },
                        );
                    }
                }
                let (kind, shape) = match shape == 0 && !not_str {
                    true => (2, self.any_string_shape()),
                    false => (0, shape),
                };
                // Rule SYM-ID (DECISIONS 243 (6)): Symbols of known identity
                // (`Model::known_syms`) write the properties those keys name
                // (10.1.9 OrdinarySet: property P only), one named store
                // each; one of unknown identity, the any-Symbol shape.
                let sym_ids = match sym_part {
                    true => self.known_syms(n),
                    false => None,
                };
                if let Some(atoms) = sym_ids {
                    for a in atoms {
                        if self.str_store_done.insert((n, o, src, site, a)) {
                            self.cons(
                                o,
                                Cons::Store {
                                    key: Key::Named(a),
                                    src,
                                    site,
                                    region,
                                },
                            );
                        }
                    }
                } else if sym_part {
                    if self.index_store_done.insert((n, o, src, site, 6)) {
                        if self.prov.is_some()
                            && crate::provenance::env("PERRY_FACTS_WHY_SYMREAD").is_some()
                        {
                            eprintln!(
                                "WHY SYMSTORE n{n} [{}|{}] obj=t{o} src=n{src} syms={} work={}",
                                self.labels.get(n as usize).copied().unwrap_or("?"),
                                self.why_fn(n),
                                self.nodes[n as usize].syms,
                                self.work.get()
                            );
                        }
                        let key = Key::Any(self.any_symbol_shape());
                        self.cons(
                            o,
                            Cons::Store {
                                key,
                                src,
                                site,
                                region,
                            },
                        );
                    }
                }
                if digits {
                    if self.index_store_done.insert((n, o, src, site, 5)) {
                        let key = self.digits_key();
                        self.cons(
                            o,
                            Cons::Store {
                                key,
                                src,
                                site,
                                region,
                            },
                        );
                    }
                }
                if any && self.index_store_done.insert((n, o, src, site, kind)) {
                    // Diagnostic (off: one flag read): why a store keeps the any key.
                    if shape == 0 && crate::derive::why_indexed() {
                        let f = self
                            .stores
                            .get(site as usize)
                            .and_then(|x| self.funcs.get(x.func as usize))
                            .map_or("?", |f| f.name.as_str());
                        let nd = &self.nodes[n as usize];
                        eprintln!(
                            "WHY_ANYKEY {f} site={site} key={n} prim={:#x} strs_top={} dropped={} toks={:?}",
                            prim,
                            strs_unrestricted(strs),
                            nd.dropped(),
                            toks.iter()
                                .take(4)
                                .map(|&t| self.tok_name(t))
                                .collect::<Vec<_>>()
                        );
                    }
                    self.cons(
                        o,
                        Cons::Store {
                            key: Key::Any(shape),
                            src,
                            site,
                            region,
                        },
                    );
                }
            }
            Cons::AccessorKeyed { holder, f, setter } => {
                for k in self.keyed_names(n, f, 2 + setter as u8) {
                    let key = k.unwrap_or_else(|| self.atom(crate::STAR_KEY));
                    self.cons(
                        f,
                        Cons::Accessor {
                            holder,
                            key,
                            setter,
                        },
                    );
                }
            }
            _ => unreachable!(),
        }
    }
}
