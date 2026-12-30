//! Rule R-NS-VAR-EARLY: an export read before its module's body has run.
//!
//! ECMA-262 16.2.1.5.3 InnerModuleEvaluation: the modules of one strongly
//! connected component of the module graph evaluate one after the other, so
//! an importer in the component can run (and read an export) before the
//! exporting module's body. A binding not yet initialized reads as follows:
//! a `var` holds `undefined` from module instantiation (16.2.1.6.4
//! InitializeEnvironment), a `let` / `const` / `class` throws (9.1.1.1.1
//! GetBindingValue, TDZ) and a function declaration is already its function.
//! perry's runtime also gives `undefined` for the synthetic binding of an
//! ESM `export default <expr>` (node throws: it is lexical there), so that
//! binding counts as a `var`. A module lowered from CommonJS exports
//! properties of its record, which exists before its body runs: no binding
//! of it reads `undefined` this way (what its record lacks is the record's
//! own absent key).

use super::*;

impl<'a> Gen<'a> {
    /// Per module: whether R-NS-VAR-EARLY applies to its exports, i.e. it is
    /// an ES module (not lowered from CommonJS) on a cycle of the module
    /// graph. Edges: every import that is not type-only or erased (static,
    /// `import()`, `import defer`, a compiled `require`) and every
    /// re-export, `export *` and `export * as` source. An edge to an
    /// interpreted module outside the program may lead back to any module:
    /// it goes to one extra node that reaches every module. A builtin, a
    /// compiled module the program dropped, and a specifier that resolves to
    /// nothing (loading it throws `MODULE_NOT_FOUND`) import none of the
    /// program's modules: no edge. The compile driver's import graph
    /// (`import_cycles.rs`, `Target`) draws the same edges.
    pub(super) fn exports_may_run_early(&self) -> Vec<bool> {
        (self.modules_on_cycle().into_iter().zip(&self.modules))
            .map(|(on_cycle, (_, module))| on_cycle && !module.is_commonjs_wrap())
            .collect()
    }

    /// Per module: whether it lies on a cycle of the module graph (edges as in
    /// `exports_may_run_early`).
    pub(in crate::r#gen) fn modules_on_cycle(&self) -> Vec<bool> {
        let n = self.modules.len();
        let unknown = n;
        let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n + 1];
        succ[unknown] = (0..n).collect();
        for (mi, (path, module)) in self.modules.iter().enumerate() {
            for i in self.imports_of(mi) {
                if i.type_only || i.runtime_erased {
                    continue;
                }
                let to = match &i.resolved_path {
                    Some(p) => match self.path_index.get(p.as_str()) {
                        Some(&t) => Some(t as usize),
                        None => {
                            (i.module_kind == perry_hir::ModuleKind::Interpreted).then_some(unknown)
                        }
                    },
                    None => None,
                };
                succ[mi].extend(to);
            }
            for e in self.exports_of(mi) {
                let source = match e {
                    Export::ReExport { source, .. }
                    | Export::ExportAll { source }
                    | Export::NamespaceReExport { source, .. } => source,
                    Export::Named { .. } => continue,
                };
                // `export_sources` holds a source that resolves to a program
                // module or to an interpreted module outside the program.
                match self.resolve_source(mi as u32, module, source) {
                    Some(t) => succ[mi].push(t as usize),
                    None if self
                        .export_sources
                        .get(*path)
                        .is_some_and(|m| m.contains_key(source)) =>
                    {
                        succ[mi].push(unknown)
                    }
                    None => {}
                }
            }
        }
        let mut out = on_cycle(&succ);
        out.truncate(n);
        out
    }

    /// R-NS-VAR-EARLY: the export node `en` of module `mi`'s binding
    /// `local` holds `undefined` when the module's exports may be read
    /// early (`exports_may_run_early`) and the binding is no lexical one: a
    /// module-level `Stmt::Let` (in any block of the module's own code) that
    /// is not a `let` / `const` (`Module::module_lexical_ids`). A function
    /// or class binding is no `Let`.
    pub(super) fn export_read_early(&mut self, early: &[bool], mi: u32, local: &str, en: NodeId) {
        if !early[mi as usize] || self.ns_var_early_sabotage {
            return;
        }
        let module = self.modules[mi as usize].1;
        fn var_binding(s: &perry_hir::Stmt, module: &Module, local: &str) -> bool {
            if let perry_hir::Stmt::Let {
                id, name, lexical, ..
            } = s
                && name == local
                && !lexical
                && !module.module_lexical_ids.contains(id)
            {
                return true;
            }
            let mut found = false;
            crate::r#gen::webs::for_child_stmts(s, &mut |c| found |= var_binding(c, module, local));
            found
        }
        if module.init.iter().any(|s| var_binding(s, module, local)) {
            self.m.add_prim(en, prim::UNDEF);
        }
    }
}

/// The nodes of `succ` that lie on a cycle: in a strongly connected
/// component of two or more nodes, or with an edge to themselves (Tarjan,
/// iterative).
fn on_cycle(succ: &[Vec<usize>]) -> Vec<bool> {
    const NONE: usize = usize::MAX;
    let n = succ.len();
    let (mut index, mut low) = (vec![NONE; n], vec![0usize; n]);
    let (mut on_stack, mut out) = (vec![false; n], vec![false; n]);
    let (mut stack, mut next) = (Vec::new(), 0usize);
    for root in 0..n {
        if index[root] != NONE {
            continue;
        }
        // (node, next successor position)
        let mut work = vec![(root, 0usize)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&(v, pos)) = work.last() {
            if let Some(&w) = succ[v].get(pos) {
                if let Some(top) = work.last_mut() {
                    top.1 += 1;
                }
                if w == v {
                    out[v] = true;
                }
                if index[w] == NONE {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let mut members = Vec::new();
                loop {
                    let w = stack.pop().expect("Tarjan stack holds the component");
                    on_stack[w] = false;
                    members.push(w);
                    if w == v {
                        break;
                    }
                }
                if members.len() > 1 {
                    for w in members {
                        out[w] = true;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::on_cycle;

    #[test]
    fn cycle_members_and_self_edges_only() {
        // 0 -> 1 -> 2 -> 1, 3 -> 3, 4 -> 0
        let succ = vec![vec![1], vec![2], vec![1], vec![3], vec![0]];
        assert_eq!(on_cycle(&succ), vec![false, true, true, true, false]);
    }

    #[test]
    fn unknown_node_reaching_every_module() {
        // 0 -> U (2); U -> 0, 1: 0 lies on a cycle through U, 1 does not.
        let succ = vec![vec![2], vec![], vec![0, 1]];
        assert_eq!(on_cycle(&succ), vec![true, false, true]);
    }
}
