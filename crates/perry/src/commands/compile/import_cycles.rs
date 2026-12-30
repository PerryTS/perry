//! Which modules can run code before a module they import has finished.
//!
//! The evaluation order (`init_order`) leaves out the entry module and every
//! edge that does not evaluate its target first, because it asks in which
//! order modules run. The question here is another one: can code of an
//! importer run while its exporter is still being evaluated? There are two
//! ways.
//!
//! - A cycle. Only a module that can reach the importer again can start its
//!   code, over any edge that can hold a binding of it: a static import, a
//!   re-export, `import()`, `import defer` or a compiled `require`. So every
//!   edge counts, the entry module is a module like any other, and a module
//!   with an import perry may load from outside the program (an interpreted
//!   module) may reach every module. An import that names no file or package
//!   of the program and no builtin throws `MODULE_NOT_FOUND` when it runs (an
//!   optional `require('pg-native')` in a `try`): it loads no code, so it
//!   closes no cycle.
//! - A load that runs at once: `import defer`, `import()` (which starts its
//!   target at once here), a `require` in a function, or a loader that takes a
//!   run-time name (`loader_sites`). The function around it can be called
//!   while any module is being evaluated, also one with no edge to it, through
//!   the global object, say. But it exists only once its own module has begun,
//!   and what that module imports has finished by then.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use perry_hir::{Import, ModuleKind};

use super::CompilationContext;
use super::resolve::resolve_import_with_context;

/// The program's import edges, by module path.
#[derive(Default)]
pub(super) struct ImportGraph {
    modules: BTreeMap<PathBuf, Edges>,
}

#[derive(Default)]
struct Edges {
    /// Every module this one can load.
    all: BTreeSet<PathBuf>,
    /// Those that finish before this one's body begins.
    first: BTreeSet<PathBuf>,
    /// Those a load that runs at once names.
    at_once: BTreeSet<PathBuf>,
    /// An import of a module outside the program that perry may load at run
    /// time (`Target::Unknown`): it may lead to any module.
    open: bool,
    /// The loader this module shows, which can load any module at once.
    loader: Option<&'static str>,
}

impl ImportGraph {
    pub(super) fn collect(ctx: &CompilationContext) -> Self {
        let modules = ctx.module_pool.read(&ctx.native_modules, |path, module| {
            let mut edges = Edges::default();
            for import in &module.imports {
                match import_target(ctx, import) {
                    Target::Module(target) => {
                        if import.is_deferred || import.is_dynamic || import.is_deferred_require {
                            edges.at_once.insert(target.clone());
                        } else if !import.is_adopted_require {
                            edges.first.insert(target.clone());
                        }
                        // An adopted `require` runs at its place in the body,
                        // so only who starts the body starts its target.
                        edges.all.insert(target);
                    }
                    Target::Outside => {}
                    Target::Unknown => edges.open = true,
                }
            }
            for export in &module.exports {
                let Some(source) = export_source(export) else {
                    continue;
                };
                match source_target(ctx, path, source) {
                    Target::Module(target) => {
                        edges.first.insert(target.clone());
                        edges.all.insert(target);
                    }
                    Target::Outside => {}
                    Target::Unknown => edges.open = true,
                }
            }
            // The support module's loader serves the wrapped modules'
            // `require`, and is theirs (`loader_sites`).
            if ctx.cjs_support_path.as_deref() != Some(path) {
                edges.loader = super::loader_sites::visible_loader(module);
            }
            (path.to_path_buf(), edges)
        });
        Self {
            modules: modules.into_iter().collect(),
        }
    }

    /// The modules that show a loader, and which.
    pub(super) fn loaders(&self) -> impl Iterator<Item = (&PathBuf, &'static str)> {
        self.modules
            .iter()
            .filter_map(|(path, edges)| Some((path, edges.loader?)))
    }

    pub(super) fn early(&self) -> Early<'_> {
        let nodes: Vec<&PathBuf> = self.modules.keys().collect();
        let indices = |paths: &BTreeSet<PathBuf>| -> Vec<usize> {
            let index = |path| nodes.binary_search(&path).ok();
            paths.iter().filter_map(index).collect()
        };
        // One node more than modules: "any module", which a module with an
        // import of an outside module reaches and which reaches every module.
        let any = nodes.len();
        let mut all: Vec<Vec<usize>> = Vec::with_capacity(any + 1);
        for edges in self.modules.values() {
            let mut next = indices(&edges.all);
            next.extend(edges.open.then_some(any));
            all.push(next);
        }
        all.push((0..any).collect());
        let all = Components::of(all);
        let on_cycle = (0..any).map(|node| all.on_cycle(node)).collect();

        let mut sites = Vec::new();
        let lazy = |edges: &Edges| edges.loader.is_some() || !edges.at_once.is_empty();
        if self.modules.values().any(lazy) {
            let mut first: Vec<Vec<usize>> =
                self.modules.values().map(|e| indices(&e.first)).collect();
            first.push(Vec::new());
            let first = Components::of(first);
            let (reached, before) = (all.reach(), first.reach());
            for (node, edges) in self.modules.values().enumerate() {
                if !lazy(edges) {
                    continue;
                }
                let mut starts = BitSet::new(any + 1);
                for target in indices(&edges.at_once) {
                    starts.join(&reached[all.component[target]]);
                }
                // On a static cycle its functions can be called before its
                // own imports are done.
                let mut finished = BitSet::new(any + 1);
                if !first.on_cycle(node) {
                    finished.join(&before[first.component[node]]);
                    finished.remove(node);
                }
                sites.push(Site {
                    starts,
                    starts_any: edges.loader.is_some(),
                    finished,
                });
            }
        }
        Early {
            nodes,
            on_cycle,
            sites,
        }
    }
}

/// A module with a load that runs at once.
struct Site {
    /// What such a load can start: its targets and all they reach.
    starts: BitSet,
    starts_any: bool,
    /// The modules that finished before this one began.
    finished: BitSet,
}

/// The answer, for every pair of modules.
pub(super) struct Early<'a> {
    nodes: Vec<&'a PathBuf>,
    on_cycle: Vec<bool>,
    sites: Vec<Site>,
}

impl Early<'_> {
    /// Can code of `importer` run while `exporter`, which it imports from
    /// (through re-exports, perhaps), has not finished?
    pub(super) fn can_run(&self, importer: &Path, exporter: &Path) -> bool {
        let index = |path: &Path| self.nodes.binary_search_by(|node| node.as_path().cmp(path));
        let (Ok(importer), Ok(exporter)) = (index(importer), index(exporter)) else {
            return true;
        };
        self.on_cycle[importer]
            || self.sites.iter().any(|site| {
                (site.starts_any || site.starts.has(importer)) && !site.finished.has(exporter)
            })
    }
}

#[derive(Clone)]
struct BitSet(Vec<u64>);

impl BitSet {
    fn new(len: usize) -> Self {
        Self(vec![0; len.div_ceil(64)])
    }
    fn has(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
    fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    fn remove(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }
    fn join(&mut self, other: &Self) {
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }
}

/// A graph's strongly connected components. They are numbered so that a
/// component's successors have smaller numbers.
struct Components {
    next: Vec<Vec<usize>>,
    component: Vec<usize>,
    size: Vec<usize>,
}

impl Components {
    fn of(next: Vec<Vec<usize>>) -> Self {
        let component = components(&next);
        let mut size = vec![0usize; next.len()];
        for &c in &component {
            size[c] += 1;
        }
        Self {
            next,
            component,
            size,
        }
    }

    fn on_cycle(&self, node: usize) -> bool {
        self.size[self.component[node]] > 1 || self.next[node].contains(&node)
    }

    /// The nodes each component reaches, its own included.
    fn reach(&self) -> Vec<BitSet> {
        let len = self.next.len();
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); len];
        for (node, &c) in self.component.iter().enumerate() {
            members[c].push(node);
        }
        let mut reach: Vec<BitSet> = Vec::new();
        for members in members.iter().take_while(|members| !members.is_empty()) {
            let mut set = BitSet::new(len);
            for &node in members {
                set.insert(node);
                for &target in &self.next[node] {
                    if let Some(done) = reach.get(self.component[target]) {
                        set.join(done);
                    }
                }
            }
            reach.push(set);
        }
        reach
    }
}

/// Tarjan's strongly connected components, iterative: a program's import
/// chain can be thousands of modules deep. Returns each node's component.
fn components(next: &[Vec<usize>]) -> Vec<usize> {
    const NEW: usize = usize::MAX;
    let n = next.len();
    let (mut order, mut low) = (vec![NEW; n], vec![0usize; n]);
    let mut component = vec![NEW; n];
    let (mut counter, mut count) = (0, 0);
    let mut stack = Vec::new();
    let mut work: Vec<(usize, usize)> = Vec::new();
    for root in 0..n {
        if order[root] != NEW {
            continue;
        }
        work.push((root, 0));
        while let Some((node, edge)) = work.pop() {
            if edge == 0 {
                order[node] = counter;
                low[node] = counter;
                counter += 1;
                stack.push(node);
            }
            if let Some(&target) = next[node].get(edge) {
                work.push((node, edge + 1));
                if order[target] == NEW {
                    work.push((target, 0));
                } else if component[target] == NEW {
                    low[node] = low[node].min(order[target]);
                }
                continue;
            }
            if low[node] == order[node] {
                while let Some(member) = stack.pop() {
                    component[member] = count;
                    if member == node {
                        break;
                    }
                }
                count += 1;
            }
            if let Some(&(parent, _)) = work.last() {
                low[parent] = low[parent].min(low[node]);
            }
        }
    }
    component
}

/// Where an import or re-export leads.
pub(super) enum Target {
    /// A module of the program.
    Module(PathBuf),
    /// No code that could import a module of the program: a builtin, a
    /// compiled module that tree shaking dropped, or a specifier that resolves
    /// to nothing (loading it throws `MODULE_NOT_FOUND`).
    Outside,
    /// A module outside the program that perry may load at run time (an
    /// interpreted one): it may import any module of the program.
    Unknown,
}

pub(super) fn import_target(ctx: &CompilationContext, import: &Import) -> Target {
    if import.type_only || import.runtime_erased {
        return Target::Outside;
    }
    match &import.resolved_path {
        Some(path) => module_target(ctx, PathBuf::from(path), import.module_kind),
        // A builtin, a native binding, or nothing at all: none loads code
        // that imports a module of the program.
        None => Target::Outside,
    }
}

/// The module a re-export's `source` names in `importer`.
pub(super) fn source_target(ctx: &CompilationContext, importer: &Path, source: &str) -> Target {
    match resolve_import_with_context(source, importer, ctx) {
        Some((path, kind)) => module_target(ctx, path, kind),
        None => Target::Outside,
    }
}

fn module_target(ctx: &CompilationContext, path: PathBuf, kind: ModuleKind) -> Target {
    if ctx.native_modules.contains_key(&path) {
        return Target::Module(path);
    }
    if let Ok(canonical) = path.canonicalize()
        && ctx.native_modules.contains_key(&canonical)
    {
        return Target::Module(canonical);
    }
    match kind {
        ModuleKind::NativeCompiled | ModuleKind::NativeRust => Target::Outside,
        ModuleKind::Interpreted => Target::Unknown,
    }
}

pub(super) fn export_source(export: &perry_hir::Export) -> Option<&str> {
    match export {
        perry_hir::Export::ExportAll { source }
        | perry_hir::Export::ReExport { source, .. }
        | perry_hir::Export::NamespaceReExport { source, .. } => Some(source),
        perry_hir::Export::Named { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::Module;

    /// A graph of static imports; `open` modules import an outside module.
    fn graph(edges: &[(&str, &[&str])], open: &[&str]) -> ImportGraph {
        let mut graph = ImportGraph::default();
        for (from, to) in edges {
            let targets: BTreeSet<PathBuf> = to.iter().map(PathBuf::from).collect();
            let edges = Edges {
                all: targets.clone(),
                first: targets,
                open: open.contains(from),
                ..Edges::default()
            };
            graph.modules.insert(from.into(), edges);
        }
        graph
    }

    /// Adds loads of `targets` that run at once, in `module`.
    fn at_once(graph: &mut ImportGraph, module: &str, targets: &[&str]) {
        let edges = graph.modules.get_mut(Path::new(module)).unwrap();
        let targets = targets.iter().map(PathBuf::from);
        edges.at_once.extend(targets.clone());
        edges.all.extend(targets);
    }

    fn cyclic(graph: &ImportGraph) -> Vec<String> {
        let early = graph.early();
        let on_cycle = early.nodes.iter().zip(&early.on_cycle);
        on_cycle
            .filter(|(_, on)| **on)
            .map(|(path, _)| path.to_string_lossy().into_owned())
            .collect()
    }

    fn can_run(graph: &ImportGraph, importer: &str, exporter: &str) -> bool {
        graph
            .early()
            .can_run(Path::new(importer), Path::new(exporter))
    }

    #[test]
    fn only_modules_on_a_cycle_are_cyclic() {
        let g = graph(
            &[
                ("entry", &["a", "leaf"]),
                ("a", &["b"]),
                ("b", &["c"]),
                ("c", &["a", "leaf"]),
                ("leaf", &[]),
                ("self", &["self"]),
            ],
            &[],
        );
        assert_eq!(cyclic(&g), ["a", "b", "c", "self"]);
        assert!(can_run(&g, "c", "leaf"));
        assert!(!can_run(&g, "entry", "a"));
        assert!(can_run(&g, "not in the program", "a"));
    }

    #[test]
    fn a_module_that_reaches_an_outside_module_is_refused() {
        let g = graph(
            &[
                ("entry", &["a", "pure"]),
                ("a", &["open"]),
                ("open", &["leaf"]),
                ("pure", &["leaf"]),
                ("leaf", &[]),
            ],
            &["open"],
        );
        assert_eq!(cyclic(&g), ["a", "entry", "open"]);
    }

    const SITE: &[(&str, &[&str])] = &[
        ("entry", &["key", "site", "user"]),
        ("key", &[]),
        ("site", &[]),
        ("lazy", &["user"]),
        ("user", &["key"]),
        ("other", &["key"]),
    ];

    /// A function that loads `lazy` at once can be called while `key` is
    /// evaluated, though no edge leads from there to it.
    #[test]
    fn a_load_at_once_refuses_what_it_reaches() {
        let mut g = graph(SITE, &[]);
        assert!(!can_run(&g, "user", "key"));
        at_once(&mut g, "site", &["lazy"]);
        assert!(can_run(&g, "user", "key"));
        assert!(!can_run(&g, "other", "key"));
        assert!(!can_run(&g, "entry", "key"));
    }

    /// The entry imports `key`, so `key` finished before its code runs.
    #[test]
    fn a_load_at_once_is_harmless_for_what_its_module_imports() {
        let mut g = graph(SITE, &[]);
        at_once(&mut g, "entry", &["lazy"]);
        assert!(!can_run(&g, "user", "key"));
        // On a static cycle the entry's functions can be called earlier.
        let edges = g.modules.get_mut(Path::new("site")).unwrap();
        edges.first.insert("entry".into());
        edges.all.insert("entry".into());
        assert!(can_run(&g, "user", "key"));
    }

    #[test]
    fn a_visible_loader_can_start_every_module() {
        for (site, refused) in [("site", true), ("key", true), ("entry", false)] {
            let mut g = graph(SITE, &[]);
            let edges = g.modules.get_mut(Path::new(site)).unwrap();
            edges.loader = Some("test");
            assert_eq!(can_run(&g, "user", "key"), refused, "{site}");
            assert_eq!(can_run(&g, "other", "key"), refused, "{site}");
            assert_eq!(g.loaders().count(), 1);
        }
    }

    #[test]
    fn a_long_chain_does_not_recurse() {
        let names: Vec<String> = (0..20_000).map(|i| format!("m{i:05}")).collect();
        let mut g = ImportGraph::default();
        for (i, name) in names.iter().enumerate() {
            let next: BTreeSet<PathBuf> = names.get(i + 1).map(PathBuf::from).into_iter().collect();
            let edges = Edges {
                all: next.clone(),
                first: next,
                ..Edges::default()
            };
            g.modules.insert(name.into(), edges);
        }
        assert!(cyclic(&g).is_empty());
        let last = g.modules.get_mut(Path::new(&names[19_999])).unwrap();
        last.all.insert(PathBuf::from(&names[0]));
        assert_eq!(cyclic(&g).len(), 20_000);
    }

    /// The kinds of edge an import can be, each as the only edge back.
    #[test]
    fn every_kind_of_edge_closes_a_cycle() {
        type Kind = fn(&mut Import);
        let kinds: [(&str, Kind, bool); 7] = [
            ("static", |_| {}, true),
            ("import()", |i| i.is_dynamic = true, true),
            ("import defer", |i| i.is_deferred = true, true),
            ("deferred require", |i| i.is_deferred_require = true, true),
            ("require", |i| i.is_adopted_require = true, true),
            ("import type", |i| i.type_only = true, false),
            ("erased", |i| i.runtime_erased = true, false),
        ];
        for (kind, set, cycle) in kinds {
            let mut back = import_of("/impconst/entry.ts");
            set(&mut back);
            let g = program(&[
                ("/impconst/entry.ts", vec![import_of("/impconst/m.ts")]),
                ("/impconst/m.ts", vec![back]),
            ]);
            let found = cyclic(&g);
            let expected = if cycle { 2 } else { 0 };
            assert_eq!(found.len(), expected, "{kind}: {found:?}");
        }
    }

    /// An import that resolves to nothing throws when it runs and closes no
    /// cycle; an interpreted module outside the program may import any
    /// module, so it closes one through every module that imports it.
    #[test]
    fn only_an_outside_module_perry_may_load_closes_a_cycle() {
        for (kind, set, cycle) in [
            (
                "unresolved",
                (|i: &mut Import| i.resolved_path = None) as fn(&mut Import),
                false,
            ),
            (
                "interpreted",
                |i| i.module_kind = ModuleKind::Interpreted,
                true,
            ),
        ] {
            let mut outside = import_of("/impconst/pg-native.js");
            outside.source = "pg-native".into();
            set(&mut outside);
            let g = program(&[
                ("/impconst/entry.ts", vec![import_of("/impconst/m.ts")]),
                ("/impconst/m.ts", vec![outside]),
            ]);
            let expected = if cycle { 2 } else { 0 };
            assert_eq!(cyclic(&g).len(), expected, "{kind}");
        }
    }

    /// The same kinds as the one edge to the importer, from a module the
    /// exporter could call into.
    #[test]
    fn the_kinds_of_edge_that_load_at_once() {
        type Kind = fn(&mut Import);
        let kinds: [(&str, Kind, bool); 5] = [
            ("static", |_| {}, false),
            ("import()", |i| i.is_dynamic = true, true),
            ("import defer", |i| i.is_deferred = true, true),
            ("deferred require", |i| i.is_deferred_require = true, true),
            ("require", |i| i.is_adopted_require = true, false),
        ];
        for (kind, set, early) in kinds {
            let mut load = import_of("/impconst/user.ts");
            set(&mut load);
            let g = program(&[
                ("/impconst/site.ts", vec![load]),
                ("/impconst/user.ts", vec![import_of("/impconst/key.ts")]),
                ("/impconst/key.ts", vec![]),
            ]);
            let found = can_run(&g, "/impconst/user.ts", "/impconst/key.ts");
            assert_eq!(found, early, "{kind}");
        }
    }

    fn program(modules: &[(&str, Vec<Import>)]) -> ImportGraph {
        let mut ctx = CompilationContext::new(PathBuf::from("/impconst"));
        for (path, imports) in modules {
            let mut module = Module::new(*path);
            module.imports = imports.clone();
            ctx.native_modules.insert(path.into(), module);
        }
        ImportGraph::collect(&ctx)
    }

    fn import_of(path: &str) -> Import {
        Import {
            source: path.into(),
            specifiers: Vec::new(),
            is_native: false,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: Some(path.into()),
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        }
    }
}
