//! Dead-code elimination, layer 2 at module level: a module that only
//! dynamic `import()` / `require(expr)` sites reach, each held by a body that
//! cannot run (the whole program's activation pass, DECISIONS 225), is never
//! loaded. It leaves the graph right after collection, with every module only
//! it reaches, so neither facts nor codegen see it. A site whose body cannot
//! run keeps the specifiers of the modules that stay; one left with none
//! lowers to the runtime fallback, as an unresolved specifier does.
//!
//! The roots are the entry, the bundle extension entries and every module no
//! edge enters (workers and the like). Static imports, re-exports and the
//! hoisted requires of CommonJS stay live edges.
//!
//! When the static edges alone reach every module, no module can leave the
//! graph, so no activation pass runs: the facts take their activation from
//! their own final solve (D2, owner 11-24 C1).
//!
//! `PERRY_DYNAMIC_REACH=off` keeps every module (A/B measurement);
//! `PERRY_DYNAMIC_REACH_REPORT=<path>` lists the modules dropped.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use anyhow::Result;

use super::CompilationContext;

/// The edges of a module: each target, with the synthesized `import()` site's
/// (module, specifier) for a dynamic edge and `None` for a static one.
pub(super) type ModuleEdges = HashMap<PathBuf, Vec<(PathBuf, Option<(String, String)>)>>;

/// The edges between the modules of `key_set`.
pub(super) fn module_edges(
    ctx: &mut CompilationContext,
    key_set: &HashSet<PathBuf>,
) -> ModuleEdges {
    let paths: Vec<PathBuf> = ctx.native_modules.keys().cloned().collect();
    let mut edges = ModuleEdges::new();
    for p in &paths {
        let (imports, exports) = {
            let m = &ctx.native_modules[p];
            (m.imports.clone(), m.exports.clone())
        };
        let name = p.display().to_string();
        let mut out = Vec::new();
        for i in &imports {
            if i.type_only || i.runtime_erased {
                continue;
            }
            let Some(t) = super::reachability::resolve_edge(
                ctx,
                p,
                i.resolved_path.as_deref(),
                &i.source,
                key_set,
            ) else {
                continue;
            };
            out.push((t, i.is_dynamic.then(|| (name.clone(), i.source.clone()))));
        }
        for e in &exports {
            let source = match e {
                perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::ExportAll { source }
                | perry_hir::Export::NamespaceReExport { source, .. } => source,
                perry_hir::Export::Named { .. } => continue,
            };
            if let Some(t) = super::reachability::resolve_edge(ctx, p, None, source, key_set) {
                out.push((t, None));
            }
        }
        edges.insert(p.clone(), out);
    }
    edges
}

/// Returns the activation pass it ran, for the facts to take over (`None`:
/// it ran none; the facts run their own).
pub(super) fn prune(
    ctx: &mut CompilationContext,
    roots: &[PathBuf],
    target: Option<&str>,
) -> Result<Option<perry_wpfacts::Activation>> {
    if matches!(
        std::env::var("PERRY_DYNAMIC_REACH").as_deref(),
        Ok("off" | "0" | "false" | "no")
    ) {
        return Ok(None);
    }
    let any_dynamic = ctx.native_modules.values().any(|m| {
        m.imports
            .iter()
            .any(|i| i.is_dynamic || i.is_dynamic_target)
    });
    if !any_dynamic {
        return Ok(None);
    }
    let started = std::time::Instant::now();
    let paths: Vec<PathBuf> = ctx.native_modules.keys().cloned().collect();
    let key_set: HashSet<PathBuf> = paths.iter().cloned().collect();
    let edges = module_edges(ctx, &key_set);
    let entered: HashSet<&PathBuf> = edges.values().flatten().map(|(t, _)| t).collect();
    let starts: Vec<PathBuf> = paths
        .iter()
        .filter(|p| roots.contains(*p) || !entered.contains(*p))
        .cloned()
        .collect();
    // The modules reached from the roots over the static edges and the
    // dynamic edges `alive` keeps.
    let reach = |alive: &dyn Fn(&(String, String)) -> bool| -> HashSet<PathBuf> {
        let mut reached: HashSet<PathBuf> = starts.iter().cloned().collect();
        let mut work: VecDeque<PathBuf> = starts.iter().cloned().collect();
        while let Some(p) = work.pop_front() {
            for (t, site) in edges.get(&p).into_iter().flatten() {
                if site.as_ref().is_none_or(alive) && reached.insert(t.clone()) {
                    work.push_back(t.clone());
                }
            }
        }
        reached
    };
    let dynamic_edges = edges
        .values()
        .flatten()
        .filter(|(_, s)| s.is_some())
        .count();
    // Every dynamic edge dead still leaves no module behind: nothing can
    // leave the graph, whatever the pass would find (exact: the pass only
    // turns dynamic edges dead, and the modules dropped are those the live
    // edges miss).
    if reach(&|_| false).len() == paths.len() {
        eprintln!(
            "perry: dynamic reach: {dynamic_edges} dynamic edges, every module reached through static edges; nothing to drop, no activation pass ({:.1}s)",
            started.elapsed().as_secs_f64()
        );
        return Ok(None);
    }
    let dynamic_code = super::optimized_libs::installs_dyn_eval(ctx);
    // A computed data-URL import runs interpreted code at no site of the
    // facts model; every other source site runs it where its body runs.
    let data_url_import = ctx.uses_data_url_dynamic_import;
    let Some(activation) = super::program_facts::activation(super::program_facts::ProgramInputs {
        modules: &ctx.native_modules,
        export_sources: super::program_facts::export_sources(ctx),
        dynamic_code,
        data_url_import,
        dynamic_code_reach: &ctx.patched_builtins.dynamic_code_reach,
        roots: roots.iter().map(|p| p.display().to_string()).collect(),
        node_addons: !ctx.native_addons.is_empty(),
        native_externs: super::program_facts::native_functions(ctx)?,
        cache_dir: &ctx.cache_dir,
        target,
    })?
    else {
        return Ok(None);
    };
    let Some(live) = activation.live_dynamic_imports() else {
        return Ok(Some(activation));
    };
    let report = std::env::var_os("PERRY_DYNAMIC_REACH_REPORT");
    let mut lines: Vec<String> = Vec::new();
    // A synthesized `import()` edge lives when a site a body that can run
    // holds names its specifier.
    let mut dead_edges = 0usize;
    for (_, site) in edges.values().flatten() {
        let Some(site) = site else { continue };
        let alive = live.contains(site);
        dead_edges += !alive as usize;
        if report.is_some() {
            lines.push(format!(
                "edge {} {} -> {}",
                if alive { "live" } else { "dead" },
                site.0,
                site.1
            ));
        }
    }
    let reached = reach(&|site| live.contains(site));
    let pruned: HashSet<PathBuf> = paths
        .iter()
        .filter(|p| !reached.contains(*p))
        .cloned()
        .collect();
    eprintln!(
        "perry: dynamic reach: {dynamic_edges} dynamic edges, {dead_edges} held only by bodies that cannot run; {} modules dropped ({:.1}s)",
        pruned.len(),
        started.elapsed().as_secs_f64()
    );
    if pruned.is_empty() {
        if let Some(path) = &report {
            lines.sort();
            std::fs::write(path, lines.join("\n") + "\n")?;
        }
        return Ok(Some(activation));
    }
    // Sites (in bodies that cannot run) keep only specifiers of modules that
    // stay.
    let dropped_sources: HashMap<PathBuf, BTreeSet<String>> = paths
        .iter()
        .filter(|p| !pruned.contains(*p))
        .map(|p| {
            let m = &ctx.native_modules[p];
            let gone = m
                .imports
                .iter()
                .filter(|i| {
                    i.is_dynamic
                        && super::reachability::resolve_edge_cached(
                            &key_set,
                            i.resolved_path.as_deref(),
                        )
                        .is_some_and(|t| pruned.contains(&t))
                })
                .map(|i| i.source.clone())
                .collect();
            (p.clone(), gone)
        })
        .collect();
    super::reachability::rewrite_pruned_edges(ctx, &pruned);
    for (p, gone) in &dropped_sources {
        if gone.is_empty() {
            continue;
        }
        if let Some(m) = ctx.native_modules.get_mut(p) {
            perry_hir::for_each_dynamic_import_mut(m, &mut |e| {
                if let perry_hir::Expr::DynamicImport { paths, .. } = e {
                    paths.retain(|s| !gone.contains(s));
                }
            });
        }
    }
    let mut list: Vec<String> = pruned
        .iter()
        .map(|p| format!("dropped {}", p.display()))
        .collect();
    list.sort();
    if let Some(path) = &report {
        lines.sort();
        lines.extend(list);
        std::fs::write(path, lines.join("\n") + "\n")?;
    }
    ctx.native_modules.retain(|p, _| !pruned.contains(p));
    Ok(Some(activation))
}
