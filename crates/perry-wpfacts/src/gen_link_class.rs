use super::*;

impl<'a> Gen<'a> {
    pub(super) fn link_class(&mut self, mi: u32, c: &Class) {
        let tm = self.mods[mi as usize].classes[&c.name];
        if let Some(origin) = c
            .specialized_from
            .as_deref()
            .and_then(|name| self.resolve_class_name(mi, name))
        {
            self.m.constructor_origins.insert(tm, origin);
            self.m.rel(|| format!("ctororigin {tm} {origin}"));
        }
        // The name a member heritage carries (`extends O.Base`, `O["Base"]`)
        // is its property key, which names no binding: the parent is the
        // value the heritage evaluated to, whatever class elsewhere carries
        // that name (§17.2). A global name (`extends Error`) is a read of
        // the global object (`GlobalGet(0)`), a binding.
        let member = match c.extends_expr.as_deref() {
            Some(perry_hir::Expr::PropertyGet { object, .. }) => {
                !matches!(object.as_ref(), perry_hir::Expr::GlobalGet(0))
            }
            Some(
                perry_hir::Expr::IndexGet { .. }
                | perry_hir::Expr::RegionOut { .. }
                | perry_hir::Expr::StaticFieldGet { .. },
            ) => true,
            _ => false,
        };
        let binding = c.extends_name.as_deref().filter(|_| !member);
        let parent = binding.and_then(|n| self.resolve_class_name(mi, n));
        let builtin_parent =
            binding.filter(|n| parent.is_none() && crate::builtins::native_parent_summarized(n));
        if let Some(p) = parent {
            self.m.tmpls[tm as usize].parent = Some(p);
        } else if let Some(n) = builtin_parent {
            // The binding's module when HIR resolved it to an import of a
            // node module (`import { EventEmitter } from "events"`), else
            // the global object's built-in.
            let module = c
                .native_extends
                .as_ref()
                .filter(|(_, name)| name == n)
                .map_or("builtin", |(m, _)| m.as_str());
            self.m.tmpls[tm as usize].native_parent = Some((module.into(), n.to_string()));
        } else if c.extends_name.as_deref() == Some("Object") && c.extends_expr.is_none() {
            // `extends Object`: the ordinary chain.
        } else if c.extends_expr.is_some()
            || (c.extends_name.is_some() && c.native_extends.is_none())
        {
            // The parent is the value of the `extends` expression (§17.2,
            // DECISIONS 46): the evaluated parent of the class expression
            // or the binding `extends_name` names feeds it
            // (`feed_parent_values`); the proto nodes read it.
            let pv = self
                .m
                .node_named("parentval", || format!("parentval({})", c.name));
            let pa = self.m.atom("prototype");
            let pp = self.load(pv, Key::Named(pa));
            self.m.tmpls[tm as usize].parent_value = Some((pv, pp));
            if let Some(identity) = binding.and_then(|n| self.realm_parent_named(mi, c, n)) {
                self.m.realm_parent.insert(tm, identity);
            }
            self.parent_values
                .push((mi, tm, binding.map(str::to_string)));
        }
    }

    /// The realm constructor heritage binding `n` statically names: the node
    /// module export HIR resolved it to (`import { Readable } from
    /// "stream"`), else the global object's (`extends EventTarget`), when
    /// the realm declares what `super(...)` into it does and its
    /// `prototype`. The name is resolved by static scope (ECMA-262 9.1.2.1
    /// GetIdentifierReference): only a name no module-level binding or
    /// import of module `mi` holds reaches the global binding (a lexical
    /// local takes HIR's `extends_expr` and names no binding here). Linked
    /// like a program parent named in `extends`: the evaluated value is
    /// checked after the solve (`settle_parent_values`).
    pub(super) fn realm_parent_named(
        &mut self,
        mi: u32,
        c: &Class,
        n: &str,
    ) -> Option<&'static str> {
        if self.m.unit_mode {
            return None;
        }
        let ns = match c.native_extends.as_ref().filter(|(_, name)| name == n) {
            Some((module, _)) => crate::builtins::node_module_ns(module)?,
            None if self.module_binds(mi as usize, n) => return None,
            None => crate::model::BuiltinNs::GlobalThis,
        };
        let identity = self.m.namespace_property(ns, n)?.native?;
        (crate::builtins::declared_super_construct(identity).is_some()
            && crate::builtins::realm_ctor_prototype(identity).is_some())
        .then_some(identity)
    }

    /// Does a binding of module `mi` (a top-level declaration, function,
    /// class, global or a value import) hold name `n`, so that `n` does not
    /// reach the global object there?
    pub(super) fn module_binds(&self, mi: usize, n: &str) -> bool {
        use perry_hir::ImportSpecifier as S;
        self.init_of(mi)
            .iter()
            .any(|s| matches!(s, Stmt::Let { name, .. } if name == n))
            || self.functions_of(mi).iter().any(|f| f.name == n)
            || self
                .classes_of(mi)
                .iter()
                .any(|c| c.name == n || c.aliases.iter().any(|a| a == n))
            || self.globals_of(mi).iter().any(|g| g.name == n)
            || self.imports_of(mi).iter().any(|imp| {
                !imp.type_only
                    && imp.specifiers.iter().any(|sp| match sp {
                        S::Named { local, .. } | S::Default { local } | S::Namespace { local } => {
                            local == n
                        }
                    })
            })
    }

    /// DECISIONS 95/96: per unit, a class and the evaluation of its parent
    /// may be cut apart (`RegisterClassParentDynamic` in a CommonJS factory,
    /// or a class expression whose template another unit holds). The
    /// evaluated parent `v` is then cell `parent:<module>:<class>`, which the
    /// class's unit reads (`feed_parent_values`). False: this unit holds the
    /// class and `feed_parent` takes `v`.
    pub(crate) fn parent_to_cell(
        &mut self,
        mi: u32,
        class_name: &str,
        tm: Option<TmplId>,
        v: NodeId,
    ) -> bool {
        if self.unit_in.is_none() || tm.is_some_and(|tm| !self.stand_in_cc.contains_key(&tm)) {
            return false;
        }
        let key = format!(
            "parent:{}:{class_name}",
            self.mods[mi as usize].path_short()
        );
        let n = self.m.node_named("cell", || format!("cell({key})"));
        self.m.edge(v, n);
        self.cells.push((key, n));
        true
    }

    /// Class `tm`'s parent is the evaluated value `v` (§17.2). A class with
    /// no parent value (its `extends` resolved statically, or none) cannot
    /// take one: its instances escape and `v` is sunk, as before.
    pub(crate) fn feed_parent(&mut self, v: NodeId, tm: Option<TmplId>, why: &str) {
        let native = tm.and_then(|tm| crate::builtins::native_parent_value(&mut self.m, tm));
        match tm.and_then(|tm| Some((tm, self.m.tmpls[tm as usize].parent_value?))) {
            Some((tm, (pv, _))) => {
                self.m.edge(v, pv);
                self.parent_fed.insert(tm);
            }
            // The class is linked to its parent by name; the evaluated
            // `extends` value is that parent unless the binding changed.
            // The value is checked after the solve (`settle_parent_values`),
            // not given to unknown code (§17.4, DECISIONS 48).
            //
            // Rule REBOUND: until the check, the solve still runs what
            // ClassDefinitionEvaluation does with `v` (ECMA-262 15.7.14
            // steps 5-8): the class object's [[Prototype]] is `v` and its
            // `prototype` object's is `v.prototype`. A heritage binding the
            // program rebound (`P = class extends P0 {}; class K extends P
            // {}`) then reaches `super()` and the inherited members through
            // every class the binding holds, not only the linked one. With
            // the binding unchanged `v` is the linked class, which the
            // static link already put there: nothing new.
            None if tm.is_some_and(|tm| self.m.tmpls[tm as usize].parent.is_some()) => {
                let tm = tm.unwrap();
                let chk = self.m.node_l("parent-check");
                self.m.edge(v, chk);
                self.m.parent_checks.push((tm, chk));
                let c = self.m.tok(TokKind::ClassObj(tm));
                let cp = self.m.proto_node(c);
                self.m.edge(v, cp);
                let pa = self.m.atom("prototype");
                let vp = self.load(v, Key::Named(pa));
                let p = self.m.tok(TokKind::Proto(tm));
                let pp = self.m.proto_node(p);
                self.m.edge(vp, pp);
            }
            // A class linked by name to a built-in parent (`extends Error`):
            // `super()` runs the evaluated `extends` value with `this` = the
            // instance. The native summary (`native_parent_ctor`) is that run
            // only when the value is the constructor the global object
            // declares under the name; whether it is depends on what the
            // solve finds (a program or an unseen module may write the
            // global, rule G), and anything else runs before the solve ends,
            // so the value is checked during the solve (`Cons::NativeParent`).
            None if native.is_some() => {
                let tm = tm.unwrap();
                // The evaluated value is a built-in constructor, no class:
                // no static construction through a parent is published
                // (`super_unrelinked`); `super()` follows the live edge,
                // which is where the native run happens.
                self.m.parent_unsettled.insert(tm);
                let chk = self.m.node_l("native-parent-check");
                self.m.edge(v, chk);
                // The class object's [[Prototype]] is the evaluated `extends`
                // value (ClassDefinitionEvaluation), as for any parent value:
                // a static read or call on the class (`X.g()`) reaches what
                // the program stored on that constructor.
                let c = self.m.tok(TokKind::ClassObj(tm));
                let cp = self.m.proto_node(c);
                self.m.edge(v, cp);
                let reason = self.m.reason(why);
                self.m.cons(
                    chk,
                    Cons::NativeParent {
                        tm,
                        expected: native.unwrap(),
                        reason,
                    },
                );
            }
            None => {
                self.to_sink(v, why);
                if let Some(tm) = tm {
                    let inst = self.m.tok(TokKind::Obj(tm, NO_CTX));
                    let r = self.m.reason(why);
                    self.m.escape(inst, r);
                    self.m.mark_hard(inst, Hard::E11ReflectConstruct, r);
                }
            }
        }
    }

    /// After the bodies: a parent value no evaluated parent fed takes the
    /// binding `extends_name` names; with none, the parent is unknown code
    /// (⊤ runs the unknown constructor: E11 as before).
    pub(crate) fn feed_parent_values(&mut self) {
        for (mi, tm, name) in std::mem::take(&mut self.parent_values) {
            if self.parent_fed.contains(&tm) {
                continue;
            }
            let (pv, _) = self.m.tmpls[tm as usize].parent_value.unwrap();
            let bound = name.as_deref().and_then(|n| {
                self.import_value(mi, n)
                    .or_else(|| self.mods[mi as usize].scope.get(n).copied())
            });
            let cname = match &self.m.tmpls[tm as usize].kind {
                TmplKind::Class { name, .. } => Some(name.clone()),
                _ => None,
            };
            match bound {
                Some(b) => self.m.edge(b, pv),
                // DECISIONS 95: per unit, another unit may evaluate the
                // parent (`RegisterClassParentDynamic` in the CommonJS
                // factory): what it evaluates is cell `parent:<module>:<class>`.
                None if self.unit_in.is_some() && cname.is_some() => {
                    let key = format!(
                        "parent:{}:{}",
                        self.mods[mi as usize].path_short(),
                        cname.unwrap()
                    );
                    self.seed_cell(&key, pv);
                }
                // The class is defined only where its definition runs, and
                // that definition evaluates the heritage there
                // (`RegisterClassParentDynamic`, a class expression's
                // evaluated parent): a definition in a body not walked yet
                // (an inactive CommonJS factory, DECISIONS 225) feeds the
                // parent value when its body activates, and one that never
                // runs defines no class. Nothing is unknown here.
                None if self.parent_evaluated_in_body(mi, tm) => {}
                None => {
                    let r = self
                        .m
                        .reason("E11 class with a dynamic/unresolved `extends`");
                    let what = format!(
                        "{}:{}",
                        self.mods[mi as usize].path_short(),
                        cname.as_deref().unwrap_or("<anonymous class>")
                    );
                    self.m.add_top(pv, move |_| {
                        format!("unresolved `extends` of {what} (heritage {name:?})")
                    });
                    let inst = self.m.tok(TokKind::Obj(tm, NO_CTX));
                    self.m.escape(inst, r);
                    self.m.mark_hard(inst, Hard::E11ReflectConstruct, r);
                }
            }
        }
    }

    /// Does module `mi` evaluate the heritage of class `tm` at its
    /// definition (`RegisterClassParentDynamic`, or a class expression with
    /// an evaluated parent) in some body, so that the walk of that body
    /// feeds the parent value (`feed_parent`)?
    pub(super) fn parent_evaluated_in_body(&mut self, mi: u32, tm: TmplId) -> bool {
        let mut names: Vec<String> = Vec::new();
        let module = self.modules[mi as usize].1;
        perry_hir::tdz_check::for_each_module_expr(module, &mut |e| match e {
            perry_hir::Expr::RegisterClassParentDynamic { class_name, .. } => {
                names.push(class_name.clone())
            }
            perry_hir::Expr::ClassExprFresh {
                template,
                evaluated_parent: Some(_),
                ..
            } => names.push(template.clone()),
            _ => {}
        });
        names.sort_unstable();
        names.dedup();
        names
            .into_iter()
            .any(|n| self.resolve_class_name(mi, &n) == Some(tm))
    }

    /// The key accessor `name` of class `c` is held under: a private one
    /// (`get #x()`) under the dispatch key its guarded access reads
    /// (`Expr::PrivateGuard` keeps the `perry_hir::private_names` key), named
    /// by the class it was specialized from, as its fields are.
    pub(super) fn accessor_atom(&mut self, mi: u32, c: &Class, name: &str) -> Atom {
        if !name.starts_with('#') {
            return self.m.atom(name);
        }
        let k = perry_hir::private_names::private_member_key(self.private_class_id(mi, c), name);
        self.m.atom(&k)
    }

    /// The class whose private elements class `c` of module `mi` carries:
    /// the one it was specialized from (codegen `element_class_id_in`).
    pub(super) fn private_class_id(&self, mi: u32, c: &Class) -> u32 {
        let module = self.modules[mi as usize].1;
        let mut cur = c;
        for _ in 0..module.classes.len() {
            match cur
                .specialized_from
                .as_deref()
                .and_then(|o| module.classes.iter().find(|k| k.name == o))
            {
                Some(o) => cur = o,
                None => break,
            }
        }
        cur.id
    }

    /// The storage key of private field `name` (`#x`) declared by class `c`
    /// of module `mi`: the class its private elements belong to, the one it
    /// was specialized from (codegen `element_class_id_in`), names it.
    pub(crate) fn private_field_key(&self, mi: u32, c: &Class, name: &str) -> String {
        perry_hir::private_names::private_value_key(self.private_class_id(mi, c), name)
    }

    /// The key of static field `field_name` of class `class_name`: a `#x`
    /// is the class's private static (codegen `static_field_meta`).
    pub(crate) fn static_field_atom(
        &mut self,
        mi: u32,
        class_name: &str,
        field_name: &str,
    ) -> Atom {
        if field_name.starts_with('#') {
            let module = self.modules[mi as usize].1;
            if let Some(c) = module.classes.iter().find(|c| c.name == class_name) {
                let key = self.private_field_key(mi, c, field_name);
                return self.m.private_atom(&key);
            }
        }
        self.m.atom(field_name)
    }

    /// A class name visible in module `mi`: its own classes, then an import
    /// binding that resolves to one class declaration nothing assigns (rule
    /// R-IMPORT-PARENT, `gen/heritage.rs`).
    pub(crate) fn resolve_class_name(&mut self, mi: u32, name: &str) -> Option<TmplId> {
        if let Some(&tm) = self.mods[mi as usize].classes.get(name) {
            return Some(tm);
        }
        if self.m.unit_mode || self.unit_in.is_some() {
            // A unit sees another unit's export as its contract stand-in:
            // the class is the one token that binding holds.
            let imp = self.import_value(mi, name)?;
            return self.static_class_of_node(imp);
        }
        self.binding_class(mi, name)
    }

    pub(super) fn static_class_of_node(&self, n: NodeId) -> Option<TmplId> {
        let toks = self.m.nodes[n as usize].pts.to_sorted();
        let mut found = None;
        for t in toks {
            if let TokKind::ClassObj(tm) = self.m.toks[t as usize] {
                if found.is_some() {
                    return None;
                }
                found = Some(tm);
            }
        }
        found
    }

    /// What a local's cell holds before its declaration runs: the TDZ seed
    /// (`Stmt::PreallocateTdzBoxes`) writes `undefined` here, not into the
    /// local. The seed is not a value of the binding: a program read that
    /// finds it throws a ReferenceError (`js_box_get_bits`), so only
    /// initialized values flow out of a read. Only the compiler's own
    /// capture snapshots read a cell in its dead zone without throwing
    /// (`js_tdz_suppress_begin`): they take `undefined` (`snapshot_read`).
    pub(crate) fn dead_zone(&mut self, mi: u32, id: u32) -> NodeId {
        if let Some(&n) = self.mods[mi as usize].dead_zones.get(&id) {
            return n;
        }
        let n = self
            .m
            .node_named("dead zone", || format!("dead_zone({mi},{id})"));
        self.mods[mi as usize].dead_zones.insert(id, n);
        n
    }

    /// A class capture snapshot's read of `e` (codegen brackets it in a
    /// TDZ-suppression window): what the read sees, and when `e` reads a
    /// local, the `undefined` its cell holds in the dead zone.
    pub(crate) fn snapshot_read(&mut self, fx: &Fx, e: &perry_hir::Expr) -> NodeId {
        // Rule R-OWNER-CV: an owner read after its store is initialized.
        if let Some(n) = self.owner_post_store_read(fx, e) {
            return n;
        }
        let v = self.expr(fx, e);
        let perry_hir::Expr::LocalGet(id) = e else {
            return v;
        };
        let z = self.dead_zone(fx.module, *id);
        let out = self.tmp("capture snapshot");
        self.m.edge(v, out);
        self.m.edge(z, out);
        out
    }
}
