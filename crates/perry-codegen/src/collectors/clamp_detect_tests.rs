//! `returns_int_stmts` sees every return of the function, at any statement
//! depth (#16811), and `returns_integer` the end of the body.

use super::clamp_detect::{returns_int_stmts, returns_integer};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CatchClause, Expr, Function, Stmt, SwitchCase, UnaryOp};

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

#[test]
fn a_literal_outside_i32_is_not_an_integer_return() {
    for (name, nested) in containers(ret(Expr::Integer(3_000_000_000))) {
        assert!(
            !returns_int_stmts(&with_last_whole(nested)),
            "{name}: 3000000000 wraps in an i32 slot"
        );
    }
}

fn function(body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "f".into(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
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
    }
}

/// `if (v < 0) return 0; if (v > 255) return 255; <tail>` over parameter 1.
fn byte_clamp(tail: Expr) -> Function {
    use perry_hir::CompareOp;
    let edge = |op, bound: i64| Stmt::If {
        condition: Expr::Compare {
            op,
            left: Box::new(Expr::LocalGet(1)),
            right: Box::new(Expr::Integer(bound)),
            byte_offset: 0,
        },
        then_branch: vec![ret(Expr::Integer(bound))],
        else_branch: None,
    };
    let mut f = function(vec![
        edge(CompareOp::Lt, 0),
        edge(CompareOp::Gt, 255),
        ret(tail),
    ]);
    f.params = vec![perry_hir::Param {
        id: 1,
        name: "v".into(),
        ty: Type::Number,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
        byte_offset: 0,
    }];
    f
}

/// The call is replaced by the clamp of its argument, so the tail must be
/// `v | 0` itself: `v & 15` or `7` is another function.
#[test]
fn only_a_to_int32_tail_is_a_byte_clamp() {
    use super::clamp_detect::detect_clamp_u8;
    use perry_hir::BinaryOp;
    let tail = |op, right| Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(Expr::LocalGet(1)),
        right: Box::new(Expr::Integer(right)),
    };
    assert!(detect_clamp_u8(&byte_clamp(tail(BinaryOp::BitOr, 0))));
    assert!(!detect_clamp_u8(&byte_clamp(tail(BinaryOp::BitOr, 1))));
    assert!(!detect_clamp_u8(&byte_clamp(tail(BinaryOp::BitAnd, 15))));
    assert!(!detect_clamp_u8(&byte_clamp(Expr::Integer(7))));
    assert!(!detect_clamp_u8(&byte_clamp(Expr::LocalGet(1))));
}

#[test]
fn a_body_that_can_fall_off_its_end_is_not_an_integer_return() {
    assert!(!returns_integer(&function(vec![])));
    for (name, nested) in containers(ret(Expr::Integer(7))) {
        assert!(
            !returns_integer(&function(vec![nested.clone()])),
            "{name}: the end of the body yields undefined"
        );
        assert!(
            returns_integer(&function(with_last_whole(nested))),
            "{name}: a last integer return closes the body"
        );
    }
    let one_armed = guarded(ret(Expr::Integer(1)));
    assert!(!returns_integer(&function(vec![one_armed])));
    let both_arms = Stmt::If {
        condition: Expr::Bool(true),
        then_branch: vec![ret(Expr::Integer(1))],
        else_branch: Some(vec![ret(Expr::Integer(2))]),
    };
    assert!(returns_integer(&function(vec![both_arms])));
}

/// `a & b` of two parameters is a BigInt when both are: the declared `number`
/// excludes nothing. One operand that is no BigInt by form makes it an int32
/// (or a throw).
#[test]
fn a_bitwise_return_needs_an_operand_that_is_no_bigint() {
    let bin = |op, left: Expr, right: Expr| Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(left),
        right: Box::new(right),
    };
    let (a, b) = (|| Expr::LocalGet(1), || Expr::LocalGet(2));
    let admits = |e: Expr| returns_integer(&function(vec![ret(e)]));
    for op in [
        BinaryOp::BitAnd,
        BinaryOp::BitOr,
        BinaryOp::BitXor,
        BinaryOp::Shl,
        BinaryOp::Shr,
    ] {
        assert!(!admits(bin(op, a(), b())), "{op:?} of two unknowns");
        assert!(admits(bin(op, a(), Expr::Integer(5))), "{op:?} literal");
    }
    let sum = bin(
        BinaryOp::Add,
        bin(BinaryOp::Shl, a(), Expr::Integer(5)),
        b(),
    );
    assert!(admits(bin(BinaryOp::BitXor, b(), sum)));
    assert!(!admits(bin(
        BinaryOp::BitAnd,
        a(),
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand: Box::new(b()),
        }
    )));
}
