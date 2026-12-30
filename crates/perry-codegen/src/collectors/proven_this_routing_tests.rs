//! Phase 5a proven-`this` **call-site** ratchets (#7128).
//!
//! `collectors/proven_this.rs` decides *whether* a `{public}$pshape` clone may
//! be emitted; `codegen/artifacts.rs` emits it. Neither of those is worth
//! anything unless a call site actually *targets* the clone — and for the whole
//! corpus measured in #7128, none did: every clone was emitted, reachable from
//! nothing, and dead-stripped by the linker.
//!
//! The failure was invisible to the two checks that were in place. An object
//! hash A/B scores the phase as working (`suite_09_method_calls`' object DOES
//! differ with the analysis off — by two dead clone bodies), and a promotion
//! counter scores it as working (the clone's `this` is a genuine `Ptr<Shape>`
//! consumption, recorded at every `this.field` site *inside the dead body*).
//! Only reading the emitted IR for a `call` whose callee is the clone
//! distinguishes "routed" from "emitted and abandoned".
//!
//! So these tests assert on **call sites**, never on symbol presence alone:
//! every one of them requires `define`+`call` together, and
//! [`pshape_call_targets`] deliberately matches the callee position so a
//! `ptrtoint ptr @…$pshape` (the shape the typed-feedback guard passes a
//! function pointer in) can never be miscounted as a call.
//!
//! Both routing sites are covered:
//!
//! * `lower_call/method_override.rs` — the guarded `method_direct.fast` arm,
//!   dominated by the class-id + ShapeId guard.
//! * `lower_call/property_get/dynamic_dispatch.rs` — the Phase 3b guard-free
//!   `Ptr<Shape>` receiver arm.
//!
//! and in both, the case that regressed is the *typed-clone fallback*: when a
//! typed clone exists for the method, the typed arm ran first and its own
//! generic fallback called the guard-ridden public body, discarding a receiver
//! proof the enclosing block had already established.

use crate::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Class, ClassField, Expr, Function, Module, ModuleInitKind, Param, Stmt};

fn ir_opts(is_entry: bool) -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: None,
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

fn field(name: &str, ty: Type) -> ClassField {
    ClassField {
        byte_offset: 0,
        origin: perry_hir::ClassFieldOrigin::Definition,
        name: name.to_string(),
        key_expr: None,
        ty,
        init: None,
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    }
}

fn array_field(name: &str) -> ClassField {
    ClassField {
        byte_offset: 0,
        origin: perry_hir::ClassFieldOrigin::Definition,
        name: name.to_string(),
        key_expr: None,
        ty: Type::Array(Box::new(Type::Number)),
        init: Some(Expr::Array(Vec::new(), None)),
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    }
}

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn func(id: u32, name: &str, params: Vec<Param>, return_type: Type, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        params,
        return_type,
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
    }
}

fn class(id: u32, name: &str, fields: Vec<ClassField>, methods: Vec<Function>) -> Class {
    Class {
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields,
        constructor: None,
        methods,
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

fn this_get(f: &str) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::This),
        property: f.to_string(),
        byte_offset: 0,
    }
}

fn call(recv: Expr, method: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(recv),
            property: method.to_string(),
            byte_offset: 0,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

/// Every LLVM callee named `…$pshape`.
///
/// Matches the **callee position** of a `call` instruction specifically. A
/// `$pshape` symbol also appears in `define` lines and could appear in a
/// `ptrtoint ptr @… to i64` operand (how the typed-feedback guard receives a
/// function pointer); counting either as a call site is exactly the vacuous
/// pass this file exists to prevent.
fn pshape_call_targets(ir: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in ir.lines() {
        let Some(call_at) = line.find("call ") else {
            continue;
        };
        let tail = &line[call_at..];
        // `call <ret-ty> @name(` — the callee is the `@…` immediately before
        // the argument list.
        let Some(at) = tail.find('@') else { continue };
        let Some(paren) = tail[at..].find('(') else {
            continue;
        };
        let name = &tail[at + 1..at + paren];
        if name.ends_with("$pshape") {
            out.push(name.to_string());
        }
    }
    out
}

fn pshape_definitions(ir: &str) -> Vec<String> {
    ir.lines()
        .filter(|l| l.starts_with("define"))
        .filter_map(|l| {
            let at = l.find('@')?;
            let paren = l[at..].find('(')?;
            let name = &l[at + 1..at + paren];
            name.ends_with("$pshape").then(|| name.to_string())
        })
        .collect()
}

fn emit(m: &Module, is_entry: bool) -> String {
    String::from_utf8(compile_module(m, ir_opts(is_entry)).unwrap())
        .expect("LLVM IR should be UTF-8")
}

fn emit_static(m: &Module, is_entry: bool) -> String {
    let mut opts = ir_opts(is_entry);
    let births = crate::module_birth_shapes(m, opts.clone()).unwrap();
    let ids = crate::assign_static_shape_ids(births.iter().map(|b| &b.shape));
    opts.static_shape_ids = ids.into_iter().collect();
    String::from_utf8(compile_module(m, opts).unwrap()).expect("LLVM IR should be UTF-8")
}

/// `bump(): void { this.value = this.value + 1 }` — a `void` return, so NO
/// typed clone of any tier is eligible (every tier requires a `number`/`i32`/
/// `boolean`/`string` return). This is the arm that already worked.
fn bump_method() -> Function {
    func(
        90,
        "bump",
        Vec::new(),
        Type::Void,
        vec![Stmt::Expr(Expr::PropertySet {
            object: Box::new(Expr::This),
            property: "value".to_string(),
            value: Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(this_get("value")),
                right: Box::new(Expr::Number(1.0)),
            }),
            byte_offset: 0,
            byte_end: 0,
        })],
    )
}

/// `scale(f: number): number { return this.value * f }` — a `number` return
/// and an f64 parameter, so the typed-receiver / typed-f64 clones ARE eligible
/// and their arm runs before the proven-`this` arm. Its generic fallback is
/// what regressed.
fn scale_method() -> Function {
    func(
        91,
        "scale",
        vec![param(70, "f", Type::Number)],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Mul,
                left: Box::new(this_get("value")),
                right: Box::new(Expr::LocalGet(70)),
            }),
            0,
        )],
    )
}

fn counter_class() -> Class {
    class(
        101,
        "Counter",
        vec![field("value", Type::Number)],
        vec![bump_method(), scale_method()],
    )
}

/// `class Point { x; y; constructor(x, y); norm2(): number }` — the shape of
/// `benchmarks/gates/repsel_census/fixtures/fixture_ptr_shape.ts`, whose whole purpose
/// is to satisfy every rule in `collectors/ptr_shape.rs` so a local can actually
/// be shape-proven. `norm2` returns `number` and reads only declared fields, so
/// the typed-receiver clone is eligible and its arm runs first — the same
/// shadowing that hid the guarded site, on the other routing site.
fn point_class() -> Class {
    let ctor = func(
        95,
        "constructor",
        vec![param(80, "x", Type::Number), param(81, "y", Type::Number)],
        Type::Void,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "x".to_string(),
                value: Box::new(Expr::LocalGet(80)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "y".to_string(),
                value: Box::new(Expr::LocalGet(81)),
                byte_offset: 0,
                byte_end: 0,
            }),
        ],
    );
    let norm2 = func(
        96,
        "norm2",
        Vec::new(),
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Mul,
                    left: Box::new(this_get("x")),
                    right: Box::new(this_get("x")),
                }),
                right: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Mul,
                    left: Box::new(this_get("y")),
                    right: Box::new(this_get("y")),
                }),
            }),
            0,
        )],
    );
    let mut c = class(
        102,
        "Point",
        vec![field("x", Type::Number), field("y", Type::Number)],
        vec![norm2],
    );
    c.constructor = Some(ctor);
    c
}

/// A module whose `probe()` holds a Phase 3b **shape-proven local**: a single
/// `Let` initialised by `new` (provenance), only ever field-accessed and
/// method-called, never reassigned, captured, passed, returned or aliased
/// (containment). That combination is what routes through the guard-FREE site
/// in `lower_call/property_get/dynamic_dispatch.rs`, which is a different code
/// path from `guarded_site_module`'s typed parameter.
fn ptr_shape_local_module() -> Module {
    let mut m = Module::new("pshape_local.ts");
    m.classes = vec![point_class()];
    m.functions = vec![func(
        1,
        "probe",
        Vec::new(),
        Type::Number,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "total".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Number(0.0)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "p".to_string(),
                ty: Type::Named("Point".to_string()),
                mutable: false,
                init: Some(Expr::New {
                    byte_end: 0,
                    class_name: "Point".to_string(),
                    args: vec![Expr::Number(3.0), Expr::Number(4.0)],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            },
            // `p.x = p.x + 1` — a declared-field read and write, which keeps the
            // local inside the proof.
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::LocalGet(2)),
                property: "x".to_string(),
                value: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(2)),
                        property: "x".to_string(),
                        byte_offset: 0,
                    }),
                    right: Box::new(Expr::Number(1.0)),
                }),
                byte_offset: 0,
                byte_end: 0,
            }),
            // The method result is accumulated into a separate local, exactly as
            // `fixture_ptr_shape.ts` does. Returning `p.norm2()` directly puts a
            // `LocalGet(p)` inside the `Return` expression, which the
            // containment walk treats as an escape — the receiver of a call is
            // not distinguished there — and the local silently stops being
            // shape-proven.
            Stmt::Expr(Expr::LocalSet(
                3,
                Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::LocalGet(3)),
                    right: Box::new(call(Expr::LocalGet(2), "norm2", Vec::new())),
                }),
            )),
            Stmt::Return(Some(Expr::LocalGet(3)), 0),
        ],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// A small Registry-shaped class for #8607. Repeated `this.keys` /
/// `this.vals` reads in the loop are the shape whose guarded array accesses
/// become ordinary local-array accesses in the contained-receiver clone.
fn array_registry_class() -> Class {
    let scan = func(
        110,
        "scan",
        Vec::new(),
        Type::Number,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 111,
                name: "sum".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Number(0.0)),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 112,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Number(0.0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: perry_hir::CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(112)),
                    right: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(this_get("keys")),
                        property: "length".to_string(),
                        byte_offset: 0,
                    }),
                }),
                update: Some(Expr::Update {
                    id: 112,
                    op: perry_hir::UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::LocalSet(
                    111,
                    Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::LocalGet(111)),
                        right: Box::new(Expr::IndexGet {
                            element_offset: 0,
                            byte_offset: 0,
                            byte_end: 0,
                            object: Box::new(this_get("vals")),
                            index: Box::new(Expr::LocalGet(112)),
                        }),
                    }),
                ))],
            },
            Stmt::Return(Some(Expr::LocalGet(111)), 0),
        ],
    );
    class(
        109,
        "ArrayRegistry",
        vec![array_field("keys"), array_field("vals")],
        vec![scan],
    )
}

fn ptr_array_cache_module() -> Module {
    let mut m = Module::new("ptr_array_cache.ts");
    m.classes = vec![array_registry_class()];
    m.functions = vec![
        // Phase 3b: provenance + containment. This is the ONLY caller allowed
        // to select `$ptr_arrays`.
        func(
            120,
            "contained",
            Vec::new(),
            Type::Number,
            vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 121,
                    name: "result".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Number(0.0)),
                },
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 122,
                    name: "registry".to_string(),
                    ty: Type::Named("ArrayRegistry".to_string()),
                    mutable: false,
                    init: Some(Expr::New {
                        byte_end: 0,
                        class_name: "ArrayRegistry".to_string(),
                        args: Vec::new(),
                        type_args: Vec::new(),
                        byte_offset: 0,
                        cap_args_appended: 0,
                    }),
                },
                Stmt::Expr(Expr::LocalSet(
                    121,
                    Box::new(call(Expr::LocalGet(122), "scan", Vec::new())),
                )),
                Stmt::Return(Some(Expr::LocalGet(121)), 0),
            ],
        ),
        // A typed parameter is aliased by construction. Exact-shape guards
        // may route it to `$pshape`, but never to the cached-value clone.
        func(
            123,
            "aliased",
            vec![param(
                124,
                "registry",
                Type::Named("ArrayRegistry".to_string()),
            )],
            Type::Number,
            vec![Stmt::Return(
                Some(call(Expr::LocalGet(124), "scan", Vec::new())),
                0,
            )],
        ),
    ];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// A module whose `probe(c: Counter)` calls both methods on a statically-typed
/// parameter. A typed parameter is not a Phase 3b shape-proven local (no
/// provenance, no containment), so both calls go through the *guarded* site:
/// `emit_guarded_direct_method_call`, behind the class-id + ShapeId guard.
fn guarded_site_module() -> Module {
    let mut m = Module::new("pshape_guarded.ts");
    m.classes = vec![counter_class()];
    m.functions = vec![func(
        1,
        "probe",
        vec![param(2, "c", Type::Named("Counter".to_string()))],
        Type::Void,
        vec![
            Stmt::Expr(call(Expr::LocalGet(2), "bump", Vec::new())),
            Stmt::Expr(call(Expr::LocalGet(2), "scale", vec![Expr::Number(1.5)])),
        ],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn guarded_boolean_site_module(boolean_body: bool) -> Module {
    let predicate = func(
        130,
        "accepts",
        vec![param(131, "value", Type::Any)],
        // Deliberately Boolean in both variants: the negative proves codegen
        // does not trust an erased source annotation.
        Type::Boolean,
        vec![Stmt::Return(
            Some(if boolean_body {
                Expr::Compare {
                    byte_offset: 0,
                    op: perry_hir::CompareOp::Gt,
                    left: Box::new(Expr::LocalGet(131)),
                    right: Box::new(this_get("limit")),
                }
            } else {
                Expr::Integer(1)
            }),
            0,
        )],
    );
    let mut m = Module::new(if boolean_body {
        "guarded_boolean_result.ts"
    } else {
        "guarded_lying_boolean_result.ts"
    });
    m.classes = vec![class(
        104,
        "Predicate",
        vec![field("limit", Type::Number)],
        vec![predicate],
    )];
    m.functions = vec![func(
        132,
        "probeBoolean",
        vec![
            param(133, "predicate", Type::Named("Predicate".to_string())),
            param(134, "value", Type::Any),
        ],
        Type::Number,
        vec![
            Stmt::If {
                condition: call(Expr::LocalGet(133), "accepts", vec![Expr::LocalGet(134)]),
                then_branch: vec![Stmt::Return(Some(Expr::Integer(1)), 0)],
                else_branch: None,
            },
            Stmt::Return(Some(Expr::Integer(0)), 0),
        ],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn bitset_truthiness_site_module(proven_index: bool) -> Module {
    const MASK_ID: u32 = 141;
    const INDEX_ID: u32 = 142;
    const RECEIVER_ID: u32 = 144;
    const CALLER_MASK_ID: u32 = 145;
    const CALLER_INDEX_ID: u32 = 146;

    let bitset_test = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(Expr::IndexGet {
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(MASK_ID)),
            index: Box::new(Expr::Unary {
                op: perry_hir::UnaryOp::BitNot,
                operand: Box::new(Expr::Unary {
                    op: perry_hir::UnaryOp::BitNot,
                    operand: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Div,
                        left: Box::new(Expr::LocalGet(INDEX_ID)),
                        right: Box::new(Expr::Integer(32)),
                    }),
                }),
            }),
        }),
        right: Box::new(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Shl,
            left: Box::new(Expr::Integer(1)),
            right: Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Mod,
                left: Box::new(Expr::LocalGet(INDEX_ID)),
                right: Box::new(Expr::Integer(32)),
            }),
        }),
    };
    let has = func(
        140,
        "has",
        vec![
            param(MASK_ID, "mask", Type::Any),
            param(INDEX_ID, "index", Type::Any),
        ],
        Type::Any,
        vec![Stmt::Return(Some(bitset_test), 0)],
    );
    let call_index = if proven_index {
        Expr::Integer(7)
    } else {
        Expr::LocalGet(CALLER_INDEX_ID)
    };
    let mut caller_params = vec![
        param(RECEIVER_ID, "set", Type::Named("Bitset".to_string())),
        param(CALLER_MASK_ID, "mask", Type::Any),
    ];
    if !proven_index {
        caller_params.push(param(CALLER_INDEX_ID, "index", Type::Any));
    }
    let caller = func(
        143,
        "probeBitset",
        caller_params,
        Type::Number,
        vec![
            Stmt::If {
                condition: call(
                    Expr::LocalGet(RECEIVER_ID),
                    "has",
                    vec![Expr::LocalGet(CALLER_MASK_ID), call_index],
                ),
                then_branch: vec![Stmt::Return(Some(Expr::Integer(1)), 0)],
                else_branch: None,
            },
            Stmt::Return(Some(Expr::Integer(0)), 0),
        ],
    );

    let mut m = Module::new(if proven_index {
        "guarded_bitset_truthiness.ts"
    } else {
        "guarded_unproven_bitset_truthiness.ts"
    });
    m.classes = vec![class(139, "Bitset", Vec::new(), vec![has])];
    m.functions = vec![caller];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// A condition may consume a constructively-Boolean direct method result as
/// `i1`, but only inside the guarded static arm. The dynamic override arm must
/// retain total JavaScript truthiness because an own/prototype replacement can
/// return any value at runtime.
#[test]
fn guarded_boolean_method_truthiness_is_native_only_on_the_proven_arm() {
    let ir = emit(&guarded_boolean_site_module(true), false);
    let probe = function_body(&ir, "__probeBoolean(");
    let bs = blocks(&probe);
    let fast = bs
        .iter()
        .find(|(_, body)| {
            body.iter().any(|line| {
                line.contains("call double @")
                    && line.contains("__accepts")
                    && !line.contains("js_native_call_method")
            })
        })
        .unwrap_or_else(|| panic!("no guarded direct predicate arm in:\n{probe}"));
    assert!(
        fast.1.iter().any(|line| line.contains("icmp eq i64")),
        "the proven Boolean arm boxed its return and called the total predicate:\n{probe}"
    );
    assert!(
        !fast.1.iter().any(|line| line.contains("@js_is_truthy(")),
        "the proven Boolean arm still calls js_is_truthy:\n{probe}"
    );
    // This module's guard has no compiled arm the receiver can take (the
    // holder test is the constant `false`), so its miss is the unproven
    // method site (`perry_probe_get`, then `js_method_call_slow`), not the
    // by-id dispatcher. The site's join is where the override's arbitrary
    // value gets full JS truthiness.
    let fallback = unproven_method_site_join(&bs)
        .unwrap_or_else(|| panic!("no dynamic override fallback in:\n{probe}"));
    assert!(
        fallback
            .1
            .iter()
            .any(|line| line.contains("@js_is_truthy(")),
        "the arbitrary override result was not tested with full JS truthiness:\n{probe}"
    );
    assert!(
        bs.iter()
            .any(|(_, body)| body.iter().any(|line| line.contains(" = phi i1 "))),
        "the guarded Boolean and dynamic truthiness arms do not merge natively:\n{probe}"
    );
    let merge = bs
        .iter()
        .find(|(label, _)| label.starts_with("method_direct.merge"))
        .unwrap_or_else(|| panic!("no guarded method merge in:\n{probe}"));
    assert!(
        merge.1.iter().any(|line| line.contains(" = phi double ")),
        "truthiness publication replaced the override's actual JS value instead of merging it in parallel:\n{probe}"
    );
}

/// The canonical ECS bitset method can publish Number truthiness when its body
/// was resolved. The dynamic override remains unconstrained.
#[test]
fn guarded_bitset_method_truthiness_uses_raw_number_only_on_the_proven_arm() {
    let ir = emit(&bitset_truthiness_site_module(true), false);
    let probe = function_body(&ir, "__probeBitset(");
    let bs = blocks(&probe);
    let fast = bs
        .iter()
        .find(|(_, body)| {
            body.iter().any(|line| {
                line.contains("call double @")
                    && line.contains("__has")
                    && line.contains("$idx_u31_")
            })
        })
        .unwrap_or_else(|| panic!("no guarded indexed bitset arm in:\n{probe}"));
    assert!(
        fast.1.iter().any(|line| line.contains("fcmp one double")),
        "the exact Number result still used total JS truthiness:\n{probe}"
    );
    assert!(
        !fast.1.iter().any(|line| line.contains("@js_is_truthy(")),
        "the proven Number arm still calls js_is_truthy:\n{probe}"
    );
    // No compiled arm is reachable from this module's guard (constant-false
    // holder test): the miss is the unproven method site, whose join applies
    // full JS truthiness to the override's value.
    let fallback = unproven_method_site_join(&bs)
        .unwrap_or_else(|| panic!("no dynamic bitset override fallback in:\n{probe}"));
    assert!(
        fallback
            .1
            .iter()
            .any(|line| line.contains("@js_is_truthy(")),
        "the arbitrary bitset override skipped full JavaScript truthiness:\n{probe}"
    );
    let merge = bs
        .iter()
        .find(|(label, _)| label.starts_with("method_direct.merge"))
        .unwrap_or_else(|| panic!("no guarded bitset merge in:\n{probe}"));
    assert!(
        merge.1.iter().any(|line| line.contains(" = phi double "))
            && merge.1.iter().any(|line| line.contains(" = phi i1 ")),
        "the bitset value and truthiness were not merged independently:\n{probe}"
    );
}

/// The result-kind proof does not require the native-index lowering proof: for
/// an arbitrary index the canonical source expression still either returns a
/// Number or throws.
#[test]
fn unproven_bitset_index_still_has_raw_number_truthiness() {
    let ir = emit(&bitset_truthiness_site_module(false), false);
    let probe = function_body(&ir, "__probeBitset(");
    assert!(
        probe.contains("@js_is_truthy("),
        "the arbitrary dynamic override skipped total JavaScript truthiness:\n{probe}"
    );
    assert!(
        probe.contains("fcmp one double"),
        "the canonical bitset result lost its input-independent Number proof:\n{probe}"
    );
}

/// `fcmp one` has two sources. The constructive-proof shortcut this test guards
/// emits it unguarded; the dynamic truthiness lowering also emits one, but only
/// inside its own `truthy.num` block — after the bit test that has already proved
/// the value is a plain untagged non-NaN double, where it is exactly correct.
///
/// So the claim is "no *unguarded* numeric truthiness", not "no `fcmp one`".
/// Mirrors `type_analysis::numeric::tests::fcmp_one_only_under_the_plain_number_guard`.
fn fcmp_one_outside_the_plain_number_guard(body: &str) -> bool {
    let mut label = String::new();
    for line in body.lines() {
        let trimmed = line.trim_start();
        if !line.starts_with(' ') && trimmed.ends_with(':') {
            label = trimmed.trim_end_matches(':').to_string();
        } else if trimmed.contains("fcmp one") && !label.starts_with("truthy.num") {
            return true;
        }
    }
    false
}

/// A generic bitwise method is not enough. Keep using total truthiness unless
/// the full Number-or-throw bitset tree matched structurally.
#[test]
fn noncanonical_bitwise_method_does_not_gain_raw_number_truthiness() {
    let mut module = bitset_truthiness_site_module(true);
    module.classes[0].methods[0].body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::BitAnd,
            left: Box::new(Expr::LocalGet(141)),
            right: Box::new(Expr::LocalGet(142)),
        }),
        0,
    )];
    let ir = emit(&module, false);
    let probe = function_body(&ir, "__probeBitset(");
    assert!(
        probe.contains("@js_is_truthy("),
        "a noncanonical bitwise return bypassed total JavaScript truthiness:\n{probe}"
    );
    assert!(
        !fcmp_one_outside_the_plain_number_guard(&probe),
        "an arbitrary bitwise return was mistaken for the canonical bitset test:\n{probe}"
    );
}

/// The constructive proof, not `: boolean`, licenses the direct tag test.
#[test]
fn erased_boolean_return_annotation_does_not_license_a_native_result() {
    let ir = emit(&guarded_boolean_site_module(false), false);
    let probe = function_body(&ir, "__probeBoolean(");
    // The guard has no compiled arm the receiver can take (constant-false
    // holder test), so the miss is the unproven method site's by-name call,
    // not the by-id dispatcher; its result must still reach js_is_truthy.
    assert!(
        !probe.contains("@js_native_call_method_by_id"),
        "a guard with no compiled arm kept the by-id dispatcher as its miss:\n{probe}"
    );
    let dynamic_call = probe
        .find("@js_method_call_slow(")
        .unwrap_or_else(|| panic!("no guarded method fallback in:\n{probe}"));
    let truthy = probe
        .rfind("@js_is_truthy(")
        .unwrap_or_else(|| panic!("lying Boolean annotation bypassed js_is_truthy:\n{probe}"));
    assert!(
        dynamic_call < truthy,
        "an annotation-only Boolean result was canonicalized before the guard merge:\n{probe}"
    );
}

/// Regression: a method with NO eligible typed clone routes to its clone.
///
/// This half is the control: if it ever goes red, the routing site itself (not the arm
/// ordering) has broken.
#[test]
fn untyped_method_routes_to_proven_this_clone() {
    let ir = emit(&guarded_site_module(), false);
    let defs = pshape_definitions(&ir);
    let calls = pshape_call_targets(&ir);
    let bump = defs
        .iter()
        .find(|d| d.contains("__bump$pshape"))
        .unwrap_or_else(|| panic!("no proven-`this` clone emitted for `bump`: {defs:?}"));
    assert!(
        calls.iter().any(|c| c == bump),
        "`bump`'s proven-`this` clone is emitted but nothing calls it — it will \
         be dead-stripped. defined={defs:?} called={calls:?}"
    );
}

/// Regression (#7128): a method that ALSO has a typed clone must still route
/// its generic fallback to the proven-`this` clone.
///
/// Before the fix, `emit_guarded_direct_method_call` tried the five typed arms
/// first and only the final `else` consulted `pshape_methods`. Every method
/// that admits a proven-`this` clone must touch a declared field of its own
/// chain — which is very nearly the definition of a typed-receiver-clone
/// candidate — so the typed arm won essentially whenever both were eligible,
/// and the clone was emitted with no caller at all.
///
/// The typed arm's fast path is deliberately left alone (that is a
/// cost-model question, tracked separately): what must be true is that the
/// fallback it branches to no longer throws the receiver proof away.
#[test]
fn typed_clone_fallback_routes_to_proven_this_clone() {
    let ir = emit(&guarded_site_module(), false);
    let defs = pshape_definitions(&ir);
    let calls = pshape_call_targets(&ir);
    let scale = defs
        .iter()
        .find(|d| d.contains("__scale$pshape"))
        .unwrap_or_else(|| panic!("no proven-`this` clone emitted for `scale`: defined={defs:?}"));
    assert!(
        calls.iter().any(|c| c == scale),
        "`scale` has a typed clone, so the typed arm runs first; its generic \
         fallback must still route to the proven-`this` clone instead of the \
         guard-ridden public body. defined={defs:?} called={calls:?}"
    );
    // The typed arm itself must survive — this fix reroutes the FALLBACK, it
    // does not displace the typed clone.
    assert!(
        ir.contains("$typed_f64_recv") || ir.contains("$typed_f64"),
        "the typed clone must still be emitted and preferred on the fast \
         path:\n{ir}"
    );
}

/// The text of the `define` block whose signature line contains
/// `name_contains` — same "def line, take until the closing brace" idiom
/// [`proven_this_clone_binds_its_receiver_slot`] uses to isolate a callee's
/// body, applied to a CALLER instead.
fn function_body(ir: &str, name_contains: &str) -> String {
    let def_line = ir
        .lines()
        .position(|l| l.starts_with("define") && l.contains(name_contains))
        .unwrap_or_else(|| panic!("no `define` line containing {name_contains:?} in:\n{ir}"));
    ir.lines()
        .skip(def_line)
        .take_while(|l| *l != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

/// Soundness ratchet (#7143): `method_direct.fast`'s `$pshape` call site is
/// preceded, in its own function, by the ShapeId guard.
///
/// `guarded_site_module`'s `probe(c: Counter)` receiver (`c`) is a plain
/// typed PARAMETER — proven-`this`'s aliased-by-construction case, not a
/// Phase 3b `Ptr<Shape>` local (no provenance, no containment). #7143 raised
/// exactly this shape: `ModuleDispatchFacts::has_shape_barrier_sites()` is
/// computed per module (`collect_module_dispatch_facts`) and can never see a
/// `delete` performed on `c`'s referent through an alias held by some OTHER
/// module — so if THIS call site's soundness rested on that admission-time
/// fact, a cross-module `delete` would let it read through stale fixed-slot
/// offsets.
///
/// It does not rest on that fact. `emit_guarded_direct_method_call`
/// (`lower_call/method_override.rs`) unconditionally emits
/// `js_typed_feedback_method_direct_call_guard` (or, under `shape_only_guard`,
/// `js_method_direct_shape_guard`) BEFORE any block that can reach the clone
/// — both compare the receiver's live ShapeId against the class's canonical
/// `@perry_class_shape_id_*` value, and `delete` publishes a semantic
/// successor descriptor (`perry-runtime/src/object/delete_rest.rs`), from ANY
/// module. See `collectors/proven_this.rs`'s "`delete` is aliased across
/// modules by construction" section for the full argument; this pins the
/// IR shape it depends on, the same way
/// `tower_route_is_guarded_by_the_class_shape_id` pins it for the #7142
/// tower site.
///
/// This checks TEXTUAL precedence within `probe`'s body rather than walking
/// block dominance (`tower_route_is_guarded_by_the_class_shape_id`'s
/// approach) because `probe` calls two methods sequentially and the typed-f64
/// arm nests the clone's call another level deep behind its OWN per-argument
/// guard — precedence is the invariant that survives that nesting, and
/// `probe` is this fixture's only method-dispatching function, so it is also
/// the only place a `$pshape` callee name can appear in a `call` line.
#[test]
fn guarded_pshape_call_site_is_preceded_by_a_shape_id_guard() {
    let ir = emit(&guarded_site_module(), false);
    let calls = pshape_call_targets(&ir);
    assert!(
        !calls.is_empty(),
        "nothing to check — no `$pshape` call emitted:\n{ir}"
    );
    let probe = function_body(&ir, "__probe(");
    for target in &calls {
        let call_pos = probe.find(&format!("@{target}(")).unwrap_or_else(|| {
            panic!("{target} is called somewhere in the module but not from `probe`:\n{ir}")
        });
        let prefix = &probe[..call_pos];
        let guarded = prefix.contains("call i32 @js_typed_feedback_method_direct_call_guard(")
            || prefix.contains("call i32 @js_method_direct_shape_guard(")
            || {
                let bs = blocks(&probe);
                let (call_block, _) = block_calling(&bs, target).expect("call block");
                bs.iter().any(|(_, body)| {
                    body.iter().any(|line| {
                        line.starts_with("  br i1 ")
                            && line.split("label %").skip(1).any(|part| {
                                let to = part.split([',', ' ']).next().unwrap();
                                through_stack_check(&probe, to) == *call_block
                            })
                    }) && body.iter().any(|line| line.contains("icmp eq i64"))
                })
            };
        assert!(
            guarded,
            "{target}: no ShapeId guard call precedes it in `probe` — a \
             post-`delete` receiver (deleted from through an alias in another \
             module, #7143) would reach this clone's stale fixed-slot loads \
             unguarded:\n{probe}"
        );
    }
}

/// A method that hands a declared field's VALUE to a sibling method
/// (`this.scale(this.value)`) passes nothing but that value: the receiver is
/// not leaked, so the caller keeps its proven-`this` clone. Before, any
/// mention of `this` inside an internal call's arguments rejected the caller
/// outright — wolf-ecs `addComponent(this._ent[id], i)`-style calls lost their
/// clone and re-proved `this` at every site of the public body.
#[test]
fn field_value_arguments_to_sibling_methods_keep_the_proven_this_clone() {
    let mut counter = counter_class();
    counter.methods.push(func(
        92,
        "scaleByValue",
        Vec::new(),
        Type::Number,
        vec![Stmt::Return(
            Some(call(Expr::This, "scale", vec![this_get("value")])),
            0,
        )],
    ));
    let mut m = Module::new("pshape_field_value_args.ts");
    m.classes = vec![counter];
    m.functions = vec![func(
        1,
        "probe",
        vec![param(2, "c", Type::Named("Counter".to_string()))],
        Type::Number,
        vec![Stmt::Return(
            Some(call(Expr::LocalGet(2), "scaleByValue", Vec::new())),
            0,
        )],
    )];
    m.init_kind = ModuleInitKind::Eager;
    let ir = emit(&m, false);
    let clones = pshape_definitions(&ir);
    assert!(
        clones.iter().any(|d| d.contains("__scaleByValue$pshape")),
        "a field-value argument to a sibling method must not reject the clone:\n{clones:#?}"
    );

    // A bare `this` argument still leaks the receiver and must still reject.
    let mut counter = counter_class();
    counter.methods.push(func(
        93,
        "leak",
        vec![param(94, "other", Type::Any)],
        Type::Number,
        vec![Stmt::Return(Some(Expr::Number(1.0)), 0)],
    ));
    counter.methods.push(func(
        95,
        "leakSelf",
        Vec::new(),
        Type::Number,
        vec![Stmt::Return(
            Some(call(Expr::This, "leak", vec![Expr::This])),
            0,
        )],
    ));
    let mut m = Module::new("pshape_this_value_arg.ts");
    m.classes = vec![counter];
    m.functions = vec![func(
        1,
        "probeLeak",
        vec![param(2, "c", Type::Named("Counter".to_string()))],
        Type::Number,
        vec![Stmt::Return(
            Some(call(Expr::LocalGet(2), "leakSelf", Vec::new())),
            0,
        )],
    )];
    m.init_kind = ModuleInitKind::Eager;
    let ir = emit(&m, false);
    assert!(
        !pshape_definitions(&ir)
            .iter()
            .any(|d| d.contains("__leakSelf$pshape")),
        "a bare `this` argument leaks the receiver and must reject the clone:\n{ir}"
    );
}

/// The single-pair shape-only arm is small enough to inline at the call site.
/// Pin the complete safety gate: the holder is a prototype constant (no
/// load), require the boxed-pointer ABI, and reject addresses outside the target
/// heap range before any header read. The legacy scalar probe separately keeps
/// its internal raw-pointer ABI. Also reject addresses outside the target heap range
/// before dereference, reject own descriptors, then compare the exact
/// class/ShapeId pair. The out-of-line guard must be absent from this caller.
#[test]
fn single_arm_method_shape_guard_is_inlined_with_the_runtime_contract() {
    let ir = emit_static(&guarded_site_module(), false);
    let probe = function_body(&ir, "__probe(");
    assert!(
        !probe.contains("holder.") && !probe.contains("@perry_class_value_dir_cell"),
        "a prototype constant needs no holder load before the direct arm:\n{probe}"
    );
    assert!(
        !ir.contains("PERRY_CLASS_PROTOTYPE_FAST_GUARDS"),
        "latch readers are retired"
    );
    assert!(
        !probe.contains("call i32 @js_method_direct_shape_guard("),
        "a monomorphic shape-only site must not retain the out-of-line guard call:\n{probe}"
    );
    assert!(
        probe.contains("icmp eq i64") && probe.contains(", 32765"),
        "the dereference gate must accept the 0x7FFD boxed pointer tag:\n{probe}"
    );
    let target = crate::codegen::default_target_triple();
    let heap_floor = crate::target_layout::heap_addr_lower_bound_inclusive(&target);
    let heap_ceiling = crate::target_layout::heap_addr_upper_bound_exclusive(&target);
    assert!(
        probe.contains("icmp uge i64")
            && probe.contains(&format!(", {heap_floor}"))
            && probe.contains("icmp ult i64")
            && probe.contains(&format!(", {heap_ceiling}")),
        "the dereference gate must reject candidates outside the target heap range:\n{probe}"
    );
    assert!(
        probe.contains("method_direct.inline_deref")
            && probe.contains("getelementptr i8, ptr")
            && probe.contains("i64 -8")
            && probe.contains("and i32")
            && probe.contains(", 33023")
            && probe.contains("icmp eq i32")
            && probe.contains(", 2")
            && probe.contains("load i64, ptr")
            && probe.contains("zext i32")
            && probe.contains("shl i64")
            && probe.contains(", 32")
            && probe.contains("or i64")
            && probe.contains("icmp eq i64")
            && probe.contains("add i32")
            && probe.contains(", -2147483648")
            && probe.contains("icmp ult i32")
            && probe.contains(", 268435456"),
        "the packed header block must check the GC type, forwarding flag, own-descriptor bit, exact class/ShapeId pair, and ShapeId domain:\n{probe}"
    );
}

/// Regression (#7128), Phase 3b guard-free site: a shape-proven LOCAL whose
/// method also has a typed-receiver clone must still route to the proven-`this`
/// clone.
///
/// `lower_call/property_get/dynamic_dispatch.rs` had the defect in its purest
/// form — the block routed to the clone on its plain exit, but the
/// typed-receiver arm 25 lines above called the guard-ridden public body from
/// its own generic fallback. Both exits are guard-free under the identical
/// Phase 3b proof, so a proven receiver whose ARGUMENTS happened to be
/// non-plain-double silently lost the receiver proof as well.
#[test]
fn ptr_shape_local_typed_fallback_routes_to_proven_this_clone() {
    let ir = emit(&ptr_shape_local_module(), false);
    let defs = pshape_definitions(&ir);
    let calls = pshape_call_targets(&ir);
    let norm2 = defs
        .iter()
        .find(|d| d.contains("__norm2$pshape"))
        .unwrap_or_else(|| {
            panic!(
                "no proven-`this` clone emitted for `norm2` — the Phase 3b \
                 fixture no longer satisfies the shape proof, so this test \
                 would pass vacuously. defined={defs:?}"
            )
        });
    assert!(
        calls.iter().any(|c| c == norm2),
        "a shape-proven local's method call must route to the proven-`this` \
         clone from the guard-free site too. defined={defs:?} called={calls:?}"
    );
}

/// #8607: array-field value caching requires the Phase 3b containment proof,
/// not merely an exact shape. Pin both sides so widening a `$pshape` route to
/// this clone cannot silently make an aliased callback-induced slot rebind
/// stale.
#[test]
fn array_field_cache_clone_routes_only_from_contained_receivers() {
    let ir = emit(&ptr_array_cache_module(), false);
    let cached = ir
        .lines()
        .find(|line| line.starts_with("define") && line.contains("__scan$ptr_arrays("))
        .and_then(|line| {
            let at = line.find('@')?;
            let paren = line[at..].find('(')?;
            Some(line[at + 1..at + paren].to_string())
        })
        .unwrap_or_else(|| panic!("no contained-receiver array-cache clone emitted:\n{ir}"));

    let contained = function_body(&ir, "__contained(");
    assert!(
        contained.contains(&format!("call double @{cached}(")),
        "the contained receiver must call its array-cache clone:\n{contained}"
    );
    let aliased = function_body(&ir, "__aliased(");
    assert!(
        !aliased.contains("$ptr_arrays"),
        "an aliased receiver must never reach a cached-field-value clone:\n{aliased}"
    );
    assert!(
        aliased.contains("$pshape"),
        "the existing exact-shape clone should remain available to the aliased route:\n{aliased}"
    );
}

#[test]
fn array_field_cache_declines_direct_and_super_slot_rebinding() {
    let class = array_registry_class();
    let scan = &class.methods[0];
    assert_eq!(
        crate::collectors::ptr_array_cache_fields(&class, scan).len(),
        2,
        "the control Registry method should cache both array fields"
    );

    let mut direct = scan.clone();
    direct.body.push(Stmt::Expr(Expr::PropertySet {
        object: Box::new(Expr::This),
        property: "keys".to_string(),
        value: Box::new(Expr::Array(Vec::new(), None)),
        byte_offset: 0,
        byte_end: 0,
    }));
    assert!(
        crate::collectors::ptr_array_cache_fields(&class, &direct).is_empty(),
        "a direct slot replacement would make an entry snapshot stale"
    );

    let mut through_super = scan.clone();
    through_super.body.push(Stmt::Expr(Expr::SuperPropertySet {
        parent_class_id: 1,
        parent_class_name: Some("Parent".to_string()),
        key: Box::new(Expr::String("keys".to_string())),
        value: Box::new(Expr::Array(Vec::new(), None)),
    }));
    assert!(
        crate::collectors::ptr_array_cache_fields(&class, &through_super).is_empty(),
        "a super property set still writes with receiver=this"
    );
}

/// The routed call must still hand the callee a shadow-bound receiver slot.
///
/// #6925 kept the clone's `(double this, …)` ABI and its shadow-bound,
/// tagged-at-rest receiver slot precisely because `GC_TYPE_OBJECT` is MOVABLE
/// in the shipped configuration (#7019) — the `TaPtr` no-bind shortcut does not
/// transfer. Routing more call sites to the clone is only safe while that
/// remains true, so assert it at the callee rather than trusting the comment.
#[test]
fn proven_this_clone_binds_its_receiver_slot() {
    // This test asserts on the SHADOW-STACK lowering. Native roots are the
    // default now, so it has to say which lowering it is testing.
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let mut ir = emit(&guarded_site_module(), false);
    ir.push('\n');
    ir.push_str(&emit(&ptr_shape_local_module(), false));
    let names = pshape_definitions(&ir);
    assert!(
        !names.is_empty(),
        "nothing to check — no proven-`this` clone was emitted at all"
    );
    for name in names {
        // Anchor on the DEFINITION line, not the first mention: a routed call
        // site names the same symbol and appears earlier in the module, so
        // `find("@{name}(")` alone would slice the caller's body and then
        // "pass" by finding some other function's receiver bind.
        let def_line = ir
            .lines()
            .position(|l| l.starts_with("define") && l.contains(&format!("@{name}(")))
            .unwrap_or_else(|| panic!("clone {name} has no definition line"));
        let body: String = ir
            .lines()
            .skip(def_line)
            .take_while(|l| *l != "}")
            .collect::<Vec<_>>()
            .join("\n");
        let body = body.as_str();
        let store = body
            .find("store double %this_arg")
            .unwrap_or_else(|| panic!("{name}: receiver is never stored to a slot:\n{body}"));
        let bind = body
            .find("call void @js_shadow_slot_bind")
            .unwrap_or_else(|| panic!("{name}: receiver slot is never shadow-bound:\n{body}"));
        assert!(
            store < bind,
            "{name}: the receiver must be stored to its slot BEFORE the slot is \
             bound, with no safepoint between:\n{body}"
        );
    }
}

// ---------------------------------------------------------------------------
// #7142: the class-id dispatch tower, routed under an INLINE keys check.
// ---------------------------------------------------------------------------

/// `class Row { id; weight; score }` with the two methods the tower ratchets
/// need: `rescore` (four declared-field sites — the shape of
/// `benchmarks/apps/batch.ts`'s hot method) and `tag` (exactly
/// ONE, which is the profitability model's break-even and must be refused).
fn row_class() -> Class {
    let rescore = func(
        97,
        "rescore",
        vec![param(82, "factor", Type::Number)],
        Type::Number,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "score".to_string(),
                value: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Mul,
                        left: Box::new(this_get("weight")),
                        right: Box::new(Expr::LocalGet(82)),
                    }),
                    right: Box::new(this_get("id")),
                }),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(Some(this_get("score")), 0),
        ],
    );
    let tag = func(
        98,
        "tag",
        Vec::new(),
        Type::Number,
        vec![Stmt::Return(Some(this_get("id")), 0)],
    );
    class(
        103,
        "Row",
        vec![
            field("id", Type::Number),
            field("weight", Type::Number),
            field("score", Type::Number),
        ],
        vec![rescore, tag],
    )
}

/// A module whose `probe(r: Shaped)` calls both `Row` methods on a receiver
/// typed as an INTERFACE. `Shaped` is not in the class registry, which is
/// exactly what `needs_dynamic_dispatch` keys on — so both calls lower to the
/// `idispatch.*` class-id switch tower rather than to either of the two
/// guard-dominated routing sites. This is `batch.ts`'s `rows.map((r) => …)`
/// shape reduced to its essentials.
fn tower_site_module() -> Module {
    let mut m = Module::new("pshape_tower.ts");
    m.classes = vec![row_class()];
    m.functions = vec![func(
        1,
        "probe",
        vec![param(2, "r", Type::Named("Shaped".to_string()))],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(call(Expr::LocalGet(2), "rescore", vec![Expr::Number(1.5)])),
                right: Box::new(call(Expr::LocalGet(2), "tag", Vec::new())),
            }),
            0,
        )],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// The same interface-dispatch shape with an indexed method. The literal
/// argument supplies the nonnegative-i32 proof while the receiver stays
/// runtime-typed, matching `this._ent[id].sset.add(id)` in wolf-ecs.
fn indexed_tower_site_module() -> Module {
    const INDEX_ID: u32 = 83;
    let mut row = row_class();
    row.fields.push(array_field("values"));
    row.methods.push(func(
        99,
        "lookup",
        vec![param(INDEX_ID, "index", Type::Any)],
        Type::Any,
        vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::index_get_at(
                    Box::new(this_get("values")),
                    Box::new(Expr::LocalGet(INDEX_ID)),
                    0,
                )),
                right: Box::new(this_get("id")),
            }),
            0,
        )],
    ));

    let mut module = Module::new("pshape_index_tower.ts");
    module.classes = vec![row];
    module.functions = vec![func(
        1,
        "probeIndex",
        vec![param(2, "row", Type::Named("Shaped".to_string()))],
        Type::Any,
        vec![Stmt::Return(
            Some(call(Expr::LocalGet(2), "lookup", vec![Expr::Integer(0)])),
            0,
        )],
    )];
    module.init_kind = ModuleInitKind::Eager;
    module
}

/// Split rendered IR into `(label, body_lines)` — block labels render
/// unindented and colon-terminated, every instruction is indented.
/// The block an edge into `label` really enters: a body's moved stack check
/// (`stack_guard::move_check_to_call_sites`) sits in front of a calling block
/// as `stack_guard.*` blocks, which this follows to the one block they lead to.
fn through_stack_check(ir: &str, label: &str) -> String {
    let mut work = vec![label.to_string()];
    let mut seen = std::collections::HashSet::new();
    let mut exits = std::collections::BTreeSet::new();
    while let Some(l) = work.pop() {
        if !l.starts_with("stack_guard.") {
            exits.insert(l);
            continue;
        }
        if !seen.insert(l.clone()) {
            continue;
        }
        let start = format!("{l}:");
        for line in ir
            .lines()
            .skip_while(|line| *line != start)
            .skip(1)
            .take_while(|line| !line.ends_with(':'))
        {
            if line.trim_start().starts_with("br ") {
                for part in line.split("label %").skip(1) {
                    work.push(part.split([',', ' ']).next().unwrap().to_string());
                }
            }
        }
    }
    match exits.len() {
        1 => exits.into_iter().next().unwrap(),
        _ => label.to_string(),
    }
}

fn blocks(ir: &str) -> Vec<(String, Vec<&str>)> {
    let mut out: Vec<(String, Vec<&str>)> = Vec::new();
    for line in ir.lines() {
        if !line.starts_with(char::is_whitespace)
            && line.ends_with(':')
            && !line.starts_with("define")
        {
            out.push((line.trim_end_matches(':').to_string(), Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(line);
        }
    }
    out
}

/// The block that contains a `call` to `name`.
fn block_calling<'a>(
    bs: &'a [(String, Vec<&'a str>)],
    name: &str,
) -> Option<&'a (String, Vec<&'a str>)> {
    let needle = format!("@{}(", name);
    bs.iter().find(|(_, body)| {
        body.iter()
            .any(|l| l.contains("call ") && l.contains(&needle))
    })
}

/// Regression (#7142): the class-id dispatch tower routes its case to the
/// proven-`this` clone.
///
/// This is the site #7141 deliberately left alone: `batch.ts`'s receiver has no
/// static class, so neither existing routing site is ever reached and the clone
/// stayed dead on the one workload `Ptr<Shape>` exists for.
#[test]
fn tower_case_routes_to_proven_this_clone() {
    let ir = emit_static(&tower_site_module(), false);
    // Anti-vacuity: this must really be the class-id tower, not one of the two
    // guard-dominated sites.
    assert!(
        ir.contains("idispatch.case"),
        "the fixture no longer lowers through the class-id dispatch tower, so \
         this test would pass for the wrong reason:\n{ir}"
    );
    let defs = pshape_definitions(&ir);
    let calls = pshape_call_targets(&ir);
    let rescore = defs
        .iter()
        .find(|d| d.contains("__rescore$pshape"))
        .unwrap_or_else(|| panic!("no proven-`this` clone emitted for `rescore`: {defs:?}"));
    assert!(
        calls.iter().any(|c| c == rescore),
        "the dispatch tower's case proves the receiver's class_id; under an \
         inline keys check it must route to the proven-`this` clone instead of \
         the guard-ridden public body. defined={defs:?} called={calls:?}"
    );
}

#[test]
fn tower_case_composes_receiver_shape_and_proven_index_clones() {
    const INDEX_ID: u32 = 83;
    let ir = emit_static(&indexed_tower_site_module(), false);
    let caller = function_body(&ir, "__probeIndex(");
    let public = "perry_method_pshape_index_tower_ts__Row__lookup";
    let indexed = format!("{public}$idx_u31_{INDEX_ID}");
    let shaped = format!("{public}$pshape");
    let combined = format!("{shaped}$idx_u31_{INDEX_ID}");

    assert!(
        caller.contains(&format!("call double @{combined}("))
            && caller.contains(&format!("call double @{indexed}(")),
        "the shape hit must consume both proofs and the shape miss must retain the index proof:\n{caller}"
    );
    assert!(
        !caller.contains(&format!("call double @{shaped}("))
            && !caller.contains(&format!("call double @{public}(")),
        "a proven index must not be re-guarded by either public tower target:\n{caller}"
    );
}

/// Soundness ratchet (#7142): the routed call is dominated by a compare of the
/// receiver's authoritative ShapeId against `@perry_class_shape_id_*`.
///
/// A `class_id` match alone is NOT a layout proof — `delete inst.f` compacts
/// the packed slots while preserving `class_id`
/// (`object/delete_rest.rs`), which is why #7141 refused to route this site at
/// all. The compare below is the entire difference between sound and unsound,
/// so it is traced end to end: global → entry-hoisted scalar slot → reload in
/// the guard block → `icmp eq i32` → the branch that enters the clone's block.
#[test]
fn tower_route_is_guarded_by_the_class_shape_id() {
    let _shadow = crate::codegen::helpers::NativeRootsPin::shadow();
    let ir = emit_static(&tower_site_module(), false);
    let bs = blocks(&ir);
    let clone = pshape_definitions(&ir)
        .into_iter()
        .find(|d| d.contains("__rescore$pshape"))
        .expect("no proven-`this` clone for `rescore`");
    let (clone_block, _) = block_calling(&bs, &clone)
        .unwrap_or_else(|| panic!("the clone is never called — nothing to guard:\n{ir}"));

    // The block whose terminator enters the clone's block.
    let (_, guard_body) = bs
        .iter()
        .find(|(_, body)| {
            body.iter()
                .any(|l| l.starts_with("  br i1 ") && l.contains(&format!("label %{}", clone_block)))
        })
        .unwrap_or_else(|| {
            panic!("nothing conditionally branches to {clone_block} — the clone is reached unguarded:\n{ir}")
        });

    // 1. a class ShapeId global is loaded at function entry …
    // 2. … and parked in an entry slot …
    // 3. … which THIS guard block reloads …
    // 4. … and compares against the receiver's live ShapeId.
    //
    // There may be another hoisted load of the same global for an earlier
    // dynamic-dispatch shape probe (#8406), so follow each candidate's
    // dataflow into this guard instead of assuming the first load owns it.
    let (slot, expected) = ir
        .lines()
        .filter(|line| line.contains("= load i32, ptr @perry_class_shape_id_"))
        .find_map(|global_load| {
            let global_reg = global_load.trim().split(' ').next()?;
            let store = ir
                .lines()
                .find(|line| line.contains(&format!("store i32 {global_reg}, ptr ")))?;
            let slot = store.rsplit(' ').next()?;
            let expected = guard_body.iter().find_map(|line| {
                let line = line.trim();
                line.ends_with(&format!("load i32, ptr {slot}"))
                    .then(|| line.split(' ').next().map(str::to_string))
                    .flatten()
            })?;
            guard_body
                .iter()
                .any(|line| line.contains("icmp eq i32") && line.contains(&expected))
                .then(|| (slot.to_string(), expected))
        })
        .or_else(|| {
            // With whole-program static shapes the class ShapeId is a
            // constant: the guard compares the receiver's live ShapeId
            // (header offset 4) with that literal, and no slot is involved.
            guard_body.iter().find_map(|line| {
                let line = line.trim();
                let rhs = line.split("icmp eq i32 ").nth(1)?.rsplit(", ").next()?;
                rhs.parse::<u32>().ok().map(|_| (String::new(), rhs.to_string()))
            })
        })
        .unwrap_or_else(|| {
            panic!(
                "the routed call is not dominated by the hoisted ShapeId's reload and compare:\n{guard_body:#?}"
            )
        });
    assert!(
        slot.is_empty()
            || !ir
                .lines()
                .any(|line| line.contains("call void @js_shadow_slot_bind") && line.contains(&slot)),
        "a ShapeId scalar must not be registered as a moving GC root:\n{ir}"
    );
    assert!(
        guard_body
            .iter()
            .any(|l| l.contains("icmp eq i32") && l.contains(&expected)),
        "the routed call is not dominated by a ShapeId compare — a class_id \
         match alone does not prove the packed layout (`delete` compacts slots \
         while preserving class_id):\n{guard_body:#?}"
    );
    // The sticky prototype-descriptor / tracing latch the per-access inline
    // guard reads must be honoured too, or the route would be weaker than the
    // lowering it replaces.
    assert!(
        guard_body
            .iter()
            .all(|l| !l.contains("@PERRY_CLASS_FIELD_INLINE_GUARD_DISABLED")),
        "the routed call must use shape facts without a process latch:\n{guard_body:#?}"
    );
}

#[test]
fn tower_receiver_word_is_a_native_scalar() {
    let _native = crate::codegen::helpers::NativeRootsPin::native();
    let ir = emit_static(&tower_site_module(), false);
    // The tower selects by the receiver's class id against the prototype
    // constants: the header word (class_id | ShapeId) is an i64 scalar.
    let caller = ir
        .split("\ndefine ")
        .find(|f| f.contains("\npconst.selected"))
        .unwrap_or_else(|| panic!("the tower site has no constant selection:\n{ir}"));
    // The selection switches on `trunc i64 <word> to i32`.
    let switch = caller
        .lines()
        .find(|line| line.contains("switch i32") && line.contains("label %pconst.selected"))
        .unwrap_or_else(|| panic!("no class-id selection switch:\n{caller}"));
    let class_id = switch
        .split("switch i32 ")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .expect("switch operand")
        .trim()
        .to_string();
    let compare = caller
        .lines()
        .find(|line| {
            line.trim_start()
                .starts_with(&format!("{class_id} = trunc i64 "))
        })
        .unwrap_or_else(|| panic!("no receiver-word class id:\n{caller}"));
    let word = compare
        .split("trunc i64 ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .expect("compare operand")
        .trim()
        .to_string();
    assert!(
        caller
            .lines()
            .any(|line| line.trim_start().starts_with(&format!("{word} = phi i64"))),
        "the receiver word must be an i64 scalar:\n{caller}"
    );
    assert!(
        !caller.lines().any(|line| {
            (line.contains("store ") && line.contains(&format!(" {word},")))
                || (line.contains("@js_shadow_slot_bind") && line.contains(&word))
        }),
        "a receiver word must never be stored to a slot or registered as a moving GC root:\n{caller}"
    );
}

/// Profitability ratchet (#7142): a clone that deletes exactly ONE guarded
/// field site does not earn the tower's inline re-check, so the tower keeps
/// calling the public body.
///
/// The re-check IS one instance of the same header check the body would have
/// run at that single site, so routing there swaps a check for a check and adds
/// a second call site for nothing. The clone is still emitted — the two
/// guard-dominated routing sites pay no extra proof and take it happily.
#[test]
fn tower_route_refused_when_clone_deletes_one_field_site() {
    let ir = emit(&tower_site_module(), false);
    let defs = pshape_definitions(&ir);
    let calls = pshape_call_targets(&ir);
    let tag = defs
        .iter()
        .find(|d| d.contains("__tag$pshape"))
        .unwrap_or_else(|| {
            panic!(
                "`tag` admits a proven-`this` clone (it reads a declared field), \
                 so the refusal below would be vacuous without one: {defs:?}"
            )
        });
    assert!(
        !calls.iter().any(|c| c == tag),
        "`tag` has a single guarded field site, so routing the tower to its \
         clone trades one shape check for one shape check plus a branch and a \
         second call site. It must be refused. defined={defs:?} called={calls:?}"
    );
}

// NOTE on the `PERRY_PTR_SHAPE_LOCALS=0` direction: it is deliberately NOT a
// test in this file. `ptr_shape_locals_enabled` memoises in a `OnceLock`, so a
// test that sets the variable in-process observes whatever the first reader in
// the binary cached — it would pass by skipping itself far more often than it
// checked anything, which is precisely the vacuous gate this file exists to
// avoid. The knob direction is exercised out-of-process instead, by the census
// (`benchmarks/gates/repsel_census/README.md`), which re-runs the whole corpus under
// the knob on every CI job and asserts `ptr-shape-consumed` drops to zero.

/// The guarded direct-call site's dynamic fallback: the plain dispatch, or the
/// learning form a site with a learned receiver word uses.
fn is_dynamic_method_fallback(line: &str) -> bool {
    line.contains("@js_native_call_method_by_id(")
        || line.contains("@js_native_call_method_by_id_learn(")
}

/// The join block of the unproven method site a guard with no compiled arm
/// falls back to: `msite.merge` merges the probe's closure call and the
/// by-name miss (`js_method_call_slow`). `None` when the function has no
/// such miss or still calls the by-id dispatcher.
fn unproven_method_site_join<'a>(
    bs: &'a [(String, Vec<&'a str>)],
) -> Option<&'a (String, Vec<&'a str>)> {
    let lines = || bs.iter().flat_map(|(_, body)| body.iter());
    if lines().any(|line| is_dynamic_method_fallback(line))
        || !lines().any(|line| line.contains("@js_method_call_slow("))
    {
        return None;
    }
    bs.iter()
        .find(|(label, _)| label.starts_with("msite.merge"))
}

fn polymorphic_array_site_module() -> Module {
    let mut m = guarded_site_module();
    let mut own = bump_method();
    own.body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(this_get("value")),
            right: Box::new(Expr::Number(1.0)),
        }),
        0,
    )];
    m.classes[0]
        .methods
        .iter_mut()
        .find(|f| f.name == "bump")
        .unwrap()
        .body = own.body.clone();
    own.return_type = Type::Number;
    own.id = 192;
    let mut derived = class(102, "Derived", Vec::new(), vec![own]);
    derived.extends = Some(101);
    derived.extends_name = Some("Counter".into());
    let mut inherited = class(
        103,
        "Inherited",
        vec![field("extra", Type::Any)],
        Vec::new(),
    );
    inherited.extends = Some(101);
    inherited.extends_name = Some("Counter".into());
    m.classes.extend([derived, inherited]);
    m.functions[0].params[0].ty = Type::Array(Box::new(Type::Named("Counter".into())));
    m.functions[0].body = vec![Stmt::Expr(call(
        Expr::index_get_at(Box::new(Expr::LocalGet(2)), Box::new(Expr::Integer(0)), 0),
        "bump",
        Vec::new(),
    ))];
    m
}

#[test]
fn class_array_dispatch_consumes_own_subclass_shape_without_a_second_tower() {
    let ir = emit_static(&polymorphic_array_site_module(), false);
    let caller = function_body(&ir, "__probe(");
    assert!(caller.contains("method_direct.layout") && caller.contains("pconst.selected"));
    assert!(!caller.contains("@PERRY_PROTO_VALIDITY") && !caller.contains("holder."));
    assert!(!caller.contains("idispatch.") && !caller.contains("msite."));
    let subclass = blocks(&caller)
        .into_iter()
        .find(|(label, _)| label.starts_with("method_direct.sub0."))
        .expect("the subclass arm must be live");
    assert!(
        subclass
            .1
            .iter()
            .any(|line| line.contains("__Derived__bump$pshape("))
    );
    assert!(
        !subclass
            .1
            .iter()
            .any(|line| line.contains("__Derived__bump("))
    );
    let inherited = blocks(&caller)
        .into_iter()
        .find(|(label, _)| label.starts_with("method_direct.sub1."))
        .expect("the inherited arm must be live");
    assert!(
        inherited
            .1
            .iter()
            .any(|line| line.contains("__Counter__bump("))
    );
    assert!(!inherited.1.iter().any(|line| line.contains("$pshape(")));
    assert!(caller.contains("@js_native_call_method_by_id("));
    assert!(!caller.contains("@js_native_call_method_by_id_learn("));
}

#[test]
fn class_dispatch_compares_the_authoritative_packed_word() {
    let ir = emit_static(&polymorphic_array_site_module(), false);
    let caller = function_body(&ir, "__probe(");
    let tests: Vec<_> = blocks(&caller)
        .into_iter()
        .filter(|(label, _)| label.starts_with("method_direct.layout."))
        .collect();
    // The two declared bodies have layout clones; the inherited arm's case
    // enters its call directly (both layout edges would call one body).
    assert_eq!(tests.len(), 2);
    for (_, body) in tests {
        assert!(body.iter().any(|l| l.contains("icmp eq i64")));
        assert!(!body.iter().any(|l| l.contains("icmp eq i32")));
    }
    assert!(!caller.contains("@js_object_get_own_field_or_undef("));
    let read = blocks(&caller)
        .into_iter()
        .find(|(label, _)| label.starts_with("method_probe.read"))
        .expect("receiver word must be read only after admission");
    assert_eq!(
        read.1.iter().filter(|l| l.contains("icmp ne i32")).count(),
        2
    );
    assert!(
        read.1
            .iter()
            .any(|l| l.contains("and i32") && l.ends_with("3145728")),
        "the class tower must reject linked/null ShapeId kinds before exposing the packed word\n{:?}",
        read.1
    );
    assert!(
        read.1
            .iter()
            .any(|l| l.contains("icmp eq i32") && l.ends_with("0")),
        "only kind-plain ShapeIds may reach direct class dispatch\n{:?}",
        read.1
    );
    assert!(!read.1.iter().any(|l| l.contains("select i1")));
    let merge = blocks(&caller)
        .into_iter()
        .find(|(label, _)| label.starts_with("method_probe.merge"))
        .unwrap();
    assert!(
        merge
            .1
            .iter()
            .any(|l| l.contains("phi i1") && l.matches("[ 0,").count() == 2)
    );
    assert!(merge.1.iter().any(|l| l.contains("br i1")
        && l.contains("label %pconst.admitted")
        && l.contains("label %pconst.selected")));
    let dispatch = blocks(&caller)
        .into_iter()
        .find(|(label, _)| label.starts_with("pconst.admitted"))
        .unwrap();
    assert!(dispatch.1.iter().any(|l| l.contains("switch i32")));
}

#[test]
fn class_array_annotation_is_only_a_guard_candidate() {
    let mut m = polymorphic_array_site_module();
    m.functions[0].params[0].ty = Type::Array(Box::new(Type::Any));
    let ir = emit_static(&m, false);
    let caller = function_body(&ir, "__probe(");
    assert!(caller.contains("idispatch.") && !caller.contains("method_direct.sub0."));
}

#[test]
fn class_array_observable_args_keep_lookup_before_call() {
    let mut m = polymorphic_array_site_module();
    if let Stmt::Expr(Expr::Call { args, .. }) = &mut m.functions[0].body[0] {
        args.push(call(Expr::LocalGet(2), "shift", Vec::new()));
    } else {
        panic!("fixture must contain an actual indexed call");
    }
    let ir = emit_static(&m, false);
    let caller = function_body(&ir, "__probe(");
    // The method is read before the arguments: constant selection, then
    // the split lookup for a receiver no compiled body claims.
    let select = caller.find("pconst.selected").expect("constant selection");
    let lookup = caller
        .find("@js_method_lookup(")
        .expect("split lookup half");
    let shift = caller.find("shift").expect("observable argument");
    assert!(select < shift && lookup < shift, "{caller}");
    assert!(!caller.contains("method_direct.sub0."));
}

#[test]
fn class_array_object_args_do_not_reuse_receiver_proof() {
    let mut m = polymorphic_array_site_module();
    m.functions[0].params.push(param(3, "x", Type::Any));
    if let Stmt::Expr(Expr::Call { args, .. }) = &mut m.functions[0].body[0] {
        args.push(Expr::LocalGet(3));
    } else {
        panic!("fixture must contain an indexed call");
    }
    let ir = emit_static(&m, false);
    let caller = function_body(&ir, "__probe(");
    assert!(!caller.contains("method_direct.sub0."));
    assert!(caller.contains("idispatch."));
}

#[test]
fn class_array_field_coercion_before_later_read_keeps_old_dispatch() {
    let mut m = polymorphic_array_site_module();
    m.classes[0]
        .methods
        .iter_mut()
        .find(|f| f.name == "bump")
        .unwrap()
        .body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Mul,
                left: Box::new(this_get("value")),
                right: Box::new(Expr::Integer(3)),
            }),
            right: Box::new(this_get("value")),
        }),
        0,
    )];
    let ir = emit_static(&m, false);
    let caller = function_body(&ir, "__probe(");
    assert!(!caller.contains("method_direct.sub0."));
    assert!(caller.contains("idispatch."));
}

#[test]
fn class_array_subclass_callback_keeps_its_public_body() {
    let mut m = polymorphic_array_site_module();
    m.functions.push(func(
        901,
        "tick",
        Vec::new(),
        Type::Void,
        vec![Stmt::Return(None, 0)],
    ));
    m.classes[1].methods[0].body.insert(
        0,
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(901)),
            args: Vec::new(),
            byte_offset: 0,
            type_args: Vec::new(),
            callee_text: None,
        }),
    );
    let ir = emit_static(&m, false);
    let caller = function_body(&ir, "__probe(");
    let subclass = blocks(&caller)
        .into_iter()
        .find(|(label, _)| label.starts_with("method_direct.sub0."))
        .expect("the existing guard must remain");
    assert!(
        subclass
            .1
            .iter()
            .any(|line| line.contains("__Derived__bump("))
    );
    assert!(!subclass.1.iter().any(|line| line.contains("$pshape(")));
}

#[path = "proven_this_boxed_receiver_tests.rs"]
mod boxed_receiver_tests;
mod tower_cases;
