//! #6511 — cargo-test-visible coverage for the Math.*-result arithmetic
//! routing (the integration twin lives in
//! `tests/native_proof_regressions/math_mul_fastpath.rs` and only runs on
//! nightly/tag workflows). A multiply of `Math.*` results must stay on the
//! inline `fmul` fast path; a possibly-object operand must keep the
//! BigInt-aware `js_dynamic_mul` routing from #5970.

use crate::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{
    BinaryOp, CompareOp, Expr, Function, Module, ModuleInitKind, Param, Stmt, UpdateOp,
};

#[path = "scalar_own_read_tests.rs"]
mod scalar_own_read_tests;
#[path = "update_number_tests.rs"]
mod update_number_tests;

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
        is_entry_module: false,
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

fn probe_module(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Module {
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
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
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
            params,
            return_type: Type::Number,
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

fn emitted_ir(module: Module) -> String {
    String::from_utf8(compile_module(&module, ir_opts()).unwrap()).expect("LLVM IR should be UTF-8")
}

fn number_let(id: u32, name: &str, mutable: bool, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Number,
        mutable,
        init: Some(init),
    }
}

fn mul(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Mul,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn length_plus_one(object: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(object),
            property: "length".to_string(),
            byte_offset: 0,
        }),
        right: Box::new(Expr::Integer(1)),
    }
}

fn probe_ir(ir: &str) -> &str {
    let start = ir
        .find("define double @perry_fn_")
        .expect("probe function definition");
    let end = start + ir[start..].find("\n}").expect("probe function end");
    &ir[start..end]
}

#[test]
fn a_view_length_needs_its_accessor_for_numeric_addition() {
    for relink in [false, true] {
        let mut body = vec![Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 10,
            name: "view".to_string(),
            ty: Type::Named("Uint8Array".to_string()),
            mutable: false,
            init: Some(Expr::Uint8ArrayNew(Some(Box::new(Expr::Number(3.0))))),
        }];
        if relink {
            body.push(Stmt::Expr(Expr::ObjectSetPrototypeOf(
                Box::new(Expr::LocalGet(10)),
                Box::new(Expr::Null),
            )));
        }
        body.push(Stmt::Return(Some(length_plus_one(Expr::LocalGet(10))), 0));
        let module = probe_module("view_length.ts", Vec::new(), body);
        let mut opts = ir_opts();
        std::sync::Arc::make_mut(&mut opts.program_facts.elision).typed_metadata_unwritten =
            true.into();
        let ir = String::from_utf8(compile_module(&module, opts).unwrap()).unwrap();
        let probe = probe_ir(&ir);
        assert_eq!(
            probe.contains("@js_dynamic_string_or_number_add("),
            relink,
            "{probe}"
        );
        if !relink {
            assert!(probe.contains("fadd double"), "{probe}");
        }
    }
}

#[test]
fn proven_string_literal_length_is_numeric_but_annotations_are_not_proofs() {
    let literal_local = emitted_ir(probe_module(
        "literal_length_proof_unit.ts",
        Vec::new(),
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "label".to_string(),
                ty: Type::StringLiteral("abc".to_string()),
                mutable: false,
                init: Some(Expr::String("abc".to_string())),
            },
            Stmt::Return(Some(length_plus_one(Expr::LocalGet(10))), 0),
        ],
    ));
    let literal_local = probe_ir(&literal_local);
    assert!(
        literal_local.contains("fadd double")
            && !literal_local.contains("js_dynamic_string_or_number_add"),
        "a stable string-literal initializer proves `.length` numeric:\n{literal_local}"
    );

    let generic_receiver = emitted_ir(probe_module(
        "generic_length_receiver_unit.ts",
        vec![typed_param(2, "value", Type::Any)],
        vec![Stmt::Return(Some(length_plus_one(Expr::LocalGet(2))), 0)],
    ));
    let generic_receiver = probe_ir(&generic_receiver);
    assert!(
        generic_receiver.contains("call double @js_dynamic_string_or_number_add("),
        "an unconstrained receiver must keep generic JS `+` semantics:\n{generic_receiver}"
    );

    let false_annotation = emitted_ir(probe_module(
        "false_literal_annotation_length_unit.ts",
        vec![typed_param(2, "source", Type::Any)],
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "label".to_string(),
                ty: Type::StringLiteral("abc".to_string()),
                mutable: false,
                init: Some(Expr::LocalGet(2)),
            },
            Stmt::Return(Some(length_plus_one(Expr::LocalGet(10))), 0),
        ],
    ));
    let false_annotation = probe_ir(&false_annotation);
    assert!(
        false_annotation.contains("call double @js_dynamic_string_or_number_add("),
        "a literal annotation over an unconstrained value is not a proof:\n{false_annotation}"
    );

    let reassigned_local = emitted_ir(probe_module(
        "reassigned_literal_length_unit.ts",
        vec![typed_param(2, "source", Type::Any)],
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "label".to_string(),
                ty: Type::StringLiteral("abc".to_string()),
                mutable: true,
                init: Some(Expr::String("abc".to_string())),
            },
            Stmt::Expr(Expr::LocalSet(10, Box::new(Expr::LocalGet(2)))),
            Stmt::Return(Some(length_plus_one(Expr::LocalGet(10))), 0),
        ],
    ));
    let reassigned_local = probe_ir(&reassigned_local);
    assert!(
        reassigned_local.contains("call double @js_dynamic_string_or_number_add("),
        "a reassigned string local must not retain its initializer proof:\n{reassigned_local}"
    );
}

#[test]
fn math_result_multiply_stays_inline_fmul() {
    // The #6511 repro's accumulator-loop shape, with a call-free MathSin
    // operand (`Math.sin(i)`, not the repro's `i * 0.001`) so the only
    // `fmul` in the function is the Math-result multiply under test:
    // `for (i = 0; i < 64; i++) acc += Math.sqrt(i) * Math.sin(i);`
    let ir = emitted_ir(probe_module(
        "math_result_multiply_unit.ts",
        Vec::new(),
        vec![
            number_let(1, "acc", true, Expr::Integer(0)),
            number_let(3, "iterations", false, Expr::Integer(64)),
            Stmt::For {
                init: Some(Box::new(number_let(2, "i", true, Expr::Integer(0)))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(2)),
                    right: Box::new(Expr::LocalGet(3)),
                }),
                update: Some(Expr::Update {
                    id: 2,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::LocalSet(
                    1,
                    Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::LocalGet(1)),
                        right: Box::new(mul(
                            Expr::MathSqrt(Box::new(Expr::LocalGet(2))),
                            Expr::MathSin(Box::new(Expr::LocalGet(2))),
                        )),
                    }),
                ))],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
    ));
    assert!(
        ir.contains("call double @llvm.sqrt.f64") && ir.contains("call double @llvm.sin.f64"),
        "Math.sqrt / Math.sin should lower to their intrinsics:\n{ir}"
    );
    assert!(
        ir.contains("fmul double"),
        "a multiply of Math.* results must emit an inline fmul:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_dynamic_mul"),
        "a multiply of Math.* results must not route through the boxed \
         BigInt-aware multiply helper:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_number_coerce"),
        "Math.* results are already raw doubles — the fast path must not \
         re-coerce them:\n{ir}"
    );
}

// ---------------------------------------------------------------------------
// #8105 — a REASSIGNED numeric accumulator must reach the inline fast path.
//
// Every other `LocalGet` numeric proof needs the local to be write-once
// (`stable_local_type_proof` answers `None` once it is reassigned) or is an
// integer-range fact, so `15_mandelbrot`'s `let x = 0.0; … x = xtemp;` had no
// numeric proof at all and every `x * x` bailed to `js_dynamic_mul` — 1.71 G
// instructions for the benchmark, against 0.21 G once the proof lands.
//
// These assert on emitted IR rather than on the predicate, and they come in a
// PAIR: the positive case alone would pass against an analysis that admits
// every local, so the negative case pins the discriminating quantity.
// ---------------------------------------------------------------------------

/// Build the `15_mandelbrot` inner-loop shape over two reassigned locals.
///
/// `let x = 0.0; let y = 0.0; while (i < n) { const t = x * x - y * y; y = 2.0
/// * x * y; x = t; i++; } return x;`
fn mandelbrot_shaped_body(seed_x: Expr, seed_y: Expr) -> Vec<Stmt> {
    vec![
        number_let(10, "x", true, seed_x),
        number_let(11, "y", true, seed_y),
        number_let(12, "i", true, Expr::Integer(0)),
        number_let(13, "n", false, Expr::Integer(64)),
        Stmt::While {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(Expr::LocalGet(12)),
                right: Box::new(Expr::LocalGet(13)),
            },
            body: vec![
                number_let(
                    14,
                    "t",
                    false,
                    Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Sub,
                        left: Box::new(mul(Expr::LocalGet(10), Expr::LocalGet(10))),
                        right: Box::new(mul(Expr::LocalGet(11), Expr::LocalGet(11))),
                    },
                ),
                Stmt::Expr(Expr::LocalSet(
                    11,
                    Box::new(mul(
                        mul(Expr::Number(2.0), Expr::LocalGet(10)),
                        Expr::LocalGet(11),
                    )),
                )),
                Stmt::Expr(Expr::LocalSet(10, Box::new(Expr::LocalGet(14)))),
                Stmt::Expr(Expr::Update {
                    id: 12,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
            ],
        },
        Stmt::Return(Some(Expr::LocalGet(10)), 0),
    ]
}

#[test]
fn reassigned_number_accumulator_multiply_is_an_inline_fmul() {
    // Both accumulators are seeded from a Number literal and every later write
    // is arithmetic over the same set, so the number-by-construction fixpoint
    // admits them and the multiplies stay inline.
    let ir = emitted_ir(probe_module(
        "reassigned_numeric_accumulator_unit.ts",
        Vec::new(),
        mandelbrot_shaped_body(Expr::Number(0.0), Expr::Number(0.0)),
    ));
    assert!(
        ir.contains("fmul double"),
        "a multiply of reassigned number-by-construction locals must emit an \
         inline fmul:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_dynamic_mul"),
        "a reassigned local whose every write is number-producing must not \
         route through the BigInt-aware dynamic multiply:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_number_coerce"),
        "the proof is a canonical double at rest, so no residual coercion is \
         needed:\n{ir}"
    );
}

#[test]
fn a_number_local_is_a_canonical_raw_double_at_its_reads() {
    // 5L: `local_is_number` reaches `expr_produces_canonical_raw_f64`. The
    // accumulators are fractional (not integer locals), so before 5L the
    // raw-f64 predicate refused them and the array literal re-tested each
    // element against the lowest NaN-box tag (`0x7FF9 << 48`).
    let mut body = mandelbrot_shaped_body(Expr::Number(0.5), Expr::Number(0.25));
    *body.last_mut().expect("return") = Stmt::Return(
        Some(Expr::Array(
            vec![Expr::LocalGet(10), Expr::LocalGet(11)],
            None,
        )),
        0,
    );
    let ir = emitted_ir(probe_module(
        "number_local_raw_f64_unit.ts",
        Vec::new(),
        body,
    ));
    assert!(
        ir.contains("fmul double"),
        "the accumulators must still be proven Numbers:\n{ir}"
    );
    assert!(
        !ir.contains("9221401712017801216"),
        "a Number local is canonical raw f64 at its reads; the array literal \
         must not re-test it for a NaN-box tag:\n{ir}"
    );
}

#[test]
fn a_reassigned_local_seeded_from_a_parameter_keeps_the_dynamic_helper() {
    // The SABOTAGE arm. Identical body, but `x` is seeded from an `Any`
    // parameter — an unconstrained incoming value that could be a boxed
    // BigInt. The fixpoint must drop it (a parameter is never a candidate and
    // cannot be chased), and the multiply must keep #5970's routing.
    //
    // Without this, the positive test above would also pass against an
    // analysis that admits every reassigned local, which is precisely the
    // wrong-code shape #7773 shipped.
    let ir = emitted_ir(probe_module(
        "reassigned_from_param_unit.ts",
        vec![Param {
            byte_offset: 0,
            id: 2,
            name: "seed".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        mandelbrot_shaped_body(Expr::LocalGet(2), Expr::Number(0.0)),
    ));
    assert!(
        ir.contains("call double @js_dynamic_mul"),
        "a local seeded from an unconstrained parameter must keep the \
         BigInt-aware dynamic multiply:\n{ir}"
    );
}

#[test]
fn a_reassigned_local_written_from_a_string_keeps_the_dynamic_helper() {
    // Second sabotage arm: the seed is a Number, but a later write stores a
    // string. `+` on a string operand concatenates, so the local is NOT a
    // Number by construction and the fixpoint must drop it.
    let mut body = mandelbrot_shaped_body(Expr::Number(0.0), Expr::Number(0.0));
    // Insert `x = "oops";` between the declarations and the loop.
    body.insert(
        4,
        Stmt::Expr(Expr::LocalSet(
            10,
            Box::new(Expr::String("oops".to_string())),
        )),
    );
    let ir = emitted_ir(probe_module(
        "reassigned_with_string_write_unit.ts",
        Vec::new(),
        body,
    ));
    assert!(
        ir.contains("call double @js_dynamic_mul"),
        "one non-Number write must drop the whole local from the fact:\n{ir}"
    );
}

#[test]
fn dynamic_operand_multiply_keeps_bigint_aware_helper() {
    // #5970's correctness routing must survive: an operand that may be an
    // object (possible boxed BigInt / BigInt-returning valueOf) still goes
    // through the ToNumeric-running dynamic helper.
    let ir = emitted_ir(probe_module(
        "math_dynamic_operand_multiply_unit.ts",
        vec![Param {
            byte_offset: 0,
            id: 2,
            name: "x".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        vec![Stmt::Return(
            Some(mul(
                Expr::MathSqrt(Box::new(Expr::Integer(4))),
                Expr::LocalGet(2),
            )),
            0,
        )],
    ));
    assert!(
        ir.contains("call double @js_dynamic_mul"),
        "a possibly-object operand must keep the BigInt-aware dynamic \
         multiply routing:\n{ir}"
    );
}

// ---------------------------------------------------------------------------
// #7404 — the `%` integer fast path must fire for locals that are
// integer-valued within i64 range but NOT provably i32-range.
//
// These assert on the emitted IR rather than on a predicate, because the whole
// failure mode being fixed was a gate that was live but asking the wrong
// question: a test that only checked "nothing threw" would have passed against
// the broken compiler.
// ---------------------------------------------------------------------------

fn mod_(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Mod,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
    }
}

/// `let a = 12345678; for (…) { acc += a % 1000; a = a + 1; }`
///
/// `a` is mutated by an unbounded `+ 1` chain, so it is (correctly) NOT in the
/// i32-range `integer_locals` set, yet `a % 1000` takes the integer modulo fast path
/// rather than `frem double`, i.e. a `bl _fmod` libm call on AArch64.
#[test]
fn i64_range_local_reaches_the_integer_modulo_fast_path() {
    let ir = emitted_ir(probe_module(
        "mod_i64_local_unit.ts",
        Vec::new(),
        vec![
            number_let(1, "acc", true, Expr::Integer(0)),
            number_let(2, "a", true, Expr::Integer(12345678)),
            Stmt::For {
                init: Some(Box::new(number_let(3, "i", true, Expr::Integer(0)))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(3)),
                    right: Box::new(Expr::Integer(64)),
                }),
                update: Some(Expr::Update {
                    id: 3,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![
                    Stmt::Expr(Expr::LocalSet(
                        1,
                        Box::new(add(
                            Expr::LocalGet(1),
                            mod_(Expr::LocalGet(2), Expr::Integer(1000)),
                        )),
                    )),
                    Stmt::Expr(Expr::LocalSet(
                        2,
                        Box::new(add(Expr::LocalGet(2), Expr::Integer(1))),
                    )),
                ],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
    ));
    assert!(
        ir.contains("srem i64"),
        "`a % 1000` for an i64-range increment counter must lower to srem, \
         not a frem/fmod libm call:\n{ir}"
    );
}

/// The dividend may come from the i64-range set; the **divisor** may not.
///
/// `srem(x, 0)` is UB in LLVM while JS requires NaN, and the lowering's
/// zero guard only recognises a literal `0`. A counter that walks through zero
/// (`d = d - 1`) is exactly what the i64-range set admits, so it must stay on
/// `frem`.
#[test]
fn i64_range_local_is_refused_as_a_modulo_divisor() {
    let ir = emitted_ir(probe_module(
        "mod_i64_divisor_unit.ts",
        Vec::new(),
        vec![
            number_let(1, "acc", true, Expr::Integer(0)),
            number_let(2, "d", true, Expr::Integer(10)),
            Stmt::For {
                init: Some(Box::new(number_let(3, "i", true, Expr::Integer(0)))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(3)),
                    right: Box::new(Expr::Integer(64)),
                }),
                update: Some(Expr::Update {
                    id: 3,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![
                    Stmt::Expr(Expr::LocalSet(
                        1,
                        Box::new(add(
                            Expr::LocalGet(1),
                            mod_(Expr::Integer(1000), Expr::LocalGet(2)),
                        )),
                    )),
                    Stmt::Expr(Expr::LocalSet(
                        2,
                        Box::new(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Sub,
                            left: Box::new(Expr::LocalGet(2)),
                            right: Box::new(Expr::Integer(1)),
                        }),
                    )),
                ],
            },
            Stmt::Return(Some(Expr::LocalGet(1)), 0),
        ],
    ));
    assert!(
        !ir.contains("srem i64"),
        "a divisor that can walk through zero must NOT reach srem \
         (srem by 0 is UB; JS requires NaN):\n{ir}"
    );
}

// ── #7592: `s.charCodeAt(i)` in a hash loop ─────────────────────────────
//
// `honest_bench`'s `json_pipeline` FNV-1a phase hashes a 68 MB string one
// `charCodeAt` at a time. Its leaf profile was 85% opaque runtime calls:
// `js_string_char_code_at` 31.5%, `js_dynamic_bitxor` 31.0%,
// `js_string_number_index_to_i32` 13.1%, `js_get_string_pointer_unified` 9.0% —
// only 15% was the JS loop. Two independent defects produced that, and each
// assertion below pins exactly one of them.

fn typed_param(id: u32, name: &str, ty: Type) -> Param {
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

/// `recv.charCodeAt(index)`
fn char_code_at(recv: Expr, index: Expr) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(recv),
            property: "charCodeAt".to_string(),
            byte_offset: 0,
        }),
        args: vec![index],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

/// `for (let i = 0; i < 64; i++) h = (h ^ recv.charCodeAt(i)) | 0;`
fn hash_loop_ir(param_ty: Type) -> String {
    let recv = Expr::LocalGet(1);
    let (params, mut body) = if matches!(param_ty, Type::String) {
        (
            Vec::new(),
            vec![Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: Type::String,
                mutable: false,
                init: Some(Expr::String(
                    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+-".to_string(),
                )),
            }],
        )
    } else {
        (vec![typed_param(1, "s", param_ty)], Vec::new())
    };
    body.extend([
        number_let(10, "h", true, Expr::Integer(0)),
        Stmt::For {
            init: Some(Box::new(number_let(11, "i", true, Expr::Integer(0)))),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(Expr::LocalGet(11)),
                right: Box::new(Expr::Integer(64)),
            }),
            update: Some(Expr::Update {
                id: 11,
                op: UpdateOp::Increment,
                prefix: false,
            }),
            body: vec![Stmt::Expr(Expr::LocalSet(
                10,
                Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::BitOr,
                    left: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::BitXor,
                        left: Box::new(Expr::LocalGet(10)),
                        right: Box::new(char_code_at(recv, Expr::LocalGet(11))),
                    }),
                    right: Box::new(Expr::Integer(0)),
                }),
            ))],
        },
        Stmt::Return(Some(Expr::LocalGet(10)), 0),
    ]);
    emitted_ir(probe_module("char_code_at_unit.ts", params, body))
}

/// The lines of each block of `ir` whose label starts with `prefix`.
fn blocks_labelled<'a>(ir: &'a str, prefix: &str) -> Vec<&'a str> {
    let mut inside = false;
    let mut lines = Vec::new();
    for line in ir.lines() {
        if !line.starts_with(' ') && line.ends_with(':') {
            inside = line.starts_with(prefix);
        } else if line.starts_with('}') {
            inside = false;
        } else if inside {
            lines.push(line);
        }
    }
    lines
}

#[test]
fn char_code_at_on_a_proven_string_receiver_is_statically_numeric() {
    // Defect 1: `is_numeric_expr` had no arm for a String-method call, so
    // `h ^ s.charCodeAt(i)` failed `expr/binary.rs`'s "both operands are
    // statically primitive" test and every iteration paid a
    // `js_dynamic_bitxor` FFI call to compute an integer xor.
    //
    // The loop is versioned on its indexed-owner proof (#13373): the admitted
    // clone reads the byte and xors it as an i32 with no call at all. The
    // other clone runs when the entry test fails (an SSO or non-ASCII
    // receiver, a modified `%String.prototype%`); its `charCodeAt` is the
    // checked entry (#11915), and its xor takes the guarded i32 form, whose
    // dynamic arm is reached only by a value the f64 test refuses (NaN of an
    // out-of-range index). No per-iteration helper call either way.
    let ir = hash_loop_ir(Type::String);
    let fast = blocks_labelled(&ir, "indexed.owner.fast").join("\n");
    assert!(
        fast.contains("xor i32") && !fast.contains("@js_dynamic_bitxor"),
        "the admitted loop must xor the charCodeAt result inline as an i32:\n{ir}"
    );
    let dynamic = blocks_labelled(&ir, "bitwise_i32_left.dynamic").join("\n");
    assert_eq!(
        ir.matches("call double @js_dynamic_bitxor").count(),
        dynamic.matches("call double @js_dynamic_bitxor").count(),
        "a xor against String.prototype.charCodeAt may reach the BigInt-aware \
         dynamic helper only behind the guarded i32 form's numeric test:\n{ir}"
    );
}

#[test]
fn char_code_at_on_a_proven_string_receiver_emits_the_inline_ascii_read() {
    // Defect 2: even with the receiver handle resolved, each character cost
    // two more opaque calls (`js_string_number_index_to_i32` +
    // `js_string_char_code_at`), which also pinned the loop-invariant header
    // loads inside the loop because LICM cannot hoist across an opaque call.
    let ir = hash_loop_ir(Type::String);
    assert!(
        ir.contains("cca.fast"),
        "a runtime-proven string receiver must get the inline ASCII charCodeAt fast \
         path:\n{ir}"
    );
    assert!(
        ir.contains("load i8"),
        "the ASCII fast path must read the character as a single byte \
         load:\n{ir}"
    );
    // The slow arm is still emitted — it is what services SSO receivers,
    // non-ASCII payloads, out-of-range and non-numeric indices. Its presence
    // is the proof that the fast path did NOT replace the correct lowering,
    // only shortcut it. #11915: it is the checked entry, which also serves a
    // modified `String.prototype`.
    assert!(
        ir.contains("call double @js_string_m_charCodeAt1"),
        "the inline path must keep the runtime entry as its fallback \
         arm:\n{ir}"
    );
}

#[test]
fn char_code_at_on_an_unproven_receiver_keeps_a_guarded_runtime_miss() {
    // A tag-proven String uses the shared checked emitter. The non-string
    // arm can still call a user method returning BigInt, so its result must
    // not acquire an unconditional static Number claim.
    let ir = hash_loop_ir(Type::Any);
    assert!(
        ir.contains("anystr.string") && ir.contains("anystr.generic") && ir.contains("cca.fast"),
        "an unproven receiver must guard the inline StringHeader read:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_typed_feedback_native_call_method_by_id"),
        "the non-string miss must keep ordinary method semantics:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_dynamic_bitxor"),
        "an unproven receiver's method result may still be a BigInt, so the \
         xor must keep the dynamic helper:\n{ir}"
    );
}

#[test]
fn only_number_returning_string_methods_are_claimed_numeric() {
    // `codePointAt` returns `undefined` (a NaN-BOX tag) for an out-of-range
    // index and `at`/`charAt` return strings, so claiming them numeric would
    // hand a tagged value to an `fadd`/inline-xor. Pinning the exact set here
    // means widening it is a deliberate edit, not a copy-paste from
    // `is_known_string_method_name`.
    const CLAIMED: [&str; 5] = [
        "charCodeAt",
        "indexOf",
        "lastIndexOf",
        "search",
        "localeCompare",
    ];
    for name in CLAIMED {
        assert!(
            super::string_method_returns_number(name),
            "{name} lowers to a raw double and must be claimed numeric"
        );
    }
    for name in [
        "codePointAt",
        "at",
        "charAt",
        "startsWith",
        "endsWith",
        "includes",
        "slice",
        "split",
        "match",
    ] {
        assert!(
            !super::string_method_returns_number(name),
            "{name} does not always evaluate to a Number and must not be claimed"
        );
    }
    // The claim mirrors `lower_call/property_get.rs`'s static-String routing
    // condition; an admitted name that is ALSO array-only would never reach
    // `lower_string_method`, and the claim would be about a call that lowers
    // somewhere else entirely.
    for name in CLAIMED {
        assert!(
            !crate::lower_call::property_get::is_array_only_method_name(name),
            "{name} must not be array-only, or the routing mirror is wrong"
        );
        assert!(
            crate::lower_string_method::is_known_string_method_name(name),
            "{name} must be a known String method, or it never routes to \
             lower_string_method"
        );
    }
}

/// #7796 — an element read at a NON-numeric index is not a numeric read.
///
/// `a[Symbol.iterator]` on a `number[]` is a property read on the array
/// object, and it answers with a function. Typing the local that holds it as
/// `number` made the truthiness test lower to `fcmp one %v, 0.0` — and every
/// NaN-boxed pointer IS a NaN, so that comparison is false for every function,
/// object and string alive. `if (f)` took the false branch on a value that
/// `typeof` called a function and `Boolean()` called true.
mod symbol_keyed_element_reads {
    use super::*;

    /// Slice out the probe function so an assertion cannot be satisfied by
    /// some unrelated part of the module.
    fn probe_body(ir: &str) -> String {
        let start = ir
            .find("__probe(")
            .map(|i| ir[..i].rfind("define").expect("define before probe"))
            .expect("probe function must be emitted");
        let end = ir[start..].find("\n}").expect("probe must terminate") + start;
        ir[start..end].to_string()
    }

    fn array_of_numbers(id: u32) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: "a".to_string(),
            ty: Type::Array(Box::new(Type::Number)),
            mutable: false,
            init: Some(Expr::Array(vec![Expr::Integer(1)], None)),
        }
    }

    fn truthy_return(local: u32) -> Stmt {
        Stmt::Return(
            Some(Expr::Conditional {
                byte_offset: 0,
                condition: Box::new(Expr::LocalGet(local)),
                then_expr: Box::new(Expr::Integer(1)),
                else_expr: Box::new(Expr::Integer(0)),
            }),
            0,
        )
    }

    #[test]
    fn a_symbol_indexed_element_is_tested_with_js_is_truthy() {
        // const a: number[] = [1];
        // const sym = Symbol.iterator;
        // const f = a[sym];
        // return f ? 1 : 0;
        let ir = emitted_ir(probe_module(
            "symbol_keyed_element_read.ts",
            Vec::new(),
            vec![
                array_of_numbers(1),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "sym".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::WellKnownSymbol("iterator")),
                },
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 3,
                    name: "f".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::index_get_at(
                        Box::new(Expr::LocalGet(1)),
                        Box::new(Expr::LocalGet(2)),
                        0,
                    )),
                },
                truthy_return(3),
            ],
        ));
        let body = probe_body(&ir);
        assert!(
            body.contains("js_is_truthy"),
            "a symbol-keyed read must go through the general truthiness \
             helper, or a NaN-boxed function reads as false:\n{body}"
        );
        assert!(
            fcmp_one_only_under_the_plain_number_guard(&body),
            "the numeric fast path must not fire for a non-numeric index:\n{body}"
        );
    }

    /// The dynamic truthiness lowering decides a plain (untagged, non-NaN)
    /// double inline with `fcmp one` — but only inside its `truthy.num` block,
    /// after the bit test that proves the value is a number. An `fcmp one`
    /// anywhere else is the unguarded numeric claim these tests forbid.
    fn fcmp_one_only_under_the_plain_number_guard(body: &str) -> bool {
        let mut label = String::new();
        for line in body.lines() {
            let trimmed = line.trim_start();
            if !line.starts_with(' ') && trimmed.ends_with(':') {
                label = trimmed.trim_end_matches(':').to_string();
            } else if trimmed.contains("fcmp one") && !label.starts_with("truthy.num") {
                return false;
            }
        }
        true
    }

    #[test]
    fn a_numeric_index_keeps_the_array_fast_path_but_not_a_truthiness_claim() {
        // A numeric index preserves the guarded array read, but its boxed
        // fallback means the result binding still needs runtime truthiness.
        let ir = emitted_ir(probe_module(
            "numeric_element_read.ts",
            Vec::new(),
            vec![
                array_of_numbers(1),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "i".to_string(),
                    ty: Type::Number,
                    mutable: false,
                    init: Some(Expr::Integer(0)),
                },
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 3,
                    name: "v".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::index_get_at(
                        Box::new(Expr::LocalGet(1)),
                        Box::new(Expr::LocalGet(2)),
                        0,
                    )),
                },
                truthy_return(3),
            ],
        ));
        let body = probe_body(&ir);
        assert!(
            body.contains("arr.guard.deref") && body.contains("arr.fast"),
            "a numeric index must keep the guarded array read:\n{body}"
        );
        assert!(
            body.contains("js_is_truthy"),
            "the result binding must use runtime truthiness:\n{body}"
        );
        assert!(
            fcmp_one_only_under_the_plain_number_guard(&body),
            "the read's boxed fallback must not become a numeric proof:\n{body}"
        );
    }
}

#[path = "number_result_tests.rs"]
mod number_result_tests;

/// `const s = <init>; for (let i = 0; i < 64; i++) u8[i] = s.charCodeAt(i);`
/// with `u8` an annotated `Uint8Array` parameter and `s` declared `ty`.
fn char_code_at_byte_store_ir(ty: Type, init: Expr) -> String {
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "s".to_string(),
            ty,
            mutable: false,
            init: Some(init),
        },
        Stmt::For {
            init: Some(Box::new(number_let(11, "i", true, Expr::Integer(0)))),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(Expr::LocalGet(11)),
                right: Box::new(Expr::Integer(64)),
            }),
            update: Some(Expr::Update {
                id: 11,
                op: UpdateOp::Increment,
                prefix: false,
            }),
            body: vec![Stmt::Expr(Expr::IndexSet {
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::LocalGet(11)),
                value: Box::new(char_code_at(Expr::LocalGet(2), Expr::LocalGet(11))),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            })],
        },
        Stmt::Return(Some(Expr::Integer(0)), 0),
    ];
    emitted_ir(probe_module(
        "char_code_at_byte_store_unit.ts",
        vec![typed_param(1, "u8", Type::Named("Uint8Array".to_string()))],
        body,
    ))
}

#[test]
fn char_code_at_stored_into_a_uint8array_needs_no_tonumber_call() {
    // #14970: a byte store converts a value that may not be a Number with
    // ToNumber in the runtime. `charCodeAt` on a proven string is a Number,
    // and that holds without the program facts (this module carries none),
    // so the store stays on the native byte store.
    let literal = Expr::String("abcdefghijklmnopqrstuvwxyz".to_string());
    // `const s = atob(b64)` reaches codegen declared `Any`: the string proof
    // comes from the initializer alone.
    let decoded = Expr::Atob(Box::new(Expr::String("QUJDREVGR0g=".to_string())));
    for (ty, init) in [(Type::String, literal), (Type::Any, decoded)] {
        let ir = char_code_at_byte_store_ir(ty, init);
        let probe = probe_ir(&ir);
        assert!(
            !probe.contains("@js_typed_array_index_set_dynamic")
                && !probe.contains("@js_typed_feedback_native_call_method_by_id"),
            "a Number-valued byte store must not take the runtime ToNumber \
             store, nor its value the generic method site:\n{probe}"
        );
    }
}
