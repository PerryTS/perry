//! Per-module `CompileOptions` preparation: the import routes, imported
//! classes and program-wide tables one module's codegen reads.

use super::imported_classes::{
    collect_named_class_refs, imported_class_from_hir, imported_object_literal_from_capability,
    proven_this_methods_for_import,
};
use super::*;

mod cjs_class_refs;
mod class_closure;
mod compile_options;
mod import_routes;
mod init_inputs;

/// The program-wide tables `prepare_module` reads, borrowed from the
/// orchestrator for the length of both preparation passes.
pub(super) struct ModuleOptionsEnv<'a> {
    pub(super) all_module_export_origin_names: &'a BTreeMap<String, BTreeMap<String, String>>,
    pub(super) all_module_exports: &'a BTreeMap<String, BTreeMap<String, String>>,
    pub(super) all_type_aliases: &'a std::sync::Arc<perry_codegen::TypeAliases>,
    pub(super) args: &'a CompileArgs,
    pub(super) bundled_extensions: &'a Vec<(PathBuf, String)>,
    pub(super) cjs_namespace_paths: &'a HashSet<PathBuf>,
    pub(super) class_canonical_path: &'a HashMap<usize, String>,
    pub(super) class_proven_this_methods: &'a HashMap<usize, Vec<String>>,
    pub(super) class_proven_this_tower_methods: &'a HashMap<usize, Vec<String>>,
    pub(super) compiled_features: &'a Vec<String>,
    pub(super) ctx: &'a CompilationContext,
    pub(super) edges: super::super::resolve::edges::Edges<'a>,
    pub(super) namespace_starts: super::super::resolve::edges::ReexportEnds,
    pub(super) deferred_namespace_export_targets: &'a HashMap<(String, String), PathBuf>,
    pub(super) deferred_readiness: &'a HashMap<PathBuf, Vec<String>>,
    pub(super) disable_buffer_fast_path: bool,
    pub(super) dyn_target_paths: &'a HashSet<PathBuf>,
    pub(super) entry_path: &'a PathBuf,
    pub(super) exported_classes: &'a BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) exported_enums: &'a BTreeMap<(String, String), Vec<(String, perry_hir::EnumValue)>>,
    pub(super) exported_func_has_rest: &'a BTreeMap<(String, String), bool>,
    pub(super) exported_func_param_counts: &'a BTreeMap<(String, String), usize>,
    pub(super) exported_func_return_types: &'a BTreeMap<(String, String), perry_hir::types::Type>,
    pub(super) exported_func_synthetic_arguments: &'a BTreeSet<(String, String)>,
    pub(super) exported_func_rest_and_arguments: &'a BTreeSet<(String, String)>,
    pub(super) exported_func_receivers:
        &'a BTreeMap<(String, String), perry_codegen::ExportReceiver>,
    pub(super) exported_object_literals:
        &'a BTreeMap<(String, String), perry_codegen::ExportedObjectLiteralCapability>,
    pub(super) exported_return_shapes: &'a BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) exported_var_names: &'a BTreeSet<(String, String)>,
    pub(super) exported_append_names: &'a BTreeSet<(String, String)>,
    pub(super) ffi_functions: &'a Vec<(
        String,
        Vec<perry_api_manifest::NativeAbiType>,
        perry_api_manifest::NativeAbiType,
    )>,
    pub(super) gc_effects: &'a std::sync::Arc<perry_codegen::GcEffects>,
    pub(super) i18n_snapshot: &'a Option<
        std::sync::Arc<(
            Vec<String>,
            usize,
            usize,
            Vec<String>,
            usize,
            Vec<(String, String)>,
        )>,
    >,
    pub(super) js_module_specifiers: &'a Vec<String>,
    /// Empty when no module of the program has top-level await.
    pub(super) modules_reaching_tla: &'a HashSet<PathBuf>,
    pub(super) namespace_reexport_targets: &'a HashMap<String, BTreeMap<String, PathBuf>>,
    pub(super) native_module_paths_by_prefix: &'a HashMap<String, PathBuf>,
    pub(super) native_provider_installs: &'a Vec<String>,
    pub(super) non_entry_module_names: &'a Vec<String>,
    pub(super) object_literal_method_candidates:
        &'a std::sync::Arc<HashMap<String, Vec<perry_codegen::ObjectLiteralMethodCandidate>>>,
    pub(super) opt_report_format: Option<OptReportFormat>,
    pub(super) per_module_dyn_import_targets: &'a HashMap<PathBuf, HashMap<String, String>>,
    pub(super) per_module_namespace_entries:
        &'a HashMap<PathBuf, Vec<perry_codegen::NamespaceEntry>>,
    pub(super) program_deferred_module_prefixes: &'a std::sync::Arc<HashSet<String>>,
    pub(super) program_has_thread_agents: bool,
    pub(super) program_has_worker: bool,
    pub(super) program_is_synchronous: bool,
    pub(super) program_may_register_loader_hooks: bool,
    pub(super) target: &'a Option<String>,
    pub(super) thread_literal_module_prefixes: &'a Vec<String>,
    pub(super) verify_native_regions: bool,
}

fn prepare_module(
    env: &ModuleOptionsEnv<'_>,
    path: &PathBuf,
    hir_module: &perry_hir::Module,
) -> Result<perry_codegen::CompileOptions, String> {
    let ModuleOptionsEnv { entry_path, .. } = *env;
    let is_entry = path == entry_path;
    let init = init_inputs::collect(env, path, hir_module, is_entry);
    let mut routes = import_routes::collect(env, hir_module)?;
    cjs_class_refs::add(env, hir_module, &mut routes.imported_classes);

    class_closure::close(env, hir_module, &mut routes.imported_classes);

    if env.args.native_class_id_start.is_some()
        && routes
            .imported_classes
            .iter()
            .any(|class| class.source_class_id.is_none())
    {
        return Err("Native class image import is missing source class identity".to_string());
    }

    compile_options::build(env, path, is_entry, init, routes)
}

/// The options of each module, prepared once from the finished program. The
/// passes up to module codegen read them here, and [`prepare_all`] completes
/// them. A module whose options cannot be prepared fails the first pass that
/// asks for them.
pub(super) struct PreparedOptions(BTreeMap<PathBuf, Result<perry_codegen::CompileOptions, String>>);

impl PreparedOptions {
    pub(super) fn of(env: &ModuleOptionsEnv<'_>, module_pool: &rayon::ThreadPool) -> Self {
        let modules = env.ctx.native_modules.shared();
        let prepare = |(path, module): (&PathBuf, &std::sync::Arc<perry_hir::Module>)| {
            (path.clone(), prepare_module(env, path, module))
        };
        Self(module_pool.install(|| modules.par_iter().map(prepare).collect()))
    }

    /// The classes the module at `path` imports.
    pub(super) fn imported_classes(
        &self,
        path: &Path,
    ) -> Result<&[perry_codegen::ImportedClass], String> {
        match &self.0[path] {
            Ok(opts) => Ok(&opts.imported_classes),
            Err(error) => Err(error.clone()),
        }
    }

    /// Every module's own options, in the order of the program.
    pub(super) fn par_iter_mut(
        &mut self,
    ) -> impl ParallelIterator<Item = (&PathBuf, &mut Result<perry_codegen::CompileOptions, String>)>
    {
        self.0.par_iter_mut()
    }
}

/// Fail when `opts`, completed by the births pre-pass, are not what preparing
/// the module at `path` anew gives.
fn check_prepared(
    env: &ModuleOptionsEnv<'_>,
    path: &PathBuf,
    opts: &perry_codegen::CompileOptions,
    constructor_contracts: &perry_codegen::ResolvedConstructorContracts,
    program_layouts: &std::sync::Arc<perry_codegen::ProgramLayouts>,
) -> Result<(), String> {
    let module = env.ctx.native_modules.get(path).expect("prepared module");
    let mut anew = prepare_module(env, path, module)?;
    static_shapes::complete(
        env.ctx,
        path,
        module,
        &mut anew,
        constructor_contracts,
        program_layouts,
    );
    let key = |opts| compute_object_cache_key(opts, 0, env!("CARGO_PKG_VERSION"));
    // The key leaves out what the module asks for by name.
    if key(opts) == key(&anew)
        && opts.type_aliases == anew.type_aliases
        && opts.imported_enums == anew.imported_enums
    {
        return Ok(());
    }
    let path = path.display();
    Err(format!(
        "dev session: the shared options of {path} are not what preparing them anew gives"
    ))
}

/// Whether another module of the program refers to `entry`: an import cycle.
/// Any edge that is not erased counts, also a dynamic import, a `require` and
/// a re-export, and one whose target is not known. Without one, no module's
/// init has a function of the entry before the entry itself runs, and
/// compile-time evaluation never runs it.
fn imports(ctx: &CompilationContext, entry: &PathBuf) -> bool {
    use perry_hir::Export;
    let others = ctx.native_modules.iter().filter(|(path, _)| *path != entry);
    others.into_iter().any(|(path, module)| {
        let imported = module.imports.iter().any(|import| {
            let erased = import.type_only || import.runtime_erased || import.is_native;
            let target = import.resolved_path.as_deref();
            !erased && target.is_none_or(|target| std::path::Path::new(target) == entry)
        });
        imported
            || module.exports.iter().any(|export| match export {
                Export::ReExport { source, .. }
                | Export::ExportAll { source }
                | Export::NamespaceReExport { source, .. } => {
                    super::super::resolve::resolve_import_with_context(source, path, ctx)
                        .is_none_or(|(target, _)| target == *entry)
                }
                Export::Named { .. } => false,
            })
    })
}

/// Every module's final `CompileOptions`, completed in parallel while the
/// complete HIR graph is still available. The births pre-pass left them with
/// the constructor contracts and the program's layouts. `PERRY_DEV_VERIFY`
/// prepares each once more and compares.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_all(
    env: &ModuleOptionsEnv<'_>,
    constructor_contracts: &perry_codegen::ResolvedConstructorContracts,
    program_layouts: &std::sync::Arc<perry_codegen::ProgramLayouts>,
    module_pool: &rayon::ThreadPool,
    codegen_modules: &[PathBuf],
    mut options: PreparedOptions,
    program_facts: &Option<std::sync::Arc<perry_wpfacts::ProgramFacts>>,
    accessor_symbol: &(
         impl Fn(
        &str,
        u32,
        u32,
        &str,
        super::super::program_facts::Member,
    ) -> Option<(String, perry_codegen::DirectAbi)>
         + Sync
     ),
    realm_reach: &std::sync::Arc<perry_hir::realm_reach::RealmReach>,
) -> Vec<Result<perry_codegen::CompileOptions, String>> {
    let ctx = env.ctx;
    let verify = super::super::dev_session::verify_requested();
    let entry_is_imported = std::sync::OnceLock::new();
    let scheduled: Vec<_> = codegen_modules
        .iter()
        .map(|path| {
            (
                path,
                options.0.remove(path).expect("a module is scheduled once"),
            )
        })
        .collect();
    let prepared_options: Vec<_> = module_pool.install(|| {
        scheduled
            .into_par_iter()
            .map(|(path, opts)| {
                let mut opts = opts?;
                if verify {
                    check_prepared(env, path, &opts, constructor_contracts, program_layouts)?;
                }
                opts.program_facts =
                    super::super::program_facts::view_for(&program_facts, path, &accessor_symbol);
                opts.program_facts.dynamic_code_reach =
                    ctx.patched_builtins.dynamic_code_reach.clone();
                std::sync::Arc::make_mut(&mut opts.program_facts.elision).namespace_pair_arms =
                    ctx.patched_builtins.namespace_pairs_by_verdict().into();
                if opts.is_entry_module {
                    opts.program_facts.realm_reach = Some(std::sync::Arc::clone(&realm_reach));
                }
                // An array that entry code makes is made at run time
                // (codegen `expr::fixed_owner`), unless a module that may be
                // evaluated at build time can call entry code.
                if !opts.is_entry_module || *entry_is_imported.get_or_init(|| imports(ctx, path)) {
                    let facts = std::sync::Arc::make_mut(&mut opts.program_facts.elision);
                    for owner in facts.indexed_owners.rows_mut().values_mut() {
                        owner.entry_born = false;
                    }
                }
                Ok::<_, String>(opts)
            })
            .collect::<Vec<_>>()
    });
    prepared_options
}
