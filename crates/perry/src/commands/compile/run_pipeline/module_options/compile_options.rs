//! Assembles one module's `CompileOptions` from the program tables, its
//! init-order inputs and its import routes.

use super::import_routes::ImportRoutes;
use super::init_inputs::InitInputs;
use super::*;

pub(super) fn build(
    env: &ModuleOptionsEnv<'_>,
    path: &PathBuf,
    is_entry: bool,
    init: InitInputs,
    routes: ImportRoutes,
) -> Result<perry_codegen::CompileOptions, String> {
    let ModuleOptionsEnv {
        all_type_aliases,
        args,
        bundled_extensions,
        cjs_namespace_paths,
        compiled_features,
        ctx,
        deferred_readiness,
        disable_buffer_fast_path,
        dyn_target_paths,
        ffi_functions,
        gc_effects,
        import_call_paths,
        js_module_specifiers,
        native_provider_installs,
        non_entry_module_names,
        object_literal_method_candidates,
        opt_report_format,
        per_module_dyn_import_targets,
        per_module_namespace_entries,
        program_has_thread_agents,
        program_has_worker,
        program_is_synchronous,
        program_may_register_loader_hooks,
        target,
        thread_literal_module_prefixes,
        verify_native_regions,
        i18n_snapshot,
        ..
    } = *env;
    let InitInputs {
        non_entry_module_prefixes,
        deferred_module_prefixes,
        nextjs_path_init_modules,
        lazy_path_init_modules,
        program_has_tla,
        module_graph_has_tla,
        module_init_deps,
        module_deferred_init_deps,
    } = init;
    let ImportRoutes {
        import_function_prefixes,
        import_function_ffi_aliases,
        import_function_origin_names,
        import_function_v8_specifiers,
        import_function_node_submodule,
        namespace_node_submodules,
        namespace_v8_specifiers,
        namespace_member_prefixes,
        namespace_member_origin_names,
        namespace_imports,
        deferred_namespace_imports,
        namespace_source_prefixes,
        cjs_interop_namespaces,
        namespace_member_nested,
        imported_classes,
        imported_enums,
        imported_param_counts,
        imported_return_types,
        imported_has_rest,
        imported_synthetic_arguments,
        imported_rest_and_arguments,
        imported_receivers,
        imported_vars,
    } = routes;
    // Type aliases from all modules
    let type_alias_map = std::sync::Arc::clone(all_type_aliases);

    // Resolve the CLI's short target name (ios/android/etc.) to
    // an LLVM triple. `None` falls through to the host default
    // inside `compile_module`.
    let resolved_triple = target
        .as_deref()
        .and_then(perry_codegen::resolve_target_triple);
    // ── Feature plumbing ──
    // Set all compile options so the codegen honors
    // the same project configuration. Without this, the
    // auto-optimize feature detection + linker flag
    // construction can't see which modules the program
    // actually uses and strips too much from libperry_stdlib.a.
    let bundled_ext_vec: Vec<(String, String)> = if is_entry {
        bundled_extensions
            .iter()
            .map(|(ext_path, _plugin_id)| {
                let ext_prefix = compute_module_prefix(
                    &ext_path.to_string_lossy(),
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                );
                (ext_path.to_string_lossy().to_string(), ext_prefix)
            })
            .collect()
    } else {
        Vec::new()
    };
    let native_module_init_names_vec: Vec<String> = if is_entry {
        non_entry_module_names.clone()
    } else {
        Vec::new()
    };
    let js_module_specifiers_vec: Vec<String> = js_module_specifiers.clone();

    let opts = perry_codegen::CompileOptions {
        target: resolved_triple,
        is_entry_module: is_entry,
        non_entry_module_prefixes,
        thread_literal_module_prefixes: thread_literal_module_prefixes.clone(),
        import_function_prefixes,
        import_function_ffi_aliases,
        import_function_origin_names,
        import_function_v8_specifiers,
        import_function_node_submodule,
        namespace_node_submodules,
        namespace_v8_specifiers,
        namespace_member_prefixes,
        namespace_member_origin_names,
        emit_ir_only: false,
        verify_native_regions,
        disable_buffer_fast_path,
        namespace_imports,
        deferred_namespace_imports,
        namespace_source_prefixes,
        // A module that namespace-imports ITSELF (`import * as Self from
        // "./this-module.ts"`) is its own namespace consumer: its
        // `@__perry_ns_<prefix>` populator must run before its top-level
        // body, because that body may pass the whole namespace to a
        // function that enumerates it. Per-member reads already worked,
        // which is why the undefined value stayed silent.
        namespace_self_import: ctx.native_modules.get(path).is_some_and(|hir_module| {
            hir_module.imports.iter().any(|import| {
                !import.type_only
                    && !import.runtime_erased
                    && !import.is_deferred
                    && import
                        .specifiers
                        .iter()
                        .any(|spec| matches!(spec, perry_hir::ImportSpecifier::Namespace { .. }))
                    && import
                        .resolved_path
                        .as_deref()
                        .is_some_and(|resolved| Path::new(resolved) == path.as_path())
            })
        }),
        namespace_member_nested: namespace_member_nested.into_iter().collect(),
        cjs_interop_namespaces: cjs_interop_namespaces.into_iter().collect(),
        imported_classes,
        constructor_param_counts: Default::default(),
        // Filled per module after the static-shape pre-pass.
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: std::sync::Arc::clone(gc_effects),
        object_literal_method_candidates: std::sync::Arc::clone(object_literal_method_candidates),
        imported_enums,
        type_aliases: type_alias_map,
        imported_func_param_counts: imported_param_counts,
        imported_func_has_rest: imported_has_rest,
        imported_func_synthetic_arguments: imported_synthetic_arguments,
        imported_func_rest_and_arguments: imported_rest_and_arguments,
        imported_func_receivers: imported_receivers,
        imported_func_return_types: imported_return_types,
        imported_vars,

        // Feature plumbing
        output_type: args.output_type.clone(),
        unloadable_image: args.unloadable_image,
        disable_constfn_shapes: std::env::var("PERRY_CONSTFN_SHAPE").as_deref() == Ok("0"),
        program_has_worker,
        program_has_thread_agents,
        needs_stdlib: ctx.needs_stdlib,
        program_is_synchronous,
        needs_ui: ctx.needs_ui,
        needs_geisterhand: ctx.needs_geisterhand,
        geisterhand_port: ctx.geisterhand_port,
        enabled_features: compiled_features.clone(),
        native_module_init_names: native_module_init_names_vec,
        js_module_specifiers: js_module_specifiers_vec,
        bundled_extensions: bundled_ext_vec,
        native_library_functions: ffi_functions.clone(),
        i18n_table: i18n_snapshot.clone(),
        fast_math: ctx.fast_math,
        fp_contract_mode: ctx.fp_contract_mode,
        app_metadata: super::super::super::app_metadata::for_module(
            &ctx.app_metadata,
            path,
            is_entry,
            &args.output_type,
            native_provider_installs,
            super::super::super::import_consts::owners(ctx, path),
            ctx.may_take_uncaught,
        ),
        // Issue #100: namespace_entries empty unless this
        // module is a dynamic-import target; the consumer-side
        // dispatch map is empty unless this module performs
        // dynamic imports.
        namespace_entries: per_module_namespace_entries
            .get(path)
            .cloned()
            .unwrap_or_default(),
        dynamic_import_path_to_prefix: per_module_dyn_import_targets
            .get(path)
            .cloned()
            .unwrap_or_default(),
        nextjs_path_init_modules,
        lazy_path_init_modules,
        deferred_module_prefixes,
        module_init_deps,
        module_deferred_init_deps,
        module_deferred_readiness: deferred_readiness.get(path).cloned().unwrap_or_default(),
        program_has_tla,
        program_may_register_loader_hooks,
        performance_now_is_clock: (!crate::commands::compile::optimized_libs::links_perf_hooks(
            ctx,
        ))
        .into(),
        process_stdio_unlinked: (!crate::commands::compile::optimized_libs::links_process_stdio(
            ctx,
        ))
        .into(),
        module_graph_has_tla,
        // Issue #842: signal side-effect-only dynamic-import
        // targets to codegen so it still emits
        // `@__perry_ns_<prefix>` + populator. `dyn_target_paths`
        // is the authoritative set built from every consumer's
        // `import.is_dynamic` resolved paths; `namespace_entries`
        // alone is insufficient because it's empty when the
        // target has no `export` statements.
        is_dynamic_import_target: dyn_target_paths.contains(path),
        is_import_call_target: import_call_paths.contains(path),
        namespace_adopts_cjs_exports: cjs_namespace_paths.contains(path),
        // #5247: source-location tracking for the dynamic call-dispatch
        // throw path. Gated by `--debug-symbols` so the default build is
        // unchanged (no source read, no per-call emission). When on, read
        // the module's original source so codegen can map a Call's byte
        // offset to a 1-based line.
        debug_locations: args.debug_symbols,
        // #5247 / #7036: source consulted to turn a node's `byte_offset`
        // into a debug frame or opt-report snippet. For a CommonJS
        // module the offsets are in WRAPPED-source
        // coordinates (perry parsed the injected-IIFE text), so we hand
        // codegen the WRAPPED source — counting newlines up to a wrapped
        // offset against the original would be off by the preamble byte
        // length. `debug_source_line_offset` (below) then converts the
        // wrapped line back to the original line. Non-wrapped modules
        // read the original from disk. Text reports need this source;
        // JSON reports only need the offset already carried by HIR.
        module_source: if args.debug_symbols
            || opt_report_format == Some(OptReportFormat::Text)
            || args.compiler.emit_types.is_some()
            || perry_codegen::fallback_diag::enabled()
            || perry_codegen::verify_facts::enabled()
        {
            match ctx.cjs_wrap_debug_sources.get(path) {
                Some(w) => Some(w.wrapped_source.clone()),
                None => std::fs::read_to_string(path).ok(),
            }
        } else {
            None
        },
        // #5247 (CJS-wrap coordinate skew): the number of newlines the
        // injected wrapper prefix added before the original module body.
        // Codegen subtracts this from the wrapped line number so the
        // rendered location is in original-source coordinates. `0` for
        // non-wrapped modules (and the entire default build).
        debug_source_line_offset: if args.debug_symbols
            || perry_codegen::fallback_diag::enabled()
            || opt_report_format == Some(OptReportFormat::Text)
            || args.compiler.emit_types.is_some()
        {
            ctx.cjs_wrap_debug_sources
                .get(path)
                .map(|w| w.prefix_line_count)
                .unwrap_or(0)
        } else {
            0
        },
    };
    Ok(opts)
}
