//! Spread sources, shadowed keys and chain-miss bookkeeping: which own
//! keys stop a lookup, and the walks re-run when a key is reshaped.

use crate::builtins;
use crate::model::*;

impl Model {
    /// A [[Set]] of `a` on an instance of `tm` may make no own data
    /// property: ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor climbs the
    /// chain while the key is absent (step 1.b), and a property it finds
    /// there decides the store: an accessor's setter runs, or the store
    /// fails without one (steps 5-7), and a non-writable data property makes
    /// it fail (step 2.a). Either way the receiver gains no own `a`, and a
    /// later [[Get]] (10.1.8.1) answers from the chain. Such a property is
    /// an accessor a class body of the chain declares (`Tmpl::accessor_keys`),
    /// a computed member that may name `a`, or a key a definition put on
    /// one of the chain's prototypes while solving (`proto_defined_key`).
    pub(super) fn chain_accessor_key(&self, tm: TmplId, a: Atom) -> bool {
        let mut cur = Some(tm);
        while let Some(c) = cur {
            let t = &self.tmpls[c as usize];
            if t.accessor_keys.contains(&a)
                || t.has_computed_members
                || self.proto_defined_key(c, a)
            {
                return true;
            }
            cur = t.parent;
        }
        false
    }

    /// The prototype of class `c` holds `a` (or any key: `STAR_KEY`) as a
    /// key a definition made: `Model::accessor_keys` of the prototype, which
    /// `Object.defineProperty` / `defineProperties` and an accessor install
    /// fill for an accessor and for a data descriptor alike (its attributes
    /// may make it non-writable). `note_proto_key_defined` re-runs the
    /// lookups an own key answered before the definition was seen.
    fn proto_defined_key(&self, c: TmplId, a: Atom) -> bool {
        if self.protodef_sabotage {
            return false;
        }
        self.tok_index
            .get(&TokKind::Proto(c))
            .and_then(|p| self.accessor_keys.get(p))
            .is_some_and(|ks| {
                self.accessor_key_in(ks, a)
                    || self
                        .atom_index
                        .get(crate::STAR_KEY)
                        .is_some_and(|s| ks.contains(s))
            })
    }

    /// Is `owner` `tm` or an ancestor of it: the static parent, then the
    /// parents `super()` ran (`parent_links`, §17.2).
    pub(crate) fn has_ancestor(&self, tm: TmplId, owner: TmplId) -> bool {
        let mut work = vec![tm];
        let mut seen: Vec<TmplId> = Vec::new();
        while let Some(c) = work.pop() {
            if c == owner {
                return true;
            }
            if seen.contains(&c) {
                continue;
            }
            seen.push(c);
            let t = &self.tmpls[c as usize];
            work.extend(t.parent);
            work.extend(t.parent_links.iter().copied());
        }
        false
    }

    /// `a` is a key every object of spread literal `tm` holds.
    pub(crate) fn spread_sure(&self, tm: TmplId, a: Atom) -> bool {
        self.lit_spread.get(&tm).is_some_and(|l| {
            l.named.contains(&a)
                || l.sites
                    .iter()
                    .any(|(_, keys)| keys.as_ref().is_none_or(|k| k.contains(&a)))
        })
    }

    /// The keys a spread copies surely from source `s`: the definite keys of
    /// a fact unit's object; none from anything else.
    pub(crate) fn spread_source_keys(&self, s: Tok) -> Vec<Atom> {
        match self.tmpl_of(s) {
            Some(tm)
                if self.tmpls[tm as usize].kind.is_fact_unit()
                    && !self.keys_unsure.contains(&tm) =>
            {
                let mut keys = self.tmpls[tm as usize].definite.clone();
                if let Some(l) = self.lit_spread.get(&tm) {
                    keys.extend(l.named.iter().copied());
                }
                keys
            }
            _ => Vec::new(),
        }
    }

    /// Spread site `site` of literal `tm` copies from a source holding
    /// surely `keys` (empty: a primitive or an opaque value).
    pub(crate) fn spread_source(&mut self, tm: TmplId, site: SiteId, keys: Vec<Atom>) {
        let Some(l) = self.lit_spread.get_mut(&tm) else {
            return;
        };
        let Some((_, common)) = l.sites.iter_mut().find(|(s, _)| *s == site) else {
            return;
        };
        let shrank = match common {
            None => {
                *common = Some(keys);
                true
            }
            Some(c) => {
                let before = c.len();
                c.retain(|k| keys.contains(k));
                c.len() != before
            }
        };
        if shrank {
            self.flush_present_reads(tm);
        }
    }

    /// DECISIONS 234: does own key `a` shadow the builtin prototypes on
    /// every object `t` denotes? It does when each of them holds `a` as an
    /// own data property from birth (a definite birth key of a fact unit,
    /// no key of which can disappear), and nothing redefined the key
    /// on a builtin prototype or through ⊤ (`reshaped_keys`), where a setter
    /// or a read-only value would intercept the store that makes the key.
    pub(crate) fn shadows(&self, t: Tok, a: Atom) -> bool {
        self.shadows_with(t, a, |m, tm| {
            m.tmpls[tm as usize].definite.contains(&a) || m.spread_sure(tm, a)
        })
    }

    /// [`Self::shadows`], `own` saying which templates hold `a` from birth.
    fn shadows_with(&self, t: Tok, a: Atom, own: impl Fn(&Self, TmplId) -> bool) -> bool {
        if t != TOP && self.regexp_last_index(t, a) {
            return true;
        }
        // EUC S: a static method the class object holds as an own data property
        // from class evaluation (CreateMethodProperty, so no accessor on a builtin
        // prototype intercepts it) stops the lookup at the class object while
        // nothing can have deleted or redefined it (no delete/defineProperty met
        // the class object: `hard`) and unknown code never held it (`escaped`).
        // Read by the load and the call lookup alike (both ask `shadows`).
        if let TokKind::ClassObj(tm) = self.toks[t as usize] {
            let c = &self.tmpls[tm as usize];
            if c.static_methods.contains(&a)
                && !c.per_evaluation
                && !self.hard.contains_key(&t)
                && !self.escaped.contains_key(&t)
            {
                return true;
            }
        }
        if t == TOP
            || self.reshaped_any
            || self.reshaped_keys.contains(&a)
            || self.objproto_accessor
        {
            return false;
        }
        let top = self.top_reshaped_any || self.top_reshaped_keys.contains(&a);
        match self.tmpl_of(t) {
            Some(tm) => {
                self.tmpls[tm as usize].kind.is_fact_unit()
                    && !self.keys_unsure.contains(&tm)
                    && !self.inst_lose.contains(&tm)
                    && !(top && self.inst_escaped.contains(&tm))
                    && own(self, tm)
            }
            None => false,
        }
    }

    /// The key a lookup of `key` on `t` finds as an own data property of
    /// every object `t` denotes (`shadows`), where it stops: a read and a
    /// method call's callee lookup alike (both are a [[Get]]).
    /// OPTIMISTIC rule (owner 2026-11-12, measurement only; off unless
    /// `PERRY_FACTS_OPTIMISTIC_JSON_KEY=1`), form B: a computed key (not a
    /// compile-time constant) on a receiver that is a `JSON.parse` object
    /// or a program object literal or Array names no member of a built-in
    /// prototype and none of `constructor`, `__proto__`, `prototype`: the
    /// read finds the receiver's own properties and what the program wrote
    /// on its chain; the store writes an own property. Node finds the
    /// built-in member for such a key (`{}["toString"]`); the rule assumes
    /// the program's data never spells one. The one predicate of the rule.
    pub(crate) fn json_key_optimistic(&self, t: Tok, key: Key) -> bool {
        self.optimistic_json_key
            && matches!(key, Key::Any(_))
            && t != TOP
            && match &self.toks[t as usize] {
                // A template's prototype stands for the rest of the chain of
                // its instances (the transitive link `cv_of(q, ..)` of
                // `Cons::ChainUnion`): the same receiver, one link up.
                TokKind::Obj(tm, _) | TokKind::Proto(tm) => matches!(
                    self.tmpls[*tm as usize].kind,
                    TmplKind::Lit { .. }
                        | TmplKind::Class {
                            literal_shape: true,
                            ..
                        }
                        | TmplKind::Arr { .. }
                        | TmplKind::BObj { what: "json", .. }
                ),
                _ => false,
            }
    }

    pub(crate) fn shadow_key(&self, t: Tok, key: Key) -> Option<Atom> {
        match key {
            Key::Named(a) if !self.is_proto_key(key) && self.shadows(t, a) => Some(a),
            _ => None,
        }
    }

    /// ECMA-262 10.1.8.1 OrdinaryGet: a [[Get]] of `a` on any object `t`
    /// denotes finds an own data property, whose value is the result: no
    /// prototype's value or accessor under `a` is consulted. It holds when
    /// no object `t` denotes ever
    /// reached unknown code (`inst_escaped`: there it may be deleted or
    /// redefined unseen) and no accessor on its own class chain stands
    /// under `a` (`chain_accessor_key`). Then, for an object literal (a
    /// literal class or literal site), `a` is a definite birth key (or one
    /// every spread surely copies) of a template no delete, defineProperty
    /// or `with` met (`keys_unsure`, `inst_lose`): its birth defines the
    /// key (CreateDataProperty, 13.2.5.5), which no prototype intercepts.
    /// A class instance's key is made by [[Set]] (`this.k = v`), which an
    /// accessor or read-only value on a builtin prototype may intercept:
    /// it needs `shadows` (DECISIONS 234), which also rules that out. Every condition only turns false during a solve;
    /// a lookup answered by it is filed (`own_stopped`) and runs again in
    /// full when it does (`flush_own_stopped`).
    pub(crate) fn surely_own_data(&self, t: Tok, a: Atom) -> bool {
        if t == TOP || self.is_proto_key(Key::Named(a)) || self.is_private_atom(a) {
            return false;
        }
        // R9BIRTH4: a class constructor owns `prototype` from its creation,
        // non-writable and non-configurable (ECMA-262 15.7.14
        // ClassDefinitionEvaluation: MakeConstructor(F, false, proto)), so no
        // store, delete or definition removes or replaces it: `C.prototype`
        // reads Cs own prototype object, never a parent classs.
        if let TokKind::ClassObj(tm) = self.toks[t as usize] {
            return self.atoms[a as usize] == "prototype"
                && matches!(
                    self.tmpls[tm as usize].kind,
                    crate::model::TmplKind::Class {
                        literal_shape: false,
                        ..
                    }
                )
                // The class's own field holds that object (`Gen` class
                // values); a layout without one keeps the chain walk.
                && self.tok_index.get(&TokKind::Proto(tm)).is_some_and(|&p| {
                    self.fields
                        .get(&(t, a))
                        .is_some_and(|&f| self.nodes[f as usize].pts.contains_tok(p))
                });
        }
        let Some(c) = self.tmpl_of(t) else {
            return false;
        };
        if self.inst_escaped.contains(&c) || self.chain_accessor_key(c, a) {
            return false;
        }
        if let Some(tm) = self.tmpl_of(t) {
            let tp = &self.tmpls[tm as usize];
            // A realm birth's declared own field (`realm_born`) is made
            // as a literal's is.
            if matches!(
                tp.kind,
                crate::model::TmplKind::Lit { .. }
                    | crate::model::TmplKind::Class {
                        literal_shape: true,
                        ..
                    }
            ) || self.realm_born.contains(&tm)
            {
                return !self.keys_unsure.contains(&tm)
                    && !self.inst_lose.contains(&tm)
                    && (tp.definite.contains(&a) || self.spread_sure(tm, a));
            }
        }
        (self.shadows(t, a) || self.shadows_with(t, a, |m, tm| m.fn_own_sure(tm, a)))
            && !self.chain_takes_set(t, a)
    }

    /// Rule FN-OWN: every object of constructor function layout `tm` owns `a`
    /// once `new` hands it out (`ctor_phase::own_keys`). Without it
    /// `new x.constructor()` in a method also makes `Object`s, whose
    /// constructors make more kinds, and the solve of decimal.js has no end.
    /// It holds while no accessor sits under a key the body reads through the
    /// chain, no `@@hasInstance` of the program or unknown code receives an
    /// instance, and `Object.prototype` refuses no store of `a`. Only lookups
    /// `settle_own_stopped` checks again rely on it.
    fn fn_own_sure(&self, tm: TmplId, a: Atom) -> bool {
        let TmplKind::FnInst { func } = self.tmpls[tm as usize].kind else {
            return false;
        };
        let Some((keys, reads)) = self.fn_own.get(&func) else {
            return false;
        };
        keys.contains(&a)
            && !self.objproto_set_fails(tm, a)
            && !reads
                .iter()
                .any(|&k| self.needs_accessor_walk(Key::Named(k)))
            && !self.has_instance_hooks.iter().any(|&n| {
                self.nodes[n as usize]
                    .pts
                    .to_sorted()
                    .into_iter()
                    .any(|t| t == TOP || self.tmpl_of(t) == Some(tm))
            })
    }

    /// ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor: the [[Set]] that
    /// would make own key `a` on an object `t` denotes (`this.a = v`) asks
    /// the object's prototype chain while the key is not own (step 1.b). A
    /// property found there decides it: an accessor takes the value (its
    /// setter runs, or the store fails without one, steps 5-7) and a
    /// non-writable data property refuses it (step 2.a). In both cases the
    /// object gains no own `a`, and a [[Get]] (10.1.8.1) is answered by the
    /// chain. True when some object the chain may pass (`proto_node`, from
    /// the birth chain on) may hold such a property under `a`:
    /// an accessor or a descriptor-defined key (`accessor_keys` of the
    /// object, the accessors and computed members of its template,
    /// `defined_keys`), an object a HARD operation met (defineProperty
    /// under a computed key, freeze / seal: its keys' attributes are no
    /// longer known), one the model does not hold (⊤), or an
    /// object whose [[Set]] is not the ordinary one or that holds
    /// non-writable keys from birth (a Proxy, a function, a native object).
    /// `%Object.prototype%` and the realm's prototypes are `shadows`'s
    /// (`reshaped_keys`, `objproto_accessor`). Nothing here is filed by
    /// event: `settle_own_stopped` re-checks every lookup an own key
    /// answered once the worklist is empty.
    fn chain_takes_set(&self, t: Tok, a: Atom) -> bool {
        if self.protodef_sabotage {
            return false;
        }
        let star = self.atom_index.get(crate::STAR_KEY).copied();
        let mut work: Vec<Tok> = Vec::new();
        let class_proto = |m: &Self, c: TmplId, work: &mut Vec<Tok>| {
            if let Some(&p) = m.tok_index.get(&TokKind::Proto(c)) {
                work.push(p);
            }
        };
        if let Some(c) = self.tmpl_of(t) {
            class_proto(self, c, &mut work);
        }
        if let Some(&pn) = self.proto_node.get(&t) {
            work.extend(self.nodes[pn as usize].pts.to_sorted());
        }
        let mut seen: Vec<Tok> = Vec::new();
        while let Some(o) = work.pop() {
            if seen.contains(&o) {
                continue;
            }
            seen.push(o);
            if o == TOP {
                return true;
            }
            if matches!(self.toks[o as usize], TokKind::ObjectProto)
                || builtins::realm_proto_of(self, o).is_some()
            {
                continue;
            }
            if self.hard.contains_key(&o)
                || self.accessor_keys.get(&o).is_some_and(|ks| {
                    self.accessor_key_in(ks, a) || star.is_some_and(|s| ks.contains(&s))
                })
            {
                return true;
            }
            // Only an ordinary object passes the store on by 10.1.9.2. A
            // Proxy's [[Set]] is its handler's (10.5.9); a function object
            // holds `name` and `length` as non-writable data (20.2.4); a
            // native object's [[Set]] is its own (10.4).
            match &self.toks[o as usize] {
                TokKind::Proxy(_)
                | TokKind::Func(..)
                | TokKind::Bound(_)
                | TokKind::ClassObj(_)
                | TokKind::BuiltinFn(_) => return true,
                TokKind::Obj(c, _)
                    if matches!(self.tmpls[*c as usize].kind, TmplKind::BObj { .. }) =>
                {
                    return true;
                }
                _ => {}
            }
            if let TokKind::Proto(c) | TokKind::Obj(c, _) = self.toks[o as usize] {
                let tp = &self.tmpls[c as usize];
                if tp.accessor_keys.contains(&a)
                    || tp.has_computed_members
                    || self.defined_keys.get(&c).is_some_and(|ks| ks.contains(&a))
                {
                    return true;
                }
                // The birth link of a class prototype: its parent's.
                if let (TokKind::Proto(_), Some(p)) = (&self.toks[o as usize], tp.parent) {
                    class_proto(self, p, &mut work);
                }
            }
            if let Some(&pn) = self.proto_node.get(&o) {
                work.extend(self.nodes[pn as usize].pts.to_sorted());
            }
        }
        false
    }

    /// Once the worklist is empty: the lookups an own key answered
    /// (`own_stopped`) whose key is no longer surely an own data property
    /// (`surely_own_data`: the chain gained an object, or an object of it a
    /// key, that takes the store) run again in full. True when that made
    /// new work.
    pub(crate) fn settle_own_stopped(&mut self) -> bool {
        if self.own_stopped.is_empty() {
            return false;
        }
        let mut toks: Vec<Tok> = self.own_stopped.keys().copied().collect();
        toks.sort_unstable();
        for t in toks {
            self.flush_own_stopped(t);
        }
        !self.wl.is_empty()
    }

    /// A lookup `act` of own key `a` on `t` answered by the own field alone
    /// (`surely_own_data`): filed for `flush_own_stopped`.
    pub(super) fn note_own_stopped(&mut self, origin: Tok, t: Tok, a: Atom, act: ChainAct) {
        self.file_shadow_index(t, a);
        self.own_stopped
            .entry(t)
            .or_default()
            .push((origin, a, act));
    }

    /// The lookups on `t` answered by an own key that is no longer surely an
    /// own data property run again, in full (chain and accessors).
    fn flush_own_stopped(&mut self, t: Tok) {
        let Some(reads) = self.own_stopped.remove(&t) else {
            return;
        };
        let mut kept = Vec::new();
        for (origin, a, act) in reads.into_list() {
            if self.surely_own_data(t, a) {
                kept.push((origin, a, act));
                continue;
            }
            match act {
                ChainAct::Load(dst, _) => self.load_from(origin, t, Key::Named(a), dst),
                ChainAct::Call(call) => self.method_on(t, Key::Named(a), call),
                _ => {}
            }
        }
        if !kept.is_empty() {
            let v = self.own_stopped.entry(t).or_default();
            for e in kept {
                v.push(e);
            }
        }
    }

    /// A lookup (a read or a method call) that skipped the builtin members
    /// (`shadows`): resumed by `flush_shadowed` once the key no longer
    /// shadows them.
    pub(crate) fn note_shadowed(&mut self, t: Tok, a: Atom, act: ChainAct) {
        self.shadowed.entry(t).or_default().push((a, act));
        self.file_shadow_index(t, a);
    }

    /// Files receiver `t` by key `a` and by the classes `shadows` and
    /// `surely_own_data` consult for it: the events that revoke either
    /// re-check its lookups (`flush_shadowed_toks`).
    fn file_shadow_index(&mut self, t: Tok, a: Atom) {
        if self.shadowed_keyed.insert((t, a)) {
            self.shadowed_by_key.entry(a).or_default().push(t);
        }
        if self.shadowed_classed.insert(t) {
            if let Some(c) = self.tmpl_of(t) {
                self.shadowed_by_class.entry(c).or_default().push(t);
            }
        }
    }

    /// The shadowed lookups of a key no longer shadowing once `a` may have
    /// been redefined (`shadowed_by_key`).
    fn flush_shadowed_key(&mut self, a: Atom) {
        let toks = self.shadowed_by_key.get(&a).cloned().unwrap_or_default();
        self.flush_shadowed_toks(toks);
    }

    /// Prototype `t` of a program class gained `key` as a defined key
    /// (`proto_defined_key`): `surely_own_data` and `class_holds` turn
    /// false for that key on every instance whose chain passes `t`, so the
    /// lookups an own key answered run again in full, chain and accessors
    /// included. Under the any-key or the numeric class every filed
    /// receiver is re-checked (each keeps the lookups that still hold).
    pub(crate) fn note_proto_key_defined(&mut self, t: Tok, key: Atom) {
        if !matches!(self.toks[t as usize], TokKind::Proto(_)) {
            return;
        }
        let k = &self.atoms[key as usize];
        if k == crate::STAR_KEY || k == crate::model::NUM_KEY {
            let mut toks: Vec<Tok> = self.shadowed.keys().copied().collect();
            toks.extend(self.own_stopped.keys().copied());
            self.flush_shadowed_toks(toks);
        } else {
            self.flush_shadowed_key(key);
        }
    }

    /// The shadowed lookups whose `shadows` consults one of classes `cs`
    /// (`shadowed_by_class`), after something changed on them.
    pub(crate) fn flush_shadowed_classes(&mut self, cs: &[TmplId]) {
        let mut toks = Vec::new();
        for c in cs {
            if let Some(v) = self.shadowed_by_class.get(c) {
                toks.extend(v.iter().copied());
            }
        }
        self.flush_shadowed_toks(toks);
    }

    /// An accessor on `Object.prototype` (E23): no own key shadows it, on
    /// any receiver.
    pub(crate) fn note_objproto_accessor(&mut self) {
        if !std::mem::replace(&mut self.objproto_accessor, true) {
            self.flush_shadowed(None);
            self.recheck_exports();
        }
    }

    /// Debug builds, at the end of a solve: every lookup still skipped
    /// still shadows; an event that revoked one without re-checking it
    /// would leave it here.
    #[cfg(debug_assertions)]
    pub(crate) fn assert_shadowed_complete(&self) {
        for (&t, reads) in &self.shadowed {
            for &(a, ..) in reads.list() {
                assert!(
                    self.shadows(t, a),
                    "wpfacts: lookup of {} on {} skipped the builtin members, \
                     but the key no longer shadows them",
                    self.atoms[a as usize],
                    self.tok_name(t)
                );
            }
        }
    }

    /// The builtin members a lookup of `key` on `t` finds unless an own key
    /// shadows them (`shadow_key`): those of `t`'s own kind
    /// and the chain's builtin prototypes; for a method call, each of them
    /// is a callee.
    pub(crate) fn builtin_members(&mut self, t: Tok, key: Key, act: ChainAct) {
        match act {
            ChainAct::Lookup { .. } => self.chain_step(0, t, t, key, act),
            ChainAct::Load(dst, _) => {
                let cv = self.cv(t, key);
                self.edge(cv, dst);
                self.with_b(|m| builtins::tok_load(m, t, key, dst));
            }
            ChainAct::Call(call) => {
                self.with_native(call, |m, call| builtins::own_method(m, t, key, call));
                // Methods on the chain (shared) and builtin prototype
                // methods.
                let cv = self.cv(t, key);
                self.bind_via(cv, call, t);
                let cp = self.cp(t);
                self.cons(
                    cp,
                    Cons::ProtoMethods {
                        origin: t,
                        key,
                        call,
                    },
                );
            }
            ChainAct::Store(_, _) => {}
        }
    }

    /// The shadowed reads (of `t`; `None`: of every receiver) whose key no
    /// longer shadows the builtin prototypes take their members now.
    pub(crate) fn flush_shadowed(&mut self, of: Option<Tok>) {
        let toks: Vec<Tok> = match of {
            Some(t) => vec![t],
            None => self.shadowed.keys().copied().collect(),
        };
        self.flush_shadowed_toks(toks);
    }

    /// The shadowed lookups of receivers `toks`, in receiver order.
    fn flush_shadowed_toks(&mut self, mut toks: Vec<Tok>) {
        toks.sort_unstable();
        toks.dedup();
        for t in toks {
            self.flush_own_stopped(t);
            let Some(reads) = self.shadowed.remove(&t) else {
                continue;
            };
            let mut kept = Vec::new();
            for (a, act) in reads.into_list() {
                if self.shadows(t, a) {
                    kept.push((a, act));
                    continue;
                }
                self.builtin_members(t, Key::Named(a), act);
            }
            if !kept.is_empty() {
                self.shadowed.insert(t, kept.into_iter().collect());
            }
        }
    }

    /// DECISIONS 234: key `key` (`None`: any key) of a builtin prototype may
    /// have been deleted or redefined (through ⊤, or on the prototype).
    pub(crate) fn reshape(&mut self, key: Option<Atom>) {
        let star = self.atom_index.get(crate::STAR_KEY).copied();
        match key {
            Some(a) if Some(a) != star => {
                if self.reshaped_keys.insert(a) {
                    if self.atoms[a as usize] == "length" {
                        self.ta_len_open_all();
                    }
                    self.flush_shadowed_key(a);
                }
            }
            _ => {
                if !std::mem::replace(&mut self.reshaped_any, true) {
                    self.ta_len_open_all();
                    self.flush_shadowed(None);
                }
            }
        }
        self.recheck_exports();
    }

    /// DECISIONS 234: key `key` (`None`: any key) of an object ⊤ denotes,
    /// an escaped one, may have been deleted or redefined.
    pub(crate) fn top_reshape(&mut self, key: Option<Atom>) {
        let star = self.atom_index.get(crate::STAR_KEY).copied();
        match key {
            Some(a) if Some(a) != star => {
                if !self.top_reshaped_any && self.top_reshaped_keys.insert(a) {
                    self.flush_shadowed_key(a);
                }
            }
            _ => {
                if !std::mem::replace(&mut self.top_reshaped_any, true) {
                    self.flush_shadowed(None);
                }
            }
        }
        self.recheck_exports();
        crate::host::legacy::replay_hidden(self);
    }

    /// The template of the object and its ancestor classes.
    fn inst_classes(&self, t: Tok) -> Vec<TmplId> {
        let Some(tm) = self.tmpl_of(t) else {
            return Vec::new();
        };
        let mut seen: Vec<TmplId> = Vec::new();
        let mut work = vec![tm];
        while let Some(c) = work.pop() {
            if seen.contains(&c) {
                continue;
            }
            seen.push(c);
            let tp = &self.tmpls[c as usize];
            work.extend(tp.parent);
            work.extend(tp.parent_links.iter().copied());
        }
        seen
    }

    /// DECISIONS 234: `t` escaped (`lose` false) or met a delete,
    /// defineProperty or `with` (`lose`): an own key of it may be gone.
    pub(crate) fn note_inst(&mut self, t: Tok, lose: bool) {
        let mut fresh: Vec<TmplId> = Vec::new();
        for c in self.inst_classes(t) {
            let f = if lose {
                self.inst_lose.insert(c)
            } else {
                self.inst_escaped.insert(c)
            };
            if f {
                fresh.push(c);
            }
        }
        self.json_reviver_flush(&fresh);
        if fresh.iter().any(|c| self.exports_tmpls.contains(c)) {
            self.recheck_exports();
        }
        // An escape revokes `surely_own_data` on the objects of these
        // classes; `shadows` only once a key may be redefined through ⊤.
        if !fresh.is_empty() {
            self.flush_shadowed_classes(&fresh);
        }
    }

    /// DECISIONS 242(2): a [[Get]], call or [[Set]] of `key` on `t` that may
    /// pass `t`'s own keys onto its prototype chain marks `t`'s template
    /// (`Template::chain_miss`). A definite own data key (DECISIONS 234's
    /// `definite`, or a key every spread source surely holds) stops it at
    /// the object; a key a class prototype of its chain defines stops it
    /// before `Object.prototype`.
    pub(crate) fn note_chain_miss(&mut self, t: Tok, key: Key) {
        let Some(tm) = self.tmpl_of(t) else {
            return;
        };
        let tpl = &self.tmpls[tm as usize];
        if tpl.chain_miss_open || !tpl.kind.is_fact_unit() {
            return;
        }
        if let Key::Named(a) = key {
            if self.is_private_atom(a) {
                return;
            }
            if !self.is_proto_key(key) && (tpl.definite.contains(&a) || self.spread_sure(tm, a)) {
                return;
            }
            let mut p = Some(tm);
            while let Some(c) = p {
                if self.tmpls[c as usize].proto_members.contains(&a) {
                    return;
                }
                p = self.tmpls[c as usize].parent;
            }
        }
        let open = match key {
            Key::Named(a) => !crate::builtins::object_final_read(&self.atoms[a as usize]),
            Key::Any(_) => true,
        };
        let tpl = &mut self.tmpls[tm as usize];
        tpl.chain_miss = true;
        tpl.chain_miss_open |= open;
    }
}
