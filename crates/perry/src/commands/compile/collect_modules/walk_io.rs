//! What collecting one module reads and writes.
//!
//! The driver (`walk`) gives every module it enters or finishes a
//! [`ModuleWalk`]. The module's work writes into its [`Contribution`] and
//! never into the program state; the driver then folds the contribution into
//! the [`CompilationContext`] with [`Contribution::absorb`], the only place
//! that does so.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use perry_hir::PatchedBuiltins;
use perry_hir::lowering_notes::{self, LoweringNotes};
use perry_hir::realm_reach::RealmReach;
use perry_hir::{ClassIds, ModuleKind};
use perry_parser::reads::{self, Evidence};

use super::super::export_demand;
use super::super::foreign_native_census;
use super::super::native_files::NativeFiles;
use super::super::resolve;
use super::super::types::{CjsWrapDebugSource, CompilationContext, JsModule};
use super::assigned_imports::Assigned;
use super::record;
use super::reexport_prune::{self, scan::Scanner};
use super::walk_config::WalkConfig;
use super::walk_view::{Adds, WalkView};
use super::worker_url::WorkerUrlCandidate;
use crate::commands::compile::{NativeAddonModule, NativeLibraryManifest};
use crate::commands::typecheck::TsGoClient;

type ResolveKey = (String, PathBuf);
type Resolved = Option<(PathBuf, ModuleKind)>;

/// How the imports a finding rests on resolved, and the files noted on the way.
/// A finding belongs to no module: each that uses it asks these questions
/// itself, in the scope it has ([`ModuleWalk::add_resolved`]).
#[derive(Default)]
pub(super) struct ResolvedImports {
    /// By edge and importer.
    own: BTreeMap<(ResolveKey, PathBuf), Resolved>,
    inputs: BTreeSet<PathBuf>,
    /// Those of the findings this one was made from.
    parts: Vec<Arc<ResolvedImports>>,
    /// The questions of `own` and `parts` for a module that adds nothing to
    /// the scope.
    questions: Evidence,
}

impl ResolvedImports {
    /// Visit this and all it was made from once.
    fn each<'r>(&'r self, seen: &mut HashSet<*const Self>, visit: &mut impl FnMut(&'r Self)) {
        if seen.insert(self) {
            visit(self);
            for part in &self.parts {
                part.each(seen, visit);
            }
        }
    }
}

/// The work of one module: all it can read of the program, and what it wrote.
///
/// `config` and `view` hold the program as the modules before this one left
/// it. A field the module may read after it wrote it is read through a method
/// here, which looks at `view` and `out`.
pub(crate) struct ModuleWalk<'a> {
    pub(crate) config: WalkConfig<'a>,
    pub(crate) view: WalkView<'a>,
    pub(crate) out: Contribution,
    /// The program's class numbering.
    pub(crate) class_ids: ClassIds,
    /// The type checker process, when the program is compiled with one.
    pub(crate) type_checker: Option<TsGoClient>,
    /// Would the same answers give the same outcome? Not where the work ran
    /// code of the program.
    pub(crate) repeatable: bool,
    /// What the part of the work resolves whose finding is kept.
    resolved_part: Option<ResolvedImports>,
    /// The answers such parts got, which this module has not noted yet.
    found_imports: HashMap<ResolveKey, Resolved>,
    reexport_scan: Scanner,
}

impl<'a> ModuleWalk<'a> {
    /// Embedded assets in registration order.
    pub(crate) fn embedded_assets(&self) -> impl Iterator<Item = &(String, PathBuf)> {
        self.view
            .embedded_assets()
            .iter()
            .chain(&self.out.embedded_assets)
    }

    pub(crate) fn has_native_library(&self, module: &str) -> bool {
        self.view
            .native_libraries()
            .iter()
            .chain(&self.out.native_libraries)
            .any(|library| library.module == module)
    }

    pub(crate) fn cjs_support_path(&self) -> Option<&PathBuf> {
        self.out
            .cjs_support_path
            .as_ref()
            .or(self.view.cjs_support_path())
    }

    /// The program so far, this module included, links foreign native code.
    pub(crate) fn links_foreign_native_code(&self) -> bool {
        self.view.links_foreign_native_code()
            || !self.out.native_addons.is_empty()
            || !self.out.native_libraries.is_empty()
    }

    pub(crate) fn has_native_addon_of(&self, package: &str) -> bool {
        self.view
            .native_addons()
            .values()
            .chain(self.out.native_addons.values())
            .any(|addon| addon.package == package)
    }

    /// Package roots of the allowlisted Node-API wrappers reached so far, in
    /// path order.
    pub(crate) fn native_addon_wrapper_roots(&self) -> BTreeSet<&PathBuf> {
        self.view
            .native_addon_wrapper_roots()
            .union(&self.out.native_addon_wrapper_roots)
            .collect()
    }

    /// Where `source` in the module at `importer` leads.
    pub(crate) fn resolve_import(&mut self, source: &str, importer: &Path) -> Resolved {
        if let Some(generated) =
            resolve::generated_asset_module(source, self.config.generated_asset_modules)
        {
            return Some(generated);
        }
        let key = resolve::resolve_cache_key(source, importer);
        let noted = self.out.resolve_cache.get(&key);
        let known = noted.or_else(|| self.found_imports.get(&key)).cloned();
        let is_noted = noted.is_some();
        let resolved = known.unwrap_or_else(|| self.view.look_up(&key, importer, self.out.adds()));
        if let Some(part) = &mut self.resolved_part {
            // Whoever uses the finding rests on this answer, this module too:
            // it is noted with the finding, also where it was known before.
            if !is_noted {
                self.found_imports.insert(key.clone(), resolved.clone());
            }
            let edge = (key, importer.to_owned());
            part.own.insert(edge, resolved.clone());
        } else if !is_noted {
            let adds = self.out.adds();
            self.view.note_import(&key, importer, adds, &resolved);
            self.out.resolve_cache.insert(key, resolved.clone());
        }
        resolved
    }

    /// What is resolved from here on up to [`Self::end_resolved`] is part of a
    /// finding, not of this module's own work.
    pub(super) fn begin_resolved(&mut self) -> Option<ResolvedImports> {
        self.resolved_part.replace(ResolvedImports::default())
    }

    pub(super) fn end_resolved(&mut self, before: Option<ResolvedImports>) -> ResolvedImports {
        let part = std::mem::replace(&mut self.resolved_part, before);
        let mut part = part.unwrap_or_default();
        let ((), questions) = Evidence::of(true, || {
            for ((key, importer), found) in &part.own {
                let adds = Adds::nothing();
                self.view.note_import(key, importer, adds, found);
            }
            part.parts.iter().for_each(|part| part.questions.note());
        });
        part.questions = questions;
        part
    }

    /// This module, or the finding it is making, uses a finding that rests on
    /// `resolved`.
    pub(super) fn add_resolved(&mut self, resolved: &Arc<ResolvedImports>) {
        if let Some(part) = &mut self.resolved_part {
            part.parts.push(Arc::clone(resolved));
            return;
        }
        if self.out.adds().is_nothing() {
            resolved.questions.note();
        }
        let mut found = BTreeMap::new();
        resolved.each(&mut HashSet::new(), &mut |part| {
            found.extend(&part.own);
            let inputs = part.inputs.iter().cloned();
            self.out.resolve_inputs.extend(inputs);
        });
        found.retain(|(key, _), _| !self.out.resolve_cache.contains_key(key));
        for ((key, importer), found) in found {
            let adds = self.out.adds();
            if !adds.is_nothing() {
                self.view.note_import(key, importer, adds, found);
            }
            let known = self.out.resolve_cache.entry(key.clone());
            known.or_insert_with(|| found.clone());
        }
    }

    /// The build depends on the file at `path`, which it may leave out.
    pub(super) fn add_resolve_input(&mut self, path: &Path) {
        self.out.resolve_inputs.insert(path.to_owned());
        if let Some(part) = &mut self.resolved_part {
            part.inputs.insert(path.to_owned());
        }
    }

    /// The answer an earlier [`Self::resolve_import`] of the walk gave.
    pub(crate) fn resolved_import(&self, key: &ResolveKey) -> Option<&Resolved> {
        let known = self.out.resolve_cache.get(key);
        // The answers of the modules before this one are void once this
        // module changes the conditions.
        let of_program = || match self.out.solid_client {
            true => None,
            false => self.view.known_import(key),
        };
        known.or_else(of_program)
    }

    /// The folders such an answer for `source` was given for, with the file
    /// it led to.
    pub(crate) fn resolved_imports_of(&self, source: &str) -> Vec<(PathBuf, PathBuf)> {
        let own = self.out.resolve_cache.iter();
        let own = own.filter(|((specifier, _), _)| specifier == source);
        let own = own
            .filter_map(|((_, base), resolved)| Some((base.clone(), resolved.as_ref()?.0.clone())));
        let mut known: Vec<_> = own.collect();
        if !self.out.solid_client {
            known.extend(self.view.known_imports_of(source));
        }
        known
    }

    /// Solid JSX is compiled for the client: so is every `solid-js` import.
    pub(crate) fn use_solid_client(&mut self) {
        if !self.view.solid_client() && !self.out.solid_client {
            self.out.solid_client = true;
            self.out.resolve_cache.clear();
            self.found_imports.clear();
        }
    }

    /// Roots of the compiled packages reached so far.
    pub(crate) fn compile_package_dirs(&self) -> impl Iterator<Item = &PathBuf> {
        let program = self.view.compile_package_dirs().iter();
        program.chain(&self.out.compile_package_dirs)
    }

    pub(crate) fn add_compile_package_dir(&mut self, dir: &Path) {
        if !self.view.is_compile_package_dir(dir) {
            self.out.compile_package_dirs.insert(dir.to_path_buf());
        }
    }

    /// Make the prototype writes of the program so far, this module included,
    /// the ones lowering reads. True when an answer changed that a module was
    /// lowered against.
    pub(crate) fn install_proto_census(&self) -> bool {
        let has_lowered = self.view.has_lowered_modules();
        if has_lowered {
            record::note_installed_census();
        }
        let changed = foreign_native_census::install_for_lowering(
            self.view.proto_census(),
            &self.out.proto_census,
            self.links_foreign_native_code(),
        );
        changed && has_lowered
    }

    /// Note that `root` is checked for native addons; false when it was.
    pub(crate) fn check_native_addon_root(&mut self, root: &Path) -> bool {
        !self.view.is_checked_native_addon_root(root)
            && self
                .out
                .checked_compile_package_native_addon_roots
                .insert(root.to_path_buf())
    }

    /// Run `work` outside a module, folding what it writes when it ends.
    pub(crate) fn run<R>(
        ctx: &mut CompilationContext,
        work: impl FnOnce(&mut ModuleWalk<'_>) -> R,
    ) -> R {
        Self::run_counting(ctx, None, &ClassIds::sequential(1), work)
    }

    /// Run `work`, whose classes take their ids from `class_ids`, and
    /// fold what it writes when it ends.
    ///
    /// `of` names the module the work is for. Its record joins the program's
    /// ([`record`]) when the program is recorded.
    pub(crate) fn run_counting<R>(
        ctx: &mut CompilationContext,
        of: Option<(record::Stage, &Path)>,
        class_ids: &ClassIds,
        work: impl FnOnce(&mut ModuleWalk<'_>) -> R,
    ) -> R {
        // Read ahead and grown on demand, not program state.
        let mut reexport_scan = std::mem::take(&mut ctx.reexport_pruner.scan);
        if let Some(records) = ctx.walk_records.as_deref_mut() {
            match records.is_apart() {
                true if of.is_some() => reexport_scan = Scanner::default(),
                true => {}
                false => reexport_scan.lent = Some(std::mem::take(&mut records.texts)),
            }
        }
        let type_checker = ctx.type_checker.take();
        let mut unit = ModuleWalk {
            config: WalkConfig::of(ctx),
            view: WalkView::of(ctx),
            out: Contribution::default(),
            class_ids: class_ids.clone(),
            type_checker,
            repeatable: true,
            resolved_part: None,
            found_imports: HashMap::new(),
            reexport_scan,
        };
        let given = class_ids.given();
        lowering_notes::begin_module();
        let (result, log) = match unit.view.is_recorded() {
            true => {
                let (result, log) = reads::capture(|| work(&mut unit));
                (result, Some(log))
            }
            false => (work(&mut unit), None),
        };
        unit.out.lowering_notes = lowering_notes::end_module();
        let ModuleWalk {
            out,
            type_checker,
            repeatable,
            mut reexport_scan,
            ..
        } = unit;
        if let Some((records, texts)) = ctx.walk_records.as_mut().zip(reexport_scan.lent.take()) {
            records.texts = texts;
        }
        ctx.type_checker = type_checker;
        ctx.reexport_pruner.scan = reexport_scan;
        match log {
            Some(log) => {
                let class_ids = class_ids.taken_since(given);
                record::absorb(ctx, of, log, out, class_ids, repeatable);
            }
            None => out.absorb(ctx),
        }
        result
    }

    /// Run `work` with the re-export scanner beside the module.
    pub(super) fn with_reexport_scan<R>(
        &mut self,
        work: impl FnOnce(&mut Scanner, &mut Self) -> R,
    ) -> R {
        let mut scan = std::mem::take(&mut self.reexport_scan);
        let result = work(&mut scan, self);
        self.reexport_scan = scan;
        result
    }
}

/// The module a stage finished, on its way into the program.
#[derive(Clone)]
pub(crate) struct FinishedModule(pub(crate) PathBuf, pub(crate) perry_hir::Module);

/// No two are known to be equal: a record holds the module beside the
/// contribution, and compares it there.
impl PartialEq for FinishedModule {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

/// Everything collecting one module adds to the program state.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Contribution {
    // Program requirements: a flag, once set, stays set.
    pub(crate) needs_ui: bool,
    pub(crate) needs_plugins: bool,
    pub(crate) needs_stdlib: bool,
    pub(crate) needs_thread: bool,
    pub(crate) uses_dns: bool,
    pub(crate) uses_worker_threads: bool,
    pub(crate) uses_data_url_dynamic_import: bool,
    pub(crate) uses_dynamic_import_options: bool,
    pub(crate) has_build_time_execution: bool,
    pub(crate) native_module_imports: BTreeSet<String>,
    pub(crate) possible_events_loads: BTreeSet<PathBuf>,
    pub(crate) computed_loads: BTreeSet<PathBuf>,
    pub(crate) stdlib_uses: BTreeMap<PathBuf, BTreeSet<perry_hir::stdlib_reach::StdlibUse>>,
    pub(crate) free_texts: BTreeSet<String>,
    pub(crate) realm_reach: RealmReach,

    // Facts about this module and the files it names.
    pub(crate) js_modules: BTreeMap<String, JsModule>,
    pub(crate) js_runtime_importers: Vec<PathBuf>,
    pub(crate) declaration_sidecars: BTreeMap<PathBuf, PathBuf>,
    pub(crate) cjs_wrap_debug_sources: HashMap<PathBuf, CjsWrapDebugSource>,
    pub(crate) glob_candidate_files: HashSet<PathBuf>,
    pub(crate) text_loader_asset_paths: HashSet<PathBuf>,
    pub(crate) worker_url_candidates: Vec<WorkerUrlCandidate>,

    // Assets, native libraries and paths the module names.
    pub(crate) embedded_assets: Vec<(String, PathBuf)>,
    pub(crate) file_loader_asset_paths: HashSet<PathBuf>,
    pub(crate) aot_discovered_modules: HashSet<PathBuf>,
    pub(crate) native_libraries: Vec<NativeLibraryManifest>,
    pub(crate) cjs_support_path: Option<PathBuf>,

    // How imports resolve.
    /// This module is the first with Solid JSX for the client. Answers given
    /// before it are void.
    solid_client: bool,
    /// Only roots the program does not have.
    compile_package_dirs: BTreeSet<PathBuf>,
    resolve_cache: HashMap<ResolveKey, Resolved>,
    pub(crate) resolve_inputs: BTreeSet<PathBuf>,

    // Node-API addons.
    pub(crate) native_addons: BTreeMap<String, NativeAddonModule>,
    pub(crate) native_addon_wrapper_roots: BTreeSet<PathBuf>,
    pub(crate) checked_compile_package_native_addon_roots: HashSet<PathBuf>,

    // The program tables the module enters.
    pub(crate) export_demand: export_demand::Recorded,
    /// What the module's imports demand of their targets, and its re-exports.
    pub(crate) import_demands: Vec<(PathBuf, reexport_prune::Demand)>,
    pub(crate) reexports: Vec<reexport_prune::Edge>,
    pub(crate) proto_census: perry_hir::ProtoCensus,
    pub(crate) native_files: NativeFiles,
    pub(crate) cjs_support_keys: Vec<String>,
    pub(crate) loop_copy_growth: Option<perry_transform::inline::GrowthStep>,
    pub(crate) finished: Option<FinishedModule>,
    pub(crate) assigned_exports: Option<(PathBuf, Assigned)>,

    // What lowering saw. `patched_builtins` is the whole set after this
    // module's scan: the scan's result depends on the set before it.
    pub(crate) patched_builtins: Option<Arc<PatchedBuiltins>>,
    pub(crate) patched_builtins_lowered_modules: usize,
    pub(crate) patched_builtins_grew_after_lower: bool,
    /// The module was lowered without Bun's names on `import.meta` and may
    /// have read one.
    pub(crate) import_meta_bun_names_missed: bool,

    /// What lowering and the transforms noted in `perry_hir`.
    lowering_notes: LoweringNotes,

    // Diagnostics settled after the walk.
    pub(crate) unresolved_imports: BTreeSet<(String, PathBuf)>,
    pub(crate) partial_binding_autoprefers: BTreeSet<String>,
    pub(crate) deferred_refusals: Vec<perry_hir::DeferredRefusal>,
}

impl Contribution {
    /// What the module adds to the scope imports resolve in.
    fn adds(&self) -> Adds<'_> {
        Adds {
            compile_package_dirs: &self.compile_package_dirs,
            solid_client: self.solid_client,
        }
    }

    /// Can a later build take these writes from a record? Not those of build
    /// steps and native code, whose own files no question covers.
    pub(super) fn is_repeatable(&self) -> bool {
        !self.has_build_time_execution
            && self.native_addons.is_empty()
            && self.native_libraries.is_empty()
    }

    /// Was the module lowered, against the prototype writes known then?
    pub(super) fn has_lowered(&self) -> bool {
        self.patched_builtins_lowered_modules > 0
    }

    /// Fold one module's writes into the program state. The pattern names
    /// every field, so a new one cannot be left out.
    pub(crate) fn absorb(self, ctx: &mut CompilationContext) {
        let Self {
            needs_ui,
            needs_plugins,
            needs_stdlib,
            needs_thread,
            uses_dns,
            uses_worker_threads,
            uses_data_url_dynamic_import,
            uses_dynamic_import_options,
            has_build_time_execution,
            native_module_imports,
            possible_events_loads,
            computed_loads,
            stdlib_uses,
            free_texts,
            realm_reach,
            js_modules,
            js_runtime_importers,
            declaration_sidecars,
            cjs_wrap_debug_sources,
            glob_candidate_files,
            text_loader_asset_paths,
            worker_url_candidates,
            embedded_assets,
            file_loader_asset_paths,
            aot_discovered_modules,
            native_libraries,
            cjs_support_path,
            solid_client,
            compile_package_dirs,
            resolve_cache,
            resolve_inputs,
            native_addons,
            native_addon_wrapper_roots,
            checked_compile_package_native_addon_roots,
            export_demand,
            import_demands,
            reexports,
            proto_census,
            native_files,
            cjs_support_keys,
            loop_copy_growth,
            finished,
            assigned_exports,
            lowering_notes,
            patched_builtins,
            patched_builtins_lowered_modules,
            patched_builtins_grew_after_lower,
            import_meta_bun_names_missed,
            unresolved_imports,
            partial_binding_autoprefers,
            deferred_refusals,
        } = self;
        ctx.needs_ui |= needs_ui;
        ctx.needs_plugins |= needs_plugins;
        ctx.needs_stdlib |= needs_stdlib;
        ctx.needs_thread |= needs_thread;
        ctx.uses_dns |= uses_dns;
        ctx.uses_worker_threads |= uses_worker_threads;
        ctx.uses_data_url_dynamic_import |= uses_data_url_dynamic_import;
        ctx.uses_dynamic_import_options |= uses_dynamic_import_options;
        ctx.has_build_time_execution |= has_build_time_execution;
        ctx.native_module_imports.extend(native_module_imports);
        ctx.possible_events_loads.extend(possible_events_loads);
        ctx.computed_loads.extend(computed_loads);
        ctx.stdlib_uses.extend(stdlib_uses);
        ctx.free_texts.extend(free_texts);
        ctx.realm_reach.merge(&realm_reach);
        ctx.js_modules.extend(js_modules);
        for importer in js_runtime_importers {
            if !ctx.js_runtime_importers.contains(&importer) {
                ctx.js_runtime_importers.push(importer);
            }
        }
        ctx.declaration_sidecars.extend(declaration_sidecars);
        ctx.cjs_wrap_debug_sources.extend(cjs_wrap_debug_sources);
        ctx.glob_candidate_files.extend(glob_candidate_files);
        ctx.text_loader_asset_paths.extend(text_loader_asset_paths);
        ctx.worker_url_candidates.extend(worker_url_candidates);
        ctx.embedded_assets.extend(embedded_assets);
        ctx.file_loader_asset_paths.extend(file_loader_asset_paths);
        ctx.aot_discovered_modules.extend(aot_discovered_modules);
        ctx.native_libraries.extend(native_libraries);
        if cjs_support_path.is_some() {
            ctx.cjs_support_path = cjs_support_path;
        }
        if solid_client {
            ctx.solid_client = true;
            ctx.solid_client_recollect = true;
            ctx.resolve_cache.clear();
        }
        ctx.compile_package_dirs.extend(compile_package_dirs);
        ctx.resolve_cache.extend(resolve_cache);
        ctx.resolve_inputs.extend(resolve_inputs);
        for (id, addon) in native_addons {
            ctx.native_addons.entry(id).or_insert(addon);
        }
        ctx.native_addon_wrapper_roots
            .extend(native_addon_wrapper_roots);
        ctx.checked_compile_package_native_addon_roots
            .extend(checked_compile_package_native_addon_roots);
        ctx.export_demand.absorb(export_demand);
        ctx.reexport_pruner.enter(import_demands, reexports);
        ctx.proto_census.absorb(proto_census);
        ctx.native_files.extend(native_files);
        ctx.cjs_support_keys.extend(cjs_support_keys);
        if let Some(step) = loop_copy_growth {
            ctx.loop_copy_growth = ctx.loop_copy_growth.then(step);
        }
        if let Some(FinishedModule(path, module)) = finished {
            ctx.native_modules.insert(path, module);
        }
        ctx.assigned_exports.extend(assigned_exports);
        lowering_notes.install();
        if let Some(patched) = patched_builtins {
            ctx.patched_builtins = Arc::unwrap_or_clone(patched);
        }
        ctx.patched_builtins_lowered_modules += patched_builtins_lowered_modules;
        ctx.patched_builtins_grew_after_lower |= patched_builtins_grew_after_lower;
        ctx.import_meta_bun_names_missed |= import_meta_bun_names_missed;
        ctx.unresolved_imports.extend(unresolved_imports);
        ctx.partial_binding_autoprefers
            .extend(partial_binding_autoprefers);
        ctx.deferred_refusals.extend(deferred_refusals);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_reads_its_own_writes_and_the_program_sees_them_once_absorbed() {
        let mut ctx = CompilationContext::new(PathBuf::from("/program"));
        ctx.embedded_assets.push(("a".into(), "/a".into()));
        ctx.checked_compile_package_native_addon_roots
            .insert("/checked".into());

        ModuleWalk::run(&mut ctx, |unit| {
            unit.out.embedded_assets.push(("b".into(), "/b".into()));
            unit.out.cjs_support_path = Some("/support".into());
            assert!(!unit.check_native_addon_root(Path::new("/checked")));
            assert!(unit.check_native_addon_root(Path::new("/new")));
            assert!(!unit.check_native_addon_root(Path::new("/new")));
            let names: Vec<_> = unit.embedded_assets().map(|(name, _)| name).collect();
            assert_eq!(names, ["a", "b"]);
            assert_eq!(unit.cjs_support_path(), Some(&PathBuf::from("/support")));
            assert_eq!(unit.view.embedded_assets().len(), 1);
        });
        assert_eq!(ctx.embedded_assets.len(), 2);
        assert_eq!(ctx.cjs_support_path, Some("/support".into()));
    }

    #[test]
    fn a_failed_module_keeps_its_writes() {
        let mut ctx = CompilationContext::new(PathBuf::from("/program"));
        let result: Result<(), ()> = ModuleWalk::run(&mut ctx, |walk| {
            walk.out.needs_stdlib = true;
            Err(())
        });
        assert!(result.is_err());
        assert!(ctx.needs_stdlib);
    }
}
