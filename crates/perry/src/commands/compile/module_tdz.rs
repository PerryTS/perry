//! R-TDZ-DONE: the dead zone of module-level `let`/`const` across the
//! program (`perry_hir::lower::module_tdz::apply_outside_cycles`).
//!
//! Lowering sees one module and keeps the checks an importer running first
//! would need. An importer can run while a module's body runs only when the
//! module loads, directly or through others, a module that loads it back: a
//! strongly connected component of the program's load graph. Every edge that
//! can evaluate another module counts here (static imports, re-exports,
//! `import defer`, a deferred `require`, dynamic `import()`), so a module
//! outside every component sees no other module's code before its body ends.
//! A module with an edge this compile does not see the other end of (an
//! interpreted or unresolved target) keeps what lowering gave it.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use perry_hir::lower::module_tdz;
use perry_hir::{Export, Module, ModuleKind};

use super::CompilationContext;

pub(super) fn apply(ctx: &mut CompilationContext) {
    let edges: HashMap<PathBuf, Option<Vec<PathBuf>>> = ctx
        .native_modules
        .keys()
        .map(|path| (path.clone(), load_edges(ctx, path)))
        .collect();
    relax(&mut ctx.native_modules, &edges);
}

/// `edges`: each module's load edges, `None` when some lead outside what
/// this compile sees.
fn relax(modules: &mut BTreeMap<PathBuf, Module>, edges: &HashMap<PathBuf, Option<Vec<PathBuf>>>) {
    let paths: Vec<PathBuf> = modules.keys().cloned().collect();
    let known: HashMap<PathBuf, Vec<PathBuf>> = edges
        .iter()
        .filter_map(|(path, targets)| Some((path.clone(), targets.clone()?)))
        .collect();
    // A module whose edges are unknown may lead anywhere, back to any module
    // that reaches it: neither it nor any module that reaches it is relaxed.
    let unknown: Vec<PathBuf> = paths
        .iter()
        .filter(|path| !known.contains_key(*path))
        .cloned()
        .collect();
    let reaches_unknown = reaches(&paths, &known, &unknown);
    let component = super::class_tdz::components(&paths, &known);
    let mut sizes: HashMap<usize, usize> = HashMap::new();
    for c in component.values() {
        *sizes.entry(*c).or_default() += 1;
    }
    for path in &paths {
        let cyclic = reaches_unknown.get(path).copied().unwrap_or(true)
            || component.get(path).is_some_and(|c| sizes[c] > 1)
            || known
                .get(path)
                .is_some_and(|targets| targets.contains(path));
        if cyclic {
            continue;
        }
        if let Some(module) = modules.get_mut(path) {
            module_tdz::apply_outside_cycles(module);
        }
    }
}

/// Every module `path` can evaluate, or `None` when one of its edges leads
/// outside the compiled modules (that module's own edges are unknown).
fn load_edges(ctx: &CompilationContext, path: &PathBuf) -> Option<Vec<PathBuf>> {
    let module = ctx.native_modules.get(path)?;
    let mut targets = Vec::new();
    for import in &module.imports {
        if import.type_only || import.runtime_erased || import.is_native {
            continue;
        }
        let target = PathBuf::from(import.resolved_path.as_ref()?);
        if import.module_kind != ModuleKind::NativeCompiled
            || !ctx.native_modules.contains_key(&target)
        {
            return None;
        }
        targets.push(target);
    }
    for export in &module.exports {
        let (Export::ReExport { source, .. }
        | Export::ExportAll { source }
        | Export::NamespaceReExport { source, .. }) = export
        else {
            continue;
        };
        let (target, _) = super::resolve::resolve_import_with_context(source, path, ctx)?;
        if !ctx.native_modules.contains_key(&target) {
            return None;
        }
        targets.push(target);
    }
    Some(targets)
}

/// Whether each module reaches one of `unknown` (itself included) along
/// `edges`; a module with no entry is unknown itself.
fn reaches(
    paths: &[PathBuf],
    edges: &HashMap<PathBuf, Vec<PathBuf>>,
    unknown: &[PathBuf],
) -> HashMap<PathBuf, bool> {
    // Reverse search from the unknown modules: every module with a path to
    // one of them.
    let mut importers: HashMap<&PathBuf, Vec<&PathBuf>> = HashMap::new();
    for (from, targets) in edges {
        for to in targets {
            importers.entry(to).or_default().push(from);
        }
    }
    let mut out: HashMap<PathBuf, bool> = paths.iter().map(|p| (p.clone(), false)).collect();
    let mut work: Vec<&PathBuf> = unknown.iter().collect();
    while let Some(node) = work.pop() {
        if out.insert(node.clone(), true) == Some(true) {
            continue;
        }
        if let Some(from) = importers.get(node) {
            work.extend(from.iter().copied());
        }
    }
    out
}

#[cfg(test)]
#[path = "module_tdz_tests.rs"]
mod tests;
