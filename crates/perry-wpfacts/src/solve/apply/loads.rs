//! Rules that need no flow, plain and forwarded loads, and own-key reads.

use super::*;

impl Model {
    pub(super) fn apply_loads(&mut self, n: NodeId, c: &Cons, toks: Tokens<'_>, prim: u16) {
        let pv = self.prov.is_some();
        match *c {
            // An observation for the value-record derive: no flow.
            Cons::Identity { .. } | Cons::Detached => {}
            // `k in o`: no flow on an ordinary object; OrdinaryHasProperty
            // (10.1.7.1 step 3) goes on with parent.[[HasProperty]]: the same
            // rule on the object's prototype closure (once per object, key
            // and key node), where a Proxy runs its `has` trap (rule
            // PXCHAIN, `solve/proxy.rs`). The closure holds every link, so
            // its ordinary links add nothing.
            Cons::HasProp { key, idx, dst } => {
                if !self.chain_has_nodes.contains(&n) {
                    for &t in toks {
                        if t != TOP && self.chain_has_done.insert((t, key, idx)) {
                            let cp = self.cp(t);
                            self.chain_has_nodes.insert(cp);
                            self.cons(
                                cp,
                                Cons::HasProp {
                                    key,
                                    idx,
                                    dst: NO_NODE,
                                },
                            );
                        }
                    }
                }
                if dst != NO_NODE {
                    for &t in toks {
                        self.has_prop_result(t, key, dst);
                    }
                }
            }
            // Rule PXCHAIN: only a Proxy in the closure acts (`proxy_apply`).
            Cons::ChainSet { .. } | Cons::ChainRecv { .. } => {}
            // Rule PXDEFINE: an ordinary object's definition is the store
            // itself; only a Proxy runs a trap (`proxy_apply`).
            Cons::DefineOwn { .. } => {}
            // Rule PXRECV: a Proxy's forward to the ordinary objects of its
            // target, with the original receiver (a Proxy target: `proxy_apply`).
            Cons::FwdLoad {
                key,
                idx,
                dst,
                recv,
            } => {
                for &q in toks {
                    self.prov_tok(pv, q);
                    if idx == NO_NODE {
                        self.load_from(recv, q, key, dst);
                    } else {
                        self.idx_load_from(recv, idx, q, dst, 0, false, false);
                    }
                }
            }
            Cons::FwdStore {
                key,
                src,
                site,
                region,
                recv,
            } => {
                self.store_at = Some(n);
                self.store_region = Some(region);
                self.store_recv = Some(recv);
                for &q in toks {
                    self.prov_tok(pv, q);
                    self.store_into(q, key, src, site);
                }
                self.store_at = None;
                self.store_region = None;
                self.store_recv = None;
            }
            // `Object.hasOwn(o, k)` and kin: no flow on an ordinary object (a
            // Proxy's `getOwnPropertyDescriptor` trap: `solve/proxy.rs`).
            Cons::OwnProp { .. } => {}
            // Rule PXINV: only a Proxy acts (`proxy_apply`).
            Cons::DeleteIdx { .. } | Cons::Meta { .. } => {}
            Cons::Load { key, dst } => {
                // The token loop (⊤ first) runs before the primitive load, so a ⊤
                // receiver's read keeps the receiver's own root cause instead of being
                // booked to the String/Number/Boolean.prototype chain it also reads.
                for &t in toks {
                    self.prov_tok(pv, t);
                    self.load_from(t, t, key, dst);
                }
                if prim != 0 {
                    self.with_b(|m| builtins::prim_load(m, prim, key, dst));
                }
            }
            Cons::ProtoKey { key, dst } => {
                for &t in toks {
                    self.prov_tok(pv, t);
                    self.proto_key(t, key, dst);
                }
                if prim != 0 {
                    let r = self.proto_key_relay(key, dst);
                    let pa = self.atom("prototype");
                    self.with_b(|m| builtins::prim_load(m, prim, Key::Named(pa), r));
                }
            }
            Cons::CjsPublish { dst } => {
                self.add_prim(dst, prim);
                let marker = self.atom("__perry_cjs_record");
                let ea = self.atom("exports");
                for &t in toks {
                    let record = matches!(self.toks[t as usize], TokKind::Obj(tm, _)
                        if self.tmpls[tm as usize].birth_keys.contains(&marker));
                    if record {
                        self.load_from(t, t, Key::Named(ea), dst);
                    } else {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::LenIndex { lo, hi } => {
                // An index store's rule comes with its `Cons::Store`, which
                // records the event; `pop` and a generic permutation have
                // only this rule (`held_lengths`).
                let at = match self.len_index_sites.get(&n) {
                    _ if self.len_index_stores.contains(&n) => None,
                    Some(&site) => Some(site),
                    None => Some(u32::MAX),
                };
                for &t in toks {
                    if let Some(at) = at {
                        self.len_event_through(t, at, false, n);
                    }
                    self.arr_len_index(t, Iv { lo, hi, nz: false });
                }
            }
            Cons::LenPermuted { t } => self.arr_len_permuted_check(n, t),
            Cons::IndexHole => {
                for &t in toks {
                    self.mark_hole(t);
                }
            }
            Cons::IndexHoleIn { key } => {
                for &t in toks {
                    self.index_hole_in(t, key);
                }
            }
            Cons::IndexKept => {
                for &t in toks {
                    self.index_kept(t);
                }
            }
            Cons::MapEntryAt { value, dst } => {
                let ek = self.elem_key();
                for &t in toks {
                    self.prov_tok(pv, t);
                    if self.keyed_collection(t) {
                        let part = match value {
                            true => self.map_vals(t),
                            false => self.map_keys(t),
                        };
                        self.edge(part, dst);
                    } else {
                        self.load_from(t, t, ek, dst);
                    }
                }
                if prim != 0 {
                    self.with_b(|m| builtins::prim_load(m, prim, ek, dst));
                }
            }
            Cons::OwnValues { dst } => {
                self.add_prim(dst, prim & prim::STR);
                for &t in toks {
                    self.own_values_of(t, dst);
                }
            }
            Cons::OwnKeys { dst } => {
                // Rule STR-KEYS: a String's own enumerable keys are its
                // index names (10.4.3.3), never a member name.
                if prim & prim::STR != 0 {
                    let set = self.string_own_key_strs(false);
                    self.add_s(dst, &[], prim::STR, set);
                }
                for &t in toks {
                    self.own_keys_of(t, dst);
                }
            }
            Cons::OwnNames { dst } => {
                // Rule STR-KEYS: a String's own names, its index names
                // and `length` (10.4.3.3).
                if prim & prim::STR != 0 {
                    let set = self.string_own_key_strs(true);
                    self.add_s(dst, &[], prim::STR, set);
                }
                for &t in toks {
                    self.own_names_of(t, dst);
                }
            }
            // R1: a for-in run's one key (`key_nodes`): the descriptor of
            // that own property only (20.1.2.8, 10.1.5.1
            // OrdinaryGetOwnProperty), the own-only read of `key`.
            Cons::OwnDescValues { dst, key } if self.key_nodes.contains_key(&key) => {
                let a = self.key_nodes[&key];
                if prim & prim::STR != 0 {
                    self.prim_own_load(prim::STR, Key::Named(a), dst);
                }
                for &t in toks {
                    self.idx_own_load_tok(key, t, dst, 0, false);
                }
            }
            Cons::OwnDescValues { dst, .. } => {
                // A String's own properties: its characters and `length`.
                if prim & prim::STR != 0 {
                    self.add_prim(dst, prim::STR | prim::NUM);
                }
                for &t in toks {
                    self.own_values_of(t, dst);
                    let fun = matches!(
                        self.toks[t as usize],
                        TokKind::Func(..)
                            | TokKind::ClassObj(_)
                            | TokKind::Bound(_)
                            | TokKind::BuiltinFn(_)
                    );
                    if fun {
                        // `name` (a String) and `length` (a Number).
                        self.add_prim(dst, prim::STR | prim::NUM);
                    }
                    // The own properties only (20.1.2.8 -> 10.1.5.1
                    // OrdinaryGetOwnProperty), no [[Get]] up the chain:
                    // neither an inherited value nor an accessor there
                    // (`Function.prototype`'s `caller` / `arguments`, the
                    // realm's `__proto__` getter) runs with `t` as `this`.
                    // A function's own properties are `name`, `length`
                    // (above) and its fields (a function's `prototype`, a
                    // class's statics: the own fields a computed key reads);
                    // a builtin namespace's and `Object.prototype`'s are
                    // also the members the realm declares on it.
                    if fun {
                        let own = self.key_fields(t, Key::any());
                        self.edge(own, dst);
                    }
                    // A host object the realm declares with every own
                    // property (`console`) owns exactly those and the
                    // program's fields (`own_values_of`): no read up its
                    // chain (`Object.prototype`'s members are not its own).
                    let declared = match self.toks[t as usize] {
                        TokKind::Builtin(ns) => crate::builtins::realm_declares_own_props(ns),
                        _ => false,
                    };
                    if !declared
                        && matches!(self.toks[t as usize], TokKind::ObjectProto | TokKind::Builtin(_))
                    {
                        self.load_from(t, t, Key::any(), dst);
                    }
                    // A RegExp's own data property `lastIndex` (22.2.3.1
                    // RegExpAlloc, a Number from birth; `regexp_last_index`)
                    // and whatever the program stored there.
                    let li = self.atom("lastIndex");
                    if self.regexp_last_index(t, li) {
                        self.add_prim(dst, prim::NUM);
                        let f = self.field_r(t, li);
                        self.edge(f, dst);
                    }
                }
            }
            Cons::Store {
                key,
                src,
                site,
                region,
            } => {
                self.store_at = Some(n);
                self.store_region = Some(region);
                for &t in toks {
                    self.prov_tok(pv, t);
                    self.store_into(t, key, src, site);
                }
                self.store_at = None;
                self.store_region = None;
            }
            _ => unreachable!(),
        }
    }
}
