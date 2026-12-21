//! R-LANE-UPDATE: the shape of a key tree (`arm_tree`). The key slot of an
//! element update's exit is not scanned, and a read's cold exit evaluates the
//! rest of the key as ordinary JavaScript once: a key tree never holds a
//! selection (`?:`, `&&`, `||`, which would evaluate an arm's read with a
//! receiver that is not a binding, or not at all) nor a read whose receiver
//! is a property get.

use super::arm_tree;
use perry_hir::{BinaryOp, Expr, LogicalOp};

fn read(object: Expr, index: Expr) -> Expr {
    Expr::IndexGet {
        object: Box::new(object),
        index: Box::new(index),
        byte_offset: 0,
        byte_end: 0,
        element_offset: 1,
    }
}

fn binding_read() -> Expr {
    read(Expr::LocalGet(1), Expr::LocalGet(2))
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn property_get(object: Expr) -> Expr {
    Expr::PropertyGet {
        object: Box::new(object),
        property: "f".to_owned(),
        byte_offset: 0,
        byte_end: 0,
    }
}

#[test]
fn key_tree_admits_reads_of_bindings_literals_operators_and_abs() {
    assert!(arm_tree(&binding_read()));
    assert!(arm_tree(&add(binding_read(), Expr::Integer(1))));
    assert!(arm_tree(&Expr::MathAbs(Box::new(add(
        binding_read(),
        Expr::Integer(-3)
    )))));
    assert!(arm_tree(&read(
        Expr::LocalGet(1),
        add(Expr::LocalGet(2), Expr::Integer(4))
    )));
}

#[test]
fn key_tree_refuses_a_conditional() {
    let cond = Expr::Conditional {
        condition: Box::new(Expr::LocalGet(3)),
        then_expr: Box::new(binding_read()),
        else_expr: Box::new(Expr::Integer(0)),
        byte_offset: 0,
    };
    assert!(!arm_tree(&cond));
    // Nested under an operator and under a read's own index.
    assert!(!arm_tree(&add(cond.clone(), Expr::Integer(1))));
    assert!(!arm_tree(&read(Expr::LocalGet(1), cond)));
}

#[test]
fn key_tree_refuses_logical_operators() {
    for op in [LogicalOp::And, LogicalOp::Or, LogicalOp::Coalesce] {
        let logical = Expr::Logical {
            op,
            left: Box::new(binding_read()),
            right: Box::new(Expr::Integer(1)),
            byte_offset: 0,
        };
        assert!(!arm_tree(&logical), "{op:?}");
        assert!(!arm_tree(&add(Expr::Integer(1), logical)), "{op:?} nested");
    }
}

#[test]
fn key_tree_refuses_a_property_get_receiver() {
    let through_property = read(property_get(Expr::LocalGet(1)), Expr::LocalGet(2));
    assert!(!arm_tree(&through_property));
    assert!(!arm_tree(&add(through_property, Expr::Integer(1))));
    // A property get as an index, and as a bare operand.
    assert!(!arm_tree(&read(
        Expr::LocalGet(1),
        property_get(Expr::LocalGet(2))
    )));
    assert!(!arm_tree(&property_get(Expr::LocalGet(1))));
}
