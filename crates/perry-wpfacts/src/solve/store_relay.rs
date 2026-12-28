//! Rule R-SHARED-RELAY (stores): receivers that hold the same objects and
//! are stored into at one site under one key share one application of the
//! store per object.
//!
//! A store `o[k] = v` is applied once per object of its receiver (ECMA-262
//! 13.15.2 step 1.e PutValue, 10.1.9 [[Set]]). Many receiver nodes hold the
//! same objects (the instances of a call-heavy function all see one family
//! of objects), and each of them repeats `store_into` for every object with
//! a source of its own: receivers x objects x values. The relay does that
//! work once: a node X of the name (key, site, throw region) is stored into
//! each object it covers by one `store_into(t, key, X, site)`, and a
//! receiver that uses X is the single edge `src -> X`.
//!
//! INVARIANT: every user of a relay (a receiver node whose source is on X)
//! holds every object X covers. The objects may arrive one at a time:
//! - join: a receiver becomes a user only when its set holds all covered
//!   objects;
//! - grow: an object no relay covers is added to a relay only when every
//!   user of the relay holds it;
//! - an object for which a check fails is stored into directly, with the
//!   receiver's own source: that is always exact.
//!
//! Why no fact changes. A receiver's rule is applied to every object its
//! node holds, so the direct solve stores each source of X into each
//! covered object too. It differs from the relay in the source node alone:
//! - the site is in the name, so every writer record `store_into` keeps by
//!   site (`writers`, `class_writers`, `proto_writers`, `any_writers`,
//!   `any_writer_objs`, `builtin_property_writes`, `native_missing`,
//!   `arg_stores`, `rooted_store`, the birth / constructor phase, the define
//!   attributes) is the record of that user's own site;
//! - the region is in the name, so what the store throws reaches the
//!   user's region;
//! - for a relay object the source is only ever the tail of an edge or
//!   the member of a join (`relay_tok` names the objects for which that
//!   holds): the field's value is the union of the sources either way;
//! - the counts of store applications (`adds_keys`, `adds_named`,
//!   `adds_by_key`) are those of the direct solve: the relay's store into
//!   an object is the application of the user that brought it, each other
//!   user replays its counts.
//!
//! A node's set only grows, except that a node with the unknown value drops
//! the objects that escaped (`prune_beside_top`): such a node joins and
//! grows no relay, and an object it dropped is not one it holds.
//!
//! No relay is made before the summaries are built (`Summaries::ready`): a
//! summary copies the edges of its function's nodes into every run, and a
//! copied edge into X would be a source whose receiver was never asked. By
//! then no clause and no inert body is being generated either: the reach
//! mask of an edge (rule M1) is read by the summaries only.
//!
//! Every other object of the set (an Array, a function, a class object, a
//! prototype, a Proxy, a builtin, a native-born or declared object, a
//! marker) is stored into directly by every user.
//! `PERRY_FACTS_SABOTAGE=storerelay`: off, every application is direct;
//! `storerelay-*`: `Model::store_relay_sabotage`.

use super::*;

impl Model {
    /// The node of a relay. The direct solve has no such node: each source's
    /// value goes from the source to the relay's targets. So the relay is
    /// no place of the program and adds nothing of its own:
    /// - the uses of its value are the uses of its targets (`zs_known`);
    /// - it holds the join of its sources' intervals and widens nothing
    ///   (`Node::relay`): a target joins what its sources bring;
    /// - a pass that asks which nodes hold a value passes over it
    ///   (`Model::value_holders`). A pass that follows the copy edges needs
    ///   nothing: they lead through the relay to the same nodes.
    ///
    /// `plain`: the negative control, an ordinary node.
    pub(crate) fn relay_node(&mut self, label: &'static str, plain: bool) -> NodeId {
        let x = self.node_l(label);
        if !plain {
            let node = &mut self.nodes[x as usize];
            node.set_shared_relay(true);
            node.set_relay(true);
            node.set_zs_known(true);
        }
        x
    }

    /// The nodes that hold a value for the program: every node but the
    /// relays (`relay_node`), whose values their sources and targets hold.
    /// A relay with a rule of its own is one of them: the rule (an escape)
    /// is the one the direct solve gives each source.
    pub(crate) fn value_holders(&self) -> impl Iterator<Item = (usize, &Node)> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| !node.shared_relay() || !node.cons.is_empty())
    }

    /// An object whose store reads its source as a value only: an ordinary
    /// program object (a class instance, an object literal, an
    /// `Object.create` result). A declared object runs a declared setter per
    /// store (`declared_setter_store`), an Array records the receiver node of
    /// each store (`len_event`), a marker hands the source to its readers by
    /// node, a native-born object to foreign code.
    pub(super) fn relay_tok(&self, t: Tok) -> bool {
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
    /// computed key, 2: a Number key) while a relay is stored into an object.
    #[inline]
    pub(crate) fn relay_count(&mut self, kind: u8, tm: TmplId, a: Atom) {
        if let Some(r) = self.store_relay_rec.as_mut() {
            r.push((kind, tm, a));
        }
    }

    fn relay_recount(&mut self, kind: u8, tm: TmplId, a: Atom) {
        let bump = |v: &mut u32| *v += 1;
        bump(self.adds_keys.entry(tm).or_default());
        if kind == 0 {
            bump(self.adds_named.entry((tm, a)).or_default());
        }
        if kind != 1 {
            bump(self.adds_by_key.entry(tm).or_default());
        }
    }

    /// Rule R-SHARED-RELAY: is receiver node `n` a user of relay `r`, or may
    /// it become one (it holds every object the relay covers)?
    fn relay_join(&mut self, r: &mut StoreRelay, n: NodeId) -> bool {
        // R-WORK: the probes are the work.
        self.charge_step(1);
        if r.is_user.contains(&n) {
            return true;
        }
        let own = &self.nodes[n as usize].pts;
        // The same interned set as a user's: no look at the objects.
        let holds = self.nodes[r.users[0] as usize].pts.covered_by(own)
            || self.store_relay_sabotage == 3
            || (own.len() >= r.covered.len() && {
                self.charge_step(r.covered.len() as u64);
                let own = &self.nodes[n as usize].pts;
                r.covered.iter().all(|&t| own.contains_tok(t))
            });
        if holds {
            r.users.push(n);
            r.is_user.insert(n);
        }
        holds
    }

    /// Rule R-SHARED-RELAY: takes from `fresh` the objects that some user of
    /// relay `r` does not hold, into `direct`.
    fn relay_growth(
        &mut self,
        r: &StoreRelay,
        n: NodeId,
        fresh: &mut Vec<Tok>,
        direct: &mut Vec<Tok>,
    ) {
        if self.store_relay_sabotage == 2 {
            return;
        }
        for &u in r.users.iter().filter(|&&u| u != n) {
            if fresh.is_empty() {
                return;
            }
            self.charge_step(1);
            let own = &self.nodes[n as usize].pts;
            if own.covered_by(&self.nodes[u as usize].pts) {
                continue;
            }
            self.charge_step(fresh.len() as u64);
            let theirs = &self.nodes[u as usize].pts;
            fresh.retain(|&t| {
                let holds = theirs.contains_tok(t);
                if !holds {
                    direct.push(t);
                }
                holds
            });
        }
    }

    /// Rule R-SHARED-RELAY: the application of store (`key`, `src`, `site`,
    /// `region`) to the new tokens `toks` of receiver node `n`, through the
    /// relays of its name. `false`: nothing was done, the caller applies it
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
        let sab = self.store_relay_sabotage;
        // `store_relay_rec`: a rule that fires inside a relay's own store.
        if sab == 1 || self.aborted || self.work_exceeded() || self.store_relay_rec.is_some() {
            return false;
        }
        // Before the summaries are built an edge of a body is copied into
        // its runs. An alias store and a forwarded store name another
        // receiver, another unit's store is not this program's.
        if (!self.sum.ready && sab != 4)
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
        // A store into the unknown value reads the receiver node, and this
        // node's set may lose objects.
        if self.nodes[n as usize].pts.contains_tok(TOP) {
            return false;
        }
        let name = match sab {
            6 => (key, site, NO_NODE),
            7 => (key, 0, region),
            _ => (key, site, region),
        };
        let st = self.store_relays.entry(name).or_default();
        // The first receiver node of a name is applied directly: most names
        // have one.
        if st.relays.is_empty() && *st.first.get_or_insert(n) == n {
            return false;
        }
        let mut st = std::mem::take(st);
        let mut direct: Vec<Tok> = Vec::new();
        let mut fresh: Vec<Tok> = Vec::new();
        // The relays asked so far: is `n` a user?
        let mut asked: Vec<(u32, bool)> = Vec::new();
        for &t in toks {
            if !self.relay_tok(t) && !(sab == 5 && t != TOP) {
                direct.push(t);
                continue;
            }
            let Some(&r) = st.of_tok.get(&t) else {
                fresh.push(t);
                continue;
            };
            let user = match asked.iter().find(|e| e.0 == r) {
                Some(e) => e.1,
                None => {
                    let user = self.relay_join(&mut st.relays[r as usize], n);
                    if user {
                        st.home.entry(n).or_insert(r);
                    }
                    asked.push((r, user));
                    user
                }
            };
            if !user {
                direct.push(t);
                continue;
            }
            if let Some(counts) = st.relays[r as usize].counts.get(&t) {
                for &(k, tm, a) in counts.iter() {
                    self.relay_recount(k, tm, a);
                }
            }
        }
        if !fresh.is_empty() {
            let r = match st.home.get(&n) {
                Some(&r) => {
                    self.relay_growth(&st.relays[r as usize], n, &mut fresh, &mut direct);
                    r
                }
                None => {
                    st.relays.push(StoreRelay {
                        x: self.relay_node("store-relay", self.store_relay_sabotage == 8),
                        users: vec![n],
                        is_user: [n].into_iter().collect(),
                        covered: Vec::new(),
                        counts: Default::default(),
                    });
                    self.store_relay_made += 1;
                    let r = (st.relays.len() - 1) as u32;
                    st.home.insert(n, r);
                    r
                }
            };
            if !fresh.is_empty() && !asked.iter().any(|e| e.0 == r) {
                asked.push((r, true));
            }
            let rel = &mut st.relays[r as usize];
            for t in fresh {
                if self.past_work_bound() {
                    break;
                }
                self.store_relay_rec = Some(Vec::new());
                self.prov_tok(pv, t);
                self.store_into(t, key, rel.x, site);
                let counts = self.store_relay_rec.take().unwrap_or_default();
                if !counts.is_empty() {
                    rel.counts.insert(t, counts.into_boxed_slice());
                }
                rel.covered.push(t);
                st.of_tok.insert(t, r);
            }
        }
        for &(r, user) in &asked {
            if user {
                self.store_relay_uses += 1;
                self.edge(src, st.relays[r as usize].x);
            }
        }
        self.store_relays.insert(name, st);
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
