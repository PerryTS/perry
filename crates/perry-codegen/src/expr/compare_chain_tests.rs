use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{CompareOp, Expr, Function, LogicalOp, Module, Param, Stmt};

fn comparison(op: CompareOp, n: f64) -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op,
        left: Box::new(Expr::LocalGet(1)),
        right: Box::new(Expr::Number(n)),
    }
}
fn chain(n: usize) -> Expr {
    (1..n).fold(comparison(CompareOp::Ge, 100.0), |left, i| Expr::Logical {
        byte_offset: 0,
        op: LogicalOp::Or,
        left: Box::new(left),
        right: Box::new(comparison(CompareOp::Ge, 100.0 + i as f64)),
    })
}
fn ir(expr: Expr, extra: Vec<Stmt>) -> String {
    let mut module = Module::new("comparison_graph");
    let mut body = extra;
    body.push(Stmt::Return(Some(expr), 0));
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "predicate".into(),
        type_params: vec![],
        params: vec![Param {
            byte_offset: 0,
            id: 1,
            name: "x".into(),
            ty: Type::Any,
            default: None,
            decorators: vec![],
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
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
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::Undefined],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }));
    let ir = String::from_utf8(
        compile_module(
            &module,
            CompileOptions {
                emit_ir_only: true,
                output_type: "executable".into(),
                disable_constfn_shapes: false,
                unloadable_image: false,
                program_has_worker: false,
                program_has_thread_agents: false,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap();
    let start = ir
        .find("define double @perry_fn_comparison_graph__predicate(")
        .expect(&ir);
    let end = start + ir[start..].find("\n}").unwrap();
    ir[start..end].to_string()
}

/// The comparand of the one emitted plain-number test.
const PLAIN_NUMBER_MAX: &str = "9221401712017801215"; // 0x7FF8_FFFF_FFFF_FFFF

#[test]
fn forty_dynamic_comparisons_classify_once_and_share_the_slow_call() {
    let ir = ir(chain(40), vec![]);
    assert_eq!(ir.matches("call double @js_rel_ge(").count(), 1, "{ir}");
    // One plain-number classification, shared by the graph, and no decode: a
    // Number has one encoding.
    assert_eq!(ir.matches(PLAIN_NUMBER_MAX).count(), 1, "{ir}");
    assert!(!ir.contains("sitofp i32"), "{ir}");
    assert!(!ir.contains(crate::nanbox::INT32_TAG_I64), "{ir}");
    assert!(!ir.contains("lshr i64"), "{ir}");
    assert!(ir.contains("phi i1"), "{ir}");
    assert!(
        !ir.contains("phi double") || ir.matches("phi double").count() <= 2,
        "{ir}"
    );
}

#[test]
fn reassignment_before_the_graph_still_classifies_once() {
    let ir = ir(
        chain(4),
        vec![Stmt::Expr(Expr::LocalSet(
            1,
            Box::new(Expr::String("11".into())),
        ))],
    );
    assert!(ir.contains("cmpgraph."), "{ir}");
    assert_eq!(ir.matches("call double @js_rel_ge(").count(), 1, "{ir}");
    assert_eq!(ir.matches(PLAIN_NUMBER_MAX).count(), 1, "{ir}");
}

#[test]
fn assignment_inside_the_graph_declines_hoisting() {
    let ir = ir(
        Expr::Logical {
            byte_offset: 0,
            op: LogicalOp::Or,
            left: Box::new(comparison(CompareOp::Ge, 100.0)),
            right: Box::new(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Ge,
                left: Box::new(Expr::LocalSet(1, Box::new(Expr::Number(200.0)))),
                right: Box::new(Expr::Number(100.0)),
            }),
        },
        vec![],
    );
    assert!(!ir.contains("cmpgraph."), "{ir}");
}

#[test]
fn test_context_logical_selection_does_not_merge_boxed_operands() {
    let ir = ir(
        Expr::Conditional {
            byte_offset: 0,
            condition: Box::new(Expr::Logical {
                byte_offset: 0,
                op: LogicalOp::And,
                left: Box::new(Expr::LocalGet(1)),
                right: Box::new(Expr::Bool(true)),
            }),
            then_expr: Box::new(Expr::Number(1.0)),
            else_expr: Box::new(Expr::Number(0.0)),
        },
        vec![],
    );
    assert!(ir.contains("test.merge"), "{ir}");
    assert!(!ir.contains("logical.merge"), "{ir}");
}

#[test]
fn strict_number_literal_equalities_need_no_coercion_or_slow_arm() {
    let ir = ir(
        Expr::Logical {
            byte_offset: 0,
            op: LogicalOp::Or,
            left: Box::new(comparison(CompareOp::Eq, 10.0)),
            right: Box::new(comparison(CompareOp::Ne, 12.0)),
        },
        vec![],
    );
    // Non-number tags are NaNs, so the graph classifies nothing.
    assert!(!ir.contains("sitofp i32"), "{ir}");
    assert!(!ir.contains(PLAIN_NUMBER_MAX), "{ir}");
    assert!(!ir.contains("cmpgraph.coerce"), "{ir}");
    assert!(!ir.contains("@js_eq("), "{ir}");
}

#[test]
fn mixed_graph_does_not_classify_a_constructively_numeric_local() {
    let expr = Expr::Logical {
        byte_offset: 0,
        op: LogicalOp::And,
        left: Box::new(comparison(CompareOp::Ge, 100.0)),
        right: Box::new(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(2)),
            right: Box::new(Expr::Number(200.0)),
        }),
    };
    let local = Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 2,
        name: "number".into(),
        ty: Type::Any,
        mutable: true,
        init: Some(Expr::Number(1.25)),
    };
    let good = ir(expr.clone(), vec![local.clone()]);
    assert_eq!(good.matches(PLAIN_NUMBER_MAX).count(), 1, "{good}");
    assert!(!good.contains(crate::nanbox::INT32_TAG_I64), "{good}");
    let dynamic = ir(
        expr,
        vec![
            local,
            Stmt::Expr(Expr::LocalSet(2, Box::new(Expr::String("1".into())))),
        ],
    );
    assert_eq!(dynamic.matches(PLAIN_NUMBER_MAX).count(), 2, "{dynamic}");
    assert!(dynamic.contains("call double @js_rel_lt("), "{dynamic}");
}
