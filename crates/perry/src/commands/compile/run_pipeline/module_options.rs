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
    pub(super) all_type_aliases: &'a std::sync::Arc<HashMap<String, perry_hir::types::Type>>,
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

pub(super) fn prepare_module(
    env: &ModuleOptionsEnv<'_>,
    path: &PathBuf,
    hir_module: &perry_hir::Module,
    contracts_only: bool,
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
    if contracts_only {
        return Ok(perry_codegen::CompileOptions {
            imported_classes: routes.imported_classes,
            ..Default::default()
        });
    }

    compile_options::build(env, path, is_entry, init, routes)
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

/// Every module's final `CompileOptions`, prepared in parallel while the
/// complete HIR graph is still available.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_all(
    ctx: &CompilationContext,
    module_pool: &rayon::ThreadPool,
    codegen_modules: &[PathBuf],
    prepare_module: &(impl Fn(&PathBuf, &perry_hir::Module, bool) -> Result<perry_codegen::CompileOptions, String>
          + Sync),
    constructor_contracts: &perry_codegen::ResolvedConstructorContracts,
    program_facts: &Option<std::sync::Arc<perry_wpfacts::ProgramFacts>>,
    accessor_symbol: &(impl Fn(
        &str,
        u32,
        u32,
        &str,
        super::super::program_facts::Member,
    ) -> Option<(String, perry_codegen::DirectAbi)>
          + Sync),
    program_layouts: &std::sync::Arc<perry_codegen::ProgramLayouts>,
    realm_reach: &std::sync::Arc<perry_hir::realm_reach::RealmReach>,
) -> Vec<Result<perry_codegen::CompileOptions, String>> {
    let entry_is_imported = std::sync::OnceLock::new();
    let prepared_options: Vec<_> = module_pool.install(|| {
        codegen_modules
            .par_iter()
            .map(|path| {
                let hir_module = &ctx.native_modules[path];
                let mut opts = prepare_module(path, hir_module, false)?;
                constructor_contracts.apply(
                    &compute_module_prefix(
                        &path.to_string_lossy(),
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    ),
                    hir_module,
                    &mut opts,
                );
                opts.program_facts =
                    super::super::program_facts::view_for(&program_facts, path, &accessor_symbol);
                opts.program_facts.dynamic_code_reach =
                    ctx.patched_builtins.dynamic_code_reach.clone();
                std::sync::Arc::make_mut(&mut opts.program_facts.elision).namespace_pair_arms =
                    ctx.patched_builtins.namespace_pairs_by_verdict().into();
                opts.program_layouts = std::sync::Arc::clone(&program_layouts);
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
