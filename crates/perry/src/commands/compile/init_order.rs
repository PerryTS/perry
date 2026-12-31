//! Module-init reachability + topo-sort helpers extracted from
//! `run_with_parse_cache`.
//!
//! Two passes that decide the order in which Perry's compiled module
//! initializers run at program start:
//!
//! - `classify_eager_modules` (issue #753): fixed-point reachability from
//!   the entry. Modules reached through static-import or re-export edges
//!   init at program start (Eager); modules reached only through dynamic
//!   `import()` edges init lazily on first dispatch (Deferred).
//! - `topo_sort_non_entry_modules`: DFS topological sort by import
//!   dependencies, so a module that imports from another module runs
//!   after that other module's initializer. Cycles are broken at the
//!   back-edge.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::OutputFormat;

use super::CompilationContext;
use super::resolve::resolve_import_with_context;

/// Issue #753: reachability classification for eager vs deferred init.
/// Modules reachable from the entry through any static-import or
/// re-export edge init at program start (Eager). Modules reachable
/// ONLY through dynamic `import()` edges init lazily on first
/// dispatch (Deferred). Run a fixed-point pass starting from the
/// entry and propagating Eager across static / re-export edges; what
/// remains unmarked is Deferred. Re-export sources must propagate
/// because an Eager module's namespace populator reads the source's
/// getter at init time — if the source is Deferred, the getter
/// returns a zero-initialized global rather than the real binding.
pub(super) fn classify_eager_modules(ctx: &mut CompilationContext, entry_path: &Path) {
    let mut eager: HashSet<PathBuf> = HashSet::new();
    eager.insert(entry_path.to_path_buf());
    eager.extend(deferred_async_dependencies(ctx, entry_path));
    eager.extend(program_cjs_support(ctx));
    // Next.js wall 54 (part 2): the `.next/server/**` page/route/chunk modules
    // have no static importer (loaded by a runtime-computed path). They are left
    // Deferred — eager-initing turbopack chunks at startup runs React-SSR code
    // before the server is ready. Instead, the entry's module table names each
    // module's `__init` by path (`js_register_path_module_table`), so the first runtime
    // `require(absolutePath)` (turbopack `R.c()` / `require(getPagePath(...))`)
    // triggers init lazily and in dependency order.
    loop {
        let mut changed = false;
        let paths: Vec<PathBuf> = ctx.native_modules.keys().cloned().collect();
        for path in &paths {
            if !eager.contains(path) {
                continue;
            }
            let module = match ctx.native_modules.get(path) {
                Some(m) => m,
                None => continue,
            };
            let static_targets: Vec<PathBuf> = module
                .imports
                .iter()
                .filter(|i| {
                    !i.is_dynamic
                        && !i.is_deferred
                        && !i.type_only
                        && !i.runtime_erased
                        && !i.is_deferred_require
                })
                .filter_map(|i| i.resolved_path.as_ref().map(PathBuf::from))
                .collect();
            let reexport_sources: Vec<String> = module
                .exports
                .iter()
                .filter_map(|e| match e {
                    perry_hir::Export::ExportAll { source } => Some(source.clone()),
                    perry_hir::Export::ReExport { source, .. } => Some(source.clone()),
                    perry_hir::Export::NamespaceReExport { source, .. } => Some(source.clone()),
                    perry_hir::Export::Named { .. } => None,
                })
                .collect();
            for resolved_path in static_targets {
                if ctx.native_modules.contains_key(&resolved_path)
                    && !eager.contains(&resolved_path)
                {
                    eager.insert(resolved_path);
                    changed = true;
                }
            }
            for src in reexport_sources {
                if let Some((resolved_path, _)) = resolve_import_with_context(&src, path, ctx)
                    && ctx.native_modules.contains_key(&resolved_path)
                    && !eager.contains(&resolved_path)
                {
                    eager.insert(resolved_path);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    // OnDemand: what the eager modules reach through require edges (and
    // whatever those reach by any non-dynamic edge), minus the eager set. An
    // ESM import of a CommonJS module keeps it Eager, as in Node.
    let mut reached = eager.clone();
    let mut work: Vec<PathBuf> = reached.iter().cloned().collect();
    while let Some(path) = work.pop() {
        let Some(module) = ctx.native_modules.get(&path) else {
            continue;
        };
        // A require edge imports its target's record binding
        // (`__perry_cjs_rec_N`). Other deferred requires (`_lazyreq_N`, a
        // target that is not wrapped CommonJS) load through the path registry
        // and stay Deferred.
        let edge_sources: HashSet<&str> = module
            .imports
            .iter()
            .filter(|i| {
                i.specifiers.iter().any(|s| {
                    matches!(s, perry_hir::ImportSpecifier::Named { local, .. }
                        if local.starts_with("__perry_cjs_rec_"))
                })
            })
            .map(|i| i.source.as_str())
            .collect();
        let mut next: Vec<PathBuf> = module
            .imports
            .iter()
            .filter(|i| !i.is_dynamic && !i.is_deferred && !i.type_only && !i.runtime_erased)
            .filter(|i| !i.is_deferred_require || edge_sources.contains(i.source.as_str()))
            .filter_map(|i| i.resolved_path.as_ref().map(PathBuf::from))
            .collect();
        for e in &module.exports {
            let source = match e {
                perry_hir::Export::ExportAll { source }
                | perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::NamespaceReExport { source, .. } => source,
                perry_hir::Export::Named { .. } => continue,
            };
            if let Some((resolved, _)) = resolve_import_with_context(source, &path, ctx) {
                next.push(resolved);
            }
        }
        for target in next {
            if ctx.native_modules.contains_key(&target) && reached.insert(target.clone()) {
                work.push(target);
            }
        }
    }
    for (path, module) in ctx.native_modules.iter_mut() {
        module.init_kind = if eager.contains(path) {
            perry_hir::ModuleInitKind::Eager
        } else if reached.contains(path) {
            perry_hir::ModuleInitKind::OnDemand
        } else {
            perry_hir::ModuleInitKind::Deferred
        };
    }
}

/// The CommonJS support module (`perry:cjs`) of a program that is not
/// closed. Its `cache` is the program's `require.cache`, and its
/// `js_cjs_install` makes it `Module._cache`. In Node that object exists from
/// process start, so every `createRequire` function's `require.cache` and
/// `Module._cache` are one object. The module is therefore Eager and
/// initializes before every other module: a `createRequire` that runs before
/// the first CommonJS load (the support module would otherwise come in with
/// the first deferred require) still holds the program's cache. A closed
/// program reaches none of these (its census has no `createRequire`), so its
/// support module keeps the init kind its importers give it.
fn program_cjs_support(ctx: &CompilationContext) -> Option<PathBuf> {
    if ctx.cjs_closed {
        return None;
    }
    ctx.cjs_support_path
        .clone()
        .filter(|path| ctx.native_modules.contains_key(path))
}

/// `keys` (CommonJS cache keys) in the order a run loads their modules: a
/// preorder of the import graph from `entry` in source order, then the
/// modules it does not reach, as given. A module publishes its record before
/// its body requires anything, so loads in this order fill the cache's
/// declared keys front to back; a fill behind a later present key costs time
/// linear in the keys after it.
pub(super) fn cjs_load_order(
    ctx: &CompilationContext,
    entry: &Path,
    keys: &[String],
) -> Vec<String> {
    let mut unplaced: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let mut order = Vec::with_capacity(keys.len());
    let mut seen = HashSet::new();
    let mut stack = vec![entry.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Some(module) = ctx.native_modules.get(&path) else {
            continue;
        };
        if !seen.insert(path.clone()) {
            continue;
        }
        let key = perry_hir::source_remap::baked_path_of(&path);
        if unplaced.remove(&*key) {
            order.push(key.into_owned());
        }
        // A require edge is `is_deferred_require`, so it counts here.
        let mut edges: Vec<(PathBuf, &str, bool)> = module
            .imports
            .iter()
            .filter(|i| !i.is_dynamic && !i.type_only && !i.runtime_erased)
            .filter_map(|i| {
                let target = PathBuf::from(i.resolved_path.as_ref()?);
                Some((target, i.source.as_str(), i.is_deferred))
            })
            .collect();
        for export in &module.exports {
            let source = match export {
                perry_hir::Export::ExportAll { source }
                | perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::NamespaceReExport { source, .. } => source,
                perry_hir::Export::Named { .. } => continue,
            };
            if let Some((target, _)) = resolve_import_with_context(source, &path, ctx) {
                edges.push((target, source, false));
            }
        }
        let edges = esm_request_order(edges, &module.requested_modules);
        stack.extend(edges.into_iter().rev().map(|(target, _)| target));
    }
    order.extend(
        keys.iter()
            .filter(|k| unplaced.contains(k.as_str()))
            .cloned(),
    );
    order
}

/// Order a module's dependency edges the way ESM evaluation visits them:
/// by the module's [[RequestedModules]] (source order across imports and
/// re-exports). Edges no source declaration requested (synthesized
/// requires, …) keep their relative order after the requested ones.
///
/// An edge is its target, the specifier that requested it and whether that was
/// an `import defer`; the answer keeps the target and the phase.
fn esm_request_order(
    mut edges: Vec<(PathBuf, &str, bool)>,
    requested: &[perry_hir::ModuleRequest],
) -> Vec<(PathBuf, bool)> {
    edges.sort_by_key(|(_, spec, deferred)| {
        requested
            .iter()
            .position(|r| r.specifier == *spec && r.deferred == *deferred)
            .unwrap_or(requested.len())
    });
    edges
        .into_iter()
        .map(|(path, _, deferred)| (path, deferred))
        .collect()
}

/// Collect non-entry module names for init function calls.
///
/// Topologically sort by import dependencies so that if module A imports from module B,
/// module B is initialized first. This ensures module-level variables (e.g., Maps) are
/// allocated before other modules try to use them via imported functions.
pub(super) fn topo_sort_non_entry_modules(
    ctx: &CompilationContext,
    entry_path: &Path,
    format: OutputFormat,
    verbose: u8,
) -> Vec<String> {
    // Build path->name mapping and dependency graph
    let mut path_to_name: HashMap<PathBuf, String> = HashMap::new();
    let mut name_to_path: HashMap<String, PathBuf> = HashMap::new();
    let mut deps: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();

    for (path, hir_module) in &ctx.native_modules {
        if *path == *entry_path {
            continue;
        }
        path_to_name.insert(path.clone(), hir_module.name.clone());
        name_to_path.insert(hir_module.name.clone(), path.clone());

        // (dependency, the specifier that requested it, never `import defer`)
        let mut module_deps: Vec<(PathBuf, &str, bool)> = Vec::new();
        for import in &hir_module.imports {
            // Issue #680: skip whole-decl type-only imports
            // (`import type * as X`, `import type { Foo } from "..."`).
            // Type-only imports are erased at runtime — they MUST NOT
            // be init-order edges. Pre-fix Effect's
            // `internal/tracer.ts` had a `import type * as Tracer`
            // self-edge that combined with Tracer.ts's value
            // `import * as internal from "./internal/tracer.js"` to
            // form a phantom cycle. The DFS cycle-break direction
            // then put `internal/tracer.ts` ahead of `Context.ts`
            // (transitively reached via the same phony edge chain),
            // so tracer's top-level `Context.Reference()(...)` ran
            // against an uninitialized Context global and threw.
            // `is_deferred_require`: a function-local `require('S')` is not an
            // init-order edge — S inits lazily when the require shim runs, not
            // as part of this module's eager init.
            // Dynamic imports are lazy evaluation edges, not eager module-init
            // dependencies. Including one here can manufacture a cycle that
            // does not exist in ESM's startup graph and reverse a real static
            // edge when the DFS breaks that cycle. `classify_eager_modules`
            // and the generated per-module init wrappers both exclude these
            // edges; the global order must use the same graph.
            if import.is_dynamic
                || import.is_deferred
                || import.type_only
                || import.runtime_erased
                || import.is_deferred_require
            {
                continue;
            }
            if let Some(ref resolved) = import.resolved_path {
                let resolved_path = PathBuf::from(resolved);
                if resolved_path != *entry_path && ctx.native_modules.contains_key(&resolved_path) {
                    module_deps.push((resolved_path, import.source.as_str(), false));
                }
            }
        }
        // Also treat ExportAll/ReExport sources as dependencies.
        // If module A does `export * from './B'`, then B must be initialized before A
        // so that B's export globals are set before any consumer of A reads them.
        for export in &hir_module.exports {
            let source = match export {
                perry_hir::Export::ExportAll { source } => Some(source),
                perry_hir::Export::ReExport { source, .. } => Some(source),
                // #310 — namespace re-export's target file must also be
                // initialized before this re-exporter so consumers see
                // populated export globals when they reach through.
                perry_hir::Export::NamespaceReExport { source, .. } => Some(source),
                perry_hir::Export::Named { .. } => None,
            };
            if let Some(src) = source
                && let Some((resolved_path, _)) = resolve_import_with_context(src, path, ctx)
                && resolved_path != *entry_path
                && ctx.native_modules.contains_key(&resolved_path)
            {
                module_deps.push((resolved_path, src.as_str(), false));
            }
        }
        deps.insert(
            path.clone(),
            esm_request_order(module_deps, &hir_module.requested_modules)
                .into_iter()
                .map(|(target, _)| target)
                .collect(),
        );
    }

    // DFS-based topological sort (handles circular dependencies gracefully)
    // Dependencies are visited before the module itself. Cycles are broken
    // at the back-edge (module already being visited), ensuring the best
    // possible ordering even with circular imports.
    let mut sorted = Vec::new();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut visiting: HashSet<PathBuf> = HashSet::new(); // cycle detection

    fn dfs_visit(
        path: &PathBuf,
        deps: &HashMap<PathBuf, Vec<PathBuf>>,
        path_to_name: &HashMap<PathBuf, String>,
        visited: &mut HashSet<PathBuf>,
        visiting: &mut HashSet<PathBuf>,
        sorted: &mut Vec<String>,
    ) {
        if visited.contains(path) || visiting.contains(path) {
            return; // already done or cycle back-edge
        }
        visiting.insert(path.clone());

        // Visit dependencies first (so they get initialized before us).
        //
        // #6463 follow-up (effect web.ts "Not a valid effect: undefined"):
        // visit deps in IMPORT-DECLARATION order, not alphabetically. For a
        // DAG the two produce equally valid topological orders, but inside a
        // cycle the visit order decides WHICH edge becomes the broken
        // back-edge — i.e. which module's body runs first. Node's ESM
        // evaluation visits requested modules in declaration order, so an
        // alphabetical order here can break a cycle in the OPPOSITE
        // direction from node: the module node evaluates first is ordered
        // last by perry, its init-call edge is dropped as a back-edge
        // (run_pipeline's #6463 filter), and every alias binding read from
        // it (`export const x = internal.x`) captures undefined. `deps` is
        // built in source order (imports first, then re-export sources), so
        // simply not sorting preserves the ESM visit order.
        if let Some(module_deps) = deps.get(path) {
            for dep in module_deps {
                dfs_visit(dep, deps, path_to_name, visited, visiting, sorted);
            }
        }

        visiting.remove(path);
        visited.insert(path.clone());
        if let Some(name) = path_to_name.get(path) {
            sorted.push(name.clone());
        }
    }

    // #6463 follow-up: root the DFS at the ENTRY module's imports, in
    // declaration order — the same place node's ESM evaluation starts. The
    // previous alphabetical all-paths iteration produced a valid topological
    // order for DAGs, but whichever alphabetically-early module first reached
    // a cycle decided its break direction, which could invert node's
    // evaluation order for that cycle (see the dep-order comment above).
    // Any module not reachable from the entry through the collected edges
    // (Deferred dynamic-import targets, etc.) is appended afterwards in
    // alphabetical order for determinism.
    // The CommonJS support module initializes first (`program_cjs_support`).
    if let Some(support) = program_cjs_support(ctx) {
        dfs_visit(
            &support,
            &deps,
            &path_to_name,
            &mut visited,
            &mut visiting,
            &mut sorted,
        );
    }
    if let Some(entry_module) = ctx.native_modules.get(entry_path) {
        for import in &entry_module.imports {
            if import.is_dynamic
                || import.is_deferred
                || import.type_only
                || import.runtime_erased
                || import.is_deferred_require
            {
                continue;
            }
            if let Some(ref resolved) = import.resolved_path {
                let resolved_path = PathBuf::from(resolved);
                if path_to_name.contains_key(&resolved_path) {
                    dfs_visit(
                        &resolved_path,
                        &deps,
                        &path_to_name,
                        &mut visited,
                        &mut visiting,
                        &mut sorted,
                    );
                }
            }
        }
    }

    let mut all_paths: Vec<PathBuf> = path_to_name.keys().cloned().collect();
    all_paths.sort();

    for path in &all_paths {
        dfs_visit(
            path,
            &deps,
            &path_to_name,
            &mut visited,
            &mut visiting,
            &mut sorted,
        );
    }

    if matches!(format, OutputFormat::Text) && verbose > 0 && !sorted.is_empty() {
        eprintln!("\nModule init order ({} modules):", sorted.len());
        for (i, name) in sorted.iter().enumerate() {
            eprintln!("  [{}] {}", i, name);
        }
        eprintln!();
    }

    sorted
}

#[cfg(test)]
mod esm_request_order_tests {
    use super::esm_request_order;
    use std::path::PathBuf;

    #[test]
    fn edges_follow_source_order_across_imports_and_reexports() {
        // TypeScript's compiler barrel: `export * from "../performanceCore.js"`
        // (line 7) above `import * as performance from "./ts.performance.js"`
        // (line 78). Edges follow source order: visiting imports first would make
        // performance.ts read `timestamp` before performanceCore.ts initialized it.
        let edges = vec![
            (
                PathBuf::from("/p/ts.performance.ts"),
                "./ts.performance.js",
                false,
            ),
            (PathBuf::from("/p/synthetic.ts"), "./synthetic.js", false),
            (
                PathBuf::from("/p/performanceCore.ts"),
                "../performanceCore.js",
                false,
            ),
        ];
        let requested = [
            request("../performanceCore.js", false),
            request("./ts.performance.js", false),
        ];
        assert_eq!(
            esm_request_order(edges, &requested),
            vec![
                (PathBuf::from("/p/performanceCore.ts"), false),
                (PathBuf::from("/p/ts.performance.ts"), false),
                (PathBuf::from("/p/synthetic.ts"), false),
            ]
        );
    }

    fn request(specifier: &str, deferred: bool) -> perry_hir::ModuleRequest {
        perry_hir::ModuleRequest {
            specifier: specifier.to_string(),
            deferred,
        }
    }

    #[test]
    fn a_module_requested_in_both_phases_keeps_both_places() {
        // `import defer * as a from "./a"; import "./b"; import "./a";`
        let edges = vec![
            (PathBuf::from("/p/a.ts"), "./a", false),
            (PathBuf::from("/p/a.ts"), "./a", true),
            (PathBuf::from("/p/b.ts"), "./b", false),
        ];
        let requested = [
            request("./a", true),
            request("./b", false),
            request("./a", false),
        ];
        assert_eq!(
            esm_request_order(edges, &requested),
            vec![
                (PathBuf::from("/p/a.ts"), true),
                (PathBuf::from("/p/b.ts"), false),
                (PathBuf::from("/p/a.ts"), false),
            ]
        );
    }
}

/// Async modules reachable over static edges must run before a deferred
/// namespace is exposed, without evaluating intervening synchronous modules.
pub(super) fn requested_module_dependencies(
    ctx: &mut CompilationContext,
    root: &Path,
) -> Vec<PathBuf> {
    fn visit(
        ctx: &mut CompilationContext,
        path: &Path,
        seen: &mut HashSet<PathBuf>,
        result: &mut Vec<PathBuf>,
    ) {
        if !seen.insert(path.to_path_buf()) {
            return;
        }
        if !ctx.native_modules.contains_key(path) {
            return;
        }
        let targets = direct_requested_module_dependencies(ctx, path);
        for target in targets {
            visit(ctx, &target, seen, result);
        }
        result.push(path.to_path_buf());
    }
    let mut result = Vec::new();
    visit(ctx, root, &mut HashSet::new(), &mut result);
    result
}

/// Project only modules with asynchronous bodies from the requested graph.
pub(super) fn deferred_async_dependencies(
    ctx: &mut CompilationContext,
    root: &Path,
) -> Vec<PathBuf> {
    requested_module_dependencies(ctx, root)
        .into_iter()
        .filter(|path| {
            ctx.native_modules
                .get(path)
                .is_some_and(|m| m.has_top_level_await)
        })
        .collect()
}

/// Requested edges include defer and cycle back-edges; readiness does not evaluate them.
pub(super) fn direct_requested_module_dependencies(
    ctx: &mut CompilationContext,
    path: &Path,
) -> Vec<PathBuf> {
    static_requested_paths(ctx, path)
}

/// Runtime static edges in [[RequestedModules]] order, including SCC back-edges.
pub(super) fn static_requested_paths(ctx: &CompilationContext, path: &Path) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    static_requests(ctx, path)
        .into_iter()
        .map(|(target, _)| target)
        .filter(|target| seen.insert(target.clone()))
        .collect()
}

/// The module's requests in source order: each target once in each phase it is
/// requested in, `true` for `import defer`.
pub(super) fn static_requests(ctx: &CompilationContext, path: &Path) -> Vec<(PathBuf, bool)> {
    let Some(module) = ctx.native_modules.get(path) else {
        return Vec::new();
    };
    let mut edges = Vec::new();
    for import in &module.imports {
        if import.is_dynamic
            || import.type_only
            || import.runtime_erased
            || import.is_deferred_require
        {
            continue;
        }
        if let Some(target) = &import.resolved_path {
            let source = import.source.as_str();
            edges.push((PathBuf::from(target), source, import.is_deferred));
        }
    }
    for export in &module.exports {
        let source = match export {
            perry_hir::Export::ExportAll { source }
            | perry_hir::Export::ReExport { source, .. }
            | perry_hir::Export::NamespaceReExport { source, .. } => source,
            perry_hir::Export::Named { .. } => continue,
        };
        if let Some((target, _)) = resolve_import_with_context(source, path, ctx) {
            edges.push((target, source, false));
        }
    }
    let mut ordered = esm_request_order(edges, &module.requested_modules);
    let mut seen = HashSet::new();
    ordered.retain(|request| {
        ctx.native_modules.contains_key(&request.0) && seen.insert(request.clone())
    });
    ordered
}

/// The modules whose static requests lead to a module with top-level await,
/// those modules included; empty exactly when the program has none. Require
/// rejects such a graph by its executable static edges, never annotations.
pub(super) fn modules_reaching_tla(ctx: &CompilationContext) -> HashSet<PathBuf> {
    let modules = ctx.native_modules.iter();
    let awaiting = modules.filter(|(_, module)| module.has_top_level_await);
    let mut pending: Vec<PathBuf> = awaiting.map(|(path, _)| path.clone()).collect();
    if pending.is_empty() {
        return HashSet::new();
    }
    let mut requested_by: HashMap<PathBuf, Vec<&PathBuf>> = HashMap::new();
    for path in ctx.native_modules.keys() {
        for target in static_requested_paths(ctx, path) {
            requested_by.entry(target).or_default().push(path);
        }
    }
    let mut reaching = HashSet::new();
    while let Some(path) = pending.pop() {
        // Taken out, so a cycle ends.
        let importers = requested_by.remove(&path).unwrap_or_default();
        pending.extend(importers.into_iter().cloned());
        reaching.insert(path);
    }
    reaching
}

#[cfg(test)]
#[path = "init_order_tests.rs"]
mod tests;
