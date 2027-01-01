//! Compiled loops carry no GC poll: allocation itself collects.
//!
//! A loop that allocates reaches a collection point at each birth, and a loop
//! that allocates nothing owes none. A worker's termination does not use this
//! poll: `inprocess/loop_interrupt.rs` places its own at every back edge.

use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Export, Expr, Module, ModuleInitKind, Stmt, UpdateOp};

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

/// The back-edge poll is gated behind `PERRY_GC_MOVING_LOOP_POLLS`, which
/// defaults OFF. Every assertion in this file is about WHICH loops keep the
/// poll, so with the knob unset the emitter returns before the purity analysis
/// runs and six of these tests fail for a reason that has nothing to do with
/// what they test.
///
/// That is how they went red: the knob arrived with the moving-GC work and
/// nothing here turned it on, while integration suites under `crates/*/tests/`
/// do not run per-PR, so nobody saw it. `moving_safepoint_polls_enabled`
/// caches in a `OnceLock`, so this must run before the first codegen call —
/// every helper that produces IR goes through here.
fn enable_back_edge_polls() {
    // Every test in this binary writes this same value, so racing writers agree.
    unsafe { std::env::set_var("PERRY_GC_MOVING_LOOP_POLLS", "1") };
}

fn ir_for(name: &str, init: Vec<Stmt>) -> String {
    enable_back_edge_polls();
    String::from_utf8(compile_module(&module_with_init(name, init), entry_opts()).unwrap())
        .expect("LLVM IR should be UTF-8")
}

/// Same, but `exported` names are exported module variables — which is what
/// promotes a module-level `let` to a `@perry_global_*` slot.
fn ir_for_with_exported_vars(name: &str, init: Vec<Stmt>, exported: &[&str]) -> String {
    enable_back_edge_polls();
    let mut m = module_with_init(name, init);
    m.exported_objects = exported.iter().map(|s| s.to_string()).collect();
    // #8383: module-global promotion now requires a matching `Export::Named`
    // entry (deriving it from `exported_objects` alone could globalize an
    // unrelated local sharing the public name), so the fixture must declare
    // one for each name to still exercise the module-global path.
    m.exports = exported
        .iter()
        .map(|s| Export::Named {
            local: s.to_string(),
            exported: s.to_string(),
        })
        .collect();
    String::from_utf8(compile_module(&m, entry_opts()).unwrap()).expect("LLVM IR should be UTF-8")
}

/// A CALL to the poll. The `declare void @js_gc_loop_safepoint()` line is
/// emitted unconditionally, so only a call site counts.
const POLL: &str = "call void @js_gc_loop_safepoint()";

const N: u32 = 1;
const SUM: u32 = 2;
const I: u32 = 3;

fn let_stmt(id: u32, name: &str, ty: Type, init: Expr) -> Stmt {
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

/// `for (let i = 0; i < n; i++) { <body> }`, with `n` and `sum` declared at
/// module scope from the caller's declarations.
///
/// Note that the DECLARED type is not what decides inertness — the pointer
/// scan tracks the values a local actually receives, so `let n: any = 1000`
/// is still proven numeric, and correctly so. To make a local coercible it has
/// to actually be handed a heap value, which is what `coercible()` does.
fn counted_loop(n: Stmt, sum: Stmt, body: Vec<Stmt>) -> Vec<Stmt> {
    let mut stmts = vec![n, sum];
    stmts.extend(counted_loop_only(body));
    stmts
}

/// Just the `for` statement, for fixtures that declare `n` / `sum` themselves.
fn counted_loop_only(body: Vec<Stmt>) -> Vec<Stmt> {
    vec![Stmt::For {
        init: Some(Box::new(let_stmt(I, "i", Type::Number, Expr::Number(0.0)))),
        condition: Some(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(I)),
            right: Box::new(Expr::LocalGet(N)),
        }),
        update: Some(Expr::Update {
            id: I,
            op: UpdateOp::Increment,
            prefix: false,
        }),
        body,
    }]
}

/// `sum = sum + <rhs>`.
/// A local that provably holds a heap value: `any`-typed and initialized with
/// an object. Whatever that object's `valueOf` does is arbitrary JS, so every
/// coercion of this local is a potential allocation — and the shadow-slot scan
/// reserves it a slot, which is the fact `expr_is_inert_primitive` reads.
fn coercible(id: u32, name: &str) -> Stmt {
    let_stmt(id, name, Type::Any, Expr::Object(Vec::new()))
}

/// A local proven to hold a number.
fn numeric(id: u32, name: &str, v: f64) -> Stmt {
    let_stmt(id, name, Type::Number, Expr::Number(v))
}

fn accumulate(rhs: Expr) -> Vec<Stmt> {
    vec![Stmt::Expr(Expr::LocalSet(
        SUM,
        Box::new(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(Expr::LocalGet(SUM)),
            right: Box::new(rhs),
        }),
    ))]
}

// ------------------------------------------------------------ the win ------

/// The headline case. Condition, body and update are all proven-numeric, so
/// no back edge may emit a poll.
#[test]
fn proven_numeric_counted_loop_emits_no_back_edge_poll() {
    let ir = ir_for(
        "loop_poll_numeric.ts",
        counted_loop(
            numeric(N, "n", 1000.0),
            numeric(SUM, "sum", 0.0),
            accumulate(Expr::Number(1.0)),
        ),
    );
    assert!(
        !ir.contains(POLL),
        "a loop that allocates nothing must emit no back-edge poll — \
         `i < n`, `sum + 1` and `i++` are all over proven-numeric locals:\n{ir}"
    );
}

// ------------------------------------------- loops that can allocate ------

/// Allocation itself collects, so no loop carries a poll, whatever its bound,
/// accumulator or body can run. WEAKER than the purity proof this file used to
/// pin: these loops differ from the one above in what they can reach only.
#[test]
fn a_loop_that_can_allocate_emits_no_back_edge_poll() {
    let concat = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::String("a".to_string())),
        right: Box::new(Expr::String("b".to_string())),
    };
    let set = |value: Expr| vec![Stmt::Expr(Expr::LocalSet(SUM, Box::new(value)))];
    let one = || accumulate(Expr::Number(1.0));
    for (name, n, sum, body) in [
        ("bound", coercible(N, "n"), numeric(SUM, "sum", 0.0), one()),
        ("acc", numeric(N, "n", 1000.0), coercible(SUM, "sum"), one()),
        (
            "concat",
            numeric(N, "n", 1000.0),
            coercible(SUM, "sum"),
            set(concat),
        ),
    ] {
        let ir = ir_for(&format!("loop_{name}.ts"), counted_loop(n, sum, body));
        assert!(!ir.contains(POLL), "{name}:\n{ir}");
    }
    let init = counted_loop(numeric(N, "n", 1000.0), numeric(SUM, "sum", 0.0), one());
    let ir = ir_for_with_exported_vars("loop_module_global.ts", init, &["sum"]);
    assert!(!ir.contains(POLL), "module global:\n{ir}");
}

/// The collection point of an allocating loop is in front of its allocation:
/// every birth of the body has the native entry on the line before it. That
/// the entry and the slow path collect is `gc/tests/scan_service.rs`'s.
#[test]
fn an_object_literal_in_the_body_reaches_a_collection_point_at_its_birth() {
    let ir = ir_for(
        "loop_object.ts",
        counted_loop(
            numeric(N, "n", 1000.0),
            let_stmt(SUM, "sum", Type::Any, Expr::Undefined),
            vec![Stmt::Expr(Expr::LocalSet(
                SUM,
                Box::new(Expr::Object(Vec::new())),
            ))],
        ),
    );
    let lines: Vec<&str> = ir.lines().collect();
    let births: Vec<usize> = (1..lines.len())
        .filter(|&at| lines[at].contains("call i64 @js_object_alloc_plain("))
        .collect();
    assert!(!births.is_empty(), "the body allocates:\n{ir}");
    for at in births {
        assert!(
            lines[at - 1].contains("call void @js_gc_native_entry()"),
            "a birth without a collection point in front of it:\n{ir}"
        );
    }
}
