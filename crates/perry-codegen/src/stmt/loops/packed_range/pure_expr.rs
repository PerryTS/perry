//! Which expressions a range loop body admits as pure reads.

use super::*;

/// Structural expression walk: which windows of which arrays the body reads.
/// It does NOT prove that the body runs no program code (a local may hold an
/// object with a `valueOf`); every caller also asks [`clone_body`].
///
/// Admitted: tracked `a[i ± c]` reads, locals, literals and
/// pure arithmetic/Math only. Any store, call, update, closure, or index read
/// with an unrecognized receiver/index shape bails the whole match.
/// `allow_static` (dense mode) additionally admits reads whose index carries a
/// static value window (`a[e & K]`, `a[K1 + (e >>> k & K2)]`, …).
pub(in crate::stmt) fn packed_f64_range_loop_pure_expr_collect(
    expr: &perry_hir::Expr,
    counter_id: u32,
    allow_static: bool,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    affine_leaf_ok: Option<&dyn Fn(u32) -> bool>,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            let Expr::LocalGet(arr_id) = object.as_ref() else {
                return false;
            };
            if let Some(offset) = packed_f64_range_loop_index_offset(index, counter_id) {
                record_packed_f64_range_access(accesses, *arr_id, offset, false);
                return true;
            }
            // #9253: an affine integer index (`a[i * size + k]`). Classic mode
            // only — the caller passes `None` for dense, whose loads carry no
            // side exit and so cannot take a per-read bounds check.
            if let Some(leaf_ok) = affine_leaf_ok {
                // The index must actually involve the counter. A constant or
                // wholly loop-invariant index (`a[0]`, `a[1]`) is affine by the
                // grammar but has a compile-time window, and the DENSE tier's
                // masked/static-window path serves it better — admitting it
                // here makes the classic walker succeed and silently steals the
                // loop from that tier, which is a regression, not a win.
                if packed_f64_range_loop_index_is_affine_with(index, counter_id, leaf_ok)
                    && expr_mentions_local(index, counter_id)
                    // #9294 follow-up: the i64 materialization is wrap-free
                    // only when the tree's worst case fits i63. Shared with
                    // the lowering so the two cannot disagree.
                    && crate::expr::affine_index_fits_i64(index)
                {
                    record_packed_f64_range_affine_access(accesses, *arr_id, index);
                    return true;
                }
            }
            if !allow_static {
                return false;
            }
            let Some((lo, hi)) = crate::collectors::static_index_window(index) else {
                return false;
            };
            if lo < 0 || hi >= i64::from(i32::MAX) {
                return false;
            }
            // The index may nest further tracked reads — walk it too.
            if !packed_f64_range_loop_pure_expr_collect(
                index,
                counter_id,
                allow_static,
                accesses,
                affine_leaf_ok,
            ) {
                return false;
            }
            record_packed_f64_range_static_access(accesses, *arr_id, lo, hi);
            true
        }
        Expr::LocalGet(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        // A read of a field of `this`: effect-free only on a raw-f64 lane,
        // which every caller that admits it also proves through
        // `clone_body::expression_proof`.
        Expr::PropertyGet { object, .. } if matches!(object.as_ref(), Expr::This) => true,
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            packed_f64_range_loop_pure_expr_collect(
                left,
                counter_id,
                allow_static,
                accesses,
                affine_leaf_ok,
            ) && packed_f64_range_loop_pure_expr_collect(
                right,
                counter_id,
                allow_static,
                accesses,
                affine_leaf_ok,
            )
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::NumberCoerce(operand)
        | Expr::BooleanCoerce(operand) => packed_f64_range_loop_pure_expr_collect(
            operand,
            counter_id,
            allow_static,
            accesses,
            affine_leaf_ok,
        ),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            packed_f64_range_loop_pure_expr_collect(
                condition,
                counter_id,
                allow_static,
                accesses,
                affine_leaf_ok,
            ) && packed_f64_range_loop_pure_expr_collect(
                then_expr,
                counter_id,
                allow_static,
                accesses,
                affine_leaf_ok,
            ) && packed_f64_range_loop_pure_expr_collect(
                else_expr,
                counter_id,
                allow_static,
                accesses,
                affine_leaf_ok,
            )
        }
        Expr::MathImul(left, right) | Expr::MathPow(left, right) => {
            packed_f64_range_loop_pure_expr_collect(left, counter_id, allow_static, accesses, None)
                && packed_f64_range_loop_pure_expr_collect(
                    right,
                    counter_id,
                    allow_static,
                    accesses,
                    affine_leaf_ok,
                )
        }
        Expr::MathMin(values) | Expr::MathMax(values) => values.iter().all(|expr| {
            packed_f64_range_loop_pure_expr_collect(expr, counter_id, allow_static, accesses, None)
        }),
        Expr::MathAbs(value)
        | Expr::MathSqrt(value)
        | Expr::MathFloor(value)
        | Expr::MathCeil(value)
        | Expr::MathRound(value)
        | Expr::MathTrunc(value)
        | Expr::MathSign(value)
        | Expr::MathF16round(value) => {
            packed_f64_range_loop_pure_expr_collect(value, counter_id, allow_static, accesses, None)
        }
        _ => false,
    }
}
