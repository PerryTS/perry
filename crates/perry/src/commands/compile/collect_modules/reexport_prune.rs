//! Collection-time, monotone export demand. Ordinary imports are retained. An
//! unused re-export is postponed only when its entire static dependency tree
//! is covered by package sideEffects contracts or inert-initialization proofs.
//! Later importers can reactivate it; HIR edges are removed only after every
//! collection root has settled.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use perry_hir::{Export, Import, ImportSpecifier};

use super::super::CompilationContext;
use super::ModuleWalk;

mod forwarding;
mod purity;
pub(crate) mod scan;
mod side_effects;
pub(super) use forwarding::normalize as normalize_forwarding_barrel;

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Demand {
    all: bool,
    names: HashSet<String>,
}

impl Demand {
    fn all() -> Self {
        Self {
            all: true,
            names: HashSet::new(),
        }
    }

    fn name(name: &str) -> Self {
        Self {
            all: false,
            names: HashSet::from([name.to_owned()]),
        }
    }

    fn contains(&self, name: &str) -> bool {
        self.all || self.names.contains(name)
    }
}

/// A module's re-export of `target`, and whether the walk follows it.
#[derive(Clone, PartialEq)]
pub(crate) struct Edge {
    from: PathBuf,
    index: usize,
    target: PathBuf,
    source_path: PathBuf,
    export: Export,
    safe: bool,
    active: bool,
}

#[derive(Default)]
struct Demands(HashMap<PathBuf, Demand>);

impl Demands {
    /// True when `path` had to provide less before.
    fn add(&mut self, path: &Path, incoming: Demand) -> bool {
        let current = self.0.entry(path.to_owned()).or_default();
        if current.all {
            return false;
        }
        if incoming.all {
            *current = incoming;
            return true;
        }
        let before = current.names.len();
        current.names.extend(incoming.names);
        current.names.len() != before
    }
}

#[derive(Default)]
pub(crate) struct ReexportPruner {
    demands: Demands,
    edges: Vec<Edge>,
    /// The first of `edges` that [`activate`] has not decided.
    undecided: usize,
    /// Sources read ahead of their collection, summarized once.
    pub(super) scan: scan::Scanner,
    pub(crate) pruned: usize,
}

fn enabled() -> bool {
    std::env::var("PERRY_NO_REEXPORT_PRUNE").ok().as_deref() != Some("1")
}

impl ReexportPruner {
    /// `path` is the source of a re-export this pass postponed: nothing
    /// demands it, and the walk does not collect it.
    pub(crate) fn postponed(&self, path: &Path) -> bool {
        self.edges
            .iter()
            .any(|e| !e.active && (e.source_path == path || e.target == path))
    }

    /// `from`'s re-export of `target` is one this pass postponed, although
    /// another edge (a dynamic `import()`, a direct import elsewhere)
    /// collected `target`: no edge of `from` to it is active.
    pub(crate) fn postponed_from(&self, from: &Path, target: &Path) -> bool {
        let mut edges = self
            .edges
            .iter()
            .filter(|e| e.from == from && (e.target == target || e.source_path == target))
            .peekable();
        edges.peek().is_some() && edges.all(|e| !e.active)
    }

    pub(crate) fn root(&mut self, path: &Path) {
        self.demands.add(path, Demand::all());
    }

    pub(super) fn implicit_root(&mut self, path: &Path) {
        if !self.demands.0.contains_key(path) {
            self.root(path);
        }
    }

    /// Take in what one module imports and re-exports.
    pub(super) fn enter(&mut self, imports: Vec<(PathBuf, Demand)>, reexports: Vec<Edge>) {
        for (path, demand) in imports {
            self.demands.add(&path, demand);
        }
        self.edges.extend(reexports);
    }
}

/// What `imports` demand of the modules they name, in order.
pub(super) fn import_demands(imports: &[Import]) -> Vec<(PathBuf, Demand)> {
    if !enabled() {
        return Vec::new();
    }
    let mut demands = Vec::new();
    for import in imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        let Some(path) = &import.resolved_path else {
            continue;
        };
        let mut demand = Demand {
            // A dynamic import exposes the complete namespace, even when the
            // same source also has a named static import. require interop and
            // namespaces likewise cannot be narrowed to named imports.
            all: import.is_dynamic || import.is_dynamic_target || import.is_adopted_require,
            ..Default::default()
        };
        for spec in &import.specifiers {
            match spec {
                ImportSpecifier::Named { imported, .. } => {
                    demand.names.insert(imported.clone());
                }
                ImportSpecifier::Default { .. } => {
                    demand.names.insert("default".into());
                }
                ImportSpecifier::Namespace { .. } => demand.all = true,
            }
        }
        demands.push((PathBuf::from(path), demand));
    }
    demands
}

/// What `edge` demands of its target; `None` when nothing needs the edge.
fn forwarded(edge: &Edge, demands: &Demands, unit: &mut ModuleWalk<'_>) -> Option<Demand> {
    let needed = demands.0.get(&edge.from).cloned().unwrap_or_default();
    // An effectful edge retains its complete original export surface, so
    // namespace getters cannot refer to missing transitive bindings.
    let force = !edge.safe || edge.from == edge.target;
    match &edge.export {
        Export::ReExport {
            imported, exported, ..
        } => (force || needed.contains(exported)).then(|| Demand::name(imported)),
        Export::NamespaceReExport { name, .. } => {
            (force || needed.contains(name)).then(Demand::all)
        }
        Export::ExportAll { .. } => {
            if force {
                return Some(Demand::all());
            }
            unit.with_reexport_scan(|scan, unit| {
                if needed.all {
                    // `export *` forwards neither default nor erased TS
                    // declarations, even to a consumer of the full namespace.
                    return scan
                        .may_have_star_exports(&edge.source_path, unit)
                        .then(Demand::all);
                }
                let names: HashSet<_> = needed
                    .names
                    .into_iter()
                    .filter(|name| {
                        name != "default" && scan.might_export(&edge.source_path, name, unit)
                    })
                    .collect();
                (!names.is_empty()).then_some(Demand { all: false, names })
            })
        }
        Export::Named { .. } => None,
    }
}

/// Leave the re-export of `target` to [`activate`]. False when nothing is
/// postponed: the walk visits the target like an import's.
pub(super) fn record(
    unit: &mut ModuleWalk<'_>,
    from: &Path,
    from_source: &Path,
    index: usize,
    export: &Export,
    target: &Path,
    source_path: &Path,
) -> bool {
    if !enabled() {
        return false;
    }
    let safe = unit.with_reexport_scan(|scan, unit| {
        scan.module_is_pure(from_source, unit) && scan.can_drop_tree(source_path, unit)
    });
    unit.out.reexports.push(Edge {
        from: from.to_owned(),
        index,
        target: target.to_owned(),
        source_path: source_path.to_owned(),
        export: export.clone(),
        safe,
        active: false,
    });
    true
}

/// Decide the re-exports of the module just entered, in order, against the
/// demand so far. Returns the sources the ordinary DFS visits after the
/// module's imports.
pub(super) fn activate(ctx: &mut CompilationContext) -> Vec<PathBuf> {
    let from = ctx.reexport_pruner.undecided;
    let sources = if from < ctx.reexport_pruner.edges.len() {
        forward(ctx, from).0
    } else {
        Vec::new()
    };
    ctx.reexport_pruner.undecided = ctx.reexport_pruner.edges.len();
    sources
}

/// Revisit postponed edges after later direct/dynamic imports add demand.
/// This also forwards new names across already-active barrel edges. Demand
/// only grows, so cycles converge without depending on DFS visitation order.
pub(super) fn settle(ctx: &mut CompilationContext) -> Vec<PathBuf> {
    let mut pending = Vec::new();
    loop {
        let (sources, changed) = forward(ctx, 0);
        pending.extend(sources);
        if !changed {
            return pending;
        }
    }
}

/// Forward the demand once over every edge from the `first` on. Returns the
/// sources of the edges that become active, and whether any demand grew.
fn forward(ctx: &mut CompilationContext, first: usize) -> (Vec<PathBuf>, bool) {
    let mut edges = std::mem::take(&mut ctx.reexport_pruner.edges);
    let mut demands = std::mem::take(&mut ctx.reexport_pruner.demands);
    let mut sources = Vec::new();
    let mut changed = false;
    ModuleWalk::run(ctx, |unit| {
        for edge in &mut edges[first..] {
            if let Some(demand) = forwarded(edge, &demands, unit) {
                changed |= demands.add(&edge.target, demand);
                if !edge.active {
                    edge.active = true;
                    sources.push(edge.source_path.clone());
                }
            }
        }
    });
    ctx.reexport_pruner.edges = edges;
    ctx.reexport_pruner.demands = demands;
    (sources, changed)
}

pub(crate) fn finish(ctx: &mut CompilationContext) {
    let mut state = std::mem::take(&mut ctx.reexport_pruner);
    let mut removed: HashMap<PathBuf, HashSet<usize>> = HashMap::new();
    let mut omitted = HashSet::new();
    for edge in &state.edges {
        if !edge.active {
            removed
                .entry(edge.from.clone())
                .or_default()
                .insert(edge.index);
            state.scan.static_tree(&edge.source_path, &mut omitted);
        }
    }
    for (path, indices) in removed {
        if let Some(module) = ctx.native_modules.get_mut(&path) {
            let mut index = 0;
            module.exports.retain(|_| {
                let keep = !indices.contains(&index);
                index += 1;
                keep
            });
        }
    }
    state.pruned = omitted
        .iter()
        .filter(|p| !ctx.native_modules.contains_key(p))
        .count();
    ctx.reexport_pruner = state;
}

pub(crate) fn write_graph(ctx: &mut CompilationContext, entry: &Path) -> anyhow::Result<()> {
    super::super::init_order::classify_eager_modules(ctx, entry);
    let modules: Vec<_> = ctx.native_modules.iter().map(|(path, module)| {
        serde_json::json!({
            "path": path,
            "init": if module.init_kind == perry_hir::ModuleInitKind::Eager { "eager" } else { "deferred" },
        })
    }).collect();
    let graph = serde_json::json!({"modules": modules, "pruned": ctx.reexport_pruner.pruned});
    std::fs::write(
        ctx.cache_dir.join("module-graph.json"),
        serde_json::to_vec_pretty(&graph)?,
    )?;
    Ok(())
}
