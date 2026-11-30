//! Which indexed stores a packed numeric loop clone may lower to raw stores.

use super::*;
use crate::expr::PackedNumericLoopKind;

pub(in crate::stmt::loops) fn match_indexed_store_shape(
    store: &perry_hir::Expr,
) -> Option<(&perry_hir::Expr, &perry_hir::Expr, &perry_hir::Expr)> {
    use perry_hir::Expr;

    match store {
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => Some((object.as_ref(), index.as_ref(), value.as_ref())),
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } if matches!(
            (target.as_ref(), receiver.as_ref()),
            (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b
        ) =>
        {
            Some((target.as_ref(), key.as_ref(), value.as_ref()))
        }
        _ => None,
    }
}

pub(super) fn supported_packed_numeric_loop_store_kind(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    arr_id: u32,
    counter_id: u32,
) -> Option<PackedNumericLoopKind> {
    let [Stmt::Expr(store)] = body else {
        return None;
    };
    let (object, index, value) = match_indexed_store_shape(store)?;
    if !is_packed_f64_loop_index(object, index, arr_id, counter_id) {
        return None;
    }
    if local_is_int32_array(ctx, arr_id)
        && expr_is_packed_i32_loop_store_rhs_safe(ctx, value, arr_id, counter_id)
    {
        return Some(PackedNumericLoopKind::I32);
    }
    if local_allows_packed_f64_loop_store(ctx, arr_id)
        && expr_is_packed_f64_loop_store_rhs_safe(ctx, value, arr_id, counter_id)
    {
        return Some(PackedNumericLoopKind::F64);
    }
    None
}

fn expr_is_packed_f64_loop_store_rhs_safe(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::Expr;

    match expr {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            is_packed_f64_loop_index(object, index, arr_id, counter_id)
        }
        Expr::LocalGet(id) => *id != arr_id && crate::type_analysis::is_numeric_expr(ctx, expr),
        Expr::Number(_) | Expr::Integer(_) => true,
        Expr::Binary { left, right, .. } => {
            expr_is_packed_f64_loop_store_rhs_safe(ctx, left, arr_id, counter_id)
                && expr_is_packed_f64_loop_store_rhs_safe(ctx, right, arr_id, counter_id)
        }
        Expr::MathAbs(value) => {
            expr_is_packed_f64_loop_store_abs_rhs_safe(ctx, value, arr_id, counter_id)
        }
        _ => false,
    }
}

fn expr_is_packed_f64_loop_store_abs_rhs_safe(
    _ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    matches!(
        expr,
        perry_hir::Expr::IndexGet { object, index , .. } | perry_hir::Expr::RegionOut { object, index, .. }
            if is_packed_f64_loop_index(object, index, arr_id, counter_id)
    )
}

fn expr_is_packed_i32_loop_store_rhs_safe(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::{BinaryOp, Expr};

    match expr {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            is_packed_f64_loop_index(object, index, arr_id, counter_id)
        }
        Expr::LocalGet(id) => *id != arr_id && local_is_int32_value(ctx, *id),
        Expr::Integer(n) => (i32::MIN as i64..=i32::MAX as i64).contains(n),
        Expr::Number(n)
            if n.is_finite()
                && n.fract() == 0.0
                && *n >= i32::MIN as f64
                && *n <= i32::MAX as f64 =>
        {
            true
        }
        Expr::MathImul(left, right) => {
            expr_is_packed_i32_loop_store_rhs_safe(ctx, left, arr_id, counter_id)
                && expr_is_packed_i32_loop_store_rhs_safe(ctx, right, arr_id, counter_id)
        }
        Expr::Binary {
            op: BinaryOp::BitOr,
            left,
            right,
            ..
        } if matches!(right.as_ref(), Expr::Integer(0)) => {
            expr_is_packed_i32_loop_store_rhs_safe(ctx, left, arr_id, counter_id)
        }
        Expr::Binary {
            op, left, right, ..
        } if matches!(
            op,
            BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::Shl
                | BinaryOp::Shr
                | BinaryOp::UShr
        ) =>
        {
            expr_is_packed_i32_loop_store_rhs_safe(ctx, left, arr_id, counter_id)
                && expr_is_packed_i32_loop_store_rhs_safe(ctx, right, arr_id, counter_id)
        }
        _ => false,
    }
}

fn local_is_int32_value(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    ctx.integer_locals.contains(&local_id)
        || matches!(
            ctx.stable_local_type_proof(&local_id),
            Some(perry_hir::types::Type::Int32)
        )
}
