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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::path::Path;
use std::sync::Arc;

use perry_hir::{Export, Module, ModuleKind};
use perry_parser::reads::{digest_of, digest_of_text, Digest};
use perry_transform::inline::FunctionCandidates;
use perry_transform::{
    gather_cross_module_anon_classes, gather_cross_module_functions, gather_cross_module_methods,
    gather_cross_module_methods_with_extern_imports, FunctionCandidate, MethodCandidate,
};

use super::super::CompilationContext;
use super::record::WalkRecords;
use super::ModuleWalk;

type ByName = HashMap<String, Arc<FunctionCandidate>>;

/// Values by key, each from the module with the smallest path that offers it.
struct FirstByPath<K, V> {
    values: HashMap<K, V>,
    owners: HashMap<K, Arc<Path>>,
}

impl<K, V> Default for FirstByPath<K, V> {
    fn default() -> Self {
        Self {
            values: HashMap::new(),
            owners: HashMap::new(),
        }
    }
}

impl<K: Clone + Eq + Hash, V> FirstByPath<K, V> {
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

#[derive(Default)]
pub(crate) struct InlinePool {
    modules: HashSet<Arc<Path>>,
    methods: FirstByPath<(String, String), MethodCandidate>,
    class_fields: FirstByPath<(String, String), String>,
    /// By the module's path as an import's `resolved_path` spells it.
    functions: BTreeMap<String, ByName>,
    /// What each module offers, in the order they came, when the program is
    /// recorded (`record`).
    offers: Option<Digest>,
}

/// The specifier of a re-export statement; for one of a single name, that
/// name in the source and as exported.
pub(crate) type ReexportEdge = (String, Option<(String, String)>);

pub(super) fn reexport_edges(module: &Module) -> impl Iterator<Item = ReexportEdge> + '_ {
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
    ctx.inline_pool
        .sync(&ctx.native_modules, ctx.walk_records.as_deref());
    if super::super::incr_verify::enabled() {
        ctx.inline_pool.verify(&ctx.native_modules)?;
    }
    Ok(())
}

impl InlinePool {
    /// Take in every module of `modules` not here yet; `records` are those of
    /// a recorded program.
    pub(super) fn sync(&mut self, modules: &perry_hir::ModuleMap, records: Option<&WalkRecords>) {
        for (path, module) in modules {
            if !self.modules.contains(path.as_path()) {
                self.add(path, module);
                if let Some(records) = records {
                    let offer = records.offer_of(module, || Self::offer_of(path, module));
                    self.offers = Some(digest_of(&(self.offers, offer)));
                }
            }
        }
    }

    /// The digest of all an importer can take from `module`: its candidates,
    /// its anon-shape classes and its re-export edges.
    fn offer_of(path: &Path, module: &Module) -> Digest {
        let mut one = Self::default();
        one.add(path, module);
        let classes: BTreeMap<_, _> = gather_cross_module_anon_classes(module)
            .into_iter()
            .collect();
        let edges: Vec<_> = reexport_edges(module).collect();
        digest_of_text(&(path, one.describe(), classes, edges))
    }

    /// What the modules in the pool offer; the pool of a recorded program.
    pub(super) fn digest(&self) -> Digest {
        digest_of(&self.offers)
    }

    fn add(&mut self, path: &Path, module: &Module) {
        let path: Arc<Path> = Arc::from(path);
        // The strict harvester rejects ExternFuncRef-using methods. The loose
        // variant records each required extern name; `inline_functions`
        // imports a name into the destination only when a call site there
        // actually inlined a body that reads it (#11244) -- each such import
        // is a module-init edge. The loose entry wins where both have one
        // (same body).
        for (key, candidate) in gather_cross_module_methods_with_extern_imports(module) {
            self.methods.offer(&path, key, candidate);
        }
        for (key, candidate) in gather_cross_module_methods(module) {
            self.methods.offer(&path, key, candidate);
        }
        for class in &module.classes {
            for field in &class.fields {
                if let perry_hir::types::Type::Named(field_class) = &field.ty {
                    self.class_fields.offer(
                        &path,
                        (class.name.clone(), field.name.clone()),
                        field_class.clone(),
                    );
                }
            }
        }
        let functions: ByName = gather_cross_module_functions(module)
            .into_iter()
            .map(|(name, candidate)| (name, Arc::new(candidate)))
            .collect();
        if !functions.is_empty() {
            self.functions
                .insert(path.to_string_lossy().into_owned(), functions);
        }
        self.modules.insert(path);
    }

    pub(super) fn methods(&self) -> &HashMap<(String, String), MethodCandidate> {
        &self.methods.values
    }

    /// Cross-module field-type info: `(class_name, field_name) ->
    /// field_class_name`, of the fields whose type is `Named(...)`. Lets the
    /// inliner's `resolve_receiver_class` walk a chain like
    /// `world.commandBuffer.set(...)`: without it, the receiver match bails at
    /// the first PropertyGet and the call stays a runtime dispatch.
    pub(super) fn class_fields(&self) -> &HashMap<(String, String), String> {
        &self.class_fields.values
    }

    /// The function candidates an importer finds: each module's own, and
    /// through ordinary re-export barrels the ones a barrel publishes. A HIR
    /// ReExport/ExportAll edge is not also an Import entry, so its source is
    /// resolved with the compile driver's canonical resolver (the same path
    /// identity used by module collection and codegen). A bounded fixpoint
    /// mirrors ESM's transitive named/export-star surface without weakening
    /// identity matching to a bare name. Computed for each importer: which
    /// targets a barrel reaches depends on the modules finished by then.
    pub(super) fn surface(&self, ctx: &mut ModuleWalk<'_>) -> FunctionSurface<'_> {
        enum Edge {
            Named { imported: String, exported: String },
            All,
        }
        let mut surface = FunctionSurface {
            own: &self.functions,
            barrels: HashMap::new(),
        };
        // Nothing to publish: no edge has to be resolved.
        if self.functions.is_empty() {
            return surface;
        }
        let sources = ctx.view.reexport_edges();
        let edges: Vec<(String, String, Edge)> = sources
            .into_iter()
            .filter_map(|(path, (source, named))| {
                let Some((target, ModuleKind::NativeCompiled)) = ctx.resolve_import(&source, &path)
                else {
                    return None;
                };
                let edge = match named {
                    Some((imported, exported)) => Edge::Named { imported, exported },
                    None => Edge::All,
                };
                Some((
                    path.to_string_lossy().into_owned(),
                    target.to_string_lossy().into_owned(),
                    edge,
                ))
            })
            .collect();
        // An edge a round adds nothing through can add something in the next.
        for _ in 0..=self.modules.len() {
            let mut additions = Vec::new();
            for (barrel, target, edge) in &edges {
                let mut publish = |name: &str, candidate: &Arc<FunctionCandidate>| {
                    if surface.get(barrel, name).is_none() {
                        additions.push((barrel, name.to_string(), Arc::clone(candidate)));
                    }
                };
                match edge {
                    Edge::Named { imported, exported } => {
                        if let Some(candidate) = surface.get(target, imported) {
                            publish(exported, candidate);
                        }
                    }
                    Edge::All => {
                        for (name, candidate) in surface.of_module(target) {
                            if name != "default" {
                                publish(name, candidate);
                            }
                        }
                    }
                }
            }
            if additions.is_empty() {
                break;
            }
            for (barrel, name, candidate) in additions {
                surface
                    .barrels
                    .entry(barrel.clone())
                    .or_default()
                    .entry(name)
                    .or_insert(candidate);
            }
        }
        surface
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
        let methods = self
            .methods()
            .iter()
            .map(|(key, candidate)| (format!("method {key:?}"), format!("{candidate:?}")));
        let fields = self
            .class_fields()
            .iter()
            .map(|(key, class)| (format!("field {key:?}"), class.clone()));
        let functions = self.functions.iter().flat_map(|(path, functions)| {
            // One copy of the module's tables is shared by its candidates.
            let tables = functions.values().next().map(|c| {
                debug_assert!(functions.values().all(|other| {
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
            let candidates = functions.iter().map(move |(name, c)| {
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
        methods.chain(fields).chain(functions).collect()
    }
}

/// [`InlinePool::surface`]'s result. A module's own candidate goes before one
/// a barrel edge of it would publish under the same name.
pub(super) struct FunctionSurface<'a> {
    own: &'a BTreeMap<String, ByName>,
    barrels: HashMap<String, ByName>,
}

impl FunctionSurface<'_> {
    fn get(&self, path: &str, name: &str) -> Option<&Arc<FunctionCandidate>> {
        let own = self.own.get(path).and_then(|names| names.get(name));
        own.or_else(|| self.barrels.get(path).and_then(|names| names.get(name)))
    }

    fn of_module(&self, path: &str) -> impl Iterator<Item = (&String, &Arc<FunctionCandidate>)> {
        let own = self.own.get(path).into_iter().flatten();
        own.chain(self.barrels.get(path).into_iter().flatten())
    }
}

impl FunctionCandidates for FunctionSurface<'_> {
    fn candidate(&self, (path, name): &(String, String)) -> Option<&FunctionCandidate> {
        self.get(path, name).map(|candidate| &**candidate)
    }

    fn is_empty(&self) -> bool {
        self.own.is_empty()
    }
}

#[cfg(test)]
#[path = "inline_pool_tests.rs"]
mod tests;
