//! #7871 / #7908: allocation-hot functions and closures take the INLINE bump
//! allocator.
//!
//! Small exact births take the emitted bump even when an indirect factory or
//! cross-module caller hides hotness. Larger births retain the hot-site
//! admission from `new_site_is_in_loop` and `collect_alloc_hot_functions`.
//!
//! This is a liveness gate: an outlined allocator has identical observable
//! behavior, so output parity cannot detect losing the emitted mechanism.
//! Assert on CALL/LABEL forms, and separately keep large cold births outlined.

use crate::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{
    BinaryOp, Class, ClassField, CompareOp, Expr, Function, Module, ModuleInitKind, Param, Stmt,
};

/// Emitted only by the inline bump allocator. Both are CALL/LABEL forms, not
/// bare symbol names: `runtime_decls` emits a `declare` for
/// `js_inline_arena_slow_alloc` into every module whether or not anything calls
/// it, so a symbol-presence check answers "the runtime exists", not "the
/// inline allocator was chosen". (The first draft of this file asserted on the
/// bare name and the negative arm failed against a correctly-outlined module.)
const INLINE_SLOW_CALL: &str = "call ptr @js_inline_arena_slow_alloc(";
const INLINE_FAST_BLOCK: &str = "\nalloc.fast";
/// Emitted only by the outlined allocator.
const OUTLINED_CALL: &str = "call i64 @js_object_alloc_class_inline_keys";
/// Rung 2's outlined entry has an explicit ShapeId argument.
const STAMPED_OUTLINED_CALL: &str = "call i64 @js_object_alloc_class_inline_keys_stamped(";
/// One mint per class at module init, never per allocation.
const SHAPE_MINT_CALL: &str = "call i32 @js_object_layout_for_class_keys_static(";
/// #8122: the inline allocator's 16-byte header prefix — packed GcHeader word
/// + `class_id | ShapeId << 32` — is composed ONCE at module init into a
///   per-class `<2 x i64>` global, entry-hoisted like the keys global, and
///   stored with one vector store per allocation.
const HEADER_IMAGE_COMPOSE: &str = "insertelement <2 x i64> <i64 ";
const HEADER_IMAGE_GLOBAL_LOAD: &str = "load <2 x i64>, ptr @perry_class_header_image_";
const HEADER_IMAGE_STORE: &str = "store <2 x i64> %";

const N_ID: u32 = 11;
const WALK_ID: u32 = 700;
const FACTORY_METHOD_ID: u32 = 701;
const STAGE_LOCAL_BASE: u32 = 800;
const STAGE_FUNC_BASE: u32 = 900;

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
        module_requests: Vec::new(),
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

fn cell_class() -> Class {
    Class {
        id: 3,
        name: "Cell".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![ClassField {
            byte_offset: 0,
            origin: perry_hir::ClassFieldOrigin::Definition,
            name: "v".to_string(),
            key_expr: None,
            ty: Type::Number,
            init: None,
            is_private: false,
            is_readonly: false,
            decorators: Vec::new(),
        }],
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
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

fn tiny_factory_class(prefix_stmts: usize) -> Class {
    let mut body = Vec::new();
    for i in 0..prefix_stmts {
        body.push(Stmt::Expr(Expr::Number(i as f64)));
    }
    body.push(Stmt::Return(
        Some(Expr::New {
            byte_end: 0,
            class_name: "Cell".to_string(),
            args: vec![Expr::Number(1.0)],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }),
        0,
    ));
    Class {
        id: 4,
        name: "Factory".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: Vec::new(),
        constructor: None,
        methods: vec![Function {
            byte_offset: 0,
            id: FACTORY_METHOD_ID,
            name: "make".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Named("Cell".to_string()),
            body,
            is_async: false,
            is_generator: false,
            is_strict: true,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }],
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        computed_members: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

fn tiny_factory_module(prefix_stmts: usize) -> Module {
    let mut module = Module::new("tiny_factory.ts");
    module.classes = vec![cell_class(), tiny_factory_class(prefix_stmts)];
    module.init_kind = ModuleInitKind::Eager;
    module
}

fn tiny_factory_budget_module(method_count: u32) -> Module {
    let mut factory = tiny_factory_class(0);
    let template = factory.methods.pop().expect("factory method template");
    factory.methods = (0..method_count)
        .map(|offset| {
            let mut method = template.clone();
            method.id = FACTORY_METHOD_ID + offset;
            method.name = format!("make{offset}");
            method
        })
        .collect();

    let mut module = Module::new("tiny_factory_budget.ts");
    module.classes = vec![cell_class(), factory];
    module.init_kind = ModuleInitKind::Eager;
    module
}

/// `function walk(n) { if (n > 0) walk(n - 1); return new Cell(n) }` — the
/// recursive-descent shape, with NO loop anywhere and its entry call in
/// straight-line module init. `recurse = false` drops the self-call, which is
/// the only difference between the two arms.
fn walk_module(recurse: bool) -> Module {
    let mut m = Module::new("alloc_hot.ts");
    m.classes = vec![cell_class()];
    let mut body: Vec<Stmt> = Vec::new();
    if recurse {
        body.push(Stmt::If {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Gt,
                left: Box::new(Expr::LocalGet(N_ID)),
                right: Box::new(Expr::Number(0.0)),
            },
            then_branch: vec![Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::FuncRef(WALK_ID)),
                args: vec![Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Sub,
                    left: Box::new(Expr::LocalGet(N_ID)),
                    right: Box::new(Expr::Number(1.0)),
                }],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            })],
            else_branch: None,
        });
    }
    body.push(Stmt::Return(
        Some(Expr::New {
            byte_end: 0,
            class_name: "Cell".to_string(),
            args: vec![Expr::LocalGet(N_ID)],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }),
        0,
    ));
    m.functions = vec![Function {
        byte_offset: 0,
        id: WALK_ID,
        name: "walk".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: N_ID,
            name: "n".to_string(),
            ty: Type::Number,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Named("Cell".to_string()),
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
    }];
    // Straight-line, ONE call site, no loop: the only thing that can admit
    // `walk` is the recursion itself.
    m.init = vec![Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(WALK_ID)),
        args: vec![Expr::Number(8.0)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    })];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// A minimized version of #7908's pipeline shape:
///
/// ```text
/// const stage = () => new Cell(1)
/// while (...) stage()
/// ```
///
/// `stage()` is deliberately a `LocalGet`, not a `FuncRef`: the closure may
/// have arrived through an array lookup, so the loop gives codegen no cheap
/// points-to proof. `site_count` creates independent closure allocation sites
/// so the admission budget is observable in emitted IR.
fn indirect_closure_module(site_count: u32, call_in_loop: bool) -> Module {
    let mut m = Module::new("alloc_hot_indirect_closure.ts");
    m.classes = vec![cell_class()];

    for i in 0..site_count {
        m.init.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: STAGE_LOCAL_BASE + i,
            name: format!("stage_{i}"),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: STAGE_FUNC_BASE + i,
                params: Vec::new(),
                return_type: Type::Named("Cell".to_string()),
                body: vec![Stmt::Return(
                    Some(Expr::New {
                        byte_end: 0,
                        class_name: "Cell".to_string(),
                        args: vec![Expr::Number(i as f64)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        cap_args_appended: 0,
                    }),
                    0,
                )],
                captures: Vec::new(),
                mutable_captures: Vec::new(),
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_async: false,
                is_generator: false,
                is_strict: true,
            }),
        });
    }

    let indirect_call = Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::LocalGet(STAGE_LOCAL_BASE)),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    });
    if call_in_loop {
        m.init.push(Stmt::While {
            condition: Expr::Bool(false),
            body: vec![indirect_call],
        });
    } else {
        m.init.push(indirect_call);
    }
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn ir_for(m: Module) -> String {
    String::from_utf8(compile_module(&m, ir_opts()).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

fn ir_for_target(m: Module, target: &str) -> String {
    let mut opts = ir_opts();
    opts.target = Some(target.to_string());
    String::from_utf8(compile_module(&m, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// On Apple aarch64 the first-use arena-state resolution reads the hot cache
/// inline (`mrs tpidrro_el0` through the exported pthread key) and keeps the
/// runtime accessor only as the fallback; Windows retains the call.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn inline_arena_state_is_resolved_through_the_hot_cache_on_apple_aarch64() {
    assert_inline_new_not_forced();
    if std::env::var_os("PERRY_INLINE_HOT_TLS").as_deref() == Some(std::ffi::OsStr::new("0")) {
        return;
    }
    let ir = ir_for_target(tiny_factory_module(0), "arm64-apple-macosx15.0.0");
    assert!(
        ir.contains("mrs $0, tpidrro_el0")
            && ir.contains("@PERRY_HOT_TSD_KEY")
            && ir.contains("arena_state.hot_tls.resolved")
            && ir.contains("call ptr @js_pheap_states()"),
        "the Apple aarch64 lowering should read the hot cache inline with the runtime \
         accessor as its fallback:\n{ir}"
    );
    let ir = ir_for_target(tiny_factory_module(0), "x86_64-pc-windows-msvc");
    assert!(
        !ir.contains("tpidrro_el0") && ir.contains("call ptr @js_pheap_states()"),
        "Windows keeps the runtime accessor alone:\n{ir}"
    );
}

/// The hot-cache `mrs` read is an inline asm call, which RS4GC cannot wrap in
/// a statepoint ("Cannot take the address of an inline asm!"). A body with no
/// root slots is not lowered through the native-root pass that marks asm as
/// GC-leaf, but its text can still be inlined into a body that is; the asm must
/// therefore carry the leaf mark where it is emitted, in every body.
#[test]
fn the_hot_cache_read_is_marked_gc_leaf_in_bodies_without_root_slots() {
    assert_inline_new_not_forced();
    if std::env::var_os("PERRY_INLINE_HOT_TLS").as_deref() == Some(std::ffi::OsStr::new("0")) {
        return;
    }
    let mut module = Module::new("rootless.ts");
    module.functions = vec![Function {
        byte_offset: 0,
        id: WALK_ID,
        name: "rootless".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        // A self-call keeps the body's entry stack check (a leaf body that
        // cannot recurse drops it, `expr::stack_guard::finish_stack_guard`),
        // and with it the hot-cache read this test inspects.
        body: vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::FuncRef(WALK_ID)),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    module.init_kind = ModuleInitKind::Eager;
    let ir = ir_for_target(module, "arm64-apple-macosx15.0.0");
    let reads: Vec<&str> = ir
        .lines()
        .filter(|line| line.contains("mrs $0, tpidrro_el0"))
        .collect();
    assert!(!reads.is_empty(), "expected inline hot-cache reads:\n{ir}");
    for line in reads {
        assert!(
            line.contains("\"gc-leaf-function\""),
            "unmarked inline asm would be wrapped in a statepoint after inlining: {line}"
        );
    }
}

/// Guard against `PERRY_INLINE_NEW`, which forces the inline form everywhere
/// and would make the positive arm pass and the negative arm fail for a reason
/// that has nothing to do with the gate.
fn assert_inline_new_not_forced() {
    assert!(
        std::env::var_os("PERRY_INLINE_NEW").is_none(),
        "these tests describe the DEFAULT gate; PERRY_INLINE_NEW must be unset"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_tiny_allocation_method_inlines_its_bump_allocator() {
    assert_inline_new_not_forced();
    let ir = ir_for(tiny_factory_module(0));
    assert!(
        ir.contains(INLINE_SLOW_CALL) && ir.contains(INLINE_FAST_BLOCK),
        "a one-statement allocation method is a bounded allocation kernel, but its `new` \
         took the outlined allocator:\n{ir}"
    );
    assert!(
        !ir.contains(STAMPED_OUTLINED_CALL),
        "the tiny allocation method still emitted the outlined allocator:\n{ir}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn small_births_do_not_depend_on_method_statement_count_or_module_budget() {
    assert_inline_new_not_forced();
    for module in [tiny_factory_module(2), tiny_factory_budget_module(9)] {
        let ir = ir_for(module);
        assert!(ir.contains(INLINE_FAST_BLOCK) && ir.contains(INLINE_SLOW_CALL));
        assert!(
            !ir.contains(STAMPED_OUTLINED_CALL),
            "small birth was outlined: {ir}"
        );
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_self_recursive_function_inlines_its_bump_allocator() {
    assert_inline_new_not_forced();
    let ir = ir_for(walk_module(true));
    assert!(
        ir.contains(INLINE_SLOW_CALL) && ir.contains(INLINE_FAST_BLOCK),
        "`walk` is self-recursive and allocates per level, but its `new` took \
         the outlined allocator — recursion IS a loop, and the lexical test \
         cannot see it:\n{ir}"
    );
    assert!(
        !ir.contains(OUTLINED_CALL),
        "the outlined allocator is still emitted for the recursive function's \
         only `new` site:\n{ir}"
    );
    assert!(
        ir.contains(SHAPE_MINT_CALL) && ir.contains(HEADER_IMAGE_GLOBAL_LOAD),
        "the inline allocator did not consume the class ShapeId minted at module init \
         (through the module-init header image); newborn instances would keep the \
         allocation-time parent word until a lazy lookup:\n{ir}"
    );
}

/// Whole-module IR with every inline-birth flavour the invariant covers.
fn every_inline_birth_ir() -> String {
    assert_inline_new_not_forced();
    let mut module = walk_module(true);
    // Whole module: both numeric branches, noted pointer elements, different
    // sizes, and specialized clones. No subject-function filtering is allowed.
    module.init.push(Stmt::Expr(Expr::Array(vec![], None)));
    module.functions[0].body.insert(
        0,
        Stmt::Expr(Expr::Array(
            vec![Expr::LocalGet(N_ID), Expr::Number(3.0)],
            None,
        )),
    );
    module
        .init
        .push(Stmt::Expr(Expr::Array(vec![Expr::Number(1.0)], None)));
    module
        .init
        .push(Stmt::Expr(Expr::Array(vec![Expr::Bool(true); 16], None)));
    module.init.push(Stmt::Expr(Expr::Array(
        vec![Expr::Array(vec![Expr::Number(2.0)], None)],
        None,
    )));
    ir_for(module)
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn every_inline_birth_is_a_plain_bump_with_a_constant_header() {
    let _repeated = crate::testing::RepeatedTopLevel::pin();
    inline_birth_invariant::check(&every_inline_birth_ir());
}

#[path = "inline_birth_invariant.rs"]
mod inline_birth_invariant;

#[path = "shared_birth_invariant.rs"]
mod shared_birth_invariant;

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn birth_initialization_is_shared_and_fast_calls_cannot_collect() {
    let _repeated = crate::testing::RepeatedTopLevel::pin();
    let mut module = walk_module(true);
    module.init.extend([
        Stmt::Expr(Expr::Array(vec![], None)),
        Stmt::Expr(Expr::Array(vec![], None)),
    ]);
    let ir = ir_for(module);
    for name in ["perry_birth_class", "perry_birth_empty_array"] {
        assert_eq!(
            ir.matches(&format!("define linkonce_odr preserve_mostcc i64 @{name}("))
                .count(),
            1,
            "{ir}"
        );
        let calls: Vec<_> = ir
            .lines()
            .filter(|l| l.contains(&format!("call preserve_mostcc i64 @{name}(")))
            .collect();
        assert!(!calls.is_empty());
        for call in calls {
            assert_eq!(
                call.contains("\"gc-leaf-function\""),
                !call.contains("(ptr null,"),
                "{call}"
            );
        }
    }
    let caller = ir
        .split("\ndefine ")
        .find(|f| f.contains("alloc.fast") && !f.starts_with("linkonce_odr"))
        .unwrap();
    assert!(
        !caller.contains("load volatile i8"),
        "color belongs in the shared routine for non-complete constructors"
    );
    assert!(!caller.contains("call ptr @js_inline_arena_slow_alloc("));
}

/// #8591: the public entry resolves the thread's stable arena state once, and
/// the internal recursive body forwards it through every self call.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_self_recursive_allocator_threads_arena_state_through_self_calls() {
    assert_inline_new_not_forced();
    let mut module = walk_module(true);
    module.functions[0].params[0].ty = Type::Any;
    module.functions[0].return_type = Type::Any;
    let ir = ir_for_target(module, "x86_64-unknown-linux-gnu");
    assert_eq!(
        ir.matches("call ptr @js_pheap_states()").count()
            + ir.matches("call ptr @js_inline_arena_state()").count(),
        0,
        "ELF entries resolve arena state through native TLS:\n{ir}"
    );
    assert!(
        ir.contains("define internal double @perry_fn_alloc_hot_ts__walk.__arena(")
            && ir.contains("ptr %perry_arena_state"),
        "the recursive allocator needs a hidden arena-state body parameter:\n{ir}"
    );
    assert!(
        ir.contains("call double @perry_fn_alloc_hot_ts__walk.__arena(double")
            && ir.contains(", ptr %r"),
        "the public entry and recursive calls must pass the arena-state pointer:\n{ir}"
    );
}

/// #8122: the header prefix must be ONE vector store per allocation, composed
/// ONCE — at module init, into the per-class image global — never two scalar
/// stores whose 40-bit GcHeader constant LLVM rematerialises (`mov` + two
/// `movk`) at every `new`, and not per function either (a recursive allocator
/// like `walk` allocates once per call, so a per-function compose is a
/// per-allocation cost — measured +0.6% on `tree`). So: exactly one compose,
/// in the module init region; the site loads the global and stores the vector.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn the_inline_allocator_stores_its_header_prefix_as_one_vector_image() {
    assert_inline_new_not_forced();
    let ir = ir_for(walk_module(true));
    let compose_count = ir.matches(HEADER_IMAGE_COMPOSE).count();
    assert_eq!(
        compose_count, 0,
        "the header image must be composed exactly once, at module init (found \
         {compose_count} composes):\n{ir}"
    );
    assert!(
        ir.contains(HEADER_IMAGE_GLOBAL_LOAD),
        "the inline allocator must load the module-init header image global:\n{ir}"
    );
    assert!(
        ir.contains(HEADER_IMAGE_STORE),
        "the inline allocation site must store the `<2 x i64>` header image:\n{ir}"
    );
    let merge_at = ir.find("\nalloc.merge").unwrap();
    let merge_tail = &ir[merge_at..];
    let merge_end = merge_tail.find("\n\n").unwrap_or(merge_tail.len());
    let allocation_merge = &merge_tail[..merge_end];
    assert!(
        !allocation_merge.contains("shl i64 1,") && !allocation_merge.contains("lshr i64"),
        "ordinary inline objects must not pay to update the Map-only object-start bitmap:\n{allocation_merge}"
    );
    assert!(ir.contains("constant <2 x i64> <i64 "));
    let plan = crate::layout_ordinals::current_plan();
    for line in ir
        .lines()
        .filter(|l| l.starts_with("@perry_class_header_image_"))
    {
        let header: u64 = line
            .split(", i64 ")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let word = (header >> 32) as u32;
        assert_ne!(word & crate::runtime_abi::LAYOUT_TAG, 0);
        assert!(
            (word & crate::runtime_abi::LAYOUT_ROW_MASK) < plan.static_rows(),
            "shared birth image contains a dynamic suffix row"
        );
    }
    assert!(
        !ir.lines()
            .any(|l| l.contains("store <2 x i64>") && l.contains("@perry_class_header_image_")),
        "shared image cannot be rewritten"
    );

    assert!(
        ir.contains(SHAPE_MINT_CALL),
        "publication remains before births"
    );
    assert!(
        !ir.lines()
            .any(|line| line.contains("store i32") && line.contains("@perry_class_shape_id_")),
        "static word is never rewritten"
    );
    // And the per-function fallback compose (from the ShapeId slot) is NOT
    // used when the module-level image exists: no `shl i64 %x, 32` in the
    // allocating function's entry region.
    let fast_at = ir.find(INLINE_FAST_BLOCK).unwrap();
    let fn_start = ir[..fast_at].rfind("\ndefine ").unwrap_or(0);
    let entry_region = &ir[fn_start..fast_at];
    assert!(
        !entry_region.contains(HEADER_IMAGE_COMPOSE),
        "the allocating function composed its own header image although the \
         module-level image global exists:\n{ir}"
    );
}

/// A callback or cross-module factory can be hot without a lexical loop.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_small_straight_line_birth_uses_the_emitted_allocator() {
    assert_inline_new_not_forced();
    let ir = ir_for(walk_module(false));
    assert!(ir.contains(INLINE_SLOW_CALL) && ir.contains(INLINE_FAST_BLOCK));
    assert!(
        !ir.contains(OUTLINED_CALL),
        "small birth was outlined: {ir}"
    );
    assert!(
        !ir.contains(".__arena("),
        "a non-recursive function needs no wrapper: {ir}"
    );
    assert!(ir.contains(SHAPE_MINT_CALL) && ir.contains(HEADER_IMAGE_GLOBAL_LOAD));
}

#[test]
fn a_large_straight_line_birth_retains_the_outlined_allocator() {
    assert_inline_new_not_forced();
    let mut module = walk_module(false);
    let template = module.classes[0].fields[0].clone();
    module.classes[0].fields = (0..2048)
        .map(|i| ClassField {
            name: format!("v{i}"),
            ..template.clone()
        })
        .collect();
    let ir = ir_for(module);
    assert!(ir.contains(STAMPED_OUTLINED_CALL));
    assert!(
        !ir.contains(INLINE_FAST_BLOCK),
        "large cold birth changed policy: {ir}"
    );
}

#[test]
fn cold_birth_requires_visible_constructor_facts_through_the_whole_chain() {
    let mut leaf = cell_class();
    let mut parent = cell_class();
    parent.name = "Parent".into();
    leaf.extends_name = Some(parent.name.clone());
    let visible = |name: &str| (name == "Parent").then_some(&parent);
    assert!(super::new_alloc::cold_birth_constructor_chain_visible(
        &leaf.name,
        &leaf,
        &visible,
        &|_| false,
    ));
    assert!(!super::new_alloc::cold_birth_constructor_chain_visible(
        &leaf.name,
        &leaf,
        &visible,
        &|name| name == "Parent",
    ));
    assert!(!super::new_alloc::cold_birth_constructor_chain_visible(
        &leaf.name,
        &leaf,
        &|_| None,
        &|_| false,
    ));
}

#[test]
fn cold_birth_of_an_unresolved_chain_retains_runtime_sizing() {
    assert_inline_new_not_forced();
    let mut module = walk_module(false);
    module.classes[0].extends_name = Some("OpaqueParent".into());
    let ir = ir_for(module);
    assert!(
        ir.contains(STAMPED_OUTLINED_CALL),
        "unknown constructor birth: {ir}"
    );
    assert!(
        !ir.contains(INLINE_FAST_BLOCK),
        "unknown constructor was inlined: {ir}"
    );
    assert!(
        ir.contains(SHAPE_MINT_CALL)
            && ir.contains(HEADER_IMAGE_GLOBAL_LOAD)
            && ir.contains("@js_object_layout_for_class_keys_static(i64 0, i32 0,"),
        "the outlined allocation must use its keyless module-init image: {ir}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn allocation_closures_are_admitted_by_an_indirect_loop_call() {
    assert_inline_new_not_forced();
    let ir = ir_for(indirect_closure_module(3, true));
    assert!(
        ir.contains(INLINE_SLOW_CALL) && ir.contains(INLINE_FAST_BLOCK),
        "an indirect call in a loop should admit the module's three bounded \
         allocation closures, matching the pipeline stage shape:\n{ir}"
    );
    assert!(
        !ir.contains(OUTLINED_CALL),
        "the admitted closure bodies still use the outlined allocator:\n{ir}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn small_closure_births_do_not_depend_on_loop_visibility_or_module_budget() {
    assert_inline_new_not_forced();
    for module in [
        indirect_closure_module(1, false),
        indirect_closure_module(9, true),
    ] {
        let ir = ir_for(module);
        assert!(ir.contains(INLINE_SLOW_CALL) && ir.contains(INLINE_FAST_BLOCK));
        assert!(
            !ir.contains(OUTLINED_CALL),
            "small birth was outlined: {ir}"
        );
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn indirect_closure_admission_accepts_the_eight_site_budget() {
    assert_inline_new_not_forced();
    let ir = ir_for(indirect_closure_module(8, true));
    assert!(
        ir.contains(INLINE_SLOW_CALL) && ir.contains(INLINE_FAST_BLOCK),
        "eight closure allocation sites are exactly within the module budget, \
         but they did not take the inline allocator:\n{ir}"
    );
    assert!(
        !ir.contains(OUTLINED_CALL),
        "the eight-site boundary was only partially admitted:\n{ir}"
    );
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn executable_allocations_reuse_the_existing_native_tls_cursor() {
    let ir = ir_for_target(tiny_factory_module(0), "x86_64-unknown-linux-gnu");
    assert!(ir.contains("@PERRY_INLINE_ARENA_STATE = external thread_local(localexec)"));
    // Page heap: a small birth bumps the state of its size class (`expr::class_arena_state`), a native
    // TLS array beside the shared state; the shared state is no longer addressed by this module.
    assert!(ir.contains("@llvm.threadlocal.address.p0(ptr @PERRY_PHEAP_STATES)"));
    assert!(!ir.contains("call ptr @js_inline_arena_state()"));
    assert!(!ir.contains("arena_state.init"));
    // Shared images cannot assume a fixed executable TLS offset.
    let mut opts = ir_opts();
    opts.target = Some("x86_64-unknown-linux-gnu".into());
    opts.output_type = "dylib".into();
    let shared = String::from_utf8(compile_module(&tiny_factory_module(0), opts).unwrap()).unwrap();
    assert!(shared.contains("call ptr @js_pheap_states()"));
    assert!(!shared.contains("@llvm.threadlocal.address.p0(ptr @PERRY_PHEAP_STATES)"));
    assert!(!shared.contains("@llvm.threadlocal.address.p0(ptr @PERRY_INLINE_ARENA_STATE)"));
}

#[cfg(feature = "native-frontend-host")]
#[test]
fn native_host_births_use_runtime_allocators_without_standalone_arena_tls() {
    let class_ir = ir_for(walk_module(true));
    assert!(
        class_ir.contains(OUTLINED_CALL),
        "recursive class allocation must be live"
    );
    let ast = perry_parser::parse_typescript(
        "export function arrays(value: any) { return [value, []]; }",
        "host-arrays.ts",
    )
    .unwrap();
    let module = perry_hir::lower_module_full(
        &ast,
        "host-arrays",
        "host-arrays.ts",
        41,
        perry_hir::LowerOptions::default(),
    )
    .unwrap()
    .0;
    let array_ir = ir_for(module);
    assert!(
        array_ir.contains("call i64 @js_array_alloc_literal(")
            || array_ir.contains("call i64 @js_array_from_values("),
        "array allocation must be live"
    );
    for ir in [class_ir, array_ir] {
        assert!(
            !ir.contains("PERRY_INLINE_ARENA_STATE"),
            "standalone TLS leaked"
        );
        assert!(
            !ir.contains("@js_inline_arena_state"),
            "standalone state accessor leaked"
        );
        assert!(
            !ir.contains("@js_inline_arena_slow_alloc"),
            "standalone slow allocator leaked"
        );
        assert!(!ir.contains(".__arena("), "arena-threaded wrapper leaked");
    }
}

#[cfg(feature = "native-frontend-host")]
#[test]
fn native_lineage_definition_calls_use_actual_code_origins_and_static_function_kind() {
    let source = "export function ordinary(){return 1;} export function make(){return ()=>2;} const obj={method(){return 3;}}; globalThis.saved=obj.method; globalThis.arrow=make(); class C { constructor(){} method(){return 4;} } globalThis.C=C;";
    perry_hir::set_current_module_source(source.into());
    let ast = perry_parser::parse_typescript(source, "definition.ts").unwrap();
    let mut module = perry_hir::lower_module_full(
        &ast,
        "definition_fixture",
        "definition.ts",
        41,
        perry_hir::LowerOptions::default(),
    )
    .unwrap()
    .0;
    perry_hir::clear_current_module_source();
    let ordinary = module
        .functions
        .iter()
        .find(|f| f.name == "ordinary")
        .unwrap()
        .id;
    let mut stale = module.native_function_sources[&ordinary].clone();
    stale.module = "UNEMITTED_STALE_ORIGIN".into();
    module.native_function_sources.insert(99999, stale);
    for source in module
        .native_function_sources
        .values_mut()
        .filter(|source| source.module != "UNEMITTED_STALE_ORIGIN")
    {
        source.module = "original/lexical.ts".into();
    }
    let ir = ir_for(module);
    assert!(
        !ir.contains("js_register_function_definition_v1"),
        "definitions are info tails, not startup registrations"
    );
    let tails: Vec<_> = ir
        .lines()
        .filter(|line| {
            line.contains("$info =") && line.contains("{ i32, i32, i32, i32, i32, i32, i32 }")
        })
        .collect();
    assert!(
        tails.iter().any(|tail| tail.contains("__eclo$info =")),
        "{tails:?}"
    );
    assert!(tails.len() >= 5, "{tails:?}");
    for tail in &tails {
        assert!(tail.contains(", i16, i16, i32 }"), "{tail}");
        assert!(tail.contains("ptr getelementptr inbounds ({ {"), "{tail}");
        assert!(tail.contains("@perry_definition_module_"), "{tail}");
    }
    assert!(!ir.contains("UNEMITTED_STALE_ORIGIN"));
    let original_bytes = "original/lexical.ts"
        .bytes()
        .map(|b| format!("i8 {b}"))
        .collect::<Vec<_>>()
        .join(", ");
    assert_eq!(
        ir.matches(&original_bytes).count(),
        1,
        "one module string per module"
    );
    let flags = |line: &str| -> u32 {
        line.split("{ ptr @")
            .nth(1)
            .unwrap()
            .split(", i32 ")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let ordinary_info = ir
        .lines()
        .find(|line| {
            line.starts_with('@')
                && line.contains("$info =")
                && line.contains("{ ptr @__perry_wrap_")
                && line.contains("ordinary")
        })
        .unwrap();
    assert_eq!(
        flags(ordinary_info) & perry_abi::FN_NON_CONSTRUCTOR,
        0,
        "strict ordinary remains constructible"
    );
    let arrow_info = ir
        .lines()
        .find(|line| {
            line.starts_with('@')
                && line.contains("$info =")
                && line.contains("{ ptr @perry_closure_")
        })
        .unwrap();
    assert_ne!(flags(arrow_info) & perry_abi::FN_NON_CONSTRUCTOR, 0);
    assert!(!ir.contains("implicit_this"));
}

#[cfg(not(feature = "native-frontend-host"))]
#[cfg(feature = "native-frontend-host")]
#[test]
fn browser_v2_typed_entries_root_explicit_receiver_and_emit_exact_facts_without_void_casts() {
    for goal in [
        perry_hir::BrowserCodeType::Script,
        perry_hir::BrowserCodeType::Module,
    ] {
        let source = "globalThis.observed=this; globalThis.arrow=()=>this; 7;";
        let ast = perry_parser::parse_typescript(source, "browser.js").unwrap();
        let module = perry_hir::lower_module_full(
            &ast,
            "browser_v2",
            "browser.js",
            41,
            perry_hir::LowerOptions {
                is_entry_module: true,
                browser_code_type: Some(goal),
                ..perry_hir::LowerOptions::default()
            },
        )
        .unwrap()
        .0;
        let mut opts = ir_opts();
        opts.output_type = "staticlib".into();
        let ir = String::from_utf8(compile_module(&module, opts).unwrap()).unwrap();
        assert!(ir.contains("define double @perry_module_eval_v2(i64 %receiver_bits)"));
        assert!(!ir.contains("define void @perry_module_init("));
        assert!(!ir.contains("@perry_native_module_facts_browser_v2 ="));
        let descriptor = ir
            .lines()
            .find(|line| line.starts_with("@perry_native_module_facts_v2_browser_v2 ="))
            .unwrap();
        assert!(descriptor.contains("i32 2, i32"));
        assert!(descriptor.contains("ptr @perry_module_eval_v2"));
        assert!(descriptor.ends_with(&format!("i32 {}, i32 0 }}", goal as u32)));
        assert!(!ir.contains("call double @js_module_top_this("));
        assert!(!ir.contains("implicit_this"));
        let start = ir.find("define double @perry_module_eval_v2(").unwrap();
        let entry = &ir[start..];
        let entry = &entry[..entry.find("\n}").unwrap()];
        let bind = entry
            .find("store ptr addrspace(1)")
            .expect("actual precise receiver root store");
        let first_gc = entry.find("@js_gc_init(").unwrap();
        assert!(
            bind < first_gc,
            "receiver must be rooted before first init safepoint"
        );
        if goal == perry_hir::BrowserCodeType::Script {
            assert!(entry.contains("bitcast i64 %receiver_bits to double"));
            assert!(
                !entry.contains("or i64 %receiver_bits"),
                "boxed receiver must not be raw-pointer tagged"
            );
        } else {
            assert_eq!(
                entry.matches("%receiver_bits").count(),
                1,
                "Module must ignore incoming receiver"
            );
            assert!(entry.contains("ret double"));
        }
    }
}

#[cfg(feature = "native-frontend-host")]
#[test]
fn browser_v2_prefixed_module_eval_uses_typed_body_and_initializer_inventory() {
    let ast = perry_parser::parse_typescript("globalThis.value=this;", "member.js").unwrap();
    let module = perry_hir::lower_module_full(
        &ast,
        "browser_member",
        "member.js",
        41,
        perry_hir::LowerOptions {
            browser_code_type: Some(perry_hir::BrowserCodeType::Module),
            ..perry_hir::LowerOptions::default()
        },
    )
    .unwrap()
    .0;
    let mut opts = ir_opts();
    opts.output_type = "staticlib".into();
    opts.is_entry_module = false;
    let ir = String::from_utf8(compile_module(&module, opts).unwrap()).unwrap();
    assert!(ir.contains("define double @browser_member__eval_v2(i64 %receiver_bits)"));
    assert!(ir.contains("double @browser_member__eval_body_v2(i64 %receiver_bits)"));
    assert!(!ir.contains("define void @browser_member__init("));
    let descriptor = ir
        .lines()
        .find(|line| line.starts_with("@perry_native_module_facts_v2_browser_member ="))
        .unwrap();
    assert!(descriptor.contains("ptr @browser_member__eval_v2"));
    assert!(
        !ir.contains("js_run_module_init_catching(i64 ptrtoint (ptr @browser_member__eval_body_v2")
    );
}

#[cfg(feature = "native-frontend-host")]
#[test]
fn browser_constructor_properties_and_worker_compile_through_actual_callee_values() {
    for source in [
        "declare function first():any; declare function second():any; new globalThis.WebSocket(first(),second());",
        "new globalThis.File([], 'name'); new globalThis.Date(1); new globalThis.String('s');",
        "new Worker('worker.js'); new globalThis.Worker('worker.js');",
        "class WebSocket {} new WebSocket(); class Worker {} new Worker();",
        "declare function replacement():any; globalThis.WebSocket=replacement; new globalThis.WebSocket();",
    ] {
        let ast = perry_parser::parse_typescript(source, "browser.cts").unwrap();
        let module = perry_hir::lower_module_full(
            &ast,
            "browser_constructor",
            "browser.cts",
            41,
            perry_hir::LowerOptions {
                is_entry_module: true,
                browser_code_type: Some(perry_hir::BrowserCodeType::Module),
                ..perry_hir::LowerOptions::default()
            },
        )
        .unwrap()
        .0;
        assert!(!format!("{module:?}").contains("WorkerNew"));
        let routing = crate::NativeRouting::new([]);
        let providers = crate::providers::program_providers(
            [&module],
            &crate::providers::ProviderInputs {
                routing: &routing,
                entry_install_hooks: &[],
                uses_crypto_builtins: false,
            },
        );
        assert!(
            providers.is_empty(),
            "phantom provider in {source}: {providers:?}"
        );
        let mut opts = ir_opts();
        opts.output_type = "staticlib".into();
        let ir = String::from_utf8(compile_module(&module, opts).unwrap()).unwrap();
        assert!(
            !ir.lines().any(|line| line.contains("call ")
                && (line.contains("@js_ws_")
                    || line.contains("@js_worker_new")
                    || line.contains("@js_file_new")
                    || line.contains("@js_date_new"))),
            "standalone constructor in {source}"
        );
        if !source.contains("class ")
            && (source.contains("globalThis.WebSocket") || source.contains("new Worker("))
        {
            assert!(
                ir.contains("call double @js_new_function_construct_site("),
                "actual constructor dispatch in {source}"
            );
        }
    }
}
