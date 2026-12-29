//! Program-owned fields on runtime objects use the ordinary field graph.
//! Native token overlap is read in one direction; field storage is never
//! merged merely because the anonymous native may denote two distinct values.

use super::*;

impl Model {
    /// A non-callable namespace's program-owned property (rule R1).
    pub(crate) fn builtin_field(&mut self, t: Tok, key: Key) -> Option<NodeId> {
        let Key::Named(a) = key else { return None };
        if builtins::builtin_function(self, t) || !builtins::undeclared(self, t, a) {
            return None;
        }
        let n = self.field(t, a);
        if self.r1_holders.insert(t) && self.interp_runs {
            self.builtin_fields_sink(t, None);
        } else if self.realm_held {
            self.realm_hold_tok(t, None);
        }
        Some(n)
    }

    /// Join the fields of each token that may denote this native. `visits`
    /// keeps the ordinary read/call dependencies for native tokens minted
    /// later; every edge ends at the use, never another token's storage.
    pub(crate) fn builtin_field_use(&mut self, t: Tok, key: Key, act: ChainAct) {
        if !builtins::builtin_function(self, t) {
            return;
        }
        if !self.visit_insert(t, (t, key, act)) {
            return;
        }
        // Rule R-FAM: a read of a family summary is the join of its
        // members' reads: each member a value, so it is one of the holders.
        crate::builtins::family_member_toks(self, t);
        let holders = self.native_holders(t);
        for h in holders {
            self.native_field_at(t, h, key, act);
        }
    }

    /// SPREADOWN: a copy from builtin function value `t` (CopyDataProperties,
    /// ECMA-262 7.3.25, for a spread 13.2.5.5, a rest 14.3.3.3 and
    /// `Object.assign` 20.1.2.1) reads `t.[[OwnPropertyKeys]]()` and copies
    /// the enumerable own keys only. A realm-declared own property of a
    /// builtin function is not enumerable (ECMA-262 18: unless specified
    /// otherwise every data property of a built-in object is
    /// { [[Enumerable]]: false }), so the copy takes the program-owned own
    /// fields of each value `t` may denote and runs its own accessors; an
    /// inherited value (Function.prototype's, Object.prototype's) is never
    /// copied, unlike a [[Get]] of some key (`builtin_field_use`).
    pub(crate) fn builtin_own_copy(&mut self, t: Tok, dst: NodeId) {
        if !builtins::builtin_function(self, t) {
            return;
        }
        let e = self.own_copies.entry(t).or_default();
        self.work.set(
            self.work.get()
                + if self.work_sabotage {
                    0
                } else {
                    e.len() as u64 + 1
                },
        );
        if e.contains(&dst) {
            return;
        }
        e.push(dst);
        crate::builtins::family_member_toks(self, t);
        for h in self.native_holders(t) {
            self.native_own_copy_at(t, h, dst);
        }
    }

    fn native_own_copy_at(&mut self, origin: Tok, holder: Tok, dst: NodeId) {
        let key = Key::any();
        let n = self.key_fields(holder, key);
        self.edge(n, dst);
        let act = ChainAct::Load(dst, self.thrown);
        self.accessor_hit(origin, holder, key, act);
    }

    fn native_field_at(&mut self, origin: Tok, holder: Tok, key: Key, act: ChainAct) {
        if matches!(act, ChainAct::Lookup { .. }) {
            self.accessor_walk(origin, holder, key, act);
            return;
        }
        // A lookup subscribes to the field. Only a store or an enumerable
        // definition gives the holder an enumerable own key.
        match act {
            ChainAct::Load(dst, _) => {
                let n = if self.is_elem_key(key) {
                    self.num_fields(holder)
                } else {
                    match key {
                        Key::Named(a) => self.field_r(holder, a),
                        Key::Any(_) => self.key_fields(holder, key),
                    }
                };
                self.edge(n, dst);
            }
            ChainAct::Call(call) => {
                let n = if self.is_elem_key(key) {
                    self.num_fields(holder)
                } else {
                    match key {
                        Key::Named(a) => self.field_r(holder, a),
                        Key::Any(_) => self.key_fields(holder, key),
                    }
                };
                self.bind_via(n, call, origin);
            }
            ChainAct::Store(_, _) | ChainAct::Lookup { .. } => {}
        }
        if holder != origin && !self.is_elem_key(key) {
            match act {
                ChainAct::Load(dst, _) => {
                    self.with_b(|m| builtins::native_own_load(m, origin, holder, key, dst));
                }
                ChainAct::Call(call) => {
                    let value = self.node_l("native-own-value");
                    self.with_b(|m| builtins::native_own_load(m, origin, holder, key, value));
                    self.bind_via(value, call, origin);
                }
                ChainAct::Store(_, _) | ChainAct::Lookup { .. } => {}
            }
        }
        // A function value's inherited fields are observations of the same
        // denotation as its own fields. Keep edges at the use: sharing the
        // prototype storage would make Any an equivalence relation. A key
        // the namespace `origin` owns ends the lookup at `origin` (ECMA-262
        // 10.1.8.1 OrdinaryGet; `Promise.all`, 27.2.4.1): where `holder`
        // denotes `origin`, its chain is not read.
        let owned = matches!(key, Key::Named(a) if builtins::namespace_owns(self, origin, a));
        if holder != origin && !self.is_elem_key(key) && !owned {
            if self.is_proto_key(key)
                && let ChainAct::Load(dst, _) = act
            {
                self.proto_value_at(holder, dst);
            }
            let cv = self.cv(holder, key);
            match act {
                ChainAct::Load(dst, _) => self.edge(cv, dst),
                ChainAct::Call(call) => self.bind_via(cv, call, origin),
                ChainAct::Store(_, _) | ChainAct::Lookup { .. } => {}
            }
        }
        self.accessor_walk(origin, holder, key, act);
    }

    pub(super) fn descriptor_holder(&mut self, t: Tok, key: Key, fields: [NodeId; 3]) {
        if builtins::builtin_function(self, t) {
            let uses = self.native_descriptor_uses.entry(t).or_default();
            if uses.contains(&(key, fields)) {
                return;
            }
            uses.push((key, fields));
            crate::builtins::family_member_toks(self, t);
            for h in self.native_holders(t) {
                if h != t && self.shared_field_holder(h) {
                    self.descriptor_shared(h, key, fields);
                } else {
                    self.descriptor_at(h, key, fields);
                }
            }
        } else {
            self.descriptor_at(t, key, fields);
        }
    }

    /// The holder `native_holders` adds beside a builtin function value: the
    /// one object holding the program's own fields of every builtin
    /// function (`Shared::BuiltinFn`) or of every `Object.prototype` method.
    fn shared_field_holder(&self, h: Tok) -> bool {
        matches!(
            self.toks[h as usize],
            TokKind::BuiltinFn(Native::Any) | TokKind::Builtin(BuiltinNs::ObjectProtoMethod)
        )
    }

    /// `t`'s descriptor through the shared field holder `h` of a builtin
    /// function value `t` (`descriptor_holder`): the fields the program
    /// wrote there and its accessors, as a load through it takes the field
    /// (`native_field_at`). `t`'s own realm properties are `t`'s
    /// (`descriptor_at(t)`); `h` stands for no function of its own here.
    fn descriptor_shared(&mut self, h: Tok, key: Key, [value, get, set]: [NodeId; 3]) {
        self.rest_used(h);
        let field = self.key_fields(h, key);
        self.edge(field, value);
        self.own_accessor_lookup(h, key, get, false);
        self.own_accessor_lookup(h, key, set, true);
    }

    fn descriptor_at(&mut self, t: Tok, key: Key, [value, get, set]: [NodeId; 3]) {
        self.descriptor_data(t, key, value);
        if t == TOP {
            self.add_tok(get, TOP);
            self.add_tok(set, TOP);
        } else {
            self.own_accessor_lookup(t, key, get, false);
            self.own_accessor_lookup(t, key, set, true);
            // A strict function's `arguments.callee` is an accessor whose
            // getter and setter are %ThrowTypeError% (10.4.4.6 step 8).
            if self.is_args(t) && self.key_may_name_str(key, "callee") {
                let thrower = builtins::throw_type_error(self);
                self.add_tok(get, thrower);
                self.add_tok(set, thrower);
            }
        }
    }

    /// A newly minted native joins the reads already registered on tokens
    /// whose denotations overlap it. Reuse the ordinary holder visits rather
    /// than recording a separate native-field registry.
    pub(crate) fn builtin_token_created(&mut self, t: Tok) {
        if !builtins::builtin_function(self, t) {
            if self.interp_runs && matches!(self.toks[t as usize], TokKind::Builtin(_)) {
                self.builtin_fields_sink(t, None);
            } else if self.realm_held {
                self.realm_hold_tok(t, None);
            }
            return;
        }
        let mut uses = Vec::new();
        // Negative control `isetread`: the members' reads made before the
        // summary was minted do not join it either.
        let skip = self.iset_read_sabotage && !builtins::summary_natives(self, t).is_empty();
        for holder in self.native_holders(t).into_iter().filter(|_| !skip) {
            if let Some(registered) = self.visits.get(&holder) {
                for &(origin, key, act) in registered {
                    self.charge_work(1);
                    if origin == holder {
                        uses.push((origin, key, act));
                    }
                }
            }
        }
        for (origin, key, act) in uses {
            self.native_field_at(origin, t, key, act);
        }
        let mut descriptors = Vec::new();
        for h in self.native_holders(t) {
            if let Some(uses) = self.native_descriptor_uses.get(&h) {
                descriptors.extend_from_slice(uses);
            }
        }
        for (key, fields) in descriptors {
            self.descriptor_at(t, key, fields);
        }
        let mut copies = Vec::new();
        for holder in self.native_holders(t) {
            for &d in self.own_copies.get(&holder).map_or(&[][..], |v| &v[..]) {
                self.charge_work(1);
                copies.push((holder, d));
            }
        }
        for (origin, d) in copies {
            self.native_own_copy_at(origin, t, d);
        }
        if self.realm_held {
            let reason = match self.hold_reason {
                Some(r) if !self.interp_runs => r,
                _ => self.reason(if self.interp_runs {
                    "built-in function object interpreted code may read"
                } else {
                    "an intrinsic of the realm: unknown code holds the realm"
                }),
            };
            self.escape(t, reason);
        }
    }

    /// Exact values can overlap only themselves and the existing wildcard
    /// values. A wildcard walks the interning index's builtin values. Every
    /// candidate is charged, including values the overlap predicate rejects.
    fn native_holders(&self, t: Tok) -> Vec<Tok> {
        if matches!(
            self.toks[t as usize],
            TokKind::BuiltinFn(Native::Any) | TokKind::Builtin(BuiltinNs::ObjectProtoMethod)
        ) {
            return self
                .tok_index
                .builtin_values()
                .copied()
                .filter(|&h| {
                    self.charge_work(1);
                    builtins::native_may_be(self, t, h)
                })
                .collect();
        }
        let mut candidates = vec![t];
        for kind in [
            TokKind::BuiltinFn(Native::Any),
            TokKind::Builtin(BuiltinNs::ObjectProtoMethod),
        ] {
            if let Some(&h) = self.tok_index.get(&kind) {
                candidates.push(h);
            }
        }
        // Rule R-FAM: the family summaries `native_may_be` can admit (those
        // listing `t`, or for a summary those sharing a member with it,
        // through `family_by_member`) and, for a summary, the members it
        // denotes that exist as values. (Negative control `isetread`: a
        // member's read skips the summaries.)
        if !self.iset_read_sabotage || !builtins::summary_natives(self, t).is_empty() {
            let own;
            let natives: &[Native] = match self.toks[t as usize] {
                TokKind::BuiltinFn(n @ Native::Member { .. }) => {
                    own = [n];
                    &own
                }
                _ => builtins::summary_natives(self, t),
            };
            for n in natives {
                let Native::Member { identity, .. } = n else {
                    continue;
                };
                for &i in self.family_by_member.get(identity).into_iter().flatten() {
                    if let Some(&h) = self.tok_index.get(&TokKind::BuiltinFn(Native::Family(i))) {
                        candidates.push(h);
                    }
                }
            }
        }
        for n in builtins::summary_natives(self, t) {
            if let Some(&h) = self.tok_index.get(&TokKind::BuiltinFn(*n)) {
                candidates.push(h);
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        candidates.retain(|&h| {
            self.charge_work(1);
            builtins::native_may_be(self, t, h)
        });
        candidates
    }

    /// Non-callable runtime objects retain the namespace escape rule.
    /// Callable objects enter `escape_inner`, just like program objects.
    pub(crate) fn builtin_fields_sink(&mut self, t: Tok, reason: Option<u32>) {
        if t == TOP {
            return;
        }
        if builtins::builtin_function(self, t) {
            let r = reason.unwrap_or_else(|| {
                self.reason("built-in function object interpreted code may read")
            });
            self.escape(t, r);
            return;
        }
        if builtins::global_object(self, t) {
            return;
        }
        let holder = match self.toks[t as usize] {
            TokKind::Builtin(_) => t,
            _ => return,
        };
        self.r1_sinks[0] += 1;
        if self.r1_holders.contains(&holder) {
            self.r1_sinks[1] += 1;
        }
        // Unknown code can install an own member even when the intrinsic
        // prototype refuses additions. Ordinary reads replay that write.
        // Whole program (owner premise 2026-11-19), unknown code never
        // writes an intrinsic it reaches through a handed value; program
        // stores onto it are recorded where they are made, and the field
        // sink below still hands their values over. Code the analysis does
        // not see (`foreign_code`) may.
        if self.foreign_code() {
            builtins::note_native_write(
                self,
                holder,
                None,
                "built-in object given to unknown code",
            );
        }
        let r = reason
            .unwrap_or_else(|| self.reason("field of a built-in object interpreted code may read"));
        let all = self.all_fields(holder);
        self.sink_node(all, r);
        builtins::host_prototype_escapes(self, holder, r);
        self.held_state_sink(holder, r);
    }

    /// Rule KEPT-STATE: a host object keeps program functions in its
    /// internal slots (ECMA-262 6.1.7.2: the listeners `process` or
    /// `node:cluster` holds). An operation the model does not describe on
    /// it, one of its own members run by the program or any member run by
    /// code that was handed the object, may run them with any arguments:
    /// what the slots hold, now or later (`field_r`), leaves, as the slots
    /// of an escaped program object do (`escape_inner`).
    pub(crate) fn held_state_sink(&mut self, t: Tok, reason: u32) {
        if self.held_state_sabotage || self.held_state.insert(t, reason).is_some() {
            return;
        }
        for a in self.field_keys.get(&t).cloned().unwrap_or_default() {
            if self.is_internal_atom(a) {
                let n = self.fields[&(t, a)];
                self.cons(n, Cons::TopSink { reason });
            }
        }
    }

    /// Unknown code exists: it holds the realm (ECMA-262 9.3: every
    /// intrinsic is reachable from the global object it can name), not only
    /// what the program hands it. One seed, once (`realm_held`, monotone):
    /// each intrinsic token the model has is held (`realm_hold_tok`); each
    /// one minted later is held when minted (`builtin_token_created`,
    /// `builtin_field`).
    #[track_caller]
    pub(crate) fn hold_realm(&mut self, reason: u32) {
        if self.realm_held {
            return;
        }
        // `hold_ledger`: recorded, never held (the solve goes on past it).
        if let Some(l) = self.ledger.as_mut() {
            return l.realm("realm", reason, std::panic::Location::caller());
        }
        if self.prov.is_some() {
            self.why_hold("hold_realm", u32::MAX, None);
            self.why_realm("hold_realm");
        }
        if self.restart_on_hold {
            self.hold_restart = true;
            self.aborted = true;
            return;
        }
        self.realm_held = true;
        if self.stop_top.is_some() {
            let w = self
                .reasons
                .get(reason as usize)
                .cloned()
                .unwrap_or_default();
            self.seed_realm(&w);
        }
        self.hold_reason = Some(reason);
        self.realm_widen_strs();
        let mut hs: Vec<Tok> = self.r1_holders.iter().copied().collect();
        hs.extend((0..self.toks.len() as Tok).filter(|&t| {
            matches!(self.toks[t as usize], TokKind::Builtin(_))
                || builtins::builtin_function(self, t)
        }));
        hs.sort_unstable();
        hs.dedup();
        for h in hs {
            self.realm_hold_tok(h, Some(reason));
        }
        builtins::note_realm_held(self);
        builtins::realm_reaches_pools(self);
    }

    /// Unknown code exists: every String form that held only while it did
    /// not (rule M9's exclusion entries; `realm_str_dsts`) is any string.
    pub(crate) fn realm_widen_strs(&mut self) {
        self.settle_texts_widen();
        for d in std::mem::take(&mut self.realm_str_dsts) {
            self.add_s(d, &[], prim::STR, STRS_ALL);
        }
    }

    /// Unknown code holds intrinsic `t`: a built-in function as one handed
    /// to it (`escape`: it may store any key on it, call it with anything,
    /// and the program's reads of its fields see what it stored); a
    /// namespace's program fields (rule R1) are read there. It never
    /// replaces an intrinsic's own members: a held function stays that
    /// native, `console.log` stays the realm's (unlike interpreted code,
    /// `builtin_fields_sink`, whose writes the model replays).
    pub(crate) fn realm_hold_tok(&mut self, t: Tok, reason: Option<u32>) {
        if t == TOP {
            return;
        }
        let r = match reason.or(self.hold_reason) {
            Some(r) => r,
            None => self.reason("an intrinsic of the realm: unknown code holds the realm"),
        };
        if builtins::builtin_function(self, t) {
            return self.escape(t, r);
        }
        if builtins::global_object(self, t) || !matches!(self.toks[t as usize], TokKind::Builtin(_))
        {
            return;
        }
        let all = self.all_fields(t);
        self.sink_node(all, r);
        builtins::host_prototype_escapes(self, t, r);
    }

    /// Interpreted code can obtain native functions by their realm paths.
    #[track_caller]
    pub(crate) fn builtin_fields_interp(&mut self) {
        if self.ledger.is_some() {
            let r = self.reason("interpreted code runs");
            if let Some(l) = self.ledger.as_mut() {
                l.realm("interp", r, std::panic::Location::caller());
            }
            return;
        }
        if crate::unksrc::on() {
            crate::unksrc::note("interp", "interpreted code runs", u32::MAX, u32::MAX);
            if !self.realm_held {
                crate::unksrc::held("interp", "interpreted code runs", u32::MAX, u32::MAX);
            }
        }
        if self.keysnap.is_some() && !self.realm_held {
            self.keysnap_at(
                true,
                "interpreted code (builtin_fields_interp)",
                None,
                u32::MAX,
                None,
            );
        }
        if !self.realm_held && self.prov.is_some() {
            self.why_hold("interp", u32::MAX, None);
            self.why_realm("interp");
        }
        // Interpreted code can be the first holder even when no global
        // field has escaped yet. Apply the same whole-program restart as
        // hold_realm. The seeded solve still runs the interpreter sinks.
        if !self.realm_held && self.restart_on_hold {
            let r = self.reason("interpreted code runs");
            self.hold_realm(r);
            return;
        }
        self.realm_held = true;
        if self.stop_top.is_some() {
            self.seed_realm("interpreted code runs");
        }
        self.realm_widen_strs();
        let mut hs: Vec<Tok> = self.r1_holders.iter().copied().collect();
        hs.extend((0..self.toks.len() as Tok).filter(|&t| {
            matches!(self.toks[t as usize], TokKind::Builtin(_))
                || builtins::builtin_function(self, t)
        }));
        hs.sort_unstable();
        hs.dedup();
        for h in hs {
            self.builtin_fields_sink(h, None);
        }
        builtins::note_realm_held(self);
        builtins::realm_reaches_pools(self);
    }
}
