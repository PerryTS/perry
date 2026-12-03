//! Masked-window expressions and raw f64 `this` fields a range loop may read without collecting.

use super::*;

/// Prove that an expression lowered while masked-window facts are active cannot
/// collect. The structural matcher knows each admitted `IndexGet` becomes a
/// guarded numeric load, so the proof treats its RESULT as an inert number but
/// still checks its INDEX expression recursively: a bounded shape such as
/// `(+key) & 7` can invoke user coercion when `key` is `any`.
///
/// Checking the WHOLE operator tree matters as much as checking indexes. In
/// `ta[0] + (+key) + ta[1]`, the tier's hoisted backing pointer crosses the
/// middle coercion before the second load. Merely proving both indexes inert
/// leaves that broader window open.
pub(in crate::stmt) fn masked_window_expression_is_non_collecting(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
) -> bool {
    masked_window_expression_proof(ctx, expr, None).is_some()
}

/// Facts about a value whose evaluation has also been proved non-collecting.
/// `inert` means coercing the result cannot dispatch user code; `numeric` is
/// the stronger fact needed to distinguish numeric `+` from concatenation.
#[derive(Clone, Copy)]
pub(super) struct MaskedWindowExpressionProof {
    pub(super) inert: bool,
    pub(super) numeric: bool,
}

/// Prove the collection behavior of the whole expression while computing the
/// two result facts its parents need. This is deliberately an allowlist:
/// `None` is the conservative answer for forms the masked structural walkers
/// do not admit.
/// `this.P` where `this` is a proven `Ptr<Shape>` and `P`'s lane holds a raw
/// f64: the read is a plain load of a genuine double and the store of a
/// finite double is a plain store (`property_set`'s raw-f64 route), so both
/// are inert, call-free and numeric. `PERRY_UNBOXED_CLASS_FIELDS=0` keeps
/// `this.P` out of the packed tiers.
/// Every `this.P` read in `stmts` is a proven raw-f64 lane
/// ([`this_raw_f64_field`]).
pub(super) fn body_this_reads_are_raw_f64(ctx: &FnCtx<'_>, stmts: &[Stmt]) -> bool {
    let mut ok = true;
    crate::collectors::for_each_expr_in_stmts(stmts, &mut |e| {
        if let perry_hir::Expr::PropertyGet {
            object, property, ..
        } = e
        {
            if ok
                && matches!(object.as_ref(), perry_hir::Expr::This)
                && !this_raw_f64_field(ctx, property)
            {
                ok = false;
            }
        }
    });
    ok
}

/// `PERRY_UNBOXED_CLASS_FIELDS=0`.
pub(crate) fn this_field_fast_off() -> bool {
    matches!(
        std::env::var("PERRY_UNBOXED_CLASS_FIELDS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

pub(super) fn this_raw_f64_field(ctx: &FnCtx<'_>, property: &str) -> bool {
    if matches!(
        std::env::var("PERRY_UNBOXED_CLASS_FIELDS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    ) {
        return false;
    }
    // The class proof regardless of the representation-selection context: the
    // matcher runs outside statement lowering. Each access still lowers by its
    // own route, and the clone's call-free scan discards the copy if any of
    // them took a call.
    let Some(class_name) = ctx.ptr_shape_region_class(&perry_hir::Expr::This) else {
        range_loop_reject("this_not_ptr_shape");
        return false;
    };
    let Some(index) = crate::type_analysis::class_field_global_index(ctx, &class_name, property)
    else {
        range_loop_reject("this_field_no_index");
        return false;
    };
    let raw = crate::expr::class_field_inline_guard::class_field_site_raw_f64(
        ctx,
        &class_name,
        property,
        index,
    );
    if !raw {
        range_loop_reject("this_field_lane_not_raw_f64");
    }
    raw
}

pub(super) fn masked_window_expression_proof(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    accumulator: Option<u32>,
) -> Option<MaskedWindowExpressionProof> {
    use perry_hir::{BinaryOp, CompareOp, Expr, UnaryOp};
    let proof = |inert, numeric| MaskedWindowExpressionProof { inert, numeric };
    match expr {
        // The structural matcher separately proves this is a tracked masked
        // read. Under its active fact the access itself is a guarded numeric
        // load, but evaluating the index must still pass this same whole-tree
        // proof before that fact may be installed.
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            if !matches!(object.as_ref(), Expr::LocalGet(_)) {
                return None;
            }
            masked_window_expression_proof(ctx, index, accumulator)?;
            Some(proof(true, true))
        }
        Expr::Number(_) | Expr::Integer(_) => Some(proof(true, true)),
        Expr::PropertyGet {
            object, property, ..
        } if matches!(object.as_ref(), Expr::This) && this_raw_f64_field(ctx, property) => {
            Some(proof(true, true))
        }
        Expr::Bool(_) | Expr::Null | Expr::Undefined => Some(proof(true, false)),
        Expr::LocalGet(id) => {
            // A pending accumulator is numeric BY CONTRACT, not by static
            // proof: the clone's entry emits a genuine-double tag check on it
            // and branches to the slow copy otherwise, and the caller verifies
            // (with the same collector the lowering runs) that every in-clone
            // write keeps it numeric. Static analysis cannot see this because
            // the accumulator's own writes read the guarded array, whose
            // element proof only exists once the guard has run.
            if accumulator == Some(*id) {
                return Some(proof(true, true));
            }
            let inert = crate::rooting::expr_is_inert_primitive(ctx, expr);
            Some(proof(
                inert,
                inert && crate::type_analysis::is_numeric_expr(ctx, expr),
            ))
        }
        // `++` / `--` execute ToNumeric before mutating their local. The
        // shared inert predicate admits only a non-pointer primitive local;
        // an `any` target can dispatch valueOf/Symbol.toPrimitive and collect.
        Expr::Update { .. } => {
            crate::rooting::expr_is_inert_primitive(ctx, expr).then(|| proof(true, true))
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let left = masked_window_expression_proof(ctx, left, accumulator)?;
            let right = masked_window_expression_proof(ctx, right, accumulator)?;
            if matches!(op, BinaryOp::Add) {
                if !left.numeric || !right.numeric {
                    return None;
                }
            } else if !left.inert || !right.inert {
                return None;
            }
            Some(proof(true, true))
        }
        Expr::Compare {
            op, left, right, ..
        } => {
            let left = masked_window_expression_proof(ctx, left, accumulator)?;
            let right = masked_window_expression_proof(ctx, right, accumulator)?;
            if !matches!(op, CompareOp::Eq | CompareOp::Ne) && (!left.inert || !right.inert) {
                return None;
            }
            Some(proof(true, false))
        }
        Expr::Unary { op, operand } => {
            let operand = masked_window_expression_proof(ctx, operand, accumulator)?;
            if !matches!(op, UnaryOp::Not) && !operand.inert {
                return None;
            }
            Some(proof(true, !matches!(op, UnaryOp::Not)))
        }
        Expr::Logical { left, right, .. } => {
            let left = masked_window_expression_proof(ctx, left, accumulator)?;
            let right = masked_window_expression_proof(ctx, right, accumulator)?;
            Some(proof(
                left.inert && right.inert,
                left.numeric && right.numeric,
            ))
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            masked_window_expression_proof(ctx, condition, accumulator)?;
            let then_expr = masked_window_expression_proof(ctx, then_expr, accumulator)?;
            let else_expr = masked_window_expression_proof(ctx, else_expr, accumulator)?;
            Some(proof(
                then_expr.inert && else_expr.inert,
                then_expr.numeric && else_expr.numeric,
            ))
        }
        Expr::Void(value) | Expr::TypeOf(value) | Expr::BooleanCoerce(value) => {
            masked_window_expression_proof(ctx, value, accumulator)?;
            Some(proof(true, false))
        }
        Expr::NumberCoerce(value) => {
            let value = masked_window_expression_proof(ctx, value, accumulator)?;
            value.inert.then(|| proof(true, true))
        }
        Expr::MathImul(left, right) | Expr::MathPow(left, right) => {
            for value in [left.as_ref(), right.as_ref()] {
                if !masked_window_expression_proof(ctx, value, accumulator)?.inert {
                    return None;
                }
            }
            Some(proof(true, true))
        }
        Expr::MathMin(values) | Expr::MathMax(values) => {
            for value in values {
                if !masked_window_expression_proof(ctx, value, accumulator)?.inert {
                    return None;
                }
            }
            Some(proof(true, true))
        }
        Expr::MathAbs(value)
        | Expr::MathSqrt(value)
        | Expr::MathFloor(value)
        | Expr::MathCeil(value)
        | Expr::MathRound(value)
        | Expr::MathTrunc(value)
        | Expr::MathSign(value)
        | Expr::MathF16round(value) => {
            let value = masked_window_expression_proof(ctx, value, accumulator)?;
            if !value.inert {
                return None;
            }
            Some(proof(true, true))
        }
        _ => None,
    }
}
