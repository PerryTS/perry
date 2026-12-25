//! Rule R-SHARED-RELAY (stores): receivers that hold the same interned set
//! of objects and are stored into at one site under one key share one
//! application of the store.
//!
//! A store `o[k] = v` is applied once per object of its receiver (ECMA-262
//! 13.15.2 step 1.e PutValue, 10.1.9 [[Set]]). Many receiver nodes hold the
//! same set (the instances of a call-heavy function all see one family of
//! objects), and each of them repeats `store_into` for every object of the
//! set with a source of its own. The relay does that work once: the name
//! (set, key, site, throw region) gets a node X, `store_into(t, key, X,
//! site)` runs once for every relay object `t` of the set, and each use
//! is the single edge `src -> X`.
//!
//! INVARIANT (why no fact changes). A use differs from the direct
//! application in the source node alone:
//! - the site is in the name, so every writer record `store_into` keeps by
//!   site (`writers`, `class_writers`, `proto_writers`, `any_writers`,
//!   `any_writer_objs`, `builtin_property_writes`, `native_missing`,
//!   `arg_stores`, `rooted_store`, the birth / constructor phase, the define
//!   attributes) is the record of that user's own site;
//! - the region is in the name, so what the store throws reaches the
//!   user's region;
//! - the set is in the name and an interned set never changes
//!   (`SetTable`): a receiver that grows applies its next tokens under the
//!   grown set's name, whose relay is made from that whole set. Every
//!   source on X came from a receiver that holds all of X's objects;
//! - for a relay object the source is only ever the tail of an edge or
//!   the member of a join (`relay_tok` names the objects for which that
//!   holds): the field's value is the union of the sources either way;
//! - the counts of store applications (`adds_keys`, `adds_named`,
//!   `adds_by_key`) are those of the direct solve: the relay's own run is
//!   taken back and each use replays the counts of its own tokens.
//!
//! Every other object of the set (an Array, a function, a class object, a
//! prototype, a Proxy, a builtin, a native-born or declared object, a
//! marker) is stored into directly by every user, and a set that holds
//! the unknown value has no relay.
//! `PERRY_FACTS_SABOTAGE=storerelay`: off, every application is direct.

use super::*;

impl Model {
    /// An object whose store reads its source as a value only: an ordinary
    /// program object (a class instance, an object literal, an
    /// `Object.create` result). A declared object runs a declared setter per
    /// store (`declared_setter_store`), an Array records the receiver node of
    /// each store (`len_event`), a marker hands the source to its readers by
    /// node, a native-born object to foreign code.
    fn relay_tok(&self, t: Tok) -> bool {
        if t == TOP {
            return false;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return false;
        };
        matches!(
            self.tmpls[tm as usize].kind,
            TmplKind::Class { .. } | TmplKind::Lit { .. } | TmplKind::ObjCreate { .. }
        ) && !self.is_native_value(t)
            && !self.is_marker(t)
            && !self.is_arr(t)
            && !self.is_array_like(t)
            && !self.typed_array_elements(t)
            && !builtins::global_object(self, t)
            && !self.contract_recv.contains_key(&t)
            && !self.param_marker.contains_key(&t)
    }

    /// `store_into` counted a store application (`kind` 0: a named key, 1: a
    /// computed key, 2: a Number key) while a relay is made.
    #[inline]
    pub(crate) fn relay_count(&mut self, kind: u8, tm: TmplId, a: Atom) {
        let cur = self.store_relay_cur;
        if let Some(r) = self.store_relay_rec.as_mut() {
            r.push((cur, kind, tm, a));
        }
    }

    fn relay_recount(&mut self, kind: u8, tm: TmplId, a: Atom, up: bool) {
        let bump = |v: &mut u32| match up {
            true => *v += 1,
            false => *v -= 1,
        };
        bump(self.adds_keys.entry(tm).or_default());
        if kind == 0 {
            bump(self.adds_named.entry((tm, a)).or_default());
        }
        if kind != 1 {
            bump(self.adds_by_key.entry(tm).or_default());
        }
    }

    /// Rule R-SHARED-RELAY: the application of store (`key`, `src`, `site`,
    /// `region`) to the new tokens `toks` of receiver node `n`, through the
    /// relay of its name. `false`: nothing was done, the caller applies it
    /// directly (always exact).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn store_relayed(
        &mut self,
        n: NodeId,
        key: Key,
        src: NodeId,
        site: SiteId,
        region: NodeId,
        toks: Tokens<'_>,
        pv: bool,
    ) -> bool {
        if self.store_relay_sabotage || toks.len() < 2 || self.aborted || self.work_exceeded() {
            return false;
        }
        // A clause's rules are its own, an inert body's edges wait for its
        // activation, an alias store and a forwarded store name another
        // receiver, another unit's store is not this program's.
        if self.clause.is_some()
            || self.gen_inert(self.cur_fn)
            || self.objproto_alias
            || self.store_recv.is_some()
            || self.other_units_store == Some(n)
        {
            return false;
        }
        // An observation node feeds observation nodes only; an escape
        // walk's source is known by its node; `__proto__` is no data key.
        if self.nodes[src as usize].obs
            || self.nodes[n as usize].obs
            || self.esc_walk_nodes.contains(&src)
            || self.is_proto_key(key)
        {
            return false;
        }
        let Some(id) = self.nodes[n as usize].pts.set_id() else {
            return false;
        };
        let name = (id, key, site, region);
        let made = match self.store_relays.get(&name) {
            None => None,
            Some(StoreRelay::Never) => return false,
            Some(StoreRelay::First) => Some(NO_NODE),
            Some(StoreRelay::Made { x, .. }) => Some(*x),
        };
        let x = match made {
            // The first application of a name is direct: most names are
            // applied once.
            None => {
                self.store_relays.insert(name, StoreRelay::First);
                return false;
            }
            Some(x) if x != NO_NODE => x,
            Some(_) => {
                let mut all: Vec<Tok> = Vec::new();
                self.nodes[n as usize].pts.members_into(&mut all);
                // A store into the unknown value reads the receiver node.
                if all.contains(&TOP) {
                    self.store_relays.insert(name, StoreRelay::Never);
                    return false;
                }
                let x = self.node_l("store-relay");
                self.store_relay_rec = Some(Vec::new());
                all.retain(|&t| self.relay_tok(t));
                all.sort_unstable();
                for &t in &all {
                    self.store_relay_cur = t;
                    self.prov_tok(pv, t);
                    self.store_into(t, key, x, site);
                }
                let mut counts = self.store_relay_rec.take().unwrap_or_default();
                // The relay's run is no user's application.
                for &(_, k, tm, a) in &counts {
                    self.relay_recount(k, tm, a, false);
                }
                counts.sort_unstable();
                self.store_relays.insert(
                    name,
                    StoreRelay::Made {
                        x,
                        covered: all.into_boxed_slice(),
                        counts: counts.into_boxed_slice(),
                    },
                );
                self.store_relay_made += 1;
                x
            }
        };
        self.store_relay_uses += 1;
        self.edge(src, x);
        let mut direct: Vec<Tok> = Vec::new();
        let mut replay: Vec<(u8, TmplId, Atom)> = Vec::new();
        // An object the relay did not store into (it was no relay object
        // when the relay was made), and one that is none any more, are
        // stored into directly.
        if let Some(StoreRelay::Made {
            covered, counts, ..
        }) = self.store_relays.get(&name)
        {
            for &t in toks {
                if covered.binary_search(&t).is_err() || !self.relay_tok(t) {
                    direct.push(t);
                    continue;
                }
                let i = counts.partition_point(|e| e.0 < t);
                replay.extend(
                    counts[i..]
                        .iter()
                        .take_while(|e| e.0 == t)
                        .map(|e| (e.1, e.2, e.3)),
                );
            }
        }
        for (k, tm, a) in replay {
            self.relay_recount(k, tm, a, true);
        }
        for t in direct {
            if self.past_work_bound() {
                break;
            }
            self.prov_tok(pv, t);
            self.store_into(t, key, src, site);
        }
        true
    }
}
