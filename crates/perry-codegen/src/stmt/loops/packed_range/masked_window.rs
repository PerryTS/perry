//! Masked-window expressions and raw f64 `this` fields a range loop may read without collecting.

use super::*;

/// Prove that an expression lowered while masked-window facts are active cannot
/// collect or run program code ([`super::super::clone_body`]). The structural
/// matcher knows each admitted `IndexGet` becomes a guarded numeric load; the
/// proof still checks its INDEX expression: a bounded shape such as
/// `(+key) & 7` can invoke user coercion when `key` is `any`.
///
/// Checking the WHOLE operator tree matters as much as checking indexes. In
/// `ta[0] + (+key) + ta[1]`, the tier's hoisted backing pointer crosses the
/// middle coercion before the second load.
///
/// Asked while the arrays are still being collected, so every local `expr`
/// itself indexes counts as tested here. The callers ask
/// [`clone_body::statements_are_proven`] again with the arrays they test.
pub(in crate::stmt) fn masked_window_expression_is_non_collecting(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
) -> bool {
    masked_window_expression_proof(ctx, expr, None).is_some()
}

/// [`clone_body::expression_proof`] with at most one pending accumulator: it is
/// numeric BY CONTRACT, not by static proof. The clone's entry emits a
/// genuine-double tag check on it and branches to the slow copy otherwise, and
/// the caller verifies (with the same collector the lowering runs) that every
/// in-clone write keeps it numeric.
pub(super) fn masked_window_expression_proof(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    accumulator: Option<u32>,
) -> Option<clone_body::ExpressionProof> {
    let numbers = accumulator.into_iter().collect();
    let arrays = indexed_locals(expr);
    clone_body::expression_proof(
        ctx,
        expr,
        &clone_body::CloneScope {
            arrays: &arrays,
            counter: None,
            length_of: &[],
            numbers: &numbers,
        },
    )
}

/// The locals `expr` indexes.
fn indexed_locals(expr: &perry_hir::Expr) -> std::collections::BTreeSet<u32> {
    fn walk(expr: &perry_hir::Expr, out: &mut std::collections::BTreeSet<u32>) {
        use perry_hir::Expr;
        if let Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } = expr {
            if let Expr::LocalGet(id) = object.as_ref() {
                out.insert(*id);
            }
        }
        perry_hir::walker::walk_expr_children(expr, &mut |child| walk(child, out));
    }
    let mut out = std::collections::BTreeSet::new();
    walk(expr, &mut out);
    out
}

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

pub(in crate::stmt::loops) fn this_raw_f64_field(ctx: &FnCtx<'_>, property: &str) -> bool {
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
