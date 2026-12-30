//! The record's unsigned proof uses the ordinary array read backend.
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, Param, Stmt};

fn runtime(method: &str, args: Vec<Expr>) -> Expr {
    Expr::NativeMethodCall {
        byte_offset: 0,
        module: "__perry_runtime".into(),
        class_name: None,
        object: None,
        method: method.into(),
        args,
    }
}
fn ir(expr: Expr) -> String {
    ir_body(vec![Stmt::Return(Some(expr), 0)])
}
fn ir_body(body: Vec<Stmt>) -> String {
    let mut m = Module::new("array_record_unsigned");
    m.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "read".into(),
        type_params: vec![],
        params: vec![
            Param {
                byte_offset: 0,
                id: 1,
                name: "array".into(),
                ty: Type::Array(Box::new(Type::Any)),
                default: None,
                decorators: vec![],
                is_rest: false,
                optional: false,
                arguments_object: None,
            },
            Param {
                byte_offset: 0,
                id: 2,
                name: "cursor".into(),
                ty: Type::Number,
                default: None,
                decorators: vec![],
                is_rest: false,
                optional: false,
                arguments_object: None,
            },
        ],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    String::from_utf8(
        compile_module(
            &m,
            CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn array_record_unsigned_index_preserves_number_on_cold_read() {
    let ll = ir(Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(runtime("arrayRecordIndex", vec![Expr::LocalGet(2)])),
    });
    let conversion = ll
        .lines()
        .find(|line| line.contains("fptoui double"))
        .expect("unsigned u32 read proof");
    let original = conversion
        .split("fptoui double ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap();
    let fallback = ll
        .lines()
        .find(|line| line.contains("call double @perry_array_read_cold_shared"))
        .expect("ordinary boxed fallback");
    assert!(
        fallback.contains(&format!("double {original},")),
        "the fallback must receive the original positive JS index above 2^31: {fallback}"
    );
    assert!(
        ll.contains("array_record_index.guard.range") && ll.contains("array_record_index.fast"),
        "the existing guarded array read must consume the proof"
    );
    #[cfg(feature = "llvm-inprocess")]
    crate::testing::verify_ir(&ll, "array_record_unsigned").unwrap();
}

#[test]
fn array_record_rest_appends_with_internal_data_property_operation() {
    let ll = ir(runtime(
        "iteratorRestAppend",
        vec![Expr::LocalGet(1), Expr::LocalGet(2)],
    ));
    assert!(
        ll.lines()
            .any(|line| line.contains("call i64 @js_array_push_f64("))
    );
    assert!(
        !ll.lines().any(|line| line.contains("call")
            && (line.contains("@js_array_push_dispatch")
                || line.contains("@js_array_method_push"))),
        "rest must not call the user-visible push method"
    );
    #[cfg(feature = "llvm-inprocess")]
    crate::testing::verify_ir(&ll, "array_record_rest").unwrap();
}

/// The bodies that step the private cursor (`fadd double`). The module's
/// public entry (`spec_public`) also converts an *incoming* int32-tagged
/// argument with `sitofp i32`; that is the caller's value, not a slot of the
/// cursor, so the signed-narrowing check looks only at the stepping bodies.
fn cursor_bodies(ll: &str) -> Vec<&str> {
    ll.split("\ndefine ")
        .filter(|f| f.contains("fadd double"))
        .collect()
}

#[test]
fn array_record_cursor_increment_keeps_full_unsigned_range() {
    let ll = ir_body(vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "__idx_3".into(),
            ty: Type::Number,
            mutable: true,
            init: Some(runtime("arrayRecordIndex", vec![Expr::Integer(0)])),
        },
        Stmt::Expr(Expr::Update {
            id: 3,
            op: perry_hir::UpdateOp::Increment,
            prefix: false,
        }),
        Stmt::Return(
            Some(Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(runtime("arrayRecordIndex", vec![Expr::LocalGet(3)])),
            }),
            0,
        ),
    ]);
    assert!(
        ll.lines().any(|line| line.contains("fadd double")),
        "the private cursor must retain values across the signed 2^31 boundary"
    );
    let bodies = cursor_bodies(&ll);
    assert!(!bodies.is_empty(), "no body steps the cursor:\n{ll}");
    assert!(
        !bodies
            .iter()
            .any(|f| f.lines().any(|line| line.contains("sitofp i32"))),
        "no signed shadow slot may narrow the cursor"
    );
}

#[test]
fn array_record_length_uses_the_existing_indexed_property_read() {
    let ll = ir(runtime("arrayRecordLength", vec![Expr::LocalGet(1)]));
    let indexed = ir(Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(1)),
        property: "length".into(),
        byte_offset: 0,
    });
    assert_eq!(
        ll, indexed,
        "the record must use precisely the indexed length lowering"
    );
    assert!(
        ll.lines().any(|line| line.contains("uitofp i32")),
        "array length is unsigned across 2^31"
    );
    assert!(
        !ll.lines()
            .any(|line| line.contains("call double @js_native_call_method")
                || line.contains("invoke double @js_native_call_method"))
    );
    #[cfg(feature = "llvm-inprocess")]
    crate::testing::verify_ir(&ll, "array_record_length").unwrap();
}

#[test]
fn array_record_length_comparison_is_native_numeric() {
    let ll = ir(Expr::Compare {
        byte_offset: 0,
        op: perry_hir::CompareOp::Lt,
        left: Box::new(runtime("arrayRecordIndex", vec![Expr::Integer(0)])),
        right: Box::new(runtime("arrayRecordLength", vec![Expr::LocalGet(1)])),
    });
    assert!(ll.lines().any(|line| line.contains("fcmp olt double")));
    assert!(
        !ll.lines()
            .any(|line| (line.contains("call ") || line.contains("invoke "))
                && line.contains("@js_rel_lt")),
        "no dynamic relational fallback"
    );
    assert!(
        !ll.lines()
            .any(|line| line.contains("call") && line.contains("@js_number_coerce")),
        "a record length is already a Number"
    );
}

#[test]
fn array_record_boolean_condition_stays_boolean_through_control_flow() {
    let ll = ir_body(vec![Stmt::If {
        condition: Expr::Sequence(vec![Expr::Conditional {
            byte_offset: 0,
            condition: Box::new(runtime("arrayRecordNeedsIterator", vec![Expr::LocalGet(1)])),
            then_expr: Box::new(Expr::Bool(true)),
            else_expr: Box::new(Expr::Bool(false)),
        }]),
        then_branch: vec![Stmt::Return(Some(Expr::Integer(1)), 0)],
        else_branch: Some(vec![Stmt::Return(Some(Expr::Integer(0)), 0)]),
    }]);
    assert!(
        !ll.lines()
            .any(|line| line.contains("call") && line.contains("@js_is_truthy")),
        "record control flow is already a Boolean"
    );
}

#[test]
fn array_record_local_flow_preserves_numeric_cursor_and_boolean_entry() {
    let ll = ir_body(vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "__idx_3".into(),
            ty: Type::Number,
            mutable: true,
            init: Some(runtime("arrayRecordIndex", vec![Expr::Integer(0)])),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 4,
            name: "record_mode".into(),
            ty: Type::Boolean,
            mutable: false,
            init: Some(runtime("arrayRecordNeedsIterator", vec![Expr::LocalGet(1)])),
        },
        Stmt::For {
            init: None,
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: perry_hir::CompareOp::Lt,
                left: Box::new(Expr::LocalGet(3)),
                right: Box::new(runtime("arrayRecordLength", vec![Expr::LocalGet(1)])),
            }),
            update: Some(Expr::Update {
                id: 3,
                op: perry_hir::UpdateOp::Increment,
                prefix: false,
            }),
            body: vec![Stmt::If {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: perry_hir::CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(4)),
                    right: Box::new(Expr::Bool(true)),
                },
                then_branch: vec![Stmt::Return(Some(Expr::LocalGet(3)), 0)],
                else_branch: None,
            }],
        },
        Stmt::Return(Some(Expr::LocalGet(3)), 0),
    ]);
    for callee in [
        "js_numeric_step",
        "js_to_numeric",
        "js_rel_lt",
        "js_is_truthy",
    ] {
        assert!(
            !ll.lines()
                .any(|line| (line.contains("call ") || line.contains("invoke "))
                    && line.contains(&format!("@{callee}("))),
            "the record primitive contract must survive locals: {callee}"
        );
    }
    assert!(ll.lines().any(|line| line.contains("fadd double")));
    let bodies = cursor_bodies(&ll);
    assert!(!bodies.is_empty(), "no body steps the cursor:\n{ll}");
    assert!(
        !bodies
            .iter()
            .any(|f| f.lines().any(|line| line.contains("sitofp i32"))),
        "the cursor must retain the full u32 range"
    );
}

#[test]
fn array_record_index_retains_boxed_cold_forwarding_custody() {
    let ll = ir(Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(runtime("arrayRecordIndex", vec![Expr::LocalGet(2)])),
    });
    assert!(ll.contains("array_record_index.guard.deref") && ll.contains("33023"));
    assert!(ll.contains("call double @perry_array_read_cold_shared"));
    assert!(
        !ll.contains("guard.follow") && !ll.contains("guard.repair"),
        "forwarding remains in the shared generic runtime, with no duplicated site repair"
    );
    #[cfg(feature = "llvm-inprocess")]
    crate::testing::verify_ir(&ll, "array_record_source_cold").unwrap();
}

#[test]
fn ordinary_index_read_preserves_its_existing_forwarding_custody() {
    let ll = ir(Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(Expr::LocalGet(2)),
    });
    assert!(
        ll.contains("33023") && ll.contains("call double @perry_array_read_cold_shared("),
        "ordinary read rejects forwarding into its shared fallback"
    );
    assert!(
        !ll.contains("guard.repair"),
        "only the private record source needs eager repair"
    );
    #[cfg(feature = "llvm-inprocess")]
    crate::testing::verify_ir(&ll, "ordinary_index_forwarding_custody").unwrap();
}

#[test]
fn completion_flags_preserve_truthiness_without_boolean_constructor_evidence() {
    for (done, constructed) in [
        (Expr::Bool(true), true),
        (
            Expr::Compare {
                byte_offset: 0,
                op: perry_hir::CompareOp::Eq,
                left: Box::new(Expr::LocalGet(1)),
                right: Box::new(Expr::Bool(true)),
            },
            true,
        ),
        (Expr::LocalGet(1), false),
    ] {
        let ll = ir(runtime(
            "arrayRecordFinish",
            vec![
                Expr::Bool(false),
                Expr::LocalGet(1),
                Expr::Number(0.0),
                Expr::Undefined,
                done,
                Expr::Undefined,
                Expr::Bool(false),
            ],
        ));
        assert!(ll.contains("call double @js_array_record_finish("));
        assert_eq!(
            ll.contains("call i32 @js_is_truthy("),
            !constructed,
            "a declaration must not replace IteratorClose's ToBoolean contract: {ll}"
        );
        #[cfg(feature = "llvm-inprocess")]
        crate::testing::verify_ir(&ll, "record_completion_flags").unwrap();
    }
}

#[test]
fn constructed_done_predicate_keeps_normal_completion_outlined() {
    let done = Expr::Compare {
        byte_offset: 0,
        op: perry_hir::CompareOp::Eq,
        left: Box::new(Expr::LocalGet(2)),
        right: Box::new(Expr::Bool(true)),
    };
    let ll = ir(Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(Expr::Compare {
            byte_offset: 0,
            op: perry_hir::CompareOp::Eq,
            left: Box::new(Expr::LocalGet(2)),
            right: Box::new(Expr::Bool(true)),
        }),
        then_expr: Box::new(runtime(
            "iteratorCloseIfNotDone",
            vec![Expr::LocalGet(1), done.clone()],
        )),
        else_expr: Box::new(runtime(
            "arrayRecordClose",
            vec![
                Expr::LocalGet(1),
                Expr::Number(0.0),
                done,
                Expr::Undefined,
                Expr::Bool(false),
            ],
        )),
    });
    // Numeric parameters also emit a specialized ABI; check each actual
    // consumer body rather than conflating the two generated functions.
    let bodies = ll
        .split("\ndefine ")
        .filter(|body| body.starts_with("internal double @perry_fn_array_record_unsigned__read$"))
        .collect::<Vec<_>>();
    assert!(!bodies.is_empty(), "{ll}");
    for body in bodies {
        assert_eq!(
            body.matches("call double @js_array_record_finish(").count(),
            1,
            "{ll}"
        );
        assert!(!body.contains("call i32 @js_is_truthy("), "{body}");
        assert!(
            !body.contains("call double @js_array_record_close("),
            "{body}"
        );
    }
    #[cfg(feature = "llvm-inprocess")]
    crate::testing::verify_ir(&ll, "constructed_done_completion").unwrap();
}

#[test]
fn ordinary_indexed_length_keeps_main_hot_guard() {
    crate::temp_root_coverage::under_both_lowerings(|_mode| {
        let ll = ir(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(1)),
            property: "length".into(),
            byte_offset: 0,
        });
        assert!(
            ll.contains("load i16") && ll.contains("33023"),
            "one live Array header word is the shape check: {ll}"
        );
        assert!(ll.contains("icmp ult i64") && ll.contains("281474974613504"));
        assert!(ll.contains("call double @js_value_length_property_f64("));
        assert!(
            !ll.contains("call double @perry_length_cold_") && !ll.contains("plen.typed_array"),
            "Array misses must use the shared generic property helper: {ll}"
        );
        #[cfg(feature = "llvm-inprocess")]
        crate::testing::verify_ir(&ll, "ordinary_length_hot").unwrap();
    });
}

fn stack_record_ir(fused: bool) -> String {
    stack_record_ir_from(fused, false)
}

/// `param_source`: the loop's source is the function's parameter (a region
/// whose parent declared the source) instead of a `Let` of the same list.
fn stack_record_ir_from(fused: bool, param_source: bool) -> String {
    ir_body(stack_record_body(fused, param_source))
}

fn stack_record_body(fused: bool, param_source: bool) -> Vec<Stmt> {
    let src = if param_source { 1 } else { 3 };
    let mode = || Expr::Compare {
        byte_offset: 0,
        op: perry_hir::CompareOp::Eq,
        left: Box::new(Expr::LocalGet(4)),
        right: Box::new(Expr::Bool(true)),
    };
    let local = |id, ty, init| Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("record_{id}"),
        ty,
        mutable: true,
        init: Some(init),
    };
    let mut body = vec![
        local(3, Type::Any, Expr::LocalGet(1)),
        local(
            4,
            Type::Boolean,
            runtime(
                "arrayRecordNeedsIterator",
                vec![Expr::LocalSet(src, Box::new(Expr::LocalGet(src)))],
            ),
        ),
        local(
            5,
            Type::Number,
            runtime("arrayRecordIndex", vec![Expr::Integer(0)]),
        ),
        local(
            6,
            Type::Any,
            runtime(
                "arrayRecordPayload",
                vec![
                    Expr::LocalGet(src),
                    Expr::LocalSet(
                        6,
                        Box::new(Expr::Conditional {
                            byte_offset: 0,
                            condition: Box::new(mode()),
                            then_expr: Box::new(Expr::GetIterator(Box::new(Expr::LocalGet(src)))),
                            else_expr: Box::new(Expr::LocalGet(src)),
                        }),
                    ),
                    Expr::LocalSet(src, Box::new(Expr::Undefined)),
                ],
            ),
        ),
        local(
            7,
            Type::Any,
            runtime("iteratorNextMethod", vec![Expr::LocalGet(6)]),
        ),
        local(8, Type::Any, Expr::Undefined),
        local(9, Type::Number, Expr::Number(2.0)),
        Stmt::For {
            init: if fused {
                Some(Box::new(local(
                    5,
                    Type::Number,
                    runtime("arrayRecordIndex", vec![Expr::Integer(0)]),
                )))
            } else {
                None
            },
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: perry_hir::CompareOp::Lt,
                left: Box::new(Expr::LocalGet(5)),
                right: Box::new(runtime(
                    "arrayRecordForBound",
                    vec![
                        mode(),
                        runtime("arrayRecordLength", vec![Expr::LocalGet(6)]),
                        Expr::LocalGet(5),
                        runtime(
                            "iteratorStep",
                            vec![
                                Expr::LocalGet(6),
                                Expr::LocalGet(7),
                                Expr::LocalSet(8, Box::new(Expr::Undefined)),
                                Expr::Bool(true),
                            ],
                        ),
                        Expr::LocalSet(9, Box::new(Expr::Number(2.0))),
                    ],
                )),
            }),
            update: Some(if fused {
                runtime(
                    "arrayRecordForUpdate",
                    vec![
                        mode(),
                        Expr::Update {
                            id: 5,
                            op: perry_hir::UpdateOp::Increment,
                            prefix: false,
                        },
                    ],
                )
            } else {
                Expr::Update {
                    id: 5,
                    op: perry_hir::UpdateOp::Increment,
                    prefix: false,
                }
            }),
            body: vec![
                Stmt::Expr(Expr::LocalSet(
                    8,
                    Box::new(runtime(
                        "arrayRecordForValue",
                        vec![
                            mode(),
                            Expr::LocalGet(8),
                            Expr::IndexGet {
                                element_offset: 0,
                                byte_offset: 0,
                                byte_end: 0,
                                object: Box::new(Expr::LocalGet(6)),
                                index: Box::new(runtime(
                                    "arrayRecordIndex",
                                    vec![Expr::LocalGet(5)],
                                )),
                            },
                        ],
                    )),
                )),
                Stmt::Expr(Expr::LocalSet(9, Box::new(Expr::Number(1.0)))),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 10,
                    name: "element".into(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::LocalGet(8)),
                },
                Stmt::If {
                    condition: Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(10)),
                        property: "record_body_enabled".into(),
                        byte_offset: 0,
                    },
                    then_branch: vec![Stmt::Expr(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            object: Box::new(Expr::LocalGet(10)),
                            property: "record_body_member".into(),
                            byte_offset: 0,
                        }),
                        args: vec![],
                        type_args: vec![],
                        byte_offset: 0,
                        callee_text: None,
                    })],
                    else_branch: None,
                },
            ],
        },
        Stmt::Expr(runtime(
            "arrayRecordFinish",
            vec![
                Expr::LocalGet(4),
                Expr::LocalGet(6),
                Expr::LocalGet(5),
                Expr::LocalGet(6),
                Expr::Bool(true),
                Expr::Undefined,
                Expr::Bool(false),
            ],
        )),
        // The plan's exit release: payload, captured next and output.
        Stmt::Expr(Expr::LocalSet(6, Box::new(Expr::Undefined))),
        Stmt::Expr(Expr::LocalSet(7, Box::new(Expr::Undefined))),
        Stmt::Expr(Expr::LocalSet(8, Box::new(Expr::Undefined))),
        Stmt::Return(Some(Expr::LocalGet(5)), 0),
    ];
    if param_source {
        body.remove(0);
    }
    body
}

#[test]
fn array_stack_record_declines_a_source_it_does_not_declare() {
    // A region's parameter is bound by the call, never by `bind_field`: the
    // record's payload word would be read before anything published it
    // (`for (const [n, f] of mk())` cut from `mk()` by the splitter threw
    // "value is not iterable"). The loop takes the generic entry instead.
    for fused in [false, true] {
        let ll = stack_record_ir_from(fused, true);
        assert!(
            !ll.contains("call i32 @js_array_record_stack_enter("),
            "fused={fused}: {ll}"
        );
        assert!(
            ll.contains("call i32 @js_array_record_enter("),
            "fused={fused}: {ll}"
        );
        crate::testing::verify_ir(&ll, "array_record_param_source").unwrap();
    }
    assert!(stack_record_ir_from(true, false).contains("call i32 @js_array_record_stack_enter("));
}

#[test]
fn array_stack_record_fuses_only_the_generated_next_value() {
    let ll = stack_record_ir(true);
    // The protocol arm keeps the fused step: length and Get share one cold
    // boundary. #13645: the array arm is its own counted loop (it may carry
    // the counted-loop tiers' guards, exactly as `a[i]` does); its Get still
    // completes through the record's cold dispatcher.
    assert!(ll.contains("record.next.cold") && ll.contains("i32 6"));
    let guards: Vec<_> = ll
        .split("\nrecord.next.guard.")
        .skip(1)
        .map(|block| block.split("\n\n").next().unwrap())
        .collect();
    assert!(!guards.is_empty(), "exercise the fused helper: {ll}");
    for guard in guards {
        assert!(
            guard.contains(", 64") && guard.contains("@PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED"),
            "fused hole canonicalization needs both prototype proofs: {guard}"
        );
    }
    assert!(
        ll.contains("record.indexed.") && ll.contains("record.protocol."),
        "{ll}"
    );
    assert!(ll.contains("record.read.cold"), "the array arm's Get: {ll}");
    assert!(
        !ll.contains("call double @perry_length_cold_"),
        "one live bounds check"
    );
    let calls = ll
        .lines()
        .filter(|l| l.contains("call") && l.contains("@js_array_record_stack_dispatch"))
        .count();
    let consumers = ll
        .split("\ndefine ")
        .filter(|f| {
            f.starts_with("internal double @perry_fn")
                && f.lines().next().unwrap().contains("__read$")
        })
        .count();
    assert_eq!(
        calls,
        consumers * 4,
        "next, a collection's slow step, the array arm's Get and finish share the record ABI; entry already captured the method"
    );
    crate::testing::verify_ir(&ll, "fused_array_stack_record").unwrap();
}

#[test]
fn array_stack_record_uses_one_range_and_one_cold_dispatch() {
    let ll = stack_record_ir(false);
    for field in ll
        .lines()
        .filter(|l| l.contains("getelementptr double, ptr ") && l.ends_with("i64 1"))
    {
        let slot = field.trim().split(" = ").next().unwrap();
        assert!(!ll.lines().any(|l| l.contains("store volatile double") && l.ends_with(&format!("ptr {slot}"))),
            "the shared dispatcher owns next release; a proven loop has no next spill");
    }
    assert!(
        ll.contains("alloca [6 x i64]"),
        "one whole native GC home owns the record"
    );
    let calls = ll
        .lines()
        .filter(|l| l.contains("call") && l.contains("@js_array_record_stack_dispatch"))
        .count();
    let consumers = ll
        .split("\ndefine ")
        .filter(|f| {
            f.starts_with("internal double @perry_fn")
                && f.lines().next().unwrap().contains("__read$")
        })
        .count();
    assert_eq!(
        calls,
        consumers * 3,
        "step, residual read and finish use the same ABI in each specialization; entry owns capture"
    );
    assert!(
        ll.contains("record.read.cold") && ll.contains("i32 5"),
        "the residual array read shares the record dispatcher"
    );
    assert!(
        !ll.lines()
            .any(|l| l.starts_with("define ") && l.contains("@perry_length_cold_")),
        "length cold semantics use the existing shared runtime helper"
    );
    assert!(
        ll.contains("call double @js_value_length_property_f64("),
        "each record length miss must retain exact property semantics"
    );
    assert!(
        !ll.contains("arrlike.u8.brand"),
        "record reads must not carry the generic array-like dispatch"
    );
    for callee in [
        "js_get_iterator",
        "js_iterator_next_method",
        "js_iterator_step",
        "js_array_record_finish",
    ] {
        assert!(
            !ll.lines()
                .any(|l| l.contains("call") && l.contains(&format!("@{callee}("))),
            "the inline consumer must not duplicate cold protocol: {callee}"
        );
    }
    assert!(
        ll.contains("load volatile double") && ll.contains("store volatile double"),
        "a safepoint cannot cache a record field across a collection"
    );
    crate::testing::verify_ir(&ll, "array_stack_record").unwrap();
}

#[test]
fn array_stack_record_reads_use_live_own_prefix_and_raw_hole_fallback() {
    let ll = stack_record_ir(false);
    let mut hits = 0;
    let mut raw_hole_tests = 0;
    for block in ll.split("\nrecord.read.").skip(1) {
        let block = block.split("\n\n").next().unwrap();
        if block.starts_with("prefix.hit.") {
            hits += 1;
            assert!(
                block.contains("load double"),
                "own slot must load directly: {block}"
            );
            assert!(
                !block.contains("icmp") && !block.contains("select"),
                "P already proves bounds, absence of descriptors and holes: {block}"
            );
        }
        if block.starts_with("hole.") {
            assert!(
                block.contains(", 64"),
                "absence needs the receiver's custom-prototype bit: {block}"
            );
            assert!(
                block.contains("@PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED"),
                "absence needs the global protector: {block}"
            );
        }
        if block.starts_with("load.") {
            raw_hole_tests += 1;
            assert!(
                block.contains(crate::nanbox::TAG_HOLE_I64),
                "test the raw hole: {block}"
            );
            assert!(
                !block.contains("select"),
                "never canonicalize a hole before its cold edge: {block}"
            );
            assert!(
                block.contains("record.read.hole."),
                "a hole must check prototype absence: {block}"
            );
        }
        assert!(
            block.starts_with("hole.")
                || !block.contains("@PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED"),
            "only holes depend on prototype invalidation: {block}"
        );
    }
    assert!(
        hits > 0 && raw_hole_tests == hits,
        "exercise prefix and residual read: {ll}"
    );
    crate::testing::verify_ir(&ll, "array_record_own_prefix").unwrap();
}

#[test]
fn array_stack_record_entry_publishes_its_sole_source_home() {
    let ll = stack_record_ir(true);
    let mut consumers = 0;
    for function in ll.split("\ndefine ").filter(|f| {
        f.starts_with("internal double @perry_fn") && f.lines().next().unwrap().contains("__read$")
    }) {
        consumers += 1;
        let record = function
            .lines()
            .find(|l| l.contains("alloca [6 x i64]"))
            .expect("entry must own a six-word native root range")
            .trim()
            .split(" = ")
            .next()
            .unwrap();
        let zero = format!("getelementptr double, ptr {record}, i64 0");
        assert!(
            function.lines().any(|l| l.contains(&zero)),
            "payload must be field zero of the same published range"
        );
        let entry = function
            .lines()
            .find(|l| l.contains("call i32 @js_array_record_stack_enter("))
            .unwrap();
        // The record and the program's iteration facts (object model step 7);
        // no per-site memo word.
        assert!(
            entry.contains(&format!("(ptr {record}, i32 ")) && entry.ends_with("i32 0)"),
            "entry must publish into the whole record range, without a scratch source or output home"
        );
    }
    assert!(consumers > 0);
}

#[test]
fn array_stack_record_exit_releases_its_payload_home() {
    // The record range is a root at every safepoint of the function. A
    // proven array completes without the dispatcher, so only the exit
    // release ends the loop's custody of its source.
    let absent = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    for fused in [false, true] {
        let ll = stack_record_ir(fused);
        let mut consumers = 0;
        for function in ll.split("\ndefine ").filter(|f| {
            f.starts_with("internal double @perry_fn")
                && f.lines().next().unwrap().contains("__read$")
        }) {
            consumers += 1;
            let field_zero: Vec<_> = function
                .lines()
                .filter(|l| l.contains("getelementptr double, ptr ") && l.ends_with("i64 0"))
                .map(|l| l.trim().split(" = ").next().unwrap().to_string())
                .collect();
            let finish = function.find("i32 2)").expect("the finish dispatch");
            let after = &function[finish..];
            assert!(
                after.lines().any(|l| {
                    let l = l.trim();
                    l.starts_with(&format!("store volatile double {absent}, ptr "))
                        && field_zero.iter().any(|f| l.ends_with(&format!("ptr {f}")))
                }),
                "exit must clear the payload home (fused={fused}): {function}"
            );
        }
        assert!(consumers > 0);
    }
}

fn absent_store(home: &str) -> String {
    let absent = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    format!("store volatile double {absent}, ptr {home}")
}

/// The home a call's source crosses in is read once after the call and then
/// emptied, in the same block, before anything else can leave the loop.
fn assert_home_is_emptied(function: &str, call: &str, home: &str) {
    let after = &function[function.find(call).expect("the entry call")..];
    let block = after.split("\n\n").next().unwrap();
    let read = block.find(&format!("load volatile double, ptr {home}\n"));
    let clear = block.find(&absent_store(home));
    assert!(
        read.is_some() && clear.is_some() && read < clear,
        "{home} must be read and emptied behind {call}: {function}"
    );
}

#[test]
fn a_walked_source_crosses_its_entry_call_in_a_home_that_is_emptied() {
    let ll = ir_body(vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "source".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::LocalGet(1)),
        },
        Stmt::Expr(runtime("arrayRecordNeedsIterator", vec![Expr::LocalGet(2)])),
        Stmt::Return(Some(Expr::LocalGet(2)), 0),
    ]);
    let call = "call i32 @js_array_record_needs_iterator(double ";
    let at = ll.find(call).expect("the entry call");
    let value = ll[at + call.len()..].split(')').next().unwrap();
    let published = format!("store volatile double {value}, ptr ");
    let home_at = ll[..at].rfind(&published).expect("the source's home") + published.len();
    let home = ll[home_at..].lines().next().unwrap().to_string();
    assert_home_is_emptied(&ll, call, &home);
}

#[test]
fn a_resolved_source_leaves_the_output_home_of_its_entry_call() {
    let entry = |args| {
        ir_body(vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "source".into(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::LocalGet(1)),
            },
            Stmt::Expr(runtime("arrayRecordNeedsIterator", args)),
            Stmt::Return(Some(Expr::LocalGet(2)), 0),
        ])
    };
    let rebound = Expr::LocalSet(2, Box::new(Expr::LocalGet(2)));
    for (ll, call) in [
        (entry(vec![rebound]), "@js_array_record_enter("),
        (
            entry(vec![Expr::LocalGet(2), Expr::Bool(true)]),
            "@js_array_record_enter_counted(",
        ),
    ] {
        let line = ll
            .lines()
            .find(|l| l.contains("call i32") && l.contains(call))
            .expect(call);
        let home = line.split(", ptr ").nth(1).unwrap();
        let home = home.split(',').next().unwrap();
        assert_home_is_emptied(&ll, line, home);
    }
}

#[test]
fn a_catch_empties_the_payload_homes_its_body_entered() {
    let homes = |wrap: bool| {
        let mut body = stack_record_body(true, false);
        body.pop();
        if wrap {
            body = vec![Stmt::Try {
                body,
                catch: Some(perry_hir::CatchClause {
                    param: Some((20, "e".into())),
                    body: vec![],
                }),
                finally: None,
                forof_completion: None,
                byte_offset: 0,
            }];
        }
        body.push(Stmt::Return(Some(Expr::Undefined), 0));
        let ll = ir_body(body);
        let functions = ll.split("\ndefine ").skip(1);
        functions
            .filter(|function| function.contains(" @js_array_record_stack_enter("))
            .map(|function| {
                let home = |line: &str| line.rsplit(", ptr ").next().unwrap().trim().to_string();
                // The source is written to the home right before the entry call.
                let mut entered = std::collections::BTreeSet::new();
                for (at, _) in function.match_indices(" @js_array_record_stack_enter(") {
                    let store = function[..at]
                        .lines()
                        .rfind(|l| l.trim().starts_with("store volatile double "));
                    entered.insert(home(store.expect("the store of the source")));
                }
                // This record has no handler of its own: the only one is the
                // wrapping `try`'s.
                let cleared = function.find("@js_catch_enter()").map(|at| {
                    let start = function[..at].rfind("\n\n").unwrap();
                    function[start..at]
                        .lines()
                        .filter(|l| l.trim().starts_with(absent_store("").trim()))
                        .map(home)
                        .collect::<std::collections::BTreeSet<_>>()
                });
                (entered, cleared, function.to_string())
            })
            .collect::<Vec<_>>()
    };
    for wrap in [false, true] {
        let functions = homes(wrap);
        assert!(!functions.is_empty());
        for (entered, cleared, function) in functions {
            assert!(!entered.is_empty(), "{function}");
            // Without the `try` there is no handler that could clear a home.
            assert_eq!(
                cleared,
                wrap.then_some(entered),
                "a throw skips the record's own release:\n{function}"
            );
        }
    }
}

#[test]
fn array_stack_entry_owns_acquisition_without_a_second_dispatch() {
    let ll = stack_record_ir(true);
    assert!(
        ll.contains("call i32 @js_array_record_stack_enter("),
        "{ll}"
    );
    assert!(
        !ll.contains("record.capture:"),
        "payload must consume entry acquisition"
    );
    assert!(
        !ll.lines().any(
            |l| l.contains("call double @js_array_record_stack_dispatch(") && l.ends_with("i32 0)")
        ),
        "GetIterator must not run a second time"
    );
}

// #13645: with no `return` on the array iterator chain proven, the array
// arm of IteratorClose is emitted as nothing; unproven, the runtime calls
// stay. Each assertion is paired with the unproven control.
fn ir_proven(proven: bool, expr: Expr) -> String {
    use crate::codegen::{ElisionFacts, ProgramFactsView};
    let mut m = Module::new("array_record_unsigned");
    m.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "read".into(),
        type_params: vec![],
        params: vec![Param {
            byte_offset: 0,
            id: 1,
            name: "array".into(),
            ty: Type::Array(Box::new(Type::Any)),
            default: None,
            decorators: vec![],
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(expr), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let elision = ElisionFacts {
        array_iterator_close_unwritten: proven.into(),
        ..Default::default()
    };
    String::from_utf8(
        compile_module(
            &m,
            CompileOptions {
                emit_ir_only: true,
                program_facts: ProgramFactsView {
                    elision: std::sync::Arc::new(elision),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn proven_array_iterator_close_emits_no_close_call() {
    let close = || {
        runtime(
            "arrayRecordClose",
            vec![
                Expr::LocalGet(1),
                Expr::Number(0.0),
                Expr::Bool(false),
                Expr::Undefined,
                Expr::Bool(false),
            ],
        )
    };
    let absent = || runtime("arrayRecordCloseAbsent", vec![]);
    for expr in [close, absent] {
        let unproven = ir_proven(false, expr());
        let proven = ir_proven(true, expr());
        assert!(
            unproven.contains("call double @js_array_record_close(")
                || unproven.contains("call i32 @js_array_record_close_absent("),
            "control keeps the runtime call: {unproven}"
        );
        assert!(
            !proven.contains("call double @js_array_record_close(")
                && !proven.contains("call i32 @js_array_record_close_absent("),
            "{proven}"
        );
    }
}

#[test]
fn proven_array_iterator_close_calls_the_runtime_only_for_the_protocol_arm() {
    let finish = || {
        runtime(
            "arrayRecordFinish",
            vec![
                Expr::Bool(false),
                Expr::LocalGet(1),
                Expr::Number(0.0),
                Expr::Undefined,
                Expr::Bool(true),
                Expr::Undefined,
                Expr::Bool(false),
            ],
        )
    };
    let unproven = ir_proven(false, finish());
    let proven = ir_proven(true, finish());
    assert!(!unproven.contains("arec.close"), "{unproven}");
    assert!(
        proven.contains("arec.close") && proven.contains("arec.closed"),
        "{proven}"
    );
    assert_eq!(
        proven
            .matches("call double @js_array_record_finish(")
            .count(),
        1,
        "{proven}"
    );
}
