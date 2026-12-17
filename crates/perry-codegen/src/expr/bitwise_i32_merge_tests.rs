//! The guarded bitwise diamond merges as i32 when one operand is a Number:
//! the helper arm then returns an int32 Number or throws. With two operands
//! of unknown type the helper may return a BigInt and the merge is a double.

use super::bigint_bitwise_tests::{bin, function_ir, param, A, B};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Stmt};

const INT32_OPS: [(BinaryOp, &str); 5] = [
    (BinaryOp::BitAnd, "js_dynamic_bitand"),
    (BinaryOp::BitOr, "js_dynamic_bitor"),
    (BinaryOp::BitXor, "js_dynamic_bitxor"),
    (BinaryOp::Shl, "js_dynamic_shl"),
    (BinaryOp::Shr, "js_dynamic_shr"),
];

fn returned(value: Expr) -> String {
    function_ir(
        "bitwise_i32_merge",
        vec![param(A, Type::Any), param(B, Type::Any)],
        vec![Stmt::Return(Some(value), 0)],
    )
}

/// The instructions of the first block whose label starts with `prefix`.
fn block<'a>(ir: &'a str, prefix: &str) -> Vec<&'a str> {
    let mut lines = ir
        .lines()
        .skip_while(|l| !(l.starts_with(prefix) && l.ends_with(':')));
    assert!(lines.next().is_some(), "no block {prefix}:\n{ir}");
    lines
        .take_while(|l| !l.ends_with(':'))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

fn merges_as_i32(ir: &str) -> bool {
    let merge = block(ir, "guarded_arith.merge");
    let phis: Vec<_> = merge.iter().filter(|l| l.contains(" = phi ")).collect();
    assert_eq!(phis.len(), 1, "one merged value:\n{ir}");
    let int = phis[0].contains(" = phi i32 ");
    assert!(int || phis[0].contains(" = phi double "), "{ir}");
    int
}

#[test]
fn one_number_operand_merges_the_diamond_as_i32() {
    for (op, helper) in INT32_OPS {
        let ir = returned(bin(op, Expr::LocalGet(A), Expr::Integer(6)));
        assert!(merges_as_i32(&ir), "{op:?}:\n{ir}");
        let merge = block(&ir, "guarded_arith.merge");
        let phi = merge[0].split(' ').next().unwrap();
        let widened: Vec<_> = merge
            .iter()
            .filter(|l| l.contains(&format!("sitofp i32 {phi} to double")))
            .collect();
        assert_eq!(
            widened.len(),
            1,
            "{op:?} widens once, after the merge:\n{ir}"
        );
        let fast = block(&ir, "guarded_arith.numeric");
        assert!(
            !fast.iter().any(|l| l.contains("itofp")),
            "{op:?}: the inline arm stays an integer:\n{ir}"
        );
        let slow = block(&ir, "guarded_arith.dynamic");
        assert!(
            slow.iter().any(|l| l.contains("fptosi double")),
            "{op:?}: the helper's Number is converted on its own arm:\n{ir}"
        );
        assert_eq!(
            ir.matches(&format!("@{helper}(")).count(),
            1,
            "{op:?}: one helper call:\n{ir}"
        );
    }
}

#[test]
fn two_unknown_operands_keep_the_double_merge() {
    for (op, _) in INT32_OPS.into_iter().chain([(BinaryOp::UShr, "")]) {
        let ir = returned(bin(op, Expr::LocalGet(A), Expr::LocalGet(B)));
        assert!(
            !merges_as_i32(&ir),
            "{op:?} of two BigInts is a BigInt (or a Uint32):\n{ir}"
        );
    }
}

#[test]
fn unsigned_shift_merges_as_i32_only_by_a_constant_1_to_31() {
    for count in [1, 5, 31] {
        let ir = returned(bin(BinaryOp::UShr, Expr::LocalGet(A), Expr::Integer(count)));
        assert!(merges_as_i32(&ir), ">>> {count}:\n{ir}");
    }
    for count in [0, 32, 33, -1] {
        let ir = returned(bin(BinaryOp::UShr, Expr::LocalGet(A), Expr::Integer(count)));
        assert!(!merges_as_i32(&ir), ">>> {count} may be a Uint32:\n{ir}");
        assert!(
            block(&ir, "guarded_arith.numeric")
                .iter()
                .any(|l| l.contains("uitofp i32")),
            ">>> {count} widens unsigned:\n{ir}"
        );
    }
}

/// The constant bounds the helper's arm as it bounds the inline one.
#[test]
fn a_constant_operand_bounds_the_helper_arm() {
    for (value, mask) in [
        (
            bin(BinaryOp::BitAnd, Expr::LocalGet(A), Expr::Integer(32767)),
            ", 32767",
        ),
        (
            bin(BinaryOp::UShr, Expr::LocalGet(A), Expr::Integer(8)),
            ", 16777215",
        ),
    ] {
        let ir = returned(value);
        let slow = block(&ir, "guarded_arith.dynamic");
        assert!(
            slow.iter()
                .any(|l| l.contains("and i32") && l.ends_with(mask)),
            "{ir}"
        );
    }
}

/// `(a & 255) | 256`: the outer operator takes the merged i32, not the
/// double widened from it.
#[test]
fn an_integer_consumer_takes_the_merged_i32() {
    let ir = returned(bin(
        BinaryOp::BitOr,
        bin(BinaryOp::BitAnd, Expr::LocalGet(A), Expr::Integer(255)),
        Expr::Integer(256),
    ));
    let merge = block(&ir, "guarded_arith.merge");
    let phi = merge[0].split(' ').next().unwrap();
    assert!(
        merge.iter().any(|l| l.contains(&format!("or i32 {phi},")))
            && !merge.iter().any(|l| l.contains("fptosi double %")),
        "`(a & 255) | 256` is one `or` of the merged i32:\n{ir}"
    );
}
