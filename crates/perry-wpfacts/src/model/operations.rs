use super::*;

#[path = "operations/second_half.rs"]
mod second_half;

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
        n.dropped() || !n.pts.is_empty() || n.prim & (prim::STR | prim::SYMBOL) != 0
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
        let i = a as usize;
        if self.atom_internal.len() <= i {
            self.atom_internal.resize(i + 1, false);
        }
        self.atom_internal[i] = true;
        a
    }

    pub(crate) fn is_internal_atom(&self, a: Atom) -> bool {
        self.atom_internal.get(a as usize).copied().unwrap_or(false)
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

    /// Interpreted code may run: the interpreter is linked and a site may
    /// start it (the condition of `ProgramFacts::interp`). Whatever it
    /// writes onto a global namespace is outside every solve.
    pub(crate) fn interp_reachable(&self) -> bool {
        self.interp_linked && (self.interp_runs || self.dyn_eval.is_some() || self.top_calls > 0)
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
        self.esc_writer_why
            .get(&t)
            .map(|&r| self.reasons[r as usize].clone())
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
            self.nodes[id as usize].set_native_shared(true);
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
        if !node.native_shared() {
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

    /// D2: `n` belongs to a body that was activated and waits for
    /// `wake_activated` (`Act::woken`): the edges it made while it was inert
    /// are not registered yet.
    #[inline]
    pub fn awaits_wake(&self, n: NodeId) -> bool {
        self.act
            .as_ref()
            .is_some_and(|a| !a.woken.is_empty() && a.woken.contains(&self.node_fn[n as usize]))
    }

    /// D2: generation attaches a rule of an inert body to `holder`, a node
    /// that body does not own: it is set aside (`Act::foreign`).
    #[inline]
    pub fn foreign_rule(&self, holder: NodeId) -> bool {
        let f = self.cur_fn;
        f != NO_FN && !self.sum.ready && self.node_fn[holder as usize] != f && self.fn_inert(f)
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
        self.nodes[n as usize].set_const_src(true);
        n
    }

    /// R-CONST-SRC: the operands of a call that later callers join (their
    /// `this`, arguments and spreads flow into this call's): a constant
    /// source node among them is replaced by a node of the call's own that
    /// it feeds, so a joining caller's values never reach the source every
    /// other reader of that value shares.
    pub(crate) fn own_call_operands(&mut self, mut cs: CallSite) -> CallSite {
        let own = |m: &mut Self, n: &mut NodeId| {
            if m.nodes[*n as usize].const_src() {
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
            copy_define: false,
            proto_checked: false,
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
            copy_define: false,
            proto_checked: false,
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
        for (i, (t, th, a, _)) in self.bound.iter().enumerate() {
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
            a.sabotage
                .as_deref()
                .is_some_and(|s| s.split('+').any(|p| p == path))
        }) || f as usize >= self.funcs.len()
        {
            return;
        }
        let k = self.act_key(f);
        if self.act.as_ref().is_some_and(|a| a.fixed && !a.inert) {
            // R-ACT-CLOSED: a transfer of the final solve reached a body the
            // activation pass classified and left inactive: the set is no
            // superset of what runs. The body is not walked here: the reach
            // says so (`BodyReach::complete`), so no body is called inactive,
            // and the solve claims no fact (`compute_act`). Only the
            // negative controls leave the supplied set frozen.
            // The negative control `activation:act-closed` counts nothing.
            let name = &self.funcs[f as usize].name;
            let a = self.act.as_mut().unwrap();
            let off = a
                .sabotage
                .as_deref()
                .is_some_and(|s| s.split('+').any(|p| p == "act-closed"));
            if !off && a.seen.contains(&k) && !a.on.contains(&k) {
                if a.missed == 0 {
                    eprintln!(
                        "perry: wpfacts: the final solve reached {name} via {path}, a body the activation pass left inactive"
                    );
                }
                a.missed += 1;
            }
            return;
        }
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
