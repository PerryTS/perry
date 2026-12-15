use perry_codegen::{compile_module, AppMetadata, CompileOptions};
use perry_hir::types::{ObjectType, PropertyInfo, Type};
use perry_hir::{
    ArrayElement, BinaryOp, CompareOp, Expr, Function, Interface, Module, ModuleInitKind, Stmt,
    UpdateOp,
};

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
        imported_enums: Vec::new(),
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
        nextjs_path_init_modules: Vec::new(),
        lazy_path_init_modules: Vec::new(),
        deferred_module_prefixes: Default::default(),
        module_init_deps: Vec::new(),
        program_has_tla: false,
        program_may_register_loader_hooks: false,
        performance_now_is_clock: false,
        process_stdio_unlinked: false,
        module_graph_has_tla: false,
        is_dynamic_import_target: false,
        namespace_adopts_cjs_exports: false,
        debug_locations: false,
        module_source: None,
        debug_source_line_offset: 0,
        ..Default::default()
    }
}

fn prop(ty: Type) -> PropertyInfo {
    PropertyInfo {
        ty,
        optional: false,
        readonly: false,
    }
}

fn object_type(fields: &[(&str, Type)]) -> Type {
    let mut properties = std::collections::HashMap::new();
    let mut property_order = Vec::new();
    for (name, ty) in fields {
        properties.insert((*name).to_string(), prop(ty.clone()));
        property_order.push((*name).to_string());
    }
    Type::Object(ObjectType {
        name: None,
        properties,
        property_order: Some(property_order),
        index_signature: None,
    })
}

fn base_module(name: &str, body: Vec<Stmt>, interfaces: Vec<Interface>) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: name.to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces,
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
            body,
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
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn ir_for(module: Module) -> String {
    String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap()
}

/// The quiet-site facts the whole-program solve gives a loop
/// `for (let i = 0; i < arr.length; i++) arr[i] = …` over a local Array
/// literal (`perry compile`, `PERRY_FACTS_DUMP`: `arr.length` a quiet read
/// with a primitive value, `arr[i]` a quiet element site). The length hoist
/// keeps `arr.length` only on that word (#14537, `perry_codegen` `quiet`),
/// and a unit test runs no solve. The HIR has offset 0 at both sites.
fn quiet_site_opts() -> CompileOptions {
    let mut elision = perry_codegen::ElisionFacts::default();
    elision.quiet_reads.insert((0, "length".to_string()));
    elision.primitive_reads.insert((0, "length".to_string()));
    elision.quiet_elements.insert(0);
    CompileOptions {
        program_facts: perry_codegen::ProgramFactsView {
            elision: std::sync::Arc::new(elision),
            ..Default::default()
        },
        ..empty_opts()
    }
}

fn block_between<'a>(ir: &'a str, start: &str, end: &str) -> &'a str {
    let start_pos = ir
        .find(start)
        .unwrap_or_else(|| panic!("IR should contain block marker {start}"));
    let block_ir = &ir[start_pos + 1..];
    let end_pos = block_ir
        .find(end)
        .unwrap_or_else(|| panic!("IR block starting at {start} should precede {end}"));
    &block_ir[..end_pos]
}

#[test]
fn scalar_object_literal_skips_pure_unobserved_initializers() {
    let module = base_module(
        "scalar_object_literal_used_fields.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "obj".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Object(vec![
                    ("used".to_string(), Expr::Integer(7)),
                    (
                        "unused".to_string(),
                        Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Add,
                            left: Box::new(Expr::String("drop_".to_string())),
                            right: Box::new(Expr::Integer(1)),
                        },
                    ),
                ])),
            },
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(1)),
                    property: "used".to_string(),
                }),
                0,
            ),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        !ir.contains("call i64 @js_object_alloc"),
        "non-escaping object literal should stay scalar-replaced"
    );
    assert!(
        !ir.contains("call double @js_string_concat_value_box("),
        "pure unobserved field initializer should not be lowered"
    );
}

#[test]
fn scalar_array_literal_skips_pure_unobserved_initializers() {
    let module = base_module(
        "scalar_array_literal_used_indices.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Array(
                    vec![
                        Expr::Integer(7),
                        Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Add,
                            left: Box::new(Expr::String("drop_".to_string())),
                            right: Box::new(Expr::Integer(1)),
                        },
                        Expr::Integer(9),
                    ],
                    None,
                )),
            },
            Stmt::Return(
                Some(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(1)),
                    index: Box::new(Expr::Integer(0)),
                }),
                0,
            ),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        !ir.contains("call i64 @js_array_alloc"),
        "non-escaping array literal should stay scalar-replaced"
    );
    assert!(
        !ir.contains("call double @js_string_concat_value_box("),
        "pure unobserved array initializer should not be lowered"
    );
}

#[test]
fn scalar_object_literal_keeps_observable_unobserved_initializers() {
    let module = base_module(
        "scalar_object_literal_observable_unused.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "obj".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Object(vec![
                    ("used".to_string(), Expr::Integer(7)),
                    ("unused".to_string(), Expr::DateNow),
                ])),
            },
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(1)),
                    property: "used".to_string(),
                }),
                0,
            ),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        ir.contains("call double @js_date_now"),
        "unobserved initializers that are not proven discardable must still be lowered"
    );
}

#[test]
fn scalar_object_literal_keeps_initializers_read_by_update() {
    let module = base_module(
        "scalar_object_literal_update_read.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "obj".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Object(vec![(
                    "count".to_string(),
                    Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::String("4".to_string())),
                        right: Box::new(Expr::Integer(1)),
                    },
                )])),
            },
            Stmt::Return(
                Some(Expr::PropertyUpdate {
                    object: Box::new(Expr::LocalGet(1)),
                    property: "count".to_string(),
                    op: BinaryOp::Add,
                    prefix: false,
                    strict: true,
                    byte_offset: 0,
                    byte_end: 0,
                }),
                0,
            ),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        ir.contains("call double @js_string_concat_value_box("),
        "field initializer read by obj.field++ must still be lowered"
    );
}

fn point_module(name: &str, body: Vec<Stmt>) -> Module {
    base_module(name, body, Vec::new())
}

#[test]
fn numeric_array_literal_avoids_layout_note_calls() {
    let module = base_module(
        "numeric_array_literal.ts",
        vec![Stmt::Return(
            Some(Expr::Array(
                vec![Expr::Number(1.0), Expr::Number(2.0), Expr::Number(3.0)],
                None,
            )),
            0,
        )],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        !ir.contains("call void @js_gc_note_slot_layout"),
        "all-numeric array literals should keep the initial pointer-free layout without slot notes"
    );
}

#[test]
fn mixed_array_literal_emits_layout_note_calls() {
    let module = base_module(
        "mixed_array_literal.ts",
        vec![Stmt::Return(
            Some(Expr::Array(
                vec![Expr::Number(1.0), Expr::String("heap".to_string())],
                None,
            )),
            0,
        )],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        ir.contains("call void @js_gc_note_slot_layout"),
        "mixed array literals should note pointer-bearing slots"
    );
}

#[test]
fn number_typed_local_array_literal_keeps_runtime_layout_note() {
    let module = base_module(
        "number_typed_local_array_literal.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "v".to_string(),
                ty: Type::Number,
                mutable: false,
                init: Some(Expr::String("heap".to_string())),
            },
            Stmt::Return(Some(Expr::Array(vec![Expr::LocalGet(1)], None)), 0),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        ir.contains("call void @js_gc_note_slot_layout"),
        "a number-typed local is not runtime proof that the value is pointer-free"
    );
}

#[test]
fn number_typed_local_array_push_keeps_layout_note_and_barrier() {
    let module = base_module(
        "number_typed_local_array_push.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "v".to_string(),
                ty: Type::Number,
                mutable: false,
                init: Some(Expr::String("heap".to_string())),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Number)),
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Expr(Expr::ArrayPush {
                array_id: 2,
                value: Box::new(Expr::LocalGet(1)),
                field_writeback: None,
            }),
            Stmt::Return(Some(Expr::LocalGet(2)), 0),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);

    assert!(
        ir.contains("call i32 @js_typed_feedback_numeric_array_push_guard"),
        "number-typed array pushes should validate the runtime value before the numeric path"
    );
    assert!(
        ir.contains("call i64 @js_array_push_f64"),
        "wrong runtime values must keep a boxed runtime push fallback"
    );
    // #7480: the fallback PUSH is the subject; the fallback RECORDING is not.
    // This test used to require `record_fallback_call` alongside the push, which
    // conflated the two -- and the recording call is exactly what a default
    // build no longer emits. Asserting its absence keeps the test honest about
    // which of the two survives, and turns it into a second witness for the
    // emission gate on the ordinary `arr.push(x)` shape (`LocalGet` is excluded
    // from `expr_produces_canonical_raw_f64`, so this path is the common one,
    // not an edge case).
    assert!(
        !ir.contains("call void @js_typed_feedback_record_fallback_call"),
        "a default build must not emit the fallback RECORDING call; only the \
         fallback push itself is load-bearing"
    );
}

#[test]
fn c262_array_spread_uses_strict_iterator_append_and_preserves_holes() {
    let module = base_module(
        "c262_array_spread.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "iter".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Array(vec![Expr::Number(2.0)], None)),
            },
            Stmt::Return(
                Some(Expr::ArraySpread(vec![
                    ArrayElement::Expr(Expr::Number(1.0)),
                    ArrayElement::Hole,
                    ArrayElement::Spread(Expr::LocalGet(1)),
                ])),
                0,
            ),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        ir.contains("call i64 @js_array_push_hole"),
        "elisions should append a hole sentinel, not undefined"
    );
    assert!(
        ir.contains("call i64 @js_array_spread_append"),
        "spread operands should go through strict iterator materialization"
    );
}

#[test]
fn c262_array_has_own_property_uses_object_prototype_dispatch() {
    let module = base_module(
        "c262_array_has_own_property.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Any)),
                mutable: false,
                init: Some(Expr::Array(vec![Expr::Bool(true)], None)),
            },
            Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::LocalGet(1)),
                        property: "hasOwnProperty".to_string(),
                    }),
                    args: vec![Expr::String("0".to_string())],
                    type_args: vec![],
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            ),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    // The method site's cold call (`js_method_call_slow`) is the universal
    // dispatch for every receiver the layout probe cannot describe.
    assert!(
        ir.contains("call double @js_typed_feedback_native_call_method")
            || ir.contains("call double @js_method_call_slow("),
        "array hasOwnProperty should dispatch through Object.prototype semantics:\n{ir}"
    );
}

#[test]
fn c262_addition_assignment_operands_use_dynamic_add_helper() {
    let module = base_module(
        "c262_addition_order.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "y".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Number(0.0)),
            },
            Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::LocalSet(1, Box::new(Expr::Number(1.0)))),
                    right: Box::new(Expr::LocalGet(1)),
                }),
                0,
            ),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    assert!(
        ir.contains("call double @js_dynamic_string_or_number_add"),
        "addition with assignment/GetValue operands should preserve ToPrimitive ordering"
    );
}

/// `probe() { let arr: number[] = [0, 0, 0]; for (let i = 0; i < arr.length; i++) arr[i] = i + 1; return arr }`
fn bounded_integer_array_store_module() -> Module {
    base_module(
        "bounded_integer_array_store.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Number)),
                mutable: true,
                init: Some(Expr::Array(
                    vec![Expr::Number(0.0), Expr::Number(0.0), Expr::Number(0.0)],
                    None,
                )),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(2)),
                    right: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::LocalGet(1)),
                        property: "length".to_string(),
                    }),
                }),
                update: Some(Expr::Update {
                    id: 2,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                // `arr[i] = i + 1`: integer-classified but neither iota nor
                // constant, so the #4957 bulk-fill matcher
                // (`match_numeric_bulk_fill_loop`) does NOT fire and the loop
                // keeps exercising the per-element guarded store path this
                // test is about. The plain `arr[i] = i` shape now lowers to
                // `js_array_fill_f64_iota_len_extend` — covered by
                // `numeric_iota_fill_loop_uses_bulk_helper_without_barrier`
                // below.
                body: vec![Stmt::Expr(Expr::index_set_at(
                    Box::new(Expr::LocalGet(1)),
                    Box::new(Expr::LocalGet(2)),
                    Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::LocalGet(2)),
                        right: Box::new(Expr::Integer(1)),
                    }),
                    0,
                ))],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
        Vec::new(),
    )
}

#[test]
fn bounded_integer_array_store_omits_layout_note_and_barrier() {
    let module = bounded_integer_array_store_module();
    let ir = String::from_utf8(compile_module(&module, quiet_site_opts()).unwrap()).unwrap();

    assert!(
        ir.contains("idxset.bounded_numeric_fast") && ir.contains("store double"),
        "bounded numeric array store should inline the guarded raw-f64 payload store"
    );
    assert!(
        !ir.contains("call i32 @js_array_numeric_set_f64_unboxed"),
        "bounded numeric array store should not call the redundant raw-f64 set helper"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_numeric_array_index_set_guard"),
        "bounded numeric array stores must guard that the runtime layout is still raw-f64"
    );
    assert!(
        ir.contains("call double @js_typed_feedback_array_index_set_fallback_boxed"),
        "guarded bounded stores need a boxed fallback when the array downgraded"
    );
    assert!(
        !ir.contains("call void @js_gc_note_slot_layout"),
        "integer store into a numeric array should not update slot layout"
    );
    assert!(
        !ir.contains("call void @js_write_barrier_slot"),
        "integer store into a numeric array should not emit a slot barrier"
    );
}

/// The twin: without the quiet-site facts the loop's sites may run program
/// code (no solve, or an `arr` the solve does not prove a plain Array), the
/// length hoist is refused (#14537) and no store takes the bounded arm; the
/// loop reads `arr.length` live in its condition.
#[test]
fn bounded_integer_array_store_without_quiet_facts_takes_no_bounded_arm() {
    let ir = ir_for(bounded_integer_array_store_module());
    assert!(
        !ir.contains("idxset.bounded"),
        "without the facts' word on the loop's sites no store may take the bounded arm:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_value_length_property_f64("),
        "premise: the refused loop reads its length at every step:\n{ir}"
    );
}

#[test]
fn numeric_iota_fill_loop_uses_bulk_helper_without_barrier() {
    // #4957 lowers `for (let i = 0; i < arr.length; i++) arr[i] = i` over a
    // numeric array to a bulk iota fill instead of per-element guarded
    // stores. Pin that lowering — and that the bulk path, like the
    // per-element one, emits no layout note and no slot barrier for raw-f64
    // payloads.
    let module = base_module(
        "numeric_iota_fill_loop.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Number)),
                mutable: true,
                init: Some(Expr::Array(
                    vec![Expr::Number(0.0), Expr::Number(0.0), Expr::Number(0.0)],
                    None,
                )),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(2)),
                    right: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::LocalGet(1)),
                        property: "length".to_string(),
                    }),
                }),
                update: Some(Expr::Update {
                    id: 2,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::index_set_at(
                    Box::new(Expr::LocalGet(1)),
                    Box::new(Expr::LocalGet(2)),
                    Box::new(Expr::LocalGet(2)),
                    0,
                ))],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);

    assert!(
        ir.contains("call i64 @js_array_fill_f64_iota_len_extend"),
        "iota fill over `arr.length` should lower to the bulk iota helper"
    );
    assert!(
        !ir.contains("call i32 @js_array_numeric_set_f64_unboxed"),
        "bulk-fill loop should not also emit per-element raw-f64 stores"
    );
    assert!(
        !ir.contains("call void @js_gc_note_slot_layout"),
        "bulk iota fill of a numeric array should not update slot layout"
    );
    assert!(
        !ir.contains("call void @js_write_barrier_slot"),
        "bulk iota fill of a numeric array should not emit a slot barrier"
    );
}

#[test]
fn integer_arithmetic_array_push_omits_inbounds_layout_note_and_barrier() {
    let module = base_module(
        "integer_arithmetic_array_push.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Number)),
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(2)),
                    right: Box::new(Expr::Integer(8)),
                }),
                update: Some(Expr::Update {
                    id: 2,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::ArrayPush {
                    array_id: 1,
                    value: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Mul,
                        left: Box::new(Expr::LocalGet(2)),
                        right: Box::new(Expr::Number(1.5)),
                    }),
                    field_writeback: None,
                })],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);

    // #7494: this used to pin the GUARDED-tier block shape
    // (`apush.numeric_fast`/`apush.numeric_fallback`, from `array_push.rs`'s
    // `js_typed_feedback_numeric_array_push_guard` + `js_array_numeric_push_
    // f64_unboxed` pair). That tier only fires when `keep_guarded_numeric_
    // push` is true — typed-feedback recording compiled in
    // (`PERRY_TYPED_FEEDBACK`, unset in this harness), OR the pushed value is
    // NOT provably canonical-raw-f64. #6915 (Repsel 4a.1, landed 2026-07-28,
    // well before this test last passed) added the opposite-case tier: with
    // feedback off and a value that IS canonical-raw-f64 by construction —
    // `i * 1.5` is a `Number` arithmetic chain, which `expr_produces_
    // canonical_raw_f64` admits — the push skips the runtime guard and the
    // unboxed-push helper entirely and takes the plain inline-store tier
    // (`apush.fwd`/`apush.nofwd`/`apush.inbounds`/`apush.realloc`/
    // `apush.merge`), whose own inline checks (forwarding, integrity,
    // capacity) are provably equivalent for this value/array combination.
    // That is a real lowering change, not a regression: `cargo test -p
    // perry-codegen --test typed_shape_descriptors` on this worktree shows
    // the inline tier is what a default build emits today, ending in a bare
    // `store double %v, ptr %element_ptr` with no guard call at all.
    //
    // The PROPERTY this test exists to protect survives that change intact:
    // a push whose value is proven non-pointer by construction must never
    // touch the per-slot layout mask or the write barrier
    // (`array_store_needs_layout_note` / `array_store_needs_write_barrier`,
    // consulted before EITHER tier is chosen, both answer `false` for this
    // array/value pair). Assert that property directly, over the whole
    // function, instead of re-deriving a block window for whichever tier is
    // current — a positional window is exactly what stopped this test from
    // seeing its own subject once the tier changed.
    assert!(
        ir.contains("call i64 @js_array_push_f64"),
        "sanity: the loop's push must still reach SOME push lowering (both \
         tiers call this on their slow/grow edge) — this catches the \
         property checks below going vacuous if a future change folds the \
         push away entirely:\n{ir}"
    );
    assert!(
        ir.contains("fmul double") && ir.contains("1.5"),
        "sanity: the pushed value's own arithmetic (`i * 1.5`) must still be \
         computed, not constant-folded away:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_gc_note_slot_layout"),
        "integer arithmetic push value should not update slot layout:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_write_barrier_slot"),
        "integer arithmetic push value should not emit a slot barrier:\n{ir}"
    );
}

#[test]
fn pointer_store_into_numeric_array_keeps_layout_note_and_barrier() {
    let module = base_module(
        "pointer_store_into_numeric_array.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "child".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Object(Vec::new())),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Number)),
                mutable: true,
                init: Some(Expr::Array(vec![Expr::Number(0.0)], None)),
            },
            Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(2)),
                Box::new(Expr::Integer(0)),
                Box::new(Expr::LocalGet(1)),
                0,
            )),
            Stmt::Return(Some(Expr::LocalGet(2)), 0),
        ],
        Vec::new(),
    );

    let ir = ir_for(module);
    let inbounds_ir = block_between(&ir, "\nidxset.inbounds.", "\nidxset.check_cap.");

    // #9237: the layout note took the same treatment #7715 gave the barrier
    // below — it now sits behind a live test of the stored value (and of the
    // slot's previous value, since a pointer overwritten by a scalar is still a
    // transition the runtime must see), rather than inline in `idxset.inbounds`.
    // So this follows the EDGE too: the arm must branch into the gate, and the
    // gate must still hold the note. Asserting only that the call exists
    // somewhere would pass even if this arm stopped reaching it.
    // The arm first settles the element kind (arrayread S2: the F64 bits
    // are cleared BEFORE a non-Number is written), then continues in
    // `idxset.inbounds.kind.done`, which is where it branches into the gate.
    let kind_done_ir = block_between(
        &ir,
        "\nidxset.inbounds.kind.done.",
        "\nidxset.inbounds.gc_bookkeeping.",
    );
    assert!(
        inbounds_ir.contains("label %idxset.inbounds.kind.done.")
            && kind_done_ir.contains("label %idxset.inbounds.gc_bookkeeping."),
        "the in-bounds arm no longer branches into the #9237 pointer gate, so a \
         pointer store here reaches no layout note at all:\n{inbounds_ir}\n{kind_done_ir}"
    );
    let note_gate_ir = block_between(
        &ir,
        "\nidxset.inbounds.gc_bookkeeping.",
        "\nidxset.inbounds.gc_bookkeeping.done.",
    );
    assert!(
        note_gate_ir.contains("call void @js_gc_note_slot_layout"),
        "pointer stores into statically numeric arrays must update slot layout:\n{note_gate_ir}"
    );
    // #7715: the barrier still exists and is still reached from this arm, but
    // it now sits in its own block behind a live test of the stored value (and
    // then of the parent's generation) rather than inline in `idxset.inbounds`.
    // So the assertion follows the EDGE: the in-bounds arm must branch into the
    // gate, and the block the gate leads to must still hold the call. Asserting
    // only that the call exists somewhere in the module would pass even if this
    // arm stopped reaching it.
    // The edge is asserted on the whole module rather than on the text between
    // `idxset.inbounds.` and `idxset.check_cap.`: #9237 inserted the pointer and
    // raw-f64 gates into this arm's chain, and their blocks are emitted after
    // `check_cap`, so a region-slice of the IR no longer contains the branch even
    // though the arm still reaches it (`inbounds` → `gc_bookkeeping` →
    // `numnote` → `barrier.maybe` → `barrier`). The label is named for this arm
    // and no other arm emits it, so a branch to it is still evidence that THIS
    // arm reaches the barrier — which is what the assertion is for.
    assert!(
        ir.contains("label %idxset.inbounds.barrier.maybe."),
        "the in-bounds arm no longer branches into the #7715 value gate, so a \
         pointer store here reaches no barrier at all:\n{ir}"
    );
    let gate_ir = block_between(
        &ir,
        "\nidxset.inbounds.barrier.maybe.",
        "\nidxset.inbounds.barrier.done.",
    );
    assert!(
        gate_ir.contains("call void @js_write_barrier_slot"),
        "pointer stores into statically numeric arrays must emit slot barriers:\n{gate_ir}"
    );
    // GC_FLAG_TENURED | GC_FLAG_ARENA, skipped only for an untenured arena
    // parent.
    assert!(
        gate_ir.contains(", 34\n") && gate_ir.contains(" = icmp ne i8 "),
        "the gate between the store and the barrier is not the #7511 parent \
         generation test:\n{gate_ir}"
    );
    // A non-pointer store can drop a pointer the marking snapshot holds: the
    // value gate's other edge tests the marking byte before that same gate.
    let satb_ir = block_between(
        &ir,
        "\nidxset.inbounds.satb_numeric.",
        "\nidxset.inbounds.satb_numeric.gate.",
    );
    assert!(
        satb_ir.contains("@PERRY_GC_SATB_MARKING"),
        "a non-pointer overwrite must log the dropped word while a cycle \
         marks:\n{satb_ir}"
    );
}

// The `PERRY_UNBOXED_OBJECT_FIELDS` prototype was deleted (Phase 4b cleanup):
// its write path was bit-identical to the default typed-shape path and its
// read side was never implemented. This test pins the default path the flag
// used to bypass: exact `{x, y}` number literals go through the shape-cache
// allocator, indexed setters, and a typed-shape descriptor install.
#[test]
fn point_literal_uses_typed_shape_path() {
    let point_ty = object_type(&[("x", Type::Number), ("y", Type::Number)]);
    let module = point_module(
        "unboxed_point_off.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "p".to_string(),
                ty: point_ty,
                mutable: false,
                init: Some(Expr::Object(vec![
                    ("x".to_string(), Expr::Number(1.5)),
                    ("y".to_string(), Expr::Number(2.5)),
                ])),
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
    );

    let ir = ir_for(module);
    assert!(ir.contains("call i64 @js_object_alloc_with_shape"));
    assert!(ir.contains("call void @js_object_set_field"));
    assert!(!ir.contains("js_gc_init_typed_shape_layout"));
}
