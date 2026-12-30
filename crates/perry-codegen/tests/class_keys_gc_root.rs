//! Regression test for #5042: the per-class keys-array global
//! (`@perry_class_keys_<module>__<class>`) must be registered as a GC root
//! at module init.
//!
//! The global holds a *raw* I64 pointer to the keys array, which is built
//! once at module init into the longlived (old-gen) arena and read by the
//! inline allocator at every `new ClassName()` site. The array is anchored
//! by the shape-cache scanner (so it stays live) but is non-pinned, so
//! old-page defrag (C4b) can relocate it. Every other codegen-emitted
//! global that holds a movable pointer (string handles, module-var data
//! tables) is registered via `js_gc_register_global_root` so the evacuation
//! rewrite pass fixes it up after a move; left unregistered, the class-keys global
//! would dangle after a relocation and a later `new ClassName()` would build an
//! instance over a forwarded/freed keys array.
//!
//! A faithful end-to-end *corruption* repro is impractical on a clean tree:
//! the keys array is allocated at module init and lands on a permanently
//! live page that old-page defrag never selects (zero reclaimable bytes),
//! so it does not move in ordinary workloads. This test therefore asserts
//! the codegen contract directly on the emitted LLVM IR (in-process, via
//! `compile_module` with `emit_ir_only`): the module-init function takes the
//! address of the class-keys global and hands it to
//! `js_gc_register_global_root`.

use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Class, ClassField, Module};

fn entry_opts() -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: None,
        is_entry_module: true,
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
        fp_contract_mode: perry_codegen::FpContractMode::Off,
        app_metadata: AppMetadata::default(),
        namespace_entries: Vec::new(),
        dynamic_import_path_to_prefix: std::collections::HashMap::new(),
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

fn field(name: &str) -> ClassField {
    ClassField {
        byte_offset: 0,
        origin: perry_hir::ClassFieldOrigin::Definition,
        name: name.to_string(),
        key_expr: None,
        ty: Type::Number,
        init: None,
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    }
}

/// A class with statically declared fields => a non-empty keys array, which
/// is addressed by the `@perry_class_keys_*` codegen global.
fn module_with_declared_field_class() -> Module {
    let mut module = Module::new("class_keys_gc_root.ts");
    module.classes = vec![Class {
        id: 1,
        name: "Point".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![field("x"), field("y"), field("z")],
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        computed_members: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
        aliases: Vec::new(),
    }];
    module
}

/// R-CLASS-KEY-CELL: with image keys (a permanent image) the class keys
/// global holds the seed unit's immortal list cell from the link on: no
/// build and nothing to root.
#[test]
fn an_imaged_class_keys_global_holds_the_seed_cell_and_is_no_root() {
    let ir = String::from_utf8(
        compile_module(&module_with_declared_field_class(), entry_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let global = "@perry_class_keys_class_keys_gc_root_ts__Point";
    assert!(
        ir.contains("@perry_seed_list_"),
        "the keys global holds a seed cell:\n{ir}"
    );
    assert!(
        !ir.contains("call i64 @js_build_class_keys_array("),
        "no build:\n{ir}"
    );
    assert!(
        !ir.contains(&format!("= ptrtoint ptr {global} to i64")),
        "an image cell is never rooted:\n{ir}"
    );
}

#[test]
fn class_keys_global_is_registered_as_gc_root() {
    // Without a permanent image the keys array is built at module init on
    // the heap, and its global must be a root (#5042).
    let opts = CompileOptions {
        unloadable_image: true,
        ..entry_opts()
    };
    let ir = String::from_utf8(compile_module(&module_with_declared_field_class(), opts).unwrap())
        .expect("LLVM IR should be UTF-8");

    // A declared-field class emits a per-class keys global.
    let global = "@perry_class_keys_class_keys_gc_root_ts__Point";
    assert!(
        ir.contains(&format!("{global} = internal global i64")),
        "expected class-keys global {global} in emitted IR:\n{ir}"
    );

    // Find the SSA value produced by taking the global's address, then assert
    // that exact value is passed to js_gc_register_global_root. This is the
    // #5042 fix; without it the global is only ever `load`ed and never
    // registered, so the evacuation rewrite pass can't fix it up.
    let ptrtoint_marker = format!("= ptrtoint ptr {global} to i64");
    let reg = ir
        .lines()
        .find_map(|line| {
            let line = line.trim();
            let idx = line.find(&ptrtoint_marker)?;
            // Line looks like: `%r14 = ptrtoint ptr @... to i64`
            Some(line[..idx].trim().to_string())
        })
        .unwrap_or_else(|| {
            panic!(
                "class-keys global {global} address is never taken for GC-root \
                 registration (missing #5042 ptrtoint + js_gc_register_global_root)\n\
                 emitted IR:\n{ir}"
            )
        });

    let expected_call = format!("call void @js_gc_register_global_root(i64 {reg})");
    assert!(
        ir.contains(&expected_call),
        "class-keys global {global} address ({reg}) is not registered as a GC \
         root (expected `{expected_call}`)\nemitted IR:\n{ir}"
    );
}
