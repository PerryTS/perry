//! Rules that need no flow, plain and forwarded loads, and own-key reads.

use super::*;
use crate::solve::own_read::IdxMode;
use crate::solve::store_relay::RelayedStore;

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
                // The shared (observation) body answers only (rule R-OBS-IN,
                // `sum_skip`): the trap runs in the runs.
                let obs = self.sum.ready && self.nodes[n as usize].obs;
                if !obs && !self.chain_has_nodes.contains(&n) {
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
                ..
            } => {
                for &q in toks {
                    self.prov_tok(pv, q);
                    if idx == NO_NODE {
                        self.load_from(recv, q, key, dst);
                    } else {
                        self.idx_load_from(
                            recv,
                            idx,
                            q,
                            dst,
                            0,
                            IdxMode {
                                enumerable: false,
                                kept: false,
                            },
                        );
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
            Cons::Load { key, dst, .. } | Cons::ExportsLoad { key, dst, .. } => {
                // R-EXPORTS-KEY: an exports literal's key the read is tied to
                // is present while `exports_sure` holds (`load_from`).
                let saved = self.exports_load;
                self.exports_load = matches!(c, Cons::ExportsLoad { .. }).then_some((key, dst));
                // The token loop (⊤ first) runs before the primitive load, so a ⊤
                // receiver's read keeps the receiver's own root cause instead of being
                // booked to the String/Number/Boolean.prototype chain it also reads.
                // Rule R-SHARED-RELAY: receivers of one set share the own
                // fields of a key (`load_relay_edge`).
                let relay = self.load_relay_begin(n, dst, toks);
                for &t in toks {
                    // BOUND1 R-WORK: one receiver's load charges its own
                    // steps (field and chain nodes, edges, visits) past the
                    // replay's one per token, so the bound is checked per
                    // receiver (WBOUND).
                    if self.past_work_bound() {
                        self.load_relay_end(relay);
                        self.exports_load = saved;
                        return;
                    }
                    self.prov_tok(pv, t);
                    self.load_from(t, t, key, dst);
                }
                self.load_relay_end(relay);
                self.exports_load = saved;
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
            Cons::RestLen { lo, hi } => {
                for &t in toks {
                    self.rest_len_join(t, Iv::int(lo, hi));
                }
            }
            Cons::LenPermuted { t } => self.arr_len_permuted_check(n, t),
            Cons::CopyLen { out } => self.arr_copy_len_check(n, out),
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
            Cons::OwnValues { dst, .. } => {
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
            Cons::OwnDescriptor {
                key,
                fields: [value, get, set],
            } => {
                let key = key.unwrap_or(Key::any());
                if prim & prim::STR != 0 {
                    self.prim_own_load(prim::STR, key, value);
                }
                for &t in toks {
                    self.descriptor_holder(t, key, [value, get, set]);
                }
            }
            Cons::OwnDescs { map, rest, dst } => {
                let toks: Vec<Tok> = toks.iter().copied().collect();
                self.own_descs(&toks, prim, map, rest, dst);
            }
            Cons::Store {
                key,
                src,
                site,
                region,
            } => {
                self.store_at = Some(n);
                self.store_region = Some(region);
                // Rule R-SHARED-RELAY: one application per (object, key, site,
                // region), each further one an edge (`store_relayed`).
                if !self.store_relayed(
                    n,
                    RelayedStore {
                        key,
                        src,
                        site,
                        region,
                    },
                    toks,
                    pv,
                ) {
                    for &t in toks {
                        // BOUND1 R-WORK: the bound per receiver (WBOUND).
                        if self.past_work_bound() {
                            break;
                        }
                        self.prov_tok(pv, t);
                        self.store_into(t, key, src, site);
                    }
                }
                self.store_at = None;
                self.store_region = None;
            }
            _ => unreachable!(),
        }
    }
}
