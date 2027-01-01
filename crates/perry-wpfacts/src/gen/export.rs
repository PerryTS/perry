//! Cross-module export links.

use super::*;

mod early;

impl<'a> Gen<'a> {
    // --------------------------------------------------------- export side

    /// The node holding module `mi`'s export `name` (created on demand).
    pub(crate) fn export_node(&mut self, mi: u32, name: Atom) -> NodeId {
        if let Some(&n) = self.exports.get(&(mi, name)) {
            return n;
        }
        let n = self
            .m
            .node_named("export", || format!("export({mi},{name})"));
        self.exports.insert((mi, name), n);
        n
    }

    /// Whether `import x from` program module `t` binds its namespace: the
    /// compiler's own test (`perry_hir::default_import_binds_namespace`), on
    /// the modules it compiles (a unit's view included: the import's binding
    /// is the whole module's).
    pub(crate) fn default_binds_namespace(&self, t: u32) -> bool {
        !self.default_ns_sabotage
            && perry_hir::default_import_binds_namespace(
                &t,
                &|&mi| Some(self.modules[mi as usize].1),
                &|&mi, source| self.resolve_source(mi, self.modules[mi as usize].1, source),
            )
    }

    /// Connect every module's export declarations to their export nodes.
    pub fn link_exports(&mut self) {
        let modules = self.modules.clone();
        // The names each module exports itself: they shadow every `export *`
        // (ECMAScript ResolveExport, §16.2.1.6.3; DECISIONS 215).
        let mut own: crate::pts::FxHashSet<(u32, Atom)> = Default::default();
        for mi in 0..modules.len() {
            let mut names: Vec<&str> = Vec::new();
            for e in self.exports_of(mi) {
                match e {
                    // An erased type export binds nothing and shadows nothing.
                    Export::Named { local, .. }
                        if modules[mi].1.is_type_only_export_binding(local) => {}
                    Export::Named { exported, .. } | Export::ReExport { exported, .. } => {
                        names.push(exported)
                    }
                    Export::NamespaceReExport { name, .. } => names.push(name),
                    Export::ExportAll { .. } => {}
                }
            }
            names.extend(
                self.exported_functions_of(mi)
                    .iter()
                    .map(|(n, _)| n.as_str()),
            );
            // Rule R-NS-DEFAULT-NAME: a declaration's own name is a key
            // of the namespace only when the module exports it under that
            // name (ECMA-262 16.2.1.7.1 ParseModule: `export default class
            // C` has ExportName "default" and LocalName "C"; 16.2.1.6.2
            // GetExportedNames; 10.4.6). A declaration the export list
            // names under other names only (`export default C`,
            // `export { C as D }`) gives those names alone.
            let renamed_only = |name: &str| {
                !self.m.ns_default_name_sabotage
                    && !names.contains(&name)
                    && self.exports_of(mi).iter().any(
                        |e| matches!(e, Export::Named { local, exported } if local == name && exported != name),
                    )
            };
            let mut declared: Vec<&str> = Vec::new();
            for f in self.functions_of(mi) {
                if f.is_exported && !renamed_only(&f.name) {
                    declared.push(&f.name);
                }
            }
            for c in self.classes_of(mi) {
                if c.is_exported && !renamed_only(&c.name) {
                    declared.push(&c.name);
                }
            }
            names.extend(declared);
            names.extend(self.exported_objects_of(mi).iter().map(|n| n.as_str()));
            let ns = self.mods[mi].ns_tok;
            for n in names {
                let a = self.m.atom(n);
                own.insert((mi as u32, a));
                if !self.ns_hides(mi, n) {
                    self.m.ns_own.insert((ns, a));
                }
            }
        }
        let early = self.exports_may_run_early();
        for (mi, (_, module)) in modules.iter().enumerate() {
            let mi = mi as u32;
            let ns = self.mods[mi as usize].ns_tok;
            for e in self.exports_of(mi as usize) {
                match e {
                    // `export type T` / `export interface I` is no runtime
                    // export: no value, no namespace key.
                    Export::Named { local, .. } if module.is_type_only_export_binding(local) => {}
                    Export::Named { local, exported } => {
                        let a = self.m.atom(exported);
                        let en = self.export_node(mi, a);
                        let src = self.scope_value(mi, local);
                        self.m.edge(src, en);
                        self.export_read_early(&early, mi, local, en);
                        if !self.ns_hides(mi as usize, exported) {
                            let f = self.m.field(ns, a);
                            self.m.edge(en, f);
                        }
                    }
                    Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        let a = self.m.atom(exported);
                        let en = self.export_node(mi, a);
                        match self.resolve_source(mi, module, source) {
                            Some(t) => {
                                let b = self.m.atom(imported);
                                let src = self.export_node(t, b);
                                self.m.edge(src, en);
                            }
                            None => self
                                .m
                                .add_top(en, |_| format!("unresolved re-export source {source}")),
                        }
                        let f = self.m.field(ns, a);
                        self.m.edge(en, f);
                    }
                    // Every export of `t` is visible through `mi` under its
                    // own name (DECISIONS 215).
                    Export::ExportAll { source } => match self.resolve_source(mi, module, source) {
                        Some(t) => {
                            let tns = self.mods[t as usize].ns_tok;
                            self.m.export_star(ns, tns);
                        }
                        None => self.m.export_star(ns, TOP),
                    },
                    Export::NamespaceReExport { source, name } => {
                        let a = self.m.atom(name);
                        let en = self.export_node(mi, a);
                        match self.resolve_source(mi, module, source) {
                            Some(t) => {
                                let tns = self.mods[t as usize].ns_tok;
                                self.m.add_tok(en, tns);
                            }
                            None => self
                                .m
                                .add_top(en, |_| format!("unresolved re-export source {source}")),
                        }
                        let f = self.m.field(ns, a);
                        self.m.edge(en, f);
                    }
                }
            }
            // The namespace of a wrapped CommonJS module (its `_cjs` binding)
            // or of a JSON module also holds the evaluated `module.exports`
            // under that name, the value of `default` (the driver's namespace
            // entries, `run_pipeline/dynamic_imports/namespaces.rs`). Its key
            // is not the module's own export, so a read may still be absent.
            let me = self.m.atom("module.exports");
            if !own.contains(&(mi, me))
                && (self.mods[mi as usize].path.ends_with(".json")
                    || module
                        .init
                        .iter()
                        .any(|s| matches!(s, perry_hir::Stmt::Let { name, .. } if name == "_cjs")))
            {
                let da = self.m.atom("default");
                let en = self.export_node(mi, da);
                let f = self.m.field(ns, me);
                self.m.edge(en, f);
            }
            for (name, fid) in self.exported_functions_of(mi as usize) {
                if let Some(&fx) = self.mods[mi as usize].funcs.get(fid) {
                    let a = self.m.atom(name);
                    let en = self.export_node(mi, a);
                    let t = self.m.funcs[fx as usize].token;
                    self.m.add_tok(en, t);
                    let f = self.m.field(ns, a);
                    self.m.edge(en, f);
                }
            }
            for f in self.functions_of(mi as usize) {
                if f.is_exported {
                    let a = self.m.atom(&f.name);
                    let en = self.export_node(mi, a);
                    let fx = self.mods[mi as usize].funcs[&f.id];
                    let t = self.m.funcs[fx as usize].token;
                    self.m.add_tok(en, t);
                    // Rule R-NS-DEFAULT-NAME: no namespace key, no value.
                    if own.contains(&(mi, a)) {
                        let fl = self.m.field(ns, a);
                        self.m.edge(en, fl);
                    }
                }
            }
            for c in self.classes_of(mi as usize) {
                if c.is_exported {
                    let a = self.m.atom(&c.name);
                    let en = self.export_node(mi, a);
                    let tm = self.mods[mi as usize].classes[&c.name];
                    let t = self.m.tok(TokKind::ClassObj(tm));
                    self.m.add_tok(en, t);
                    // Rule R-NS-DEFAULT-NAME: no namespace key, no value.
                    if own.contains(&(mi, a)) {
                        let fl = self.m.field(ns, a);
                        self.m.edge(en, fl);
                    }
                }
            }
            for name in self.exported_objects_of(mi as usize) {
                // The HIR lists both names of `export { local as name }`
                // (`perry-hir` `lower/module_decl.rs`): the export entry
                // above binds `name` to `local` (ES 16.2.1.6.3
                // ResolveExport), and `name` itself need not be a binding of
                // the module (a CJS snapshot `__cjsexp_fetch as fetch`).
                if self
                    .exports_of(mi as usize)
                    .iter()
                    .any(|e| matches!(e, Export::Named { exported, .. } if exported == name))
                {
                    continue;
                }
                let a = self.m.atom(name);
                let en = self.export_node(mi, a);
                let src = self.scope_value(mi, name);
                self.m.edge(src, en);
                self.export_read_early(&early, mi, name, en);
                if !self.ns_hides(mi as usize, name) {
                    let fl = self.m.field(ns, a);
                    self.m.edge(en, fl);
                }
            }
        }
        // An export a module never declares, asked for by an importer, reads
        // through `export *` chains: the namespace's key of that name (each
        // `export *` source's key of the name, DECISIONS 215). A name the
        // module declares itself is not read through them (`own`).
        let keys: Vec<(u32, Atom)> = self.exports.keys().copied().collect();
        for (mi, a) in keys {
            if own.contains(&(mi, a)) {
                continue;
            }
            let en = self.exports[&(mi, a)];
            // An ambient export used as a value is a foreign function.
            // Direct manifest calls consume their binding in native_call.
            if self.declared_native_export(mi, a) && !self.native_export_sabotage {
                // With a manifest signature the extern is its own function
                // value (R-EXT-CALLEE); without one it stays unknown code.
                let name = self.m.atoms[a as usize].to_string();
                let symbol = self
                    .m
                    .native_externs
                    .get(&(String::new(), name.clone()))
                    .filter(|s| s.handed)
                    .map(|s| s.symbol.clone());
                let v = match symbol {
                    Some(symbol) => self.native_fn_value(mi, &symbol),
                    None => {
                        self.m.foreign_fn_value = true;
                        self.m.top_val(&format!("native-library export {name}"))
                    }
                };
                self.m.edge(v, en);
                continue;
            }
            let ns = self.mods[mi as usize].ns_tok;
            let fl = self.m.field(ns, a);
            self.m.edge(fl, en);
        }
    }

    /// `a` names a body-less `declare function` of module `mi`
    /// (`Module::extern_funcs`, an FFI symbol) that no binding of the module
    /// shadows: what an import of `a` from `mi` binds.
    pub(crate) fn declared_native_export(&self, mi: u32, a: Atom) -> bool {
        let name = &self.m.atoms[a as usize];
        self.declares_extern(mi, name)
    }

    /// Module `mi` declares `name` as a body-less `declare function`
    /// (`Module::extern_funcs`) and binds it to nothing else.
    pub(crate) fn declares_extern(&self, mi: u32, name: &str) -> bool {
        !self.mods[mi as usize].scope.contains_key(name)
            && self.modules[mi as usize]
                .1
                .extern_funcs
                .iter()
                .any(|(n, _, _)| n == name)
    }

    /// The module an `export … from source` of module `mi` reads: the
    /// driver's resolution of the source, else an import of the same source.
    /// Unresolved, the export is ⊤ (a native or unknown module); a program
    /// module must never land there, or its namespace members are called
    /// through a ⊤ that never escaped them.
    pub(crate) fn resolve_source(&self, mi: u32, module: &Module, source: &str) -> Option<u32> {
        let path = self.modules[mi as usize].0;
        if let Some(p) = self.export_sources.get(path).and_then(|m| m.get(source)) {
            return self.path_index.get(p).copied();
        }
        let imp = module.imports.iter().find(|i| i.source == source)?;
        let p = imp.resolved_path.as_ref()?;
        self.path_index.get(p).copied()
    }

    /// Rule R-NS-RECORD: the record binding of a wrapped CommonJS module is an
    /// export only for the importer that names it. The namespace object has no
    /// such key (`run_pipeline/dynamic_imports/namespaces.rs`; ECMA-262
    /// 10.4.6), so what holds the namespace does not hold the record.
    fn ns_hides(&self, mi: usize, name: &str) -> bool {
        if self.m.ns_record_sabotage {
            return perry_hir::is_cjs_record_export(name);
        }
        !self.m.ns_record_off && self.modules[mi].1.is_cjs_record_export(name)
    }

    /// A module-scope name's value node.
    pub(crate) fn scope_value(&mut self, mi: u32, name: &str) -> NodeId {
        if let Some(&n) = self.mods[mi as usize].scope.get(name) {
            return n;
        }
        if let Some(n) = self.import_value(mi, name) {
            return n;
        }
        if self.m.explain {
            eprintln!(
                "perry: wpfacts explain: unresolved scope name {name} in {}",
                self.modules[mi as usize].0
            );
        }
        self.m.top_val(&format!("unresolved scope name {name}"))
    }
}
