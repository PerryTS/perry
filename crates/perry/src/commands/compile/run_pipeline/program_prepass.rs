//! Program-wide facts gathered before the HIR is frozen: exported enums and
//! object literals, proven `this` methods, cross-module type fix-ups, type
//! aliases, source need and the whole-program facts.

use super::super::pass_results::{FactsOf, Identities};
use super::*;

/// Program-wide facts gathered before the HIR is frozen.
pub(super) struct Prepass {
    pub(super) exported_enums: BTreeMap<(String, String), Vec<(String, perry_hir::EnumValue)>>,
    pub(super) class_proven_this_methods: HashMap<usize, Vec<String>>,
    pub(super) class_proven_this_tower_methods: HashMap<usize, Vec<String>>,
    pub(super) exported_object_literals:
        BTreeMap<(String, String), perry_codegen::ExportedObjectLiteralCapability>,
    pub(super) object_literal_writes: BTreeMap<PathBuf, Vec<(String, String)>>,
    pub(super) all_type_aliases: std::sync::Arc<perry_codegen::TypeAliases>,
    pub(super) need: perry_codegen::codegen::source_need::flow::Need,
    pub(super) dropped_source: super::super::source_need::Dropped,
    pub(super) source_need_seconds: f64,
    pub(super) program_facts: Option<std::sync::Arc<perry_wpfacts::ProgramFacts>>,
    pub(super) native_class_receipt: Option<serde_json::Value>,
}

pub(super) fn run(
    activation: Option<perry_wpfacts::Activation>,
    activation_roots: &[PathBuf],
    args: &CompileArgs,
    ctx: &mut CompilationContext,
) -> Result<Prepass> {
    // Build a map of all exported enums from all modules (owned data, no borrows)
    // Key: (resolved_path, enum_name) -> Vec<(member_name, EnumValue)>
    let mut exported_enums: BTreeMap<(String, String), Vec<(String, perry_hir::EnumValue)>> =
        BTreeMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        for en in &hir_module.enums {
            if en.is_exported {
                let members: Vec<(String, perry_hir::EnumValue)> = en
                    .members
                    .iter()
                    .map(|m| (m.name.clone(), m.value.clone()))
                    .collect();
                exported_enums.insert((path_str.clone(), en.name.clone()), members);
            }
        }
    }

    // Producer-authored proven-`this` capabilities. Key by the concrete HIR
    // class object, just like `class_canonical_path`: re-export aliases point
    // at the same definition and therefore publish the same clone set. This
    // runs before parallel codegen so consumers never infer capabilities from
    // their own (necessarily body-less) imported stubs.
    let mut class_proven_this_methods: std::collections::HashMap<usize, Vec<String>> =
        std::collections::HashMap::new();
    let mut class_proven_this_tower_methods: std::collections::HashMap<usize, Vec<String>> =
        std::collections::HashMap::new();
    let kept = ctx.pass_results.clone();
    let identities = Identities::now(kept.as_deref(), &ctx.native_modules);
    let facts = kept.as_deref().map(|kept| &kept.facts);
    let in_program = |path: &Path| ctx.native_modules.contains_key(path);
    let methods = facts.map(|facts| &facts.methods);
    for (path, hir_module) in &ctx.native_modules {
        let (by_name, tower_by_name) = FactsOf::of(methods, path, identities.get(path), || {
            perry_codegen::exported_proven_this_method_capabilities(hir_module)
        })?;
        for class in &hir_module.classes {
            if let Some(methods) = by_name.get(&class.name) {
                class_proven_this_methods
                    .insert(class as *const perry_hir::Class as usize, methods.clone());
            }
            if let Some(methods) = tower_by_name.get(&class.name) {
                class_proven_this_tower_methods
                    .insert(class as *const perry_hir::Class as usize, methods.clone());
            }
        }
    }

    if let Some(methods) = methods {
        methods.finish("proven methods", in_program);
    }

    drop(identities);

    // Propagate enum re-exports: when module A has `export * from "./B"`,
    // all enums exported from B should also be accessible via A's path.
    cross_module_types::propagate_enum_reexports(ctx, &mut exported_enums);

    // Fix imported enum references in all modules BEFORE building exported_classes
    // (exported_classes holds references into ctx.native_modules, so we need to do
    // the mutable fixup pass first)
    cross_module_types::fix_imported_enums(ctx, &exported_enums);

    // Resolve imported and generic type-alias references in every module's
    // type positions (`perry_hir::type_alias_resolve`). Per-module lowering
    // only settles a non-generic, same-module alias; `import type { EntityId }
    // from "../entity"` and `EntityId<T>` stayed `Named`/`Generic` and erased
    // the branded-primitive shape they spell. Exported aliases are keyed by
    // (defining path, exported name) and followed through barrels exactly like
    // the enum fix-up above, so a local binding resolves only to the alias its
    // import actually names. Alias bodies are closed against their own
    // module's scope before any consumer is rewritten.
    cross_module_types::resolve_imported_type_aliases(ctx);

    // fninfer (decision 140): inferred parameter types as guarded
    // annotations (`PERRY_FNINFER_APPLY`; off by default).
    super::super::fn_infer::apply(&mut ctx.native_modules);
    // Array births carry the layout of their named properties; codegen, and
    // every clone of the HIR it makes, reads it from the birth.
    ctx.module_pool.edit(&mut ctx.native_modules, |_, module| {
        perry_codegen::assign_birth_layouts(module);
    });
    // Collect all non-generic type aliases from all modules.
    // These are passed to each module's compiler so type_to_abi can resolve
    // Named("BlockTag") -> Union([...]) for correct ABI types in function signatures.
    let mut all_type_aliases: std::collections::BTreeMap<String, perry_hir::types::Type> =
        std::collections::BTreeMap::new();
    for hir_module in ctx.native_modules.values() {
        for ta in &hir_module.type_aliases {
            if ta.type_params.is_empty() {
                all_type_aliases.insert(ta.name.clone(), ta.ty.clone());
            }
        }
    }
    // One map for the program, shared by every module's options: all modules'
    // options are prepared before codegen starts, so a copy per module held
    // the whole program's aliases once per module.
    let all_type_aliases: std::sync::Arc<perry_codegen::TypeAliases> =
        std::sync::Arc::new(all_type_aliases.into_iter().collect());

    // All class-producing transforms have finished. Install the image interval
    // before exported_classes borrows stable class identities below, and before
    // module object-cache keys are computed.
    let native_class_receipt = super::super::native_class_ids::prepare(args, ctx)?;

    // The HIR is final here: from the next loop on, `exported_classes` borrows
    // it until codegen. Retained function source no execution can read is
    // dropped now, before the object-cache key hashes each module's HIR (its
    // text is part of it).
    let source_need_started = Instant::now();
    let need = super::super::source_need::compute(ctx, args.output_type != "executable");
    let dropped_source = super::super::source_need::drop_unread_source(ctx, &need);
    let source_need_seconds = source_need_started.elapsed().as_secs_f64();

    // wpfacts: the whole-program facts run here, over the final HIR (the
    // passes above are the last to change it; the class maps below borrow
    // it until codegen). MATHC1/MATHC2: each namespace pair of the facts
    // lowering then becomes the one arm its call site's verdict picks
    // (`perry_hir::namespace_pairs`), before any analysis below reads the
    // HIR: a proven call is the same HIR a build without the pair has, so
    // class layouts, births, constructor contracts, providers and module
    // options see what they see there.
    // HOSTSURF §2.1: the host-surface manifests the link includes: the
    // target runtime's (`--host-surface`) and those the linked native
    // libraries ship for this target. A native-browser compile with facts
    // needs one.
    let host_surfaces: Vec<PathBuf> = args
        .native_host
        .host_surface
        .iter()
        .cloned()
        .chain(
            ctx.native_libraries
                .iter()
                .filter_map(|l| l.target_config.as_ref()?.host_surface.clone()),
        )
        .collect();
    super::host_surface_guard::require_host_surface(
        args.native_host.native_browser_code_type.is_some(),
        perry_wpfacts::enabled(),
        &host_surfaces,
    )?;
    let host = super::host_surface_guard::load(&host_surfaces, args.target.as_deref())?;
    let program_facts = super::super::program_facts::run(
        super::super::program_facts::ProgramInputs {
            modules: &ctx.native_modules,
            export_sources: super::super::program_facts::export_sources(ctx),
            // The dyn-eval interpreter is installed (E14 possible): the same
            // condition that selects `perry-runtime/dyn-eval` for the installer.
            dynamic_code: optimized_libs::installs_dyn_eval(ctx),
            // A computed data-URL import (interpreted at no site of the model;
            // every other source site runs where its body runs, DECISIONS 235).
            data_url_import: ctx.uses_data_url_dynamic_import,
            dynamic_code_reach: &ctx.patched_builtins.dynamic_code_reach,
            roots: activation_roots
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
            // perry installs the Node-API host, the only loader of a `.node`
            // file, for a program with an approved native addon.
            node_addons: !ctx.native_addons.is_empty(),
            native_externs: super::super::program_facts::native_functions(ctx)?,
            cache_dir: &ctx.cache_dir,
            target: args.target.as_deref(),
        },
        &ctx.cjs_wrap_debug_sources,
        activation,
        host,
    )?;
    ctx.analysis_out_of_memory = super::super::facts_memory::take_left_out();
    // A facts phase that claims nothing (production mode past its budget,
    // owner 2026-12-17) leaves the program as the pass off has it: the
    // builtin-write scan settles each namespace pair made for the facts
    // (MATHC4), as the lowering without them does, and the calls it binds to
    // the builtin are guarded like the ones bound at lowering. A module that
    // keeps a generic call is scanned for its features again (below).
    let mut generic_kept = Vec::new();
    if program_facts.is_none() {
        let paired = std::mem::take(&mut ctx.patched_builtins.namespace_pairs);
        for (path, module) in ctx.native_modules.iter_mut() {
            if perry_hir::namespace_pairs::settle_without_facts(module, &ctx.patched_builtins) > 0 {
                generic_kept.push(path.clone());
            }
        }
        if paired {
            super::hir_finish::guard_bound_members(ctx);
        }
    }
    {
        let (index, methods) =
            super::super::program_facts::array_chain_facts(program_facts.as_deref());
        perry_codegen::set_program_array_chain_facts(index, methods);
        perry_codegen::set_program_shadow_writes(super::super::program_facts::shadow_writes(
            program_facts.as_deref(),
        ));
    }
    // NXETAG1: the program the facts describe has `| 0` on every write of a
    // TRUNC-ONLY local (`program_facts::trunc_locals`).
    ctx.module_pool
        .edit(&mut ctx.native_modules, |path, module| {
            let locals = super::super::program_facts::trunc_locals(&program_facts, path);
            perry_hir::trunc_writes::wrap_trunc_writes(module, &locals);
            perry_hir::collection_items::untrust_items(module);
            perry_hir::collection_items::mark_reads(module);
        });
    // The optional-feature scan read each pair as its intrinsic arm
    // (`feature_detect::detect_program_optional_feature_usage`); a module
    // whose pick keeps a generic call, or whose pairs stay for codegen, is
    // scanned again so its generic calls select their features.
    if ctx.patched_builtins.namespace_pairs_by_verdict() {
        for (path, module) in ctx.native_modules.iter_mut() {
            let proven = super::super::program_facts::namespace_pair_proven(&program_facts, path);
            let inactive =
                super::super::program_facts::namespace_pair_inactive(&program_facts, path);
            let aliases = super::super::program_facts::alias_intrinsic_calls(&program_facts, path);
            if perry_hir::namespace_pairs::pick_namespace_pair_arms(
                module,
                &proven,
                &inactive,
                &aliases,
                perry_codegen::verify_facts::enabled(),
            ) > 0
            {
                generic_kept.push(path.clone());
            }
        }
    }
    super::super::program_facts::link_imported_consts(&program_facts, &mut ctx.native_modules);
    collect_modules::feature_detect::detect_kept_generic_calls(ctx, &generic_kept)?;
    // The HIR is final: every pass from here on, and the module jobs, read the
    // modules under these identities.
    ctx.final_identities = Identities::now(ctx.pass_results.as_deref(), &ctx.native_modules);
    // The facts pass is the last to set a switch that an object key names.
    ctx.object_env = Some(super::super::object_cache::ObjectEnv::now());

    // The names of the closures count their places in the HIR
    // (`ModuleNames`), so they are read off the HIR the exporter is compiled
    // from: an importer calls a method by the symbol made here.
    //
    // Immutable object-literal method capabilities are keyed exactly like the
    // other producer facts below. Import resolution later follows barrels to
    // this defining path/name before installing a consumer-local binding.
    let mut exported_object_literals: BTreeMap<
        (String, String),
        perry_codegen::ExportedObjectLiteralCapability,
    > = BTreeMap::new();
    let mut object_literal_writes = BTreeMap::new();
    let literals = facts.map(|facts| &facts.literals);
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        let (capabilities, writes) =
            FactsOf::of(literals, path, ctx.final_identities.get(path), || {
                perry_codegen::exported_object_literal_method_facts(hir_module)
            })?;
        object_literal_writes.insert(path.clone(), writes);
        for (export_name, capability) in capabilities {
            exported_object_literals.insert((path_str.clone(), export_name), capability);
        }
    }

    if let Some(literals) = literals {
        literals.finish("object literals", |path| {
            ctx.native_modules.contains_key(path)
        });
    }
    Ok(Prepass {
        exported_enums,
        class_proven_this_methods,
        class_proven_this_tower_methods,
        exported_object_literals,
        object_literal_writes,
        all_type_aliases,
        need,
        dropped_source,
        source_need_seconds,
        program_facts,
        native_class_receipt,
    })
}
