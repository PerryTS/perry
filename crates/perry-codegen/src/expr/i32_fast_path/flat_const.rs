//! Flat-const 2D int tables (issue #50): a module-level
//! `const X = [[int, ...], ...]` folds to an `[N x i32]` global, and
//! `X[i][j]` or an aliased `krow[j]` reads it directly.
//!
//! Which tables: `collectors::flat_const_tables`. Every read of an admitted
//! table has a row proven in `[0, rows)` and a column proven in `[0, cols)`,
//! so the load needs no bounds test; check mode makes one beside it.

use crate::expr::i32_fast_path::I32LoweringFacts;
use anyhow::Result;
use perry_hir::Expr;

use super::super::{FlatConstInfo, FnCtx, lower_expr};
use super::{can_lower_expr_as_i32, lower_expr_as_i32};
use crate::types::{DOUBLE, I1, I32};

/// The row of a flat read.
pub(crate) enum FlatRow<'a> {
    /// Inline `X[i][j]`: `i`, evaluated at the read.
    Key(&'a Expr),
    /// `krow[j]`: the i32 slot `const krow = X[i]` stored its row in.
    Slot(String),
}

/// The flat-const table and row an `IndexGet { object, index }` reads when
/// [`try_lower_flat_const_index_get`] lowers it: an inline `X[i][j]` or an
/// aliased `krow[j]` (`krow = X[i]`) over an admitted table `X`. `None` means
/// that lowering does not take the read.
///
/// This is the single admission for that lowering and for the Number proof
/// `type_analysis` gives the same read (the lowering always yields
/// `sitofp i32 -> double`, a raw Number), so the two cannot disagree.
pub(crate) fn flat_const_index_get_target<'a>(
    ctx: &FnCtx<'_>,
    object: &'a Expr,
) -> Option<(FlatConstInfo, FlatRow<'a>)> {
    match object {
        // Inline: IndexGet(IndexGet(LocalGet(X), i), j)
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            let Expr::LocalGet(id) = object.as_ref() else {
                return None;
            };
            let info = ctx.flat_const_arrays.get(id).cloned()?;
            Some((info, FlatRow::Key(index)))
        }
        // Aliased: IndexGet(LocalGet(krow), j) where krow was init'd
        // as `IndexGet(LocalGet(X), i)` for a flat-const X.
        Expr::LocalGet(alias_id) => {
            let (const_id, slot) = ctx.array_row_aliases.get(alias_id).cloned()?;
            let info = ctx.flat_const_arrays.get(&const_id).cloned()?;
            Some((info, FlatRow::Slot(slot)))
        }
        _ => None,
    }
}

/// `const krow = X[row]` over an admitted table: evaluate the row where the
/// declaration does, once, and record the binding.
pub(crate) fn bind_flat_const_row(
    ctx: &mut FnCtx<'_>,
    row_id: u32,
    table_id: u32,
    row: &Expr,
) -> Result<()> {
    let rows = ctx.flat_const_arrays[&table_id].rows;
    let value = lower_key(ctx, row, rows)?;
    let slot = ctx.func.alloca_entry(I32);
    ctx.block().store(I32, &value, &slot);
    ctx.array_row_aliases.insert(row_id, (table_id, slot));
    Ok(())
}

/// A key proven an integer in `[0, len)`, as an i32: through the integer
/// lowering when possible (keys are mostly small loop-derived values), else
/// from the double.
fn lower_key(ctx: &mut FnCtx<'_>, key: &Expr, len: usize) -> Result<String> {
    if crate::verify_facts::enabled() {
        let d = lower_expr(ctx, key)?;
        witness_key(ctx, &d, len);
        return Ok(ctx.block().fptosi(DOUBLE, &d, I32));
    }
    if can_lower_expr_as_i32(
        key,
        I32LoweringFacts {
            i32_slots: &ctx.i32_counter_slots,
            flat_const_arrays: ctx.flat_const_arrays,
            array_row_aliases: &ctx.array_row_aliases,
            integer_locals: ctx.integer_locals,
            const_number_locals: &ctx.const_number_locals,
            clamp3_fns: ctx.clamp3_functions,
            clamp_u8_fns: ctx.clamp_u8_functions,
            integer_returning_fns: ctx.integer_returning_functions,
            i32_identity_fns: ctx.i32_identity_functions,
            unsigned_locals: ctx.unsigned_i32_locals,
        },
    ) {
        return lower_expr_as_i32(ctx, key);
    }
    let d = lower_expr(ctx, key)?;
    Ok(ctx.block().fptosi(DOUBLE, &d, I32))
}

/// Check mode: the proven key `d` is an integer in `[0, len)`, else exit 86.
fn witness_key(ctx: &mut FnCtx<'_>, d: &str, len: usize) {
    let blk = ctx.block();
    let whole = blk.call(DOUBLE, "llvm.floor.f64", &[(DOUBLE, d)]);
    let is_whole = blk.fcmp("oeq", &whole, d);
    let above = blk.fcmp("oge", d, &crate::nanbox::double_literal(0.0));
    let below = blk.fcmp("olt", d, &crate::nanbox::double_literal(len as f64));
    let inside = blk.and(I1, &above, &below);
    let ok = blk.and(I1, &is_whole, &inside);
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("flat_const.key.verify_miss");
    let next = ctx.new_block("flat_const.key.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        "constant table key",
        crate::verify_facts::Fact::ExactExtent,
        &[],
    );
    let _ = crate::verify_facts::check(ctx, I32, "perry_wpfacts_check_miss", &[(DOUBLE, d)], &site);
    ctx.block().unreachable();
    ctx.current_block = next;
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
    let Some((info, row)) = flat_const_index_get_target(ctx, object) else {
        return Ok(None);
    };
    let row_i32 = match row {
        FlatRow::Key(row) => lower_key(ctx, row, info.rows)?,
        FlatRow::Slot(slot) => ctx.block().load(I32, &slot),
    };
    let col_i32 = lower_key(ctx, index, info.cols)?;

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
