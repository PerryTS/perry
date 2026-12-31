//! What tests of the root lowering that ships share: the targets it ships on,
//! the options a unit is compiled with for one of them, and the assembly the
//! production emission path makes of a text unit. Native roots are the default
//! on every target whose frames the runtime can walk.

mod call_free_arms;

use crate::{AppMetadata, CompileOptions};

/// The two targets native roots ship on, one per object format and
/// architecture. Pinned rather than host-derived — see the module docs.
///
/// `arm64_32` watchOS and ARM64 Windows are deliberately absent: they take the
/// shadow-stack lowering (`codegen::helpers::set_native_roots_for_target`), and
/// the suites that cover *that* lowering are the shadow-pinned ones.
pub(crate) const NATIVE_TARGETS: [&str; 2] =
    ["arm64-apple-macosx15.0.0", "x86_64-unknown-linux-gnu"];

pub(crate) fn ir_opts(target: &str, is_entry: bool) -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: Some(target.to_string()),
        is_entry_module: is_entry,
        non_entry_module_prefixes: Vec::new(),
        thread_literal_module_prefixes: Vec::new(),
        nextjs_path_init_modules: Vec::new(),
        lazy_path_init_modules: Vec::new(),
        import_function_prefixes: std::collections::HashMap::new(),
        import_function_ffi_aliases: std::collections::HashMap::new(),
        import_function_origin_names: std::collections::HashMap::new(),
        import_function_v8_specifiers: std::collections::HashMap::new(),
        import_function_node_submodule: std::collections::HashMap::new(),
        namespace_node_submodules: std::collections::HashMap::new(),
        namespace_v8_specifiers: std::collections::HashMap::new(),
        namespace_member_prefixes: std::collections::HashMap::new(),
        namespace_member_origin_names: std::collections::HashMap::new(),
        emit_ir_only: true,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        namespace_imports: Vec::new(),
        namespace_source_prefixes: Default::default(),
        deferred_namespace_imports: Default::default(),
        namespace_member_nested: Vec::new(),
        cjs_interop_namespaces: Vec::new(),
        constructor_param_counts: Default::default(),
        imported_classes: Vec::new(),
        object_literal_method_candidates: std::sync::Arc::default(),
        imported_enums: Default::default(),
        type_aliases: Default::default(),
        imported_func_param_counts: std::collections::HashMap::new(),
        imported_func_has_rest: std::collections::HashSet::new(),
        imported_func_synthetic_arguments: std::collections::HashSet::new(),
        imported_func_rest_and_arguments: std::collections::HashSet::new(),
        imported_func_receivers: std::collections::HashMap::new(),
        imported_func_return_types: std::collections::HashMap::new(),
        imported_vars: std::collections::HashSet::new(),
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        program_has_worker: false,
        program_has_thread_agents: false,
        needs_stdlib: false,
        program_is_synchronous: false,
        needs_ui: false,
        needs_geisterhand: false,
        geisterhand_port: 7676,
        enabled_features: Vec::new(),
        native_module_init_names: Vec::new(),
        js_module_specifiers: Vec::new(),
        bundled_extensions: Vec::new(),
        native_library_functions: Vec::new(),
        i18n_table: None,
        fast_math: false,
        fp_contract_mode: crate::FpContractMode::Off,
        app_metadata: AppMetadata::default(),
        namespace_entries: Vec::new(),
        dynamic_import_path_to_prefix: std::collections::HashMap::new(),
        deferred_module_prefixes: Default::default(),
        module_init_deps: Vec::new(),
        module_deferred_init_deps: Vec::new(),
        module_deferred_readiness: Vec::new(),
        program_has_tla: false,
        program_may_register_loader_hooks: false,
        performance_now_is_clock: false.into(),
        process_stdio_unlinked: false.into(),
        module_graph_has_tla: false,
        is_dynamic_import_target: false,
        is_import_call_target: false,
        namespace_adopts_cjs_exports: false,
        debug_locations: false,
        module_source: None,
        debug_source_line_offset: 0,
    }
}

/// Emit `ir` as assembly for `target`, through the production emission path.
///
/// `-O0` on purpose. The claim under test is about the root SET, and at `-O3`
/// LLVM is free to delete an allocation whose result is unused — which would
/// turn "no roots live here" into a true statement about a program that no
/// longer contains the code being asserted about.
pub(crate) fn assembly_for(ir: &str, target: &str) -> String {
    let context = inkwell::context::Context::create();
    let module = crate::inprocess::parse_ir_text(&context, ir, "native_root_coverage")
        .unwrap_or_else(|e| panic!("IR does not parse for {target}: {e:#}"));
    let bytes = crate::inprocess::optimize_and_emit_module(
        &module,
        target,
        &["-O0".to_string(), "-S".to_string()],
        true,
    )
    .map(crate::inprocess::single_piece)
    .unwrap_or_else(|e| panic!("assembly emission failed for {target}: {e:#}"));
    String::from_utf8(bytes).expect("assembler text should be UTF-8")
}
