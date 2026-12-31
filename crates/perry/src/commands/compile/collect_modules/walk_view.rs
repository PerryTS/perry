//! The program state a module's collection reads.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::panic::Location;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use perry_hir::{ModuleKind, PatchedBuiltins, ProtoCensus};
use perry_parser::reads::{self, Digest, Question, digest_of, digest_of_text};
use perry_transform::inline::{
    FunctionCandidate, GrowthStep, MethodCandidate, MethodImport, ProgramGrowth,
};

use super::super::foreign_native_census;
use super::super::is_in_compile_package_dir;
use super::super::module_tdz;
use super::super::native_files::NativeFiles;
use super::super::resolve::{ResolveScope, resolve_import_known};
use super::super::types::CompilationContext;
use super::MAX_CROSS_MODULE_INLINE_PRIOR_MODULES;
use super::assigned_imports::Assigned;
use crate::commands::compile::{NativeAddonModule, NativeLibraryManifest};

type Resolved = Option<(PathBuf, ModuleKind)>;

/// What the modules before this one, in walk order, left in the program. The
/// context itself is private: each method is one thing a module's work may
/// depend on, and notes its answer in the open log ([`perry_parser::reads`]).
#[derive(Clone, Copy)]
pub(crate) struct WalkView<'a> {
    ctx: &'a CompilationContext,
}

/// A question a [`WalkView`] method asked: what it was asked about, and the
/// digest of the method's own read of the context.
struct Asked<K, F> {
    at: &'static Location<'static>,
    key: K,
    answer: F,
}

impl<K, F> Question for Asked<K, F>
where
    K: Debug + Send + Sync,
    F: Fn(&CompilationContext, &K) -> Digest + Send + Sync,
{
    fn name(&self) -> String {
        let file = self.at.file().rsplit('/').next().unwrap_or_default();
        format!("{file}:{} {:?}", self.at.line(), self.key)
    }

    fn again(&self, state: &dyn Any) -> Digest {
        let ctx = state.downcast_ref::<CompilationContext>();
        (self.answer)(ctx.expect("the program state"), &self.key)
    }
}

/// What a module adds to the scope the program's imports resolve in, before
/// it is folded into the program.
#[derive(Clone, Copy)]
pub(super) struct Adds<'b> {
    pub(super) compile_package_dirs: &'b BTreeSet<PathBuf>,
    pub(super) solid_client: bool,
}

impl Adds<'_> {
    pub(super) fn nothing() -> Self {
        static NONE: BTreeSet<PathBuf> = BTreeSet::new();
        Adds {
            compile_package_dirs: &NONE,
            solid_client: false,
        }
    }

    pub(super) fn is_nothing(&self) -> bool {
        self.compile_package_dirs.is_empty() && !self.solid_client
    }
}

fn resolved(
    ctx: &CompilationContext,
    key: &(String, PathBuf),
    importer: &Path,
    adds: Adds<'_>,
) -> Resolved {
    // The answers of the modules before one that changes the conditions are
    // void for it.
    let known = ctx.resolve_cache.get(key).filter(|_| !adds.solid_client);
    known.cloned().unwrap_or_else(|| {
        ResolveScope::of(ctx)
            .with(adds.compile_package_dirs, adds.solid_client)
            .resolve(&key.0, importer)
    })
}

/// The sizes of a collected module's export list.
#[derive(Clone, Debug, Default)]
pub(crate) struct ExportCounts {
    /// Bindings and re-exports of one name, `default` left out.
    pub(crate) named: usize,
    pub(crate) default: usize,
    pub(crate) namespaces: usize,
    /// The specifiers of its `export *` statements.
    pub(crate) stars: Vec<String>,
}

impl<'a> WalkView<'a> {
    pub(crate) fn of(ctx: &'a CompilationContext) -> Self {
        Self { ctx }
    }

    #[track_caller]
    fn note<K, F>(&self, key: K, digest: Digest, answer: F)
    where
        K: Debug + Send + Sync + 'static,
        F: Fn(&CompilationContext, &K) -> Digest + Send + Sync + 'static,
    {
        let at = Location::caller();
        reads::note_state(|| (Arc::new(Asked { at, key, answer }), digest));
    }

    /// A value of the context.
    #[track_caller]
    fn ask<K, T>(
        &self,
        key: K,
        read: fn(&CompilationContext, &K) -> T,
        digest: fn(&T) -> Digest,
    ) -> T
    where
        K: Debug + Send + Sync + 'static,
        T: 'static,
    {
        let value = read(self.ctx, &key);
        if reads::capturing() {
            let answer = digest(&value);
            self.note(key, answer, move |ctx, key| digest(&read(ctx, key)));
        }
        value
    }

    /// A part of the context.
    #[track_caller]
    fn ask_part<K, T>(
        &self,
        key: K,
        read: for<'c> fn(&'c CompilationContext, &K) -> &'c T,
        digest: fn(&T) -> Digest,
    ) -> &'a T
    where
        K: Debug + Send + Sync + 'static,
        T: ?Sized + 'static,
    {
        let value = read(self.ctx, &key);
        if reads::capturing() {
            let answer = digest(value);
            self.note(key, answer, move |ctx, key| digest(read(ctx, key)));
        }
        value
    }

    /// A part the context may not have.
    #[track_caller]
    fn ask_entry<K, T>(
        &self,
        key: K,
        read: for<'c> fn(&'c CompilationContext, &K) -> Option<&'c T>,
        digest: fn(Option<&T>) -> Digest,
    ) -> Option<&'a T>
    where
        K: Debug + Send + Sync + 'static,
        T: 'static,
    {
        let value = read(self.ctx, &key);
        if reads::capturing() {
            let answer = digest(value);
            self.note(key, answer, move |ctx, key| digest(read(ctx, key)));
        }
        value
    }

    /// Is what a module reads recorded in this program?
    pub(super) fn is_recorded(&self) -> bool {
        self.ctx.walk_records.is_some()
    }

    // The finished modules.

    /// How many modules are collected, for progress reports only.
    pub(crate) fn collected(&self) -> usize {
        self.ctx.native_modules.len() + self.ctx.js_modules.len()
    }

    /// The names of the finished modules, for `PERRY_INLINE_DEBUG` only.
    pub(crate) fn finished_names(&self) -> Vec<&'a str> {
        let modules = self.ctx.native_modules.values();
        modules.map(|module| module.name.as_str()).collect()
    }

    pub(crate) fn module_paths(&self) -> Vec<PathBuf> {
        let paths = |ctx: &CompilationContext, _: &_| ctx.native_modules.keys().cloned().collect();
        self.ask((), paths, |paths: &Vec<_>| digest_of(paths))
    }

    /// Where the finished module `from` says its import of `source` leads,
    /// when that module is finished too.
    pub(crate) fn finished_import(&self, from: &Path, source: &str) -> Option<&'a PathBuf> {
        self.ask_entry(
            (from.to_owned(), source.to_owned()),
            |ctx, (from, source)| {
                let modules = &ctx.native_modules;
                let mut imports = modules.get(from)?.imports.iter();
                let path = imports.find_map(|import| {
                    let path = import.resolved_path.as_deref();
                    (import.source == *source).then_some(path).flatten()
                })?;
                let (path, _) = modules.get_key_value(Path::new(path))?;
                Some(path)
            },
            |path| digest_of(&path),
        )
    }

    pub(crate) fn export_counts(&self, path: &Path) -> Option<ExportCounts> {
        let read = |ctx: &CompilationContext, path: &PathBuf| {
            let module = ctx.native_modules.get(path)?;
            let mut counts = ExportCounts::default();
            for export in &module.exports {
                let exported = match export {
                    perry_hir::Export::Named { local, exported } => {
                        if module.is_type_only_export_binding(local) {
                            continue;
                        }
                        exported
                    }
                    perry_hir::Export::ReExport { exported, .. } => exported,
                    perry_hir::Export::NamespaceReExport { .. } => {
                        counts.namespaces += 1;
                        continue;
                    }
                    perry_hir::Export::ExportAll { source } => {
                        counts.stars.push(source.clone());
                        continue;
                    }
                };
                if exported == "default" {
                    counts.default += 1;
                } else {
                    counts.named += 1;
                }
            }
            Some(counts)
        };
        self.ask(path.to_owned(), read, digest_of_text)
    }

    /// May a module take inline candidates from the finished ones?
    pub(crate) fn offers_candidates(&self) -> bool {
        self.ask(
            (),
            |ctx, ()| ctx.native_modules.len() <= MAX_CROSS_MODULE_INLINE_PRIOR_MODULES,
            digest_of,
        )
    }

    /// Is `module`, about to finish, known to be outside every import cycle?
    pub(super) fn is_outside_cycles(&self, path: &Path, module: &perry_hir::Module) -> bool {
        // The module's own edges are as fixed as the module: collecting it
        // asked where they lead.
        self.ask(
            module_tdz::load_edges(self.ctx, path, module),
            module_tdz::is_outside_cycles,
            digest_of,
        )
    }

    // The pool of the finished modules' inline candidates, up to date while
    // `offers_candidates` holds.

    /// The method candidates of the class of this name, by method name.
    pub(super) fn method_candidates(&self, class: &str) -> Vec<(&'a str, &'a MethodCandidate)> {
        let pool = &self.ctx.inline_pool;
        if reads::capturing() {
            let digest =
                |ctx: &CompilationContext, class: &String| ctx.inline_pool.methods_digest(class);
            self.note(class.to_owned(), pool.methods_digest(class), digest);
        }
        pool.method_candidates(class)
    }

    /// The anon-shape classes the method candidates construct.
    pub(super) fn method_shapes(&self) -> &'a BTreeSet<String> {
        self.ask_part((), |ctx, ()| ctx.inline_pool.method_shapes(), digest_of)
    }

    /// The imports the method candidates require.
    pub(super) fn method_imports(&self) -> &'a BTreeSet<MethodImport> {
        self.ask_part((), |ctx, ()| ctx.inline_pool.method_imports(), digest_of)
    }

    pub(super) fn offers_functions(&self) -> bool {
        self.ask((), |ctx, ()| ctx.inline_pool.has_functions(), digest_of)
    }

    /// The function candidate under (module path, exported name).
    pub(super) fn function_candidate(
        &self,
        key: &(String, String),
    ) -> Option<&'a FunctionCandidate> {
        if reads::capturing() {
            let digest = |ctx: &CompilationContext, key: &(String, String)| {
                ctx.inline_pool.function_digest(key)
            };
            self.note(key.clone(), digest(self.ctx, key), digest);
        }
        self.ctx.inline_pool.function_candidate(key)
    }

    /// The cross-module anon-shape class of this content-addressed name.
    pub(super) fn shape_class(&self, name: &str) -> Option<&'a perry_hir::Class> {
        let pool = &self.ctx.inline_pool;
        if reads::capturing() {
            let digest =
                |ctx: &CompilationContext, name: &String| ctx.inline_pool.shape_digest(name);
            self.note(name.to_owned(), pool.shape_digest(name), digest);
        }
        let module = self.ctx.native_modules.get(pool.shape_owner(name)?)?;
        module.classes.iter().rev().find(|class| class.name == name)
    }

    /// Not a question: what the module did with it is ([`Self::note_growth_step`]).
    pub(crate) fn loop_copy_growth(&self) -> ProgramGrowth {
        self.ctx.loop_copy_growth
    }

    /// Would the module make the same `step` from the growth so far?
    pub(crate) fn note_growth_step(&self, step: GrowthStep) {
        self.ask(
            step,
            |ctx, step| ctx.loop_copy_growth.repeats(*step),
            digest_of,
        );
    }

    /// What the program demands of the module at `path`: the exports its
    /// CommonJS wrap spells out, and what the second walk leaves out of it.
    /// The settings of the walk hold both.
    pub(super) fn note_demand(&self, path: &Path) {
        self.ask(
            path.to_owned(),
            |ctx, path| {
                let exports = ctx.cjs_demanded_exports.get(path);
                let plan = ctx.export_demand.plan.as_ref();
                digest_of_text(&(exports, plan.map(|plan| plan.get(path))))
            },
            |digest| *digest,
        );
    }

    /// The assigned exports of the finished module at `path`.
    pub(crate) fn assigned_exports(&self, path: &Path) -> Option<&'a Assigned> {
        self.ask_entry(
            path.to_owned(),
            |ctx, path| ctx.assigned_exports.get(path),
            |assigned| {
                let names = |names: &std::collections::HashSet<String>| {
                    names.iter().cloned().collect::<BTreeSet<_>>()
                };
                digest_of(&assigned.map(|assigned| assigned.as_ref().map(names)))
            },
        )
    }

    pub(crate) fn native_files(&self) -> &'a NativeFiles {
        self.ask_part(
            (),
            |ctx, ()| &ctx.native_files,
            super::super::native_files::digest,
        )
    }

    // What lowering folds against.

    pub(crate) fn patched_builtins(&self) -> &'a PatchedBuiltins {
        self.ask_part((), |ctx, ()| &ctx.patched_builtins, PatchedBuiltins::digest)
    }

    /// Lowering reads the part [`ProtoCensus::lowering_digest`] covers.
    pub(super) fn proto_census(&self) -> &'a ProtoCensus {
        self.ask_part(
            (),
            |ctx, ()| &ctx.proto_census,
            ProtoCensus::lowering_digest,
        )
    }

    /// Was a module lowered against the built-in writes known so far?
    pub(crate) fn has_lowered_modules(&self) -> bool {
        self.ask(
            (),
            |ctx, ()| ctx.patched_builtins_lowered_modules > 0,
            digest_of,
        )
    }

    // CommonJS support.

    pub(crate) fn has_cjs_support_key(&self, key: &str) -> bool {
        self.ask(
            key.to_string(),
            |ctx, key| ctx.cjs_support_keys.contains(key),
            digest_of,
        )
    }

    pub(super) fn cjs_support_path(&self) -> Option<&'a PathBuf> {
        self.ask_entry(
            (),
            |ctx, ()| ctx.cjs_support_path.as_ref(),
            |path| digest_of(&path),
        )
    }

    // Files an importer named.

    pub(crate) fn is_text_loader_asset(&self, path: &Path) -> bool {
        self.ask(
            path.to_owned(),
            |ctx, path| ctx.text_loader_asset_paths.contains(path),
            digest_of,
        )
    }

    pub(crate) fn is_file_loader_asset(&self, path: &Path) -> bool {
        self.ask(
            path.to_owned(),
            |ctx, path| ctx.file_loader_asset_paths.contains(path),
            digest_of,
        )
    }

    pub(crate) fn is_glob_candidate(&self, path: &Path) -> bool {
        self.ask(
            path.to_owned(),
            |ctx, path| ctx.glob_candidate_files.contains(path),
            digest_of,
        )
    }

    pub(crate) fn is_aot_discovered(&self, path: &Path) -> bool {
        self.ask(
            path.to_owned(),
            |ctx, path| ctx.aot_discovered_modules.contains(path),
            digest_of,
        )
    }

    pub(super) fn embedded_assets(&self) -> &'a [(String, PathBuf)] {
        self.ask_part((), |ctx, ()| ctx.embedded_assets.as_slice(), digest_of)
    }

    // How imports resolve.

    /// Where `source` in a module of the folder in `key` leads: the answer an
    /// earlier module got, or a new one in the scope the program has with what
    /// the asking module `adds`. Whoever uses the answer notes it
    /// ([`Self::note_import`]): that question covers the files read here, so
    /// it does not matter which module is the first to resolve an edge.
    pub(super) fn look_up(
        &self,
        key: &(String, PathBuf),
        importer: &Path,
        adds: Adds<'_>,
    ) -> Resolved {
        reads::within_question(|| resolved(self.ctx, key, importer, adds))
    }

    /// The module rests on `answer`, which [`Self::look_up`] gave.
    pub(super) fn note_import(
        &self,
        key: &(String, PathBuf),
        importer: &Path,
        adds: Adds<'_>,
        answer: &Resolved,
    ) {
        type Edge = (
            (String, PathBuf),
            PathBuf,
            Option<(BTreeSet<PathBuf>, bool)>,
        );
        if !reads::capturing() {
            return;
        }
        let own =
            (!adds.is_nothing()).then(|| (adds.compile_package_dirs.clone(), adds.solid_client));
        let edge: Edge = (key.clone(), importer.to_owned(), own);
        self.note(edge, digest_of_text(answer), |ctx, (key, importer, own)| {
            let adds = match own {
                Some((dirs, solid)) => Adds {
                    compile_package_dirs: dirs,
                    solid_client: *solid,
                },
                None => Adds::nothing(),
            };
            digest_of_text(&resolved(ctx, key, importer, adds))
        });
    }

    /// Where `source` in the finished module at `importer` leads, for a check of
    /// the walked program. The files a new answer reads are part of this
    /// question.
    pub(crate) fn leads_to(&self, source: &str, importer: &Path) -> Resolved {
        self.ask(
            (source.to_owned(), importer.to_owned()),
            |ctx, (source, importer)| {
                reads::within_question(|| resolve_import_known(source, importer, ctx))
            },
            digest_of_text,
        )
    }

    /// The exports of CommonJS modules the program demands so far.
    pub(crate) fn cjs_demanded_exports(&self) -> &'a BTreeMap<PathBuf, BTreeSet<String>> {
        self.ask_part((), |ctx, ()| &ctx.cjs_demanded_exports, digest_of)
    }

    /// The answer an earlier module got.
    pub(super) fn known_import(&self, key: &(String, PathBuf)) -> Option<&'a Resolved> {
        self.ask_entry(
            key.clone(),
            |ctx, key| ctx.resolve_cache.get(key),
            |known| digest_of_text(&known),
        )
    }

    /// Every folder an earlier module resolved `source` from, with the file
    /// it led to.
    pub(super) fn known_imports_of(&self, source: &str) -> Vec<(PathBuf, PathBuf)> {
        self.ask(
            source.to_owned(),
            |ctx, source| {
                let known = ctx.resolve_cache.iter();
                let known = known.filter(|((specifier, _), _)| specifier == source);
                let found = known.filter_map(|((_, base), resolved)| {
                    Some((base.clone(), resolved.as_ref()?.0.clone()))
                });
                found.collect()
            },
            |known| {
                let mut known = known.clone();
                known.sort();
                digest_of(&known)
            },
        )
    }

    pub(super) fn solid_client(&self) -> bool {
        self.ask((), |ctx, ()| ctx.solid_client, digest_of)
    }

    pub(crate) fn compile_package_dirs(&self) -> &'a BTreeSet<PathBuf> {
        self.ask_part((), |ctx, ()| &ctx.compile_package_dirs, digest_of)
    }

    pub(crate) fn is_compile_package_dir(&self, dir: &Path) -> bool {
        self.ask(
            dir.to_owned(),
            |ctx, dir| ctx.compile_package_dirs.contains(dir),
            digest_of,
        )
    }

    /// Is the file at `path` part of a compiled package reached so far?
    pub(crate) fn is_in_compile_package_dir(&self, path: &Path) -> bool {
        self.ask(
            path.to_owned(),
            |ctx, path| is_in_compile_package_dir(path, &ctx.compile_package_dirs),
            digest_of,
        )
    }

    // Native code.

    pub(crate) fn native_libraries(&self) -> &'a [NativeLibraryManifest] {
        self.ask_part(
            (),
            |ctx, ()| ctx.native_libraries.as_slice(),
            digest_of_text,
        )
    }

    pub(super) fn native_addons(&self) -> &'a BTreeMap<String, NativeAddonModule> {
        self.ask_part((), |ctx, ()| &ctx.native_addons, digest_of_text)
    }

    pub(super) fn links_foreign_native_code(&self) -> bool {
        self.ask(
            (),
            |ctx, ()| foreign_native_census::links_foreign_native_code(ctx),
            digest_of,
        )
    }

    pub(crate) fn native_addon_wrapper_roots(&self) -> &'a BTreeSet<PathBuf> {
        self.ask_part((), |ctx, ()| &ctx.native_addon_wrapper_roots, digest_of)
    }

    /// Roots of the compiled packages already checked for native addons.
    pub(crate) fn checked_native_addon_roots(&self) -> BTreeSet<PathBuf> {
        let read = |ctx: &CompilationContext, _: &()| {
            let roots = &ctx.checked_compile_package_native_addon_roots;
            roots.iter().cloned().collect()
        };
        self.ask((), read, |roots: &BTreeSet<_>| digest_of(roots))
    }

    pub(super) fn is_checked_native_addon_root(&self, root: &Path) -> bool {
        self.ask(
            root.to_owned(),
            |ctx, root| {
                ctx.checked_compile_package_native_addon_roots
                    .contains(root)
            },
            digest_of,
        )
    }
}
