//! The dead zone of module-level class declarations across the program
//! (#15750, `perry_hir::lower::class_tdz`). A module's reads of its own class
//! need the import cycles it takes part in, and an importer reads an imported
//! class before its declaration only when both modules are in one cycle (a
//! strongly connected component of the static request edges), whether it
//! imports the class from its module or through re-exports. `import defer`
//! counts: an asynchronous module below its target runs before the importer. Modules outside
//! every cycle get no check from another module. A namespace member read by a
//! computed key (`ns[k]`) or through reflection (`Object.keys(ns)`) is not
//! guarded.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use perry_hir::lower::class_tdz::{self, ImportedClassRead};
use perry_hir::{Export, Import, ImportSpecifier, Module};

use super::CompilationContext;
use super::module_pool::ModulePool;

pub(super) fn apply(ctx: &mut CompilationContext) {
    let edges: HashMap<PathBuf, Vec<PathBuf>> = ctx
        .module_pool
        .read(&ctx.native_modules, |path, _| {
            let targets = super::init_order::static_requested_paths(ctx, path);
            (path.to_path_buf(), targets)
        })
        .into_iter()
        .collect();
    let reexports = ctx.module_pool.read(&ctx.native_modules, |path, module| {
        let mut resolved = Vec::new();
        for export in &module.exports {
            let (Export::ReExport { source, .. }
            | Export::ExportAll { source }
            | Export::NamespaceReExport { source, .. }) = export
            else {
                continue;
            };
            if let Some((target, _)) =
                super::resolve::resolve_import_with_context(source, path, ctx)
            {
                resolved.push(((path.to_path_buf(), source.clone()), target));
            }
        }
        resolved
    });
    let reexports: Reexports = reexports.into_iter().flatten().collect();
    link(
        &ctx.module_pool,
        &mut ctx.native_modules,
        &edges,
        &reexports,
    );
}

/// `(module, re-export source)` -> the module the source resolves to.
type Reexports = HashMap<(PathBuf, String), PathBuf>;

/// `edges`: each module's static request edges.
fn link(
    pool: &ModulePool,
    modules: &mut perry_hir::ModuleMap,
    edges: &HashMap<PathBuf, Vec<PathBuf>>,
    reexports: &Reexports,
) {
    let paths: Vec<PathBuf> = modules.keys().cloned().collect();
    let component = components(&paths, edges);
    let mut sizes: HashMap<usize, usize> = HashMap::new();
    for c in component.values() {
        *sizes.entry(*c).or_default() += 1;
    }
    let in_cycle = |path: &Path| {
        component.get(path).is_some_and(|c| sizes[c] > 1)
            || edges
                .get(path)
                .is_some_and(|targets| targets.iter().any(|target| target == path))
    };

    // (importer, read, where the class is declared, the importer's import it
    // reads the class through)
    let mut plans: Vec<(PathBuf, ImportedClassRead, Origin, Import)> = Vec::new();
    // A module's reads of its own classes through a self-import.
    let mut own_reads: HashMap<PathBuf, Vec<(ImportedClassRead, String)>> = HashMap::new();
    let graph = Graph::new(modules, reexports);
    for path in &paths {
        if !in_cycle(path) {
            continue;
        }
        let module = &modules[path];
        for import in &module.imports {
            if import.is_dynamic
                || import.type_only
                || import.runtime_erased
                || import.is_deferred_require
                || import.is_deferred
            {
                continue;
            }
            let Some(target) = import.resolved_path.as_ref().map(PathBuf::from) else {
                continue;
            };
            let mut reads: Vec<(ImportedClassRead, Origin)> = Vec::new();
            let members = |namespace: &str, of: &PathBuf, via: Hops, reads: &mut Vec<_>| {
                for (member, origin) in graph.members(of).iter() {
                    let mut origin = origin.clone();
                    origin.hops.splice(0..0, via.iter().cloned());
                    let read = ImportedClassRead::Namespace {
                        namespace: namespace.to_string(),
                        member: member.clone(),
                    };
                    reads.push((read, origin));
                }
            };
            for specifier in &import.specifiers {
                match specifier {
                    ImportSpecifier::Named { imported, local } => {
                        if let Some(origin) = graph.origin(&target, imported) {
                            reads.push((ImportedClassRead::Binding(local.clone()), origin));
                        } else if let Some((of, via)) = graph.namespace(&target, imported) {
                            members(local, &of, via, &mut reads);
                        }
                    }
                    ImportSpecifier::Default { local } => {
                        if let Some(origin) = graph.origin(&target, "default") {
                            reads.push((ImportedClassRead::Binding(local.clone()), origin));
                        }
                    }
                    ImportSpecifier::Namespace { local } => {
                        members(local, &target, Vec::new(), &mut reads)
                    }
                }
            }
            for (read, origin) in reads {
                if &origin.module == path {
                    own_reads
                        .entry(path.clone())
                        .or_default()
                        .push((read, origin.class));
                } else if component.get(&origin.module) == component.get(path) {
                    plans.push((path.clone(), read, origin, import.clone()));
                }
            }
        }
    }

    let mut bindings: HashMap<(PathBuf, String), String> = HashMap::new();
    for (_, _, origin, _) in &plans {
        let key = (origin.module.clone(), origin.class.clone());
        if bindings.contains_key(&key) {
            continue;
        }
        if let Some(module) = modules.get_mut(&origin.module)
            && let Some(name) = class_tdz::export_binding(module, &origin.class)
        {
            bindings.insert(key, name);
        }
    }

    let mut by_importer: HashMap<PathBuf, Vec<(ImportedClassRead, String)>> = HashMap::new();
    let mut imported: HashSet<(PathBuf, PathBuf, String)> = HashSet::new();
    for (importer, read, origin, import) in plans {
        let Some(binding) = bindings.get(&(origin.module.clone(), origin.class.clone())) else {
            continue;
        };
        let tag = import_tag(&origin.module);
        let local = format!("{binding}__from_{tag}");
        if imported.insert((
            importer.clone(),
            origin.module.clone(),
            origin.class.clone(),
        )) {
            // The marker travels the re-export chain the class does, so the
            // importer reads it from the module it already imports: a new
            // edge would change the evaluation order. Each hop's name carries
            // its index, so a chain that passes one module twice keeps both hops.
            let forwarded = |index: usize| format!("{binding}__{tag}_{index}");
            for (index, (hop, source)) in origin.hops.iter().enumerate() {
                let name = forwarded(index);
                let next = if index + 1 < origin.hops.len() {
                    forwarded(index + 1)
                } else {
                    binding.clone()
                };
                if let Some(module) = modules.get_mut(hop) {
                    let exported = module.exports.iter().any(|export| {
                        matches!(export, Export::ReExport { exported, .. } if *exported == name)
                    });
                    if !exported {
                        module.exports.push(Export::ReExport {
                            source: source.clone(),
                            imported: next,
                            exported: name,
                        });
                    }
                }
            }
            let imported = if origin.hops.is_empty() {
                binding.clone()
            } else {
                forwarded(0)
            };
            if let Some(module) = modules.get_mut(&importer) {
                module.imports.push(Import {
                    specifiers: vec![ImportSpecifier::Named {
                        imported,
                        local: local.clone(),
                    }],
                    is_dynamic_target: false,
                    ..import
                });
            }
        }
        by_importer.entry(importer).or_default().push((read, local));
    }
    pool.edit(modules, |path, module| {
        if let Some(reads) = by_importer.get(path) {
            class_tdz::guard_imported(module, reads);
        }
        if let Some(reads) = own_reads.get(path) {
            class_tdz::guard_own_classes(module, reads);
        }
        if in_cycle(path) {
            class_tdz::apply_in_cycle(module);
        }
        class_tdz::strip_unused_markers(module);
    });
}

/// Exported name -> class, for each exported class that has a marker.
fn exported_classes(module: &Module) -> HashMap<&str, String> {
    let marked: HashSet<String> = module
        .init
        .iter()
        .filter_map(|stmt| match stmt {
            perry_hir::Stmt::Let { name, .. } => {
                class_tdz::class_of_binding(name).map(str::to_string)
            }
            _ => None,
        })
        .collect();
    module
        .exports
        .iter()
        .filter_map(|export| match export {
            Export::Named { local, exported } if marked.contains(local) => {
                Some((exported.as_str(), local.clone()))
            }
            _ => None,
        })
        .collect()
}

/// `(module, source)`: each re-export a class passes through, from the module
/// an importer imports to the one before its declaring module.
type Hops = Vec<(PathBuf, String)>;

/// Where an exported class is declared, and the re-exports leading there.
#[derive(Clone)]
struct Origin {
    module: PathBuf,
    class: String,
    hops: Hops,
}

/// The members of a module, each with where it is defined.
type Members = Vec<(String, Origin)>;

/// The module graph as re-exports see it.
struct Graph<'a> {
    modules: &'a perry_hir::ModuleMap,
    reexports: &'a Reexports,
    /// Module -> name -> its resolution, for each one no cycle cut short,
    /// so a barrel reached by many routes resolves once.
    resolved: RefCell<HashMap<PathBuf, HashMap<String, Resolved>>>,
    /// Module -> every name its namespace has.
    names: RefCell<HashMap<PathBuf, Rc<Names>>>,
    /// Module -> [`exported_classes`].
    classes: RefCell<HashMap<PathBuf, Rc<HashMap<&'a str, String>>>>,
    /// Module -> [`Graph::members`].
    members: RefCell<HashMap<PathBuf, Rc<Members>>>,
}

/// The names of a namespace, in export order; one may be there twice.
struct Names {
    in_order: Vec<String>,
    set: HashSet<String>,
}

/// What an exported name resolves to.
#[derive(Clone)]
enum Resolved {
    Class(Origin),
    /// No class, or an ambiguous star export.
    NotClass,
    /// Only through the resolution in progress: a star export skips it.
    Cycle,
}

impl<'a> Graph<'a> {
    fn new(modules: &'a perry_hir::ModuleMap, reexports: &'a Reexports) -> Self {
        Self {
            modules,
            reexports,
            resolved: RefCell::default(),
            names: RefCell::default(),
            classes: RefCell::default(),
            members: RefCell::default(),
        }
    }

    fn reexport_target(&self, module: &Path, source: &str) -> Option<PathBuf> {
        self.reexports
            .get(&(module.to_path_buf(), source.to_string()))
            .cloned()
    }

    /// The module declaring the class `module` exports as `name`, and the
    /// class, through `export { C } from`, `export *` and re-exported imports.
    fn origin(&self, module: &Path, name: &str) -> Option<Origin> {
        match self.resolve(module, name, &mut HashSet::new()).0 {
            Resolved::Class(origin) => Some(origin),
            Resolved::NotClass | Resolved::Cycle => None,
        }
    }

    /// `stack`: the resolutions in progress. The flag says a cycle cut this
    /// resolution short, so it is not reused.
    fn resolve(
        &self,
        path: &Path,
        name: &str,
        stack: &mut HashSet<(PathBuf, String)>,
    ) -> (Resolved, bool) {
        let known = |of: &HashMap<PathBuf, HashMap<String, Resolved>>| {
            of.get(path).and_then(|names| names.get(name)).cloned()
        };
        if let Some(resolved) = known(&self.resolved.borrow()) {
            return (resolved, false);
        }
        let key = (path.to_path_buf(), name.to_string());
        if !stack.insert(key.clone()) {
            return (Resolved::Cycle, true);
        }
        let (resolved, cut) = self.resolve_uncached(path, name, stack);
        stack.remove(&key);
        if !cut {
            let mut known = self.resolved.borrow_mut();
            let names = known.entry(key.0).or_default();
            names.insert(key.1, resolved.clone());
        }
        (resolved, cut)
    }

    fn resolve_uncached(
        &self,
        path: &Path,
        name: &str,
        stack: &mut HashSet<(PathBuf, String)>,
    ) -> (Resolved, bool) {
        let Some(module) = self.modules.get(path) else {
            return (Resolved::NotClass, false);
        };
        let classes = Rc::clone(
            self.classes
                .borrow_mut()
                .entry(path.to_path_buf())
                .or_insert_with(|| Rc::new(exported_classes(module))),
        );
        if let Some(class) = classes.get(name) {
            let origin = Origin {
                module: path.to_path_buf(),
                class: class.clone(),
                hops: Vec::new(),
            };
            return (Resolved::Class(origin), false);
        }
        let mut through = |source: String, target: PathBuf, imported: &str| {
            let (mut resolved, cut) = self.resolve(&target, imported, stack);
            if let Resolved::Class(origin) = &mut resolved {
                origin.hops.insert(0, (path.to_path_buf(), source));
            }
            (resolved, cut)
        };
        for export in &module.exports {
            let (source, target, imported) = match export {
                Export::ReExport {
                    source,
                    imported,
                    exported,
                } if exported == name => {
                    let Some(target) = self.reexport_target(path, source) else {
                        return (Resolved::NotClass, false);
                    };
                    (source.clone(), target, imported.clone())
                }
                Export::Named { local, exported } if exported == name => {
                    let Some((target, source, imported)) = imported_binding(module, local) else {
                        return (Resolved::NotClass, false);
                    };
                    (source, target, imported)
                }
                _ => continue,
            };
            return through(source, target, &imported);
        }
        if name == "default" {
            return (Resolved::NotClass, false);
        }
        // Star exports of `name` that differ in binding make it ambiguous, and
        // the namespace has no such member; one that is no class has no origin.
        let mut found: Option<Origin> = None;
        let mut cut = false;
        let mut cycles = false;
        for export in &module.exports {
            let Export::ExportAll { source } = export else {
                continue;
            };
            let Some(target) = self.reexport_target(path, source) else {
                continue;
            };
            if !self.names(&target).set.contains(name) {
                continue;
            }
            let (resolved, star_cut) = through(source.clone(), target, name);
            cut |= star_cut;
            match resolved {
                Resolved::Cycle => cycles = true,
                Resolved::NotClass => return (Resolved::NotClass, cut),
                Resolved::Class(origin) => match &found {
                    Some(f) if (&f.module, &f.class) != (&origin.module, &origin.class) => {
                        return (Resolved::NotClass, cut);
                    }
                    Some(_) => {}
                    None => found = Some(origin),
                },
            }
        }
        match found {
            Some(origin) => (Resolved::Class(origin), cut),
            None if cycles => (Resolved::Cycle, cut),
            None => (Resolved::NotClass, cut),
        }
    }

    /// The module whose namespace `module` exports as `name`
    /// (`export * as name from`, possibly re-exported by name), and the
    /// re-exports leading to it.
    fn namespace(&self, module: &Path, name: &str) -> Option<(PathBuf, Hops)> {
        self.namespace_in(module, name, &mut HashSet::new())
    }

    fn namespace_in(
        &self,
        path: &Path,
        name: &str,
        seen: &mut HashSet<(PathBuf, String)>,
    ) -> Option<(PathBuf, Hops)> {
        if !seen.insert((path.to_path_buf(), name.to_string())) {
            return None;
        }
        self.modules
            .get(path)?
            .exports
            .iter()
            .find_map(|export| match export {
                Export::NamespaceReExport { source, name: n } if n == name => Some((
                    self.reexport_target(path, source)?,
                    vec![(path.to_path_buf(), source.clone())],
                )),
                Export::ReExport {
                    source,
                    imported,
                    exported,
                } if exported == name => {
                    let target = self.reexport_target(path, source)?;
                    let (of, mut hops) = self.namespace_in(&target, imported, seen)?;
                    hops.insert(0, (path.to_path_buf(), source.clone()));
                    Some((of, hops))
                }
                _ => None,
            })
    }

    /// The classes `module`'s namespace has, by name.
    fn members(&self, module: &Path) -> Rc<Vec<(String, Origin)>> {
        if let Some(members) = self.members.borrow().get(module) {
            return Rc::clone(members);
        }
        let names = self.names(module);
        let class = |name: &String| Some((name.clone(), self.origin(module, name)?));
        let members = Rc::new(names.in_order.iter().filter_map(class).collect::<Vec<_>>());
        let mut known = self.members.borrow_mut();
        known.insert(module.to_path_buf(), Rc::clone(&members));
        members
    }

    /// Every name `module`'s namespace has, through `export *`.
    fn names(&self, module: &Path) -> Rc<Names> {
        if let Some(names) = self.names.borrow().get(module) {
            return Rc::clone(names);
        }
        let mut in_order = Vec::new();
        self.names_in(module, &mut HashSet::new(), &mut in_order);
        let set = in_order.iter().cloned().collect();
        let names = Rc::new(Names { in_order, set });
        let mut known = self.names.borrow_mut();
        known.insert(module.to_path_buf(), Rc::clone(&names));
        names
    }

    fn names_in(&self, path: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<String>) {
        if !seen.insert(path.to_path_buf()) {
            return;
        }
        let Some(module) = self.modules.get(path) else {
            return;
        };
        for export in &module.exports {
            match export {
                Export::Named { exported, .. } | Export::ReExport { exported, .. } => {
                    out.push(exported.clone())
                }
                Export::NamespaceReExport { name, .. } => out.push(name.clone()),
                Export::ExportAll { source } => {
                    if let Some(target) = self.reexport_target(path, source) {
                        let mut star = Vec::new();
                        self.names_in(&target, seen, &mut star);
                        out.extend(star.into_iter().filter(|n| n != "default"));
                    }
                }
            }
        }
    }
}

/// The module, import source and export name a local import binding of
/// `module` reads.
fn imported_binding(module: &Module, local: &str) -> Option<(PathBuf, String, String)> {
    module.imports.iter().find_map(|import| {
        if import.is_dynamic || import.type_only || import.runtime_erased {
            return None;
        }
        let target = PathBuf::from(import.resolved_path.as_ref()?);
        import
            .specifiers
            .iter()
            .find_map(|specifier| match specifier {
                ImportSpecifier::Named { imported, local: l } if l == local => {
                    Some((target.clone(), import.source.clone(), imported.clone()))
                }
                ImportSpecifier::Default { local: l } if l == local => {
                    Some((target.clone(), import.source.clone(), "default".to_string()))
                }
                _ => None,
            })
    })
}

/// A short identifier part distinguishing exporters, for the importer's local.
fn import_tag(path: &std::path::Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// Strongly connected component id of each module (Tarjan).
pub(super) fn components(
    paths: &[PathBuf],
    edges: &HashMap<PathBuf, Vec<PathBuf>>,
) -> HashMap<PathBuf, usize> {
    struct State<'a> {
        edges: &'a HashMap<PathBuf, Vec<PathBuf>>,
        index: HashMap<&'a PathBuf, usize>,
        low: HashMap<&'a PathBuf, usize>,
        stack: Vec<&'a PathBuf>,
        on_stack: HashSet<&'a PathBuf>,
        next: usize,
        out: HashMap<PathBuf, usize>,
        count: usize,
    }
    fn visit<'a>(state: &mut State<'a>, node: &'a PathBuf) {
        state.index.insert(node, state.next);
        state.low.insert(node, state.next);
        state.next += 1;
        state.stack.push(node);
        state.on_stack.insert(node);
        let edges = state.edges;
        for target in edges.get(node).into_iter().flatten() {
            let Some((target, _)) = edges.get_key_value(target) else {
                continue;
            };
            if !state.index.contains_key(target) {
                visit(state, target);
                let low = state.low[node].min(state.low[target]);
                state.low.insert(node, low);
            } else if state.on_stack.contains(target) {
                let low = state.low[node].min(state.index[target]);
                state.low.insert(node, low);
            }
        }
        if state.low[node] == state.index[node] {
            loop {
                let member = state.stack.pop().expect("node is on the stack");
                state.on_stack.remove(member);
                state.out.insert(member.clone(), state.count);
                if member == node {
                    break;
                }
            }
            state.count += 1;
        }
    }
    let mut state = State {
        edges,
        index: HashMap::new(),
        low: HashMap::new(),
        stack: Vec::new(),
        on_stack: HashSet::new(),
        next: 0,
        out: HashMap::new(),
        count: 0,
    };
    for path in paths {
        if let Some((node, _)) = edges.get_key_value(path)
            && !state.index.contains_key(node)
        {
            visit(&mut state, node);
        }
    }
    state.out
}

#[cfg(test)]
mod tests {
    use super::{components, link};
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn lower(path: &str, source: &str) -> perry_hir::Module {
        let ast = perry_parser::parse_typescript(source, path).unwrap();
        let mut module = perry_hir::lower_module(&ast, path, path).unwrap();
        for import in &mut module.imports {
            import.resolved_path = Some(resolve(&import.source).to_string_lossy().into());
        }
        module
    }

    fn resolve(source: &str) -> PathBuf {
        PathBuf::from(format!("/p/{}.ts", source.trim_start_matches("./")))
    }

    const IMPORTER: &str = "import * as nsA from './a';\n\
        import { C } from './a';\n\
        console.log(typeof (nsA as any).C, new C());\n";

    fn linked(exporter: &str, cyclic: bool) -> perry_hir::ModuleMap {
        let mut modules = perry_hir::ModuleMap::new();
        modules.insert(PathBuf::from("/p/a.ts"), lower("/p/a.ts", exporter));
        modules.insert(PathBuf::from("/p/b.ts"), lower("/p/b.ts", IMPORTER));
        let mut edges = HashMap::new();
        edges.insert(PathBuf::from("/p/b.ts"), vec![PathBuf::from("/p/a.ts")]);
        let a_edges = if cyclic {
            vec![PathBuf::from("/p/b.ts")]
        } else {
            Vec::new()
        };
        edges.insert(PathBuf::from("/p/a.ts"), a_edges);
        link(&Default::default(), &mut modules, &edges, &HashMap::new());
        modules
    }

    /// #15750: an importer outside the exporter's import cycle reads the class
    /// with no check, and the exporter keeps no marker; inside the cycle both
    /// the named and the namespace read are guarded by the exported marker.
    #[test]
    fn only_an_importer_in_the_exporters_cycle_guards_its_class_reads() {
        let marker = perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX;

        let acyclic = linked("export class C {}\n", false);
        let a = format!("{:?}", acyclic[&PathBuf::from("/p/a.ts")]);
        let b = format!("{:?}", acyclic[&PathBuf::from("/p/b.ts")]);
        assert!(!a.contains(marker), "{a}");
        assert!(!b.contains(marker), "{b}");
        assert!(!b.contains("js_tdz_check_binding"), "{b}");

        let cyclic = linked("import './b';\nexport class C {}\n", true);
        let a = &cyclic[&PathBuf::from("/p/a.ts")];
        let b = format!("{:?}", cyclic[&PathBuf::from("/p/b.ts")]);
        let exported = format!("{}C", marker);
        assert!(
            a.exports
                .iter()
                .any(|e| matches!(e, perry_hir::Export::Named { local, .. } if *local == exported)),
            "{a:?}"
        );
        // Importers read it through its getter, as a value.
        assert!(a.exported_objects.contains(&exported), "{a:?}");
        // One import of the marker, and one guard on each of the two reads.
        assert_eq!(b.matches(&format!("{exported}__from_")).count(), 3, "{b}");
    }

    /// `(path, source, static edges)`: the program; re-export sources resolve
    /// like imports.
    fn linked_program(program: &[(&str, &str, &[&str])]) -> perry_hir::ModuleMap {
        let mut modules = perry_hir::ModuleMap::new();
        let mut edges = HashMap::new();
        let mut reexports = HashMap::new();
        for (path, source, targets) in program {
            let module = lower(path, source);
            for export in &module.exports {
                if let perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::ExportAll { source }
                | perry_hir::Export::NamespaceReExport { source, .. } = export
                {
                    reexports.insert((PathBuf::from(path), source.clone()), resolve(source));
                }
            }
            modules.insert(PathBuf::from(path), module);
            edges.insert(
                PathBuf::from(path),
                targets.iter().map(PathBuf::from).collect::<Vec<_>>(),
            );
        }
        link(&Default::default(), &mut modules, &edges, &reexports);
        modules
    }

    /// #15750: reads through a barrel (`export { C } from`, `export *`,
    /// `export * as ns`, and the barrel's namespace) are guarded when the
    /// importer is in the declaring module's cycle, with the marker imported
    /// from the declaring module; outside it they carry no check.
    #[test]
    fn reads_through_a_barrel_are_guarded_only_in_the_cycle() {
        let marker = perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX;
        let index = "export { C } from './a';\n\
            export * from './d';\n\
            export * as nsA from './a';\n";
        let importer = "import { C, D, nsA } from './index';\n\
            import * as all from './index';\n\
            console.log(typeof C, typeof D, typeof nsA.C, typeof (all as any).C);\n";
        let program = |cyclic: bool| {
            let (a, d, back): (&str, &str, &[&str]) = if cyclic {
                (
                    "import './b';\nexport class C {}\n",
                    "import './b';\nexport class D {}\n",
                    &["/p/b.ts"],
                )
            } else {
                ("export class C {}\n", "export class D {}\n", &[])
            };
            linked_program(&[
                ("/p/a.ts", a, back),
                ("/p/d.ts", d, back),
                ("/p/index.ts", index, &["/p/a.ts", "/p/d.ts"]),
                ("/p/b.ts", importer, &["/p/index.ts"]),
            ])
        };

        let acyclic = program(false);
        for module in acyclic.values() {
            let ir = format!("{module:?}");
            assert!(!ir.contains(marker), "{ir}");
            assert!(!ir.contains("js_tdz_check_binding"), "{ir}");
        }

        let cyclic = program(true);
        let b = &cyclic[&PathBuf::from("/p/b.ts")];
        let ir = format!("{b:?}");
        // C: one import and three guarded reads (C, nsA.C, all.C); D: one and one.
        assert_eq!(ir.matches(&format!("{marker}C__from_")).count(), 4, "{ir}");
        assert_eq!(ir.matches(&format!("{marker}D__from_")).count(), 2, "{ir}");
        // The importer reads the marker through the barrel it already imports,
        // which forwards it: no import of /p/a.ts or /p/d.ts is added.
        assert!(
            b.imports
                .iter()
                .all(|import| import.resolved_path.as_deref() == Some("/p/index.ts")),
            "{:?}",
            b.imports
        );
        let index = &cyclic[&PathBuf::from("/p/index.ts")];
        let forwarded: Vec<(&str, &str)> = index
            .exports
            .iter()
            .filter_map(|export| match export {
                perry_hir::Export::ReExport {
                    source, imported, ..
                } if imported.starts_with(marker) => Some((source.as_str(), imported.as_str())),
                _ => None,
            })
            .collect();
        let (c, d) = (format!("{marker}C"), format!("{marker}D"));
        assert_eq!(
            forwarded,
            [("./a", c.as_str()), ("./d", d.as_str())],
            "{:?}",
            index.exports
        );
    }

    /// The marker route of a chain that passes one barrel twice
    /// (`a.X -> b.C -> a.Z -> owner.C`) still ends at the owner's marker.
    #[test]
    fn a_chain_through_one_barrel_twice_forwards_to_the_owner() {
        let marker = format!("{}C", perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX);
        let modules = linked_program(&[
            (
                "/p/owner.ts",
                "import './r';\nexport class C {}\n",
                &["/p/r.ts"],
            ),
            (
                "/p/a.ts",
                "export { C as X } from './b';\nexport { C as Z } from './owner';\n",
                &["/p/b.ts", "/p/owner.ts"],
            ),
            ("/p/b.ts", "export { Z as C } from './a';\n", &["/p/a.ts"]),
            (
                "/p/r.ts",
                "import { X } from './a';\nconsole.log(typeof X);\n",
                &["/p/a.ts"],
            ),
        ]);
        let reader = &modules[&PathBuf::from("/p/r.ts")];
        let mut name = reader
            .imports
            .iter()
            .flat_map(|import| &import.specifiers)
            .find_map(|specifier| match specifier {
                perry_hir::ImportSpecifier::Named { imported, .. }
                    if imported.starts_with(&marker) =>
                {
                    Some(imported.clone())
                }
                _ => None,
            })
            .expect("the reader imports the marker");
        let mut module = PathBuf::from("/p/a.ts");
        for _ in 0..4 {
            if module == *"/p/owner.ts" {
                break;
            }
            let (source, imported) = modules[&module]
                .exports
                .iter()
                .find_map(|export| match export {
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } if *exported == name => Some((source.clone(), imported.clone())),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{module:?} forwards no {name}"));
            module = resolve(&source);
            name = imported;
        }
        assert_eq!((module, name), (PathBuf::from("/p/owner.ts"), marker));
    }

    /// #16670: a name two star exports bind differently is no namespace
    /// member, so its read takes no guard; one binding reached twice keeps it.
    #[test]
    fn an_ambiguous_star_export_is_not_guarded() {
        let marker = format!("{}C", perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX);
        let guarded = |other: &str| {
            let modules = linked_program(&[
                (
                    "/p/owner.ts",
                    "import './r';\nexport class C {}\n",
                    &["/p/r.ts"],
                ),
                ("/p/other.ts", other, &[]),
                (
                    "/p/amb.ts",
                    "export * from './owner';\nexport * from './other';\n",
                    &["/p/owner.ts", "/p/other.ts"],
                ),
                (
                    "/p/r.ts",
                    "import * as amb from './amb';\nconsole.log(typeof (amb as any).C);\n",
                    &["/p/amb.ts"],
                ),
            ]);
            format!("{:?}", modules[&PathBuf::from("/p/r.ts")]).contains(&marker)
        };
        assert!(!guarded("export const C = 1;\n"));
        assert!(guarded("export { C } from './owner';\n"));
        assert!(guarded("export const D = 1;\n"));
    }

    /// A read of a module's own class through a self-import checks the
    /// marker even in the class's static initializer, and still reads the
    /// namespace, which sees the binding as it is.
    #[test]
    fn a_self_import_read_checks_the_marker_and_keeps_the_namespace_read() {
        let modules = linked_program(&[(
            "/p/s.ts",
            "import * as self from './s';\n\
             console.log(typeof (self as any).C);\n\
             export class C { static x = (self as any).C; }\n",
            &["/p/s.ts"],
        )]);
        let module = &modules[&PathBuf::from("/p/s.ts")];
        let ir = format!("{module:?}");
        let reads = ir.matches("property: \"C\"").count();
        assert!(reads >= 2, "{ir}");
        assert_eq!(
            ir.matches(perry_hir::tdz_check::TDZ_CHECK).count(),
            reads,
            "{ir}"
        );
        let field = format!("{:?}", module.classes[0].static_fields[0].init);
        assert!(field.contains(perry_hir::tdz_check::TDZ_CHECK), "{field}");
    }

    /// A star export back into the module being resolved is skipped, so the
    /// other star still reaches the class.
    #[test]
    fn a_star_export_cycle_keeps_the_guard() {
        let marker = format!("{}C", perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX);
        let modules = linked_program(&[
            (
                "/p/owner.ts",
                "import './r';\nexport class C {}\n",
                &["/p/r.ts"],
            ),
            (
                "/p/a.ts",
                "export * from './b';\nexport * from './owner';\n",
                &["/p/b.ts", "/p/owner.ts"],
            ),
            ("/p/b.ts", "export * from './a';\n", &["/p/a.ts"]),
            (
                "/p/r.ts",
                "import { C } from './a';\nconsole.log(typeof C);\n",
                &["/p/a.ts"],
            ),
        ]);
        let reader = format!("{:?}", modules[&PathBuf::from("/p/r.ts")]);
        assert!(reader.contains(&marker), "{reader}");
    }

    /// Barrels joined in a chain of diamonds resolve each barrel once: the
    /// routes double per diamond.
    #[test]
    fn a_chain_of_barrel_diamonds_resolves_once_per_barrel() {
        const DIAMONDS: usize = 40;
        let mut program: Vec<(String, String, Vec<String>)> = Vec::new();
        for i in 0..DIAMONDS {
            let next = format!("/p/j{}.ts", i + 1);
            let (left, right) = (format!("/p/l{i}.ts"), format!("/p/r{i}.ts"));
            program.push((
                format!("/p/j{i}.ts"),
                format!("export * from './l{i}';\nexport * from './r{i}';\n"),
                vec![left.clone(), right.clone()],
            ));
            for side in [left, right] {
                program.push((
                    side,
                    format!("export * from './j{}';\n", i + 1),
                    vec![next.clone()],
                ));
            }
        }
        program.push((
            format!("/p/j{DIAMONDS}.ts"),
            "export * from './owner';\n".to_string(),
            vec!["/p/owner.ts".to_string()],
        ));
        program.push((
            "/p/owner.ts".to_string(),
            "import './reader';\nexport class C {}\n".to_string(),
            vec!["/p/reader.ts".to_string()],
        ));
        program.push((
            "/p/reader.ts".to_string(),
            "import * as ns from './j0';\nconsole.log(typeof (ns as any).C);\n".to_string(),
            vec!["/p/j0.ts".to_string()],
        ));
        let edges: Vec<Vec<&str>> = program
            .iter()
            .map(|(_, _, e)| e.iter().map(String::as_str).collect())
            .collect();
        let program: Vec<(&str, &str, &[&str])> = program
            .iter()
            .zip(&edges)
            .map(|((path, source, _), edges)| (path.as_str(), source.as_str(), edges.as_slice()))
            .collect();
        let modules = linked_program(&program);
        let marker = format!("{}C", perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX);
        let reader = format!("{:?}", modules[&PathBuf::from("/p/reader.ts")]);
        assert!(reader.contains(&marker), "{reader}");
    }

    /// An asynchronous module below an `import defer` runs before the
    /// importer's body, so its read of the importer's class is guarded.
    #[test]
    fn a_cycle_through_import_defer_guards_class_reads() {
        let mut ctx = super::CompilationContext::new(PathBuf::from("/p"));
        for (path, source) in [
            (
                "/p/m.ts",
                "import defer * as t from './t';\nexport class C {}\nconsole.log(t);\n",
            ),
            (
                "/p/t.ts",
                "import { C } from './m';\nawait 0;\nconsole.log(new C());\n",
            ),
        ] {
            ctx.native_modules
                .insert(PathBuf::from(path), lower(path, source));
        }
        super::apply(&mut ctx);
        let marker = format!(
            "{}C__from_",
            perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX
        );
        let reader = format!("{:?}", ctx.native_modules[&PathBuf::from("/p/t.ts")]);
        // The import of the marker, and the guard on the read.
        assert_eq!(reader.matches(&marker).count(), 2, "{reader}");
    }

    #[test]
    fn a_cycle_is_one_component_and_an_acyclic_import_is_not() {
        let p = |s: &str| PathBuf::from(s);
        let edges: HashMap<PathBuf, Vec<PathBuf>> = [
            (p("main"), vec![p("a")]),
            (p("a"), vec![p("b")]),
            (p("b"), vec![p("a"), p("leaf")]),
            (p("leaf"), vec![]),
        ]
        .into_iter()
        .collect();
        let paths: Vec<PathBuf> = edges.keys().cloned().collect();
        let c = components(&paths, &edges);
        assert_eq!(c[&p("a")], c[&p("b")]);
        assert_ne!(c[&p("a")], c[&p("main")]);
        assert_ne!(c[&p("b")], c[&p("leaf")]);
    }
}
