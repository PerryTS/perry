//! Which string compares leave without building their operand, and which keep
//! the ordinary call.

use crate::temp_root_coverage::main_ir_for as ir_for;
use perry_hir::types::Type;
use perry_hir::{CompareOp, Expr, Stmt};

const S: u32 = 1;
const T: u32 = 2;
const A: u32 = 3;
const R: u32 = 4;
const C: u32 = 5;

fn local(id: u32, name: &str, ty: Type, mutable: bool, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        mutable,
        init: Some(init),
    }
}

/// `const s = "source.ts", t = "source"; let a: any; const c: string = a;
/// const r = <lhs> op <rhs>;`
fn cmp_ir(name: &str, op: CompareOp, lhs: Expr, rhs: Expr) -> String {
    ir_for(
        name,
        vec![
            local(S, "s", Type::String, false, text("source.ts")),
            local(T, "t", Type::String, false, text("source")),
            local(A, "a", Type::Any, true, Expr::Undefined),
            local(C, "c", Type::String, false, get(Expr::LocalGet(A), "c")),
            local(
                R,
                "r",
                Type::Any,
                false,
                Expr::Compare {
                    byte_offset: 0,
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
            ),
        ],
    )
}

fn text(s: &str) -> Expr {
    Expr::String(s.to_string())
}

fn get(object: Expr, property: &str) -> Expr {
    Expr::PropertyGet {
        object: Box::new(object),
        property: property.to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}

fn method(object: Expr, property: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        callee: Box::new(get(object, property)),
        args,
        type_args: vec![],
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    }
}

fn unit(object: Expr, index: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(object),
        index: Box::new(index),
    }
}

const ENTRIES: [(&str, &str); 3] = [
    ("slice", "call i32 @js_string_slice_eq("),
    ("substring", "call i32 @js_string_substring_eq("),
    ("substr", "call i32 @js_string_substr_eq("),
];

fn decides_in_place(ir: &str) -> bool {
    ENTRIES.iter().any(|(_, call)| ir.contains(call))
}

#[test]
fn a_range_compare_is_decided_in_place_in_either_order() {
    for (name, call) in ENTRIES {
        let part = || {
            method(
                Expr::LocalGet(S),
                name,
                vec![Expr::Integer(0), Expr::Integer(6)],
            )
        };
        for (tag, op, lhs, rhs) in [
            ("eq", CompareOp::Eq, part(), Expr::LocalGet(T)),
            ("ne", CompareOp::Ne, Expr::LocalGet(T), part()),
            ("lit", CompareOp::Eq, part(), text("source")),
        ] {
            let ir = cmp_ir(&format!("part_eq_{name}_{tag}"), op, lhs, rhs);
            assert!(ir.contains(call), "{name} {tag}:\n{ir}");
            // The undecided arm makes the ordinary call.
            assert!(
                ir.contains(&format!("call double @js_string_m_{name}2(")),
                "{name} {tag}:\n{ir}"
            );
        }
    }
}

#[test]
fn a_range_compare_keeps_the_call_when_the_other_side_is_not_fixed() {
    let part = || {
        method(
            Expr::LocalGet(S),
            "slice",
            vec![Expr::Integer(0), Expr::Integer(6)],
        )
    };
    for (tag, op, other) in [
        ("loose", CompareOp::LooseEq, Expr::LocalGet(T)),
        ("property", CompareOp::Eq, get(Expr::LocalGet(A), "name")),
        (
            "call",
            CompareOp::Eq,
            method(Expr::LocalGet(S), "trim", vec![]),
        ),
    ] {
        let ir = cmp_ir(&format!("part_eq_keeps_{tag}"), op, part(), other);
        assert!(!decides_in_place(&ir), "{tag}:\n{ir}");
    }
    let ir = cmp_ir(
        "part_eq_keeps_any_receiver",
        CompareOp::Eq,
        method(
            Expr::LocalGet(A),
            "slice",
            vec![Expr::Integer(0), Expr::Integer(6)],
        ),
        Expr::LocalGet(T),
    );
    assert!(!decides_in_place(&ir), "any receiver:\n{ir}");
}

/// A declared string may hold anything: the undecided arm dispatches on the
/// receiver's tag.
#[test]
fn a_declared_receiver_keeps_the_tag_guarded_call_behind_the_compare() {
    let ir = cmp_ir(
        "part_eq_declared",
        CompareOp::Eq,
        method(
            Expr::LocalGet(C),
            "substr",
            vec![Expr::Integer(0), Expr::Integer(6)],
        ),
        Expr::LocalGet(T),
    );
    assert!(ir.contains("call i32 @js_string_substr_eq("), "{ir}");
    assert!(ir.contains("anystr.generic"), "{ir}");
    let ir = cmp_ir(
        "unit_eq_declared",
        CompareOp::Eq,
        unit(Expr::LocalGet(C), Expr::LocalGet(A)),
        text("."),
    );
    assert!(ir.contains("cca.index_oob"), "{ir}");
    assert!(
        ir.contains("call double @js_string_index_get_boxed("),
        "{ir}"
    );
}

#[test]
fn a_one_byte_literal_compares_the_indexed_byte() {
    for (tag, lhs, rhs) in [
        (
            "right",
            unit(Expr::LocalGet(S), Expr::LocalGet(A)),
            text("."),
        ),
        (
            "left",
            text("."),
            unit(Expr::LocalGet(S), Expr::LocalGet(A)),
        ),
    ] {
        let ir = cmp_ir(&format!("unit_eq_{tag}"), CompareOp::Eq, lhs, rhs);
        assert!(
            ir.lines()
                .any(|l| l.contains("icmp eq i8 ") && l.trim_end().ends_with(", 46")),
            "{tag}:\n{ir}"
        );
        assert!(ir.contains("cca.index_oob"), "{tag}:\n{ir}");
    }
}

#[test]
fn other_literals_and_receivers_keep_the_indexed_read() {
    let indexed = |object| unit(object, Expr::Integer(6));
    for (tag, op, object, lit) in [
        ("empty", CompareOp::Eq, Expr::LocalGet(S), ""),
        ("two_units", CompareOp::Eq, Expr::LocalGet(S), ".t"),
        ("two_bytes", CompareOp::Eq, Expr::LocalGet(S), "é"),
        ("loose", CompareOp::LooseEq, Expr::LocalGet(S), "."),
        ("any_receiver", CompareOp::Eq, Expr::LocalGet(A), "."),
    ] {
        let ir = cmp_ir(
            &format!("unit_eq_keeps_{tag}"),
            op,
            indexed(object),
            text(lit),
        );
        assert!(!ir.contains("cca.index_oob"), "{tag}:\n{ir}");
    }
}
