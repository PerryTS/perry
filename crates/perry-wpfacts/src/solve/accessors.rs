//! Accessor hits and groups: the getters and setters a walk finds, how
//! they bind, and the walks deferred until an accessor key is installed.

use crate::builtins;
use crate::model::*;

impl Model {
    fn numeric_accessor_key(&self, a: Atom) -> bool {
        let s = &self.atoms[a as usize];
        s == crate::STAR_KEY || s == NUM_KEY || s.parse::<f64>().is_ok()
    }

    /// Rule R-MAP-KEYS: a holder whose accessors and definitions under the
    /// numeric class (`NUM_KEY`) stay that class: a program prototype, or
    /// an ordinary program object (a literal, a class instance) that is no
    /// other unit's value. On any other holder (⊤, a marker, a realm or
    /// shared object, an Array, an arguments object, a typed array) the
    /// class is a computed key, as before the rule.
    pub(crate) fn num_class_holder(&self, t: Tok) -> bool {
        if t == TOP || self.is_marker(t) || self.shared_of(t).is_some() {
            return false;
        }
        match self.toks[t as usize] {
            TokKind::Proto(_) => builtins::realm_proto_of(self, t).is_none(),
            TokKind::Obj(tm, _) => matches!(
                self.tmpls[tm as usize].kind,
                TmplKind::Lit { .. } | TmplKind::Class { .. } | TmplKind::ObjCreate { .. }
            ),
            _ => false,
        }
    }

    /// `a` is among accessor keys `keys`: listed, or a numeric name while
    /// the numeric class (`NUM_KEY`, rule R-MAP-KEYS) is listed.
    pub(crate) fn accessor_key_in(&self, keys: &[Atom], a: Atom) -> bool {
        keys.contains(&a)
            || self
                .atom_index
                .get(NUM_KEY)
                .is_some_and(|n| keys.contains(n))
                && crate::solve::numeric_key(&self.atoms[a as usize])
    }

    /// Accessor key `a` may answer a lookup under `key`: the key may name
    /// it, or `a` is the numeric class (`NUM_KEY`, rule R-MAP-KEYS) and the
    /// key may be a canonical numeric name (`numeric_key`: every ToString
    /// of a Number is one, ECMA-262 6.1.6.1.20).
    pub(crate) fn acc_key_admits(&self, key: Key, a: Atom) -> bool {
        if self.key_may_name(key, a) {
            return true;
        }
        if self.atoms[a as usize] != NUM_KEY {
            return false;
        }
        match key {
            Key::Named(b) => crate::solve::numeric_key(&self.atoms[b as usize]),
            Key::Any(s) => self.key_shapes[s as usize].may_be_numeric(),
        }
    }

    /// A key becomes an accessor key: generation names an accessor under it,
    /// or the solve installs one. The first time, the reads and writes that
    /// arrived before it start the walks they deferred, whichever side named
    /// the key first: in the activation pass generation and the solve
    /// interleave, so a read of an inherited literal getter (`Object.create`,
    /// `setPrototypeOf`) can be solved before generation walks the literal.
    pub(crate) fn add_accessor_atom(&mut self, a: Atom) {
        if !self.accessor_atoms.insert(a) {
            return;
        }
        // R-EXPORTS-KEY: an accessor under the key may intercept the store.
        self.recheck_exports();
        // Rule I: a class whose construction read `a` (or any key: STAR)
        // through the chain no longer knows its inert keys present.
        let star = self.atoms[a as usize] == crate::STAR_KEY;
        // R-MAP-KEYS: the numeric class answers every numeric name.
        let num = self.atoms[a as usize] == NUM_KEY;
        let hit: Vec<TmplId> = (0..self.tmpls.len() as TmplId)
            .filter(|&tm| {
                let r = &self.tmpls[tm as usize].inert_reads;
                !r.is_empty()
                    && (star
                        || r.contains(&a)
                        || num && r.iter().any(|&k| crate::solve::numeric_key(&self.atoms[k as usize])))
            })
            .collect();
        for &tm in &hit {
            self.flush_present_reads(tm);
        }
        if !hit.is_empty() {
            let births = std::mem::take(&mut self.inert_births);
            for (tm, b, v) in births {
                if self.inert_sure(tm, b) {
                    self.inert_births.push((tm, b, v));
                } else {
                    self.add_prim(v, prim::UNDEF);
                }
            }
        }
        self.numeric_index_walks(a);
        self.deferred_walks(a);
    }

    /// Numeric reads registered before the first numeric accessor start
    /// their deferred walks: installing a descriptor does not activate its
    /// body on their behalf.
    fn numeric_index_walks(&mut self, a: Atom) {
        if self.numeric_accessor || !self.numeric_accessor_key(a) {
            return;
        }
        self.numeric_accessor = true;
        let num = self.atom(NUM_KEY);
        let nk = Key::Any(self.number_key_shape());
        let mut pending: Vec<_> = self
            .visits
            .iter()
            .flat_map(|(&t, visits)| {
                visits
                    .iter()
                    .copied()
                    .filter_map(move |(origin, key, act)| {
                        (key == Key::Named(num)).then_some((origin, t, act))
                    })
            })
            .collect();
        pending.sort_unstable_by_key(|&(origin, t, act)| {
            let (kind, n) = match act {
                ChainAct::Load(n, _) => (0, n),
                ChainAct::Call(n) => (1, n),
                ChainAct::Store(n, _) => (2, n),
                ChainAct::Lookup { dst, setter } => (3 + u8::from(setter), dst),
            };
            (origin, t, kind, n)
        });
        for (origin, t, act) in pending {
            self.accessor_walk(origin, t, nk, act);
        }
    }

    /// Accessors named `key` (any key: `Key::Any`) declared on `holder`:
    /// invocation actions run them with `origin` as `this` through the holder's
    /// group; a descriptor query returns their function tokens directly.
    pub fn accessor_hit(&mut self, origin: Tok, holder: Tok, key: Key, act: ChainAct) {
        if let ChainAct::Lookup { dst, setter } = act {
            self.accessor_functions(holder, key, dst, setter);
            return;
        }
        // A getter the realm declares on a realm prototype of the chain
        // (`builtins::realm_proto_getter`) runs with the receiver as `this`.
        // A computed key runs each declared getter whose key it may name.
        let getter_keys = match (key, act) {
            (Key::Named(a), _) => vec![a],
            (Key::Any(_), ChainAct::Load(..) | ChainAct::Call(_)) => {
                let keys = self.with_b(|m| builtins::realm_proto_getter_keys(m, holder));
                keys.into_iter()
                    .filter(|&a| self.key_may_name(key, a))
                    .collect()
            }
            _ => Vec::new(),
        };
        for a in getter_keys {
            if let Some(e) = builtins::realm_proto_getter(self, holder, a) {
                match act {
                    ChainAct::Load(dst, _) => {
                        self.with_b(|m| builtins::realm_getter_load(m, e, origin, a, dst))
                    }
                    ChainAct::Call(call) => {
                        let v = self.node_l("realm-getter-callee");
                        self.with_b(|m| builtins::realm_getter_load(m, e, origin, a, v));
                        self.bind_via(v, call, origin);
                    }
                    ChainAct::Store(..) | ChainAct::Lookup { .. } => {}
                }
            }
        }
        if let Key::Named(a) = key {
            if let ChainAct::Store(src, region) = act {
                self.realm_setter_hit(origin, holder, a, src, region);
            }
        }
        if let (Key::Any(_), ChainAct::Store(src, region)) = (key, act) {
            for a in self.with_b(|m| builtins::realm_proto_setter_keys(m, holder)) {
                if self.key_may_name(key, a) {
                    self.realm_setter_hit(origin, holder, a, src, region);
                }
            }
        }
        // A key whose shape splits the holder (`shape_splits`) runs only the
        // accessors named by a name it admits, and the computed-name ones.
        if self.shape_splits(holder, key).is_some() {
            let star = self.atom(crate::STAR_KEY);
            let names = self.accessor_keys.get(&holder).cloned().unwrap_or_default();
            for a in names {
                if (a == star || self.acc_key_admits(key, a))
                    && self.accessors.contains_key(&(holder, a))
                {
                    let k = Key::Named(a);
                    self.acc_group(holder, k);
                    self.group_hit(origin, holder, k, act);
                }
            }
            return;
        }
        // Accessor groups are keyed by the computed key itself.
        let key = key.unshaped();
        if let Key::Named(a) = key {
            let star = self.atom(crate::STAR_KEY);
            if a != star && self.accessors.contains_key(&(holder, star)) {
                let wildcard = Key::Named(star);
                self.acc_group(holder, wildcard);
                self.group_hit(origin, holder, wildcard, act);
            }
            // R-MAP-KEYS: a numeric name meets the numeric class's
            // accessors (`NUM_KEY`), a non-numeric one never does.
            let num = self.atom(NUM_KEY);
            if a != num
                && self.accessors.contains_key(&(holder, num))
                && crate::solve::numeric_key(&self.atoms[a as usize])
            {
                let class = Key::Named(num);
                self.acc_group(holder, class);
                self.group_hit(origin, holder, class, act);
            }
        }
        let has = match key {
            Key::Named(a) => self.accessors.contains_key(&(holder, a)),
            Key::Any(_) => self
                .accessor_keys
                .get(&holder)
                .is_some_and(|ks| !ks.is_empty()),
        };
        if !has {
            return;
        }
        self.acc_group(holder, key);
        self.group_hit(origin, holder, key, act);
    }

    /// A store from `origin` under `a` finds a realm accessor on the chain
    /// of realm prototype `holder`: its declared setter runs with `origin`
    /// as `this` (ECMA-262 10.1.9.2 step 7). A getter-only accessor runs
    /// nothing and keeps nothing (`RealmSetter::GetterOnly`). A setter the
    /// realm declares no effects for is an explicit stop: the seed names the
    /// accessor, the stored value escapes and what the setter does to the
    /// receiver is unknown.
    fn realm_setter_hit(&mut self, origin: Tok, holder: Tok, a: Atom, src: NodeId, region: NodeId) {
        match builtins::realm_proto_setter(self, holder, a) {
            None | Some(builtins::RealmSetter::GetterOnly) => {}
            Some(builtins::RealmSetter::Declared(e)) => {
                self.with_b(|m| builtins::realm_setter_store(m, e, origin, a, src))
            }
            Some(builtins::RealmSetter::Undeclared(what)) => {
                let reason = self.reason(&format!(
                    "stored through realm accessor {what} whose setter the realm does not declare"
                ));
                self.cons(src, Cons::TopSink { reason });
                let v = self.node_l("realm-setter-undeclared");
                let bound = crate::family_reach::tok_bound(self, holder);
                self.add_top_bounded(v, bound, |_| {
                    format!("store through realm accessor {what}: setter effects undeclared")
                });
                let n = self.node_l("realm-setter-this");
                self.add_tok(n, origin);
                let site = self.anon_post_site("undeclared realm setter");
                self.cons(
                    n,
                    Cons::Store {
                        key: Key::any(),
                        src: v,
                        site,
                        region,
                    },
                );
            }
        }
    }

    /// One lookup from `origin` reaches group (holder, key).
    pub(super) fn group_hit(&mut self, origin: Tok, holder: Tok, key: Key, act: ChainAct) {
        let g = &self.acc_groups[&(holder, key)];
        let (st, sp, rg, rs, live) = (g.st, g.sp, g.rg, g.rs, g.has_setter);
        // ACCREGION: an accessor runs inside the [[Get]]/[[Set]] of the
        // access (ECMA-262 10.1.8.1 step 7, 10.1.9.2 step 7): what it
        // throws completes that access, in the access's region.
        let (raise, region) = match act {
            ChainAct::Load(_, r) => (rg, r),
            ChainAct::Store(_, r) => (rs, r),
            ChainAct::Call(call) => (rg, self.calls[call as usize].region),
            ChainAct::Lookup { .. } => unreachable!("descriptor queries never invoke a group"),
        };
        self.edge(raise, region);
        match act {
            ChainAct::Lookup { .. } => unreachable!("descriptor queries never invoke a group"),
            ChainAct::Load(dst, _) => {
                // Rule R-ACC-RECV: the read is the getter's call on this
                // receiver; it gets the result of its own layout's call.
                let s = self.acc_sub(holder, key, self.acc_lay(origin));
                self.add_tok(s.gt, origin);
                let ar = self.acc_result(holder, key, s);
                self.edge(ar, dst);
            }
            ChainAct::Call(call) => {
                // `o.k()` where k is a getter: the getter runs, then its
                // result is called with `o` as `this`.
                let s = self.acc_sub(holder, key, self.acc_lay(origin));
                self.add_tok(s.gt, origin);
                let ar = self.acc_result(holder, key, s);
                self.bind_via(ar, call, origin);
            }
            ChainAct::Store(src, _) => {
                self.add_tok(st, origin);
                if live {
                    self.store_live(src);
                    self.edge(src, sp);
                } else {
                    self.acc_groups
                        .get_mut(&(holder, key))
                        .unwrap()
                        .pending
                        .push(src);
                }
            }
        }
    }

    /// The group of (holder, key), created with every accessor declared
    /// there so far (an Any group: linked to every named group of the
    /// holder).
    pub(super) fn acc_group(&mut self, holder: Tok, key: Key) {
        if self.acc_groups.contains_key(&(holder, key)) {
            return;
        }
        let ar = self.node_l("acc-ret-any");
        let st = self.node_l("acc-setthis");
        let sp = self.node_l("acc-setarg");
        let rg = self.node_l("acc-get-raise");
        let rs = self.node_l("acc-set-raise");
        self.acc_groups.insert(
            (holder, key),
            AccGroup {
                ar,
                st,
                sp,
                rg,
                rs,
                has_setter: false,
                pending: Vec::new(),
                subs: Default::default(),
                lays: Vec::new(),
                getters: Vec::new(),
            },
        );
        match key {
            Key::Named(a) => {
                let (ng, ns) = self
                    .accessors
                    .get(&(holder, a))
                    .map_or((0, 0), |(g, s)| (g.len(), s.len()));
                for i in 0..ng {
                    let f = self.accessors[&(holder, a)].0[i];
                    self.group_connect(holder, key, f, false);
                }
                for i in 0..ns {
                    let f = self.accessors[&(holder, a)].1[i];
                    self.group_connect(holder, key, f, true);
                }
                if self.acc_groups.contains_key(&(holder, Key::any())) {
                    self.group_link(holder, a);
                }
            }
            Key::Any(_) => {
                let n = self.accessor_keys.get(&holder).map_or(0, |v| v.len());
                for i in 0..n {
                    let a = self.accessor_keys[&holder][i];
                    if !self.accessors.contains_key(&(holder, a)) {
                        continue;
                    }
                    self.acc_group(holder, Key::Named(a));
                    self.group_link(holder, a);
                }
            }
        }
    }

    /// Link named group (holder, a) under the holder's Any group.
    pub(super) fn group_link(&mut self, holder: Tok, a: Atom) {
        let any = &self.acc_groups[&(holder, Key::any())];
        let (any_rg, any_rs, any_st, any_sp) = (any.rg, any.rs, any.st, any.sp);
        let lays = any.lays.clone();
        let g = &self.acc_groups[&(holder, Key::Named(a))];
        let (rg, rs, st, sp, live) = (g.rg, g.rs, g.st, g.sp, g.has_setter);
        // A computed-key read may run this getter: on its own receiver, so
        // each sub-group of the Any group is the named group's sub-group
        // of the same layout.
        for lay in lays {
            self.sub_link(holder, a, lay);
        }
        self.edge_quiet(rg, any_rg);
        self.edge_quiet(rs, any_rs);
        self.edge_quiet(any_st, st);
        self.edge_quiet(any_sp, sp);
        if live {
            self.group_live(holder, Key::any());
        }
    }

    /// The sub-group key of a hit from `origin`: the key its getter's run
    /// has (`bind_layout`); one per group in the finite fallback domain.
    fn acc_lay(&self, origin: Tok) -> u32 {
        match self.finite_fallback {
            true => crate::summary::LAY_NONE,
            false => self.recv_lay(origin),
        }
    }

    /// The result node a hit of sub-group `s` reads.
    fn acc_result(&self, holder: Tok, key: Key, s: AccSub) -> NodeId {
        if self.accrecv_sabotage {
            // Negative control (`PERRY_FACTS_SABOTAGE=accrecv`): every read
            // gets the result of the group's first layout's call.
            let g = &self.acc_groups[&(holder, key)];
            return g.subs[&g.lays[0]].ar;
        }
        s.ar
    }

    /// A solver-made call an accessor group runs.
    fn acc_call(&mut self, this: NodeId, args: Vec<NodeId>, ret: NodeId, region: NodeId) -> CallId {
        let call = self.calls.len() as CallId;
        self.calls.push(CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(this),
            args,
            spread: vec![],
            ret,
            site: 0,
            region,
            fwd_of: None,
            top_recv: false,
        });
        self.why_mint(call, None, u32::MAX);
        call
    }

    /// Rule R-ACC-RECV: sub-group `lay` of group (holder, key), made with
    /// its call bound to every getter of the group so far, and joined to
    /// the same layout's sub-group on the other side of the holder's Any
    /// group.
    pub(super) fn acc_sub(&mut self, holder: Tok, key: Key, lay: u32) -> AccSub {
        let g = &self.acc_groups[&(holder, key)];
        if let Some(&s) = g.subs.get(&lay) {
            return s;
        }
        let (rg, any_ar) = (g.rg, g.ar);
        let gt = self.node_l("acc-this");
        let ar = self.node_l("acc-ret");
        let getc = self.acc_call(gt, vec![], ar, rg);
        let s = AccSub { gt, ar, getc };
        let g = self.acc_groups.get_mut(&(holder, key)).unwrap();
        g.subs.insert(lay, s);
        g.lays.push(lay);
        let getters = g.getters.clone();
        self.edge_quiet(any_ar, ar);
        for f in getters {
            self.sub_bind(holder, s, f);
        }
        match key {
            Key::Named(a) => {
                let linked = self
                    .acc_groups
                    .get(&(holder, Key::any()))
                    .is_some_and(|any| any.subs.contains_key(&lay));
                if linked {
                    self.sub_link(holder, a, lay);
                }
            }
            Key::Any(_) => {
                let n = self.accessor_keys.get(&holder).map_or(0, |v| v.len());
                for i in 0..n {
                    let a = self.accessor_keys[&holder][i];
                    if self.acc_groups.contains_key(&(holder, Key::Named(a))) {
                        self.sub_link(holder, a, lay);
                    }
                }
            }
        }
        s
    }

    /// Sub-group `lay` of the holder's Any group runs named group `a` on
    /// the same receivers.
    fn sub_link(&mut self, holder: Tok, a: Atom, lay: u32) {
        let any = self.acc_groups[&(holder, Key::any())].subs[&lay];
        let g = self.acc_sub(holder, Key::Named(a), lay);
        self.edge_quiet(any.gt, g.gt);
        self.edge_quiet(g.ar, any.ar);
    }

    /// Getter value `f` runs for every receiver of the group: each
    /// sub-group's call is bound to it, now and when a sub-group is made.
    fn group_getter(&mut self, holder: Tok, key: Key, f: Tok) {
        let g = self.acc_groups.get_mut(&(holder, key)).unwrap();
        if g.getters.contains(&f) {
            return;
        }
        g.getters.push(f);
        let lays = g.lays.clone();
        for lay in lays {
            let s = self.acc_groups[&(holder, key)].subs[&lay];
            self.sub_bind(holder, s, f);
        }
    }

    /// Bind sub-group `s`'s call to getter value `f`. A function is called
    /// as by any call with a receiver operand (`call_tok`: arguments and
    /// result per run, each receiver its layout's run through `this_into`;
    /// an arrow binds no receiver). A class, a builtin or a bound function
    /// (B.2.2.2-3 `__defineGetter__(k, Object)`, a descriptor `get: C`)
    /// runs its ordinary call on each receiver (`Cons::NativeThis`): a
    /// class throws a TypeError before it reads `this` (nothing flows),
    /// `Object()` is a fresh object, an `Object.prototype` method runs on
    /// the receiver, a bound function calls its target.
    fn sub_bind(&mut self, holder: Tok, s: AccSub, f: Tok) {
        if matches!(self.toks[f as usize], TokKind::Func(..)) {
            return self.call_tok(s.getc, f, None);
        }
        if self.finite_fallback {
            // One call per value, not per sub-group x value (DESIGN WIDEN24
            // section 2, residual obligations: accessor groups): each
            // sub-group's receivers flow into it, its result and throws
            // into each sub-group's. A join of the per-group calls (sound).
            let (recv, _, ret, region) = self.fallback_group_call(holder, f, false);
            let rg = self.calls[s.getc as usize].region;
            self.edge(s.gt, recv);
            self.edge(ret, s.ar);
            self.edge(region, rg);
            return;
        }
        let call = s.getc;
        self.rel(|| format!("accessorcall {call} {holder} {f} 0"));
        self.cons(s.gt, Cons::NativeThis { call, f });
    }

    /// Accessor `f` hangs off group (holder, key).
    pub(super) fn group_connect(&mut self, holder: Tok, key: Key, f: Tok, setter: bool) {
        let func = matches!(self.toks[f as usize], TokKind::Func(..));
        // DECISIONS 225: a lookup reached the accessor's group.
        if self.act.is_some() && func {
            let g = self.tok_fn(f);
            self.activate(g, "accessor");
        }
        if setter {
            // A setter with a lexical `this` (arrow) never sees the
            // receiver, as for a call (`call_tok`). A class or builtin
            // setter gets its receivers through its call (`group_call`).
            let st = self.acc_groups[&(holder, key)].st;
            if func && !self.funcs[self.tok_fn(f) as usize].lexical_this {
                let this = self.this_any(f);
                self.edge_quiet(st, this);
            }
            self.group_bind(holder, key, f, true);
            self.group_live(holder, key);
            if self.acc_groups.contains_key(&(holder, Key::any())) {
                self.group_live(holder, Key::any());
            }
        } else {
            self.group_bind(holder, key, f, false);
        }
    }

    /// The parameter/result half of `group_connect`.
    pub(crate) fn group_bind(&mut self, holder: Tok, key: Key, ft: Tok, setter: bool) {
        if !matches!(self.toks[ft as usize], TokKind::Func(..)) {
            if !self.sum.ready {
                self.defer(crate::summary::Deferred::Group(holder, key, ft, setter));
                return;
            }
            if !setter {
                return self.group_getter(holder, key, ft);
            }
            return self.group_call(holder, key, ft, setter);
        }
        let f = self.tok_fn(ft);
        self.activate(f, "accessor");
        if self.diagnostic.is_some() {
            self.diagnostic_reach(f, "accessor", u32::MAX);
        }
        // What the accessor throws reaches the group's getter or setter
        // raise node, which feeds the region of every access that runs it
        // (`group_hit`).
        let raise = self.raise_of(f);
        let g = &self.acc_groups[&(holder, key)];
        let rs = if setter { g.rs } else { g.rg };
        self.edge(raise, rs);
        if !self.sum.ready {
            self.defer(crate::summary::Deferred::Group(holder, key, ft, setter));
            return;
        }
        if !setter {
            // Rule R-ACC-RECV: the getter is called by each sub-group's
            // call, on that sub-group's receivers.
            return self.group_getter(holder, key, ft);
        }
        let (sp, ar, this) = {
            let g = &self.acc_groups[&(holder, key)];
            (g.sp, g.ar, g.st)
        };
        if self.summarized(f) {
            // The group's receivers are the instance's `this`, as they are
            // the shared `this` in `group_connect` (none for a lexical one).
            let this = (!self.funcs[f as usize].lexical_this).then_some(this);
            self.group_summarized(ft, this, sp, ar, true);
            return;
        }
        // A getter has no arguments; a setter has exactly its stored value.
        // Missing arguments are undefined, including for default parameters.
        for i in usize::from(setter)..self.funcs[f as usize].params.len() {
            let p = self.funcs[f as usize].params[i];
            self.add_prim(p, prim::UNDEF);
        }
        if setter {
            if let Some(&p0) = self.funcs[f as usize].params.first() {
                self.edge_quiet(sp, p0);
            }
        } else {
            let ret = self.funcs[f as usize].ret;
            self.edge_quiet(ret, ar);
        }
    }

    /// An accessor whose function is a class, a builtin or a bound function
    /// (B.2.2.2-3 `__defineGetter__(k, Object)`, a descriptor `get: C`):
    /// [[Get]] runs `Call(getter, receiver)`, [[Set]] runs
    /// `Call(setter, receiver, « v »)`, as for a program accessor. The
    /// group's call of `f`, with each receiver of the group as `this`
    /// (`Cons::NativeThis`), runs that value's ordinary call: a class
    /// throws a TypeError before it reads `this` (nothing flows), `Object()`
    /// is a fresh object, an `Object.prototype` method runs on the receiver,
    /// a bound function calls its target. What it throws reaches the
    /// groups raise node, as a program accessors does (`group_bind`).
    fn group_call(&mut self, holder: Tok, key: Key, f: Tok, setter: bool) {
        debug_assert!(setter);
        let g = &self.acc_groups[&(holder, key)];
        let (st, sp, rs) = (g.st, g.sp, g.rs);
        if self.finite_fallback {
            // One call per (value, setter), not per group x value (DESIGN
            // WIDEN24 section 2, residual obligations: accessor groups):
            // each group's receivers and stored values flow into it, its
            // result and throws into each group's. A join of the per-group
            // calls (sound); a value hung off one group calls as before.
            let (recv, arg, _, region) = self.fallback_group_call(holder, f, true);
            self.edge(st, recv);
            self.edge(sp, arg);
            self.edge(region, rs);
            return;
        }
        let ret = self.node_l("acc-call-setret");
        let call = self.acc_call(st, vec![sp], ret, rs);
        self.rel(|| format!("accessorcall {call} {holder} {f} 1"));
        self.cons(st, Cons::NativeThis { call, f });
    }

    /// The finite fallback domain's one call of accessor value `f` as a
    /// getter or as a setter: receiver, stored value, result and throw
    /// region.
    fn fallback_group_call(
        &mut self,
        holder: Tok,
        f: Tok,
        setter: bool,
    ) -> (NodeId, NodeId, NodeId, NodeId) {
        if let Some(&v) = self.fallback_group_calls.get(&(f, setter)) {
            return v;
        }
        let recv = self.node_l("acc-call-this");
        let arg = self.node_l("acc-call-arg");
        let ret = self.node_l(if setter {
            "acc-call-setret"
        } else {
            "acc-call-ret"
        });
        let region = self.node_l("acc-call-raise");
        let args = if setter { vec![arg] } else { vec![] };
        let call = self.acc_call(recv, args, ret, region);
        self.rel(|| format!("accessorcall {call} {holder} {f} {}", setter as u8));
        self.cons(recv, Cons::NativeThis { call, f });
        let v = (recv, arg, ret, region);
        self.fallback_group_calls.insert((f, setter), v);
        v
    }

    /// A group has a setter: its waiting store sources flow from now on.
    pub(super) fn group_live(&mut self, holder: Tok, key: Key) {
        let g = self.acc_groups.get_mut(&(holder, key)).unwrap();
        if g.has_setter {
            return;
        }
        g.has_setter = true;
        let pending = std::mem::take(&mut g.pending);
        let sp = g.sp;
        for src in pending {
            self.store_live(src);
            self.edge(src, sp);
        }
    }

    /// The one getter under own accessor key `a` of `h` that is a contract
    /// function of this unit (`Gen::note_own_getters`): no setter, every
    /// getter token one function of this unit, in `contract_fns`. Other
    /// units run it through its contract, which checks its result; the
    /// literal's leave walk does not load it (`leave_walk`).
    pub(crate) fn contract_getter(&self, h: Tok, a: Atom) -> Option<FnIdx> {
        if !self.getter_owners.contains(&h) {
            return None;
        }
        let (gs, ss) = self.accessors.get(&(h, a))?;
        if !ss.is_empty() {
            return None;
        }
        let mut one = None;
        for &g in gs {
            let f = self.tok_fn(g);
            if f == NO_FN
                || self.funcs[f as usize].func_id == u32::MAX
                || !self.contract_fns.contains(&f)
                || one.is_some_and(|o| o != f)
            {
                return None;
            }
            one = Some(f);
        }
        // Its readers run the stub once a census broke its contract.
        one.filter(|&f| {
            !self
                .broken_fns
                .contains(&format!("fn:{}", self.funcs[f as usize].name))
        })
    }

    /// What other units read from published literal `t` through its
    /// accessors loads into `dst` (`Gen::fields_leave`): every accessor on
    /// its prototypes, as a computed-key walk finds them, and its own
    /// accessors except its contract getters (`contract_getter`), whose
    /// results leave through their contracts. An accessor installed on `t`
    /// later joins (`accessor_installed`).
    pub(crate) fn leave_walk(&mut self, t: Tok, dst: NodeId) {
        self.symbol_access(t, t, Key::any(), ChainAct::Load(dst, self.thrown));
        let seen = self.leave_loads.insert(t, dst).is_some();
        if !self.needs_accessor_walk(Key::any()) {
            return;
        }
        let act = ChainAct::Load(dst, self.thrown);
        let cp = self.cp(t);
        if self.any_walk_done.insert((cp, t, act)) {
            self.any_walks.push((cp, t, t, act));
            self.cons(
                cp,
                Cons::AnyAccessors {
                    origin: t,
                    key: Key::any(),
                    act,
                },
            );
        }
        if seen {
            return;
        }
        let keys = self.accessor_keys.get(&t).cloned().unwrap_or_default();
        for a in keys {
            self.leave_key(t, a);
        }
    }

    /// Own accessor key `a` of a leaving literal `t` (`leave_walk`): unless
    /// it holds a contract getter, what it returns loads into the leave
    /// node. The computed-key group contributes its possible getter results too.
    fn leave_key(&mut self, t: Tok, a: Atom) {
        let Some(&dst) = self.leave_loads.get(&t) else {
            return;
        };
        if !self.accessors.contains_key(&(t, a)) {
            return;
        }
        // Other units run a contract getter on the literal: so does its
        // contract function here (as `note_field_fns` for a method).
        if let Some(f) = self.contract_getter(t, a) {
            if !self.funcs[f as usize].lexical_this {
                for g in self.accessors[&(t, a)].0.clone() {
                    let this = self.this_any(g);
                    self.add_tok(this, t);
                }
            }
            return;
        }
        self.acc_group(t, Key::Named(a));
        self.group_hit(t, t, Key::Named(a), ChainAct::Load(dst, self.thrown));
    }

    /// A native birth may arrive after an earlier use of the same template.
    /// Publish its declared half and replay any walks that already reached it.
    pub(crate) fn install_birth_accessor(
        &mut self,
        holder: Tok,
        key: Atom,
        f: Tok,
        setter: bool,
        enumerable: bool,
    ) {
        if let Some(tm) = self.tmpl_of(holder) {
            let keys = &mut self.tmpls[tm as usize].accessor_keys;
            if !keys.contains(&key) {
                keys.push(key);
                self.flush_shadowed_classes(&[tm]);
            }
        }
        if enumerable {
            let n = self.field_r(holder, key);
            self.enum_key_mark(n, holder, key);
        }
        let halves = self.accessors.entry((holder, key)).or_default();
        let side = if setter { &mut halves.1 } else { &mut halves.0 };
        if !side.contains(&f) {
            side.push(f);
            let keys = self.accessor_keys.entry(holder).or_default();
            if !keys.contains(&key) {
                keys.push(key);
            }
            self.accessor_installed(holder, key, f, setter, true);
        }
    }

    /// The walks that reached `holder` (`visits`) under a key that may name
    /// accessor key `key`.
    fn visits_of_key(&self, holder: Tok, key: Atom) -> Vec<(Tok, Key, ChainAct)> {
        let k = Key::Named(key);
        let wildcard = self.atoms[key as usize] == crate::STAR_KEY;
        // R-MAP-KEYS: the numeric class's walks are those under a numeric
        // name.
        let class = self.atoms[key as usize] == NUM_KEY;
        self.visits
            .get(&holder)
            .map(|v| {
                v.iter()
                    .copied()
                    .filter(|&(_, kk, _)| {
                        wildcard
                            || kk == k
                            || (class && !kk.is_any() && self.acc_key_admits(kk, key))
                            || (kk.is_any() && self.shape_admits(holder, kk, key))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Accessor `f` joined (holder, `key`): each descriptor query among
    /// `visits` (those of the holder, `visits_of_key`) that asks for its
    /// half and may name `key` holds it, as `accessor_functions` gives it
    /// to the queries that reach the holder later. A query reaches each
    /// holder once (`lookup_holder`): this is how it sees what the holder
    /// gains after.
    fn lookups_get(&mut self, visits: &[(Tok, Key, ChainAct)], key: Atom, f: Tok, setter: bool) {
        let wildcard = self.atoms[key as usize] == crate::STAR_KEY;
        for &(_, query, act) in visits {
            if let ChainAct::Lookup {
                dst,
                setter: wanted,
            } = act
            {
                if wanted == setter && (wildcard || self.acc_key_admits(query, key)) {
                    self.add_tok(dst, f);
                }
            }
        }
    }

    /// A class body (or a stand-in) declares accessor `f` on `holder`
    /// under `key` during generation: the descriptor queries that already
    /// reached the holder hold it (`lookups_get`), as for one the solve
    /// installs (`accessor_installed`).
    pub(crate) fn declared_accessor(&mut self, holder: Tok, key: Atom, f: Tok, setter: bool) {
        let visits = self.visits_of_key(holder, key);
        self.lookups_get(&visits, key, f, setter);
    }

    /// Accessor `f` was installed on (holder, key) while solving. With
    /// `replay`, lookups that reached the holder before it had a group for
    /// this key run it now; later ones find it through the group.
    pub(super) fn accessor_installed(
        &mut self,
        holder: Tok,
        key: Atom,
        f: Tok,
        setter: bool,
        replay: bool,
    ) {
        let k = Key::Named(key);
        let wildcard = self.atoms[key as usize] == crate::STAR_KEY;
        let visits = self.visits_of_key(holder, key);
        self.lookups_get(&visits, key, f, setter);
        let visits: Vec<_> = visits
            .into_iter()
            .filter(|&(_, _, act)| !matches!(act, ChainAct::Lookup { .. }))
            .collect();
        if self.acc_groups.contains_key(&(holder, k)) {
            self.group_connect(holder, k, f, setter);
        } else {
            let any_exists = self.acc_groups.contains_key(&(holder, Key::any()));
            if (replay && !visits.is_empty()) || any_exists {
                // Creating the group picks up every accessor there (this
                // one too) and links it under an existing Any group.
                self.acc_group(holder, k);
            }
            if replay {
                for (origin, _, act) in visits {
                    self.group_hit(origin, holder, k, act);
                }
            }
        }
        self.leave_key(holder, key);
        self.add_accessor_atom(key);
        if replay && !self.acc_groups.contains_key(&(holder, Key::any())) {
            let walks = self
                .any_walk_holders
                .get(&holder)
                .cloned()
                .unwrap_or_default();
            for (origin, wk, act) in walks {
                if self.shape_splits(holder, wk).is_some() {
                    if wildcard || self.acc_key_admits(wk, key) {
                        self.acc_group(holder, k);
                        self.group_hit(origin, holder, k, act);
                    }
                } else {
                    self.acc_group(holder, Key::any());
                    self.group_hit(origin, holder, Key::any(), act);
                }
            }
        }
    }

    /// A computed-key lookup `kk` that reached `holder` may name accessor
    /// key `a`: always, unless its shape splits the holder and excludes `a`.
    fn shape_admits(&self, holder: Tok, kk: Key, a: Atom) -> bool {
        self.shape_splits(holder, kk).is_none() || self.acc_key_admits(kk, a)
    }

    /// Reuse recorded visits and leave nodes to start the walks that were
    /// not needed when those reads/stores first arrived (`add_accessor_atom`).
    fn deferred_walks(&mut self, key: Atom) {
        let wildcard = self.atoms[key as usize] == crate::STAR_KEY;
        let numeric = self.numeric_accessor_key(key);
        let num = self.atom(NUM_KEY);
        let nk = Key::Any(self.number_key_shape());
        // The visits other than descriptor queries under a computed key, under
        // `key` (every key: STAR), and a number-key read under a numeric key
        // (walked with the number-key shape): `visits_any` and `visits_named`
        // hold exactly those entries of `visits`.
        let mut pending: Vec<_> = self
            .visits_any
            .iter()
            .map(|&(t, origin, k, act)| (origin, t, k, act))
            .collect();
        let named_key = |a: Atom| {
            if a == num && numeric {
                nk
            } else {
                Key::Named(a)
            }
        };
        let mut take = |a: Atom, v: &[(Tok, Tok, ChainAct)]| {
            let k = named_key(a);
            pending.extend(v.iter().map(|&(t, origin, act)| (origin, t, k, act)));
        };
        if wildcard {
            for (&a, v) in &self.visits_named {
                take(a, v);
            }
        } else {
            for a in [Some(key), (numeric && key != num).then_some(num)]
                .into_iter()
                .flatten()
            {
                if let Some(v) = self.visits_named.get(&a) {
                    take(a, v);
                }
            }
            // R-MAP-KEYS: the numeric class answers the walks under every
            // numeric name (each under its own name).
            if key == num {
                for (&a, v) in &self.visits_named {
                    if a != num && crate::solve::numeric_key(&self.atoms[a as usize]) {
                        take(a, v);
                    }
                }
            }
        }
        // Hash-map order must not choose the worklist's first-arrival path:
        // the order is a function of the entries alone.
        pending.sort_unstable_by_key(|&(origin, t, k, act)| {
            let k = match k {
                Key::Named(a) => (0, a),
                Key::Any(s) => (1, s),
            };
            let act = match act {
                ChainAct::Load(n, r) => (0, n, r),
                ChainAct::Store(n, r) => (1, n, r),
                ChainAct::Call(c) => (2, c, 0),
                ChainAct::Lookup { dst, setter } => (3 + u8::from(setter), dst, 0),
            };
            (origin, t, k, act)
        });
        for (origin, t, k, act) in pending {
            self.accessor_walk(origin, t, k, act);
        }
        let mut leaves: Vec<_> = self.leave_loads.iter().map(|(&t, &n)| (t, n)).collect();
        leaves.sort_unstable();
        for (t, n) in leaves {
            self.leave_walk(t, n);
        }
    }
}
