//! `returns_int_stmts` sees every return of the function, at any statement
//! depth (#16811).

use super::clamp_detect::returns_int_stmts;
use perry_hir::{CatchClause, Expr, Stmt, SwitchCase};

fn ret(e: Expr) -> Stmt {
    Stmt::Return(Some(e), 0)
}

fn guarded(s: Stmt) -> Stmt {
    Stmt::If {
        condition: Expr::Bool(true),
        then_branch: vec![s],
        else_branch: None,
    }
}

/// The nested statement, then `return 1;`.
fn with_last_whole(nested: Stmt) -> Vec<Stmt> {
    vec![nested, ret(Expr::Integer(1))]
}

fn containers(inner: Stmt) -> Vec<(&'static str, Stmt)> {
    vec![
        (
            "for",
            Stmt::For {
                init: None,
                condition: None,
                update: None,
                body: vec![guarded(inner.clone())],
            },
        ),
        (
            "while",
            Stmt::While {
                condition: Expr::Bool(true),
                body: vec![guarded(inner.clone())],
            },
        ),
        (
            "do-while",
            Stmt::DoWhile {
                body: vec![guarded(inner.clone())],
                condition: Expr::Bool(false),
            },
        ),
        (
            "nested loops",
            Stmt::While {
                condition: Expr::Bool(true),
                body: vec![Stmt::For {
                    init: None,
                    condition: None,
                    update: None,
                    body: vec![guarded(inner.clone())],
                }],
            },
        ),
        (
            "labeled",
            Stmt::Labeled {
                label: "outer".into(),
                body: Box::new(Stmt::While {
                    condition: Expr::Bool(true),
                    body: vec![guarded(inner.clone())],
                }),
            },
        ),
        (
            "try body",
            Stmt::Try {
                body: vec![guarded(inner.clone())],
                catch: None,
                finally: Some(vec![]),
                forof_completion: None,
                byte_offset: 0,
            },
        ),
        (
            "catch",
            Stmt::Try {
                body: vec![],
                catch: Some(CatchClause {
                    param: None,
                    body: vec![inner.clone()],
                }),
                finally: None,
                forof_completion: None,
                byte_offset: 0,
            },
        ),
        (
            "finally",
            Stmt::Try {
                body: vec![],
                catch: None,
                finally: Some(vec![guarded(inner.clone())]),
                forof_completion: None,
                byte_offset: 0,
            },
        ),
        (
            "switch",
            Stmt::Switch {
                discriminant: Expr::Integer(1),
                cases: vec![SwitchCase {
                    test: Some(Expr::Integer(1)),
                    body: vec![inner],
                }],
                byte_offset: 0,
            },
        ),
    ]
}

#[test]
fn a_fractional_return_at_any_depth_is_not_an_integer_return() {
    for (name, nested) in containers(ret(Expr::Number(0.25))) {
        assert!(
            !returns_int_stmts(&with_last_whole(nested)),
            "{name}: `return 0.25` inside it must keep the function off the integer path"
        );
    }
}

#[test]
fn a_bare_return_at_any_depth_is_not_an_integer_return() {
    for (name, nested) in containers(Stmt::Return(None, 0)) {
        assert!(
            !returns_int_stmts(&with_last_whole(nested)),
            "{name}: `return;` inside it yields undefined"
        );
    }
}

#[test]
fn integer_returns_at_every_depth_stay_an_integer_return() {
    for (name, nested) in containers(ret(Expr::Integer(7))) {
        assert!(
            returns_int_stmts(&with_last_whole(nested)),
            "{name}: integer returns at every depth keep the integer path"
        );
    }
}
