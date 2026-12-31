//! Computed-key definitions, deletions and stores.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_keyed_store(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::DefineAnyKey { .. } => {
                let d = self.define_any(c).expect("a computed define");
                self.define_by_property_key(d, c);
            }
            Cons::DefineKeyed {
                o,
                reason,
                accessor,
                en,
            } => {
                for k in self.keyed_names(n, KeyedRule::Define { o, accessor, en }) {
                    let dk = k.unwrap_or_else(|| self.atom(crate::STAR_KEY));
                    self.define_on.insert((o, dk, !accessor));
                    match k {
                        Some(key) => self.cons(
                            o,
                            Cons::DefineKey {
                                key,
                                data: !accessor,
                                reason,
                                en,
                            },
                        ),
                        None => self.cons(
                            o,
                            Cons::Hard {
                                kind: Hard::E5DefineProperty,
                                reason,
                            },
                        ),
                    }
                }
            }
            Cons::DeleteKeyed {
                o,
                reason,
                enum_subject,
            } => self.delete_keyed(n, o, reason, enum_subject),
            Cons::MapKeyed { t, node, get } => {
                let keys: Vec<Tok> = toks.iter().copied().collect();
                self.map_keyed(n, t, node, get, &keys)
            }
            Cons::DeleteEnum { reason } => {
                for &t in toks {
                    if t != TOP && builtins::global_object(self, t) {
                        self.delete_global_enum(t, reason);
                    } else {
                        self.mark_hard(t, Hard::E7Delete, reason);
                    }
                }
            }
            Cons::DeleteSym { reason } => {
                for &t in toks {
                    self.mark_hard_walk(t, Hard::E7Delete, reason, true, false);
                }
            }
            Cons::DeleteEnumWhen { t, key, reason } => {
                if !toks.is_empty() || prim != 0 {
                    match key {
                        Some(a) => self.delete_global_key(t, a),
                        None => {
                            self.mark_hard(t, Hard::E7Delete, reason);
                        }
                    }
                }
            }
            Cons::StoreKeyed {
                o,
                src,
                site,
                subj,
                region,
                copy,
            } => {
                let copy = copy.get();
                let rule = KeyedRule::Store { o, src, site };
                // FORIN1: a key that holds String constants only (a shared
                // for-in run over the keys `for_in_keys` lists,
                // `for_in_named_run`) is one of them: a named store per
                // constant, made as constants arrive. A key that turns any
                // String later takes the rule below, and so does one holding
                // a solver spelling (`const_str_key`): the any-String entry
                // of a reflective key (`reflective_key_strs`) names every
                // key, not the one its spelling is.
                let ks = self.nodes[n as usize].strs;
                if !self.key_nodes.contains_key(&n) && self.const_str_key(n) {
                    // R-SUBSTR-SPAN: each member (listed).
                    let ks = self.flat_strs(ks);
                    for i in 0..self.str_atoms(ks).len() {
                        let a = self.str_atoms(ks)[i];
                        if self.keyed_named.insert((n, rule, a)) {
                            if self.forin_self_named(n, a, subj, o, src, site, copy) {
                                continue;
                            }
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
                } else if let Some(k) = self.keyed_once(n, rule) {
                    // The key of a for-in run is a String: EnumerateObjectProperties
                    // never returns a Symbol key (ECMA-262 14.7.5.9, 14.7.5.10).
                    // An unknown one stores under the keys the subject
                    // enumerates (ENUM3), or else under the any-String shape,
                    // which never names a symbol-keyed property (`key_may_name_str`).
                    match k {
                        Some(a) if self.forin_self_named(n, a, subj, o, src, site, copy) => {}
                        Some(a) => self.cons(
                            o,
                            Cons::Store {
                                key: Key::Named(a),
                                src,
                                site,
                                region,
                            },
                        ),
                        None if subj != NO_NODE => {
                            let store = |copy: Option<crate::model::SameKey>| {
                                let copy = copy.map(|key| SameCopy {
                                    idx: n,
                                    key,
                                    origin: None,
                                });
                                Cons::enum_key_store(o, src, site, None, copy)
                            };
                            self.cons(subj, store(copy));
                            // The path can change after enumeration. Use the
                            // same ordinary read as the RHS when F-A opens.
                            if let Some(mut key) = copy
                                && let Some(gate) = key.path_gate
                            {
                                key.enumerable = false;
                                self.cons(gate, store(Some(key)));
                            }
                        }
                        None => self.enum_key_any(o, src, site),
                    }
                }
            }
            Cons::EnumKeyStore {
                o, src, site, from, ..
            } => match (c.same_copy(), from.get()) {
                // R-FORIN-SELF: the part of `X[k] = f(X[k])` that `f` hands
                // back, in the object it was read from.
                (Some(copy), None)
                    if self.enum_self_sites.contains(&site)
                        && !self.enum_pair_of.contains_key(&o) =>
                {
                    self.forin_self_copy(o, site, copy, toks, prim)
                }
                (Some(copy), from) => self.forin_copy_store(o, site, from, copy, toks, prim),
                (None, None)
                    if self.enum_self_sites.contains(&site)
                        && !self.enum_pair_of.contains_key(&o) =>
                {
                    self.enum_pair_store(o, src, site, toks, prim)
                }
                (None, from) => self.enum_key_store(o, src, site, from, toks, prim),
            },
            Cons::EnumKeyAny { o, src, site } => {
                if !toks.is_empty() || prim != 0 {
                    if super::own_read::enum_diag() {
                        self.enum_diag_any(n, site, toks);
                    }
                    self.enum_key_any(o, src, site);
                }
            }
            _ => unreachable!(),
        }
    }
}
