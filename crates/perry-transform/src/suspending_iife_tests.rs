//! The builder replays its steps in the enclosing function only when no step
//! can leave the builder, wherever the suspension sits among them.

use super::*;
use perry_hir::Param;

fn is_await(expr: &Expr) -> bool {
    let mut found = matches!(expr, Expr::Await(..));
    perry_hir::walker::walk_expr_children(expr, &mut |child| found = found || is_await(child));
    found
}

fn builder_call(steps: Vec<Stmt>) -> Expr {
    let mut body = steps;
    body.push(Stmt::Return(Some(Expr::LocalGet(1)), 0));
    Expr::Call {
        callee: Box::new(Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 7,
            params: vec![Param {
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: Type::Any,
                default: None,
                decorators: vec![],
                is_rest: false,
                optional: false,
                arguments_object: None,
            }],
            return_type: Type::Any,
            body,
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
        args: vec![Expr::Integer(0)],
        type_args: Vec::new(),
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    }
}

fn guarded(then_branch: Vec<Stmt>) -> Stmt {
    Stmt::If {
        condition: Expr::Bool(true),
        then_branch,
        else_branch: None,
    }
}

fn awaited() -> Stmt {
    Stmt::Expr(Expr::Await(Box::new(Expr::Integer(1)), 0))
}

#[test]
fn a_suspension_inside_a_nested_step_inlines_the_builder() {
    let mut call = builder_call(vec![guarded(vec![awaited()])]);
    assert!(contains(
        match &call {
            Expr::Call { callee, .. } => callee,
            _ => unreachable!(),
        },
        is_await
    ));
    let (mut next_id, mut hoisted) = (100, Vec::new());
    assert!(inline(
        &mut call,
        &mut next_id,
        &mut hoisted,
        is_await,
        |_, _| {}
    ));
    assert!(matches!(call, Expr::LocalGet(1)), "{call:?}");
    assert!(
        matches!(
            hoisted.as_slice(),
            [Stmt::Let { id: 1, .. }, Stmt::If { .. }]
        ),
        "{hoisted:?}"
    );
}

#[test]
fn a_step_that_returns_keeps_the_builder() {
    let returning = guarded(vec![awaited(), Stmt::Return(None, 0)]);
    let mut call = builder_call(vec![returning]);
    let (mut next_id, mut hoisted) = (100, Vec::new());
    assert!(!inline(
        &mut call,
        &mut next_id,
        &mut hoisted,
        is_await,
        |_, _| {}
    ));
    assert!(hoisted.is_empty());
    let mut call = builder_call(vec![awaited(), Stmt::Break]);
    assert!(!inline(
        &mut call,
        &mut next_id,
        &mut hoisted,
        is_await,
        |_, _| {}
    ));
}
