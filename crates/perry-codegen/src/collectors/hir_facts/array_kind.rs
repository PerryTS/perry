//! Array-kind lattice helpers for `collect_array_facts`.

use super::ArrayKindFact;
use perry_hir::{ArrayElement, Expr};

pub(super) fn array_kind_from_declared_type(ty: &perry_hir::types::Type) -> ArrayKindFact {
    match ty {
        perry_hir::types::Type::Array(elem)
            if matches!(elem.as_ref(), perry_hir::types::Type::Int32) =>
        {
            ArrayKindFact::PackedI32
        }
        perry_hir::types::Type::Array(elem) if matches!(elem.as_ref(), perry_hir::types::Type::Named(name) if name == "PerryU32") => {
            ArrayKindFact::PackedU32
        }
        perry_hir::types::Type::Array(elem)
            if matches!(elem.as_ref(), perry_hir::types::Type::Number) =>
        {
            ArrayKindFact::PackedF64
        }
        perry_hir::types::Type::Array(_) => ArrayKindFact::PackedValue,
        // #6011: `new Array<number>(n)` declares/infers as
        // `Generic { base: "Array", type_args: [Number] }` rather than
        // `Array(Number)` — classify the generic spelling identically.
        perry_hir::types::Type::Generic { base, type_args }
            if base == "Array" && type_args.len() == 1 =>
        {
            match &type_args[0] {
                perry_hir::types::Type::Int32 => ArrayKindFact::PackedI32,
                perry_hir::types::Type::Named(name) if name == "PerryU32" => {
                    ArrayKindFact::PackedU32
                }
                perry_hir::types::Type::Number => ArrayKindFact::PackedF64,
                _ => ArrayKindFact::PackedValue,
            }
        }
        perry_hir::types::Type::Generic { base, .. } if base == "Array" => {
            ArrayKindFact::PackedValue
        }
        _ => ArrayKindFact::Unknown,
    }
}

fn array_kind_from_initializer(expr: &Expr) -> ArrayKindFact {
    match expr {
        // #6011: `new Array()` / `new Array(n)` allocations. Zero args is an
        // empty array; one arg is (almost always) a length — all slots start
        // as TAG_HOLE, which the hole-tolerant packed-f64 range guard accepts.
        // A single NON-numeric arg (`new Array("x")`) actually stores the arg
        // at element 0, making the array non-numeric — that is still fine to
        // seed as PackedF64 because this fact is only a versioning hint: the
        // runtime guard revalidates every slot at loop entry and falls back
        // to the slow loop. Multiple args become elements, so they must all
        // be literal numbers for the packed-f64 seed.
        Expr::New {
            class_name, args, ..
        } if class_name == "Array" => {
            if args.len() <= 1 || args.iter().all(expr_is_literal_number) {
                ArrayKindFact::PackedF64
            } else {
                ArrayKindFact::PackedValue
            }
        }
        Expr::Array(elements, _) if elements.iter().all(expr_is_literal_i32) => {
            ArrayKindFact::PackedI32
        }
        Expr::Array(elements, _) if elements.iter().all(expr_is_literal_u32) => {
            ArrayKindFact::PackedU32
        }
        Expr::Array(elements, _) if elements.iter().all(expr_is_literal_number) => {
            ArrayKindFact::PackedF64
        }
        Expr::Array(_, _) => ArrayKindFact::PackedValue,
        Expr::ArraySpread(elements) => {
            let mut saw_hole = false;
            let mut all_numeric = true;
            for element in elements {
                match element {
                    perry_hir::ArrayElement::Expr(expr) => {
                        all_numeric &= expr_is_literal_number(expr);
                    }
                    perry_hir::ArrayElement::Spread(_) => return ArrayKindFact::Unknown,
                    perry_hir::ArrayElement::Hole => saw_hole = true,
                }
            }
            if saw_hole {
                ArrayKindFact::HoleyValue
            } else if elements.iter().all(|element| {
                matches!(
                    element,
                    perry_hir::ArrayElement::Expr(expr) if expr_is_literal_i32(expr)
                )
            }) {
                ArrayKindFact::PackedI32
            } else if elements.iter().all(|element| {
                matches!(
                    element,
                    perry_hir::ArrayElement::Expr(expr) if expr_is_literal_u32(expr)
                )
            }) {
                ArrayKindFact::PackedU32
            } else if all_numeric {
                ArrayKindFact::PackedF64
            } else {
                ArrayKindFact::PackedValue
            }
        }
        _ => ArrayKindFact::Unknown,
    }
}

pub(super) fn array_kind_from_declared_initializer(
    declared: ArrayKindFact,
    init: &Expr,
) -> ArrayKindFact {
    if declared == ArrayKindFact::PackedU32 {
        return if initializer_is_literal_u32_array(init) {
            ArrayKindFact::PackedU32
        } else {
            match array_kind_from_initializer(init) {
                ArrayKindFact::Unknown => ArrayKindFact::Unknown,
                ArrayKindFact::PackedValue => ArrayKindFact::PackedValue,
                ArrayKindFact::HoleyValue => ArrayKindFact::HoleyValue,
                ArrayKindFact::PackedI32 | ArrayKindFact::PackedU32 | ArrayKindFact::PackedF64 => {
                    ArrayKindFact::PackedF64
                }
            }
        };
    }
    meet_declared_array_kind(declared, array_kind_from_initializer(init))
}

fn initializer_is_literal_u32_array(expr: &Expr) -> bool {
    match expr {
        Expr::Array(elements, _) => elements.iter().all(expr_is_literal_u32),
        Expr::ArraySpread(elements) => elements.iter().all(|element| {
            matches!(
                element,
                perry_hir::ArrayElement::Expr(expr) if expr_is_literal_u32(expr)
            )
        }),
        _ => false,
    }
}

fn expr_is_literal_number(expr: &Expr) -> bool {
    matches!(expr, Expr::Integer(_) | Expr::Number(_))
}

fn expr_is_literal_i32(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::Number(n) if n.is_finite() && n.fract() == 0.0 => {
            let value = *n as i64;
            i32::try_from(value).is_ok() && *n == value as f64
        }
        _ => false,
    }
}

fn expr_is_literal_u32(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => u32::try_from(*n).is_ok(),
        Expr::Number(n) if n.is_finite() && n.fract() == 0.0 => {
            let value = *n as i64;
            u32::try_from(value).is_ok() && *n == value as f64
        }
        _ => false,
    }
}

pub(super) fn expr_is_i32_shaped(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::Binary {
            op, left, right, ..
        } if matches!(
            op,
            perry_hir::BinaryOp::BitAnd
                | perry_hir::BinaryOp::BitOr
                | perry_hir::BinaryOp::BitXor
                | perry_hir::BinaryOp::Shl
                | perry_hir::BinaryOp::Shr
                | perry_hir::BinaryOp::UShr
        ) =>
        {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        Expr::MathImul(left, right) => {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        _ => false,
    }
}

pub(super) fn expr_is_numeric_shaped(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::LocalGet(_)
        | Expr::IndexGet { .. }
        | Expr::RegionOut { .. } => true,
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        Expr::Unary { operand, .. } | Expr::NumberCoerce(operand) | Expr::Void(operand) => {
            expr_is_numeric_shaped(operand)
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            expr_is_numeric_shaped(condition)
                && expr_is_numeric_shaped(then_expr)
                && expr_is_numeric_shaped(else_expr)
        }
        Expr::MathImul(left, right) | Expr::MathPow(left, right) => {
            expr_is_numeric_shaped(left) && expr_is_numeric_shaped(right)
        }
        Expr::MathMin(values) | Expr::MathMax(values) => values.iter().all(expr_is_numeric_shaped),
        Expr::MathAbs(value)
        | Expr::MathSqrt(value)
        | Expr::MathFloor(value)
        | Expr::MathCeil(value)
        | Expr::MathRound(value)
        | Expr::MathTrunc(value)
        | Expr::MathSign(value)
        | Expr::MathF16round(value) => expr_is_numeric_shaped(value),
        _ => false,
    }
}

pub(super) fn meet_array_kind(left: ArrayKindFact, right: ArrayKindFact) -> ArrayKindFact {
    use ArrayKindFact::*;
    match (left, right) {
        (Unknown, _) | (_, Unknown) => Unknown,
        (HoleyValue, _) | (_, HoleyValue) => HoleyValue,
        (PackedValue, _) | (_, PackedValue) => PackedValue,
        (PackedI32, PackedI32) => PackedI32,
        (PackedU32, PackedU32) => PackedU32,
        (PackedI32, PackedF64) | (PackedF64, PackedI32) => PackedF64,
        (PackedU32, PackedF64) | (PackedF64, PackedU32) => PackedF64,
        (PackedI32, PackedU32) | (PackedU32, PackedI32) => PackedF64,
        (PackedF64, PackedF64) => PackedF64,
    }
}

fn meet_declared_array_kind(declared: ArrayKindFact, init: ArrayKindFact) -> ArrayKindFact {
    use ArrayKindFact::*;
    match (declared, init) {
        (PackedU32, PackedU32) => PackedU32,
        (PackedU32, PackedI32) => PackedF64,
        (PackedU32, PackedF64) => PackedF64,
        (PackedI32, PackedU32) => PackedF64,
        _ => meet_array_kind(declared, init),
    }
}
