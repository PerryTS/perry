//! Hit-path lowering census: operations are decided inline, and a runtime helper is called
//! only on the arm that genuinely needs it.
//!
//! Every positive assertion is paired with the fallback that must remain, so a
//! fast path that widened past its exact predicate — or one that stopped being
//! reached — fails here rather than only in the gap suite.

use crate::temp_root_coverage::main_ir_for;
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{
    BinaryOp, CompareOp, Expr, Function, Module, ObjectPart, Param, Stmt, SwitchCase, UnaryOp,
    UpdateOp,
};

const X: u32 = 1;
const Y: u32 = 2;
const R: u32 = 3;

fn let_any(id: u32, name: &str, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable: true,
        init: Some(init),
    }
}

/// `let x: any = undefined; let y: any = undefined; <stmts>` as module init.
fn init_ir(name: &str, stmts: Vec<Stmt>) -> String {
    let mut init = vec![
        let_any(X, "x", Expr::Undefined),
        let_any(Y, "y", Expr::Undefined),
    ];
    init.extend(stmts);
    main_ir_for(name, init)
}

fn typeof_cmp(op: CompareOp, operand: Expr, literal: &str) -> Stmt {
    let_any(
        R,
        "r",
        Expr::Compare {
            byte_offset: 0,
            op,
            left: Box::new(Expr::TypeOf(Box::new(operand))),
            right: Box::new(Expr::String(literal.to_string())),
        },
    )
}

/// Body of the block whose label starts with `label` (up to the next label).
fn block_body(ir: &str, label: &str) -> String {
    super::class_field_barrier_tests::block_body(ir, label)
        .unwrap_or_else(|| panic!("no block {label} in:\n{ir}"))
}

fn function_slice<'a>(ir: &'a str, symbol: &str) -> &'a str {
    let needle = format!("@{symbol}(");
    let start = ir
        .match_indices("define ")
        .find(|(index, _)| {
            let line_end = ir[*index..].find('\n').map_or(ir.len(), |o| index + o);
            ir[*index..line_end].contains(&needle)
        })
        .map(|(index, _)| index)
        .unwrap_or_else(|| panic!("missing function {symbol}:\n{ir}"));
    let end = ir[start..].find("\n}").map_or(ir.len(), |o| start + o);
    &ir[start..end]
}

fn param(id: u32, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn function(id: u32, name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

/// Compile `functions` with one unknown call each from module init, so every
/// function gets a public entry that unknown callers reach.
fn module_ir(module_name: &str, functions: Vec<Function>) -> String {
    let mut module = Module::new(module_name);
    for f in &functions {
        module.init.push(Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(f.id)),
            args: f.params.iter().map(|_| Expr::Undefined).collect(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }));
    }
    module.functions = functions;
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8")
}

// ---------------------------------------------------------------------------
// typeof
// ---------------------------------------------------------------------------

#[test]
fn typeof_string_undefined_and_boolean_are_decided_without_the_classifier() {
    for (i, literal) in ["string", "undefined", "boolean"].into_iter().enumerate() {
        let ir = init_ir(
            &format!("typeof_exact_{i}"),
            vec![typeof_cmp(CompareOp::Eq, Expr::LocalGet(X), literal)],
        );
        assert!(!ir.contains("@js_value_typeof_tag("), "{literal}:\n{ir}");
        assert!(!ir.contains("@js_value_typeof("), "{literal}:\n{ir}");
        assert!(!ir.contains("@js_string_equals("), "{literal}:\n{ir}");
    }
}

#[test]
fn typeof_object_function_symbol_ask_the_integer_classifier_once() {
    for (i, literal) in ["object", "function", "symbol"].into_iter().enumerate() {
        let ir = init_ir(
            &format!("typeof_classifier_{i}"),
            vec![typeof_cmp(CompareOp::Ne, Expr::LocalGet(X), literal)],
        );
        assert_eq!(
            ir.matches("call i32 @js_value_typeof_tag(").count(),
            1,
            "{literal}: exactly one classifier call:\n{ir}"
        );
        assert!(!ir.contains("@js_value_typeof("), "{literal}:\n{ir}");
        assert!(!ir.contains("@js_string_equals("), "{literal}:\n{ir}");
    }
}

/// R-TYPEOF-INLINE: the BigInt tag is disjoint from every other kind, so
/// `typeof x !== "bigint"` is one compare of the top 16 bits, no classifier.
#[test]
fn typeof_bigint_is_one_tag_compare() {
    let ir = init_ir(
        "typeof_classifier_bigint",
        vec![typeof_cmp(CompareOp::Ne, Expr::LocalGet(X), "bigint")],
    );
    assert!(!ir.contains("@js_value_typeof_tag("), "{ir}");
    assert!(!ir.contains("@js_value_typeof("), "{ir}");
    assert!(!ir.contains("@js_string_equals("), "{ir}");
    assert!(
        ir.contains(&format!(", {}", crate::nanbox::BIGINT_TAG_TOP16_I64)),
        "the top 16 bits are compared with the BigInt tag:\n{ir}"
    );
}

#[test]
fn typeof_of_a_property_read_and_loose_equality_use_the_tag_route() {
    let property = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(X)),
        property: "a".to_string(),
        byte_offset: 0,
    };
    let ir = init_ir(
        "typeof_property_read",
        vec![typeof_cmp(CompareOp::LooseEq, property, "string")],
    );
    assert!(!ir.contains("@js_value_typeof("), "{ir}");
    assert!(!ir.contains("@js_loose_eq("), "{ir}");
}

// ---------------------------------------------------------------------------
// switch
// ---------------------------------------------------------------------------

fn switch_on(discriminant: Expr, tests: Vec<Expr>) -> Stmt {
    let mut cases: Vec<SwitchCase> = tests
        .into_iter()
        .enumerate()
        .map(|(i, test)| SwitchCase {
            test: Some(test),
            body: vec![
                Stmt::Expr(Expr::LocalSet(R, Box::new(Expr::Number(i as f64)))),
                Stmt::Break,
            ],
        })
        .collect();
    cases.push(SwitchCase {
        test: None,
        body: vec![Stmt::Expr(Expr::LocalSet(R, Box::new(Expr::Number(-1.0))))],
    });
    Stmt::Switch {
        byte_offset: 0,
        discriminant,
        cases,
    }
}

#[test]
fn a_short_numeric_switch_dispatches_by_fcmp() {
    let ir = init_ir(
        "switch_numeric_short",
        vec![
            let_any(R, "r", Expr::Undefined),
            switch_on(
                Expr::LocalGet(X),
                vec![Expr::Integer(0), Expr::Integer(1), Expr::Integer(2)],
            ),
        ],
    );
    assert!(ir.contains("switch.bst"), "{ir}");
    assert!(!ir.contains("@js_switch_strict_equals("), "{ir}");
}

#[test]
fn literal_cases_are_tested_inline_and_other_cases_keep_the_helper() {
    let ir = init_ir(
        "switch_string_literals",
        vec![
            let_any(R, "r", Expr::Undefined),
            switch_on(
                Expr::LocalGet(X),
                vec![
                    Expr::String("alpha".to_string()),
                    Expr::String("b".to_string()),
                    Expr::Integer(3),
                    Expr::Bool(true),
                    Expr::Null,
                ],
            ),
        ],
    );
    assert!(ir.contains("streqlit.tag"), "{ir}");
    assert!(!ir.contains("@js_switch_strict_equals("), "{ir}");

    let ir = init_ir(
        "switch_non_literal_case",
        vec![
            let_any(R, "r", Expr::Undefined),
            switch_on(
                Expr::LocalGet(X),
                vec![Expr::String("alpha".to_string()), Expr::LocalGet(Y)],
            ),
        ],
    );
    assert_eq!(
        ir.matches("call i32 @js_switch_strict_equals(").count(),
        1,
        "only the non-literal case keeps the runtime helper:\n{ir}"
    );
}

/// A case expression can collect, and a property's value has no root of its
/// own: each comparison reads the discriminant from its root, below the case
/// expression, and one block releases that root on every way out of the tests.
#[test]
fn a_switch_value_is_read_from_its_root_after_every_collecting_case() {
    let read = |id, name: &str| Expr::PropertyGet {
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(id)),
        property: name.to_string(),
    };
    let switch = |tests| {
        vec![
            let_any(R, "r", Expr::Undefined),
            switch_on(read(X, "url"), tests),
        ]
    };
    let ir = init_ir(
        "switch_collecting_cases",
        switch(vec![read(Y, "a"), read(Y, "b")]),
    );
    let lines: Vec<&str> = ir.lines().map(str::trim).collect();
    let mut compared = 0;
    for (at, line) in lines.iter().enumerate() {
        let Some((_, args)) = line.split_once("call i32 @js_switch_strict_equals(double ") else {
            continue;
        };
        compared += 1;
        let value = args.split(',').next().unwrap();
        let defined = lines[..at]
            .iter()
            .rposition(|line| line.starts_with(&format!("{value} = ")))
            .unwrap_or_else(|| panic!("no definition of {value}:\n{ir}"));
        assert!(
            !lines[defined..at]
                .iter()
                .any(|line| line.contains("@js_object_get_field")),
            "the switch value {value} is older than the case value:\n{ir}"
        );
    }
    assert_eq!(compared, 2, "{ir}");
    assert!(ir.contains("switch.chosen"), "{ir}");

    let ir = init_ir(
        "switch_literal_cases",
        switch(vec![Expr::String("a".to_string()), Expr::Bool(true)]),
    );
    assert!(!ir.contains("switch.chosen"), "{ir}");
}

// ---------------------------------------------------------------------------
// Math.max / Math.min
// ---------------------------------------------------------------------------

#[test]
fn two_argument_math_max_min_use_intrinsics_behind_a_plain_double_test() {
    let ir = init_ir(
        "math_minmax_any",
        vec![
            let_any(
                R,
                "r",
                Expr::MathMax(vec![Expr::LocalGet(X), Expr::LocalGet(Y)]),
            ),
            let_any(
                10,
                "s",
                Expr::MathMin(vec![Expr::LocalGet(X), Expr::LocalGet(Y)]),
            ),
        ],
    );
    assert!(
        block_body(&ir, "math.minmax.fast.").contains("@llvm.maximum.f64(")
            || ir.contains("@llvm.maximum.f64("),
        "{ir}"
    );
    assert!(ir.contains("@llvm.minimum.f64("), "{ir}");
    assert!(
        ir.contains("@js_math_max_2(") && ir.contains("@js_math_min_2("),
        "tagged operands must keep the coercing helper:\n{ir}"
    );

    let ir = init_ir(
        "math_max_numbers",
        vec![let_any(
            R,
            "r",
            Expr::MathMax(vec![Expr::Number(1.5), Expr::Number(-0.0)]),
        )],
    );
    assert!(
        !ir.contains("call double @js_math_minmax_spread("),
        "proven numbers need no helper:\n{ir}"
    );
}

#[test]
fn nary_math_max_min_fold_inline_without_an_array() {
    let nums = |n: f64| Expr::Number(n);
    let ir = init_ir(
        "math_minmax_nary_numbers",
        vec![
            let_any(
                R,
                "r",
                Expr::MathMax(vec![nums(1.5), nums(2.5), nums(-0.0)]),
            ),
            let_any(
                10,
                "s",
                Expr::MathMin(vec![nums(1.5), nums(2.5), nums(-0.0)]),
            ),
        ],
    );
    assert!(!ir.contains("call double @js_math_minmax_spread("), "{ir}");
    assert!(!ir.contains("@js_array_alloc("), "{ir}");
    assert_eq!(
        ir.matches("@llvm.maximum.f64(").count()
            - ir.matches("declare double @llvm.maximum.f64(").count(),
        2,
        "{ir}"
    );
    let ir = init_ir(
        "math_minmax_nary_any",
        vec![let_any(
            R,
            "r",
            Expr::MathMin(vec![
                Expr::LocalGet(X),
                Expr::LocalGet(Y),
                Expr::Number(1.0),
            ]),
        )],
    );
    assert!(!ir.contains("call double @js_math_minmax_spread("), "{ir}");
    assert!(!ir.contains("@js_array_alloc("), "{ir}");
    assert!(
        ir.contains("@js_math_min_3("),
        "tagged operands coerce in order in one out-of-line call:\n{ir}"
    );
    // The slow block passes the operands in registers: no stack buffer, no
    // `_n` helper for arities 2..=4.
    assert!(!ir.contains("@js_math_min_n("), "{ir}");
    assert!(!ir.contains("alloca [3 x double]"), "{ir}");
    let operands = |n: usize| -> Vec<Expr> {
        (0..n)
            .map(|i| Expr::LocalGet(if i % 2 == 0 { X } else { Y }))
            .collect()
    };
    let ir4 = init_ir(
        "math_minmax_four_any",
        vec![let_any(R, "r", Expr::MathMax(operands(4)))],
    );
    assert!(ir4.contains("@js_math_max_4("), "{ir4}");
    assert!(!ir4.contains("alloca [4 x double]"), "{ir4}");
    let ir5 = init_ir(
        "math_minmax_five_any",
        vec![let_any(R, "r", Expr::MathMax(operands(5)))],
    );
    assert!(
        ir5.contains("@js_math_max_n("),
        "arity >= 5 keeps the buffer form:\n{ir5}"
    );
}

// ---------------------------------------------------------------------------
// module-global update
// ---------------------------------------------------------------------------

#[test]
fn increment_has_a_call_free_double_arm() {
    let ir = init_ir(
        "local_update",
        vec![Stmt::Expr(Expr::Update {
            id: X,
            op: UpdateOp::Increment,
            prefix: false,
        })],
    );
    let fast = block_body(&ir, "update.num.fast.");
    assert!(
        !fast.contains("call "),
        "the double arm must not call:\n{ir}"
    );
    let slow = block_body(&ir, "update.num.slow.");
    assert!(slow.contains("@js_to_numeric("), "{ir}");
    assert!(slow.contains("@js_numeric_step("), "{ir}");
}

#[test]
fn module_global_increment_uses_final_remark_instead_of_root_shading() {
    let mut module = Module::new("global_update.ts");
    module.init.push(let_any(X, "g", Expr::Undefined));
    let bump = function(
        1,
        "bump",
        Vec::new(),
        vec![Stmt::Expr(Expr::Update {
            id: X,
            op: UpdateOp::Increment,
            prefix: true,
        })],
    );
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    module.functions.push(bump);
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let body = function_slice(&ir, "perry_fn_global_update_ts__bump");
    let fast = block_body(body, "update.num.fast.");
    assert!(
        !fast.contains("call "),
        "the double arm must not call:\n{body}"
    );
    assert!(
        body.matches("store double").count() >= 2,
        "both increment arms must update the registered global:\n{body}"
    );
    assert!(
        !body.contains("@PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT")
            && !body.contains("@js_write_barrier_root_nanbox("),
        "compiler-managed roots use FinalRootRemark, not per-store shading:\n{body}"
    );
}

// ---------------------------------------------------------------------------
// typed and specialized public entries
// ---------------------------------------------------------------------------

#[test]
fn typed_public_entries_guard_inline_and_test_plain_doubles_first() {
    let add = function(
        1,
        "add",
        vec![param(10, Type::Number), param(11, Type::Number)],
        vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::LocalGet(10)),
                right: Box::new(Expr::LocalGet(11)),
            }),
            0,
        )],
    );
    let not = function(
        2,
        "not",
        vec![param(20, Type::Boolean)],
        vec![Stmt::Return(
            Some(Expr::Unary {
                op: UnaryOp::Not,
                operand: Box::new(Expr::LocalGet(20)),
            }),
            0,
        )],
    );
    let ir = module_ir("typed_entry.ts", vec![add, not]);
    let add_entry = function_slice(&ir, "perry_fn_typed_entry_ts__add");
    assert!(!add_entry.contains("call i32 @js_typed_"), "{add_entry}");
    assert!(
        add_entry.contains("9221401712017801215"),
        "tier 1 must be the plain-double compare:\n{add_entry}"
    );
    assert!(add_entry.contains("_public.nan"), "{add_entry}");
    assert!(
        !add_entry.contains(crate::nanbox::INT32_TAG_I64) && !add_entry.contains("phi double"),
        "tier 2 admits NaN Numbers and converts nothing:\n{add_entry}"
    );
    assert_eq!(
        add_entry.matches("add$spec_").count() + add_entry.matches("add$typed_").count(),
        1,
        "both tiers share the single clone call site:\n{add_entry}"
    );
    let not_entry = function_slice(&ir, "perry_fn_typed_entry_ts__not");
    assert!(!not_entry.contains("@js_typed_i1_arg"), "{not_entry}");
}

#[test]
fn a_guarded_boolean_parameter_tests_truthiness_by_tag_identity() {
    let pick = function(
        1,
        "pick",
        vec![param(10, Type::Any), param(11, Type::Boolean)],
        vec![
            Stmt::If {
                condition: Expr::LocalGet(11),
                then_branch: vec![Stmt::Return(Some(Expr::LocalGet(10)), 0)],
                else_branch: None,
            },
            Stmt::Return(Some(Expr::Number(0.0)), 0),
        ],
    );
    let ir = module_ir("bool_truthy.ts", vec![pick]);
    let spec = function_slice(&ir, "perry_fn_bool_truthy_ts__pick$spec_b_b");
    assert!(!spec.contains("truthy.tag"), "{spec}");
    assert!(!spec.contains("@js_is_truthy("), "{spec}");
    let generic = function_slice(&ir, "perry_fn_bool_truthy_ts__pick$generic");
    assert!(
        generic.contains("truthy.tag"),
        "the unguarded body keeps the total predicate:\n{generic}"
    );
}

#[test]
fn a_clone_identical_to_its_generic_body_drops_the_entry_guard() {
    // `o.label` on an object-typed parameter: the class-field/IC read needs no
    // parameter proof, so the guarded clone lowers to the generic body.
    let payload = Type::Object(perry_hir::types::ObjectType {
        name: None,
        properties: std::collections::HashMap::from([(
            "label".to_string(),
            perry_hir::types::PropertyInfo {
                ty: Type::Number,
                optional: false,
                readonly: false,
            },
        )]),
        property_order: Some(vec!["label".to_string()]),
        index_signature: None,
    });
    let read = function(
        1,
        "read",
        vec![param(10, payload)],
        vec![Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(10)),
                property: "label".to_string(),
                byte_offset: 0,
            }),
            0,
        )],
    );
    let ir = module_ir("vacuous_guard.ts", vec![read]);
    let entry = function_slice(&ir, "perry_fn_vacuous_guard_ts__read");
    assert!(!entry.contains("@js_param_type_guard("), "{entry}");
    assert!(entry.contains("read$generic("), "{entry}");
}

#[test]
fn empty_literal_builders_start_with_an_ordinary_shape() {
    let ir = init_ir(
        "empty_literal_birth.ts",
        vec![Stmt::Expr(Expr::Object(Vec::new()))],
    );
    assert!(ir.contains("call i64 @js_object_alloc_plain("), "{ir}");
    assert!(!ir.contains("call i64 @js_object_alloc("), "{ir}");
}

/// `{ k: 1, ...x, <key>: <last> }`.
fn spread(key: &str, last: Expr) -> Stmt {
    let parts = vec![
        ObjectPart::Define("k".into(), Expr::Integer(1)),
        ObjectPart::Spread(Expr::LocalGet(X)),
        ObjectPart::Define(key.into(), last),
    ];
    let_any(R, "r", Expr::ObjectSpread { parts })
}

fn spread_ir(key: &str, last: Expr) -> String {
    init_ir("spread_around.ts", vec![spread(key, last)])
}

/// The value after the spread collects: its store owes the barrier. The census
/// reads the functions that follow a line break.
pub(super) fn spread_after_ir() -> String {
    let ir = spread_ir("m", Expr::Array(vec![Expr::LocalGet(Y)], None));
    format!("\n{ir}")
}

/// One copy with the keys around the spread, looked up in the agent's table.
/// The place of the spread owns a constant and no state. Only an ELF
/// executable names the class states of the page heap by their symbol.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_spread_copies_with_the_keys_around_it_and_keeps_no_state() {
    for (target, states) in [
        (
            "x86_64-unknown-linux-gnu",
            "@llvm.threadlocal.address.p0(ptr @PERRY_PHEAP_STATES)",
        ),
        ("x86_64-pc-windows-msvc", "call ptr @js_pheap_states()"),
    ] {
        spread_keeps_no_state(target, states);
    }
}

#[cfg(not(feature = "native-frontend-host"))]
fn spread_keeps_no_state(target: &str, states: &str) {
    let mut module = Module::new("spread_around.ts");
    module.init = vec![
        let_any(X, "x", Expr::Undefined),
        spread("m", Expr::Integer(2)),
    ];
    let mut options = super::class_field_barrier_tests::ir_opts();
    options.target = Some(target.into());
    let ir = compile_module(&module, options).expect("module compiles");
    let ir = String::from_utf8(ir).expect("LLVM IR is UTF-8");
    assert_eq!(
        ir.matches("call i64 @perry_object_spread_copy(").count(),
        1,
        "{ir}"
    );
    let fallback = block_body(&ir, "spread.runtime");
    assert!(fallback.contains("@js_object_spread_keys("), "{fallback}");
    // The result is born in the page heap, as a literal is: the shared state
    // never opens, and a copy that bumps it always ends in the runtime.
    assert!(ir.contains(states), "{target}: {ir}");
    assert!(!ir.contains("p0(ptr @PERRY_INLINE_ARENA_STATE)"), "{ir}");
    assert!(!ir.contains("call ptr @js_inline_arena_state("), "{ir}");
    let foreign = block_body(&ir, "spread.foreign");
    assert!(!foreign.contains("call "), "{foreign}");
    assert!(!ir.contains("call i64 @js_object_alloc_plain("), "{ir}");
    let constant = ir.lines().find(|line| line.contains("_spread = "));
    assert!(
        constant.is_none_or(|line| line.contains(" constant ")),
        "{ir}"
    );
}

/// An image that can be unloaded names no keys by an address of its own.
#[test]
fn a_spread_in_an_unloadable_image_defines_its_keys_by_name() {
    let mut module = Module::new("spread_unloadable.ts");
    module.init = vec![
        let_any(X, "x", Expr::Undefined),
        spread("m", Expr::Integer(2)),
    ];
    for (unloadable, defined) in [(false, 0), (true, 2)] {
        let mut options = super::class_field_barrier_tests::ir_opts();
        options.unloadable_image = unloadable;
        let ir = compile_module(&module, options).expect("module compiles");
        let ir = String::from_utf8(ir).expect("LLVM IR is UTF-8");
        let calls = ir.matches("call double @js_object_literal_define(").count();
        assert_eq!(calls, defined, "{ir}");
        let unnamed = ir.contains("_spread = private constant { ptr, i64 } { ptr null,");
        assert_eq!(unnamed, unloadable, "{ir}");
    }
}

/// A copy takes 65,535 bytes of names, `k`, the terminators and the key after
/// the spread together. A key past that is defined by name.
#[test]
fn a_spread_leaves_a_key_that_its_name_bytes_cannot_hold() {
    for (length, by_name) in [(65_532, false), (65_533, true)] {
        let ir = spread_ir(&"m".repeat(length), Expr::Integer(2));
        let defined = ir.contains("call double @js_object_literal_define(");
        assert_eq!(defined, by_name, "a key of {length} bytes");
    }
}
