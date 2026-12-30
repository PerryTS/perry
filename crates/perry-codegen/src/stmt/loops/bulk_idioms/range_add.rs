//! `for (i = a; i < b; i++) arr[i] += v` lowered to one numeric range add.

use super::*;
use crate::types::{DOUBLE, I32, I64};

#[derive(Clone)]
enum NumericRangeAddBound {
    Explicit(Box<perry_hir::Expr>),
    ArrayLength,
}

pub(in crate::stmt::loops) struct NumericRangeAddLoop {
    counter_id: u32,
    array_id: u32,
    bound: NumericRangeAddBound,
    delta: f64,
}

/// Match the mixed-layout numeric-window shape
/// `for (let i = start; i < end; i++) arr[i] = arr[i] + constant`.
///
/// Number-typed arrays already use the raw-f64 versioned loop below. This
/// matcher is for `any[]` / `unknown[]`, where a pointer or string elsewhere
/// in the array clears the whole-array raw-layout bit even though the loop's
/// window remains purely numeric. The runtime helper rejects a wrong receiver
/// before writing; at the first non-number in the window it returns that index
/// with the prefix already updated, and the ordinary loop resumes there, so a
/// wrong static hint is never observable.
pub(in crate::stmt::loops) fn match_numeric_range_add_loop(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<NumericRangeAddLoop> {
    use perry_hir::{BinaryOp, CompareOp, Expr, UpdateOp};
    if !ctx.pending_labels.is_empty() {
        return None;
    }
    let counter_id = match init? {
        Stmt::Let {
            id, init: Some(_), ..
        } => *id,
        _ => return None,
    };
    // Repsel Phase 1: a canonical-i32 counter has no `ctx.locals` entry but
    // is fully readable/writable storage (the lowering routes its reads
    // through `LocalGet` and stores its final value into the i32 slot).
    if !(ctx.locals.contains_key(&counter_id) || ctx.local_slot_reps.contains_key(&counter_id))
        || ctx.boxed_vars.contains(&counter_id)
        || !matches!(
            update,
            Some(Expr::Update {
                id,
                op: UpdateOp::Increment,
                ..
            }) if *id == counter_id
        )
    {
        return None;
    }
    let bound_expr = match condition? {
        Expr::Compare {
            op: CompareOp::Lt,
            left,
            right,
            ..
        } if matches!(left.as_ref(), Expr::LocalGet(id) if *id == counter_id) => right.as_ref(),
        _ => return None,
    };
    let [Stmt::Expr(store)] = body else {
        return None;
    };
    let (object, index, value) = match_indexed_store_shape(store)?;
    let array_id = match object {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    if !matches!(index, Expr::LocalGet(id) if *id == counter_id)
        || !matches!(
            local_array_element_type(ctx, array_id),
            Some(perry_hir::types::Type::Any | perry_hir::types::Type::Unknown)
        )
        || !packed_loop_array_binding_storage_is_addressable(ctx, array_id)
        || ctx.scalar_replaced_arrays.contains_key(&array_id)
    {
        return None;
    }
    let delta = match value {
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } if matches!(
            left.as_ref(),
            Expr::IndexGet {
                object,
                index
            , .. } | Expr::RegionOut { object, index, .. } if matches!(object.as_ref(), Expr::LocalGet(id) if *id == array_id)
                && matches!(index.as_ref(), Expr::LocalGet(id) if *id == counter_id)
        ) =>
        {
            match right.as_ref() {
                Expr::Integer(value) => *value as f64,
                Expr::Number(value) if value.is_finite() => *value,
                _ => return None,
            }
        }
        _ => return None,
    };
    let bound = match bound_expr {
        Expr::PropertyGet {
            object, property, ..
        } if property == "length"
            && matches!(object.as_ref(), Expr::LocalGet(id) if *id == array_id) =>
        {
            NumericRangeAddBound::ArrayLength
        }
        Expr::Integer(_) | Expr::Number(_) => {
            NumericRangeAddBound::Explicit(Box::new(bound_expr.clone()))
        }
        Expr::LocalGet(bound_id)
            if *bound_id != counter_id
                && (ctx.locals.contains_key(bound_id)
                    || ctx.local_slot_reps.contains_key(bound_id)
                    || ctx.module_globals.contains_key(bound_id))
                && !(ctx.boxed_vars.contains(bound_id)
                    && !ctx.module_globals.contains_key(bound_id))
                && local_bound_is_loop_invariant(condition?, update, body, *bound_id) =>
        {
            NumericRangeAddBound::Explicit(Box::new(bound_expr.clone()))
        }
        _ => return None,
    };
    Some(NumericRangeAddLoop {
        counter_id,
        array_id,
        bound,
        delta,
    })
}

pub(in crate::stmt::loops) fn lower_numeric_range_add_loop(
    ctx: &mut FnCtx<'_>,
    matched: NumericRangeAddLoop,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.array_id))?;
    let start_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.counter_id))?;
    let delta = crate::nanbox::double_literal(matched.delta);
    let result = match &matched.bound {
        NumericRangeAddBound::Explicit(bound) => {
            let end_box = lower_expr(ctx, bound)?;
            ctx.block().call(
                I64,
                "js_array_numeric_range_add",
                &[
                    (DOUBLE, &arr_box),
                    (DOUBLE, &start_box),
                    (DOUBLE, &end_box),
                    (DOUBLE, &delta),
                ],
            )
        }
        NumericRangeAddBound::ArrayLength => ctx.block().call(
            I64,
            "js_array_numeric_range_add_len",
            &[(DOUBLE, &arr_box), (DOUBLE, &start_box), (DOUBLE, &delta)],
        ),
    };
    // Result contract (see `array_numeric_range_add_impl`):
    //   ret >= 0          -- whole window done; ret is the counter on exit.
    //   ret == -1         -- receiver-level decline; nothing mutated.
    //   ret <= -2         -- slots [start, k) mutated, k = -ret - 2; the
    //                        ordinary loop RESUMES at k (the element at k is
    //                        not a plain number, so its `+` may concatenate or
    //                        dispatch valueOf -- generic code handles it).
    let succeeded = ctx.block().icmp_sge(I64, &result, "0");
    let success_idx = ctx.new_block("numeric.range_add.success");
    let fallback_idx = ctx.new_cold_block("numeric.range_add.fallback");
    let merge_idx = ctx.new_block("numeric.range_add.merge");
    let success_label = ctx.block_label(success_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block()
        .cond_br(&succeeded, &success_label, &fallback_label);

    ctx.current_block = success_idx;
    let final_counter = ctx.block().sitofp(I64, &result, DOUBLE);
    if let Some(slot) = ctx.locals.get(&matched.counter_id).cloned() {
        crate::expr::int_or_miss::store_number(ctx, matched.counter_id, &final_counter, &slot);
    }
    if let Some(slot) = ctx.i32_counter_slots.get(&matched.counter_id).cloned() {
        let final_i32 = ctx.block().trunc(I64, &result, I32);
        ctx.block().store(I32, &final_i32, &slot);
    }
    crate::expr::int64_local::store_int(ctx, matched.counter_id, I64, &result);
    ctx.block().br(&merge_label);

    ctx.current_block = fallback_idx;
    {
        // ret <= -2: seed the counter with the resume index before entering
        // the ordinary loop. ret == -1 keeps the counter untouched (it still
        // holds the loop's start value).
        let is_partial = ctx.block().icmp_slt(I64, &result, "-1");
        let neg = ctx.block().sub(I64, "-2", &result);
        let cur_i32 = if let Some(slot) = ctx.i32_counter_slots.get(&matched.counter_id).cloned() {
            let cur = ctx.block().load(I32, &slot);
            let resume = ctx.block().trunc(I64, &neg, I32);
            let seeded = ctx
                .block()
                .select(crate::types::I1, &is_partial, I32, &resume, &cur);
            ctx.block().store(I32, &seeded, &slot);
            Some(seeded)
        } else {
            None
        };
        if let Some(slot) = ctx.locals.get(&matched.counter_id).cloned() {
            let cur = ctx.block().load(DOUBLE, &slot);
            let resume_d = if let Some(seeded) = &cur_i32 {
                ctx.block().sitofp(I32, seeded, DOUBLE)
            } else {
                let d = ctx.block().sitofp(I64, &neg, DOUBLE);
                let cur2 = cur.clone();
                ctx.block()
                    .select(crate::types::I1, &is_partial, DOUBLE, &d, &cur2)
            };
            crate::expr::int_or_miss::store_number(ctx, matched.counter_id, &resume_d, &slot);
        }
        if let Some(cur) = crate::expr::int64_local::load(ctx, matched.counter_id) {
            let seeded = ctx
                .block()
                .select(crate::types::I1, &is_partial, I64, &neg, &cur);
            crate::expr::int64_local::store_int(ctx, matched.counter_id, I64, &seeded);
        }
    }
    lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        body,
        "for.numeric_range_add_fallback",
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }
    ctx.current_block = merge_idx;
    Ok(true)
}
