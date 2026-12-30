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
//!
//! The walk already asks for each module it finishes ([`is_outside_cycles`]):
//! a check of a module's binding keeps the inliner from copying the function
//! into an importer. What the walk cannot tell yet is settled by [`apply`],
//! on the whole graph.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use perry_hir::lower::module_tdz;
use perry_hir::{Export, Module, ModuleKind};

use super::CompilationContext;
use super::module_pool::ModulePool;

pub(super) fn apply(ctx: &mut CompilationContext) {
    let edges: HashMap<PathBuf, Option<Vec<PathBuf>>> = ctx
        .module_pool
        .read(&ctx.native_modules, |path, module| {
            let targets = load_edges(ctx, path, module)
                .filter(|targets| targets.iter().all(|t| ctx.native_modules.contains_key(t)));
            (path.to_path_buf(), targets)
        })
        .into_iter()
        .collect();
    relax(&ctx.module_pool, &mut ctx.native_modules, &edges);
}

/// Whether a module that is about to finish, with these load edges, is
/// outside every cycle: every module it loads, directly or through others, is
/// finished. In a cycle one of them loads this module, which is not.
pub(super) fn is_outside_cycles(ctx: &CompilationContext, edges: &Option<Vec<PathBuf>>) -> bool {
    let Some(mut work) = edges.clone() else {
        return false;
    };
    let mut seen = HashSet::new();
    while let Some(path) = work.pop() {
        if seen.contains(&path) {
            continue;
        }
        let finished = ctx.native_modules.get(&path);
        let Some(targets) = finished.and_then(|module| load_edges(ctx, &path, module)) else {
            return false;
        };
        work.extend(targets);
        seen.insert(path);
    }
    true
}

/// `edges`: each module's load edges, `None` when some lead outside what
/// this compile sees.
fn relax(
    pool: &ModulePool,
    modules: &mut perry_hir::ModuleMap,
    edges: &HashMap<PathBuf, Option<Vec<PathBuf>>>,
) {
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
    pool.edit(modules, |path, module| {
        let cyclic = reaches_unknown.get(path).copied().unwrap_or(true)
            || component.get(path).is_some_and(|c| sizes[c] > 1)
            || known
                .get(path)
                .is_some_and(|targets| targets.iter().any(|target| target == path));
        if !cyclic {
            module_tdz::apply_outside_cycles(module);
        }
    });
}

/// Every module that `module`, at `path`, can evaluate, or `None` when one of
/// its edges leads to no module this compile could see.
pub(super) fn load_edges(
    ctx: &CompilationContext,
    path: &Path,
    module: &Module,
) -> Option<Vec<PathBuf>> {
    let mut targets = Vec::new();
    for import in &module.imports {
        if import.type_only || import.runtime_erased || import.is_native {
            continue;
        }
        if import.module_kind != ModuleKind::NativeCompiled {
            return None;
        }
        targets.push(PathBuf::from(import.resolved_path.as_ref()?));
    }
    for export in &module.exports {
        let (Export::ReExport { source, .. }
        | Export::ExportAll { source }
        | Export::NamespaceReExport { source, .. }) = export
        else {
            continue;
        };
        let (target, _) = super::resolve::resolve_import_with_context(source, path, ctx)?;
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
