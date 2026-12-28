use super::*;

impl<'a> Gen<'a> {
    fn imported_value(&mut self, imp: &Import, name: &str) -> NodeId {
        if imp.resolved_path.is_none() {
            if let Some(ns) = self.builtin_module_value(&imp.source) {
                let key = self.m.atom(name);
                return self.load(ns, Key::Named(key));
            }
        }
        self.m.top_val(&format!(
            "import from native/unresolved module {}",
            imp.source
        ))
    }

    pub(super) fn unresolved_import(&mut self, imp: &Import) -> bool {
        imp.resolved_path.is_none()
            && !imp.is_native
            && imp.module_kind != perry_hir::ModuleKind::Interpreted
            && !crate::builtins::is_builtin_module(&imp.source)
            && crate::builtins::builtin_module_tok(&mut self.m, &imp.source).is_none()
    }

    /// What an unresolved import binds: the primitive `true`, the sentinel
    /// codegen lowers the binding to (`ExternFuncRef` of no module ->
    /// `TAG_TRUE`) for a named, default and namespace import alike.
    pub(super) fn unresolved_import_value(&mut self, local: &str) -> NodeId {
        let n = self
            .m
            .node_named("import", || format!("unresolved-import({local})"));
        self.m.add_prim(n, prim::TRUE);
        n
    }

    pub(crate) fn import_value(&mut self, mi: u32, name: &str) -> Option<NodeId> {
        if let Some((imp, export)) = self.unnamed_imports.remove(&(mi, name.to_string())) {
            let p = imp.resolved_path.as_deref();
            let n = self.at_module_scope(|g| match &export {
                e if p.is_some_and(|p| g.path_index.contains_key(p)) => {
                    // With a manifest signature the extern is its own
                    // function value (R-EXT-CALLEE); without one it stays
                    // unknown code, as at a direct read (`gen_call.rs`).
                    let target = g.path_index[p.unwrap()] as u32;
                    match g
                        .native_import(imp, target, e)
                        .filter(|s| s.handed)
                        .map(|s| s.symbol.clone())
                    {
                        Some(symbol) => g.native_fn_value(mi, &symbol),
                        None => {
                            g.m.foreign_fn_value = true;
                            g.m.top_val(&format!("native-library export {e}"))
                        }
                    }
                }
                _ if g.unresolved_import(imp) => g.unresolved_import_value(name),
                e => g.imported_value(imp, e),
            });
            self.mods[mi as usize].imports.insert(name.to_string(), n);
        }
        self.mods[mi as usize].imports.get(name).copied()
    }

    /// Whether `name` is an import binding of module `mi`.
    pub(crate) fn is_import(&self, mi: u32, name: &str) -> bool {
        self.mods[mi as usize].imports.contains_key(name)
            || self.unnamed_imports.contains_key(&(mi, name.to_string()))
    }

    /// `f` run where the import bindings are made: at module scope, so the
    /// values it makes belong to no function of the unit.
    pub(super) fn at_module_scope<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.m.cur_fn, NO_FN);
        let r = f(self);
        self.m.cur_fn = outer;
        r
    }
}
