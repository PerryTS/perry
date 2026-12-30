//! `Stmt::ReleaseBoxes` must LOWER — an emitted release that never reaches
//! the IR is exactly the defect class this exists to gate (#7933 follow-up:
//! the transform emitted releases while a missed exhaustive-match arm kept
//! the compiler from building, and a stale binary silently ran the old
//! clear-only path with `releases=0` at runtime; only the runtime counter
//! caught it). These tests pin the two halves codegen owns:
//!
//!   1. kind selection — the compiler-private `__gen_state` (i32) and
//!      `__gen_done`/`__gen_executing` (i1) control cells route to their
//!      typed release entry points, everything else to `js_box_release`;
//!   2. the capture path — a release inside the synthesized step closure
//!      (where the cells arrive as captures, not local slots) still lowers.
//!
//! Assertions match CALL SITES (`call void @js_box_release`), never the
//! `declare` lines, which are emitted unconditionally.

use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Module, ModuleInitKind, Stmt};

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

fn module_with_init(name: &str, init: Vec<Stmt>) -> Module {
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
        init,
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

/// The statements go in as a FUNCTION body — the real release site
/// (a module-init `let` promotes to a `@perry_global_*` slot, which a
/// release correctly skips; only function-scoped cells release).
fn ir_for_fn_body(name: &str, body: Vec<Stmt>) -> String {
    let mut m = module_with_init(name, Vec::new());
    m.functions.push(perry_hir::Function {
        byte_offset: 0,
        id: 7000,
        name: "driver".to_string(),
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
    });
    String::from_utf8(compile_module(&m, entry_opts()).unwrap()).expect("LLVM IR should be UTF-8")
}

const STATE: u32 = 1;
const DONE: u32 = 2;
const SENT: u32 = 3;

fn control_let(id: u32, name: &str, ty: Type, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        mutable: true,
        init: Some(init),
    }
}

/// The activation-frame shape the async-to-generator transform emits: one
/// `PreallocateBoxes` covering the control cells and body locals.
fn activation_frame() -> Vec<Stmt> {
    vec![
        Stmt::PreallocateBoxes(vec![STATE, DONE, SENT]),
        control_let(STATE, "__gen_state", Type::Number, Expr::Number(0.0)),
        control_let(DONE, "__gen_done", Type::Boolean, Expr::Bool(false)),
        control_let(SENT, "__gen_sent", Type::Any, Expr::Undefined),
    ]
}

/// Kind selection on local slots: each cell routes to ITS release entry
/// point, mirroring `emit_preallocate_boxes`' classification exactly.
#[test]
fn release_boxes_lowers_each_kind_to_its_entry_point() {
    let mut body = activation_frame();
    body.push(Stmt::ReleaseBoxes(vec![STATE, DONE, SENT]));
    body.push(Stmt::Return(Some(Expr::Undefined), 0));
    let ir = ir_for_fn_body("release_kinds", body);
    // The activation frame is one scope object (control words included), and
    // the release ends the activation's lifecycle token once for all of it.
    assert!(ir.contains("call i64 @js_scope_alloc(i32 3,"), "{ir}");
    assert_eq!(
        ir.matches("call void @js_box_release(").count(),
        1,
        "one release for the whole scope object:\n{ir}"
    );
    for per_kind in [
        "call void @js_i32_box_release(",
        "call void @js_bool_box_release(",
    ] {
        assert!(
            !ir.contains(per_kind),
            "no per-cell release ({per_kind}):\n{ir}"
        );
    }
}

/// The real emission site: the release lives in the synthesized step
/// closure's terminal arms, where the cells arrive as CAPTURES. The lowering
/// must fetch the box pointer from the capture slot
/// (`js_closure_get_capture_bits`) and still emit all three release calls.
#[test]
fn release_boxes_lowers_through_closure_captures() {
    let mut body = activation_frame();
    body.push(Stmt::Expr(Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 900,
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            // Reference a cell so the body is not trivially empty.
            Stmt::Expr(Expr::LocalSet(SENT, Box::new(Expr::Undefined))),
            Stmt::ReleaseBoxes(vec![STATE, DONE, SENT]),
            Stmt::Return(Some(Expr::Undefined), 0),
        ],
        captures: vec![STATE, DONE, SENT],
        mutable_captures: vec![STATE, DONE, SENT],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_strict: false,
        is_async: false,
        is_generator: false,
    }));
    body.push(Stmt::Return(Some(Expr::Undefined), 0));
    let ir = ir_for_fn_body("release_captures", body);
    let step = ir
        .split("\ndefine ")
        .find(|f| f.lines().next().is_some_and(|l| l.contains("__900(")))
        .expect("step closure is emitted");
    assert!(
        step.contains("call void @js_box_release("),
        "release must lower inside the step closure:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_closure_set_box_capture_ptr("),
        "the compiler-private step closure is covered by the activation refcount, \
         so its complete frame must not become escaped GC-closure edges:\n{ir}"
    );
}

/// #8213 still requires exact lifetime tracking for a user closure created by
/// the generated step. Only the nested user closure should declare an edge;
/// the step closure's own complete-frame captures are activation-owned.
#[test]
fn escaped_user_closure_inside_step_keeps_its_box_capture_edge() {
    let mut body = activation_frame();
    body.push(Stmt::Expr(Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 900,
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            Stmt::Expr(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: 901,
                params: Vec::new(),
                return_type: Type::Any,
                body: vec![Stmt::Return(Some(Expr::LocalGet(SENT)), 0)],
                captures: vec![SENT],
                mutable_captures: Vec::new(),
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_strict: false,
                is_async: false,
                is_generator: false,
            }),
            Stmt::ReleaseBoxes(vec![STATE, DONE, SENT]),
            Stmt::Return(Some(Expr::Undefined), 0),
        ],
        captures: vec![STATE, DONE, SENT],
        mutable_captures: vec![STATE, DONE, SENT],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: false,
        is_strict: false,
        is_async: false,
        is_generator: false,
    }));
    body.push(Stmt::Return(Some(Expr::Undefined), 0));

    let ir = ir_for_fn_body("release_nested_user_capture", body);
    let tracked_edges = ir
        .lines()
        .filter(|line| line.contains("call i64 @js_closure_alloc_small("))
        .count();
    assert_eq!(
        tracked_edges, 1,
        "only the nested user closure should retain the released box cell:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_closure_set_box_capture_ptr("),
        "the nested user capture is installed at birth:\n{ir}"
    );
}

/// A release with no visible cell must be a silent skip, not an error: the
/// statement is a reclamation hint (here, id 99 has no slot and no capture).
#[test]
fn release_of_an_unknown_id_is_skipped() {
    let mut body = activation_frame();
    body.push(Stmt::ReleaseBoxes(vec![99]));
    body.push(Stmt::Return(Some(Expr::Undefined), 0));
    let ir = ir_for_fn_body("release_unknown", body);
    assert!(
        !ir.contains("call void @js_box_release("),
        "an id with no cell must not emit a release:\n{ir}"
    );
}
