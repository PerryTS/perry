//! Mutable-cell slots are precise roots now that cells move with the GC.

use crate::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, ModuleInitKind, Stmt};

fn ir_opts() -> CompileOptions {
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

const ACC: u32 = 101;
const BUMP: u32 = 102;
const PLAIN: u32 = 103;

/// `function f() { let acc = []; const bump = () => { acc = [1]; };
/// let plain = []; bump(); return plain; }`
///
/// `acc` is captured AND mutated by `bump`, so `collect_boxed_vars` boxes it;
/// `plain` has the identical pointer-bearing init but no capture, so it keeps
/// an ordinary rooted slot.
fn module_with_boxed_local() -> Module {
    let mut m = Module::new("boxed_root.ts");
    let f = Function {
        byte_offset: 0,
        id: 1,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: ACC,
                name: "acc".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: BUMP,
                name: "bump".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: 0,
                    func_id: 2,
                    params: Vec::new(),
                    return_type: Type::Any,
                    body: vec![Stmt::Expr(Expr::LocalSet(
                        ACC,
                        Box::new(Expr::Array(vec![Expr::Integer(1)], None)),
                    ))],
                    captures: vec![ACC],
                    mutable_captures: vec![ACC],
                    captures_this: false,
                    captures_new_target: false,
                    construct_only: false,
                    enclosing_class: None,
                    is_arrow: true,
                    is_async: false,
                    is_generator: false,
                    is_strict: false,
                }),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: PLAIN,
                name: "plain".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::LocalGet(BUMP)),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            Stmt::Return(Some(Expr::LocalGet(PLAIN)), 0),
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
    };
    m.functions.push(f);
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// The `define` block that contains `needle` — the boxed function's body,
/// found by content rather than by name so the module-prefix naming scheme
/// cannot silently retarget the assertions.
fn define_containing<'a>(ir: &'a str, needle: &str) -> &'a str {
    let mut starts: Vec<usize> = vec![0];
    let mut from = 0usize;
    while let Some(i) = ir[from..].find("\ndefine ") {
        starts.push(from + i + 1);
        from = from + i + 1;
    }
    starts.push(ir.len());
    for pair in starts.windows(2) {
        let block = &ir[pair[0]..pair[1]];
        if block.starts_with("define") && block.contains(needle) {
            return block;
        }
    }
    panic!("no define block contains `{needle}`");
}

#[test]
fn a_boxed_locals_slot_is_a_native_gc_root() {
    let _native = crate::codegen::helpers::NativeRootsPin::native();
    let ir = String::from_utf8(compile_module(&module_with_boxed_local(), ir_opts()).unwrap())
        .expect("LLVM IR should be UTF-8");
    let f = define_containing(&ir, "@js_box_alloc_bits");

    // Premise 1: `acc` really is boxed — the fixture would otherwise assert
    // about a lowering that never ran.
    let alloc_line = f
        .lines()
        .find(|l| l.contains("call i64 @js_box_alloc_bits"))
        .expect("boxed local must allocate its box");
    let box_reg = alloc_line
        .trim()
        .split(" = ")
        .next()
        .expect("box alloc must name a result register")
        .to_string();

    // Premise 2: the unboxed twin keeps a rooted, addrspace(1)-retyped slot,
    // so the box slot's missing root below is the gate's doing — not a
    // collector that stopped rooting array-holding locals.
    assert!(
        f.contains("alloca ptr addrspace(1)"),
        "the unboxed twin must still lower a precise root:\n{f}"
    );

    let slot = crate::testing::temp_slots::slot_holding(f, &box_reg)
        .unwrap_or_else(|| panic!("GC box allocation must be stored in a root:\n{f}"));
    assert!(
        f.contains(&format!("{slot} = alloca ptr addrspace(1)")),
        "the box's own stored home must be relocatable:\n{f}"
    );
}
