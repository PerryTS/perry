use super::*;

impl Model {
    /// May `t` be an array, or a prototype on an array's chain other than
    /// the builtin prototypes (an Array subclass's)?
    pub fn tok_on_array_chain(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::Top => true,
            TokKind::Obj(tm, _) | TokKind::Proto(tm) => self.tmpl_may_be_array(tm),
            _ => false,
        }
    }

    /// May an instance of `tm` be an Array exotic object: an array site, or
    /// a class whose heritage may reach `Array` (an unknown parent value
    /// included)?
    pub fn tmpl_may_be_array(&self, mut tm: TmplId) -> bool {
        for _ in 0..=self.tmpls.len() {
            let tpl = &self.tmpls[tm as usize];
            match &tpl.kind {
                TmplKind::Arr { .. } => return true,
                TmplKind::Class { .. } => {}
                _ => return false,
            }
            if tpl.parent_value.is_some() {
                return true;
            }
            if let Some((_, n)) = &tpl.native_parent {
                return n == "Array";
            }
            match tpl.parent {
                Some(p) => tm = p,
                None => return false,
            }
        }
        true
    }

    /// `tmpl_may_be_array` with each `extends` value read as the solve has
    /// it now: a value that holds only program classes is an Array exotic
    /// object's parent only if one of those classes may be (a class a
    /// mixin function returns is not); any other token (`Array`, another
    /// builtin, ⊤) may be. A primitive parent other than null throws at
    /// class definition (no instance); null is no Array. The answer only
    /// grows with the solve, so a write it holds back now is asked again
    /// when the solve is done (`array_member_unsure`).
    pub fn tmpl_may_be_array_now(&self, tm: TmplId) -> bool {
        let mut stack = vec![tm];
        let mut seen = crate::pts::FxHashSet::default();
        while let Some(mut tm) = stack.pop() {
            while seen.insert(tm) {
                let tpl = &self.tmpls[tm as usize];
                match &tpl.kind {
                    TmplKind::Arr { .. } => return true,
                    TmplKind::Class { .. } => {}
                    _ => break,
                }
                if let Some((pv, _)) = tpl.parent_value {
                    for t in self.nodes[pv as usize].pts.to_sorted() {
                        match self.toks[t as usize] {
                            TokKind::ClassObj(p) => stack.push(p),
                            _ => return true,
                        }
                    }
                    break;
                }
                if let Some((_, n)) = &tpl.native_parent {
                    if n == "Array" {
                        return true;
                    }
                    break;
                }
                match tpl.parent {
                    Some(p) => tm = p,
                    None => break,
                }
            }
        }
        false
    }

    /// `tok_on_array_chain` by `tmpl_may_be_array_now`.
    fn tok_on_array_chain_now(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::Top => true,
            TokKind::Obj(tm, _) | TokKind::Proto(tm) => self.tmpl_may_be_array_now(tm),
            _ => false,
        }
    }

    /// Can the key of computed store `s` name `@@iterator` or `__proto__`
    /// (a string, a symbol or an object; a number names an element)?
    fn keyed_store_may_name_member(&self, s: SiteId) -> bool {
        let Some(k) = self.stores[s as usize].key_value else {
            return true;
        };
        let n = &self.nodes[k as usize];
        n.dropped || !n.pts.is_empty() || n.prim & (prim::STR | prim::SYMBOL) != 0
    }

    /// Record a write under `key` (`None`: a definition or prototype change
    /// whose key the model does not keep) onto `t` that may change which
    /// `@@iterator` an array finds ([`Model::array_member_write`]). The
    /// builtin prototypes and ⊤ are in `native_writes`
    /// ([`Model::array_iteration_writes`]).
    pub fn note_array_member_write(
        &mut self,
        t: Tok,
        key: Option<Key>,
        site: Option<SiteId>,
        what: &str,
    ) {
        if self.array_member_write.is_some() || t == TOP || !self.tok_on_array_chain(t) {
            return;
        }
        // On a class whose `extends` value holds no Array parent yet: asked
        // again when the solve is done (`array_member_unsure`).
        if !self.tok_on_array_chain_now(t) {
            let site = match key {
                Some(Key::Any(_)) => site,
                _ => None,
            };
            let hit = match key {
                None | Some(Key::Any(_)) => true,
                Some(Key::Named(a)) => matches!(
                    self.atoms[a as usize].as_str(),
                    crate::builtins::WK_ITERATOR | "__proto__" | crate::STAR_KEY
                ),
            };
            if hit
                && !self
                    .array_member_unsure
                    .iter()
                    .any(|&(x, s, _)| x == t && s == site)
            {
                let on = self.tok_name(t);
                let r = self.reason(&format!("{what} on {on}"));
                self.array_member_unsure.push((t, site, r));
            }
            return;
        }
        let hits = match key {
            // A computed store's key is decided when the solve is done (its
            // site may record the key node only after this store applied).
            Some(Key::Any(_)) if site.is_some() => {
                let s = site.unwrap();
                if !self.array_keyed_stores.iter().any(|&(x, _)| x == s) {
                    let on = self.tok_name(t);
                    let r = self.reason(&format!("{what} under a computed key on {on}"));
                    self.array_keyed_stores.push((s, r));
                }
                false
            }
            None | Some(Key::Any(_)) => true,
            Some(Key::Named(a)) => matches!(
                self.atoms[a as usize].as_str(),
                crate::builtins::WK_ITERATOR | "__proto__" | crate::STAR_KEY
            ),
        };
        if hits {
            let on = self.tok_name(t);
            self.array_member_write = Some(self.reason(&format!("{what} on {on}")));
        }
    }

    /// The writes onto the builtin prototypes or ⊤ among
    /// [`Model::array_iteration_writes`] (reason ids): `.0` one that may
    /// change `%Array.prototype%[@@iterator]` (under `Symbol.iterator`,
    /// `__proto__` or any key), `.1` one that may change `next` or `return`
    /// on `%ArrayIteratorPrototype%`'s chain. Of all writes, only these
    /// reach the `@@iterator` an Array born with `%Array.prototype%`
    /// inherits (rule RP2, `Model::record_entry_holds`).
    pub(crate) fn array_proto_iteration_writes(&self) -> (Option<u32>, Option<u32>) {
        let objproto = self.tok_index.get(&TokKind::ObjectProto).copied();
        let mut member: Option<u32> = None;
        let mut close: Option<u32> = None;
        // The first reason by id, so the answer does not depend on hashing.
        let first = |slot: &mut Option<u32>, r: u32| *slot = Some(slot.map_or(r, |s| s.min(r)));
        for (&(t, k), w) in &self.native_writes {
            let r = w.reason;
            if t != TOP && Some(t) != objproto {
                continue;
            }
            let name = k.map(|a| self.atoms[a as usize].as_str());
            if matches!(name, None | Some("next" | "return")) {
                first(&mut close, r);
            }
            if matches!(
                name,
                None | Some(crate::builtins::WK_ITERATOR | "__proto__")
            ) {
                first(&mut member, r);
            }
        }
        (member, close)
    }

    /// #13645: the program facts array iteration rests on, each `None` when
    /// compiled code never breaks it. `.0`: an array's `@@iterator` may not
    /// be the builtin (a write under `Symbol.iterator`, `__proto__` or any
    /// key on a builtin prototype or ⊤, [`Model::array_member_write`], or an
    /// Array subclass that defines a computed or `@@iterator` member).
    /// `.1`: `%ArrayIteratorPrototype%` or a prototype on its chain may gain
    /// or change `next` or `return` (a write under one of them or under any
    /// key, or a prototype change, on a builtin prototype (they collapse
    /// into `ObjectProto`) or ⊤).
    pub fn array_iteration_writes(&self) -> (Option<String>, Option<String>) {
        let (member, close) = self.array_proto_iteration_writes();
        let keyed = self
            .array_keyed_stores
            .iter()
            .find_map(|&(s, r)| self.keyed_store_may_name_member(s).then_some(r));
        let unsure = self.array_member_unsure.iter().find_map(|&(t, s, r)| {
            (self.tok_on_array_chain_now(t)
                && s.is_none_or(|s| self.keyed_store_may_name_member(s)))
            .then_some(r)
        });
        let mut member = member
            .or(self.array_member_write)
            .or(keyed)
            .or(unsure)
            .map(|r| self.reasons[r as usize].clone());
        if member.is_none() {
            let wk = self.atom_index.get(crate::builtins::WK_ITERATOR).copied();
            member = (0..self.tmpls.len() as TmplId)
                .find(|&tm| {
                    let tpl = &self.tmpls[tm as usize];
                    matches!(tpl.kind, TmplKind::Class { .. })
                        && (tpl.has_computed_members
                            || wk.is_some_and(|a| {
                                tpl.proto_members.contains(&a) || tpl.accessor_keys.contains(&a)
                            }))
                        && self.tmpl_may_be_array_now(tm)
                })
                .map(|tm| {
                    format!(
                        "Array subclass {} defines a computed or @@iterator member",
                        self.tmpls[tm as usize].display
                    )
                });
        }
        (member, close.map(|r| self.reasons[r as usize].clone()))
    }

    /// Record a write under `key` onto `t` that may reach
    /// `%Function.prototype%`'s bind metadata or borrowed call methods
    /// ([`Model::fnproto_write`], [`Model::fnproto_borrow_write`]). `key` `None`: an operation whose key the
    /// model does not keep (a definition, a deletion).
    pub fn note_fnproto_write(&mut self, t: Tok, key: Option<Key>, what: &str) {
        // P-N1: whole program, ⊤ is never `%Object.prototype%`, also when
        // interpreted code may run (`Model::foreign_code`).
        if t == TOP && !self.foreign_code() {
            return;
        }
        if !(t == TOP || matches!(self.toks[t as usize], TokKind::ObjectProto)) {
            return;
        }
        let key_name = match key {
            Some(Key::Named(a)) => Some(self.atoms[a as usize].as_str()),
            _ => None,
        };
        let any = key_name.is_none() || key_name == Some(crate::STAR_KEY);
        let bind = any || matches!(key_name, Some("bind" | "name" | "length"));
        let borrow = any || matches!(key_name, Some("call" | "apply"));
        if (bind && self.fnproto_write.is_none()) || (borrow && self.fnproto_borrow_write.is_none())
        {
            let on = if t == TOP {
                "a value from unmodeled code"
            } else {
                "a builtin prototype"
            };
            let reason = self.reason(&format!("{what} on {on}"));
            if bind && self.fnproto_write.is_none() {
                self.fnproto_write = Some(reason);
            }
            if borrow && self.fnproto_borrow_write.is_none() {
                self.fnproto_borrow_write = Some(reason);
            }
        }
    }

    /// The element key: an element read of an array-like (iteration, array
    /// callbacks) sees its elements, not the builtin methods a computed key
    /// could also name; on anything else it is a computed read (`Key::Any`).
    pub fn elem_key(&mut self) -> Key {
        Key::Named(self.atom(ELEM))
    }

    pub fn is_elem_key(&self, k: Key) -> bool {
        matches!(k, Key::Named(a) if self.atoms[a as usize] == ELEM)
    }

    /// The key of a Number-or-BigInt computed store (`DIGITS`).
    pub fn digits_key(&mut self) -> Key {
        Key::Named(self.atom(DIGITS))
    }

    pub fn is_digits_key(&self, k: Key) -> bool {
        matches!(k, Key::Named(a) if self.atoms[a as usize] == DIGITS)
    }

    /// The iteration key: what iterating a value yields WITHOUT its
    /// protocol (`Gen::iterate` models `[Symbol.iterator]().next().value`
    /// beside it): an array-like's elements; a program object or function
    /// yields nothing that way; a runtime object is a computed read.
    pub fn iter_key(&mut self) -> Key {
        Key::Named(self.atom(ITER_ELEM))
    }

    pub fn is_iter_key(&self, k: Key) -> bool {
        matches!(k, Key::Named(a) if self.atoms[a as usize] == ITER_ELEM)
    }

    /// The protocol value key: what an iteration consumer (a for-of step,
    /// spread, `Array.from`, a collection constructor) reads from a `next()`
    /// result it has seen is not done. Such a consumer never reads the done
    /// result's value. On a builtin iterator's `IterResult` it is the
    /// yielded values (`#yield`, without the done result's `undefined`); on
    /// any other object it is `value`.
    pub fn yield_key(&mut self) -> Key {
        Key::Named(self.atom(YIELD_VALUE))
    }

    pub fn is_yield_key(&self, k: Key) -> bool {
        matches!(k, Key::Named(a) if self.atoms[a as usize] == YIELD_VALUE)
    }

    pub fn atom(&mut self, s: &str) -> Atom {
        if let Some(&a) = self.atom_index.get(s) {
            return a;
        }
        let a = self.fresh_atom(s);
        self.atom_index.insert(s.to_string(), a);
        a
    }

    /// One atom per process-wide runtime symbol, distinct from every String
    /// and from other symbols with the same description.
    pub fn runtime_symbol_atom(&mut self, index: u32) -> Atom {
        if let Some(&atom) = self.runtime_symbol_atoms.get(&index) {
            return atom;
        }
        let atom = self.fresh_atom(&format!("runtime symbol {index}"));
        self.runtime_symbol_atoms.insert(index, atom);
        self.runtime_symbol_ids.insert(atom, index);
        atom
    }

    /// The key of a class private field, by its storage key
    /// (`perry_hir::private_names`): its own atom, never a public key's.
    /// The runtime keeps the entry apart from a public property of the same
    /// spelling (`ENTRY_PRIVATE`), only the class body names it (through
    /// `Expr::PrivateGuard`), and no reflection lists it.
    pub fn private_atom(&mut self, storage: &str) -> Atom {
        if let Some(&a) = self.private_atoms.get(storage) {
            return a;
        }
        let a = self.fresh_atom(storage);
        self.private_atoms.insert(storage.to_string(), a);
        a
    }

    pub(crate) fn internal_atom(&mut self, label: &str) -> Atom {
        if let Some(&a) = self.internal_atoms.get(label) {
            return a;
        }
        let a = self.fresh_atom(label);
        self.internal_atoms.insert(label.to_owned(), a);
        a
    }

    pub(crate) fn is_internal_atom(&self, a: Atom) -> bool {
        self.internal_atoms.get(&self.atoms[a as usize]) == Some(&a)
    }

    fn fresh_atom(&mut self, s: &str) -> Atom {
        let a = self.atoms.len() as Atom;
        self.atoms.push(s.to_string());
        self.note_atom_numeric();
        a
    }

    /// [`Model::atom_numeric`] up to the last atom.
    fn note_atom_numeric(&mut self) {
        while self.atom_numeric.len() < self.atoms.len() {
            let n = crate::solve::numeric_key(&self.atoms[self.atom_numeric.len()]);
            self.atom_numeric.push(n);
        }
    }

    /// Is atom `a` a numeric key ([`crate::solve::numeric_key`])?
    pub fn numeric_atom(&self, a: Atom) -> bool {
        self.atom_numeric
            .get(a as usize)
            .copied()
            .unwrap_or_else(|| crate::solve::numeric_key(&self.atoms[a as usize]))
    }

    /// `a` is a class private field's key (`private_atom`).
    pub fn is_private_atom(&self, a: Atom) -> bool {
        self.private_atoms.get(&self.atoms[a as usize]) == Some(&a)
    }

    /// Record one relation line, tagged with the current phase.
    #[inline]
    pub fn rel(&mut self, line: impl FnOnce() -> String) {
        if let Some(r) = self.relations.as_mut() {
            let mut l = String::with_capacity(48);
            l.push(self.rel_phase as char);
            l.push(' ');
            l.push_str(&line());
            r.push(l);
        }
    }

    /// Code the analysis does not see may run beside the program: per unit
    /// (the other units), an unseen module, or the linked interpreter. All
    /// three are known before the solve. Only then may a value the analysis
    /// does not model be a built-in prototype, a built-in constructor or the
    /// global object (premise P-N1, owner 2026-11-23: whole program, the
    /// program reaches an intrinsic only by its name, by a declared builtin
    /// result or by modeled reflection). Interpreted code is no foreign code
    /// here (owner rule 2026-11-29: it never weakens a fact): an intrinsic it
    /// hands back that the program then writes is the program's design flaw,
    /// so a program write onto ⊤ writes no intrinsic while it may run. What
    /// it writes itself is the DEC 150 summary node.
    pub(crate) fn foreign_code(&self) -> bool {
        self.unit_mode || self.unseen_module_runs
    }

    /// INTERP PREMISE (owner 2026-11-29): may code the analysis does not see
    /// write a member of a builtin prototype, a namespace or a builtin
    /// function value? Interpreted code (DEC 150) holds the realm but writes
    /// no such member, ECMAScript intrinsic or host API alike; the runtime's
    /// natives write none (closed world, owner 2026-11-14 and 2026-11-19).
    /// Only another unit's code or an unseen module may, with the realm held.
    /// Program stores stay exact (PSTORE, `native_written`).
    pub(crate) fn unseen_builtin_writer(&self) -> bool {
        self.realm_held && (self.unit_mode || self.unseen_module_runs)
    }

    /// Code other than the program and the runtime may name the realm: per
    /// unit, beside an unseen module, or once interpreted code runs. Only
    /// then does unknown code hold the realm (`hold_realm`). Whole program
    /// under the closed world (owner 2026-11-14) and R-GLOBAL (2026-11-18),
    /// unknown code is the runtime, which names intrinsics only through its
    /// declared reads: a call or `new` of an unknown value holds nothing.
    pub(crate) fn realm_nameable(&self) -> bool {
        self.unit_mode || self.unseen_module_runs || self.interp_runs
    }

    /// An escape reason a builtin contract states: the builtin that holds
    /// the value acts on it only as its declaration says (owner premise
    /// Phase B, 2026-11-23), and the solve models those acts. Every other
    /// escape hands the value to code the analysis does not model (a ⊤ or
    /// opaque callee, an unknown setter or getter, `instanceof` with an
    /// unknown right-hand side, a Proxy handler, code no declaration
    /// describes, ...): what it is handed may be written under any key.
    pub fn contract_reason(&mut self, s: &str) -> u32 {
        let r = self.reason(s);
        self.contract_reasons.insert(r);
        r
    }

    /// The reason of a contract escape that happens only beside foreign code
    /// (the member called may be unknown code's replacement); there, as
    /// every contract escape, it hands the value to code that may write it
    /// under any key (`writes_any`).
    pub fn foreign_only_reason(&mut self, s: &str) -> u32 {
        let r = self.contract_reason(s);
        self.foreign_only_reasons.insert(r);
        r
    }

    /// Does an escape with `reason` hand the value to code that may write
    /// it beyond a contract? Every escape whose reason no builtin contract
    /// states (`contract_reason`) does, and every escape beside foreign code.
    pub(crate) fn writes_any(&self, reason: u32) -> bool {
        self.foreign_code() || !self.contract_reasons.contains(&reason)
    }

    /// `t` escaped to code that may write it under any key.
    #[inline]
    pub fn is_escaped_writer(&self, t: Tok) -> bool {
        self.esc_writer_bits
            .get((t >> 6) as usize)
            .is_some_and(|w| w & (1 << (t & 63)) != 0)
    }

    /// Why `t` is held by code that may write it under any key
    /// (`is_escaped_writer`), if it is. A value handed only by a builtin
    /// contract has none: that code writes it only as the contract states
    /// (Phase B, owner 2026-11-23), and the solve models those writes.
    pub fn writer_escape_why(&self, t: Tok) -> Option<String> {
        self.esc_writer_why.get(&t).map(|&r| self.reasons[r as usize].clone())
    }

    pub fn reason(&mut self, s: &str) -> u32 {
        if let Some(&r) = self.reason_index.get(s) {
            return r;
        }
        let r = self.reasons.len() as u32;
        self.reasons.push(s.to_string());
        self.reason_index.insert(s.to_string(), r);
        r
    }

    pub fn constructor_origin(&self, mut class: TmplId) -> TmplId {
        for _ in 0..self.constructor_origins.len() {
            let Some(&origin) = self.constructor_origins.get(&class) else {
                break;
            };
            class = origin;
        }
        class
    }

    pub fn tok(&mut self, k: TokKind) -> Tok {
        let k = crate::builtins::canonical_native(k, !self.unit_mode);
        if let Some(&t) = self.tok_index.get(&k) {
            return t;
        }
        let t = self.toks.len() as Tok;
        if let TokKind::Obj(tm, ctx) = k {
            if ctx != NO_CTX {
                self.site_toks.entry(tm).or_default().push(t);
            }
        }
        let shape = self.declarations.resolve(&k, self);
        self.toks.push(k.clone(), shape);
        self.tok_index.insert(k, t);
        self.builtin_token_created(t);
        t
    }

    /// The template token of `tm` and every birth-site token of it.
    pub fn tmpl_toks(&self, tm: TmplId) -> Vec<Tok> {
        let mut v: Vec<Tok> = self
            .tok_index
            .get(&TokKind::Obj(tm, NO_CTX))
            .copied()
            .into_iter()
            .collect();
        if let Some(s) = self.site_toks.get(&tm) {
            v.extend_from_slice(s);
        }
        v
    }

    #[track_caller]
    pub fn node(&mut self, name: impl FnOnce() -> String) -> NodeId {
        self.node_named("other", name)
    }

    /// A node with a static label (diagnostics: the biggest points-to sets
    /// are reported by label).
    #[track_caller]
    pub fn node_named(&mut self, label: &'static str, name: impl FnOnce() -> String) -> NodeId {
        let shared = self.native_site_key(std::panic::Location::caller());
        if let Some(n) = shared.and_then(|k| self.native_site_nodes.get(&k).copied()) {
            return n;
        }
        let id = self.nodes.len() as NodeId;
        self.charge_step(1);
        if self.max_nodes != 0 && self.nodes.len() > self.max_nodes {
            // Size bound of the precise solve: its owner switches to the
            // finite fallback (`work_exceeded`).
            self.aborted = true;
        }
        self.nodes.push(Node::default());
        #[cfg(test)]
        if let Some(b) = &self.packet_scope {
            self.nodes[id as usize].packet_owner = Some(b.packet.header.identity.clone());
        }
        self.node_fn.push(NO_FN);
        self.labels.push(label);
        if let Some(s) = self.stop_top.as_mut() {
            // The program position of the expression the node stands for:
            // generation's, else that of the expression that attached the
            // rule being applied (`StopTop::cur_pos`).
            let p = s.cur_pos();
            s.node_pos.resize(id as usize + 1, crate::topstop::NOPOS);
            s.node_pos[id as usize] = p;
            let at = std::panic::Location::caller();
            // Made outside a program expression: the node whose rule runs
            // (else the escape's node, else the sender) made it.
            let from = match (s.rule, s.esc.last()) {
                (Some((rn, c)), _) => (rn, Some(c)),
                (None, Some(&(_, _, sink))) if sink != NO_NODE => (sink, None),
                _ => (self.cur_src, None),
            };
            s.node_from.resize(id as usize + 1, (NO_NODE, None));
            if s.gen_pos == crate::topstop::NOPOS {
                s.node_from[id as usize] = from;
                s.node_at.insert(id, at);
            }
        }
        if self.relations.is_some() {
            self.node_names.push(name());
        }
        if let Some(k) = shared {
            self.native_site_nodes.insert(k, id);
            self.nodes[id as usize].native_shared = true;
        }
        id
    }

    /// NATIVE-SITE (widened): the key of a node a builtin model makes at
    /// code position `at` (under `builtins/`) while it runs at a call past
    /// the work bound: (call, position, how many the run made there
    /// before). Every key is program text (the call's chain root is, by
    /// MADEROOT) and code of this crate, so the nodes are finite past the
    /// switch however many receivers reach the call. A node the solver
    /// keys elsewhere (an instance's, a field's, a walk's) is made by code
    /// outside `builtins/`: it gets no key.
    fn native_site_key(
        &mut self,
        at: &'static std::panic::Location<'static>,
    ) -> Option<(CallId, crate::model::NativeRun, &'static str, u32, u32, u32)> {
        let call = self.native_site.as_ref()?.0;
        let f = at.file();
        if !(f.contains("src/builtins/") || f.contains("src\\builtins\\")) {
            return None;
        }
        let run = self.native_run(call);
        let (_, made) = self.native_site.as_mut()?;
        let k = made.entry((run, f, at.line(), at.column())).or_insert(0);
        let ord = *k;
        *k += 1;
        Some((call, run, f, at.line(), at.column(), ord))
    }

    /// NATIVE-RUN: run `f`, whose nodes the model keys by token itself (a
    /// memo per receiver token, finite with the tokens), outside the call's
    /// NATIVE-SITE sharing: a node made for one receiver never takes the
    /// rules another receiver's run attached at the same code position.
    pub(crate) fn per_token_nodes<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let site = self.native_site.take();
        let r = f(self);
        self.native_site = site;
        r
    }

    /// NATIVE-RUN: the model run at `call` ([`crate::model::NativeRun`]):
    /// the innermost native dispatched at it, and its receiver when that
    /// is a runtime object.
    fn native_run(&self, call: CallId) -> crate::model::NativeRun {
        use crate::model::NO_RUN;
        match self.native_callees.last() {
            Some(&(c, t, recv)) if c == call => {
                let r = recv.filter(|&r| {
                    r != TOP
                        && matches!(
                            self.toks[r as usize],
                            TokKind::ObjectProto | TokKind::NativeProto(..) | TokKind::Builtin(_)
                        )
                });
                (t, r.unwrap_or(NO_RUN))
            }
            _ => (NO_RUN, NO_RUN),
        }
    }

    /// A builtin model's write of `Node::frame`: a node the widened runs at
    /// its call share (NATIVE-SITE, `Node::native_shared`) is of no run
    /// (frame 0: a marker entering it crosses as its family), as the runs
    /// that share it may write different runs (a receiver family's home, a
    /// caller's run).
    pub(crate) fn set_native_frame(&mut self, n: NodeId, frame: u32) {
        let node = &mut self.nodes[n as usize];
        if !node.native_shared {
            node.frame = frame;
        }
    }

    /// `n` belongs to the body generation is walking.
    pub fn own(&mut self, n: NodeId) {
        self.set_owner(n, self.cur_fn);
    }

    /// `n` belongs to the body of `f` (`Model::node_fn`); in inert mode a
    /// function not yet active lists it for its activation (`Act::fn_nodes`).
    pub fn set_owner(&mut self, n: NodeId, f: FnIdx) {
        self.node_fn[n as usize] = f;
        if f == NO_FN {
            return;
        }
        if let Some(a) = self.act.as_mut().filter(|a| a.inert) {
            let i = f as usize;
            if a.state.get(i).copied() != Some(crate::model::FN_ACTIVE) {
                if a.fn_nodes.len() <= i {
                    a.fn_nodes.resize_with(i + 1, Vec::new);
                }
                a.fn_nodes[i].push(n);
            }
        }
    }

    /// D2: the body of `f` is inert (generated, not active).
    #[inline]
    pub fn fn_inert(&self, f: FnIdx) -> bool {
        match &self.act {
            Some(a) if a.inert => a.state.get(f as usize) == Some(&crate::model::FN_INERT),
            _ => false,
        }
    }

    /// D2: `n` belongs to an inert body: it delivers nothing yet.
    #[inline]
    pub fn inert_node(&self, n: NodeId) -> bool {
        match &self.act {
            Some(a) if a.inert => {
                let f = self.node_fn[n as usize];
                f != NO_FN && a.state.get(f as usize) == Some(&crate::model::FN_INERT)
            }
            _ => false,
        }
    }

    /// D2: generation attaches a rule of an inert body to `holder`, a node
    /// that body does not own: it is set aside (`Act::foreign`).
    #[inline]
    pub fn foreign_rule(&self, holder: NodeId) -> bool {
        let f = self.cur_fn;
        f != NO_FN
            && !self.sum.ready
            && self.node_fn[holder as usize] != f
            && self.fn_inert(f)
    }

    /// D2: generation is in the inert body `f` (before the summaries are
    /// built): its side effects wait for its activation.
    #[inline]
    pub fn gen_inert(&self, f: FnIdx) -> bool {
        f != NO_FN && !self.sum.ready && self.fn_inert(f)
    }

    /// D2: the side effect `e` of generating the body of `f`: applied now,
    /// or, in an inert body, when it activates (`Act::foreign`).
    pub fn effect_in(&mut self, f: FnIdx, e: crate::model::Effect) {
        if self.gen_inert(f) {
            let a = self.act.as_mut().unwrap();
            a.foreign
                .entry(f)
                .or_default()
                .push(crate::model::Foreign::Effect(e));
        } else {
            self.apply_effect(e);
        }
    }

    pub(crate) fn apply_effect(&mut self, e: crate::model::Effect) {
        match e {
            crate::model::Effect::Activate(g, path) => self.activate(g, path),
        }
    }

    #[track_caller]
    pub fn node_l(&mut self, label: &'static str) -> NodeId {
        self.node_named(label, || label.to_string())
    }

    /// R-CONST-SRC: the one program-wide source node of token `t`, the
    /// value a builtin model's operand denotes (a born token, a promise, a
    /// realm namespace or native fn). It holds `t` and never another value
    /// (it takes no in-edge), so every run that names `t` reads the same
    /// node, as a string literal's `STRLIT` is: the node is stored on the
    /// token, made at first use. It is of no run (frame 0) and NATIVE-SITE
    /// never keys it. `constsrc_off`: a new node per use (the caller's
    /// NATIVE-SITE key), as before the rule.
    #[track_caller]
    pub fn tok_src(&mut self, t: Tok, label: &'static str) -> NodeId {
        if self.constsrc_off {
            let n = self.node_l(label);
            self.add_tok(n, t);
            return n;
        }
        let n = self.toks.src(t);
        if n != NO_NODE {
            return n;
        }
        let n = self.const_src(label, |m, n| m.add_tok(n, t));
        self.toks.set_src(t, n);
        n
    }

    /// R-CONST-SRC: the one program-wide source node of the primitive kind
    /// mask `p` a builtin model's operand denotes (`tok_src`).
    #[track_caller]
    pub fn prim_src(&mut self, p: u16, label: &'static str) -> NodeId {
        if self.constsrc_off {
            let n = self.node_l(label);
            self.add_prim(n, p);
            return n;
        }
        if let Some(&n) = self.prim_srcs.get(&p) {
            return n;
        }
        let n = self.const_src(label, |m, n| m.add_prim(n, p));
        self.prim_srcs.insert(p, n);
        n
    }

    /// R-LAZY-DST: the program-wide constant source that holds nothing, the
    /// node of a result no value can reach (a declared accessor whose
    /// declaration neither returns nor names `result`): it takes no
    /// in-edge, as every `const_src` node (the checked builds assert it).
    pub fn no_value(&mut self) -> NodeId {
        if let Some(n) = self.no_value {
            return n;
        }
        let n = self.const_src("no-value", |_, _| {});
        self.no_value = Some(n);
        n
    }

    /// A constant source node holding what `fill` adds: outside every
    /// native run's NATIVE-SITE sharing, and (as `STRLIT`) owned by no
    /// summary packet.
    fn const_src(&mut self, label: &'static str, fill: impl FnOnce(&mut Self, NodeId)) -> NodeId {
        #[cfg(test)]
        let scope = self.packet_scope.take();
        let n = self.per_token_nodes(|m| m.node_l(label));
        fill(self, n);
        #[cfg(test)]
        {
            self.packet_scope = scope;
        }
        self.nodes[n as usize].const_src = true;
        n
    }

    /// R-CONST-SRC: the operands of a call that later callers join (their
    /// `this`, arguments and spreads flow into this call's): a constant
    /// source node among them is replaced by a node of the call's own that
    /// it feeds, so a joining caller's values never reach the source every
    /// other reader of that value shares.
    pub(crate) fn own_call_operands(&mut self, mut cs: CallSite) -> CallSite {
        let own = |m: &mut Self, n: &mut NodeId| {
            if m.nodes[*n as usize].const_src {
                let r = m.node_l("call-operand");
                m.edge(*n, r);
                *n = r;
            }
        };
        if let crate::model::ThisArg::Node(n) = &mut cs.this {
            own(self, n);
        }
        for n in cs.args.iter_mut().chain(cs.spread.iter_mut()) {
            own(self, n);
        }
        cs
    }

    /// A key as one whitespace-free relation token.
    pub fn key_name(&self, k: Key) -> String {
        match k {
            Key::Named(a) => esc_key(&self.atoms[a as usize]),
            Key::Any(_) => "*".to_string(),
        }
    }

    /// The function of a function token (`NO_FN` for any other token).
    pub fn tok_fn(&self, t: Tok) -> FnIdx {
        match self.toks[t as usize] {
            TokKind::Func(f, _) => f,
            _ => NO_FN,
        }
    }

    /// An unknown callee as an explain reason names it: `⊤`, or the
    /// built-in function with its native identity.
    pub fn callee_name(&self, t: Tok) -> String {
        match &self.toks[t as usize] {
            TokKind::Top => "⊤".into(),
            TokKind::BuiltinFn(n) => format!("builtin-fn:{n:?}"),
            _ => self.tok_name(t),
        }
    }

    pub fn tok_name(&self, t: Tok) -> String {
        match &self.toks[t as usize] {
            TokKind::Top => "TOP".into(),
            TokKind::Obj(tm, _) => format!("obj:{}", self.tmpls[*tm as usize].display),
            TokKind::Func(f, _) => format!("fn:{}", self.funcs[*f as usize].name),
            TokKind::Bound(b) => format!("bound:{b}"),
            TokKind::ClassObj(tm) => format!("class:{}", self.tmpls[*tm as usize].display),
            TokKind::Proto(tm) => format!("proto:{}", self.tmpls[*tm as usize].display),
            TokKind::ObjectProto => "Object.prototype".into(),
            TokKind::Builtin(b) => format!("builtin:{b:?}"),
            TokKind::BuiltinFn(crate::model::Native::Member { identity, holder }) => match holder {
                None => format!("builtin-fn:{identity}"),
                Some(h) => format!("builtin-fn:{identity}@{h}"),
            },
            TokKind::BuiltinFn(crate::model::Native::Family(i)) => {
                let set = &self.family_sets[*i as usize];
                let owner = match set.first() {
                    Some(crate::model::Native::Member { identity, .. }) => {
                        identity.rsplit_once('.').map_or(*identity, |(o, _)| o)
                    }
                    _ => "-",
                };
                format!("builtin-fn-family:{owner}/{}#{i}", set.len())
            }
            TokKind::BuiltinFn(_) => "builtin-fn".into(),
            TokKind::ModNs(m) => format!("ns:{m}"),
            TokKind::NativeProto(n, ..) => format!("native:{n}"),
            TokKind::Proxy(p) => format!("proxy:{p}"),
        }
    }

    /// What this solve can observe of the shared objects ([`SharedReads`]).
    pub fn shared_reads(&self) -> SharedReads {
        let mut r = SharedReads::default();
        // Shared objects expose their writes through ordinary field nodes.
        for (k, &t) in self.tok_index.iter() {
            let read = match k {
                TokKind::ObjectProto
                | TokKind::Builtin(_)
                | TokKind::BuiltinFn(_)
                | TokKind::NativeProto(..) => {
                    if self.field_any.contains_key(&t) {
                        Some(None)
                    } else {
                        self.field_keys.get(&t).map(|ks| {
                            Some(ks.iter().map(|&a| self.atoms[a as usize].clone()).collect())
                        })
                    }
                }
                _ => None,
            };
            if let (Some(s), Some(keys)) = (self.shared_of(t), read) {
                r.objects.insert(s, keys);
            }
        }
        for &(_, a, _) in &self.native_missing {
            r.keys.insert(self.atoms[a as usize].clone());
        }
        for &(a, _) in self.native_parked.keys() {
            r.keys.insert(self.atoms[a as usize].clone());
        }
        r
    }

    pub fn anon_post_site(&mut self, desc: &str) -> SiteId {
        let id = self.stores.len() as SiteId;
        self.stores.push(StoreSite {
            proto_first: None,
            module: u32::MAX,
            func: u32::MAX,
            desc: desc.to_string(),
            ctor_phase_of: None,
            birth: false,
            ctor_fn: None,
            rooted: false,
            deep: false,
            key_value: None,
            proto_named: false,
            assign: false,
            proto_of: None,
            in_loop: None,
            define_attrs: None,
        });
        id
    }

    pub fn anon_birth_site(&mut self, desc: &str) -> SiteId {
        let id = self.stores.len() as SiteId;
        self.stores.push(StoreSite {
            proto_first: None,
            module: u32::MAX,
            func: u32::MAX,
            desc: desc.to_string(),
            ctor_phase_of: None,
            birth: true,
            ctor_fn: None,
            rooted: false,
            deep: false,
            key_value: None,
            proto_named: false,
            assign: false,
            proto_of: None,
            in_loop: None,
            define_attrs: None,
        });
        id
    }

    /// Metadata for the independent checker: every token, template,
    /// function, call site, store site and reason (tag `M`).
    pub fn dump_meta(&mut self) {
        if self.relations.is_none() {
            return;
        }
        let mut out: Vec<String> = Vec::new();
        for (i, a) in self.atoms.iter().enumerate() {
            out.push(format!("M atom {i} {}", esc_key(a)));
        }
        for (i, r) in self.reasons.iter().enumerate() {
            out.push(format!("M reason {i} {}", r.replace(['\n', '\r'], " ")));
        }
        for (i, k) in self.toks.iter().enumerate() {
            let d = match k {
                TokKind::Top => "top -".to_string(),
                TokKind::Obj(t, NO_CTX) => format!("obj {t}"),
                TokKind::Obj(t, c) => format!("obj {t}@{c}"),
                TokKind::Func(f, NO_CTX) => format!("func {f}"),
                TokKind::Func(f, c) => format!("func {f}@{c}"),
                TokKind::Bound(b) => format!("bound {b}"),
                TokKind::ClassObj(t) => format!("classobj {t}"),
                TokKind::Proto(t) => format!("proto {t}"),
                TokKind::ObjectProto => "objectproto -".into(),
                TokKind::Builtin(b) => format!("builtin {b:?}"),
                TokKind::BuiltinFn(_) => "builtinfn -".into(),
                TokKind::ModNs(m) => format!("modns {m}"),
                TokKind::NativeProto(n, ..) => format!("nativeproto {n}"),
                TokKind::Proxy(p) => format!("proxy {p}"),
            };
            out.push(format!("M tok {i} {d}"));
        }
        let join = |v: &[u32]| {
            if v.is_empty() {
                "-".to_string()
            } else {
                v.iter()
                    .map(|x| x.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            }
        };
        for (i, t) in self.tmpls.iter().enumerate() {
            let kind = match &t.kind {
                TmplKind::Class { class_id, .. } => format!("class {class_id}"),
                TmplKind::Lit { .. } => "lit -".into(),
                TmplKind::FnInst { func } => format!("fninst {func}"),
                TmplKind::ObjCreate { .. } => "objcreate -".into(),
                TmplKind::Arr { .. } => "arr -".into(),
                TmplKind::Args { .. } => "args -".into(),
                TmplKind::BObj { what, .. } => format!("bobj {what}"),
            };
            out.push(format!(
                "M tmpl {i} {kind} birth={} definite={} parent={} ctor={} native={} acc={} computed={} fieldinit={} pm={} display={}",
                join(&t.birth_keys),
                join(&t.definite),
                t.parent.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                t.ctor.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                t.native_parent.as_ref().map(|(_, n)| n.clone()).unwrap_or_else(|| "-".into()),
                join(&t.accessor_keys),
                t.has_computed_members as u8,
                t.field_init.map(|p| p.to_string()).unwrap_or_else(|| "-".into()),
                join(&t.proto_members),
                t.display.replace(' ', "\\s"),
            ));
        }
        for (i, f) in self.funcs.iter().enumerate() {
            out.push(format!(
                "M func {i} tok={} this={} ret={} args={} arguments={} rest={} lexical={} ctor_of={} params={}",
                f.token,
                f.this,
                f.ret,
                f.args_all,
                f.has_arguments as u8,
                f.rest.map(|r| r.to_string()).unwrap_or_else(|| "-".into()),
                f.lexical_this as u8,
                f.ctor_of
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "-".into()),
                join(&f.params),
            ));
        }
        for (f, (b, d)) in &self.fn_birth {
            out.push(format!(
                "M fnbirth {f} birth={} definite={}",
                join(b),
                join(d)
            ));
        }
        for (i, c) in self.calls.iter().enumerate() {
            let this = match c.this {
                ThisArg::Undef => "u".to_string(),
                ThisArg::Node(n) => format!("n{n}"),
                ThisArg::Tok(t) => format!("t{t}"),
            };
            out.push(format!(
                "M call {i} this={this} ret={} args={} spread={}",
                c.ret,
                join(&c.args),
                join(&c.spread)
            ));
        }
        for (i, s) in self.stores.iter().enumerate() {
            out.push(format!(
                "M store {i} birth={} ctor_phase_of={} ctor_fn={}",
                s.birth as u8,
                s.ctor_phase_of
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "-".into()),
                s.ctor_fn
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "-".into()),
            ));
        }
        for (i, (t, th, a)) in self.bound.iter().enumerate() {
            out.push(format!("M bound {i} target={t} this={th} args={}", join(a)));
        }
        out.push(format!(
            "M special thrown={} toptok={}",
            self.thrown, self.top_tok_node
        ));
        self.relations.as_mut().unwrap().extend(out);
    }

    /// The accessors installed by generation (class getters/setters …),
    /// logged before solving as checker inputs.
    pub fn log_seed_accessors(&mut self) {
        if self.relations.is_none() {
            return;
        }
        let mut v: Vec<String> = Vec::new();
        for ((h, k), (g, s)) in &self.accessors {
            for &t in g {
                v.push(format!("G accseed {h} {k} {} 0", self.tok_fn(t)));
            }
            for &t in s {
                v.push(format!("G accseed {h} {k} {} 1", self.tok_fn(t)));
            }
        }
        v.sort();
        self.relations.as_mut().unwrap().extend(v);
    }

    /// What parameter `i` of `f` holds when code outside its unit calls
    /// it: a hidden capture parameter holds its class environment slot
    /// (`FuncInfo::captures`); `None` for an argument the caller chooses.
    pub fn capture_param(&self, f: FnIdx, i: usize) -> Option<NodeId> {
        let fi = &self.funcs[f as usize];
        let first = fi.params.len().checked_sub(fi.captures.len())?;
        i.checked_sub(first).map(|k| fi.captures[k])
    }

    /// Diagnostics (`hold_ledger`): the reason id `top_origin` ends at.
    pub(crate) fn top_origin_id(&self, start: NodeId) -> Option<(NodeId, u32)> {
        let mut n = start;
        let mut seen: crate::pts::FxHashSet<NodeId> = Default::default();
        while seen.insert(n) {
            let &(src, why) = self.top_pred.get(&n)?;
            if why != u32::MAX {
                return Some((n, why));
            }
            if src == NO_NODE {
                return None;
            }
            n = src;
        }
        None
    }

    /// Diagnostics: follow the first-arrival chain of ⊤ back to its origin.
    pub fn top_origin(&self, start: NodeId) -> String {
        let mut n = start;
        let mut seen: crate::pts::FxHashSet<NodeId> = Default::default();
        let mut hops = 0usize;
        loop {
            if !seen.insert(n) {
                return format!("(cycle after {hops} hops at {})", self.labels[n as usize]);
            }
            let Some(&(src, why)) = self.top_pred.get(&n) else {
                return format!("(no record at {})", self.labels[n as usize]);
            };
            if why != u32::MAX {
                return self.reasons[why as usize].replace(['\n', '\r'], " ");
            }
            if src == NO_NODE {
                return format!("(seed at {})", self.labels[n as usize]);
            }
            if !self.top_pred.contains_key(&src) {
                return format!("(rule on {} without TOP)", self.labels[src as usize]);
            }
            n = src;
            hops += 1;
        }
    }

    /// Explain only: the node labels `top_origin` walks from `start` to the
    /// rule that put TOP there (at most `max` hops), joined by " <- ".
    pub fn top_path(&self, start: NodeId, max: usize) -> String {
        let mut n = start;
        let mut out = vec![self.labels[n as usize].to_string()];
        let mut seen: crate::pts::FxHashSet<NodeId> = Default::default();
        while out.len() <= max && seen.insert(n) {
            match self.top_pred.get(&n) {
                Some(&(src, why)) if why == u32::MAX && src != NO_NODE => {
                    n = src;
                    out.push(self.labels[n as usize].to_string());
                }
                _ => break,
            }
        }
        out.join(" <- ")
    }

    /// DECISIONS 225: a function's identity across the two analyses of a
    /// program (its module, HIR id, and for a synthetic context its name).
    pub fn act_key(&self, f: FnIdx) -> (u32, u32, String) {
        let fi = &self.funcs[f as usize];
        let name = if fi.func_id == u32::MAX {
            fi.name.clone()
        } else {
            String::new()
        };
        // A synthetic function (`<resolver>`, `<override .. of ..>`, `<another
        // unit's accessor>`) belongs to no module: its `module` is a
        // placeholder, not its identity (it would name another module once
        // dynamic reach drops the first one).
        let module = if fi.func_id == u32::MAX && fi.name.starts_with('<') {
            u32::MAX
        } else {
            fi.module
        };
        (module, fi.func_id, name)
    }

    /// DECISIONS 225: `f` can run: a transfer of an active body solved to
    /// it, or it escaped.
    pub fn activate(&mut self, f: FnIdx, path: &str) {
        #[cfg(test)]
        if self.packet_scope.is_some()
            && self.packet_emit(crate::summary::packet::Emission::Activate(f, path.into()))
        {
            return;
        }
        if self.act.as_ref().is_none_or(|a| {
            a.fixed
                || a.sabotage
                    .as_deref()
                    .is_some_and(|s| s.split('+').any(|p| p == path))
        }) || f as usize >= self.funcs.len()
        {
            return;
        }
        let k = self.act_key(f);
        let a = self.act.as_mut().unwrap();
        if a.inert {
            let i = f as usize;
            if a.state.len() <= i {
                a.state.resize(i + 1, crate::model::FN_LIVE);
            }
            match a.state[i] {
                // Its nodes and set-aside rules are re-delivered by the
                // solve's fill step.
                crate::model::FN_INERT => a.woken.push(f),
                // Never inert: its nodes delivered all along.
                crate::model::FN_LIVE => {
                    if let Some(v) = a.fn_nodes.get_mut(i) {
                        *v = Vec::new();
                    }
                }
                _ => {}
            }
            a.state[i] = crate::model::FN_ACTIVE;
        }
        if a.on.insert(k) {
            if !a.inert {
                a.queue.push(f);
            }
            if let Some(pat) = why_act() {
                let name = &self.funcs[f as usize].name;
                if name.contains(pat.as_str()) {
                    eprintln!("perry: wpfacts: activate {name} via {path}");
                }
            }
        }
    }

    /// DECISIONS 225: generation walks the body of `f` (noted once the
    /// activation set is final).
    pub fn note_walked(&mut self, f: FnIdx) {
        if let Some(a) = self.act.as_mut().filter(|a| a.inert) {
            a.walked_fns.push(f);
        } else if self.act.as_ref().is_some_and(|a| a.fixed) {
            let k = self.act_key(f);
            self.act.as_mut().unwrap().walked.insert(k);
        }
    }

    /// DECISIONS 225: whether generation walks the body of `f` now.
    pub fn body_active(&self, f: FnIdx) -> bool {
        match &self.act {
            None => true,
            Some(a) if a.inert => a.state.get(f as usize) != Some(&crate::model::FN_INERT),
            Some(a) => {
                let k = self.act_key(f);
                a.on.contains(&k) || (a.fixed && !a.seen.is_empty() && !a.seen.contains(&k))
            }
        }
    }

    #[inline]
    pub fn is_escaped(&self, t: Tok) -> bool {
        self.esc_bits
            .get((t >> 6) as usize)
            .is_some_and(|w| w & (1 << (t & 63)) != 0)
    }

    /// DECISIONS 94/184: an array, or a primitive method's container of
    /// primitives (`primbox`, array-like: split/match results; `arraybox`,
    /// one that is an Array: own-keys results): its elements leave through
    /// cell `arr:<name>` (`Gen::arr_leaves`).
    pub fn is_cell_arr(&self, t: Tok) -> bool {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => matches!(
                self.tmpls[tm as usize].kind,
                TmplKind::Arr { .. }
                    | TmplKind::BObj {
                        what: "primbox" | "arraybox",
                        ..
                    }
            ),
            _ => false,
        }
    }

    /// DECISIONS 184: a primitive method's container (`is_cell_arr`).
    pub fn is_box(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind,
                TmplKind::BObj { what: "primbox" | "arraybox", .. }))
    }

    pub fn tmpl_of(&self, t: Tok) -> Option<TmplId> {
        match self.toks[t as usize] {
            TokKind::Obj(tm, _) => Some(tm),
            _ => None,
        }
    }
}

impl Model {
    /// Record what the callee did to a parameter marker.
    #[inline]
    pub(crate) fn mark_use(&mut self, t: Tok, bits: u8) {
        if self.param_marker.is_empty() {
            return;
        }
        // An argument marker's use is a use of each marker it stands for.
        if self.is_arg_marker(t) {
            let mut st = vec![(t, bits)];
            while let Some((x, b)) = st.pop() {
                // Each marker the walk visits is solve work (113-CWL3).
                self.charge_work(1);
                if self.past_work_bound() {
                    return;
                }
                if !self.is_arg_marker(x) {
                    self.mark_use(x, b);
                    continue;
                }
                // A use of what argument marker `p` reaches under one key is
                // recorded on that key's reach marker `x`, the token the use
                // names: a repeated use costs this step alone.
                if let Some(&(p, _)) = self.keyed_parent.get(&x) {
                    let u = self.marker_use.entry(x).or_default();
                    let new = b & !*u;
                    *u |= b;
                    if new != 0 {
                        self.keyed_use(p, new);
                    }
                    continue;
                }
                let u = self.marker_use.entry(x).or_default();
                let new = b & !*u;
                *u |= b;
                if new != 0 {
                    st.extend(self.arg_members[&x].iter().map(|&m| (m, new)));
                }
            }
            return;
        }
        let Some(&(f, i)) = self.param_marker.get(&t) else {
            return;
        };
        // DECISIONS 158: a step's use is a use of its keyed reach marker:
        // the contract publishes uses per key, and the reader applies them
        // to all its argument reaches under that key.
        if self
            .path_parent
            .get(&t)
            .is_some_and(|&(p, _)| self.path_parent.contains_key(&p))
        {
            let r = self.path_root(t);
            self.mark_use(r, bits);
        }
        let u = self.marker_use.entry(t).or_default();
        let new = bits & !*u;
        *u |= bits;
        // An escaped argument is sunk by the contract's consumer, which
        // then reads none of its other uses, results or reached values
        // (gen.rs `stand_in_fn_of`): the marker, and for the argument
        // itself its reach marker, read as ⊤ from now on (DECISIONS 42).
        // A closed function's described parameter keeps its uses: its
        // contract drops the escape (decision 17), and its callers' values
        // are beside the marker, not ⊤.
        let described = self
            .closed_described
            .get(&f)
            .and_then(|d| d.get(i as usize))
            .is_some_and(|&d| d);
        if new & MARK_ESCAPE != 0 {
            if let Some(d) = self.diagnostic.as_mut() {
                let w = d.esc_ctx.last().cloned().unwrap_or_else(|| "other".into());
                let n = d.cause_node;
                d.esc_why.entry(t).or_insert((w, n));
            }
            self.virt_escape(t);
            self.note_inst(t, false);
        }
        if new & MARK_ESCAPE != 0 && !described {
            self.set_marker_top(t, "a marker of another unit's value escapes (its use MARK_ESCAPE, no described contract): it reads as ⊤ from now on (DECISIONS 42)");
            if let Some(&r) = self.marker_reach.get(&t) {
                self.set_marker_top(
                    r,
                    "the reach marker of an escaped argument marker reads as ⊤ (DECISIONS 42)",
                );
            }
            // What it reaches under a key is what unknown code stored
            // there: no ⊤ beside the marker says so (DECISIONS 119). So is
            // each step below it (DECISIONS 158).
            let mut stack = vec![t];
            while let Some(k) = stack.pop() {
                let rs: Vec<Tok> = self
                    .keyed_reach
                    .get(&k)
                    .into_iter()
                    .flatten()
                    .map(|&(_, r)| r)
                    .chain(self.path_steps.get(&k).into_iter().flatten().copied())
                    .filter(|&r| !self.marker_is_top(r))
                    .collect();
                for r in rs {
                    self.set_marker_top(r, "a keyed reach / path step below an escaped marker reads as ⊤ (DECISIONS 119, 158)");
                    stack.push(r);
                }
            }
        }
    }

    /// Parameter marker `t`'s reach marker for named key `a` (design
    /// §18.4): the value of `p.a`, and everything read from it. Its uses
    /// are published per key, so the caller applies them to its argument's
    /// `a` alone, not to everything the argument reaches (its prototype,
    /// its class).
    pub(crate) fn keyed_reach_of(&mut self, t: Tok, a: Atom) -> Tok {
        // DECISIONS 158: a path marker's keyed reach is its step.
        if self.is_path_marker(t) {
            return self.path_step_of(t, Some(a));
        }
        if let Some(&(_, r)) = self
            .keyed_reach
            .get(&t)
            .and_then(|v| v.iter().find(|(k, _)| *k == a))
        {
            return r;
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            unreachable!("a marker is an object token")
        };
        let display = format!(
            "{}:reach.{}",
            self.tmpls[tm as usize].display, self.atoms[a as usize]
        );
        let rm = self.marker_template(display);
        let r = self.tok(TokKind::Obj(rm, NO_CTX));
        // What an argument marker reaches is of its family (its field
        // nodes are of the same run).
        let home = self.fam_home(t);
        if home != 0 {
            self.set_fam(r, t, home);
        }
        // A parameter's own keyed reach is a path marker (DECISIONS 158):
        // what is read from it is a step of its own. Any other keyed reach
        // reaches itself under every key.
        let path = self.param_marker.contains_key(&t) && !self.reach_marker.contains(&t);
        if path {
            self.path_parent.insert(r, (t, Some(a)));
        }
        self.reach_marker.insert(r);
        self.keyed_reach.entry(t).or_default().push((a, r));
        // An escaped marker's keyed reach reads as ⊤ too (DECISIONS 119).
        if self.marker_is_top(t) {
            self.set_marker_top(
                r,
                "a new keyed reach of a marker that reads as ⊤ reads as ⊤ (DECISIONS 119)",
            );
        }
        match self.param_marker.get(&t).copied() {
            Some(fi) => {
                self.param_marker.insert(r, fi);
            }
            // An argument marker's keyed reach: its uses are its members'
            // uses under the same key (DECISIONS 44), recorded on this token
            // and settled onto the parameter markers after the solve
            // (`settle_keyed_uses`), not as a token per member.
            None => {
                let w = (r >> 6) as usize;
                if self.arg_bits.len() <= w {
                    self.arg_bits.resize(w + 1, 0);
                }
                self.arg_bits[w] |= 1 << (r & 63);
                self.arg_members.insert(r, Vec::new());
                self.keyed_parent.insert(r, (t, a));
                if self.beside_markers.contains(&t) {
                    self.beside_markers.insert(r);
                }
            }
        }
        // A marker before its field node: that node is of the marker.
        if !path {
            let rany = self.field_any(r);
            self.add_tok(rany, r);
        }
        r
    }

    /// DECISIONS 158: `t` is a parameter's keyed reach marker or a step
    /// below it.
    #[inline]
    pub(crate) fn is_path_marker(&self, t: Tok) -> bool {
        self.path_parent.contains_key(&t)
    }

    /// The keyed reach marker path marker `t` is a step below (itself).
    pub(crate) fn path_root(&self, t: Tok) -> Tok {
        let mut x = t;
        while let Some(&(p, _)) = self.path_parent.get(&x) {
            if !self.path_parent.contains_key(&p) {
                break;
            }
            x = p;
        }
        x
    }

    /// Path marker `t`'s markers and keys from its parameter on.
    pub(crate) fn path_keys(&self, t: Tok) -> Vec<(Tok, Option<Atom>)> {
        let mut v = Vec::new();
        let mut x = t;
        while let Some(&(p, k)) = self.path_parent.get(&x) {
            v.push((x, k));
            x = p;
        }
        v.reverse();
        v
    }

    /// DECISIONS 158: path marker `t`'s step under key `k` (`None`: a
    /// computed key): the values the callee read there, which the reader
    /// finds by walking the same keys on its argument. A key already on
    /// the path folds back to the marker of that earlier step, which then
    /// repeats the keys of the cycle (`x = x.next` in a loop): a path
    /// holds each key once, so a unit's markers are finite, with no depth
    /// cutoff.
    pub(crate) fn path_step_of(&mut self, t: Tok, k: Option<Atom>) -> Tok {
        if let Some(&s) = self.path_step.get(&(t, k)) {
            return s;
        }
        let path = self.path_keys(t);
        let s = match path.iter().position(|&(_, pk)| pk == k) {
            Some(j) => {
                let at = path[j].0;
                let l = self.path_loops.entry(at).or_default();
                for x in path[j + 1..].iter().map(|&(_, pk)| pk).chain([k]) {
                    if !l.contains(&x) {
                        l.push(x);
                    }
                }
                at
            }
            None => {
                let TokKind::Obj(tm, _) = self.toks[t as usize] else {
                    unreachable!("a marker is an object token")
                };
                let key = match k {
                    Some(a) => self.atoms[a as usize].clone(),
                    None => "[]".to_string(),
                };
                let display = format!("{}.{key}", self.tmpls[tm as usize].display);
                let rm = self.marker_template(display);
                let s = self.tok(TokKind::Obj(rm, NO_CTX));
                self.reach_marker.insert(s);
                if let Some(&fi) = self.param_marker.get(&t) {
                    self.param_marker.insert(s, fi);
                }
                self.path_parent.insert(s, (t, k));
                self.path_steps.entry(t).or_default().push(s);
                if self.marker_is_top(t) {
                    self.set_marker_top(
                        s,
                        "a new path step of a marker that reads as ⊤ reads as ⊤ (DECISIONS 158)",
                    );
                }
                s
            }
        };
        self.path_step.insert((t, k), s);
        s
    }

    /// A use `bits` of what argument marker `t` reaches through some named
    /// key (design §18.4). Each marker it stands for takes the bits: a
    /// reach marker as a use of itself (it reaches itself under every key),
    /// an argument marker passes them on, once per bit. A parameter marker
    /// takes nothing here: which keys it was used under is a fact for its
    /// contract alone, settled after the solve (`settle_keyed_uses`). So a
    /// key costs the use that names it, not a walk over every marker the
    /// argument marker stands for.
    pub(crate) fn keyed_use(&mut self, t: Tok, bits: u8) {
        let mut st = vec![(t, bits)];
        while let Some((x, b)) = st.pop() {
            // Each marker the walk visits is solve work (113-CWL3).
            self.charge_work(1);
            if self.past_work_bound() {
                return;
            }
            if self.reach_marker.contains(&x) {
                self.mark_use(x, b);
                continue;
            }
            if !self.is_arg_marker(x) {
                continue;
            }
            let u = self.keyed_any.entry(x).or_default();
            let new = b & !*u;
            *u |= b;
            if new != 0 {
                st.extend(self.arg_members[&x].iter().map(|&m| (m, new)));
            }
        }
    }

    /// The keyed uses of each parameter marker that some argument marker
    /// stands for (design §18.4, DECISIONS 44): the keys every argument
    /// marker standing for it, directly or through other argument markers,
    /// was used under. Read once the model is final, in one pass over the
    /// member graph: the markers of a cycle (a recursion passing its
    /// argument on) stand for each other and have one set of uses, so its
    /// strongly connected components are taken in topological order and
    /// each key set moves along each edge between them once.
    pub(crate) fn settle_keyed_uses(&mut self) {
        self.settle_marker_ops();
        self.keyed_uses.clear();
        // The argument markers a keyed use walks through (`keyed_use`).
        let inner = |s: &Self, x: Tok| s.is_arg_marker(x) && !s.reach_marker.contains(&x);
        let mut ids: Vec<Tok> = self
            .arg_members
            .keys()
            .copied()
            .filter(|&x| inner(self, x))
            .collect();
        ids.sort_unstable();
        let at: FxHashMap<Tok, usize> = ids.iter().enumerate().map(|(i, &t)| (t, i)).collect();
        let n = ids.len();
        let succ: Vec<Vec<usize>> = ids
            .iter()
            .map(|x| {
                self.arg_members[x]
                    .iter()
                    .filter_map(|m| at.get(m).copied())
                    .collect()
            })
            .collect();
        // Tarjan, iterative: a component gets its number after every
        // component it reaches, so descending numbers are topological.
        const NONE: usize = usize::MAX;
        let (mut index, mut low, mut comp) = (vec![NONE; n], vec![0; n], vec![NONE; n]);
        let mut on = vec![false; n];
        let (mut stack, mut next, mut ncomp) = (Vec::new(), 0usize, 0usize);
        for s0 in 0..n {
            if index[s0] != NONE {
                continue;
            }
            let mut frames = vec![(s0, 0usize)];
            index[s0] = next;
            low[s0] = next;
            next += 1;
            stack.push(s0);
            on[s0] = true;
            while let Some(&(v, e)) = frames.last() {
                if let Some(&w) = succ[v].get(e) {
                    frames.last_mut().unwrap().1 += 1;
                    if index[w] == NONE {
                        index[w] = next;
                        low[w] = next;
                        next += 1;
                        stack.push(w);
                        on[w] = true;
                        frames.push((w, 0));
                    } else if on[w] {
                        low[v] = low[v].min(index[w]);
                    }
                    continue;
                }
                frames.pop();
                if let Some(&(u, _)) = frames.last() {
                    low[u] = low[u].min(low[v]);
                }
                if low[v] == index[v] {
                    while let Some(w) = stack.pop() {
                        on[w] = false;
                        comp[w] = ncomp;
                        if w == v {
                            break;
                        }
                    }
                    ncomp += 1;
                }
            }
        }
        let mut members_of: Vec<Vec<usize>> = vec![Vec::new(); ncomp];
        for v in 0..n {
            members_of[comp[v]].push(v);
        }
        let mut acc: Vec<FxHashMap<Atom, u8>> = vec![FxHashMap::default(); ncomp];
        let mut out: FxHashMap<Tok, FxHashMap<Atom, u8>> = FxHashMap::default();
        let merge = |into: &mut FxHashMap<Atom, u8>, from: &FxHashMap<Atom, u8>| {
            for (&a, &b) in from {
                *into.entry(a).or_default() |= b;
            }
        };
        for c in (0..ncomp).rev() {
            let mut set = std::mem::take(&mut acc[c]);
            // Its own uses: what its keyed reach markers were used for.
            for &v in &members_of[c] {
                for &(a, r) in self.keyed_reach.get(&ids[v]).into_iter().flatten() {
                    let u = self.marker_use.get(&r).copied().unwrap_or(0);
                    if u != 0 {
                        *set.entry(a).or_default() |= u;
                    }
                }
            }
            if set.is_empty() {
                continue;
            }
            for &v in &members_of[c] {
                for &m in &self.arg_members[&ids[v]] {
                    match at.get(&m) {
                        Some(&w) if comp[w] != c => merge(&mut acc[comp[w]], &set),
                        Some(_) => {}
                        None if self.param_marker.contains_key(&m)
                            && !self.reach_marker.contains(&m) =>
                        {
                            merge(out.entry(m).or_default(), &set)
                        }
                        None => {}
                    }
                }
            }
        }
        for (p, set) in out {
            let mut v: Vec<(Atom, u8)> = set.into_iter().collect();
            v.sort_unstable();
            self.keyed_uses.insert(p, v);
        }
    }

    #[track_caller]
    pub(crate) fn set_marker_top(&mut self, t: Tok, why: &str) {
        let w = (t >> 6) as usize;
        if self.marker_top.len() <= w {
            self.marker_top.resize(w + 1, 0);
        }
        let fresh = self.marker_top[w] & (1 << (t & 63)) == 0;
        self.marker_top[w] |= 1 << (t & 63);
        if fresh && self.stop_top.is_some() {
            self.top_marker_created(t, why, std::panic::Location::caller());
        }
    }

    /// A marker that reads as ⊤ (DECISIONS 42).
    #[inline]
    pub(crate) fn marker_is_top(&self, t: Tok) -> bool {
        marker_top_bit(&self.marker_top, t)
    }

    /// An escaped value beside ⊤ is that ⊤ (DECISIONS 42's reason, for a
    /// value): unknown code holds it, so its fields are ⊤ and sink what they
    /// get, every function reachable from it runs with ⊤, and its layout is
    /// escaped; a rule on it at a node that holds ⊤ does nothing the rule on
    /// ⊤ does not. Left out there, it never rides ⊤ through the unit. A
    /// marker is decided by `marker_is_top` (its escape may be no sink,
    /// decision 17).
    #[inline]
    pub(crate) fn top_beside(&self, t: Tok) -> bool {
        self.is_escaped(t) && !self.is_marker(t)
    }

    /// A marker that stands for no value of its own (DECISIONS 74): one of
    /// a closed function's described parameter (decision 17), what it
    /// reaches, or an argument marker all of whose members are such
    /// markers (DECISIONS 75), and what that reaches. The callers' values
    /// are the contract's, beside it in every node it reaches (they arrive
    /// together), so it adds no kinds.
    /// DECISIONS 165: a method no unit runs (`Gen::published_args`), once
    /// the solve knows it is a method of a published class
    /// (`published_this`): its parameter markers stand for no value.
    /// DECISIONS 224: so for a function published to a known closed callee
    /// (`callable_pub`), whose runners publish what they pass as a method's
    /// do: a run one's described parameters hold that join beside them.
    pub(crate) fn method_described(&self, f: FnIdx) -> Option<&Vec<bool>> {
        (self.published_this.contains_key(&f) || self.callable_pub.contains(&f))
            .then(|| self.method_described.get(&f))
            .flatten()
    }

    /// DECISIONS 165: a parameter marker of a published method no unit
    /// runs (`method_described`), not of a closed function: nothing is
    /// beside it because nothing calls it, so the calls through it are
    /// still recorded for a unit that will run it (DECISIONS 140): the
    /// assumption narrows what its sites read, never its contract.
    pub(crate) fn unrun_param(&self, t: Tok) -> bool {
        self.param_marker.get(&t).is_some_and(|&(f, i)| {
            i != u32::MAX
                && !self.closed_described.contains_key(&f)
                && !self.method_params.contains_key(&f)
                && self.method_described(f).is_some()
        })
    }

    pub(crate) fn beside_values(&self, t: Tok) -> bool {
        match self.param_marker.get(&t) {
            // A published method's receiver marker whose receivers the
            // running units published (DECISIONS 107): they are beside it.
            Some(&(f, u32::MAX)) if self.this_args.contains_key(&f) => true,
            // A closed function's or a published method's described
            // parameter (decision 13, DECISIONS 165): what the callers
            // pass is beside it.
            Some(&(f, i)) => self
                .closed_described
                .get(&f)
                .or_else(|| self.method_described(f))
                .and_then(|d| d.get(i as usize))
                .is_some_and(|&d| d),
            None => self.beside_markers.contains(&t),
        }
    }

    /// A marker with no values beside it (DECISIONS 119): it stands for
    /// another unit's argument whole, and every emitter reads it as ⊤ with
    /// every primitive kind.
    pub(crate) fn bare_marker(&self, t: Tok) -> bool {
        self.is_marker(t) && !self.beside_values(t)
    }

    /// A marker standing only for parameters whose callers' values are
    /// beside it: a closed function's (decision 13), a published method's
    /// receiver with published receivers (DECISIONS 107) or a described
    /// parameter of a run method (DECISIONS 148). The marker only records
    /// the uses for its contract.
    pub(crate) fn closed_marker(&self, t: Tok) -> bool {
        self.is_marker(t) && self.marker_members(t).iter().all(|&x| self.closed_param(x))
    }

    /// A parameter marker (or its reach) standing for a parameter whose
    /// callers' values are beside it (`closed_marker` for one member). It
    /// asks only `t`'s own parameter, so it settles no member sets, and it
    /// can only turn on during a solve (`published_this` grows): unlike an
    /// argument marker's, whose later members may not be closed.
    pub(crate) fn closed_param(&self, t: Tok) -> bool {
        self.param_marker.get(&t).is_some_and(|&(f, i)| {
            self.closed_params.contains_key(&f)
                || (i == u32::MAX && self.this_args.contains_key(&f))
                || (i != u32::MAX
                    && self
                        .method_described(f)
                        .and_then(|d| d.get(i as usize))
                        .is_some_and(|&d| d))
        })
    }

    /// A parameter marker or an argument marker (DECISIONS 44).
    #[inline]
    pub(crate) fn is_marker(&self, t: Tok) -> bool {
        self.param_marker.contains_key(&t) || self.is_arg_marker(t)
    }

    #[inline]
    pub(crate) fn is_arg_marker(&self, t: Tok) -> bool {
        marker_top_bit(&self.arg_bits, t)
    }

    /// The parameter markers token `t` stands for: itself, unless it is an
    /// argument marker (DECISIONS 44). What an argument marker reaches under
    /// a key (its keyed reach marker, whose uses are settled per key and
    /// which has no members of its own) is part of what it reaches: it
    /// stands for its reach marker's members.
    ///
    /// Settled once per marker over the member graph's strongly connected
    /// components (a recursion's markers stand for each other and have one
    /// set), each component's set the union of its members' leaves and its
    /// successors' sets, shared by its members: the readers after a solve
    /// ask for the same markers at every site, result and contract.
    /// DECISIONS 242 (contract half): the miss sites met on marker tokens,
    /// per parameter marker each stands for (`marker_members`, read once
    /// the model is final). A reach marker's (`p.x[k]`) are not the
    /// parameter's own.
    pub(crate) fn settle_marker_ops(&mut self) {
        self.param_reads.clear();
        let reads: Vec<(Tok, Vec<Key>)> = self
            .marker_reads
            .iter()
            .map(|(&t, ks)| (t, ks.clone()))
            .collect();
        for (t, ks) in reads {
            for m in self.marker_members(t) {
                if !self.param_marker.contains_key(&m) || self.reach_marker.contains(&m) {
                    continue;
                }
                let v = self.param_reads.entry(m).or_default();
                for &k in &ks {
                    if !v.contains(&k) {
                        v.push(k);
                    }
                }
            }
        }
        self.param_defines.clear();
        let defs: Vec<(Tok, Vec<(Option<Atom>, bool)>)> = self
            .marker_defines
            .iter()
            .map(|(&t, ds)| (t, ds.clone()))
            .collect();
        for (t, ds) in defs {
            for m in self.marker_members(t) {
                if !self.param_marker.contains_key(&m) || self.reach_marker.contains(&m) {
                    continue;
                }
                let v = self.param_defines.entry(m).or_default();
                for &d in &ds {
                    if !v.contains(&d) {
                        v.push(d);
                    }
                }
            }
        }
    }

    pub(crate) fn marker_members(&self, t: Tok) -> Vec<Tok> {
        if !self.is_arg_marker(t) {
            return vec![t];
        }
        if let Some(s) = self.members_settled.borrow().get(&t) {
            return s.to_vec();
        }
        self.settle_members_from(t);
        self.members_settled.borrow()[&t].to_vec()
    }

    /// The successors of argument marker `x` in the member graph: its
    /// members, or for a keyed reach marker its argument marker's reach.
    pub(super) fn member_succ(&self, x: Tok) -> Vec<Tok> {
        if let Some(&(p, _)) = self.keyed_parent.get(&x) {
            return vec![self.marker_reach[&p]];
        }
        self.arg_members.get(&x).cloned().unwrap_or_default()
    }

    /// Tarjan from `root` over the argument markers not settled yet; a
    /// settled marker and a parameter marker are leaves of the walk.
    pub(super) fn settle_members_from(&self, root: Tok) {
        use crate::pts::{FxHashMap, FxHashSet};
        let mut index: FxHashMap<Tok, (u32, u32)> = FxHashMap::default();
        let mut on: FxHashSet<Tok> = FxHashSet::default();
        let mut stack: Vec<Tok> = Vec::new();
        let mut next = 0u32;
        // (marker, its successors, the next successor to visit)
        let mut frames: Vec<(Tok, Vec<Tok>, usize)> = Vec::new();
        let succ = self.member_succ(root);
        index.insert(root, (0, 0));
        next += 1;
        stack.push(root);
        on.insert(root);
        frames.push((root, succ, 0));
        while let Some(frame) = frames.last_mut() {
            let (v, ref ss, ref mut i) = *frame;
            if *i < ss.len() {
                let w = ss[*i];
                *i += 1;
                if !self.is_arg_marker(w) || self.members_settled.borrow().contains_key(&w) {
                    continue;
                }
                match index.get(&w) {
                    None => {
                        index.insert(w, (next, next));
                        next += 1;
                        stack.push(w);
                        on.insert(w);
                        let ws = self.member_succ(w);
                        frames.push((w, ws, 0));
                    }
                    Some(&(wi, _)) if on.contains(&w) => {
                        let e = index.get_mut(&v).unwrap();
                        e.1 = e.1.min(wi);
                    }
                    Some(_) => {}
                }
                continue;
            }
            let (vi, vlow) = index[&v];
            frames.pop();
            if let Some(&(u, _, _)) = frames.last() {
                let e = index.get_mut(&u).unwrap();
                e.1 = e.1.min(vlow);
            }
            if vlow != vi {
                continue;
            }
            // The component is complete: its leaves and its successors'
            // settled sets, one set for every member.
            let mut comp: Vec<Tok> = Vec::new();
            while let Some(w) = stack.pop() {
                on.remove(&w);
                comp.push(w);
                if w == v {
                    break;
                }
            }
            let mut set: Vec<Tok> = Vec::new();
            {
                let settled = self.members_settled.borrow();
                for &w in &comp {
                    for s in self.member_succ(w) {
                        if !self.is_arg_marker(s) {
                            set.push(s);
                        } else if let Some(ss) = settled.get(&s) {
                            set.extend(ss.iter().copied());
                        }
                        // else: a member of this component.
                    }
                }
            }
            set.sort_unstable();
            set.dedup();
            let rc: std::rc::Rc<[Tok]> = set.into();
            let mut settled = self.members_settled.borrow_mut();
            for w in comp {
                settled.insert(w, rc.clone());
            }
        }
    }

    /// Parameter node `n`'s argument marker, with its own reach marker.
    pub(crate) fn arg_marker(&mut self, n: NodeId) -> Tok {
        if let Some(&t) = self.arg_marker_of.get(&n) {
            return t;
        }
        let tm = self.marker_template(format!("args{n}"));
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        let rm = self.marker_template(format!("args{n}:reach"));
        let r = self.tok(TokKind::Obj(rm, NO_CTX));
        for x in [t, r] {
            let w = (x >> 6) as usize;
            if self.arg_bits.len() <= w {
                self.arg_bits.resize(w + 1, 0);
            }
            self.arg_bits[w] |= 1 << (x & 63);
            self.arg_members.insert(x, Vec::new());
        }
        self.marker_reach.insert(t, r);
        self.arg_reach_base.insert(r, t);
        self.reach_marker.insert(r);
        self.arg_marker_of.insert(n, t);
        self.arg_marker_node.insert(t, n);
        // A relative parameter's marker is the caller's argument at each
        // call's result while it stays in its run (DECISIONS 44 (b)).
        if self.nodes[n as usize].rel {
            let home = self.nodes[n as usize].frame;
            self.set_fam(t, t, home);
            self.set_fam(r, t, home);
        }
        // It stands for its members alone (DECISIONS 75): beside while it
        // has none, and while each one that links in is beside
        // (`link_marker`). The caller links the arriving markers before
        // the marker reaches any node.
        self.beside_markers.insert(t);
        self.beside_markers.insert(r);
        let any = self.field_any(t);
        self.add_tok(any, r);
        let rany = self.field_any(r);
        self.add_tok(rany, r);
        t
    }

    /// DECISIONS 200: drops the settled member sets of `r` and of every
    /// argument marker whose set includes it (`member_succ` reversed: the
    /// markers `r` is a member of, a keyed reach's holders, an argument
    /// reach's keyed reaches). A settled set is built from its successors'
    /// settled sets, so the settled markers are closed downward: the walk
    /// ends at a marker with no settled set. Clearing every set at each
    /// link made a solve that asks between links (`own_param_members`,
    /// `closed_marker`) settle the whole member graph again each time
    /// (fastify_inject per unit never finished; main 4.6 s).
    pub(super) fn unsettle_up(&mut self, r: Tok) {
        let mut st = vec![r];
        while let Some(y) = st.pop() {
            if self.members_settled.get_mut().remove(&y).is_none() {
                continue;
            }
            st.extend(self.arg_parents.get(&y).into_iter().flatten().copied());
            if let Some(&(p, a)) = self.keyed_parent.get(&y) {
                st.extend(
                    self.arg_keyed_parents
                        .get(&p)
                        .into_iter()
                        .flatten()
                        .filter(|&&(k, _)| k == a)
                        .map(|&(_, q)| q),
                );
            }
            if let Some(&p) = self.arg_reach_base.get(&y) {
                st.extend(
                    self.keyed_reach
                        .get(&p)
                        .into_iter()
                        .flatten()
                        .map(|&(_, kr)| kr),
                );
            }
        }
    }

    /// DECISIONS 231(b): an argument marker standing only for receiver
    /// markers (DECISIONS 59: instances of their classes) is a receiver of
    /// those classes itself: `this.m()` and `this.k` in a body that runs on
    /// it resolve through the classes' chains (`virt_load`). Member `m`
    /// joins `r`: a receiver adds its classes, any other value opens `r`
    /// (every key may be an own key, `virt_own`), so the loads and calls
    /// already made on `r` take its own fields too. The first member decides
    /// whether `r` is a receiver at all; a receiver marker registered after
    /// it joined adds its classes (`register_virt`).
    pub(crate) fn virt_member(&mut self, m: Tok, r: Tok) {
        if self.reach_marker.contains(&r) || self.keyed_parent.contains_key(&r) {
            return;
        }
        self.virt_member_of.entry(m).or_default().push(r);
        let first = self.arg_members.get(&r).is_some_and(|v| v.len() == 1);
        match self.virt_protos.get(&m).cloned() {
            Some(cs) if !self.virt_tok_open.contains(&m) => {
                if first || self.virt_protos.contains_key(&r) {
                    self.register_virt(r, &cs);
                }
            }
            _ => self.open_virt_tok(r),
        }
    }

    /// `r` stands for a value that is not a receiver of its classes
    /// (`virt_member`): so do the argument markers above it.
    pub(crate) fn open_virt_tok(&mut self, r: Tok) {
        let mut st = vec![r];
        while let Some(x) = st.pop() {
            if !self.virt_protos.contains_key(&x) || !self.virt_tok_open.insert(x) {
                continue;
            }
            self.flush_shadowed(Some(x));
            for a in self.virt_tok_keys.get(&x).cloned().unwrap_or_default() {
                if let Some(&n) = self.virt_nodes.get(&(x, a)) {
                    let f = self.field(x, a);
                    self.edge(f, n);
                }
            }
            st.extend(self.virt_member_of.get(&x).cloned().unwrap_or_default());
        }
    }

    /// Argument marker `r` stands for marker `m` too: `m` takes every use
    /// of `r`, and what `m` reaches takes every use of what `r` reaches.
    pub(crate) fn link_marker(&mut self, m: Tok, r: Tok) {
        if m == r || !self.arg_linked.insert((r, m)) {
            return;
        }
        self.arg_members.get_mut(&r).unwrap().push(m);
        self.virt_member(m, r);
        // A new link changes the sets settled for `r` and the markers above
        // it (`marker_members`), no others (DECISIONS 200).
        if !self.members_settled.get_mut().is_empty() {
            self.unsettle_up(r);
        }
        // DECISIONS 193: `r` takes `m`'s readers, and from now on what `m`
        // gains (`replay_marker_links`).
        if self.is_arg_marker(m) {
            match self.keyed_parent.get(&m).copied() {
                Some((p, a)) => self.arg_keyed_parents.entry(p).or_default().push((a, r)),
                None => self.arg_parents.entry(m).or_default().push(r),
            }
        }
        self.marker_links.push((m, r));
        if self.beside_markers.contains(&r) {
            match self.beside_values(m) {
                true if !self.param_marker.contains_key(&m) => {
                    self.beside_up.entry(m).or_default().push(r)
                }
                true => {}
                false => self.leave_beside(r),
            }
        }
        let u = self.marker_use.get(&r).copied().unwrap_or(0);
        if u != 0 {
            self.mark_use(m, u);
        }
        let reach = |s: &Self, x: Tok| s.marker_reach.get(&x).copied().unwrap_or(x);
        let (mr, rr) = (reach(self, m), reach(self, r));
        if (mr, rr) != (m, r) {
            self.link_marker(mr, rr);
        }
        // And per key (§18.4): what `m` reaches through a key takes the
        // uses of what `r` reaches through it so far, as bits (later ones:
        // `keyed_use`; the keys: `settle_keyed_uses`).
        let k = self.keyed_any.get(&r).copied().unwrap_or(0);
        if k != 0 {
            self.keyed_use(m, k);
        }
    }

    /// Argument marker `t` stands for a value of its own now (DECISIONS
    /// 75): so do what it reaches and the argument markers it is a member
    /// of, and each arithmetic result that skipped it takes the object
    /// kinds it would have taken. Beside only ever turns off: monotone.
    pub(crate) fn leave_beside(&mut self, t: Tok) {
        let mut st = vec![t];
        while let Some(x) = st.pop() {
            if !self.beside_markers.remove(&x) {
                continue;
            }
            for (dst, out) in self.beside_arith.remove(&x).unwrap_or_default() {
                self.add_prim(dst, out);
            }
            for wake in self.beside_guard.remove(&x).unwrap_or_default() {
                match wake {
                    GuardWake::Edge(from, dst) => self.edge(from, dst),
                    GuardWake::Rule(n, rule) => self.apply(n, &rule, &[x], 0),
                }
            }
            st.extend(self.beside_up.remove(&x).unwrap_or_default());
            st.extend(self.marker_reach.get(&x).copied());
            if let Some(ks) = self.keyed_reach.get(&x) {
                st.extend(ks.iter().map(|&(_, r)| r));
            }
        }
    }

    pub(super) fn set_fam(&mut self, t: Tok, base: Tok, home: u32) {
        let i = t as usize;
        if self.fam.len() <= i {
            self.fam.resize(i + 1, (0, 0));
        }
        self.fam[i] = (base, home);
    }

    /// The home of token `t`'s argument marker family (+ 1), 0 for any
    /// other token (DECISIONS 44 (b)).
    #[inline]
    pub(crate) fn fam_home(&self, t: Tok) -> u32 {
        self.fam.get(t as usize).map_or(0, |&(_, h)| h)
    }

    /// Marker `t` arriving at node `n` crosses into it as a member of
    /// `n`'s own marker (MRK; DECISIONS 44 for parameters): a marker is a
    /// token only inside its run. A parameter takes every marker; a node
    /// of no run of `t`'s family (another run's node, storage) takes its
    /// family tokens; a result or storage takes the markers of no run
    /// (another node's marker, a contract parameter's). Storage is every
    /// node of no run but an observation node, a sink and a marker's own
    /// field nodes. Inside its run a family token stays itself, so a
    /// result can return it relative to each call (44 (b)).
    #[inline]
    pub(crate) fn crosses(&self, n: NodeId, t: Tok) -> bool {
        let node = &self.nodes[n as usize];
        if node.param {
            return self.is_marker(t);
        }
        if node.obs || node.sink || node.of_marker || !self.is_marker(t) {
            return false;
        }
        match self.fam_home(t) {
            0 => node.result || node.frame == 0,
            h => h != node.frame,
        }
    }

    /// What a load from marker `m` gives (solve.rs `field`): under a named
    /// key its keyed reach marker, under a computed key its reach marker;
    /// a reach marker reaches itself under every key.
    pub(crate) fn marker_load(&mut self, m: Tok, key: Option<Atom>) -> Tok {
        if self.reach_marker.contains(&m) {
            return m;
        }
        match key {
            Some(a) => self.keyed_reach_of(m, a),
            None => self.marker_reach[&m],
        }
    }

    /// What marker `m` reaches under a computed key: its reach marker, or
    /// itself for a reach marker.
    pub(crate) fn reach_of(&self, m: Tok) -> Tok {
        if self.reach_marker.contains(&m) {
            return m;
        }
        self.marker_reach.get(&m).copied().unwrap_or(m)
    }

    /// Token `t` of argument marker `b`'s family, with marker `m` in place
    /// of `b`: `m` itself, what `m` reaches, or what it reaches through the
    /// same key (DECISIONS 44 (b)).
    pub(crate) fn lift(&mut self, m: Tok, b: Tok, t: Tok) -> Tok {
        if t == b {
            return m;
        }
        let key = self.keyed_parent.get(&t).map(|&(_, a)| a);
        self.marker_load(m, key)
    }

    /// The run of `call` (`Node::frame`): the run its result node belongs
    /// to (a call an instance made has its own result slot). A temporary
    /// the solver makes for one call is of that run.
    pub(crate) fn call_run(&self, call: CallId) -> u32 {
        let Some(c) = self.calls.get(call as usize) else {
            return 0;
        };
        // Its operands are nodes of the run that made it.
        let this = match c.this {
            ThisArg::Node(n) => Some(n),
            _ => None,
        };
        std::iter::once(c.ret)
            .chain(this)
            .chain(c.args.iter().copied())
            .filter(|&n| n != NO_NODE)
            .map(|n| self.nodes[n as usize].frame)
            .find(|&f| f != 0)
            .unwrap_or(0)
    }

    /// The tokens of argument marker `b`'s family.
    pub(crate) fn family(&self, b: Tok) -> Vec<Tok> {
        let mut v = vec![b];
        v.extend(self.marker_reach.get(&b).copied());
        v.extend(
            self.keyed_reach
                .get(&b)
                .into_iter()
                .flatten()
                .map(|&(_, r)| r),
        );
        v
    }

    /// Per key of `process` the realm declares as a host array of strings
    /// (`value = dynamic, elements = string`) or as a host object whose own
    /// values are strings (`kind = exotic, values = string`: `env`): the
    /// property's node, holding the one object the runtime makes, its
    /// elements / own values strings.
    pub(crate) fn process_string_arrays(&mut self) -> Vec<(Atom, NodeId, Tok)> {
        let declared: Vec<(&'static str, &'static str, bool)> = self
            .declarations
            .namespace(BuiltinNs::Process, self)
            .map(|s| {
                self.declarations
                    .shape(s)
                    .properties
                    .iter()
                    .filter_map(|p| match (p.strings, p.record) {
                        (Some(d), _) => Some((p.key, d, false)),
                        (None, Some(d)) => Some((p.key, d, true)),
                        (None, None) => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        declared
            .into_iter()
            .map(|(key, display, record)| {
                let t = match record {
                    true => self.host_string_record(display),
                    false => self.host_string_array(display),
                };
                let n = self.node_l(display);
                self.add_tok(n, t);
                (self.atom(key), n, t)
            })
            .collect()
    }

    fn host_string_array(&mut self, display: &str) -> Tok {
        self.host_strings(display, "arraybox")
    }

    /// The one host object of a `values = string` declaration
    /// (`process.env`: perry-runtime process/env_misc.rs
    /// `js_process_env_impl`, one per agent): an ordinary object
    /// (`js_object_alloc`: [[Prototype]] %Object.prototype%) whose own
    /// values are strings; a [[Set]] on it stores ToString(v)
    /// (`Model::store_into`, `process_env_set_field` -> `js_setenv`).
    fn host_string_record(&mut self, display: &str) -> Tok {
        self.host_strings(display, "stringrecord")
    }

    fn host_strings(&mut self, display: &str, what: &'static str) -> Tok {
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: u32::MAX,
                site: u32::MAX - 1,
                what,
            },
            display: display.into(),
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        let fa = self.field_any(t);
        self.add_prim(fa, prim::STR);
        t
    }

    /// The object a failed runtime operation throws (`exception::throw_core`:
    /// TypeError, RangeError, SyntaxError, ReferenceError, URIError, the fs
    /// errors): a fresh realm `Error` (family Error, as `new Error()`), one
    /// for every kind. Its own `message`, `stack` and `name` are strings;
    /// an own key the runtime writes on it (`code`, `errno`, `syscall`,
    /// `path`, ...: `set_error_user_prop`) holds a primitive, but one a
    /// producer declares (`feed_core_error_own`): its own properties are
    /// those, so a copy of them reads its fields (`own_props_modelled`).
    ///
    /// One object stands for every such error of the program: their births
    /// are the same runtime code with the same own keys, so the one token
    /// is their join. A token per request made one per solve step that asks
    /// (a captured stack on an unknown target throws one, and a caught one
    /// can be that target again): no finite key, and the solve never ended.
    pub(crate) fn runtime_error(&mut self) -> Tok {
        if let Some(t) = self.runtime_err {
            return t;
        }
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: u32::MAX,
                site: u32::MAX - 2,
                what: "Error",
            },
            display: "runtime:Error".into(),
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        for k in ["message", "stack", "name"] {
            let a = self.atom(k);
            let f = self.error_birth_field(t, a);
            self.add_prim(f, prim::STR);
        }
        let fa = self.field_any(t);
        self.add_prim(fa, prim::ALL);
        self.runtime_err = Some(t);
        t
    }

    /// Field `a` of Error `t` as its birth makes it: under rule ENUM-ERROR
    /// (`builtins::enum_error`) a non-enumerable own property (`message`,
    /// `cause`, `errors`: CreateNonEnumerableDataPropertyOrThrow, ECMA-262
    /// 20.5.1.1, 20.5.8.1, 20.5.7.1.1; Node's `stack`), not an enumerable
    /// key a for-in visits (`Node::enum_key`).
    pub(crate) fn error_birth_field(&mut self, t: Tok, a: Atom) -> NodeId {
        match crate::builtins::enum_error() {
            true => self.field_r(t, a),
            false => self.field(t, a),
        }
    }

    /// R-CEOWN: the own properties a runtime producer gives a core error
    /// before it is thrown, beside the primitives of `runtime_error`: each
    /// row of the realm table `CORE_ERROR_OWN`, read from perry-runtime's
    /// source (error.rs `CoreError::with_own_string_array`: module_require.rs
    /// gives a failed `require` of a `createRequire` an enumerable own
    /// `requireStack`, a fresh Array of strings, as Node does). One token per
    /// key stands for that value of every such error, as `runtime_error`
    /// stands for the errors: one Array whose elements are strings (and
    /// what the program stores in it). Sabotage `ceown`: no row is fed.
    pub(crate) fn feed_core_error_own(&mut self, sabotage: bool) {
        let t = self.runtime_error();
        if sabotage {
            return;
        }
        let mut keys: Vec<&'static str> = Vec::new();
        for row in perry_realm_table::CORE_ERROR_OWN {
            if keys.contains(&row.key) {
                continue;
            }
            keys.push(row.key);
            let v = match row.value {
                perry_realm_table::CoreErrorOwnValue::StringArray => {
                    self.host_string_array(&format!("runtime:Error.{}", row.key))
                }
            };
            let a = self.atom(row.key);
            let f = self.field(t, a);
            self.add_tok(f, v);
        }
    }

    pub(super) fn marker_template(&mut self, display: String) -> TmplId {
        let tm = self.tmpls.len() as TmplId;
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: 0,
                site: 0,
                what: "parameter marker",
            },
            display,
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        tm
    }

    /// The marker of parameter `i` of contract function `f`.
    pub(crate) fn param_marker_tok(&mut self, f: FnIdx, i: u32) -> Tok {
        if let Some(&t) = self.marker_of.get(&(f, i)) {
            return t;
        }
        let tm = self.tmpls.len() as TmplId;
        // `u32::MAX`: the receiver of a published method (DECISIONS 57).
        let display = match i {
            u32::MAX => format!("{}:this", self.funcs[f as usize].name),
            _ => format!("{}:param{i}", self.funcs[f as usize].name),
        };
        self.tmpls.push(Template {
            kind: TmplKind::BObj {
                module: 0,
                site: 0,
                what: "parameter marker",
            },
            display,
            birth_keys: Vec::new(),
            definite: Vec::new(),
            declared: Vec::new(),
            reserved: Vec::new(),
            inert_definite: Vec::new(),
            inert_reads: Vec::new(),
            parent: None,
            ctor: None,
            native_parent: None,
            accessor_keys: Vec::new(),
            has_computed_members: false,
            field_init: None,
            proto_members: Vec::new(),
            parent_value: None,
            parent_links: Vec::new(),
            null_proto: false,
            chain_miss: false,
            chain_miss_open: false,
            species: None,
            per_evaluation: false,
            static_methods: Vec::new(),
        });
        let t = self.tok(TokKind::Obj(tm, NO_CTX));
        // What the argument reaches has its own marker (fields of fields
        // reach it again), so a result can tell the argument itself from
        // values reachable from it (§11.2 "the return").
        let rm = self.tmpls.len() as TmplId;
        let mut reach = self.tmpls[tm as usize].clone();
        reach.display = format!("{}:reach", self.tmpls[tm as usize].display);
        self.tmpls.push(reach);
        let r = self.tok(TokKind::Obj(rm, NO_CTX));
        self.param_marker.insert(t, (f, i));
        self.param_marker.insert(r, (f, i));
        self.reach_marker.insert(r);
        self.marker_reach.insert(t, r);
        self.marker_of.insert((f, i), t);
        // Markers before their field nodes: those nodes are of the marker.
        let any = self.field_any(t);
        self.add_tok(any, r);
        let rany = self.field_any(r);
        self.add_tok(rany, r);
        t
    }
}

/// `PERRY_FACTS_WHY_ACT=<fn-substring>` (diagnostic, off by default): print
/// the activation path of each matching function when it first activates.
pub(crate) fn why_act() -> Option<&'static String> {
    static W: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    W.get_or_init(|| {
        std::env::var("PERRY_FACTS_WHY_ACT")
            .ok()
            .filter(|v| !v.is_empty())
    })
    .as_ref()
}
