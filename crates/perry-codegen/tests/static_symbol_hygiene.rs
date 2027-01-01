use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Class, Expr, Function, Module, ModuleInitKind, Stmt};

fn empty_opts() -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: None,
        is_entry_module: false,
        non_entry_module_prefixes: Vec::new(),
        thread_literal_module_prefixes: Vec::new(),
        import_function_prefixes: std::collections::HashMap::new(),
        import_function_ffi_aliases: std::collections::HashMap::new(),
        import_function_origin_names: std::collections::HashMap::new(),
        import_function_v8_specifiers: std::collections::HashMap::new(),
        import_function_node_submodule: std::collections::HashMap::new(),
        namespace_node_submodules: std::collections::HashMap::new(),
        namespace_v8_specifiers: std::collections::HashMap::new(),
        namespace_member_prefixes: std::collections::HashMap::new(),
        namespace_source_prefixes: Default::default(),
        namespace_member_origin_names: std::collections::HashMap::new(),
        emit_ir_only: true,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        namespace_imports: Vec::new(),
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
        program_is_synchronous: true,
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
        fp_contract_mode: perry_codegen::FpContractMode::Off,
        app_metadata: AppMetadata::default(),
        namespace_entries: Vec::new(),
        dynamic_import_path_to_prefix: std::collections::HashMap::new(),
        nextjs_path_init_modules: Vec::new(),
        lazy_path_init_modules: Vec::new(),
        deferred_module_prefixes: Default::default(),
        module_init_deps: Vec::new(),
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
        ..Default::default()
    }
}

fn static_method(id: u32, value: f64) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: "lex".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![Stmt::Return(Some(Expr::Number(value)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
    }
}

fn instance_method(id: u32, value: f64) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: "lex".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![Stmt::Return(Some(Expr::Number(value)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
    }
}

fn class_with_static(id: u32, value: f64) -> Class {
    Class {
        id,
        name: "x".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: Vec::new(),
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        computed_members: Vec::new(),
        static_fields: Vec::new(),
        static_methods: vec![static_method(id + 100, value)],
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

fn duplicate_static_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: "marked_symbol_hygiene.ts".to_string(),
        imports: Vec::new(),
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
        exports: Vec::new(),
        classes: vec![class_with_static(11, 1.0), class_with_static(12, 2.0)],
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        module_lexical_ids: Default::default(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        widgets: Vec::new(),
        tools: Vec::new(),
        uses_fetch: false,
        uses_webassembly: false,
        extern_funcs: Vec::new(),
        init_was_unrolled: false,
        has_top_level_await: false,
        async_init_function: None,
        init_kind: ModuleInitKind::Eager,
        async_step_closures: std::collections::HashSet::new(),
        closure_display_names: std::collections::HashMap::new(),
        class_display_names: std::collections::HashMap::new(),
        non_constructor_funcs: Default::default(),
        closure_source_text: std::collections::HashMap::new(),
        class_source_text: std::collections::HashMap::new(),
        async_generator_funcs: std::collections::HashSet::new(),
        local_source_spans: std::collections::HashMap::new(),
        mixed_class_locals: std::collections::HashSet::new(),
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
    }
}

fn class_with_instance_and_static_method() -> Module {
    let mut class = class_with_static(11, 2.0);
    class.methods.push(instance_method(301, 1.0));

    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: "static_instance_symbol_hygiene.ts".to_string(),
        imports: Vec::new(),
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
        exports: Vec::new(),
        classes: vec![class],
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        module_lexical_ids: Default::default(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        widgets: Vec::new(),
        tools: Vec::new(),
        uses_fetch: false,
        uses_webassembly: false,
        extern_funcs: Vec::new(),
        init_was_unrolled: false,
        has_top_level_await: false,
        async_init_function: None,
        init_kind: ModuleInitKind::Eager,
        async_step_closures: std::collections::HashSet::new(),
        closure_display_names: std::collections::HashMap::new(),
        class_display_names: std::collections::HashMap::new(),
        non_constructor_funcs: Default::default(),
        closure_source_text: std::collections::HashMap::new(),
        class_source_text: std::collections::HashMap::new(),
        async_generator_funcs: std::collections::HashSet::new(),
        local_source_spans: std::collections::HashMap::new(),
        mixed_class_locals: std::collections::HashSet::new(),
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
    }
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.match_indices(needle).count()
}

#[test]
fn duplicate_class_static_methods_use_class_id_in_symbols() {
    let ir = String::from_utf8(compile_module(&duplicate_static_module(), empty_opts()).unwrap())
        .unwrap();

    // The body: exactly one definition.
    assert_eq!(
        count(
            &ir,
            "define double @perry_static_marked_symbol_hygiene_ts__x__c11__lex("
        ),
        1
    );
    // This module hands codegen two classes of one name. Registration keys
    // each class by its ClassId, so both static methods are registered, each
    // with its own function-object entry `<body>__clo`.
    assert_eq!(
        count(
            &ir,
            "define double @perry_static_marked_symbol_hygiene_ts__x__c11__lex__clo("
        ),
        1
    );
    // The body, and its function object's closure-convention entry
    // `<body>__clo`: exactly one definition each.
    assert_eq!(
        count(
            &ir,
            "define double @perry_static_marked_symbol_hygiene_ts__x__c12__lex("
        ),
        1
    );
    assert_eq!(
        count(
            &ir,
            "define double @perry_static_marked_symbol_hygiene_ts__x__c12__lex__clo("
        ),
        1
    );
    // Each class registers its own static method under its own id.
    for cid in [11, 12] {
        assert_eq!(
            count(
                &ir,
                &format!("call void @js_register_class_static_method_entry(i64 {cid}, ")
            ),
            1,
            "class {cid}"
        );
    }
    assert_eq!(
        count(
            &ir,
            "define double @perry_static_marked_symbol_hygiene_ts__x__lex"
        ),
        0
    );
}

#[test]
fn static_and_instance_methods_with_same_name_keep_distinct_symbols() {
    let ir = String::from_utf8(
        compile_module(&class_with_instance_and_static_method(), empty_opts()).unwrap(),
    )
    .unwrap();

    // The instance body, and its prototype function object's
    // closure-convention entry `<body>__eclo`: exactly one definition each.
    assert_eq!(
        count(
            &ir,
            "define double @perry_method_static_instance_symbol_hygiene_ts__x__lex("
        ),
        1
    );
    assert_eq!(
        count(
            &ir,
            "define double @perry_method_static_instance_symbol_hygiene_ts__x__lex__eclo("
        ),
        1
    );
    // The body, and its function object's closure-convention entry
    // `<body>__clo`: exactly one definition each.
    assert_eq!(
        count(
            &ir,
            "define double @perry_static_static_instance_symbol_hygiene_ts__x__c11__lex("
        ),
        1
    );
    assert_eq!(
        count(
            &ir,
            "define double @perry_static_static_instance_symbol_hygiene_ts__x__c11__lex__clo("
        ),
        1
    );
}
