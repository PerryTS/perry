//! NOTE (#7088): the hot shadow-slot stores are emitted **inline** against the
//! `ShadowStackState` pointer `js_shadow_frame_enter` returns, not as
//! `js_shadow_slot_bind` / `js_shadow_slot_set` calls. Each inline site emits one of
//! those calls on its null-state fallback arm, where an unconditional call would sit;
//! LLVM folds the arm away because the push's return is `nonnull`. The searches below
//! therefore locate the right program point, and the *ordering* properties they assert
//! (bind before clear, clear before the next allocation, slot indices not shifted by a
//! numeric local) hold. They do not prove that a call is what executes;
//! `expr::shadow_inline`'s unit tests cover the emitted shape.
//!
//! LOWERING (#7493): **every** test in this file asserts on the SHADOW-STACK
//! lowering and pins it with `NativeRootsPin::shadow()`. That is not a style
//! choice — the file's whole subject is the shadow frame's own mechanics (slot
//! reservation, bind/clear ordering, slot indices, the post-init frame region),
//! which the native-roots lowering does not have: it puts roots in
//! `ptr addrspace(1)` allocas and lets LLVM's RS4GC pass relocate them, with no
//! frame, no slot index and no bind. The two are different lowerings of the
//! same root-set analysis (#7340), so there is nothing here to translate.
//!
//! Native roots are the DEFAULT on this target (#7370), so these pins are load-bearing:
//! this suite tests a lowering that does not ship on aarch64/x86_64. The equivalent
//! native-roots assertions are tracked in #7502; where a mechanic has no native-side
//! counterpart, that issue names it.

use perry_codegen::testing::NativeRootsPin;
use perry_codegen::testing::root_slots;
use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, ModuleInitKind, Stmt};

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

fn entry_opts() -> CompileOptions {
    CompileOptions {
        is_entry_module: true,
        ..empty_opts()
    }
}

/// Where an array literal's birth begins in the emitted IR. A literal is born
/// by the inline nursery bump (the `arrlit.fast`/`arrlit.slow` diamond, its
/// outlined arm `js_inline_arena_slow_alloc`), not by a `js_array_alloc` call.
const ARRAY_BIRTH: &str = "label %arrlit.fast.";

fn shadow_hygiene_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        name: "shadow_hygiene.ts".to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![Function {
            byte_offset: 0,
            id: 1,
            name: "probe".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 1,
                    name: "dead".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::MapNew),
                },
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "numeric".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::Number(42.0)),
                },
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 3,
                    name: "live".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::Array(Vec::new(), None)),
                },
                Stmt::Return(Some(Expr::LocalGet(3)), 0),
            ],
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }],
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn top_level_shadow_module(name: &str) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: name.to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "dead".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::MapNew),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 11,
                name: "numeric".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Number(42.0)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 12,
                name: "live".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Expr(Expr::LocalGet(12)),
        ],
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn top_level_loop_shadow_module() -> Module {
    let mut module = top_level_shadow_module("entry_loop_shadow.ts");
    module.init = vec![Stmt::For {
        init: None,
        condition: Some(Expr::Bool(false)),
        update: None,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 20,
                name: "loop_value".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::LocalGet(20)),
        ],
    }];
    module
}

fn persistent_index_alias_shadow_module() -> Module {
    let mut module = top_level_shadow_module("entry_persistent_index_alias_shadow.ts");
    module.init = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 21,
            name: "items".to_string(),
            ty: Type::Array(Box::new(Type::Any)),
            mutable: false,
            init: Some(Expr::Array(vec![Expr::MapNew], None)),
        },
        Stmt::For {
            init: None,
            condition: Some(Expr::Bool(false)),
            update: None,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 22,
                    name: "item".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: 0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(21)),
                        index: Box::new(Expr::Integer(0)),
                    }),
                },
                Stmt::Expr(Expr::LocalGet(22)),
            ],
        },
    ];
    module
}

fn flat_const_row_alias_shadow_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: "entry_flat_const_shadow.ts".to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: vec![
            Stmt::Let {
                lexical: true,
                byte_offset: 0,
                id: 30,
                name: "kernel".to_string(),
                ty: Type::Array(Box::new(Type::Array(Box::new(Type::Number)))),
                mutable: false,
                init: Some(Expr::Array(
                    vec![
                        Expr::Array(vec![Expr::Integer(1), Expr::Integer(2)], None),
                        Expr::Array(vec![Expr::Integer(3), Expr::Integer(4)], None),
                    ],
                    None,
                )),
            },
            Stmt::Let {
                lexical: true,
                byte_offset: 0,
                id: 31,
                name: "krow".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(30)),
                    index: Box::new(Expr::Integer(0)),
                }),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 32,
                name: "k".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(31)),
                    index: Box::new(Expr::Integer(1)),
                }),
            },
            Stmt::Expr(Expr::LocalGet(32)),
        ],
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn reassigned_any_shadow_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        name: "reassigned_any_shadow.ts".to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![Function {
            byte_offset: 0,
            id: 2,
            name: "probe_reassign".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 40,
                    name: "value".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Number(0.0)),
                },
                Stmt::Expr(Expr::LocalSet(40, Box::new(Expr::Array(Vec::new(), None)))),
                Stmt::Return(Some(Expr::LocalGet(40)), 0),
            ],
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }],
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn mixed_any_alias_shadow_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        name: "mixed_any_alias_shadow.ts".to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![Function {
            byte_offset: 0,
            id: 4,
            name: "probe_mixed_any_alias".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 60,
                    name: "source".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Number(1.0)),
                },
                Stmt::Expr(Expr::LocalSet(60, Box::new(Expr::Array(Vec::new(), None)))),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 61,
                    name: "alias".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::LocalGet(60)),
                },
                Stmt::Expr(Expr::LocalSet(60, Box::new(Expr::Number(2.0)))),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 62,
                    name: "later".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Array(Vec::new(), None)),
                },
                Stmt::Return(Some(Expr::LocalGet(61)), 0),
            ],
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }],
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn closure_captured_write_shadow_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        name: "closure_captured_write_shadow.ts".to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![Function {
            byte_offset: 0,
            id: 3,
            name: "probe_closure_write".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 50,
                    name: "value".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Number(0.0)),
                },
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 51,
                    name: "writer".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::Closure {
                        type_params: Vec::new(),
                        byte_offset: 0,
                        func_id: 30,
                        params: Vec::new(),
                        return_type: Type::Any,
                        body: vec![
                            Stmt::Expr(Expr::LocalSet(50, Box::new(Expr::Array(Vec::new(), None)))),
                            Stmt::Return(Some(Expr::LocalGet(50)), 0),
                        ],
                        captures: vec![50],
                        mutable_captures: vec![50],
                        captures_this: false,
                        captures_new_target: false,
                        construct_only: false,
                        enclosing_class: None,
                        is_arrow: false,
                        is_async: false,
                        is_generator: false,
                        is_strict: false,
                    }),
                },
                Stmt::Return(Some(Expr::LocalGet(51)), 0),
            ],
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }],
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

/// #7154: duplicate `var` declarations — one HIR local id, one `Stmt::Let`
/// per declaration site (the shape lowering emits for JS `var` redeclaration;
/// lodash's `runInContext` carries 170+ of them).
fn duplicate_var_decl_shadow_module() -> Module {
    let mut module = shadow_hygiene_module();
    module.name = "dup_var_shadow.ts".to_string();
    module.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "dup".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::MapNew),
            },
            // Same id, second declaration site.
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "dup".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "later".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Return(Some(Expr::LocalGet(2)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    module
}

fn function_slice<'a>(ir: &'a str, name: &str) -> &'a str {
    let define_marker = format!("@{}(", name);
    let define_start = ir
        .match_indices("define ")
        .find_map(|(idx, _)| {
            let line_end = ir[idx..].find('\n').map(|offset| idx + offset)?;
            ir[idx..line_end].contains(&define_marker).then_some(idx)
        })
        .unwrap_or_else(|| panic!("expected function '{}' in IR", name));
    let body_end = ir[define_start..]
        .find("\n}\n")
        .map(|offset| define_start + offset + 3)
        .expect("function body should be closed");
    &ir[define_start..body_end]
}

fn init_body_function_name(ir: &str) -> String {
    // `__init_body` is emitted with `external` linkage (worker_threads must
    // call it directly, bypassing the once-guard on the `__init` wrapper — see
    // codegen/entry.rs), so locate it by the `void @<prefix>__init_body()`
    // shape rather than hard-coding the `internal` linkage word.
    for line in ir.lines() {
        if !line.trim_start().starts_with("define ") {
            continue;
        }
        if let Some(at) = line.find(" void @") {
            let after_at = at + " void @".len();
            if let Some(end) = line[after_at..].find("__init_body()") {
                let prefix = &line[after_at..after_at + end];
                return format!("{}__init_body", prefix);
            }
        }
    }
    panic!("expected non-entry init body function in IR");
}

#[test]
fn function_shadow_slots_clear_dead_values_and_skip_numeric_roots() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(compile_module(&shadow_hygiene_module(), empty_opts()).unwrap())
        .expect("LLVM IR should be UTF-8");

    assert!(
        ir.contains("call ptr @js_shadow_frame_enter(i32 2)"),
        "known numeric Any local must not reserve a shadow slot"
    );

    let dead_write = ir
        .find("call void @js_shadow_slot_bind(i32 0, ptr %")
        .expect("dead array let should bind its pointer local to shadow slot 0");
    let dead_clear = ir[dead_write..]
        .find("call void @js_shadow_slot_set(i32 0, i64 0)")
        .map(|offset| dead_write + offset)
        .expect("dead shadow slot should be cleared after its last top-level statement");
    let live_alloc = ir[dead_clear..]
        .find(ARRAY_BIRTH)
        .map(|offset| dead_clear + offset)
        .unwrap_or_else(|| panic!("later allocation should remain after dead slot clear:\n{ir}"));

    assert!(dead_write < dead_clear);
    assert!(dead_clear < live_alloc);
    assert!(
        !ir.contains("call void @js_shadow_slot_set(i32 2"),
        "known numeric Any local must not shift later pointer roots into a third slot"
    );
}

/// #7154 regression: every emitted shadow-slot index must be inside the
/// pushed frame. A duplicate `var` declaration must not burn a slot index while the
/// frame is sized by map *cardinality*: trailing locals would land at indices
/// `>= slot_count` and the runtime would drop their root stores SILENTLY.
///
/// The inline #7088 store keeps a `js_shadow_slot_bind` call on its
/// null-state fallback arm at the same index, so scanning the bind calls
/// covers the inline sites too.
#[test]
fn duplicate_var_declarations_keep_every_slot_inside_the_frame() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(&duplicate_var_decl_shadow_module(), empty_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let fn_ir = function_slice(&ir, "perry_fn_dup_var_shadow_ts__probe");

    let frame_slots: u32 = fn_ir
        .split("call ptr @js_shadow_frame_enter(i32 ")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .and_then(|n| n.parse().ok())
        .expect("probe must push a shadow frame");
    assert_eq!(
        frame_slots, 2,
        "one slot for the duplicate-decl local, one for the trailing local"
    );

    for chunk in fn_ir.split("@js_shadow_slot_bind(i32 ").skip(1) {
        let idx: u32 = chunk
            .split(',')
            .next()
            .and_then(|n| n.trim().parse().ok())
            .expect("bind index must be an integer literal");
        assert!(
            idx < frame_slots,
            "shadow slot index {idx} out of bounds for a {frame_slots}-slot \
             frame — the runtime bounds check drops this root silently and \
             the local is invisible to the moving GC; fn IR:\n{fn_ir}"
        );
    }
    assert!(
        fn_ir.contains("@js_shadow_slot_bind(i32 1, ptr %"),
        "trailing pointer local must be rooted at the deduped index; fn IR:\n{fn_ir}"
    );
}

#[test]
fn entry_module_top_level_shadow_frame_starts_after_init_prelude() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(&top_level_shadow_module("entry_shadow.ts"), entry_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let main_ir = function_slice(&ir, "main");

    let gc_init = main_ir
        .find("call void @js_gc_init_with_layouts(ptr @perry_layout_image)")
        .expect("entry main should initialize GC before user code");
    let strings_init = main_ir
        .find("__perry_init_strings_")
        .expect("entry main should initialize module strings before user code");
    let frame_push = main_ir
        .find("call ptr @js_shadow_frame_enter(i32 2)")
        .expect("entry main should push a top-level shadow frame");
    let user_alloc = main_ir
        .find("call i64 @js_map_alloc")
        .expect("top-level allocation should be present after init");

    assert!(gc_init < frame_push);
    assert!(strings_init < frame_push);
    assert!(frame_push < user_alloc);
    assert!(
        main_ir.contains("call void @js_shadow_frame_pop"),
        "entry main returns should pop the top-level shadow frame"
    );
}

#[test]
fn entry_module_top_level_shadow_slots_update_and_clear() {
    let _repeated = perry_codegen::testing::RepeatedTopLevel::pin();
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(
            &top_level_shadow_module("entry_shadow_slots.ts"),
            entry_opts(),
        )
        .unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let main_ir = function_slice(&ir, "main");

    assert!(
        main_ir.contains("call ptr @js_shadow_frame_enter(i32 2)"),
        "known numeric top-level Any local must not reserve a shadow slot"
    );

    let dead_write = main_ir
        .find("call void @js_shadow_slot_bind(i32 0, ptr %")
        .expect("top-level pointer let should bind its pointer local to shadow slot 0");
    let dead_clear = main_ir[dead_write..]
        .find("call void @js_shadow_slot_set(i32 0, i64 0)")
        .map(|offset| dead_write + offset)
        .expect("top-level dead shadow slot should be cleared after last use");
    let later_alloc = main_ir[dead_clear..]
        .find(ARRAY_BIRTH)
        .map(|offset| dead_clear + offset)
        .unwrap_or_else(|| panic!("later allocation should remain after dead slot clear:\n{ir}"));

    assert!(dead_write < dead_clear);
    assert!(dead_clear < later_alloc);
    assert!(
        !main_ir.contains("call void @js_shadow_slot_set(i32 2"),
        "known numeric top-level Any local must not shift later pointer roots into a third slot"
    );
}

#[test]
fn non_entry_module_init_body_gets_post_init_shadow_frame() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(
            &top_level_shadow_module("non_entry_shadow.ts"),
            empty_opts(),
        )
        .unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let init_body_name = init_body_function_name(&ir);
    let init_ir = function_slice(&ir, &init_body_name);

    let strings_init = init_ir
        .find("__perry_init_strings_")
        .expect("non-entry init body should initialize strings before user code");
    let frame_push = init_ir
        .find("call ptr @js_shadow_frame_enter(i32 2)")
        .expect("non-entry init body should push a top-level shadow frame");
    let user_alloc = init_ir
        .find("call i64 @js_map_alloc")
        .expect("top-level allocation should be present after init");

    assert!(strings_init < frame_push);
    assert!(frame_push < user_alloc);
    assert!(
        init_ir.contains("call void @js_shadow_slot_bind(i32 0, ptr %"),
        "non-entry top-level pointer local should bind its shadow slot"
    );
    assert!(
        init_ir.contains("call void @js_shadow_frame_pop"),
        "non-entry init returns should pop the top-level shadow frame"
    );
}

#[test]
fn top_level_loop_body_shadow_slots_clear_each_iteration() {
    let _pin = NativeRootsPin::shadow();
    let ir =
        String::from_utf8(compile_module(&top_level_loop_shadow_module(), entry_opts()).unwrap())
            .expect("LLVM IR should be UTF-8");
    let main_ir = function_slice(&ir, "main");

    let body_write = main_ir
        .find("call void @js_shadow_slot_bind(i32 0, ptr %")
        .expect("loop-body pointer local should bind its shadow slot");
    let body_clear = main_ir[body_write..]
        .find("call void @js_shadow_slot_set(i32 0, i64 0)")
        .map(|offset| body_write + offset)
        .expect("loop-body shadow slot should be cleared before the next iteration");
    let loop_backedge = main_ir[body_clear..]
        .find("br label %for.update")
        .map(|offset| body_clear + offset)
        .expect("for body should branch to update after clearing loop-body slots");

    assert!(body_write < body_clear);
    assert!(body_clear < loop_backedge);
    assert!(
        !main_ir[body_write..body_clear].contains("call void @js_shadow_slot_set(i32 0, i64 %"),
        "binding the initialized local already copies and barriers its value"
    );
}

#[test]
fn immutable_index_alias_binds_once_and_uses_final_remark() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(&persistent_index_alias_shadow_module(), entry_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let main_ir = function_slice(&ir, "main");

    assert_eq!(
        main_ir
            .matches("call void @js_shadow_slot_bind(i32 1, ptr %")
            .count(),
        1,
        "loop-local index alias should bind its entry-hoisted alloca once"
    );
    assert!(
        !main_ir.contains("call void @js_shadow_slot_set(i32 1, i64 0)"),
        "persistent index alias must not be cleared on each backedge"
    );
    assert!(
        !main_ir.contains("call void @js_write_barrier_root_nanbox(i64 %"),
        "generated alias updates must rely on the final root rescan"
    );
    assert!(
        !main_ir.contains("shadow.root.barrier"),
        "persistent generated aliases must not retain per-store root-barrier blocks"
    );
}

/// A flat-const nested array literal reserves one shadow slot per pointer-
/// capable local, every reserved slot is either bound or cleared, and NONE of
/// them comes from #7487's temp-root pool.
///
/// `kernel` is lowered as a real heap array (`js_inline_arena_*`), so `krow = kernel[0]`
/// holds a heap pointer and `k = krow[1]` is an `Any` codegen cannot prove numeric.
/// Leaving either unrooted is #6968 exactly, so the test does not require that only the
/// flat-const table root reserves a slot. The temp pool contributes zero binds and zero
/// reservations here (#7504), so the three reserved slots are entirely the locals'.
///
/// What is asserted is the hygiene property this suite exists for: no slot
/// is reserved and then left untouched. A reserved-but-never-bound slot is the
/// #7184 shape — the collector scans a frame entry that no store ever reached.
#[test]
fn flat_const_locals_reserve_and_use_every_slot_they_claim() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(&flat_const_row_alias_shadow_module(), entry_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let main_ir = function_slice(&ir, "main");

    let reserved = root_slots::frame_slot_count(main_ir);
    assert!(
        reserved > 0,
        "with an empty frame the per-slot loop below iterates zero times and \
         certifies nothing — this assertion has no subject:\n{main_ir}"
    );
    assert_eq!(
        root_slots::temp_root_slot_binds(main_ir),
        0,
        "#7504's separation: this fixture has no allocating call between \
         operands, so the pooled temp roots contribute nothing here and all {} \
         reserved slots belong to locals. If that changes, the numbers below \
         must be re-derived rather than adjusted:\n{main_ir}",
        reserved,
    );

    let touched: std::collections::BTreeSet<u32> = (0..reserved)
        .filter(|idx| {
            main_ir.contains(&format!("call void @js_shadow_slot_bind(i32 {idx}, ptr %"))
                || main_ir.contains(&format!("call void @js_shadow_slot_set(i32 {idx}"))
        })
        .collect();
    assert_eq!(
        touched.len() as u32,
        reserved,
        "every reserved shadow slot must be bound or cleared; slot(s) {:?} of \
         {reserved} were reserved and never touched, which is the #7184 shape — \
         the collector scans a frame entry no store reached:\n{main_ir}",
        (0..reserved)
            .filter(|idx| !touched.contains(idx))
            .collect::<Vec<_>>(),
    );

    assert!(
        root_slots::value_slot_binds(main_ir) > 0,
        "the row aliases hold heap arrays read out of `kernel`; leaving them \
         unrooted is #6968:\n{main_ir}"
    );
}

#[test]
fn reassigned_any_from_number_to_pointer_reserves_and_updates_shadow_slot() {
    let _pin = NativeRootsPin::shadow();
    let ir =
        String::from_utf8(compile_module(&reassigned_any_shadow_module(), empty_opts()).unwrap())
            .expect("LLVM IR should be UTF-8");
    let fn_ir = function_slice(&ir, "perry_fn_reassigned_any_shadow_ts__probe_reassign");

    assert!(
        fn_ir.contains("call ptr @js_shadow_frame_enter(i32 1)"),
        "Any local with a later pointer write must reserve a shadow slot"
    );
    let array_alloc = fn_ir
        .find(ARRAY_BIRTH)
        .unwrap_or_else(|| panic!("pointer reassignment should allocate an array:\n{ir}"));
    let slot_update = fn_ir[array_alloc..]
        .find("call void @js_shadow_slot_bind(i32 0, ptr %")
        .map(|offset| array_alloc + offset)
        .expect("pointer reassignment should bind the reserved shadow slot");
    assert!(array_alloc < slot_update);
}

#[test]
fn mixed_any_writes_keep_alias_shadow_slots_precise() {
    let _pin = NativeRootsPin::shadow();
    let ir =
        String::from_utf8(compile_module(&mixed_any_alias_shadow_module(), empty_opts()).unwrap())
            .expect("LLVM IR should be UTF-8");
    let fn_ir = function_slice(
        &ir,
        "perry_fn_mixed_any_alias_shadow_ts__probe_mixed_any_alias",
    );

    assert!(
        fn_ir.contains("call ptr @js_shadow_frame_enter(i32 3)"),
        "mixed Any writes must keep source, alias, and later reserved as shadow slots"
    );
    for slot_idx in 0..3 {
        assert!(
            fn_ir.contains(&format!(
                "call void @js_shadow_slot_bind(i32 {slot_idx}, ptr %"
            )) || fn_ir.contains(&format!("call void @js_shadow_slot_set(i32 {slot_idx}")),
            "expected binds or clears for shadow slot {slot_idx}:\n{fn_ir}"
        );
    }
}

#[test]
fn closure_body_write_to_captured_outer_local_is_visible_to_shadow_analysis() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(&closure_captured_write_shadow_module(), empty_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let fn_ir = function_slice(
        &ir,
        "perry_fn_closure_captured_write_shadow_ts__probe_closure_write",
    );

    assert!(
        fn_ir.contains("call ptr @js_shadow_frame_enter(i32 2)"),
        "captured Any local written to a pointer inside a closure must keep its outer slot"
    );
    // The analysis half of the contract, stated positively: the captured
    // write IS visible, so `value` is boxed and its writes route through the
    // box cell.
    assert!(
        fn_ir.contains("call i64 @js_box_alloc_bits"),
        "a captured-and-mutated local must be boxed:\n{fn_ir}"
    );
    // #11179 reverses #8132. Capture cells are now ordinary MOVABLE arena
    // objects (`GC_TYPE_BOX`): a copying minor relocates them and no
    // registry traces them any more, so the box-pointer slot is the cell's
    // only root in this frame. It must therefore be bound, and bound before
    // the next call that can collect (`writer`'s closure allocation) — a
    // bind after it would leave the cell unrooted exactly when it moves.
    // Slot 0 is `value`'s.
    let box_alloc = fn_ir
        .find("call i64 @js_box_alloc_bits")
        .expect("checked above");
    let bind = fn_ir[box_alloc..]
        .find("call void @js_shadow_slot_bind(i32 0, ptr %")
        .map(|offset| box_alloc + offset)
        .unwrap_or_else(|| {
            panic!(
                "#11179: a boxed local's cell is a movable GC object; its \
                 box-pointer slot must be bound as a GC root:\n{fn_ir}"
            )
        });
    let next_collecting_call = fn_ir[box_alloc..]
        .find("@js_closure_alloc")
        .map(|offset| box_alloc + offset)
        .expect("`writer`'s closure allocation follows the box allocation");
    assert!(
        bind < next_collecting_call,
        "#11179: the cell's root must be bound before the closure allocation, \
         which can run a copying minor:\n{fn_ir}"
    );
    // The discriminating control: `writer` (slot 1) holds a movable closure
    // and must still bind — if binds were skipped wholesale this fails.
    assert!(
        fn_ir.contains("call void @js_shadow_slot_bind(i32 1, ptr %"),
        "the unboxed closure local must still bind its shadow slot:\n{fn_ir}"
    );
}

// ── Representation-selection Phase 3a: canonical string locals ─────────────

fn canonical_str_shadow_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        name: "canonical_str_shadow.ts".to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![Function {
            byte_offset: 0,
            id: 1,
            name: "probe_str".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 1,
                    name: "acc".to_string(),
                    ty: Type::String,
                    mutable: true,
                    init: Some(Expr::String("hello world!".to_string())),
                },
                // acc = acc + "x" — the canonical `+=` self-append shape.
                Stmt::Expr(Expr::LocalSet(
                    1,
                    Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: perry_hir::BinaryOp::Add,
                        left: Box::new(Expr::LocalGet(1)),
                        right: Box::new(Expr::String("x".to_string())),
                    }),
                )),
                // `src` is never reassigned, so `stable_local_type_proof`
                // returns `String` and the `.length` tag dispatch fires.
                // (#8033: a reassigned local's declared type is not proof,
                // so `acc.length` would fall through to the generic pget
                // tower. Use a separate non-reassigned local for the
                // `.length` assertion.)
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "src".to_string(),
                    ty: Type::String,
                    mutable: false,
                    init: Some(Expr::String("measure me".to_string())),
                },
                // src.length — the canonical `.length` tag dispatch.
                Stmt::Return(
                    Some(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(2)),
                        property: "length".to_string(),
                        byte_offset: 0,
                    }),
                    0,
                ),
            ],
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }],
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn declared_string_lie_self_append_module() -> Module {
    let mut module = canonical_str_shadow_module();
    module.name = "declared_string_lie_self_append.ts".to_string();
    module.functions[0].name = "probe_declared_string_lie".to_string();
    module.functions[0].body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "value".to_string(),
            ty: Type::String,
            mutable: true,
            // Models `let value: string = (42 as any)`: the annotation selects
            // the string self-append lowering, but the slot bits are numeric.
            init: Some(Expr::Number(42.0)),
        },
        Stmt::Expr(Expr::LocalSet(
            1,
            Box::new(Expr::Binary {
                byte_offset: 0,
                op: perry_hir::BinaryOp::Add,
                left: Box::new(Expr::LocalGet(1)),
                right: Box::new(Expr::Number(1.0)),
            }),
        )),
        Stmt::Return(Some(Expr::LocalGet(1)), 0),
    ];
    module
}

/// Phase 3a invariants (default flag state, `PERRY_CANONICAL_STR_LOCALS` on):
/// a canonical-Str local keeps EXACTLY the pre-phase GC protocol — same
/// double slot, same `js_shadow_slot_bind` — while the string ops tag-
/// dispatch inline. The `+=` hot arm calls `js_string_append` on raw
/// handles with no `js_get_string_pointer_unified` in it, and `.length`
/// drops the generic GC-type-byte tower for the 3-arm tag dispatch.
#[test]
fn canonical_str_local_keeps_shadow_binding_and_tag_dispatched_ops() {
    let _pin = NativeRootsPin::shadow();
    let ir =
        String::from_utf8(compile_module(&canonical_str_shadow_module(), empty_opts()).unwrap())
            .expect("LLVM IR should be UTF-8");
    let fn_ir = function_slice(&ir, "perry_fn_canonical_str_shadow_ts__probe_str");

    // GC contract: the canonical-Str local still binds its shadow slot
    // (tagged-at-rest bits are marked/rewritten through the same path).
    assert!(
        fn_ir.contains("call void @js_shadow_slot_bind"),
        "canonical-Str local must keep its shadow-slot binding:\n{fn_ir}"
    );

    // `+=` selected the canonical tag-dispatched shape, and its proven-heap
    // arm appends raw handles without the opaque unified unbox. Locate the
    // BLOCK DEFINITIONS (lines ending in ':'), not the branch-operand label
    // references.
    fn block_def_offset(fn_ir: &str, prefix: &str) -> usize {
        let mut offset = 0usize;
        for line in fn_ir.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with(prefix) && trimmed.trim_end().ends_with(':') {
                return offset;
            }
            offset += line.len() + 1;
        }
        panic!("expected a '{prefix}…:' block definition in:\n{fn_ir}");
    }
    let heap_arm_start = block_def_offset(fn_ir, "strapp.heap");
    let heap_arm_end =
        heap_arm_start + block_def_offset(&fn_ir[heap_arm_start + 1..], "strapp.rnotheap") + 1;
    let heap_arm = &fn_ir[heap_arm_start..heap_arm_end];
    assert!(
        heap_arm.contains("call i64 @js_string_append"),
        "heap arm must call js_string_append directly:\n{heap_arm}"
    );
    assert!(
        !heap_arm.contains("js_get_string_pointer_unified"),
        "heap arm must not route through js_get_string_pointer_unified:\n{heap_arm}"
    );

    // `.length` selected the canonical 3-arm tag dispatch, not the generic
    // GC-type-byte tower.
    assert!(
        fn_ir.contains("strlen.heap"),
        "canonical-Str .length should emit the strlen tag dispatch:\n{fn_ir}"
    );
    assert!(
        !fn_ir.contains("plen.check_gc"),
        "canonical-Str .length must not fall into the generic receiver tower:\n{fn_ir}"
    );
}

/// #7841: a TypeScript annotation may select the self-append lowering, but it
/// cannot decide whether `+` means numeric addition or string concatenation.
/// The real slot tag makes that decision at runtime. Keep the load-bearing
/// heap-string arm direct while routing the annotation-lie arm through the
/// spec-complete dynamic operator.
#[test]
fn declared_string_self_append_keeps_dynamic_lie_arm() {
    let _pin = NativeRootsPin::shadow();
    let ir = String::from_utf8(
        compile_module(&declared_string_lie_self_append_module(), empty_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let fn_ir = function_slice(
        &ir,
        "perry_fn_declared_string_lie_self_append_ts__probe_declared_string_lie",
    );

    assert!(
        fn_ir.contains("call i64 @js_string_append"),
        "a real heap-string destination must retain the in-place append arm:\n{fn_ir}"
    );
    assert!(
        fn_ir.contains("call double @js_dynamic_string_or_number_add"),
        "a non-string destination must use the actual runtime `+` operator:\n{fn_ir}"
    );
}

/// The 64-bit native targets of perry, as the compile driver names them.
const SCANNED: [&str; 12] = [
    "macos",
    "ios",
    "tvos",
    "visionos",
    "linux",
    "linux-aarch64",
    "windows-x86_64",
    "windows-aarch64",
    "android",
    "android-x86_64",
    "harmonyos",
    "harmonyos-simulator",
];

/// Every spelling of precise root bookkeeping in a module.
const ROOT_BOOKKEEPING: [&str; 5] = [
    "js_shadow_",
    "js_gc_temp_root_",
    "js_gc_loop_safepoint",
    "PERRY_GC_POLL_ARMED",
    "ptr addrspace(1)",
];

/// No target of the list emits a frame, a root slot or a poll. The same module
/// compiled for the same target under the shadow pin emits a frame, so the
/// module has values to root and the search can find them.
#[test]
fn a_64_bit_native_target_emits_no_root_bookkeeping() {
    for name in SCANNED {
        let ir_of = |module: Module| {
            let mut opts = entry_opts();
            opts.target = perry_codegen::resolve_target_triple(name);
            assert!(opts.target.is_some(), "{name} is not a target");
            String::from_utf8(compile_module(&module, opts).expect("compile")).expect("utf8")
        };
        for module in [
            shadow_hygiene_module as fn() -> Module,
            top_level_loop_shadow_module,
            closure_captured_write_shadow_module,
        ] {
            let ir = ir_of(module());
            let calls: Vec<&str> = ir
                .lines()
                .filter(|line| !line.starts_with("declare "))
                .filter(|line| ROOT_BOOKKEEPING.iter().any(|word| line.contains(word)))
                .collect();
            assert!(calls.is_empty(), "{name}: {calls:#?}");
            assert!(
                ir.contains("\"frame-pointer\"=\"non-leaf\""),
                "{name}: not the scan lowering"
            );
            let _pin = NativeRootsPin::shadow();
            assert!(
                ir_of(module()).contains("call ptr @js_shadow_frame_enter("),
                "{name}: the module has nothing to root, so this test asserts nothing"
            );
        }
    }
}

/// The same through the backend: the object of an Android, OpenHarmony or
/// Windows ARM64 module refers to no frame function, and under the shadow pin
/// it does.
#[test]
fn an_object_for_a_cross_target_refers_to_no_shadow_frame() {
    fn holds(object: &[u8], name: &str) -> bool {
        object
            .windows(name.len())
            .any(|window| window == name.as_bytes())
    }
    for name in [
        "android",
        "android-x86_64",
        "harmonyos",
        "harmonyos-simulator",
        "windows-aarch64",
    ] {
        let object_of = |module: Module| {
            let mut opts = entry_opts();
            opts.target = perry_codegen::resolve_target_triple(name);
            opts.emit_ir_only = false;
            compile_module(&module, opts).expect("compile")
        };
        for module in [
            shadow_hygiene_module as fn() -> Module,
            top_level_loop_shadow_module,
            closure_captured_write_shadow_module,
        ] {
            let object = object_of(module());
            assert!(holds(&object, "js_gc_init"), "{name}: not an entry object");
            assert!(!holds(&object, "js_shadow_"), "{name}");
            assert!(!holds(&object, "js_gc_loop_safepoint"), "{name}");
            let _pin = NativeRootsPin::shadow();
            assert!(holds(&object_of(module()), "js_shadow_"), "{name}");
        }
    }
}
