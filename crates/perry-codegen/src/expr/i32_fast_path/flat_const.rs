//! Flat-const 2D int tables (issue #50): a module-level
//! `const X = [[int, ...], ...]` folds to an `[N x i32]` global, and
//! `X[i][j]` or an aliased `krow[j]` reads it directly.

use anyhow::Result;
use perry_hir::Expr;

use super::super::{lower_expr, FlatConstInfo, FnCtx};
use super::{can_lower_expr_as_i32, lower_expr_as_i32};
use crate::types::{DOUBLE, I32};

/// The flat-const table, row and column an `IndexGet { object, index }`
/// reads when [`try_lower_flat_const_index_get`] lowers it: an inline
/// `X[i][j]` or an aliased `krow[j]` (`krow = X[i]`) over a folded flat-const
/// 2D int array `X`, at keys that are not strings. `None` means that lowering
/// does not take the read.
///
/// This is the single admission for that lowering and for the Number proof
/// `type_analysis` gives the same read (the lowering always yields
/// `sitofp i32 -> double`, a raw Number), so the two cannot disagree.
pub(crate) fn flat_const_index_get_target(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Option<(FlatConstInfo, Box<Expr>, Box<Expr>)> {
    let (info, row_expr, col_expr): (FlatConstInfo, Box<Expr>, Box<Expr>) = match object {
        // Inline: IndexGet(IndexGet(LocalGet(X), i), j)
        Expr::IndexGet {
            object: outer_obj,
            index: outer_idx,
            ..
        }
        | Expr::RegionOut {
            object: outer_obj,
            index: outer_idx,
            ..
        } => {
            let Expr::LocalGet(id) = outer_obj.as_ref() else {
                return None;
            };
            let info = ctx.flat_const_arrays.get(id).cloned()?;
            (info, outer_idx.clone(), Box::new(index.clone()))
        }
        // Aliased: IndexGet(LocalGet(krow), j) where krow was init'd
        // as `IndexGet(LocalGet(X), i)` for a flat-const X.
        Expr::LocalGet(alias_id) => {
            let (const_id, row_expr) = ctx.array_row_aliases.get(alias_id).cloned()?;
            let info = ctx.flat_const_arrays.get(&const_id).cloned()?;
            (info, row_expr, Box::new(index.clone()))
        }
        _ => return None,
    };

    // A string-keyed access (`m["1"]["0"]`) must NOT take the integer flat
    // path: `fptosi` on a NaN-boxed string collapses to index 0, so every
    // string-keyed read returned the matrix's element 0. Bail to the caller's
    // tag-aware dispatch, which resolves a canonical numeric-string index to
    // the real element (`m` itself materializes as a heap array; only the
    // separately-tracked `const row = m[i]` alias does not). Proven-numeric /
    // loop-counter indices keep the flat path.
    let row_is_string = matches!(row_expr.as_ref(), Expr::String(_))
        || crate::type_analysis::is_string_expr(ctx, &row_expr);
    let col_is_string = matches!(col_expr.as_ref(), Expr::String(_))
        || crate::type_analysis::is_string_expr(ctx, &col_expr);
    if row_is_string || col_is_string {
        return None;
    }
    Some((info, row_expr, col_expr))
}

/// (Issue #50) If `IndexGet { object, index }` is a flat-const access
/// (inline `X[i][j]` or aliased `krow[j]`), lower it directly against
/// the `[N x i32]` global and return the NaN-boxed-double form of the
/// element. Returns `Ok(None)` when the pattern doesn't apply.
pub(crate) fn try_lower_flat_const_index_get(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Result<Option<String>> {
    let Some((info, row_expr, col_expr)) = flat_const_index_get_target(ctx, object, index) else {
        return Ok(None);
    };

    // Compute `row_i32` and `col_i32` as i32 SSA values. Use the existing
    // integer lowering when possible (both operands are likely small
    // loop-derived values); otherwise fall back to the double path and
    // fptosi.
    let i32_slots = ctx.i32_counter_slots.clone();
    let flat_ca = ctx.flat_const_arrays.clone();
    let ara = ctx.array_row_aliases.clone();
    let int_locals = ctx.integer_locals.clone();
    let row_i32 = if can_lower_expr_as_i32(
        &row_expr,
        &i32_slots,
        &flat_ca,
        &ara,
        &int_locals,
        &ctx.const_number_locals,
        ctx.clamp3_functions,
        ctx.clamp_u8_functions,
        ctx.integer_returning_functions,
        ctx.i32_identity_functions,
    ) {
        lower_expr_as_i32(ctx, &row_expr)?
    } else {
        let d = lower_expr(ctx, &row_expr)?;
        ctx.block().fptosi(DOUBLE, &d, I32)
    };
    let col_i32 = if can_lower_expr_as_i32(
        &col_expr,
        &i32_slots,
        &flat_ca,
        &ara,
        &int_locals,
        &ctx.const_number_locals,
        ctx.clamp3_functions,
        ctx.clamp_u8_functions,
        ctx.integer_returning_functions,
        ctx.i32_identity_functions,
    ) {
        lower_expr_as_i32(ctx, &col_expr)?
    } else {
        let d = lower_expr(ctx, &col_expr)?;
        ctx.block().fptosi(DOUBLE, &d, I32)
    };

    // flat_idx = row * cols + col  (i32)
    let blk = ctx.block();
    let cols_str = info.cols.to_string();
    let row_scaled = blk.mul(I32, &row_i32, &cols_str);
    let flat_idx = blk.add(I32, &row_scaled, &col_i32);

    // GEP into the `[N x i32]` global: ptr = &global[0][flat_idx]
    let reg = blk.fresh_reg();
    let n = info.rows * info.cols;
    let ty = format!("[{} x i32]", n);
    blk.emit_raw(format!(
        "{} = getelementptr inbounds {}, ptr @{}, i32 0, i32 {}",
        reg, ty, info.global_name, flat_idx
    ));
    let v_i32 = blk.load(I32, &reg);
    Ok(Some(blk.sitofp(I32, &v_i32, DOUBLE)))
}

/// (Issue #50) Detect module-level `const X = [[int, ...], ...]` that
/// qualifies as a flat-const 2D int array: rectangular shape, all
/// elements are `Expr::Integer(n)` with n in i32, at least 1 row.
/// Returns (rows, cols, flat_values).
pub(crate) fn try_flat_const_2d_int(e: &Expr) -> Option<(usize, usize, Vec<i32>)> {
    let rows = match e {
        Expr::Array(r, _) => r,
        _ => return None,
    };
    if rows.is_empty() {
        return None;
    }
    let mut cols: Option<usize> = None;
    let mut vals = Vec::new();
    for row in rows {
        let row_elems = match row {
            Expr::Array(re, _) => re,
            _ => return None,
        };
        match cols {
            None => cols = Some(row_elems.len()),
            Some(c) if c != row_elems.len() => return None,
            _ => {}
        }
        for el in row_elems {
            match el {
                Expr::Integer(n) => {
                    let v = i32::try_from(*n).ok()?;
                    vals.push(v);
                }
                _ => return None,
            }
        }
    }
    Some((rows.len(), cols?, vals))
}
