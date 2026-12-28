//! The cross-module inline candidates of the modules collected so far, each
//! module's gathered once.
//!
//! `collect_module_finish` gives a module the candidates of every module
//! finished before it. The pool keeps them from one module to the next: a
//! module's candidates depend on its own final HIR only, which nothing changes
//! between its insertion into `ctx.native_modules` and the end of the walk.
//! The pool belongs to one walk ([`InlinePool::default`] at its start, dropped
//! at its end), so a later pass that edits a module cannot leave it stale.
//!
//! Where two modules offer one key the one with the smaller path provides it:
//! the order of `ctx.native_modules`.
//!
//! An importer asks for the candidates it looks up ([`Imported`]), and a
//! recorded program keeps for each the digest of what a copy of it is
//! ([`Offer`]): a candidate that only stands elsewhere in its file is the
//! same one.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use perry_hir::{Class, Export, Module, ModuleKind};
use perry_parser::reads::{Digest, digest_of, digest_of_text};
use perry_transform::inline::{
    FunctionCandidates, MethodCandidates, MethodImport, ShapeClasses, collect_anon_refs,
    copied_shape_class,
};
use perry_transform::{
    FunctionCandidate, MethodCandidate, gather_cross_module_anon_classes,
    gather_cross_module_functions, gather_cross_module_methods,
    gather_cross_module_methods_with_extern_imports,
};

use super::super::CompilationContext;
use super::super::resolve::cached_resolve_import;
use super::record::WalkRecords;
use super::walk_view::WalkView;

/// A module's function candidates by exported name, each with the digest of
/// its copy when the program is recorded.
type ByName = HashMap<String, (FunctionCandidate, Option<Digest>)>;

/// Values by key, each from the module with the smallest path that offers it.
struct FirstByPath<K, V> {
    values: BTreeMap<K, V>,
    owners: BTreeMap<K, Arc<Path>>,
}

impl<K, V> Default for FirstByPath<K, V> {
    fn default() -> Self {
        Self {
            values: BTreeMap::new(),
            owners: BTreeMap::new(),
        }
    }
}

impl<K: Clone + Ord, V> FirstByPath<K, V> {
    fn offer(&mut self, path: &Arc<Path>, key: K, value: V) {
        match self.owners.get(&key) {
            Some(owner) if **owner <= **path => {}
            _ => {
                self.owners.insert(key.clone(), Arc::clone(path));
                self.values.insert(key, value);
            }
        }
    }
}

/// A method candidate and the digest of its copy when the program is recorded.
struct Method {
    candidate: MethodCandidate,
    copy: Option<Digest>,
    /// The anon-shape classes its body constructs, by name.
    shapes: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct InlinePool {
    modules: HashSet<Arc<Path>>,
    /// By class and method name.
    methods: FirstByPath<(String, String), Method>,
    /// What every importer reads of all methods together: the shape classes
    /// they construct and the imports they require.
    method_shapes: BTreeSet<String>,
    method_imports: BTreeSet<MethodImport>,
    /// By the module's path as an import's `resolved_path` spells it.
    functions: BTreeMap<String, ByName>,
    /// The re-export statements of each module, by its path: where they lead.
    barrels: HashMap<String, Vec<(String, ReexportedName)>>,
    /// The anon-shape classes by their content-addressed name, each with the
    /// digest of its copy when the program is recorded.
    shapes: FirstByPath<String, Option<Digest>>,
}

/// What an importer can take from one module: the digests of the copies.
#[derive(Debug, PartialEq)]
pub(super) struct Offer {
    functions: HashMap<String, Digest>,
    shapes: HashMap<String, Digest>,
    methods: HashMap<(String, String), Digest>,
}

/// The one name a re-export statement publishes, in the source and as
/// exported; `None` when it publishes all.
type ReexportedName = Option<(String, String)>;

/// A re-export statement's specifier and name.
type ReexportEdge = (String, ReexportedName);

fn reexport_edges(module: &Module) -> impl Iterator<Item = ReexportEdge> + '_ {
    module.exports.iter().filter_map(|export| match export {
        Export::ReExport {
            source,
            imported,
            exported,
        } => Some((source.clone(), Some((imported.clone(), exported.clone())))),
        Export::ExportAll { source } => Some((source.clone(), None)),
        _ => None,
    })
}

/// Bring the pool of a walk up to the modules finished so far, for a module
/// that may take their candidates.
pub(super) fn sync(ctx: &mut CompilationContext) -> anyhow::Result<()> {
    if ctx.native_modules.len() > super::MAX_CROSS_MODULE_INLINE_PRIOR_MODULES {
        return Ok(());
    }
    let mut pool = std::mem::take(&mut ctx.inline_pool);
    for (path, (source, name)) in pool.sync(&ctx.native_modules, ctx.walk_records.as_deref()) {
        // Such a source is not also an Import entry: it is resolved by the
        // identity module collection and codegen use.
        if let Some((target, ModuleKind::NativeCompiled)) =
            cached_resolve_import(&source, &path, ctx)
        {
            let barrel = path.to_string_lossy().into_owned();
            let target = target.to_string_lossy().into_owned();
            pool.barrels.entry(barrel).or_default().push((target, name));
        }
    }
    ctx.inline_pool = pool;
    if super::super::incr_verify::enabled() {
        ctx.inline_pool.verify(&ctx.native_modules)?;
    }
    Ok(())
}

impl InlinePool {
    /// Take in every module of `modules` not here yet; `records` are those of
    /// a recorded program. Gives the re-export statements they came with.
    fn sync(
        &mut self,
        modules: &perry_hir::ModuleMap,
        records: Option<&WalkRecords>,
    ) -> Vec<(PathBuf, ReexportEdge)> {
        let mut edges = Vec::new();
        let mut more_methods = false;
        for (path, module) in modules {
            if !self.modules.contains(path.as_path()) {
                let offered = Offered::by(module);
                let offer = records.map(|records| records.offer_of(module, || offered.digests()));
                more_methods |= !offered.methods.is_empty();
                self.add(path, offered, offer.as_deref());
                edges.extend(reexport_edges(module).map(|edge| (path.clone(), edge)));
            }
        }
        if more_methods {
            self.read_all_methods();
        }
        edges
    }

    fn read_all_methods(&mut self) {
        let methods = &self.methods.values;
        let shapes = methods.values().flat_map(|method| &method.shapes);
        self.method_shapes = shapes.cloned().collect();
        let imports = methods.iter().flat_map(|((class, _), method)| {
            let required = method.candidate.required_extern_imports.iter();
            required.map(|(name, origin)| (class.clone(), name.clone(), origin.clone()))
        });
        self.method_imports = imports.collect();
    }

    fn add(&mut self, path: &Path, offered: Offered<'_>, offer: Option<&Offer>) {
        let path: Arc<Path> = Arc::from(path);
        for (key, candidate) in offered.methods {
            let mut shapes = BTreeSet::new();
            collect_anon_refs(&candidate.func.body, &mut shapes);
            let method = Method {
                copy: offer.and_then(|offer| offer.methods.get(&key).copied()),
                candidate,
                shapes,
            };
            self.methods.offer(&path, key, method);
        }
        for name in offered.shapes.into_keys() {
            let copy = offer.and_then(|offer| offer.shapes.get(&name).copied());
            self.shapes.offer(&path, name, copy);
        }
        let functions: ByName = offered
            .functions
            .into_iter()
            .map(|(name, candidate)| {
                let copy = offer.and_then(|offer| offer.functions.get(&name).copied());
                (name, (candidate, copy))
            })
            .collect();
        if !functions.is_empty() {
            self.functions
                .insert(path.to_string_lossy().into_owned(), functions);
        }
        self.modules.insert(path);
    }

    /// The methods of the class `class`, by name.
    fn methods_of(&self, class: &str) -> impl Iterator<Item = (&str, &Method)> {
        let from = (class.to_owned(), String::new());
        let methods = self.methods.values.range(from..);
        let class = class.to_owned();
        methods
            .take_while(move |((of, _), _)| *of == class)
            .map(|((_, name), method)| (name.as_str(), method))
    }

    pub(super) fn method_candidates(&self, class: &str) -> Vec<(&str, &MethodCandidate)> {
        let methods = self.methods_of(class);
        methods.map(|(name, m)| (name, &m.candidate)).collect()
    }

    /// The digest of the copies of [`Self::method_candidates`].
    pub(super) fn methods_digest(&self, class: &str) -> Digest {
        let methods = self.methods_of(class);
        digest_of(&methods.map(|(name, m)| (name, m.copy)).collect::<Vec<_>>())
    }

    pub(super) fn method_shapes(&self) -> &BTreeSet<String> {
        &self.method_shapes
    }

    pub(super) fn method_imports(&self) -> &BTreeSet<MethodImport> {
        &self.method_imports
    }

    pub(super) fn has_functions(&self) -> bool {
        !self.functions.is_empty()
    }

    /// The function candidate the module at `path` exports as `name`: its
    /// own, or the one an ordinary re-export publishes there, over any number
    /// of barrels. Where several statements publish the name, the one with the
    /// shortest way to a candidate provides it, and the first of those.
    fn function(
        &self,
        (path, name): &(String, String),
    ) -> Option<&(FunctionCandidate, Option<Digest>)> {
        let mut seen = HashSet::from([(path.as_str(), name.as_str())]);
        let mut reached = vec![(path.as_str(), name.as_str())];
        for _ in 0..=self.modules.len() + 1 {
            let own = |&(path, name): &(&str, &str)| self.functions.get(path)?.get(name);
            if let Some(found) = reached.iter().find_map(own) {
                return Some(found);
            }
            let mut further = Vec::new();
            for (path, name) in reached {
                for (target, published) in self.barrels.get(path).into_iter().flatten() {
                    let there = match published {
                        Some((imported, exported)) if exported == name => imported,
                        None if name != "default" => name,
                        _ => continue,
                    };
                    if seen.insert((target, there)) {
                        further.push((target.as_str(), there));
                    }
                }
            }
            if further.is_empty() {
                return None;
            }
            reached = further;
        }
        None
    }

    pub(super) fn function_candidate(&self, key: &(String, String)) -> Option<&FunctionCandidate> {
        self.function(key).map(|(candidate, _)| candidate)
    }

    /// The digest of the copy of [`Self::function_candidate`].
    pub(super) fn function_digest(&self, key: &(String, String)) -> Digest {
        digest_of(&self.function(key).map(|(_, copy)| *copy))
    }

    /// The module that provides the anon-shape class `name`.
    pub(super) fn shape_owner(&self, name: &str) -> Option<&Path> {
        self.shapes.owners.get(name).map(|path| &**path)
    }

    /// The digest of the copy of the anon-shape class `name`.
    pub(super) fn shape_digest(&self, name: &str) -> Digest {
        digest_of(&self.shapes.values.get(name))
    }

    /// `PERRY_INCR_VERIFY`: the pool against a pool gathered from the modules
    /// as they are now, by key set and content.
    pub(super) fn verify(&self, modules: &perry_hir::ModuleMap) -> anyhow::Result<()> {
        let mut fresh = Self::default();
        fresh.sync(modules, None);
        if self.describe() != fresh.describe() {
            anyhow::bail!(
                "internal error: the pooled inline candidates differ from the {} collected modules'",
                modules.len()
            );
        }
        Ok(())
    }

    fn describe(&self) -> BTreeMap<String, String> {
        let methods = self.methods.values.iter().map(|(key, method)| {
            let candidate = &method.candidate;
            (format!("method {key:?}"), format!("{candidate:?}"))
        });
        let functions = self.functions.iter().flat_map(|(path, functions)| {
            // One copy of the module's tables is shared by its candidates.
            let tables = functions.values().next().map(|(c, _)| {
                debug_assert!(functions.values().all(|(other, _)| {
                    Arc::ptr_eq(&c.native_function_kinds, &other.native_function_kinds)
                        && Arc::ptr_eq(&c.native_function_sources, &other.native_function_sources)
                        && Arc::ptr_eq(&c.source_texts, &other.source_texts)
                }));
                let kinds: BTreeMap<_, _> = c.native_function_kinds.iter().collect();
                let sources: BTreeMap<_, _> = c.native_function_sources.iter().collect();
                let texts: BTreeMap<_, _> = c.source_texts.iter().collect();
                (
                    format!("tables {path:?}"),
                    format!("{kinds:?} {sources:?} {texts:?}"),
                )
            });
            let candidates = functions.iter().map(move |(name, (c, _))| {
                (
                    format!("function {path:?} {name:?}"),
                    format!(
                        "{:?} {:?} {:?} {:?}",
                        c.source_module, c.root_id, c.functions, c.required_extern_imports
                    ),
                )
            });
            tables.into_iter().chain(candidates)
        });
        methods.chain(functions).collect()
    }
}

/// The candidates of one module.
struct Offered<'m> {
    methods: HashMap<(String, String), MethodCandidate>,
    functions: HashMap<String, FunctionCandidate>,
    shapes: HashMap<String, &'m Class>,
}

impl<'m> Offered<'m> {
    fn by(module: &'m Module) -> Self {
        // The strict harvester rejects ExternFuncRef-using methods. The loose
        // variant records each required extern name; `inline_functions`
        // imports a name into the destination only when a call site there
        // actually inlined a body that reads it (#11244) -- each such import
        // is a module-init edge. The loose entry wins where both have one
        // (same body).
        let mut methods = gather_cross_module_methods(module);
        methods.extend(gather_cross_module_methods_with_extern_imports(module));
        Self {
            methods,
            functions: gather_cross_module_functions(module),
            shapes: gather_cross_module_anon_classes(module),
        }
    }

    fn digests(&self) -> Offer {
        let functions = self.functions.iter();
        let shapes = self.shapes.iter();
        let methods = self.methods.iter();
        Offer {
            functions: functions
                .map(|(name, candidate)| (name.clone(), digest_of_text(&candidate.copied())))
                .collect(),
            shapes: shapes
                .map(|(name, class)| (name.clone(), digest_of_text(&copied_shape_class(class))))
                .collect(),
            methods: methods
                .map(|(key, candidate)| (key.clone(), digest_of_text(&candidate.copied())))
                .collect(),
        }
    }
}

/// What the inliner looks up for one importer: each lookup is a question of
/// its own. `None` for a module that takes no candidates.
pub(super) struct Imported<'a>(pub(super) Option<WalkView<'a>>);

impl FunctionCandidates for Imported<'_> {
    fn candidate(&self, key: &(String, String)) -> Option<&FunctionCandidate> {
        self.0.as_ref()?.function_candidate(key)
    }

    fn is_empty(&self) -> bool {
        self.0.is_none_or(|view| !view.offers_functions())
    }
}

impl MethodCandidates for Imported<'_> {
    fn of_class(&self, class: &str) -> Vec<(&str, &MethodCandidate)> {
        let view = self.0.as_ref();
        view.map_or_else(Vec::new, |view| view.method_candidates(class))
    }

    fn shape_classes(&self) -> BTreeSet<String> {
        let view = self.0.as_ref();
        view.map_or_else(BTreeSet::new, |view| view.method_shapes().clone())
    }

    fn required_imports(&self) -> BTreeSet<MethodImport> {
        let view = self.0.as_ref();
        view.map_or_else(BTreeSet::new, |view| view.method_imports().clone())
    }
}

impl ShapeClasses for Imported<'_> {
    fn shape_class(&self, name: &str) -> Option<&Class> {
        self.0.as_ref()?.shape_class(name)
    }
}

#[cfg(test)]
#[path = "inline_pool_tests.rs"]
mod tests;
