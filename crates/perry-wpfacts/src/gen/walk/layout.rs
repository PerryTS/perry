//! Constraint generation, part 1c: template birth layouts and the class chain.

use super::*;

impl<'a> Gen<'a> {
    pub(super) fn compute_birth_keys(&mut self, tm: TmplId, module: &Module) {
        // Another unit's class: its keys are its contract's.
        if !self.m.tmpls[tm as usize].birth_keys.is_empty() || self.stand_in_cc.contains_key(&tm) {
            return;
        }
        let mut keys = Vec::new();
        let mut definite = Vec::new();
        let mut reserved = Vec::new();
        let mut inert_definite = Vec::new();
        let mut inert_reads = Vec::new();
        if let Some(p) = self.m.tmpls[tm as usize].parent {
            if let TmplKind::Class { module: pm, .. } = self.m.tmpls[p as usize].kind {
                let pmod = self.modules[pm as usize].1;
                self.compute_birth_keys(p, pmod);
            }
            keys = self.m.tmpls[p as usize].birth_keys.clone();
            definite = self.m.tmpls[p as usize].definite.clone();
            reserved = self.m.tmpls[p as usize].reserved.clone();
            inert_definite = self.m.tmpls[p as usize].inert_definite.clone();
            inert_reads = self.m.tmpls[p as usize].inert_reads.clone();
            if let Some(kept) = self.door_prefix(tm) {
                for &a in definite.iter().filter(|a| !kept.contains(a)) {
                    push_unique(&mut reserved, a);
                }
                definite.retain(|a| kept.contains(a));
                inert_definite.clear();
                inert_reads.clear();
            }
        }
        if let Some((_, np)) = self.m.tmpls[tm as usize].native_parent.clone() {
            // Keys the native parent constructor defines (summary, E21).
            for k in crate::builtins::native_parent_keys(&np) {
                let a = self.m.atom(k);
                push_unique(&mut keys, a);
            }
            // node's `EventEmitter.init` (perry-runtime
            // `init_event_emitter_state`) gives the new instance its own
            // `_events` map: an own data key once construction is over,
            // unless an accessor of the class's chain intercepts the
            // runtime's [[Set]] (`state_set`) of it. Before init's store the
            // reserved slot is the birth hole (`new_event_emitter`): init's
            // own read sees `undefined` there by birth order
            // (`effects::Run::unborn`).
            if np == "EventEmitter" {
                let a = self.m.atom("_events");
                if !self.m.tmpls[tm as usize].accessor_keys.contains(&a) {
                    push_unique(&mut definite, a);
                }
            }
        }
        if let Some(layout) = self
            .m
            .realm_parent
            .get(&tm)
            .and_then(|id| crate::builtins::construct_layout(id))
        {
            // `super(...)` runs the realm parent's declared construct on the
            // instance (`run_super_construct`): the fields its `fresh` result
            // defines are the instance's first own keys, present from then on
            // when every result defines them.
            for k in layout.accessors {
                let key = self.m.atom(k);
                push_unique(&mut self.m.tmpls[tm as usize].accessor_keys, key);
            }
            for k in layout.keys {
                let a = self.m.atom(k);
                push_unique(&mut keys, a);
                if layout.definite.contains(&k) {
                    push_unique(&mut definite, a);
                }
            }
        }
        let TmplKind::Class {
            module: mi, name, ..
        } = self.m.tmpls[tm as usize].kind.clone()
        else {
            return;
        };
        let Some(c) = module.classes.iter().find(|c| c.name == name) else {
            return;
        };
        self.proto_first_class(tm, c);
        let mut declared = Vec::new();
        let phase = self.ctor_phase.get(&tm).cloned();
        // A parent constructor that leaks `this` lets an observer see the
        // instance before any key of this class is stored or defined. Asked
        // of the chain as it stands: `CtorPhase::parent_leaks` was taken
        // before the solve, when a parent value not yet settled counts as a
        // leak; `settle_parent_layouts` recomputes these keys once it is.
        let parent_leaks = !self.parent_pending(tm) && self.parent_chain_leaks(tm);
        if parent_leaks {
            self.m.birth_parent_leaks.insert(tm);
        } else {
            self.m.birth_parent_leaks.remove(&tm);
        }
        // A parent constructor that may add a key out of the layout's order
        // leaves the instance ordered by an overflow: every key this class
        // adds then gets an entry there, so none is created by a bare store
        // (`CtorPhase::disordered`).
        let parent_disordered = self.parent_chain_disordered(tm);
        // The keys in the order construction defines them
        // (`perry_hir::private_names::construction_entries`): a private
        // field's entry is claimed at its declaration, so it holds the next
        // slot like a public field's (#8969). A key the constructor stores
        // that is no field of the class (a method or accessor name, an
        // inherited field, a computed string key) goes where the constructor
        // first stores it: before the first reservation stored after it, the
        // order the class's layout lists it in (codegen `own_keys`).
        let field_names: std::collections::BTreeSet<&str> = c
            .fields
            .iter()
            .filter(|f| !f.is_private)
            .map(|f| f.name.as_str())
            .collect();
        for (at, f) in c.fields.iter().enumerate() {
            // A computed key's entry is defined here too, under a key this
            // does not name: a birth key no program key equals and nothing
            // says is present, so neither it nor any key after it, a
            // subclass's in any module included, has a known slot.
            if f.key_expr.is_some() {
                let entry = format!("#<perry:computed-field:{}:{at}>", c.id);
                let a = self.m.private_atom(&entry);
                push_unique(&mut keys, a);
                continue;
            }
            if let (Some(ph), perry_hir::ClassFieldOrigin::ConstructorStore, false) =
                (phase.as_ref(), f.origin, f.is_private)
            {
                if let Some(at) = ph.assigned_order.iter().position(|k| *k == f.name) {
                    for k in &ph.assigned_order[..at] {
                        if !field_names.contains(k.as_str()) {
                            let a = self.m.atom(k);
                            push_unique(&mut keys, a);
                        }
                    }
                }
            }
            let a = if f.is_private {
                let key = self.private_field_key(mi, c, &f.name);
                self.m.private_atom(&key)
            } else {
                self.m.atom(&f.name)
            };
            push_unique(&mut keys, a);
            match f.origin {
                perry_hir::ClassFieldOrigin::Declared => push_unique(&mut declared, a),
                // A reservation holds the hole until the constructor stores
                // it: present from birth on only when the construction phase
                // stores it before anyone can observe the instance
                // (`CtorPhase::definite`, below).
                perry_hir::ClassFieldOrigin::ConstructorStore => push_unique(&mut reserved, a),
                // A field is defined at the birth, in order: present from
                // birth on unless the instance could be observed before its
                // definition (`CtorPhase::late_fields`, a leaking parent);
                // then it is a reservation like a constructor store.
                perry_hir::ClassFieldOrigin::Definition | perry_hir::ClassFieldOrigin::Capture
                    if parent_leaks
                        || parent_disordered
                        || phase
                            .as_ref()
                            .is_some_and(|ph| ph.late_fields.contains(&f.name)) =>
                {
                    push_unique(&mut reserved, a)
                }
                // Stubs are codegen's; the facts read each class itself.
                perry_hir::ClassFieldOrigin::ImportedEntry => {}
                perry_hir::ClassFieldOrigin::Definition | perry_hir::ClassFieldOrigin::Capture => {
                    push_unique(&mut definite, a)
                }
            }
        }
        self.m.tmpls[tm as usize].declared = declared;
        if let Some(ph) = phase {
            if !ph.m_calls.is_empty() {
                let names: Vec<(Atom, Option<TmplId>)> = ph
                    .m_calls
                    .iter()
                    .map(|k| (self.m.atom(k), self.method_owner(tm, k)))
                    .collect();
                self.m.rule_m.insert(tm, names);
            }
            if !ph.s_calls.is_empty() {
                let v: Vec<(Atom, Option<TmplId>)> = ph
                    .s_calls
                    .iter()
                    .map(|k| (self.m.atom(k), self.setter_owner(tm, k)))
                    .collect();
                self.m.rule_s.insert(tm, v);
            }
            for k in &ph.assigned_order {
                let a = self.m.atom(k);
                push_unique(&mut keys, a);
            }
            // R-RECV-CHAIN: the steps the solved prototypes are asked about.
            let steps: Vec<Atom> = ph
                .plain_adds
                .iter()
                .chain(&ph.method_reads)
                .map(|k| self.m.atom(k))
                .collect();
            if steps.is_empty() {
                self.m.birth_steps.remove(&tm);
            } else {
                self.m.birth_steps.insert(tm, steps);
            }
            if !parent_leaks && !parent_disordered {
                for k in &ph.definite {
                    let a = self.m.atom(k);
                    push_unique(&mut definite, a);
                }
                // Rule I: a native parent's prototypes hold builtin
                // accessors no program definition names: no inert read.
                if !self.native_on_chain(tm) {
                    for k in &ph.inert_definite {
                        let a = self.m.atom(k);
                        push_unique(&mut inert_definite, a);
                    }
                    for k in &ph.inert_reads {
                        let a = self.m.atom(k);
                        push_unique(&mut inert_reads, a);
                    }
                }
            }
        }
        // A parent that is a value (§17.2) is not known before the solve
        // settles it: the keys its constructor adds first are unknown, so
        // no key of this class has a known slot or is known present (a read
        // may see `undefined` while the parent runs). Settled, the parent's
        // keys are the prefix (`settle_parent_layouts`).
        if self.parent_pending(tm) {
            definite.clear();
            reserved.clear();
            inert_definite.clear();
        } else if self.value_parent_on_chain(tm) && self.parent_chain_leaks(tm) {
            inert_definite.clear();
            let n = self.m.tmpls[tm as usize]
                .parent
                .map_or(0, |p| self.m.tmpls[p as usize].definite.len());
            definite.truncate(n);
        }
        // R-FREEZE-OBJPROTO: a key a [[Set]] may fail to create
        // (`Model::objproto_set_fails`) is not definite; a freeze met before
        // this birth is computed takes it out here, a later one in the solve.
        definite.retain(|&a| !self.m.objproto_set_fails(tm, a));
        inert_definite.retain(|&a| !self.m.objproto_set_fails(tm, a));
        reserved.retain(|a| !definite.contains(a));
        inert_definite.retain(|a| !definite.contains(a));
        if inert_definite.is_empty() {
            inert_reads.clear();
        }
        self.m.tmpls[tm as usize].inert_definite = inert_definite;
        self.m.tmpls[tm as usize].inert_reads = inert_reads;
        self.m.tmpls[tm as usize].birth_keys = keys;
        self.m.tmpls[tm as usize].definite = definite;
        self.m.tmpls[tm as usize].reserved = reserved;
    }

    /// This program's class of template `tm` (`None`: not a class template
    /// or not found).
    fn class_of(&self, tm: TmplId) -> Option<&'a Class> {
        let TmplKind::Class { module, name, .. } = &self.m.tmpls[tm as usize].kind else {
            return None;
        };
        self.modules[*module as usize]
            .1
            .classes
            .iter()
            .find(|c| &c.name == name)
    }

    /// RULEM1 (rule M through the chain): the method a `this.m()` call in
    /// `tm`'s constructor runs, for each name `m`: the instance under
    /// construction has `tm`'s prototype (the `new` target is `tm`; a
    /// subclass's instance runs another method only when that subclass or a
    /// class between names `m`: `Gen::settle_rule_m` / `m_override_leaks`),
    /// and [[Get]] (ECMA-262 10.1.8.1 OrdinaryGet) takes the nearest
    /// prototype that names `m`: `tm` first, then its parents. That class
    /// decides: the name counts when it is one of the class's plain methods
    /// (`ctor_phase::own_callees`: declared once, no accessor or field under
    /// it, no async / generator body, no `return`). The solved prototypes
    /// must keep it (`derive::rule_m_problem`, with `method_owner`).
    /// A name a parent's construction may make an own key of the instance
    /// (a key its constructor phase assigns, `CtorPhase::assigned_order`, or
    /// a field it declares) is no prototype read after `super()`: it does
    /// not count. The walk stops at a class this program does not show, past
    /// a native parent, and at a parent whose phase is not known yet.
    /// CLOSED-WORLD PREMISE (owner 2026-11-14): every class is in the program.
    pub(crate) fn chain_callees(
        &self,
        tm: TmplId,
    ) -> std::collections::BTreeMap<String, &'a perry_hir::Function> {
        let mut out = std::collections::BTreeMap::new();
        let mut named = std::collections::BTreeSet::new();
        // Keys some parent's construction may leave own on the instance.
        let mut own_keys = std::collections::BTreeSet::new();
        let mut up = self.m.tmpls[tm as usize].parent;
        let mut known = self.m.tmpls[tm as usize].native_parent.is_none();
        while let Some(p) = up {
            let (Some(c), Some(ph)) = (self.class_of(p), self.ctor_phase.get(&p)) else {
                known = false;
                break;
            };
            own_keys.extend(ph.assigned_order.iter().cloned());
            own_keys.extend(c.fields.iter().map(|f| f.name.clone()));
            if self.m.tmpls[p as usize].native_parent.is_some() {
                known = false;
                break;
            }
            up = self.m.tmpls[p as usize].parent;
        }
        let mut cur = Some(tm);
        while let Some(t) = cur {
            let Some(c) = self.class_of(t) else {
                break;
            };
            let callees = crate::ctor_phase::own_callees(c);
            let names = c
                .methods
                .iter()
                .map(|m| m.name.as_str())
                .chain(c.getters.iter().map(|(k, _)| k.as_str()))
                .chain(c.setters.iter().map(|(k, _)| k.as_str()))
                .chain(c.fields.iter().map(|f| f.name.as_str()));
            for k in names.collect::<Vec<_>>() {
                if !named.insert(k.to_string()) {
                    continue;
                }
                if let Some(&f) = callees.get(k) {
                    if !own_keys.contains(k) {
                        out.insert(k.to_string(), f);
                    }
                }
            }
            // Past `tm` only through parents whose construction is known.
            if !known || self.m.tmpls[t as usize].native_parent.is_some() {
                break;
            }
            cur = self.m.tmpls[t as usize].parent;
        }
        out
    }

    /// RULEM1: the class on `tm`'s chain whose method `k` a followed
    /// `this.k()` call resolves to (`chain_callees`).
    fn method_owner(&self, tm: TmplId, k: &str) -> Option<TmplId> {
        let mut cur = Some(tm);
        while let Some(t) = cur {
            let c = self.class_of(t)?;
            if c.methods.iter().any(|m| m.name == k)
                || c.getters.iter().any(|(n, _)| n == k)
                || c.setters.iter().any(|(n, _)| n == k)
                || c.fields.iter().any(|f| f.name == k)
            {
                return c.methods.iter().any(|m| m.name == k).then_some(t);
            }
            cur = self.m.tmpls[t as usize].parent;
        }
        None
    }

    /// R9STORE3 rule S: the key -> setter map of `tm`'s chain: for each key
    /// the nearest class (`tm` first, then its parents: 10.1.8 / 10.1.9 walk
    /// the prototypes in that order) that names it as a method, accessor or
    /// field decides; it counts when that class declares exactly one setter
    /// under it, no method or field (a field is an own key at construction)
    /// and the setter body has no `return` (it would end the walk's
    /// constructor). The walk stops at a class this program does not show.
    pub(crate) fn chain_setters(
        &self,
        tm: TmplId,
    ) -> std::collections::BTreeMap<String, &'a perry_hir::Function> {
        let mut out = std::collections::BTreeMap::new();
        let mut named = std::collections::BTreeSet::new();
        let mut cur = Some(tm);
        while let Some(t) = cur {
            let Some(c) = self.class_of(t) else {
                break;
            };
            let names = c
                .methods
                .iter()
                .map(|m| m.name.as_str())
                .chain(c.proto_getters().map(|(k, _)| k.as_str()))
                .chain(c.proto_setters().map(|(k, _)| k.as_str()))
                .chain(c.fields.iter().map(|f| f.name.as_str()));
            for k in names.collect::<Vec<_>>() {
                if !named.insert(k.to_string()) {
                    continue;
                }
                let mut ss = c.proto_setters().filter(|(n, _)| n == k);
                if let (Some((_, f)), None) = (ss.next(), ss.next()) {
                    if !c.methods.iter().any(|m| m.name == k)
                        && !c.fields.iter().any(|x| x.name == k)
                        && !crate::ctor_phase::has_return(&f.body)
                    {
                        out.insert(k.to_string(), f);
                    }
                }
            }
            if self.m.tmpls[t as usize].native_parent.is_some() {
                break;
            }
            cur = self.m.tmpls[t as usize].parent;
        }
        out
    }

    /// Rule S: the class on `tm`'s chain whose setter `k` resolves to
    /// (`chain_setters`).
    fn setter_owner(&self, tm: TmplId, k: &str) -> Option<TmplId> {
        let mut cur = Some(tm);
        while let Some(t) = cur {
            let c = self.class_of(t)?;
            if c.methods.iter().any(|m| m.name == k)
                || c.proto_getters().any(|(n, _)| n == k)
                || c.proto_setters().any(|(n, _)| n == k)
                || c.fields.iter().any(|f| f.name == k)
            {
                return c.proto_setters().any(|(n, _)| n == k).then_some(t);
            }
            cur = self.m.tmpls[t as usize].parent;
        }
        None
    }

    /// Some class on `tm`'s chain (itself too) extends a native constructor.
    fn native_on_chain(&self, tm: TmplId) -> bool {
        let mut cur = Some(tm);
        while let Some(c) = cur {
            if self.m.tmpls[c as usize].native_parent.is_some() {
                return true;
            }
            cur = self.m.tmpls[c as usize].parent;
        }
        false
    }

    /// Some class on `tm`'s chain has a parent value not settled to one
    /// class (§17.2).
    fn parent_pending(&self, tm: TmplId) -> bool {
        let mut cur = Some(tm);
        while let Some(c) = cur {
            let t = &self.m.tmpls[c as usize];
            if t.parent_value.is_some()
                && t.parent.is_none()
                && !self.m.realm_parent.contains_key(&c)
            {
                return true;
            }
            cur = t.parent;
        }
        false
    }

    /// `tm` is linked to a realm parent (`Model::realm_parent`) whose declared
    /// construct hands the instance to other code before `tm`'s own keys
    /// are defined.
    fn realm_parent_leaks(&self, tm: TmplId) -> bool {
        self.m
            .realm_parent
            .get(&tm)
            .is_some_and(|id| crate::builtins::construct_layout(id).is_none_or(|l| l.leaks))
    }

    /// Some class on `tm`'s chain takes its parent from a value (§17.2).
    fn value_parent_on_chain(&self, tm: TmplId) -> bool {
        let mut cur = Some(tm);
        while let Some(c) = cur {
            if self.m.tmpls[c as usize].parent_value.is_some() {
                return true;
            }
            cur = self.m.tmpls[c as usize].parent;
        }
        false
    }

    /// `tm` itself takes its parent from a value not settled to one class
    /// (§17.2): before the solve, no link says which class it is.
    fn value_parent_pending(&self, tm: TmplId) -> bool {
        let t = &self.m.tmpls[tm as usize];
        t.parent_value.is_some() && t.parent.is_none() && !self.m.realm_parent.contains_key(&tm)
    }

    /// `x` is `tm` or a class up `tm`'s parent links.
    fn on_chain(&self, tm: TmplId, x: TmplId) -> bool {
        let mut cur = Some(tm);
        while let Some(c) = cur {
            if c == x {
                return true;
            }
            cur = self.m.tmpls[c as usize].parent;
        }
        false
    }

    /// A constructor up `tm`'s chain may leak `this` before `tm`'s own
    /// stores run: one that leaks, a native parent, a parent value not
    /// settled, or another unit's class (its constructor is not seen).
    /// Whether `tm`'s constructor or one up its chain leaks `this`
    /// (published as `ClassContract::ctor_leaks`).
    pub(crate) fn chain_leaks(&self, tm: TmplId) -> bool {
        self.ctor_phase.get(&tm).map_or(true, |ph| ph.leaks) || self.parent_chain_leaks(tm)
    }

    /// Whether `tm`'s constructor, or one up its chain, may return an object
    /// other than its `this` (published as `ClassContract::ctor_returns`).
    /// `new` then yields the returned value, so the class's instance is not
    /// the whole result. Unsettled parents and another unit's constructors
    /// that return answer yes.
    pub(crate) fn chain_returns(&self, tm: TmplId) -> bool {
        if self.parent_pending(tm) {
            return true;
        }
        let mut cur = Some(tm);
        while let Some(c) = cur {
            if self.stand_in_cc.get(&c).is_some_and(|cc| cc.ctor_returns) {
                return true;
            }
            if let Some(f) = self.m.tmpls[c as usize].ctor {
                if self.m.ctor_returns_object(f) {
                    return true;
                }
            }
            cur = self.m.tmpls[c as usize].parent;
        }
        false
    }

    /// Some constructor up the chain may leave the instance with an
    /// out-of-order add behind it (`CtorPhase::disordered`).
    fn parent_chain_disordered(&self, tm: TmplId) -> bool {
        let mut cur = self.m.tmpls[tm as usize].parent;
        while let Some(p) = cur {
            if self.ctor_phase.get(&p).is_some_and(|ph| ph.disordered) {
                return true;
            }
            cur = self.m.tmpls[p as usize].parent;
        }
        false
    }

    /// R9BIRTH1 rule C: a derived class's construction phase again, with
    /// the keys its parent chain's constructors definitely leave as own data
    /// properties (`CtorPhase::definite`) present after `super()`: storing
    /// one is no add (`ctor_phase::analyze_in_present_m`). Parents first. Only
    /// for a chain of this program's classes that never leaks `this` before
    /// its keys are stored (no observer could delete one) and whose
    /// constructors return no value (`super()` binds `this` to the object
    /// the parent constructed). `only`: these classes (parents first) instead
    /// of every derived one.
    pub(super) fn ctor_phase_present(
        &mut self,
        modules: &[(&str, &'a Module)],
        only: Option<&[TmplId]>,
    ) {
        let mut by_tm: FxHashMap<TmplId, (usize, &'a Class)> = FxHashMap::default();
        for mi in 0..modules.len() {
            for c in self.classes_of(mi) {
                by_tm.insert(self.mods[mi].classes[&c.name], (mi, c));
            }
        }
        let depth = |m: &Model, tm: TmplId| {
            let (mut d, mut cur) = (0usize, m.tmpls[tm as usize].parent);
            while let Some(p) = cur {
                d += 1;
                cur = m.tmpls[p as usize].parent;
            }
            d
        };
        let mut todo: Vec<TmplId> = by_tm
            .keys()
            .copied()
            .filter(|&tm| self.m.tmpls[tm as usize].parent.is_some())
            .filter(|tm| only.is_none_or(|o| o.contains(tm)))
            .collect();
        todo.sort_by_key(|&tm| (depth(&self.m, tm), tm));
        for tm in todo {
            // R-RECV-CHAIN: the classes above `tm` hold their final phases
            // here (parents first), so `tm`'s leak is asked of them.
            if self.override_leaks(&by_tm, &[tm]).is_empty() {
                self.m_override_leaks.remove(&tm);
            } else {
                self.m_override_leaks.insert(tm);
            }
            if self.parent_chain_leaks(tm) {
                continue;
            }
            let mut present = std::collections::BTreeSet::new();
            let mut cur = self.m.tmpls[tm as usize].parent;
            let mut ok = true;
            while let Some(p) = cur {
                match (self.ctor_phase.get(&p), by_tm.get(&p)) {
                    (Some(ph), Some((_, pc)))
                        if !pc
                            .constructor
                            .as_ref()
                            .is_some_and(|f| crate::ctor_phase::returns_value(&f.body)) =>
                    {
                        present.extend(ph.definite.iter().cloned());
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
                cur = self.m.tmpls[p as usize].parent;
            }
            if !ok || present.is_empty() {
                continue;
            }
            let (mi, c) = by_tm[&tm];
            let shapes = crate::ctor_phase::plain_shapes(&modules[mi].1.classes);
            let setters = self.chain_setters(tm);
            let callees = self.chain_callees(tm);
            let ph = crate::ctor_phase::analyze_in_present_ms(
                c,
                &shapes,
                &present,
                &callees,
                &setters,
                self.m.ns_pairs,
            );
            let followed = !ph.m_calls.is_empty() || !ph.s_calls.is_empty();
            self.ctor_phase.insert(tm, ph);
            if followed {
                self.settle_rule_m(modules, Some((tm, &present)));
            }
        }
    }

    /// R9BIRTH3 rule M. A class `P` whose constructor's `this.m()` call the
    /// phase followed (`CtorPhase::m_calls`) keeps it when no class below
    /// `P` defines `m` (every instance that runs the call finds P's method:
    /// 10.1.8 from its own prototype, a subclass's prototype first), or when
    /// the birth is the same with the call taken as a leak
    /// (`CtorPhase::same_birth`): then a subclass whose prototype holds
    /// another `m` only leaks at the call (`m_override_leaks`). Otherwise
    /// the phase takes the call as a leak. `only`: settle this
    /// class (with its parent chain's present keys, rule C) instead of all.
    /// CLOSED-WORLD PREMISE (owner 2026-11-14): every class is in the program.
    pub(super) fn settle_rule_m(
        &mut self,
        modules: &[(&str, &'a Module)],
        only: Option<(TmplId, &std::collections::BTreeSet<String>)>,
    ) {
        let mut by_tm: FxHashMap<TmplId, (usize, &'a Class)> = FxHashMap::default();
        for mi in 0..modules.len() {
            for c in self.classes_of(mi) {
                by_tm.insert(self.mods[mi].classes[&c.name], (mi, c));
            }
        }
        let defines = |c: &Class, k: &str| {
            c.methods.iter().any(|m| m.name == k)
                || c.proto_getters().any(|(n, _)| n == k)
                || c.proto_setters().any(|(n, _)| n == k)
        };
        let mut tms: Vec<TmplId> = by_tm.keys().copied().collect();
        tms.sort_unstable();
        let empty = std::collections::BTreeSet::new();
        let todo: Vec<(TmplId, &std::collections::BTreeSet<String>)> = match only {
            Some((tm, present)) => vec![(tm, present)],
            None => tms.iter().map(|&tm| (tm, &empty)).collect(),
        };
        for (tm, present) in todo {
            let calls = match self.ctor_phase.get(&tm) {
                Some(ph) if !ph.m_calls.is_empty() || !ph.s_calls.is_empty() => ph
                    .m_calls
                    .union(&ph.s_calls)
                    .cloned()
                    .collect::<std::collections::BTreeSet<String>>(),
                _ => continue,
            };
            // Some class below `tm` defines a followed method. SITEB5: a
            // class whose parent is a value not yet settled (`extends v`,
            // §17.2) has no parent link before the solve: the solve may
            // settle `v` to `tm` or a class below it, and then its instances
            // run its own method at the call (10.1.8 [[Get]] from their
            // prototype, a subclass's first). Every class up to that value
            // link may be below `tm`, as a class linked by name is.
            // SITEB6: unless that class is `tm` or one of `tm`'s ancestors
            // by its links: a prototype chain has no cycle (ECMA-262 10.1.2.1
            // OrdinarySetPrototypeOf step 8; a class's prototype is made
            // after its heritage is evaluated, 15.7.14 ClassDefinitionEvaluation
            // steps 6-7), so no value can settle it below `tm`.
            let overridden = tms.iter().any(|&d| {
                let mut cur = Some(d);
                let mut between = Vec::new();
                while let Some(x) = cur {
                    if x == tm {
                        break;
                    }
                    between.push(x);
                    cur = self.m.tmpls[x as usize].parent;
                }
                let below = match cur {
                    Some(_) => true,
                    None => between.last().is_some_and(|&top| {
                        self.value_parent_pending(top) && !self.on_chain(tm, top)
                    }),
                };
                below
                    && between.iter().any(|b: &TmplId| {
                        by_tm
                            .get(b)
                            .is_some_and(|(_, c)| calls.iter().any(|k| defines(c, k)))
                    })
            });
            if !overridden {
                self.m.rule_m_free.remove(&tm);
                continue;
            }
            self.m.rule_m_free.insert(tm);
            let (mi, c) = by_tm[&tm];
            let shapes = crate::ctor_phase::plain_shapes(&modules[mi].1.classes);
            let off = crate::ctor_phase::analyze_in_present_m(
                c,
                &shapes,
                present,
                false,
                self.m.ns_pairs,
            );
            if !self.ctor_phase[&tm].same_birth(&off) {
                self.ctor_phase.insert(tm, off);
            }
        }
        self.m_override_leaks = self.override_leaks(&by_tm, &tms);
    }

    /// The classes that reach a followed call (`CtorPhase::m_calls`,
    /// `s_calls`) of a parent constructor with another method there (rule M),
    /// through the parent links as they stand.
    fn override_leaks(
        &self,
        by_tm: &FxHashMap<TmplId, (usize, &'a Class)>,
        tms: &[TmplId],
    ) -> crate::pts::FxHashSet<TmplId> {
        let defines = |c: &Class, k: &str| {
            c.methods.iter().any(|m| m.name == k)
                || c.proto_getters().any(|(n, _)| n == k)
                || c.proto_setters().any(|(n, _)| n == k)
        };
        let mut leaks = crate::pts::FxHashSet::default();
        for &c in tms {
            let mut seen: Vec<TmplId> = vec![c];
            let mut cur = self.m.tmpls[c as usize].parent;
            let mut leak = self.birth_door(c, c);
            while let (false, Some(p)) = (leak, cur) {
                leak = self.ctor_phase.get(&p).is_some_and(|ph| {
                    ph.m_calls.iter().chain(&ph.s_calls).any(|k| {
                        seen.iter()
                            .any(|s| by_tm.get(s).is_some_and(|(_, sc)| defines(sc, k)))
                    })
                }) || self.birth_door(c, p);
                seen.push(p);
                cur = self.m.tmpls[p as usize].parent;
            }
            if leak {
                leaks.insert(c);
            }
        }
        leaks
    }

    /// Rule R-RECV-CHAIN (doors 1 and 2, the accessors class bodies
    /// declare). A step of the constructor of `q` (`c` or a class above it)
    /// that the walk took as running no code, taken for an instance of `c`:
    /// a store that creates key `k` (`CtorPhase::plain_adds`) is a [[Set]]
    /// that walks from `c`'s prototype (ECMA-262 10.1.9.2
    /// OrdinarySetWithOwnDescriptor: the object has no own `k`, so step 2
    /// asks its [[GetPrototypeOf]]), and a read of a method name
    /// (`CtorPhase::method_reads`) a [[Get]] that does (10.1.8.1
    /// OrdinaryGet). The nearest prototype of `c`'s chain that holds `k`
    /// decides: an accessor there is called with the object (10.1.9.2 step
    /// 7, 10.1.8.1 step 8), so `c`'s instance is observed at that step; a
    /// method there is a data property, which runs nothing. Asked per
    /// (class, key): a class whose chain declares no such accessor loses
    /// nothing. CLOSED-WORLD PREMISE (owner 2026-11-14): every class is in
    /// the program; an accessor installed at run time is the solve's
    /// (`Model::birth_step_hit`).
    fn birth_door(&self, c: TmplId, q: TmplId) -> bool {
        if self.m.recv_chain_sabotage == 1 {
            return false;
        }
        self.ctor_phase.get(&q).is_some_and(|ph| {
            ph.plain_adds
                .iter()
                .chain(&ph.method_reads)
                .any(|k| self.door_at(c, k))
        })
    }

    /// The nearest prototype of `c`'s chain that holds `k` holds an accessor.
    fn door_at(&self, c: TmplId, k: &str) -> bool {
        let mut cur = Some(c);
        while let Some(x) = cur {
            if let Some(xc) = self.class_of(x) {
                if xc.proto_getters().any(|(n, _)| n == k)
                    || xc.proto_setters().any(|(n, _)| n == k)
                {
                    return true;
                }
                if xc.methods.iter().any(|m| m.name == k) {
                    return false;
                }
            }
            cur = self.m.tmpls[x as usize].parent;
        }
        false
    }

    /// R-RECV-CHAIN: the parent chain's keys an instance of `tm` holds for
    /// sure when the constructor of a class above `tm` has a step that
    /// meets an accessor of `tm`'s chain (`birth_door`); `None`: no such
    /// step. The class nearest the root with one, `q`, runs first of them
    /// (13.3.7.1 SuperCall: the parent's constructor, then the rest): the
    /// keys of the classes above `q` exist by then, and of `q`'s own the
    /// keys stored on every path before each such step
    /// (`CtorPhase::step_before`). Every key a constructor from `q` down
    /// stores later can be read `undefined` by the accessor's body.
    fn door_prefix(&mut self, tm: TmplId) -> Option<Vec<Atom>> {
        let mut chain = Vec::new();
        let mut cur = self.m.tmpls[tm as usize].parent;
        while let Some(q) = cur {
            chain.push(q);
            cur = self.m.tmpls[q as usize].parent;
        }
        let q = chain.into_iter().rev().find(|&q| self.birth_door(tm, q))?;
        let ph = &self.ctor_phase[&q];
        let mut before: Option<std::collections::BTreeSet<String>> = None;
        for k in ph.plain_adds.iter().chain(&ph.method_reads) {
            if !self.door_at(tm, k) {
                continue;
            }
            let b = ph.step_before.get(k).cloned().unwrap_or_default();
            before = Some(match before {
                None => b,
                Some(x) => x.intersection(&b).cloned().collect(),
            });
        }
        let mut kept = self.m.tmpls[q as usize]
            .parent
            .map_or_else(Vec::new, |p| self.m.tmpls[p as usize].definite.clone());
        for k in before.unwrap_or_default() {
            if !k.starts_with('#') {
                let a = self.m.atom(&k);
                push_unique(&mut kept, a);
            }
        }
        Some(kept)
    }

    /// The override leaks over the phases as they stand now
    /// (`ctor_phase_present` rewalks them after `settle_rule_m`).
    pub(super) fn refresh_override_leaks(&mut self, modules: &[(&str, &'a Module)]) {
        let mut by_tm: FxHashMap<TmplId, (usize, &'a Class)> = FxHashMap::default();
        for mi in 0..modules.len() {
            for c in self.classes_of(mi) {
                by_tm.insert(self.mods[mi].classes[&c.name], (mi, c));
            }
        }
        let mut tms: Vec<TmplId> = by_tm.keys().copied().collect();
        tms.sort_unstable();
        self.m_override_leaks = self.override_leaks(&by_tm, &tms);
    }

    pub(super) fn parent_chain_leaks(&self, tm: TmplId) -> bool {
        if self.m_override_leaks.contains(&tm) {
            return true;
        }
        // Rule K: a parent's closure key is a present key in this class's
        // constructor, whose read hands out a closure that holds `this`.
        let mut up = self.m.tmpls[tm as usize].parent;
        while let Some(p) = up {
            if self
                .ctor_phase
                .get(&p)
                .is_some_and(|ph| !ph.closure_keys.is_empty())
            {
                return true;
            }
            up = self.m.tmpls[p as usize].parent;
        }
        if self.m.tmpls[tm as usize].native_parent.is_some()
            || self.parent_pending(tm)
            || self.realm_parent_leaks(tm)
        {
            return true;
        }
        let mut cur = self.m.tmpls[tm as usize].parent;
        while let Some(p) = cur {
            if self.ctor_phase.get(&p).is_some_and(|ph| ph.leaks)
                || self.stand_in_cc.get(&p).is_some_and(|c| c.ctor_leaks)
                || self.m.tmpls[p as usize].native_parent.is_some()
                || self.realm_parent_leaks(p)
            {
                return true;
            }
            cur = self.m.tmpls[p as usize].parent;
        }
        false
    }

    /// After the solve (§17.2 item 3, DECISIONS 47): each class whose parent
    /// value settled to one class takes that class's keys as its layout
    /// prefix, and every class below it in turn; its own keys are definite
    /// only when no constructor up the chain leaks `this`. The solve ran
    /// with no definite keys for them (`compute_birth_keys`): it saw every
    /// read as possibly `undefined`, which holds for any settled parent.
    pub(crate) fn settle_parent_layouts(&mut self) {
        self.m.settle_parent_values();
        let modules = self.modules.clone();
        let mut redo: Vec<(TmplId, usize)> = Vec::new();
        for mi in 0..modules.len() {
            for c in self.classes_of(mi) {
                let tm = self.mods[mi].classes[&c.name];
                if self.value_parent_on_chain(tm) {
                    redo.push((tm, mi));
                }
            }
        }
        // SITEB4: before the solve a parent value not yet settled closed the
        // phase at `super()` (`parent_pending`) and left the parent's keys
        // out of the layout order, so every store of an inherited key was an
        // out-of-order add. Settled, the chain is one of this program's
        // classes: rule M (overrides seen through the settled links) and rule C
        // (the parent chain's definite keys present after `super()`) run for
        // these classes as they do for a class linked by name, parents first.
        if !redo.is_empty() {
            let mut by_tm: FxHashMap<TmplId, (usize, &'a Class)> = FxHashMap::default();
            for mi in 0..modules.len() {
                for c in self.classes_of(mi) {
                    by_tm.insert(self.mods[mi].classes[&c.name], (mi, c));
                }
            }
            let mut tms: Vec<TmplId> = by_tm.keys().copied().collect();
            tms.sort_unstable();
            let leaks = self.override_leaks(&by_tm, &tms);
            self.m_override_leaks.extend(leaks);
            let only: Vec<TmplId> = redo.iter().map(|&(tm, _)| tm).collect();
            self.ctor_phase_present(&modules, Some(&only));
            // R-RECV-CHAIN: again over the phases the rewalk left.
            let leaks = self.override_leaks(&by_tm, &tms);
            self.m_override_leaks.extend(leaks);
            for &tm in &only {
                let leaks = self.parent_chain_leaks(tm);
                if let Some(ph) = self.ctor_phase.get_mut(&tm) {
                    ph.parent_leaks = leaks;
                }
            }
        }
        for &(tm, _) in &redo {
            self.m.tmpls[tm as usize].birth_keys.clear();
            self.m.tmpls[tm as usize].definite.clear();
            self.m.tmpls[tm as usize].reserved.clear();
        }
        for (tm, mi) in redo {
            self.compute_birth_keys(tm, modules[mi].1);
        }
    }
}
