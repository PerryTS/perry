//! `Stmt::For`, `Stmt::While`, `Stmt::DoWhile` lowering and supporting helpers.

mod accumulator_scope;
pub(crate) mod bounded_poll;
mod counter_bound;
mod i32_counter;
mod iterator_record;
mod length_hoist;
mod local_mutation;
mod named_len;
mod overflow_exit;
mod packed_numeric;
mod packed_range;
mod rest_counter;
mod safepoint;
mod walk_bound;
pub(crate) use accumulator_scope::flush_packed_accumulator_locals;
use accumulator_scope::{emit_packed_numeric_accumulator_admission, PackedAccumulatorScope};
use counter_bound::dynamic_bound_private_counter_is_safe;
pub(crate) use counter_bound::emit_js_value_is_number;
pub(super) use counter_bound::{
    emit_guarded_i32_bound, emit_guarded_i32_bound_with_start, for_init_literal_counter,
    loop_counter_bounds_are_safe, loop_counter_entry_i32_range_is_safe, DynamicI32Bound,
};
use length_hoist::{
    classify_for_length_hoist_impl, classify_for_length_hoist_rejection,
    expr_may_resolve_to_guarded_array_alias, local_may_alias_guarded_array,
    record_loop_array_length_effect, LengthHoist, LoopArrayLengthEffect,
};
pub(crate) use length_hoist::{classify_for_local_bound, classify_for_local_bound_dynamic};
pub(super) use length_hoist::{local_bound_is_loop_invariant, local_has_readable_slot};
pub(super) use local_mutation::{expr_mutates_local, stmts_mutate_local};
pub(super) use overflow_exit::OverflowExitLoop;
use overflow_exit::{
    collect_counter_indexed_views, collect_stmt_exprs, counter_entry_check,
    emit_overflow_exit_step, lower_overflow_exit_for, overflow_exit_step_operand,
    CounterEntryCheck,
};
use packed_numeric::{
    local_allows_packed_f64_loop_store, local_array_element_type, local_is_guardable_untyped_array,
    lower_packed_f64_versioned_for, lower_packed_f64_versioned_for_with_protocol,
    match_indexed_store_shape, packed_loop_reject, record_packed_f64_loop_guard_artifacts,
    written_untyped_binding_is_guardable,
};
pub(super) use packed_numeric::{
    local_is_number_array, local_is_untyped_candidate, packed_loop_array_binding_is_eligible,
    packed_loop_array_binding_storage_is_addressable,
};
use packed_range::lower_packed_f64_range_versioned_for;
pub(crate) use packed_range::this_field_fast_off;
pub(super) use packed_range::{
    affine_leaf_admissible, masked_window_expression_is_non_collecting,
    packed_f64_range_loop_pure_expr_collect, record_packed_f64_range_static_access,
    PackedF64RangeArrayAccess,
};
#[cfg(test)]
pub(super) use packed_range::{
    packed_f64_range_loop_body_collect, packed_f64_range_loop_compound_alias_fold,
    packed_f64_range_loop_compound_alias_fold_all,
};
pub(crate) use safepoint::{
    clear_loop_body_shadow_slots, emit_gc_loop_body_end_safepoint, emit_gc_loop_safepoint,
};

use super::*;

use crate::expr::{
    array_kind_fact, effect_fact, emit_typed_feedback_register_site,
    expr_has_numeric_pointer_free_array_layout, nanbox_pointer_inline, raw_f64_layout_fact,
    PackedF64LoopFact, PackedNumericLoopKind, TypedFeedbackContract, TypedFeedbackKind,
};
use crate::loop_purity::body_needs_asm_barrier;
use crate::lower_conditional::lower_test;
use crate::native_value::{
    BoundedBufferIndex, BoundsProof, BoundsState, BufferAccessMode, LengthSource, LoweredValue,
    MaterializationReason,
};
use crate::types::{DOUBLE, I1, I32, I64, I8};

#[derive(Clone, Copy)]
enum NumericBulkFillValue {
    Const(f64),
    Iota,
}

struct NumericBulkFillLoop {
    counter_id: u32,
    array_id: u32,
    bound: perry_hir::Expr,
    value: NumericBulkFillValue,
}

#[derive(Clone)]
enum NumericRangeAddBound {
    Explicit(perry_hir::Expr),
    ArrayLength,
}

struct NumericRangeAddLoop {
    counter_id: u32,
    array_id: u32,
    bound: NumericRangeAddBound,
    delta: f64,
}

/// #9254 phase 3: prove the dynamic extent in which an ordinary
/// `i < arr.length` loop may consume a one-time receiver validation.
///
/// Only the exact bounded `arr[i]` operation is replaced by the descriptor's
/// non-dispatching load. Its children and every surrounding operation retain
/// the conservative region classification. The outer back-edge poll is added
/// explicitly because the caller passes the loop body rather than a `Stmt::For`
/// node; nested-loop polls are discovered by the statement walker itself.
fn ordinary_counted_array_region_enders(
    ctx: &FnCtx<'_>,
    hoist: LengthHoist,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<Vec<crate::collectors::RegionEnder>> {
    use std::cell::Cell;

    if !matches!(hoist.op, perry_hir::CompareOp::Lt)
        || hoist.lhs_addend != 0
        || !loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
    {
        return None;
    }

    let saw_bounded_read = Cell::new(false);
    let is_trusted_operation = |expr: &perry_hir::Expr| {
        let trusted = matches!(
            expr,
            perry_hir::Expr::IndexGet { object, index , .. } | perry_hir::Expr::RegionOut { object, index, .. }
                if matches!(object.as_ref(), perry_hir::Expr::LocalGet(id) if *id == hoist.arr_id)
                    && matches!(index.as_ref(), perry_hir::Expr::LocalGet(id) if *id == hoist.counter_id)
        );
        if trusted {
            saw_bounded_read.set(true);
        }
        trusted
    };
    let is_inert = |expr: &perry_hir::Expr| crate::rooting::expr_is_inert_primitive(ctx, expr);
    let controls: Vec<&perry_hir::Expr> = update.into_iter().collect();
    let mut enders = crate::collectors::region_enders_in_stmts_with_trusted_operations(
        body,
        &controls,
        &is_inert,
        &is_trusted_operation,
    );
    if !saw_bounded_read.get()
        || enders
            .iter()
            .any(|ender| !matches!(ender, crate::collectors::RegionEnder::BackEdgePoll))
    {
        return None;
    }
    enders.push(crate::collectors::RegionEnder::BackEdgePoll);
    Some(enders)
}

fn match_numeric_bulk_fill_loop(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<NumericBulkFillLoop> {
    let init = init?;
    let (counter_id, init_expr) = match init {
        Stmt::Let { id, init, .. } => (*id, init.as_ref()?),
        _ => return None,
    };
    match init_expr {
        perry_hir::Expr::Integer(0) => {}
        perry_hir::Expr::Number(n) if *n == 0.0 => {}
        _ => return None,
    }
    match update {
        Some(perry_hir::Expr::Update {
            id,
            op: perry_hir::UpdateOp::Increment,
            ..
        }) if *id == counter_id => {}
        _ => return None,
    }
    let bound = match condition? {
        perry_hir::Expr::Compare {
            op: perry_hir::CompareOp::Lt,
            left,
            right,
            ..
        } if matches!(left.as_ref(), perry_hir::Expr::LocalGet(id) if *id == counter_id) => {
            right.as_ref().clone()
        }
        _ => return None,
    };
    let (object, index, value) = match body {
        [Stmt::Expr(perry_hir::Expr::IndexSet {
            object,
            index,
            value,
            ..
        })] => (object, index, value),
        [Stmt::Expr(perry_hir::Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        })] if matches!(
            (target.as_ref(), receiver.as_ref()),
            (perry_hir::Expr::LocalGet(a), perry_hir::Expr::LocalGet(b)) if a == b
        ) =>
        {
            (target, key, value)
        }
        _ => return None,
    };
    if !matches!(index.as_ref(), perry_hir::Expr::LocalGet(id) if *id == counter_id) {
        return None;
    }
    let array_id = match object.as_ref() {
        perry_hir::Expr::LocalGet(id) => *id,
        _ => return None,
    };
    let is_numeric_array = matches!(
        ctx.stable_local_type_proof(&array_id),
        Some(perry_hir::types::Type::Array(elem))
            if matches!(elem.as_ref(), perry_hir::types::Type::Number | perry_hir::types::Type::Int32)
    );
    if !is_numeric_array {
        return None;
    }
    let value = match value.as_ref() {
        perry_hir::Expr::LocalGet(id) if *id == counter_id => NumericBulkFillValue::Iota,
        perry_hir::Expr::Integer(n) => NumericBulkFillValue::Const(*n as f64),
        perry_hir::Expr::Number(n) if n.is_finite() => NumericBulkFillValue::Const(*n),
        _ => return None,
    };
    Some(NumericBulkFillLoop {
        counter_id,
        array_id,
        bound,
        value,
    })
}

fn lower_numeric_bulk_fill_loop(ctx: &mut FnCtx<'_>, matched: NumericBulkFillLoop) -> Result<bool> {
    let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.array_id))?;
    let arr_handle = {
        let blk = ctx.block();
        let arr_bits = blk.bitcast_double_to_i64(&arr_box);
        blk.and(I64, &arr_bits, crate::nanbox::POINTER_MASK_I64)
    };

    let is_len_bound = matches!(
        &matched.bound,
        perry_hir::Expr::PropertyGet { object, property, .. }
            if property == "length"
                && matches!(object.as_ref(), perry_hir::Expr::LocalGet(id) if *id == matched.array_id)
    );
    let (new_arr, bound_i32) = if is_len_bound {
        let bound_i32 = crate::expr::array_length::emit_array_length_i32(ctx, &arr_handle);
        let new_arr = match matched.value {
            NumericBulkFillValue::Const(value) => {
                let value_lit = crate::nanbox::double_literal(value);
                ctx.block().call(
                    I64,
                    "js_array_fill_f64_const_len_extend",
                    &[(I64, &arr_handle), (DOUBLE, &value_lit)],
                )
            }
            NumericBulkFillValue::Iota => ctx.block().call(
                I64,
                "js_array_fill_f64_iota_len_extend",
                &[(I64, &arr_handle)],
            ),
        };
        (new_arr, bound_i32)
    } else {
        let bound_i32 = match &matched.bound {
            perry_hir::Expr::Integer(n) if *n >= 0 && *n <= u32::MAX as i64 => n.to_string(),
            perry_hir::Expr::Number(n)
                if n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= u32::MAX as f64 =>
            {
                (*n as u32).to_string()
            }
            perry_hir::Expr::LocalGet(id) if ctx.integer_locals.contains(id) => {
                let bound_d = lower_expr(ctx, &matched.bound)?;
                let raw_i32 = ctx.block().fptosi(DOUBLE, &bound_d, I32);
                let positive = ctx.block().fcmp("ogt", &bound_d, "0.0");
                ctx.block().select(I1, &positive, I32, &raw_i32, "0")
            }
            _ => return Ok(false),
        };
        let new_arr = match matched.value {
            NumericBulkFillValue::Const(value) => {
                let value_lit = crate::nanbox::double_literal(value);
                ctx.block().call(
                    I64,
                    "js_array_fill_f64_const_extend",
                    &[(I64, &arr_handle), (I32, &bound_i32), (DOUBLE, &value_lit)],
                )
            }
            NumericBulkFillValue::Iota => ctx.block().call(
                I64,
                "js_array_fill_f64_iota_extend",
                &[(I64, &arr_handle), (I32, &bound_i32)],
            ),
        };
        (new_arr, bound_i32)
    };
    let new_box = nanbox_pointer_inline(ctx.block(), &new_arr);
    if crate::scope_env::access::write_back_boxed_local(ctx, matched.array_id, &new_box)? {
    } else if let Some(slot) = ctx.locals.get(&matched.array_id).cloned() {
        ctx.block().store(DOUBLE, &new_box, &slot);
    }
    if let Some(counter_slot) = ctx.locals.get(&matched.counter_id).cloned() {
        let bound_d = ctx.block().sitofp(I32, &bound_i32, DOUBLE);
        ctx.block().store(DOUBLE, &bound_d, &counter_slot);
    }
    if let Some(i32_slot) = ctx.i32_counter_slots.get(&matched.counter_id).cloned() {
        ctx.block().store(I32, &bound_i32, &i32_slot);
    }
    Ok(true)
}

/// Match the mixed-layout numeric-window shape
/// `for (let i = start; i < end; i++) arr[i] = arr[i] + constant`.
///
/// Number-typed arrays already use the raw-f64 versioned loop below. This
/// matcher is for `any[]` / `unknown[]`, where a pointer or string elsewhere
/// in the array clears the whole-array raw-layout bit even though the loop's
/// window remains purely numeric. The runtime helper performs a transactional
/// window validation before writing, so a wrong static hint simply falls back
/// to the ordinary loop with no partial effects.
fn match_numeric_range_add_loop(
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
        Expr::Integer(_) | Expr::Number(_) => NumericRangeAddBound::Explicit(bound_expr.clone()),
        Expr::LocalGet(bound_id)
            if *bound_id != counter_id
                && (ctx.locals.contains_key(bound_id)
                    || ctx.local_slot_reps.contains_key(bound_id)
                    || ctx.module_globals.contains_key(bound_id))
                && !(ctx.boxed_vars.contains(bound_id)
                    && !ctx.module_globals.contains_key(bound_id))
                && local_bound_is_loop_invariant(condition?, update, body, *bound_id) =>
        {
            NumericRangeAddBound::Explicit(bound_expr.clone())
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

fn lower_numeric_range_add_loop(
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
    let fallback_idx = ctx.new_block("numeric.range_add.fallback");
    let merge_idx = ctx.new_block("numeric.range_add.merge");
    let success_label = ctx.block_label(success_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block()
        .cond_br(&succeeded, &success_label, &fallback_label);

    ctx.current_block = success_idx;
    let final_counter = ctx.block().sitofp(I64, &result, DOUBLE);
    if let Some(slot) = ctx.locals.get(&matched.counter_id).cloned() {
        ctx.block().store(DOUBLE, &final_counter, &slot);
    }
    if let Some(slot) = ctx.i32_counter_slots.get(&matched.counter_id).cloned() {
        let final_i32 = ctx.block().trunc(I64, &result, I32);
        ctx.block().store(I32, &final_i32, &slot);
    }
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
            ctx.block().store(DOUBLE, &resume_d, &slot);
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

struct StridedTaggedFill {
    counter_id: u32,
    array_id: u32,
    bound: perry_hir::Expr,
    step: perry_hir::Expr,
    /// NaN-box bits of the stored constant, as an i64 literal string.
    value_bits: String,
}

/// Match `for (...; j < B; j = j + S) arr[j] = C;` where `C` is a boolean,
/// `null`, or `undefined` literal, `B`/`S` are integer literals or
/// loop-invariant plain locals, and nothing in the body writes any
/// participant. The kernel (`js_array_fill_range_strided_tagged`) validates
/// the actual receiver at run time — plain dense boxed array, no integrity
/// flags, no raw-f64 layout, no active incremental mark — and declines to
/// the ordinary loop otherwise with nothing stored.
///
/// Numbers are deliberately not matched: a numeric constant fill targets a
/// raw-f64-layout array in practice, and the kernel declines those (tag bits
/// stored into unboxed-double storage would be read back as doubles), so the
/// call would be a per-loop toll with no fast path behind it.
fn match_strided_tagged_fill_loop(
    ctx: &FnCtx<'_>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<StridedTaggedFill> {
    use perry_hir::{BinaryOp, CompareOp, Expr};
    if !ctx.pending_labels.is_empty() {
        return None;
    }

    let Some(Expr::Compare {
        op: CompareOp::Lt,
        left,
        right,
        ..
    }) = condition
    else {
        return None;
    };
    let Expr::LocalGet(counter_id) = left.as_ref() else {
        return None;
    };
    let counter_id = *counter_id;
    if ctx.boxed_vars.contains(&counter_id) || ctx.closure_captures.contains_key(&counter_id) {
        return None;
    }

    // An operand the kernel can take as an f64 argument: an i32-range integer
    // literal, or a plain loop-invariant local the body never writes.
    let invariant_operand = |e: &Expr| -> Option<Expr> {
        match e {
            Expr::Integer(v) if i32::try_from(*v).is_ok() => Some(e.clone()),
            Expr::LocalGet(id)
                if *id != counter_id
                    && !ctx.boxed_vars.contains(id)
                    && !ctx.closure_captures.contains_key(id)
                    && !stmts_mutate_local(body, *id) =>
            {
                Some(e.clone())
            }
            _ => None,
        }
    };
    let bound = invariant_operand(right)?;

    // Update: `j = j + S` (either operand order).
    let step = match update? {
        Expr::LocalSet(id, value) if *id == counter_id => match value.as_ref() {
            Expr::Binary {
                op: BinaryOp::Add,
                left,
                right,
                ..
            } => match (left.as_ref(), right.as_ref()) {
                (Expr::LocalGet(l), other) if *l == counter_id => invariant_operand(other)?,
                (other, Expr::LocalGet(r)) if *r == counter_id => invariant_operand(other)?,
                _ => return None,
            },
            _ => return None,
        },
        _ => return None,
    };
    if let Expr::Integer(v) = &step {
        if *v <= 0 {
            return None;
        }
    }

    // Body: exactly one store of a non-pointer constant at the counter.
    let [Stmt::Expr(store)] = body else {
        return None;
    };
    let (object, index, value) = match store {
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => (object.as_ref(), index.as_ref(), value.as_ref()),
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
            (target.as_ref(), key.as_ref(), value.as_ref())
        }
        _ => return None,
    };
    let Expr::LocalGet(array_id) = object else {
        return None;
    };
    let array_id = *array_id;
    if array_id == counter_id
        || ctx.boxed_vars.contains(&array_id)
        || ctx.closure_captures.contains_key(&array_id)
        || stmts_mutate_local(body, array_id)
    {
        return None;
    }
    if !matches!(index, Expr::LocalGet(id) if *id == counter_id) {
        return None;
    }
    let value_bits = match value {
        Expr::Bool(true) => crate::nanbox::TAG_TRUE_I64.to_string(),
        Expr::Bool(false) => crate::nanbox::TAG_FALSE_I64.to_string(),
        Expr::Null => crate::nanbox::TAG_NULL_I64.to_string(),
        Expr::Undefined => crate::nanbox::TAG_UNDEFINED_I64.to_string(),
        _ => return None,
    };

    Some(StridedTaggedFill {
        counter_id,
        array_id,
        bound,
        step,
        value_bits,
    })
}

/// Mirror of `lower_numeric_range_add_loop`'s two-outcome contract, without
/// the partial arm: a fill stores one constant everywhere, so the kernel
/// either completes the window (`>= 0`, the counter's exit value) or declines
/// with nothing stored (`-1`) and the ordinary loop runs from the counter's
/// current (start) value.
fn lower_strided_tagged_fill_loop(
    ctx: &mut FnCtx<'_>,
    matched: StridedTaggedFill,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.array_id))?;
    let start_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.counter_id))?;
    let end_box = lower_expr(ctx, &matched.bound)?;
    let step_box = lower_expr(ctx, &matched.step)?;
    let result = ctx.block().call(
        I64,
        "js_array_fill_range_strided_tagged",
        &[
            (DOUBLE, &arr_box),
            (DOUBLE, &start_box),
            (DOUBLE, &end_box),
            (DOUBLE, &step_box),
            (I64, &matched.value_bits),
        ],
    );
    let succeeded = ctx.block().icmp_sge(I64, &result, "0");
    let success_idx = ctx.new_block("strided_fill.success");
    let fallback_idx = ctx.new_block("strided_fill.fallback");
    let merge_idx = ctx.new_block("strided_fill.merge");
    let success_label = ctx.block_label(success_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block()
        .cond_br(&succeeded, &success_label, &fallback_label);

    ctx.current_block = success_idx;
    let final_counter = ctx.block().sitofp(I64, &result, DOUBLE);
    if let Some(slot) = ctx.locals.get(&matched.counter_id).cloned() {
        ctx.block().store(DOUBLE, &final_counter, &slot);
    }
    if let Some(slot) = ctx.i32_counter_slots.get(&matched.counter_id).cloned() {
        let final_i32 = ctx.block().trunc(I64, &result, I32);
        ctx.block().store(I32, &final_i32, &slot);
    }
    ctx.block().br(&merge_label);

    ctx.current_block = fallback_idx;
    lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        body,
        "for.strided_fill_fallback",
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }
    ctx.current_block = merge_idx;
    Ok(true)
}

/// Materialize the address half shared by packed clones and phase 3 ordinary
/// counted loops. The returned box is a precise root, while the handle slot is
/// refreshed from it after every fired loop poll.
pub(crate) fn create_poll_refreshed_receiver_cache(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
) -> Option<(String, String, String)> {
    let source_ref = if let Some(slot) = ctx.locals.get(&arr_id) {
        slot.clone()
    } else {
        // The descriptor re-reads `source_ref` after polls. An immutable-leaf
        // transfer binding has no single agent-correct address to re-read, so
        // it keeps the ordinary (unhoisted) route.
        if ctx.module_global_transfers.contains_key(&arr_id) {
            return None;
        }
        format!("@{}", ctx.module_globals.get(&arr_id)?)
    };
    let current = ctx.block().load(DOUBLE, &source_ref);
    let rooted_box_slot = ctx.func.alloca_entry(DOUBLE);
    let base_handle_slot = ctx.func.alloca_entry(I64);
    // `root_entry_alloca` hoists the bind into entry setup, so seed the cache
    // before that bind can make the collector dereference it. The later store
    // publishes the live receiver and the bind makes evacuation rewrite this
    // cache itself.
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    ctx.func
        .entry_allocas_push_store(DOUBLE, &undefined, &rooted_box_slot);
    ctx.block().store(DOUBLE, &current, &rooted_box_slot);
    crate::expr::root_entry_alloca(ctx, &rooted_box_slot);
    {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&current);
        let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        blk.store(I64, &handle, &base_handle_slot);
    }
    Some((rooted_box_slot, base_handle_slot, source_ref))
}

/// Attach a numeric-array validation to an ordinary counted loop. This is
/// intentionally narrower than the descriptor model: phase 3 targets the
/// numeric `arr[i]` shape whose guarded header chain dominates matmul-style
/// kernels. A false one-time guard keeps the established per-read fallback;
/// a true guard makes every exact bounded read a raw load from the refreshed
/// handle slot.
fn materialize_ordinary_counted_array_descriptor(
    ctx: &mut FnCtx<'_>,
    hoist: LengthHoist,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> bool {
    if ctx.receiver_descriptors.contains(hoist.arr_id)
        || !expr_has_numeric_pointer_free_array_layout(
            ctx,
            &perry_hir::Expr::LocalGet(hoist.arr_id),
        )
    {
        return false;
    }
    let Some(enders) = ordinary_counted_array_region_enders(ctx, hoist, update, body) else {
        return false;
    };
    let Some((rooted_box_slot, base_handle_slot, source_root)) =
        create_poll_refreshed_receiver_cache(ctx, hoist.arr_id)
    else {
        return false;
    };

    let feedback_site_id = emit_typed_feedback_register_site(
        ctx,
        TypedFeedbackKind::ArrayElement,
        "array[index].receiver_region",
        TypedFeedbackContract::numeric_array_get_index(),
    );
    let receiver = ctx.block().load(DOUBLE, &rooted_box_slot);
    let guard_i32 = ctx.block().call(
        I32,
        "js_typed_feedback_numeric_array_index_get_guard",
        &[
            (I64, &feedback_site_id),
            (DOUBLE, &receiver),
            // Receiver-only validation: the surrounding strict length bound
            // supplies the per-use index proof.
            (I32, "0"),
            (I32, "0"),
        ],
    );
    let valid_i1 = ctx.block().icmp_ne(I32, &guard_i32, "0");

    // The numeric guard is non-collecting, but it may verify/rewrite boxed
    // numeric slots into raw-f64 representation. Derive the cached handle
    // after that operation so the ordering is explicit in the IR contract.
    {
        let blk = ctx.block();
        let fresh = blk.load(DOUBLE, &rooted_box_slot);
        let bits = blk.bitcast_double_to_i64(&fresh);
        let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        blk.store(I64, &handle, &base_handle_slot);
    }

    ctx.receiver_descriptors
        .materialize_region_validated_array(
            hoist.arr_id,
            rooted_box_slot,
            base_handle_slot,
            source_root,
            crate::collectors::ReceiverArrayValidationKind::Numeric,
            valid_i1,
            &enders,
        )
        .expect("region analysis admitted only poll-refreshable boundaries")
}

/// Element-shape field access restrictions: property names with dedicated branches in the property-get/set
/// lowering dispatch ahead of the class-field diamond (`length` header loads,
/// `errors` runtime call, accessor-ish names, …). A tracked field must not
/// collide or the fast clone's access would lower through a different —
/// possibly calling — path, breaking the call-free guarantee.
pub(super) const ELEMENT_SHAPE_PROP_DENYLIST: &[&str] = &[
    "length",
    "errors",
    "size",
    "prototype",
    "constructor",
    "__proto__",
    "caller",
    "arguments",
    "name",
    "message",
    "stack",
    "toString",
    "valueOf",
];

/// Element-shape field access restrictions: class names with dedicated (builtin-flavored) branches in the
/// property lowering dispatch; a user class sharing one of these names could
/// be intercepted before the class-field diamond.
pub(super) const ELEMENT_SHAPE_CLASS_DENYLIST: &[&str] = &[
    "Headers",
    "URLPattern",
    "ClientRequest",
    "Agent",
    "Socket",
    "Server",
    "BlockList",
    "ReadableStream",
    "ReadableStreamDefaultReader",
    "WritableStream",
    "WritableStreamDefaultWriter",
    "URL",
    "URLSearchParams",
    "Function",
];

#[derive(Clone)]
enum ObjectArrayWriteNumber {
    /// #6812 (w12 key-table): `a % b` — admitted for INDEX expressions
    /// (integer-valued, non-negative dividend, constant positive divisor).
    Mod(Box<Self>, Box<Self>),
    OuterCounter,
    InnerCounter,
    Constant(f64),
    Add(Box<Self>, Box<Self>),
    Sub(Box<Self>, Box<Self>),
    Mul(Box<Self>, Box<Self>),
}

/// Keep the transactional clone small enough that unrolling does not turn a
/// compact hot loop into an instruction-cache liability. Four fields covers
/// the measured #6812 gap while preserving a fixed-size, allocation-free
/// preflight ABI.
const MAX_OBJECT_ARRAY_WRITE_FIELDS: usize = 4;
/// #6812 (w8): caps for the leading numeric-temp run. Substituting a temp
/// duplicates its tree at every use (`let b = a + a;` doubles per level), so
/// both the temp count and every parsed tree's node count are budgeted —
/// the range/emit walkers recurse over these trees and must stay on a
/// bounded stack for generated/inlined bodies of any size.
const MAX_OBJECT_ARRAY_WRITE_TEMPS: usize = 8;
const MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES: usize = 64;

/// #6812 (w12): integer-valuedness for INDEX expressions — counters are
/// integers, integer constants stay integers, and Add/Sub/Mul/Mod preserve
/// integrality over them, so a proven tree can drive a table lookup through
/// `fptosi` without truncation changing semantics.
fn object_array_write_number_integer_valued(root: &ObjectArrayWriteNumber) -> bool {
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        match node {
            ObjectArrayWriteNumber::OuterCounter | ObjectArrayWriteNumber::InnerCounter => {}
            ObjectArrayWriteNumber::Constant(c) => {
                // i64-EXACT, not merely integral: a huge double like 1e19
                // is integral but saturates in the `as i64` lowering, so
                // `1e19 % 4` would srem to 3 where JS evaluates 0 —
                // in-table but observably wrong. The round-trip test also
                // rejects the 2^63 boundary correctly.
                if !c.is_finite() || c.fract() != 0.0 || (*c as i64) as f64 != *c {
                    return false;
                }
            }
            ObjectArrayWriteNumber::Add(left, right)
            | ObjectArrayWriteNumber::Sub(left, right)
            | ObjectArrayWriteNumber::Mul(left, right)
            | ObjectArrayWriteNumber::Mod(left, right) => {
                work.push(left);
                work.push(right);
            }
        }
    }
    true
}

/// Iterative (explicit-worklist) node count with early exit past the cap, so
/// counting an oversized tree never recurses either.
fn object_array_write_number_node_count(root: &ObjectArrayWriteNumber) -> usize {
    let mut count = 0usize;
    let mut work = vec![root];
    while let Some(node) = work.pop() {
        count += 1;
        if count > MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES {
            return count;
        }
        match node {
            ObjectArrayWriteNumber::Add(left, right)
            | ObjectArrayWriteNumber::Sub(left, right)
            | ObjectArrayWriteNumber::Mul(left, right)
            | ObjectArrayWriteNumber::Mod(left, right) => {
                work.push(left);
                work.push(right);
            }
            ObjectArrayWriteNumber::OuterCounter
            | ObjectArrayWriteNumber::InnerCounter
            | ObjectArrayWriteNumber::Constant(_) => {}
        }
    }
    count
}

/// #6812 (w9): one (alias, temps, writes) group of a multi-group body.
/// Group 0 lives in the flat `ObjectArrayWriteLoop` fields (the peel and
/// dynamic-bound logic reference it); groups 1+ live in `extra_groups`.
struct ObjectArrayWriteGroup {
    array_id: u32,
    properties: Vec<String>,
    values: Vec<ObjectArrayWriteNumber>,
}

const MAX_OBJECT_ARRAY_WRITE_GROUPS: usize = 2;

/// #6812 (w12): a table-driven write lane — `o[K[idx]] = v` where `K` is a
/// loop-invariant local holding an array of strings and `idx` is an
/// integer-valued, range-proven index expression. The preflight guard
/// resolves EVERY table entry to a slot up front (reusing the numeric
/// guard's receiver validation); the nest indexes the resolved slot table.
struct KeyTableLane {
    table_id: u32,
    index: ObjectArrayWriteNumber,
    /// hi+1 of the proven index range: the guard requires the table to hold
    /// at least this many string entries (capped at 4 — the shared guard's
    /// lane width).
    required_len: u32,
}

struct ObjectArrayWriteLoop {
    outer_counter_id: u32,
    outer_start: i32,
    outer_bound: i32,
    inner_counter_id: u32,
    /// The fast loop may start inside the dense array. The range guard proves
    /// exactly `[inner_start, inner_bound)` before the raw clone runs.
    inner_start: i32,
    /// Constant inner bound, or — when `inner_bound_from_length` — the 16M
    /// ceiling used only by the finite-range proof (the runtime bound is the
    /// matched array's own length, resolved by the preflight guard).
    inner_bound: i32,
    /// #6812: `for (let i = 0; i < arr.length; i++)` over the SAME array the
    /// loop writes into. The guard receives a `u32::MAX` sentinel, validates
    /// the array first, resolves the scan length from the header (rejecting
    /// > 16M so the fast nest can never outrun the proven prefix), and the
    /// emitter loads the length register after guard-ok.
    inner_bound_from_length: bool,
    array_id: u32,
    properties: Vec<String>,
    values: Vec<ObjectArrayWriteNumber>,
    /// #6812 (w9): additional monomorphic groups over their own arrays —
    /// the inliner's output for a helper applied to parallel arrays. Each
    /// gets its own preflight guard call; the fast nest interleaves the
    /// groups' stores. Empty for the classic single-array body.
    extra_groups: Vec<ObjectArrayWriteGroup>,
    /// #6812 (w12): when set, the (single-group) body is exactly ONE
    /// table-driven write; `properties` is empty and `values[0]` holds the
    /// stored value expression.
    key_table: Option<KeyTableLane>,
}

fn match_nonnegative_constant_i32(expr: &perry_hir::Expr) -> Option<i32> {
    match expr {
        perry_hir::Expr::Integer(n) => i32::try_from(*n).ok().filter(|n| *n >= 0),
        perry_hir::Expr::Number(n)
            if n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= i32::MAX as f64 =>
        {
            Some(*n as i32)
        }
        _ => None,
    }
}

fn match_object_array_write_number(
    expr: &perry_hir::Expr,
    outer_counter_id: u32,
    inner_counter_id: u32,
    temps: &std::collections::HashMap<u32, ObjectArrayWriteNumber>,
) -> Option<ObjectArrayWriteNumber> {
    use perry_hir::{BinaryOp, Expr};
    match expr {
        Expr::LocalGet(id) if *id == outer_counter_id => Some(ObjectArrayWriteNumber::OuterCounter),
        Expr::LocalGet(id) if *id == inner_counter_id => Some(ObjectArrayWriteNumber::InnerCounter),
        // #6812 (w8): a body-local immutable numeric temp (`let x = r + i;`)
        // — the shape the call inliner leaves behind — substitutes its parsed
        // expression tree. Recomputation at each use is safe: the grammar
        // admits only pure numeric expressions over counters/constants/
        // earlier temps, and the finite-range proof runs on the substituted
        // tree exactly as if the user had written it inline.
        Expr::LocalGet(id) => temps.get(id).cloned(),
        Expr::Integer(n) if (-i64::from(i32::MAX)..=i64::from(i32::MAX)).contains(n) => {
            Some(ObjectArrayWriteNumber::Constant(*n as f64))
        }
        Expr::Number(n) if n.is_finite() => Some(ObjectArrayWriteNumber::Constant(*n)),
        Expr::Binary {
            op, left, right, ..
        } if matches!(
            op,
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Mod
        ) =>
        {
            let left =
                match_object_array_write_number(left, outer_counter_id, inner_counter_id, temps)?;
            let right =
                match_object_array_write_number(right, outer_counter_id, inner_counter_id, temps)?;
            Some(match op {
                BinaryOp::Mul => ObjectArrayWriteNumber::Mul(Box::new(left), Box::new(right)),
                BinaryOp::Add => ObjectArrayWriteNumber::Add(Box::new(left), Box::new(right)),
                BinaryOp::Mod => ObjectArrayWriteNumber::Mod(Box::new(left), Box::new(right)),
                _ => ObjectArrayWriteNumber::Sub(Box::new(left), Box::new(right)),
            })
        }
        _ => None,
    }
}

/// Prove that every intermediate result is a finite, unboxed IEEE-754 number
/// over the complete loop domain. Finite doubles have the same in-memory bits
/// in raw-f64 and ordinary NaN-boxed numeric object slots, which lets the
/// runtime preflight admit either typed representation without a per-store
/// layout helper. Rejecting overflow here is also necessary because a NaN
/// payload could otherwise alias one of Perry's boxed-value tags.
fn object_array_write_number_finite_range(
    expr: &ObjectArrayWriteNumber,
    outer_start: i32,
    outer_bound: i32,
    inner_start: i32,
    inner_bound: i32,
) -> Option<(f64, f64)> {
    let finite_range =
        |lo: f64, hi: f64| (lo.is_finite() && hi.is_finite() && lo <= hi).then_some((lo, hi));
    match expr {
        ObjectArrayWriteNumber::OuterCounter => {
            finite_range(outer_start as f64, (outer_bound - 1) as f64)
        }
        ObjectArrayWriteNumber::InnerCounter => {
            finite_range(inner_start as f64, (inner_bound - 1) as f64)
        }
        ObjectArrayWriteNumber::Constant(value) => finite_range(*value, *value),
        ObjectArrayWriteNumber::Add(left, right) => {
            let (left_lo, left_hi) = object_array_write_number_finite_range(
                left,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            let (right_lo, right_hi) = object_array_write_number_finite_range(
                right,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            finite_range(left_lo + right_lo, left_hi + right_hi)
        }
        ObjectArrayWriteNumber::Mul(left, right) => {
            let (left_lo, left_hi) = object_array_write_number_finite_range(
                left,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            let (right_lo, right_hi) = object_array_write_number_finite_range(
                right,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            let products = [
                left_lo * right_lo,
                left_lo * right_hi,
                left_hi * right_lo,
                left_hi * right_hi,
            ];
            let lo = products.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = products.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            finite_range(lo, hi)
        }
        ObjectArrayWriteNumber::Sub(left, right) => {
            let (left_lo, left_hi) = object_array_write_number_finite_range(
                left,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            let (right_lo, right_hi) = object_array_write_number_finite_range(
                right,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            finite_range(left_lo - right_hi, left_hi - right_lo)
        }
        // #6812 (w12 key-table): `a % b` with a proven-nonnegative dividend
        // and a constant positive divisor — the only form the matcher
        // admits for index expressions. Result range [0, c-1] is exact for
        // integer operands and conservative otherwise.
        ObjectArrayWriteNumber::Mod(left, right) => {
            let (left_lo, _left_hi) = object_array_write_number_finite_range(
                left,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            let (right_lo, right_hi) = object_array_write_number_finite_range(
                right,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            if left_lo < 0.0 || right_lo != right_hi || right_lo < 1.0 || right_lo.fract() != 0.0 {
                return None;
            }
            finite_range(0.0, right_lo - 1.0)
        }
    }
}

fn match_constant_counted_for(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
) -> Option<(u32, i32, i32)> {
    use perry_hir::{CompareOp, Expr, UpdateOp};
    let (counter_id, start) = match init? {
        Stmt::Let {
            id,
            init: Some(start),
            ..
        } => (*id, match_nonnegative_constant_i32_with_ctx(ctx, start)?),
        _ => return None,
    };
    let bound = match condition? {
        Expr::Compare {
            op: CompareOp::Lt,
            left,
            right,
            ..
        } if matches!(left.as_ref(), Expr::LocalGet(id) if *id == counter_id) => {
            match_nonnegative_constant_i32_with_ctx(ctx, right)?
        }
        _ => return None,
    };
    if !matches!(
        update?,
        Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } if *id == counter_id
    ) || start >= bound
    {
        return None;
    }
    Some((counter_id, start, bound))
}

fn match_nonnegative_constant_i32_with_ctx(ctx: &FnCtx<'_>, expr: &perry_hir::Expr) -> Option<i32> {
    match expr {
        perry_hir::Expr::LocalGet(id) => {
            let value = *ctx.const_number_locals.get(id)?;
            (value >= 0.0 && value <= i32::MAX as f64 && value.fract() == 0.0)
                .then_some(value as i32)
        }
        _ => match_nonnegative_constant_i32(expr),
    }
}

/// Match the bounded #6809/#6812 object-write micro shape. This is deliberately
/// a separate, much narrower proof than generic loop purity: the fast clone
/// has no side exits after its one runtime scan, so it may commit multiple
/// stores per iteration without a replay protocol.
fn match_object_array_write_loop(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<ObjectArrayWriteLoop> {
    use perry_hir::Expr;

    if !ctx.pending_labels.is_empty() {
        return None;
    }
    let (outer_counter_id, outer_start, outer_bound) =
        match_constant_counted_for(ctx, init, condition, update)?;
    let mut dyn_len_source: Option<u32> = None;
    let (inner_counter_id, inner_start, inner_bound, inner_body): (u32, i32, i32, &[Stmt]) =
        match body {
            [Stmt::For {
                init: inner_init,
                condition: inner_condition,
                update: inner_update,
                body: inner_body,
            }] => {
                if let Some((id, start, bound)) = match_constant_counted_for(
                    ctx,
                    inner_init.as_deref(),
                    inner_condition.as_ref(),
                    inner_update.as_ref(),
                ) {
                    (id, start, bound, inner_body.as_slice())
                } else {
                    // `for (let i = 0; i < xs.length; i++)` — the bound is the
                    // length of some local; required below to be the SAME
                    // array this loop writes into (which the matched body
                    // cannot mutate structurally: only field stores on the
                    // element alias are admitted).
                    use perry_hir::UpdateOp;
                    let (id, start) = match inner_init.as_deref()? {
                        Stmt::Let {
                            id,
                            init: Some(start),
                            ..
                        } => (*id, match_nonnegative_constant_i32_with_ctx(ctx, start)?),
                        _ => return None,
                    };
                    let len_source = match inner_condition.as_ref()? {
                        Expr::Compare {
                            op: perry_hir::CompareOp::Lt,
                            left,
                            right,
                            ..
                        } if matches!(left.as_ref(), Expr::LocalGet(l) if *l == id) => {
                            match right.as_ref() {
                                Expr::PropertyGet {
                                    object, property, ..
                                } if property == "length" => match object.as_ref() {
                                    Expr::LocalGet(src) => *src,
                                    _ => return None,
                                },
                                _ => return None,
                            }
                        }
                        _ => return None,
                    };
                    if !matches!(
                        inner_update.as_ref()?,
                        Expr::Update {
                            id: uid,
                            op: UpdateOp::Increment,
                            ..
                        } if *uid == id
                    ) {
                        return None;
                    }
                    dyn_len_source = Some(len_source);
                    // 16M is the guard's hard cap in sentinel mode, so it is
                    // a sound ceiling for the finite-range proof.
                    (id, start, 16_000_000, inner_body.as_slice())
                }
            }
            // `let i = 0; while (i < N) { …; i++ }` is the same counted loop
            // spelled differently. The store-shape constraints below admit
            // ONLY PutValueSet statements between the alias binding and the
            // trailing increment — no `continue` (which would skip a
            // while-loop's trailing increment but not a for-update) or other
            // control flow can be present in a matched body. The emitter
            // already finalizes both counter slots after the fast nest, so
            // the function-scoped `i` observes its post-loop value.
            [Stmt::Let {
                id: while_counter,
                init: Some(counter_init),
                ..
            }, Stmt::While {
                condition: while_cond,
                body: while_body,
            }] => {
                use perry_hir::{CompareOp, UpdateOp};
                let start = match_nonnegative_constant_i32_with_ctx(ctx, counter_init)?;
                let bound = match while_cond {
                    Expr::Compare {
                        op: CompareOp::Lt,
                        left,
                        right,
                        ..
                    } if matches!(left.as_ref(), Expr::LocalGet(id) if id == while_counter) => {
                        match_nonnegative_constant_i32_with_ctx(ctx, right)?
                    }
                    _ => return None,
                };
                let Some((last, head)) = while_body.split_last() else {
                    return None;
                };
                if !matches!(
                    last,
                    Stmt::Expr(Expr::Update {
                        id,
                        op: UpdateOp::Increment,
                        ..
                    }) if id == while_counter
                ) {
                    return None;
                }
                (*while_counter, start, bound, head)
            }
            _ => return None,
        };
    // A constant non-zero start can use the range preflight while retaining
    // absolute array indexes in the raw clone.
    if inner_start < 0
        || inner_start >= inner_bound
        || inner_bound > 16_000_000
        // A runtime length can be below the source start. In that case the
        // original loop leaves its counter at `start`, while the existing
        // fast completion path publishes `length`; keep that separate loop
        // dimension on the semantic path until completion uses max(start,
        // length).
        || (inner_start != 0 && dyn_len_source.is_some())
        || outer_counter_id == inner_counter_id
        || ctx.boxed_vars.contains(&outer_counter_id)
        || ctx.boxed_vars.contains(&inner_counter_id)
    {
        return None;
    }

    // #6812 (w9): the body is a SEQUENCE of up to
    // MAX_OBJECT_ARRAY_WRITE_GROUPS (alias, temps, writes) groups — the
    // shape the inliner produces for a write helper applied to parallel
    // arrays (`setC(objs[i], r + i); setC(objsB[i], r - i);`). Every group
    // is monomorphic on its own array; a `Let` whose init is `arr[i]`
    // starts the next group (a numeric-init `Let` is a temp). `let`
    // aliases qualify: each group's region admits only its temps and
    // PutValueSets on its alias, so reassignment is structurally
    // impossible; captures are excluded via `boxed_vars`.
    struct ParsedGroup {
        array_id: u32,
        properties: Vec<String>,
        values: Vec<ObjectArrayWriteNumber>,
    }
    fn alias_split<'a>(stmts: &'a [Stmt], inner_counter_id: u32) -> Option<(u32, u32, &'a [Stmt])> {
        let Some((
            Stmt::Let {
                id: alias_id,
                init:
                    Some(
                        Expr::IndexGet { object, index, .. }
                        | Expr::RegionOut { object, index, .. },
                    ),
                ..
            },
            tail,
        )) = stmts.split_first()
        else {
            return None;
        };
        let (Expr::LocalGet(array_id), Expr::LocalGet(index_id)) =
            (object.as_ref(), index.as_ref())
        else {
            return None;
        };
        if *index_id != inner_counter_id {
            return None;
        }
        Some((*alias_id, *array_id, tail))
    }

    let mut temps = std::collections::HashMap::new();
    let mut key_table: Option<KeyTableLane> = None;
    let mut groups: Vec<ParsedGroup> = Vec::new();
    let mut alias_ids: Vec<u32> = Vec::new();
    let mut array_ids: Vec<u32> = Vec::new();
    let mut rest: &[Stmt] = inner_body;
    while !rest.is_empty() {
        if groups.len() >= MAX_OBJECT_ARRAY_WRITE_GROUPS {
            return None;
        }
        let (alias_id, array_id, tail) = alias_split(rest, inner_counter_id)?;
        if array_id == outer_counter_id
            || array_id == inner_counter_id
            || array_id == alias_id
            || alias_ids.contains(&array_id)
            || array_ids.contains(&alias_id)
            || alias_ids.contains(&alias_id)
            || ctx.boxed_vars.contains(&array_id)
            || ctx.boxed_vars.contains(&alias_id)
            || ctx.module_globals.contains_key(&array_id)
            || !ctx.locals.contains_key(&array_id)
            || ctx.scalar_replaced.contains_key(&array_id)
            || ctx.pod_records.contains_key(&array_id)
            || temps.contains_key(&alias_id)
        {
            return None;
        }
        alias_ids.push(alias_id);
        array_ids.push(array_id);

        // #6812 (w8): a leading run of body-local immutable numeric temps
        // between the alias and the writes. Each temp's init must parse in
        // the pure-numeric grammar (over counters, constants, and earlier
        // temps); write values then resolve `LocalGet(temp)` by
        // substitution, so the emitter and the finite-range proof see the
        // trees the user could have written inline. A `Let` whose init is
        // the NEXT group's `arr[i]` alias ends the run instead (handled by
        // the store loop below rejecting it as a non-store only if no
        // stores were parsed). A captured (boxed) temp or one that fails
        // the grammar rejects the loop — statements are never skipped.
        let mut cursor = tail;
        while let Some((
            Stmt::Let {
                id: temp_id,
                mutable: false,
                init: Some(temp_init),
                ..
            },
            t2,
        )) = cursor.split_first()
        {
            if matches!(temp_init, Expr::IndexGet { .. } | Expr::RegionOut { .. }) {
                // Next group's alias — but a group needs >= 1 store first,
                // enforced below when the store loop parses nothing.
                break;
            }
            if ctx.boxed_vars.contains(temp_id) || temps.len() >= MAX_OBJECT_ARRAY_WRITE_TEMPS {
                return None;
            }
            let parsed = match_object_array_write_number(
                temp_init,
                outer_counter_id,
                inner_counter_id,
                &temps,
            )?;
            // Substitution can compound: `let b = a + a; let c = b + b;`
            // doubles the tree per level, so a size budget — not a
            // temp-count cap alone — keeps the recursive range/emit walkers
            // on bounded stacks.
            if object_array_write_number_node_count(&parsed) > MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES {
                return None;
            }
            temps.insert(*temp_id, parsed);
            cursor = t2;
        }

        let mut properties = Vec::new();
        let mut values = Vec::new();
        while let Some((Stmt::Expr(effect), t2)) = cursor.split_first() {
            let Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } = effect
            else {
                return None;
            };
            if !matches!(
                (target.as_ref(), receiver.as_ref()),
                (Expr::LocalGet(target_id), Expr::LocalGet(receiver_id))
                    if *target_id == alias_id && *receiver_id == alias_id
            ) {
                return None;
            }
            // #6812 (w12): `o[K[idx]] = v` — a table-driven lane. Only as
            // the SOLE store of the sole group (v1); recognized before the
            // static key forms and finalized after the loop.
            if let Expr::IndexGet {
                object: table_obj,
                index: table_idx,
                ..
            }
            | Expr::RegionOut {
                object: table_obj,
                index: table_idx,
                ..
            } = key.as_ref()
            {
                if let Expr::LocalGet(table_id) = table_obj.as_ref() {
                    if properties.is_empty()
                        && values.is_empty()
                        && groups.is_empty()
                        && key_table.is_none()
                        && t2.is_empty()
                        && dyn_len_source.is_none()
                        && *table_id != outer_counter_id
                        && *table_id != inner_counter_id
                        && *table_id != alias_id
                        && *table_id != array_id
                        && !ctx.boxed_vars.contains(table_id)
                        && !ctx.module_globals.contains_key(table_id)
                        && ctx.locals.contains_key(table_id)
                        && !ctx.scalar_replaced.contains_key(table_id)
                        && !ctx.pod_records.contains_key(table_id)
                    {
                        let idx = match_object_array_write_number(
                            table_idx,
                            outer_counter_id,
                            inner_counter_id,
                            &temps,
                        );
                        if let Some(idx) = idx {
                            if object_array_write_number_node_count(&idx)
                                <= MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES
                                && object_array_write_number_integer_valued(&idx)
                            {
                                if let Some((idx_lo, idx_hi)) =
                                    object_array_write_number_finite_range(
                                        &idx,
                                        outer_start,
                                        outer_bound,
                                        inner_start,
                                        inner_bound,
                                    )
                                {
                                    if idx_lo >= 0.0 && idx_hi <= 3.0 {
                                        let value = match_object_array_write_number(
                                            value,
                                            outer_counter_id,
                                            inner_counter_id,
                                            &temps,
                                        )?;
                                        if object_array_write_number_node_count(&value)
                                            > MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES
                                        {
                                            return None;
                                        }
                                        object_array_write_number_finite_range(
                                            &value,
                                            outer_start,
                                            outer_bound,
                                            inner_start,
                                            inner_bound,
                                        )?;
                                        key_table = Some(KeyTableLane {
                                            table_id: *table_id,
                                            index: idx,
                                            required_len: idx_hi as u32 + 1,
                                        });
                                        values.push(value);
                                        cursor = t2;
                                        continue;
                                    }
                                }
                            }
                        }
                        return None;
                    }
                }
                return None;
            }
            if key_table.is_some() {
                // v1: a table-driven lane must be the group's only store.
                return None;
            }
            let property = crate::expr::proxy_reflect::static_write_key(ctx, key.as_ref())?;
            let value =
                match_object_array_write_number(value, outer_counter_id, inner_counter_id, &temps)?;
            // Same size budget as the temps: a value combining several
            // substituted temps must still hand the recursive range/emit
            // walkers a bounded tree.
            if object_array_write_number_node_count(&value) > MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES {
                return None;
            }
            object_array_write_number_finite_range(
                &value,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            properties.push(property);
            values.push(value);
            if properties.len() > MAX_OBJECT_ARRAY_WRITE_FIELDS {
                return None;
            }
            cursor = t2;
        }
        if properties.is_empty() && key_table.is_none() {
            return None;
        }
        groups.push(ParsedGroup {
            array_id,
            properties,
            values,
        });
        rest = cursor;
    }
    if groups.is_empty() {
        return None;
    }
    // Dynamic bound: `i < xs.length` must read the SAME array being written,
    // and only the classic single-group body qualifies (the sentinel guard
    // resolves the scan length from ITS OWN array's header; a second group's
    // guard would resolve a different length).
    if let Some(len_source) = dyn_len_source {
        if groups.len() > 1 || len_source != groups[0].array_id {
            return None;
        }
    }

    // v1: a key-table lane is exclusive — single group, sole store. Its
    // wrapper currently exposes only the zero-based prefix guard; keep a
    // non-zero range on the ordinary dynamic-key path rather than scanning
    // receivers the generated loop never uses.
    if key_table.is_some()
        && (inner_start != 0 || groups.len() != 1 || !groups[0].properties.is_empty())
    {
        return None;
    }
    let first = groups.remove(0);
    Some(ObjectArrayWriteLoop {
        outer_counter_id,
        outer_start,
        outer_bound,
        inner_counter_id,
        inner_start,
        inner_bound,
        inner_bound_from_length: dyn_len_source.is_some(),
        array_id: first.array_id,
        properties: first.properties,
        values: first.values,
        key_table,
        extra_groups: groups
            .into_iter()
            .map(|g| ObjectArrayWriteGroup {
                array_id: g.array_id,
                properties: g.properties,
                values: g.values,
            })
            .collect(),
    })
}

/// #6812 (w12): integer-domain emission for INDEX expressions — every node
/// is integer-proven (`object_array_write_number_integer_valued`), so the
/// counters' native i32 registers drive i64 add/sub/mul/srem directly: no
/// float round-trip and, critically, no `frem` (which lowers to an fmod
/// LIBRARY CALL on AArch64 — ~10ns per element). `srem` equals JS `%` on
/// the proven domain (nonnegative dividend, positive divisor).
fn emit_object_array_write_index_i64(
    ctx: &mut FnCtx<'_>,
    expr: &ObjectArrayWriteNumber,
    outer_i32: &str,
    inner_i32: &str,
) -> String {
    match expr {
        ObjectArrayWriteNumber::OuterCounter => ctx.block().sext(I32, outer_i32, I64),
        ObjectArrayWriteNumber::InnerCounter => ctx.block().sext(I32, inner_i32, I64),
        ObjectArrayWriteNumber::Constant(c) => format!("{}", *c as i64),
        ObjectArrayWriteNumber::Add(l, r) => {
            let l = emit_object_array_write_index_i64(ctx, l, outer_i32, inner_i32);
            let r = emit_object_array_write_index_i64(ctx, r, outer_i32, inner_i32);
            ctx.block().add(I64, &l, &r)
        }
        ObjectArrayWriteNumber::Sub(l, r) => {
            let l = emit_object_array_write_index_i64(ctx, l, outer_i32, inner_i32);
            let r = emit_object_array_write_index_i64(ctx, r, outer_i32, inner_i32);
            ctx.block().sub(I64, &l, &r)
        }
        ObjectArrayWriteNumber::Mul(l, r) => {
            let l = emit_object_array_write_index_i64(ctx, l, outer_i32, inner_i32);
            let r = emit_object_array_write_index_i64(ctx, r, outer_i32, inner_i32);
            ctx.block().mul(I64, &l, &r)
        }
        ObjectArrayWriteNumber::Mod(l, r) => {
            let l = emit_object_array_write_index_i64(ctx, l, outer_i32, inner_i32);
            let r = emit_object_array_write_index_i64(ctx, r, outer_i32, inner_i32);
            ctx.block().srem(I64, &l, &r)
        }
    }
}

fn emit_object_array_write_number(
    ctx: &mut FnCtx<'_>,
    expr: &ObjectArrayWriteNumber,
    outer: &str,
    inner: &str,
) -> String {
    match expr {
        ObjectArrayWriteNumber::OuterCounter => outer.to_string(),
        ObjectArrayWriteNumber::InnerCounter => inner.to_string(),
        ObjectArrayWriteNumber::Constant(n) => crate::nanbox::double_literal(*n),
        ObjectArrayWriteNumber::Add(left, right) => {
            let left = emit_object_array_write_number(ctx, left, outer, inner);
            let right = emit_object_array_write_number(ctx, right, outer, inner);
            ctx.block().fadd(&left, &right)
        }
        ObjectArrayWriteNumber::Sub(left, right) => {
            let left = emit_object_array_write_number(ctx, left, outer, inner);
            let right = emit_object_array_write_number(ctx, right, outer, inner);
            ctx.block().fsub(&left, &right)
        }
        ObjectArrayWriteNumber::Mul(left, right) => {
            let left = emit_object_array_write_number(ctx, left, outer, inner);
            let right = emit_object_array_write_number(ctx, right, outer, inner);
            ctx.block().fmul(&left, &right)
        }
        ObjectArrayWriteNumber::Mod(left, right) => {
            let left = emit_object_array_write_number(ctx, left, outer, inner);
            let right = emit_object_array_write_number(ctx, right, outer, inner);
            // `frem` matches JS `%` for the finite, nonnegative-dividend,
            // positive-divisor domain the range proof admits.
            ctx.block().frem(&left, &right)
        }
    }
}

/// Whole-nest versioning for a dense array of same-shape objects.
///
/// The runtime helper validates every receiver and resolves all bounded slots
/// before the first store. The successful clone contains no calls,
/// allocations, barriers, or side exits, so all raw pointers remain valid for
/// the complete outer × inner nest. A failed proof enters the untouched
/// generic clone.
fn lower_object_array_write_versioned_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    let Some(mut matched) = match_object_array_write_loop(ctx, init, condition, update, body)
    else {
        return Ok(false);
    };

    // #6812 (w13): peel outer iteration #1 through the ordinary lowering
    // before versioning. A first-write loop (`o[7] = v` where "7" is a new
    // key) appends the key to every receiver — a shape transition — so a
    // preflight taken before any iteration rejects with "target key is
    // absent from the shared shape" and the ENTIRE nest runs generically.
    // The peeled round primes the shapes with exact source semantics; the
    // guard then proves the remaining [start+1, bound) rounds, which run in
    // the call-free clone. When the guard would have passed anyway the cost
    // is one ordinary outer round of a multi-round nest. The peel calls
    // `lower_for_after_init` directly, so it cannot re-enter this
    // versioning path. Non-zero starts use the range preflight below, so the
    // peel and the proof cover the same active receiver suffix.
    let mut peeled_init_stmt: Option<Stmt> = None;
    if matched.outer_start < matched.outer_bound {
        let Some(Stmt::Let {
            id,
            name,
            ty,
            mutable,
            ..
        }) = init
        else {
            // match_constant_counted_for only admits a Let-counted for;
            // defensive rather than unreachable.
            return Ok(false);
        };
        let peel_cond = perry_hir::Expr::Compare {
            byte_offset: 0, /*HPOS*/
            op: perry_hir::CompareOp::Lt,
            left: Box::new(perry_hir::Expr::LocalGet(*id)),
            right: Box::new(perry_hir::Expr::Integer(i64::from(matched.outer_start) + 1)),
        };
        lower_for_after_init(
            ctx,
            init,
            Some(&peel_cond),
            update,
            body,
            "for.object_array_write_peel",
        )?;
        matched.outer_start += 1;
        peeled_init_stmt = Some(Stmt::Let {
            byte_offset: 0, /*HPOS*/
            id: *id,
            name: name.clone(),
            ty: ty.clone(),
            mutable: *mutable,
            init: Some(perry_hir::Expr::Integer(i64::from(matched.outer_start))),
        });
    }
    // Both the guard-fail fallback and the fast nest must cover only the
    // un-peeled rounds.
    let init = peeled_init_stmt.as_ref().or(init);

    let slow_pre_idx = ctx.new_block("object_array_write.loop.slow.preheader");
    let merge_idx = ctx.new_block("object_array_write.loop.merge");
    let slow_pre_label = ctx.block_label(slow_pre_idx);
    let merge_label = ctx.block_label(merge_idx);

    let array_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.array_id))?;
    let mut key_boxes = Vec::with_capacity(MAX_OBJECT_ARRAY_WRITE_FIELDS);
    for property in &matched.properties {
        let key_idx = ctx.strings.intern(property);
        let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        key_boxes.push(ctx.block().load(DOUBLE, &key_global));
    }
    let zero = crate::nanbox::double_literal(0.0);
    while key_boxes.len() < MAX_OBJECT_ARRAY_WRITE_FIELDS {
        key_boxes.push(zero.clone());
    }
    let field_count = matched.properties.len().to_string();
    // Dynamic-bound loops pass the u32::MAX sentinel: the guard validates the
    // array FIRST, then resolves the scan length from its header (rejecting
    // > 16M), so the fast nest can never outrun the proven prefix.
    let inner_bound = if matched.inner_bound_from_length {
        u32::MAX.to_string()
    } else {
        matched.inner_bound.to_string()
    };
    // #6812 (w12): the table-driven lane resolves its slots through the
    // key-table wrapper into a stack table; the classic form keeps the
    // packed-lane guard. Either result funnels into the same nonzero
    // guard-ok test (the wrapper's i32 is zext'd).
    let mut keytable_state: Option<(String, String)> = None; // (out_alloca, required_len)
    let packed_slots = if let Some(kt) = &matched.key_table {
        let table_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(kt.table_id))?;
        let out_alloca = ctx.func.alloca_entry_array(I64, 4);
        let required_len = kt.required_len.to_string();
        ctx.pending_declares.push((
            "js_object_array_keytable_write_guard".to_string(),
            I32,
            vec![DOUBLE, DOUBLE, I32, I32, crate::types::PTR],
        ));
        let ret = ctx.block().call(
            I32,
            "js_object_array_keytable_write_guard",
            &[
                (DOUBLE, &array_box),
                (DOUBLE, &table_box),
                (I32, &required_len),
                (I32, &inner_bound),
                (crate::types::PTR, &out_alloca),
            ],
        );
        keytable_state = Some((out_alloca, required_len));
        ctx.block().zext(I32, &ret, I64)
    } else {
        let blk = ctx.block();
        if matched.inner_start == 0 {
            blk.call(
                I64,
                "js_object_array_numeric_write_guard",
                &[
                    (DOUBLE, &array_box),
                    (DOUBLE, &key_boxes[0]),
                    (DOUBLE, &key_boxes[1]),
                    (DOUBLE, &key_boxes[2]),
                    (DOUBLE, &key_boxes[3]),
                    (I32, &field_count),
                    (I32, &inner_bound),
                ],
            )
        } else {
            let inner_start = matched.inner_start.to_string();
            blk.call(
                I64,
                "js_object_array_numeric_write_range_guard",
                &[
                    (DOUBLE, &array_box),
                    (DOUBLE, &key_boxes[0]),
                    (DOUBLE, &key_boxes[1]),
                    (DOUBLE, &key_boxes[2]),
                    (DOUBLE, &key_boxes[3]),
                    (I32, &field_count),
                    (I32, &inner_start),
                    (I32, &inner_bound),
                ],
            )
        }
    };
    // #6812 (w9): one preflight guard call per extra group — each group is
    // monomorphic on its own array, so the single-shape guard applies
    // verbatim. Multi-group bodies are constant-bound (the matcher rejects
    // dynamic-length multi-group), so the same inner_bound literal is
    // correct for every call.
    let mut extra_guards: Vec<(String, String)> = Vec::new();
    for group in &matched.extra_groups {
        let g_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(group.array_id))?;
        let mut g_keys = Vec::with_capacity(MAX_OBJECT_ARRAY_WRITE_FIELDS);
        for property in &group.properties {
            let key_idx = ctx.strings.intern(property);
            let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
            g_keys.push(ctx.block().load(DOUBLE, &key_global));
        }
        while g_keys.len() < MAX_OBJECT_ARRAY_WRITE_FIELDS {
            g_keys.push(zero.clone());
        }
        let g_field_count = group.properties.len().to_string();
        let g_packed = {
            let blk = ctx.block();
            if matched.inner_start == 0 {
                blk.call(
                    I64,
                    "js_object_array_numeric_write_guard",
                    &[
                        (DOUBLE, &g_box),
                        (DOUBLE, &g_keys[0]),
                        (DOUBLE, &g_keys[1]),
                        (DOUBLE, &g_keys[2]),
                        (DOUBLE, &g_keys[3]),
                        (I32, &g_field_count),
                        (I32, &inner_bound),
                    ],
                )
            } else {
                let inner_start = matched.inner_start.to_string();
                blk.call(
                    I64,
                    "js_object_array_numeric_write_range_guard",
                    &[
                        (DOUBLE, &g_box),
                        (DOUBLE, &g_keys[0]),
                        (DOUBLE, &g_keys[1]),
                        (DOUBLE, &g_keys[2]),
                        (DOUBLE, &g_keys[3]),
                        (I32, &g_field_count),
                        (I32, &inner_start),
                        (I32, &inner_bound),
                    ],
                )
            }
        };
        extra_guards.push((g_packed, g_box));
    }
    let preheader_idx = ctx.current_block;

    // Emit the fallback first. Besides preserving the original semantics, this
    // creates the ordinary local slots for the nested counter, allowing the
    // fast completion block to synchronize loop variables before the merge.
    ctx.current_block = slow_pre_idx;
    lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        body,
        "for.object_array_write_slow",
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    let fast_entry_idx = ctx.new_block("object_array_write.loop.fast.entry");
    let fast_outer_cond_idx = ctx.new_block("object_array_write.loop.fast.outer.cond");
    let fast_inner_pre_idx = ctx.new_block("object_array_write.loop.fast.inner.preheader");
    let fast_inner_cond_idx = ctx.new_block("object_array_write.loop.fast.inner.cond");
    let fast_inner_body_idx = ctx.new_block("object_array_write.loop.fast.inner.body");
    // #6812 spill lanes: the per-lane store chain ends in a `done` block, so
    // the inner back-edge needs a dedicated latch — the counter phi must
    // name its true predecessor.
    let fast_inner_latch_idx = ctx.new_block("object_array_write.loop.fast.inner.latch");
    let fast_inner_exit_idx = ctx.new_block("object_array_write.loop.fast.inner.exit");
    let fast_done_idx = ctx.new_block("object_array_write.loop.fast.done");
    let fast_entry_label = ctx.block_label(fast_entry_idx);
    let fast_outer_cond_label = ctx.block_label(fast_outer_cond_idx);
    let fast_inner_pre_label = ctx.block_label(fast_inner_pre_idx);
    let fast_inner_cond_label = ctx.block_label(fast_inner_cond_idx);
    let fast_inner_body_label = ctx.block_label(fast_inner_body_idx);
    let fast_inner_latch_label = ctx.block_label(fast_inner_latch_idx);
    let fast_inner_exit_label = ctx.block_label(fast_inner_exit_idx);
    let fast_done_label = ctx.block_label(fast_done_idx);

    let (slots, array_ptr) = {
        let blk = ctx
            .func
            .block_mut(preheader_idx)
            .expect("object-array preheader block must exist");
        let mut slots = Vec::with_capacity(matched.values.len());
        let decode_lanes = if matched.key_table.is_some() {
            0
        } else {
            matched.values.len()
        };
        for index in 0..decode_lanes {
            let shifted = if index == 0 {
                packed_slots.clone()
            } else {
                blk.lshr(I64, &packed_slots, &(index * 16).to_string())
            };
            let encoded = blk.and(I64, &shifted, "65535");
            // #6812 spill lanes: bit 15 of a lane means the store goes
            // through the object-owned spill buffer (obj → meta → buffer);
            // the low 15 bits carry slot + 1 (find_slot caps slots at 4096,
            // so the +1 packing can never carry into the flag).
            let spill_flag = blk.and(I64, &encoded, "32768");
            let low = blk.and(I64, &encoded, "32767");
            slots.push((blk.sub(I64, &low, "1"), spill_flag));
        }
        let array_bits = blk.bitcast_double_to_i64(&array_box);
        let array_handle = blk.and(I64, &array_bits, crate::nanbox::POINTER_MASK_I64);
        let array_ptr = blk.inttoptr(I64, &array_handle);
        (slots, array_ptr)
    };
    // #6812 (w9): lane decode + array pointer per extra group, same scheme.
    let mut extra_lanes: Vec<(Vec<(String, String)>, String)> = Vec::new();
    for (group, (g_packed, g_box)) in matched.extra_groups.iter().zip(&extra_guards) {
        let blk = ctx
            .func
            .block_mut(preheader_idx)
            .expect("object-array preheader block must exist");
        let mut g_slots = Vec::with_capacity(group.values.len());
        for index in 0..group.values.len() {
            let shifted = if index == 0 {
                g_packed.clone()
            } else {
                blk.lshr(I64, g_packed, &(index * 16).to_string())
            };
            let encoded = blk.and(I64, &shifted, "65535");
            let spill_flag = blk.and(I64, &encoded, "32768");
            let low = blk.and(I64, &encoded, "32767");
            g_slots.push((blk.sub(I64, &low, "1"), spill_flag));
        }
        let g_bits = blk.bitcast_double_to_i64(g_box);
        let g_handle = blk.and(I64, &g_bits, crate::nanbox::POINTER_MASK_I64);
        let g_ptr = blk.inttoptr(I64, &g_handle);
        extra_lanes.push((g_slots, g_ptr));
    }

    let fast_scan_start = fast_entry_idx;
    let (outer_next, inner_next) = {
        let blk = ctx
            .func
            .block_mut(preheader_idx)
            .expect("object-array preheader block must exist");
        (blk.fresh_reg(), blk.fresh_reg())
    };
    // Guard-ok entry: the array is proven live/dense here, so a length load
    // is safe. Constant-bound loops use the compile-time bound unchanged.
    ctx.current_block = fast_entry_idx;
    let inner_bound_operand = if matched.inner_bound_from_length {
        let bits = ctx.block().bitcast_double_to_i64(&array_box);
        let handle = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        let len_ptr = ctx.block().inttoptr(I64, &handle);
        ctx.block().load(I32, &len_ptr)
    } else {
        matched.inner_bound.to_string()
    };
    ctx.block().br(&fast_outer_cond_label);

    ctx.current_block = fast_outer_cond_idx;
    let outer = ctx.block().phi(
        I32,
        &[
            (&matched.outer_start.to_string(), &fast_entry_label),
            (&outer_next, &fast_inner_exit_label),
        ],
    );
    let outer_double = ctx.block().sitofp(I32, &outer, DOUBLE);
    let outer_more = ctx
        .block()
        .icmp_slt(I32, &outer, &matched.outer_bound.to_string());
    ctx.block()
        .cond_br(&outer_more, &fast_inner_pre_label, &fast_done_label);

    ctx.current_block = fast_inner_pre_idx;
    ctx.block().br(&fast_inner_cond_label);

    ctx.current_block = fast_inner_cond_idx;
    let inner = ctx.block().phi(
        I32,
        &[
            (&matched.inner_start.to_string(), &fast_inner_pre_label),
            (&inner_next, &fast_inner_latch_label),
        ],
    );
    let inner_more = ctx.block().icmp_slt(I32, &inner, &inner_bound_operand);
    ctx.block()
        .cond_br(&inner_more, &fast_inner_body_label, &fast_inner_exit_label);

    ctx.current_block = fast_inner_body_idx;
    let inner_double = ctx.block().sitofp(I32, &inner, DOUBLE);
    // #6812 (w9): interleave every group's stores in the shared inner body —
    // each group loads ITS array's element and stores its own proven lanes.
    let group_plans: Vec<(
        &Vec<(String, String)>,
        &String,
        &Vec<ObjectArrayWriteNumber>,
    )> = {
        let mut plans = vec![(&slots, &array_ptr, &matched.values)];
        for ((g_slots, g_ptr), group) in extra_lanes.iter().zip(&matched.extra_groups) {
            plans.push((g_slots, g_ptr, &group.values));
        }
        plans
    };
    let object_header_size =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, matched.form());
    // Address inline slots in bytes. #8047 makes both layouts 16 bytes, while
    // retaining this target-derived form prevents future silent truncation.
    let header_bytes = object_header_size.to_string();
    // `meta` is the LAST ObjectHeader field (a documented invariant of the
    // header layout): a POINTER-WIDTH field at byte offset
    // (header_size - pointer_size). On ILP32 (arm64_32) the header is 16
    // bytes with a 4-byte `meta` at offset 12 — neither 8-byte-word-indexable
    // nor i64-loadable — so the spill path addresses it by BYTE offset and
    // loads pointer-width, mirroring the `new.rs` allocator's meta store.
    let meta_ptr_size: u64 = if crate::target_layout::target_is_ilp32(ctx.target_triple) {
        4
    } else {
        8
    };
    let meta_byte_off = (object_header_size - meta_ptr_size).to_string();
    let meta_load_ty = if meta_ptr_size == 4 { I32 } else { I64 };
    // #6812 (w12): the table-driven lane loads its slot from the guard's
    // resolved table (index expression is range-proven < required_len, so
    // no bounds check), then reuses the same inline/spill store shape as a
    // compile-time lane — with runtime slot/flag registers.
    if let (Some(kt), Some((out_alloca, _))) = (&matched.key_table, &keytable_state) {
        let object_ptr = {
            let blk = ctx.block();
            let inner_i64 = blk.sext(I32, &inner, I64);
            let handle = blk.ptrtoint(&array_ptr, I64);
            let elements = blk.array_elements_addr(&handle);
            let elements_ptr = blk.inttoptr(I64, &elements);
            let element_ptr = blk.gep_inbounds(I64, &elements_ptr, &[(I64, &inner_i64)]);
            let object_box = blk.load(DOUBLE, &element_ptr);
            let object_bits = blk.bitcast_double_to_i64(&object_box);
            let object_handle = blk.and(I64, &object_bits, crate::nanbox::POINTER_MASK_I64);
            blk.inttoptr(I64, &object_handle)
        };
        let value =
            emit_object_array_write_number(ctx, &matched.values[0], &outer_double, &inner_double);
        let idx_i64 = emit_object_array_write_index_i64(ctx, &kt.index, &outer, &inner);
        let (lane, spill_flag, slot) = {
            let blk = ctx.block();
            let lane_ptr = blk.gep(I64, out_alloca, &[(I64, &idx_i64)]);
            let lane = blk.load(I64, &lane_ptr);
            let spill_flag = blk.and(I64, &lane, "32768");
            let low = blk.and(I64, &lane, "32767");
            let slot = blk.sub(I64, &low, "1");
            (lane, spill_flag, slot)
        };
        let _ = lane;
        let spill_idx = ctx.new_block("object_array_write.loop.fast.store.keytable.spill");
        let inline_idx = ctx.new_block("object_array_write.loop.fast.store.keytable.inline");
        let done_idx = ctx.new_block("object_array_write.loop.fast.store.keytable.done");
        let spill_label = ctx.block_label(spill_idx);
        let inline_label = ctx.block_label(inline_idx);
        let done_label = ctx.block_label(done_idx);
        let is_spill = ctx.block().icmp_ne(I64, &spill_flag, "0");
        ctx.block().cond_br(&is_spill, &spill_label, &inline_label);

        ctx.current_block = inline_idx;
        let field_ptr = {
            let blk = ctx.block();
            let slot_bytes = blk.shl(I64, &slot, "3");
            let field_off = blk.add(I64, &slot_bytes, &header_bytes);
            blk.gep_inbounds(I8, &object_ptr, &[(I64, &field_off)])
        };
        // GC_STORE_AUDIT(POINTER_FREE): finite numeric values only, proven
        // by the entry guard's range analysis.
        ctx.block().store(DOUBLE, &value, &field_ptr);
        ctx.block().br(&done_label);

        ctx.current_block = spill_idx;
        {
            let blk = ctx.block();
            let meta_slot_ptr = blk.gep(I8, &object_ptr, &[(I64, &meta_byte_off)]);
            let meta_loaded = blk.load(meta_load_ty, &meta_slot_ptr);
            let meta_i64 = if meta_ptr_size == 4 {
                blk.zext(I32, &meta_loaded, I64)
            } else {
                meta_loaded
            };
            let meta_ptr = blk.inttoptr(I64, &meta_i64);
            let spill_slot_ptr = blk.gep_inbounds(I64, &meta_ptr, &[(I64, "4")]);
            let spill_i64 = blk.load(I64, &spill_slot_ptr);
            let spill_ptr = blk.inttoptr(I64, &spill_i64);
            let elem_word = blk.add(I64, &slot, "1");
            let elem_ptr = blk.gep_inbounds(I64, &spill_ptr, &[(I64, &elem_word)]);
            // GC_STORE_AUDIT(POINTER_FREE): as above — numeric bits into a
            // guard-proven live spill slot.
            blk.store(DOUBLE, &value, &elem_ptr);
        }
        ctx.block().br(&done_label);
        ctx.current_block = done_idx;
    }
    for (group_index, (g_slots, g_array_ptr, g_values)) in group_plans.iter().enumerate() {
        let object_ptr = {
            let blk = ctx.block();
            let inner_i64 = blk.sext(I32, &inner, I64);
            let handle = blk.ptrtoint(g_array_ptr, I64);
            let elements = blk.array_elements_addr(&handle);
            let elements_ptr = blk.inttoptr(I64, &elements);
            let element_ptr = blk.gep_inbounds(I64, &elements_ptr, &[(I64, &inner_i64)]);
            let object_box = blk.load(DOUBLE, &element_ptr);
            let object_bits = blk.bitcast_double_to_i64(&object_box);
            let object_handle = blk.and(I64, &object_bits, crate::nanbox::POINTER_MASK_I64);
            blk.inttoptr(I64, &object_handle)
        };
        for (lane_index, ((slot, spill_flag), value)) in
            g_slots.iter().zip(g_values.iter()).enumerate()
        {
            let value = emit_object_array_write_number(ctx, value, &outer_double, &inner_double);
            // #6812 spill lanes: the guard proved every receiver holds this
            // lane's slot on the SAME side (inline vs spill), so the flag is
            // loop-invariant — LLVM unswitches the branch out of the nest. Both
            // paths remain call-free raw stores, preserving the guard's no-GC
            // interval.
            let spill_idx = ctx.new_block(&format!(
                "object_array_write.loop.fast.store.spill.{group_index}.{lane_index}"
            ));
            let inline_idx = ctx.new_block(&format!(
                "object_array_write.loop.fast.store.inline.{group_index}.{lane_index}"
            ));
            let done_idx = ctx.new_block(&format!(
                "object_array_write.loop.fast.store.done.{group_index}.{lane_index}"
            ));
            let spill_label = ctx.block_label(spill_idx);
            let inline_label = ctx.block_label(inline_idx);
            let done_label = ctx.block_label(done_idx);
            let is_spill = ctx.block().icmp_ne(I64, spill_flag, "0");
            ctx.block().cond_br(&is_spill, &spill_label, &inline_label);

            ctx.current_block = inline_idx;
            let field_ptr = {
                let blk = ctx.block();
                let slot_bytes = blk.shl(I64, slot, "3");
                let field_off = blk.add(I64, &slot_bytes, &header_bytes);
                blk.gep_inbounds(I8, &object_ptr, &[(I64, &field_off)])
            };
            // GC_STORE_AUDIT(POINTER_FREE): the versioned loop emits only numeric
            // values into fields proven numeric by the entry guard.
            ctx.block().store(DOUBLE, &value, &field_ptr);
            ctx.block().br(&done_label);

            ctx.current_block = spill_idx;
            {
                let blk = ctx.block();
                let meta_slot_ptr = blk.gep(I8, &object_ptr, &[(I64, &meta_byte_off)]);
                let meta_loaded = blk.load(meta_load_ty, &meta_slot_ptr);
                let meta_i64 = if meta_ptr_size == 4 {
                    blk.zext(I32, &meta_loaded, I64)
                } else {
                    meta_loaded
                };
                let meta_ptr = blk.inttoptr(I64, &meta_i64);
                // ObjectMeta layout word 4 = `spill`; buffer elements start one
                // word past the 8-byte ArrayHeader. Both offsets are locked by
                // const assertions next to the runtime structs
                // (perry-runtime/src/object/mod.rs, #6812 spill lanes).
                let spill_slot_ptr = blk.gep_inbounds(I64, &meta_ptr, &[(I64, "4")]);
                let spill_i64 = blk.load(I64, &spill_slot_ptr);
                let spill_ptr = blk.inttoptr(I64, &spill_i64);
                let elem_word = blk.add(I64, slot, "1");
                let elem_ptr = blk.gep_inbounds(I64, &spill_ptr, &[(I64, &elem_word)]);
                // GC_STORE_AUDIT(POINTER_FREE): finite numeric bits into a
                // guard-proven live spill slot; numbers create no references,
                // so no barrier or layout note is needed (same argument as the
                // inline lane above).
                blk.store(DOUBLE, &value, &elem_ptr);
            }
            ctx.block().br(&done_label);

            ctx.current_block = done_idx;
        }
    }
    ctx.block().br(&fast_inner_latch_label);
    ctx.current_block = fast_inner_latch_idx;
    ctx.block()
        .emit_raw(format!("{} = add i32 {}, 1", inner_next, inner));
    ctx.block().br(&fast_inner_cond_label);

    ctx.current_block = fast_inner_exit_idx;
    ctx.block()
        .emit_raw(format!("{} = add i32 {}, 1", outer_next, outer));
    ctx.block().br(&fast_outer_cond_label);

    // Keep the ordinary counter slots coherent on the fast edge. The values
    // are normally block-scoped, but this also preserves transformed `var`
    // cases and future HIR consumers without adding work inside either loop.
    ctx.current_block = fast_done_idx;
    let inner_final: String = if matched.inner_bound_from_length {
        // Dynamic bound: the post-loop counter value is the length register
        // (fast_done is dominated by fast_entry, so it is in scope).
        inner_bound_operand.clone()
    } else {
        matched.inner_bound.to_string()
    };
    for (id, final_i32) in [
        (matched.outer_counter_id, matched.outer_bound.to_string()),
        (matched.inner_counter_id, inner_final),
    ] {
        if let Some(slot) = ctx.locals.get(&id).cloned() {
            let value = ctx.block().sitofp(I32, &final_i32, DOUBLE);
            ctx.block().store(DOUBLE, &value, &slot);
        }
        if let Some(slot) = ctx.i32_counter_slots.get(&id).cloned() {
            ctx.block().store(I32, &final_i32, &slot);
        }
    }
    ctx.block().br(&merge_label);

    let fast_call_free = (fast_scan_start..ctx.func.num_blocks())
        .all(|idx| !ctx.func.blocks()[idx].contains_gc_unsafe_call());
    if !fast_call_free {
        // Reached when the matcher ADMITTED the loop but an emitted block in
        // the clone carries a call, so the clone is built and never entered.
        // That is invisible from the matcher's own rejection reasons, which is
        // why it gets its own trace line.
        let _ = packed_loop_reject("fast_clone_not_call_free");
    }
    ctx.current_block = preheader_idx;
    let mut guard_ok = ctx.block().icmp_ne(I64, &packed_slots, "0");
    for (g_packed, _) in &extra_guards {
        let g_ok = ctx.block().icmp_ne(I64, g_packed, "0");
        guard_ok = ctx.block().and(I1, &guard_ok, &g_ok);
    }
    if fast_call_free {
        ctx.block()
            .cond_br(&guard_ok, &fast_entry_label, &slow_pre_label);
    } else {
        ctx.block().br(&slow_pre_label);
    }

    ctx.current_block = merge_idx;
    Ok(true)
}

/// For-loop lowering: classic init / cond / body / update / exit CFG.
///
/// ```text
///   <current>:
///     <init>
///     br cond
///   for.cond:
///     <condition>          ; if missing, treat as `true` (infinite loop)
///     fcmp one cond, 0.0
///     br i1, body, exit
///   for.body:
///     <body>
///     br update            ; if not already terminated
///   for.update:
///     <update>
///     br cond              ; if not already terminated
///   for.exit:
///     <continues here>
/// ```
///
/// Phase 2.1 does not support `break` / `continue`. The body must fall
/// through to update; otherwise codegen produces dead code that LLVM will
/// reject. We don't yet pass the loop's break/continue targets through
/// FnCtx — that lands when we need it.
pub(crate) fn lower_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    if let Some(Stmt::Let { id, .. }) = init {
        if ctx.native_facts.overflow_exit_counters().contains(id) {
            return lower_overflow_exit_for(ctx, init, condition, update, body);
        }
    }
    // Init runs once in the current block. A `let i = 0` here adds `i` to
    // ctx.locals, which the body can then load via LocalGet.
    if let Some(init_stmt) = init {
        lower_stmt(ctx, init_stmt)?;
    }
    // PR-D: the element bases this loop holds (`stmt::field_base`).
    let controls: Vec<&perry_hir::Expr> = condition.into_iter().chain(update).collect();
    let based = super::field_base::begin(ctx, condition, &controls, body)?;
    let lowered = lower_for_after_bases(ctx, init, condition, update, body);
    super::field_base::end(ctx, based);
    lowered
}

fn lower_for_after_bases(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    if iterator_record::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // The record already merges the indexed and protocol values before one
    // body. Regional clones here would split that body again and add a
    // learned receiver guard to a compiler-owned traversal boundary.
    if crate::array_record_stack::fused_condition(ctx, condition) {
        return lower_for_after_init(ctx, init, condition, update, body, "for");
    }
    lower_for_tiers(ctx, init, condition, update, body)
}

/// `lower_for` after its init: every counted-loop tier, then the plain loop.
pub(super) fn lower_for_tiers(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    // I32 at rest: the tiers below read element words raw; a loop with an
    // at-rest site keeps only the counter tiers (`expr::rest_elems`).
    let controls: Vec<&perry_hir::Expr> = condition.into_iter().chain(update).collect();
    if crate::expr::rest_elems::in_loop(ctx, &controls, body) {
        return lower_static_counter_versioned(ctx, init, condition, update, body, &mut |ctx| {
            match i32_counter::lower(ctx, init, condition, update, body)? {
                true => Ok(()),
                false => lower_for_after_init(ctx, init, condition, update, body, "for"),
            }
        });
    }
    // A byte loop over a Buffer/Uint8Array parameter whose body cannot run
    // JS: one receiver admission proves the whole loop (`byte_view_loop`).
    if super::byte_view_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // #9160: `sum += strings[maskedIndex].length`. A one-time receiver,
    // window, element-tag, and accumulator check admits a clone whose array
    // access is a raw boxed-slot load and whose length dispatch is SSO/heap
    // only. The ordinary loop below remains the semantic fallback.
    if super::string_length_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // #6809/#6812: validate a dense, same-shape object array once and run a
    // bounded one-to-four-field numeric write nest without receiver/shape
    // guards or runtime calls in either hot loop.
    if lower_object_array_write_versioned_for(ctx, init, condition, update, body)? {
        return Ok(());
    }

    if let Some(matched) = match_numeric_bulk_fill_loop(ctx, init, condition, update, body) {
        if lower_numeric_bulk_fill_loop(ctx, matched)? {
            return Ok(());
        }
    }

    if let Some(matched) = match_numeric_range_add_loop(ctx, init, condition, update, body) {
        if lower_numeric_range_add_loop(ctx, matched, init, condition, update, body)? {
            return Ok(());
        }
    }

    // The sieve idiom: `for (j = <anything>; j < B; j += S) arr[j] = <const>`.
    // One bulk-kernel call replaces a per-element inline guard chain over a
    // receiver that cannot change mid-loop. Init shape is irrelevant — it was
    // lowered above, so the counter local already holds the start value and
    // the kernel reads it from there (the same trick `numeric_range_add`
    // uses for `j = i * i`).
    if let Some(matched) = match_strided_tagged_fill_loop(ctx, condition, update, body) {
        if lower_strided_tagged_fill_loop(ctx, matched, init, condition, update, body)? {
            return Ok(());
        }
    }

    if lower_packed_f64_versioned_for(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // #6011: `i < N`-bounded loops (N an integer literal or loop-invariant
    // local/module-global) with `a[i ± c]` accesses — EMA-style recurrences.
    // Tried only after the `i < arr.length` matcher above declined.
    if lower_packed_f64_range_versioned_for(ctx, init, condition, update, body)? {
        return Ok(());
    }

    if super::indexed_owner_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    if super::versioned_indexed_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    lower_for_after_element_region(ctx, init, condition, update, body)
}

/// `lower_for` from the element-shape tier on: today's chain for a loop the
/// element region did not take, and the plain copy of one it did.
fn lower_for_after_element_region(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    // repsel #7480 / #5093: `sum += arr[i].field` over an array carrying the
    // homogeneous element-shape invariant. Tried last, so every array-shaped
    // matcher above keeps precedence on the loops it already owns.
    if super::element_shape_loop::lower_element_shape_versioned_for(
        ctx, init, condition, update, body,
    )? {
        return Ok(());
    }

    // #8690 owns only loops left over after the established packed-number,
    // indexed-method, and homogeneous element-shape clones have
    // had first refusal. Its runtime admission is deliberately broader, so
    // trying it earlier would steal those specialized access shapes.
    if super::stable_packed_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // The existing Number-local tier also admits typed byte indices. It
    // proves the loop-carried Number; checked receiver reads still use B4.
    if super::number_local_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // Step 4b (#10884): every specialised tier above declined; a loop (or
    // body) region guards its receivers once here, in the preheader, and
    // splits the body when the tier below lowers it (`stmt::region_loop`).
    // Named class-field loops use the same fresh shape/representation proof
    // as other receiver loops. Straight-line Ptr<Shape> facts stay recorded,
    // but must not bypass the region's exact R/store admission. All specialized
    // array/storage tiers above retain first refusal (element receivers
    // excepted, see `lower_for`).
    let saved_ptr_shape_context = ctx.repsel_context_allows_ptr_shape;
    ctx.repsel_context_allows_ptr_shape = false;
    let region = match super::region_loop::begin(ctx, condition, body, update) {
        Ok(r) => r,
        Err(e) => {
            ctx.repsel_context_allows_ptr_shape = saved_ptr_shape_context;
            return Err(e);
        }
    };
    ctx.repsel_context_allows_ptr_shape = saved_ptr_shape_context;
    lower_for_in_region(ctx, region, init, condition, update, body, &mut |ctx| {
        lower_static_counter_versioned(ctx, init, condition, update, body, &mut |ctx| {
            if i32_counter::lower(ctx, init, condition, update, body)? {
                Ok(())
            } else {
                lower_for_after_init(ctx, init, condition, update, body, "for")
            }
        })
    })
}

/// Counter versioning for a `for` whose int32 counter needs no overflow exit
/// (its step statically stays inside i32 under the guard). It uses the entry
/// check of the overflow-exit loops (`counter_entry_check`), on the actual
/// values of the counter slot, the guard bound and each fixed-length view the
/// body indexes by the counter. When the check passes, the copy lowered under
/// it takes every counter-indexed access as in bounds; when it fails, the
/// loop is the ordinary one, with a real check per access. A loop that
/// indexes no view by its counter has nothing to hoist and is not copied.
fn lower_static_counter_versioned(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    lower_copy: &mut dyn FnMut(&mut FnCtx<'_>) -> Result<()>,
) -> Result<()> {
    use perry_hir::{Expr, UpdateOp};
    let (
        Some(Stmt::Let {
            id: counter_id,
            init: Some(_),
            ..
        }),
        Some(update),
    ) = (init, update)
    else {
        return lower_copy(ctx);
    };
    let counter_id = *counter_id;
    // Up-steps only: `i++`, `i = i + s`, `i = s + i`.
    let steps_up = match update {
        Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } => *id == counter_id,
        other => overflow_exit_step_operand(other, counter_id).is_some(),
    };
    if !steps_up
        || !ctx.i32_counter_slots.contains_key(&counter_id)
        || ctx
            .native_facts
            .overflow_exit_counters()
            .contains(&counter_id)
    {
        return lower_copy(ctx);
    }
    // Decide before emitting anything: a loop with no counter-indexed view
    // gets no entry check, not even a dead one.
    let mut views = Vec::new();
    collect_counter_indexed_views(ctx, body, counter_id, &mut views);
    if views.is_empty() && rest_counter::collect(ctx, body, counter_id).is_empty() {
        return lower_copy(ctx);
    }
    let Some(entry) = counter_entry_check(ctx, counter_id, None, condition, Some(update), body)?
    else {
        return lower_copy(ctx);
    };
    lower_counter_versions(ctx, counter_id, entry, &mut |ctx, _fast| lower_copy(ctx))
}

/// Branch on a counter entry check. `lower_copy(ctx, true)` lowers the fast
/// copy, with an `EntryGuard` proof for each view the check covered;
/// `lower_copy(ctx, false)` lowers the ordinary copy. Both fall to one merge.
fn lower_counter_versions(
    ctx: &mut FnCtx<'_>,
    counter_id: u32,
    entry: CounterEntryCheck,
    lower_copy: &mut dyn FnMut(&mut FnCtx<'_>, bool) -> Result<()>,
) -> Result<()> {
    let fast_idx = ctx.new_block("for.counter.fast");
    let slow_idx = ctx.new_block("for.counter.checked");
    let merge_idx = ctx.new_block("for.counter.merge");
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&entry.passed, &fast_label, &slow_label);

    ctx.current_block = fast_idx;
    let scope_id = ctx.next_loop_proof_scope_id();
    for &(local, _) in &entry.rest {
        ctx.rest_counter.push((counter_id, local, scope_id));
    }
    for buffer_local_id in &entry.views {
        ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
            index_local_id: counter_id,
            buffer_local_id: *buffer_local_id,
            scope_id,
            bounds_width_units: 1,
            bounds: BoundsState::Proven {
                proof: BoundsProof::EntryGuard,
            },
        });
    }
    let lowered = lower_copy(ctx, true);
    ctx.rest_counter.retain(|&(_, _, scope)| scope != scope_id);
    lowered?;
    ctx.bounded_buffer_index_pairs
        .retain(|fact| fact.scope_id != scope_id);
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = slow_idx;
    lower_copy(ctx, false)?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }
    ctx.current_block = merge_idx;
    Ok(())
}

/// Lower a `for` (after its init) under the region `region` from
/// `region_loop::begin*`: its split copy is the counter tier / plain loop
/// with the body split, its plain copy (a failed guard) is `plain`. With no
/// region, `plain` alone. Restores the Ptr<Shape> context both when
/// lowering succeeds and when it fails.
fn lower_for_in_region(
    ctx: &mut FnCtx<'_>,
    region: Option<u64>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    plain: &mut dyn FnMut(&mut FnCtx<'_>) -> Result<()>,
) -> Result<()> {
    let saved_ptr_shape_context = ctx.repsel_context_allows_ptr_shape;
    let saved_ptr_shape_denial = ctx.repsel_ptr_shape_context_denial;
    let prepared_counter = None;
    let lowered = (|| -> Result<()> {
        // With no region there is no F/G extent: ordinary loop lowering can
        // consume its pre-existing straight-line receiver facts as before.
        if region.is_some() {
            ctx.repsel_context_allows_ptr_shape = false;
            if saved_ptr_shape_context {
                // Planning alone is not a refusal. Only an admitted region
                // owns the accesses lowered below, and its handoff must be
                // visible.
                ctx.repsel_ptr_shape_context_denial = Some(crate::expr::PTR_SHAPE_REGION_AUTHORITY);
            }
        }
        let lowered = super::region_loop::lower_loop(ctx, region, &mut |ctx| {
            // The split copy: the region is registered while it lowers.
            if region.is_some_and(|t| super::region_loop::is_registered(ctx, t)) {
                if let Some((id, guard)) = &prepared_counter {
                    i32_counter::lower_proven(ctx, *id, guard, init, condition, update, body)
                } else if i32_counter::lower(ctx, init, condition, update, body)? {
                    Ok(())
                } else {
                    lower_for_after_init(ctx, init, condition, update, body, "for")
                }
            } else {
                plain(ctx)
            }
        });
        super::region_loop::end(ctx, region);
        lowered
    })();
    ctx.repsel_context_allows_ptr_shape = saved_ptr_shape_context;
    ctx.repsel_ptr_shape_context_denial = saved_ptr_shape_denial;
    lowered
}

pub(super) fn lower_for_after_init(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    label_prefix: &str,
) -> Result<()> {
    lower_for_after_init_with_i32_bound(ctx, init, condition, update, body, label_prefix, None)
}

/// #6011: like [`lower_for_after_init`], but the range-versioned fast copy can
/// hand down its already-materialized (finite-integral-validated) i32 loop
/// bound so the condition block emits `icmp slt i32` instead of re-lowering
/// the generic `i < N` comparison (a module-global load + `fcmp` per
/// iteration that LLVM cannot hoist past the loop's raw element stores). The
/// value must dominate the block this is emitted from — only the fast
/// preheader of the range-versioned loop qualifies.
#[allow(clippy::too_many_arguments)]
pub(super) fn lower_for_after_init_with_i32_bound(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    label_prefix: &str,
    precomputed_i32_bound: Option<(u32, String)>,
) -> Result<()> {
    lower_for_after_init_impl(
        ctx,
        init,
        condition,
        update,
        body,
        label_prefix,
        precomputed_i32_bound,
        true,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn lower_for_after_init_impl(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    label_prefix: &str,
    precomputed_i32_bound: Option<(u32, String)>,
    try_dynamic_bound: bool,
    overflow_exit: Option<&OverflowExitLoop>,
) -> Result<()> {
    let loop_proof_scope_id = ctx.next_loop_proof_scope_id();
    let byte_view_fallback = std::mem::take(&mut ctx.byte_view_fallback_loop);

    // Loop-invariant length hoisting peephole. Detect the very common
    // shape `for (...; i < arr.length; ...)` where `arr` is a local
    // that the body never mutates length-wise, and pre-load
    // `arr.length` into a stack slot before entering the cond block.
    // The length load inside the cond is then replaced with a load
    // from the slot — saves two instructions per iteration (the
    // `and` to unbox arr + the `ldr` of the length field) and lets
    // LLVM hoist a couple more downstream loads now that the slot
    // is the loop-invariant source of truth.
    //
    // Without this, LLVM's LICM declines to hoist the length load
    // because the loop body's `IndexSet` slow path (`js_array_set_f64
    // _extend`) is an external call that LLVM can't prove won't
    // modify the array's length field. We do the analysis ourselves
    // and only hoist when our (more domain-specific) walker can
    // prove the body won't change `arr.length`.
    //
    // Saves ~25-30% on `for (let i = 0; i < arr.length; i++) arr[i] = i`
    // and `for (let i = 0; i < arr.length; i++) for (let j = 0; j <
    // arr.length; j++) ...` patterns.
    // A precomputed bound replaces only the emitted length LOAD. Keep the
    // structural classification: bounded-index facts, buffer-width facts and
    // the counter's i32 slot are independent proofs consumed inside clones.
    let in_call_free_clone = !ctx.element_shape_loop_facts.is_empty()
        || !ctx.stable_packed_loop_facts.is_empty()
        || precomputed_i32_bound.is_some();
    // Inside a versioned clone the emitted blocks are scanned for calls and
    // the clone is dropped when one survived: the walker asks the facts
    // about program code (`crate::quiet`) only for the ordinary loop.
    let raw_hoist_classification: Option<LengthHoist> = condition
        .and_then(|cond| {
            classify_for_length_hoist_impl(ctx, cond, update, body, false, !in_call_free_clone)
        })
        // Check mode: a loop kept by a named length is one whose condition
        // block holds the witness (`named_len::witness`).
        .filter(|hoist| !(hoist.named && in_call_free_clone && crate::verify_facts::enabled()));
    // The facts hold the length where the walker stops (`held_len`).
    let held_by_facts = if raw_hoist_classification.is_none()
        && precomputed_i32_bound.is_none()
        && ctx.element_shape_loop_facts.is_empty()
        && ctx.stable_packed_loop_facts.is_empty()
    {
        condition.and_then(|cond| super::held_len::classify(ctx, cond, update, body))
    } else {
        None
    };
    let raw_hoist_classification =
        raw_hoist_classification.or(held_by_facts.map(|h| LengthHoist {
            arr_id: h.arr,
            counter_id: h.counter,
            op: perry_hir::CompareOp::Lt,
            lhs_addend: 0,
            buffer_bounds_width_units: None,
            named: false,
            quiet: false,
        }));
    let hoist_rejection = if raw_hoist_classification.is_none() && precomputed_i32_bound.is_none() {
        condition.and_then(|cond| classify_for_length_hoist_rejection(ctx, cond, update, body))
    } else {
        None
    };
    let hoist_classification: Option<LengthHoist> = raw_hoist_classification
        // `__arr_N` is the for-of desugar's holder — an ALIAS of the user's
        // iterable local. Body mutations go through the user's name
        // (`array.push(1)` → ArrayPush on the user id), so the walker above
        // can't see them against the holder id. Spec ForOf reads the live
        // length every step (array-expand/contract in test262), so never
        // hoist for desugared for-of loops; user-written `i < arr.length`
        // loops keep the peephole.
        .filter(|hoist| {
            !ctx.local_id_to_name
                .get(&hoist.arr_id)
                .is_some_and(|n| n.starts_with("__arr_"))
        });
    let held_by_facts = held_by_facts.filter(|_| hoist_classification.is_some());
    if let Some(held) = held_by_facts {
        ctx.held_lens.push(held);
    }
    if let Some(hoist) = hoist_classification {
        record_loop_array_length_effect(ctx, hoist.arr_id, LoopArrayLengthEffect::Preserves, true);
    } else if let Some(rejection) = hoist_rejection {
        record_loop_array_length_effect(ctx, rejection.arr_id, rejection.effect, false);
    }
    let hoisted_length_arr_id: Option<u32> = hoist_classification.map(|hoist| hoist.arr_id);
    // A facts-held loop's bounded read is `held_len`'s own.
    let hoisted_index_bounds_are_safe = held_by_facts.is_none()
        && hoist_classification.is_some_and(|hoist| {
            matches!(hoist.op, perry_hir::CompareOp::Lt)
                && hoist.lhs_addend == 0
                && loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
        });
    let hoisted_buffer_bounds_width = hoist_classification.and_then(|hoist| {
        hoist.buffer_bounds_width_units.filter(|_| {
            ctx.receiver_descriptors.contains_buffer_view(hoist.arr_id)
                && loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
        })
    });
    // Whether THIS site allocated the counter's i32 slot (vs. the Let site or
    // repsel Phase 1 having done so). Only the inserter removes at loop exit.
    let mut hoist_counter_i32_was_fresh = false;
    // #7480 step 4: inside a call-free-by-construction fast clone
    // (`lower_element_shape_versioned_for`)
    // the caller has ALREADY materialized the trip count and passed it in
    // `precomputed_i32_bound`, so the cond block never reads this slot. The
    // hoist would emit a `js_value_length_f64` call whose result nothing
    // consumes — and a call inside one of those clones does not make it slower,
    // it DELETES it: the clone's own call-free scan fails and the guard branches
    // unconditionally to the slow clone, leaving the fast blocks as unreachable
    // code with every IR-census assertion still passing. That is precisely how
    // `for (let j = 0; j < keep.length; j++) acc += keep[j].v` — #7480's own
    // kernel, and the reason the clone exists — got a clone it never entered.
    //
    // Only the LOAD is skipped. The bounded-index / buffer-width facts and the
    // i32 counter slot below are proofs and storage, not emitted work, and the
    // clone's other lowering may depend on them; suppressing those too would
    // trade one silent loss for another.
    let hoisted_length_slot: Option<String> = if let Some(hoist) = hoist_classification {
        let hoisted_slot = if in_call_free_clone {
            None
        } else {
            let arr_box_loaded = lower_expr(
                ctx,
                &perry_hir::Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(perry_hir::Expr::LocalGet(hoist.arr_id)),
                    property: "length".to_string(),
                },
            )?;
            let slot = ctx.func.alloca_entry(DOUBLE);
            ctx.block().store(DOUBLE, &arr_box_loaded, &slot);
            let installed = ctx
                .receiver_descriptors
                .materialize_cached_length(hoist.arr_id, slot.clone());
            debug_assert!(installed, "loop must own its cached-length descriptor");
            Some(slot)
        };
        // Also tell `lower_index_set_fast` (and similar sites) that
        // `arr[counter_id]` is statically inbounds for this body, so
        // it can skip the runtime length-load + bound check.
        if hoisted_index_bounds_are_safe {
            ctx.receiver_descriptors.materialize_bounded_index(
                hoist.arr_id,
                hoist.counter_id,
                loop_proof_scope_id,
            );
        }
        if let Some(bounds_width_units) = hoisted_buffer_bounds_width {
            ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
                index_local_id: hoist.counter_id,
                buffer_local_id: hoist.arr_id,
                scope_id: loop_proof_scope_id,
                bounds_width_units,
                bounds: BoundsState::Proven {
                    proof: BoundsProof::LoopGuard,
                },
            });
        }

        // If the counter is provably integer-valued (initialized from
        // an Integer literal, only mutated via Update ++/--), allocate
        // a parallel i32 slot. The Update lowering will keep it in sync,
        // and IndexGet/IndexSet will load the i32 directly instead of
        // emitting a `fptosi double → i32` on every iteration.
        //
        // Repsel Phase 1: when the counter ALREADY owns a slot — a
        // canonical-i32 counter (whose i32 slot is its only storage) or a
        // Let-site parallel shadow — reuse it instead of replacing it, and
        // track freshness so loop exit only removes what this site inserted.
        // Removing a canonical counter's slot at loop exit would strand the
        // local with no storage at all (every write keeps a reused slot in
        // sync, so keeping it registered is always valid).
        if ctx.integer_locals.contains(&hoist.counter_id)
            && !ctx.i32_counter_slots.contains_key(&hoist.counter_id)
        {
            if let Some(counter_slot) = ctx.locals.get(&hoist.counter_id).cloned() {
                let i32_slot = ctx.func.alloca_entry(I32);
                // Initialize from the current double value.
                let cur_dbl = ctx.block().load(DOUBLE, &counter_slot);
                let cur_i32 = ctx.block().fptosi(DOUBLE, &cur_dbl, I32);
                ctx.block().store(I32, &cur_i32, &i32_slot);
                ctx.i32_counter_slots.insert(hoist.counter_id, i32_slot);
                hoist_counter_i32_was_fresh = true;
            }
        }

        hoisted_slot
    } else {
        None
    };

    // If we have an i32 counter AND a hoisted length, pre-compute the
    // length as i32 so the loop condition can use `icmp slt/sle i32`
    // instead of `fcmp olt/ole double`. This eliminates the float counter fadd +
    // fcmp per iteration — saves ~2 instructions on the inner loop of
    // nested_loops and similar patterns.
    // Check mode: a facts-held loop keeps the condition's read of the
    // length, where the held length is compared with the live one
    // (`held_len::length_read`).
    let witnessed = held_by_facts.is_some() && crate::verify_facts::enabled();
    let i32_length_slot: Option<String> = if let Some(hoist) = hoist_classification {
        if let (false, Some(_), Some(len_dbl_slot)) = (
            witnessed,
            ctx.i32_counter_slots.get(&hoist.counter_id).cloned(),
            hoisted_length_slot.as_ref(),
        ) {
            let len_dbl = ctx.block().load(DOUBLE, len_dbl_slot);
            // A length past int32 has no `i32` (`held_len`): the counter's
            // `i32` never passes `i32::MAX`, so that is its bound.
            let len_dbl = match held_by_facts {
                Some(_) => super::held_len::int32_bound(ctx, &len_dbl),
                None => len_dbl,
            };
            let len_i32 = ctx.block().fptosi(DOUBLE, &len_dbl, I32);
            let slot = ctx.func.alloca_entry(I32);
            ctx.block().store(I32, &len_i32, &slot);
            Some(slot)
        } else {
            None
        }
    } else {
        None
    };

    // #9254 phase 3: once both the strict loop bound and its i32 storage are
    // concrete, validate a numeric receiver once for the dynamic extent of
    // this ordinary loop. Specialized clones keep precedence and own their
    // existing descriptors; this path is for the generic counted-loop tier.
    let ordinary_receiver_descriptor_installed = if !in_call_free_clone
        && held_by_facts.is_none()
        && hoisted_length_slot.is_some()
        && i32_length_slot.is_some()
    {
        hoist_classification.is_some_and(|hoist| {
            materialize_ordinary_counted_array_descriptor(ctx, hoist, update, body)
        })
    } else {
        false
    };
    // b2: cold-arm descriptors for the loop's other array reads.
    let skip = in_call_free_clone || ordinary_receiver_descriptor_installed;
    let cold_arm = super::descriptor_read::install_for(ctx, skip, condition, update, body);

    // Issue #168: when the `i < arr.length` peephole didn't fire, also
    // detect the simpler `i < n` shape where `n` is a statically proven
    // loop-invariant i32 local. Emitting `fptosi(n)` once at the loop head
    // and using `icmp slt i32 %i, %n.i32` in the condition block replaces
    // `fcmp olt double`, letting LLVM's SCEV model `i` as a clean integer
    // induction variable.
    let local_bound_classification: Option<(u32, u32, perry_hir::CompareOp)> =
        if hoist_classification.is_none() && precomputed_i32_bound.is_none() {
            condition.and_then(|cond| classify_for_local_bound(cond, update, body, ctx))
        } else {
            None
        };
    // Track whether *we* allocated the counter's i32 slot (vs. the Let
    // site having done so already).  Only the site that inserted should
    // remove it at loop exit to avoid disturbing a pre-existing slot.
    let local_bound_counter_i32_was_fresh: bool;
    let i32_local_bound_slot: Option<String> = if let Some((counter_id, bound_id, _op)) =
        local_bound_classification
    {
        // Allocate a parallel i32 slot for the counter if not already
        // present.  Counters that fall outside `integer_locals`
        // (e.g. `for (let i = 0; i < arr.length; i++)` where `i` is
        // captured by a closure or escapes) skip the Let-site
        // allocation; providing one here enables both `icmp slt i32`
        // in the condition and `add i32 1` in Update.
        let fresh = if !ctx.i32_counter_slots.contains_key(&counter_id) {
            if let Some(counter_slot) = ctx.locals.get(&counter_id).cloned() {
                let i32_slot = ctx.func.alloca_entry(I32);
                let cur_dbl = ctx.block().load(DOUBLE, &counter_slot);
                let cur_i32 = ctx.block().fptosi(DOUBLE, &cur_dbl, I32);
                ctx.block().store(I32, &cur_i32, &i32_slot);
                ctx.i32_counter_slots.insert(counter_id, i32_slot);
                true
            } else {
                false
            }
        } else {
            false
        };
        local_bound_counter_i32_was_fresh = fresh;
        // Hoist `fptosi(n)` to a fresh i32 alloca before the cond block
        // so LLVM sees a loop-invariant integer bound — critical for
        // SCEV / LoopVectorizer to recognize the induction variable.
        // Repsel Phase 1: a canonical-i32 bound has no double slot — its
        // i32 slot already holds the exact value, no conversion needed.
        if let Some((bound_i32_slot, _rep)) = crate::expr::canonical_local_i32_slot(ctx, bound_id) {
            let bound_i32 = ctx.block().load(I32, &bound_i32_slot);
            let slot = ctx.func.alloca_entry(I32);
            ctx.block().store(I32, &bound_i32, &slot);
            Some(slot)
        } else if let Some(bound_slot) = ctx.locals.get(&bound_id).cloned() {
            let bound_dbl = ctx.block().load(DOUBLE, &bound_slot);
            let bound_i32 = ctx.block().fptosi(DOUBLE, &bound_dbl, I32);
            let slot = ctx.func.alloca_entry(I32);
            ctx.block().store(I32, &bound_i32, &slot);
            Some(slot)
        } else {
            None
        }
    } else {
        local_bound_counter_i32_was_fresh = false;
        None
    };
    // Issue #168 follow-up: when neither the `arr.length` hoist nor the static
    // `i < n` peephole fired, try the runtime-guarded path. We emit a
    // finite-integral-i32 guard and `fptosi(n)` once here, in the pre-loop
    // block, so the cond block can pick an `icmp slt/sle i32` fast loop when
    // safe and fall back to the generic comparison otherwise.
    let dynamic_i32_bound: Option<DynamicI32Bound> = if try_dynamic_bound
        && hoist_classification.is_none()
        && local_bound_classification.is_none()
        && precomputed_i32_bound.is_none()
    {
        condition
            .and_then(|cond| classify_for_local_bound_dynamic(cond, update, body, ctx))
            .and_then(|(counter_id, bound_id, op)| {
                emit_guarded_i32_bound_with_start(
                    ctx,
                    counter_id,
                    bound_id,
                    op,
                    update,
                    body,
                    label_prefix,
                    None,
                    for_init_literal_counter(init, counter_id),
                )
            })
    } else {
        None
    };
    let local_bound_index_bounds_are_safe =
        local_bound_classification.is_some_and(|(counter_id, _, op)| {
            matches!(op, perry_hir::CompareOp::Lt)
                && loop_counter_bounds_are_safe(ctx, counter_id, update, body)
        });
    if let Some((counter_id, bound_id, _op)) = local_bound_classification {
        if local_bound_index_bounds_are_safe {
            if let Some(buffer_ids) = ctx.min_length_bounds.get(&bound_id).cloned() {
                for buffer_local_id in buffer_ids {
                    // `Math.min(a.length, ...)` read the length once; the body
                    // may run JS, which can detach a receiver whose length is
                    // not fixed.
                    if ctx
                        .receiver_descriptors
                        .buffer_view(buffer_local_id)
                        .is_some_and(|view| view.length_fixed)
                    {
                        ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
                            index_local_id: counter_id,
                            buffer_local_id,
                            scope_id: loop_proof_scope_id,
                            bounds_width_units: 1,
                            bounds: BoundsState::Proven {
                                proof: BoundsProof::MinLength,
                            },
                        });
                    }
                }
            }
            let alloc_bound_ids: Vec<u32> = ctx
                .receiver_descriptors
                .buffer_views()
                .filter_map(|(buffer_local_id, view)| match &view.length_source {
                    Some(LengthSource::Local { id, addend }) if *id == bound_id && *addend >= 0 => {
                        Some(buffer_local_id)
                    }
                    _ => None,
                })
                .collect();
            for buffer_local_id in alloc_bound_ids {
                ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
                    index_local_id: counter_id,
                    buffer_local_id,
                    scope_id: loop_proof_scope_id,
                    bounds_width_units: 1,
                    bounds: BoundsState::Proven {
                        proof: BoundsProof::LoopGuard,
                    },
                });
            }
        }
    }
    if let Some(fact) = super::counter_range::classify_for_counter_range(
        init,
        condition,
        update,
        body,
        ctx,
        loop_proof_scope_id,
    ) {
        ctx.int_range_facts.push(fact);
    }

    // The loop over an immutable Number array (`walk_bound`): its counter is
    // below the Array's length in the body, and no other tier has the bound.
    let walk = if overflow_exit.is_none() {
        let bound = hoist_classification.is_none()
            && precomputed_i32_bound.is_none()
            && local_bound_classification.is_none()
            && dynamic_i32_bound.is_none();
        let scope = loop_proof_scope_id;
        walk_bound::install(ctx, init, condition, update, body, scope, bound)?
    } else {
        None
    };

    let cond_idx = ctx.new_block(&format!("{label_prefix}.cond"));
    let body_idx = ctx.new_block(&format!("{label_prefix}.body"));
    let update_idx = ctx.new_block(&format!("{label_prefix}.update"));
    let exit_idx = ctx.new_block(&format!("{label_prefix}.exit"));

    let cond_label = ctx.block_label(cond_idx);
    let body_label = ctx.block_label(body_idx);
    let update_label = ctx.block_label(update_idx);
    let exit_label = ctx.block_label(exit_idx);
    if let Some(fact) = ctx
        .stable_packed_loop_facts
        .last_mut()
        .filter(|fact| fact.u32_component_bound.is_some())
    {
        fact.u32_out_of_bounds_label = Some(update_label.clone());
    }

    // Branch from the block holding the init into the cond block.
    ctx.block().br(&cond_label);

    // Cond block — fast i32 path when both counter and length are i32.
    ctx.current_block = cond_idx;
    // An overflow-exit counter whose exact value left i32 fails its guard:
    // leave before anything reads it.
    if let Some(state) = overflow_exit.filter(|state| state.checked) {
        let overflowed = ctx.block().load(I1, &state.flag_slot);
        let go_idx = ctx.new_block(&format!("{label_prefix}.cond.in_range"));
        let go_label = ctx.block_label(go_idx);
        ctx.block().cond_br(&overflowed, &exit_label, &go_label);
        ctx.current_block = go_idx;
    }
    if let Some(hoist) = hoist_classification.filter(|hoist| hoist.named || hoist.quiet) {
        named_len::witness(
            ctx,
            hoist.arr_id,
            hoisted_length_slot.as_deref(),
            hoist.named,
        )?;
    }
    let used_precomputed_i32_cond = if let Some((counter_id, bound_i32)) = &precomputed_i32_bound {
        // #6011: range-versioned fast copy — the caller already materialized
        // and validated the loop bound as i32 (finite, integral, in range),
        // and the matcher proved the strict `i < bound` shape with an
        // increment-only integer counter, so `icmp slt i32` is trip-count
        // exact.
        if let Some(ctr_i32_slot) = ctx.i32_counter_slots.get(counter_id).cloned() {
            let ctr = ctx.block().load(I32, &ctr_i32_slot);
            let cmp = ctx.block().icmp_slt(I32, &ctr, bound_i32);
            ctx.block().cond_br(&cmp, &body_label, &exit_label);
            true
        } else {
            false
        }
    } else {
        false
    };
    let used_i32_cond = if used_precomputed_i32_cond {
        true
    } else if let Some(walk) = &walk {
        walk_bound::emit_cond(ctx, walk, &body_label, &exit_label);
        true
    } else if let (Some(hoist), Some(ref len_i32_slot)) = (hoist_classification, &i32_length_slot) {
        // Existing path: `i < arr.length` / `i <= arr.length` with
        // hoisted i32 length.
        if let Some(ctr_i32_slot) = ctx.i32_counter_slots.get(&hoist.counter_id).cloned() {
            let mut ctr = ctx.block().load(I32, &ctr_i32_slot);
            if hoist.lhs_addend != 0 {
                ctr = ctx.block().add(I32, &ctr, &hoist.lhs_addend.to_string());
            }
            let len = ctx.block().load(I32, len_i32_slot);
            let cmp = match hoist.op {
                perry_hir::CompareOp::Le => ctx.block().icmp_sle(I32, &ctr, &len),
                _ => ctx.block().icmp_slt(I32, &ctr, &len),
            };
            ctx.block().cond_br(&cmp, &body_label, &exit_label);
            true
        } else {
            false
        }
    } else if let (Some((counter_id, _, op)), Some(ref bound_i32_slot)) =
        (local_bound_classification, &i32_local_bound_slot)
    {
        // Issue #168: `i < n` / `i <= n` where `n` is statically proven
        // safe for unguarded i32 materialization. The fptosi(n) was
        // hoisted above; use icmp i32.
        if let Some(ctr_i32_slot) = ctx.i32_counter_slots.get(&counter_id).cloned() {
            let ctr = ctx.block().load(I32, &ctr_i32_slot);
            let bound = ctx.block().load(I32, bound_i32_slot);
            let cmp = match op {
                perry_hir::CompareOp::Le => ctx.block().icmp_sle(I32, &ctr, &bound),
                _ => ctx.block().icmp_slt(I32, &ctr, &bound),
            };
            ctx.block().cond_br(&cmp, &body_label, &exit_label);
            true
        } else {
            false
        }
    } else if let Some(ref dyn_bound) = dynamic_i32_bound {
        // Issue #168 follow-up: `i < n` / `i <= n` with a runtime-guarded
        // local bound. Branch on the one-time guard flag hoisted above: the
        // fast loop uses `icmp`, and the slow loop keeps full JS comparison
        // semantics. The branch is loop-invariant, so LLVM's LoopUnswitch peels
        // it into two loops at -O2+; even unswitched, the hot path executes
        // pure integer compares with no per-iteration `sitofp` / call.
        //
        // #6072: when the counter's i32 slot is loop-private, the slow cond
        // below re-lowers the condition with the counter absent from
        // `ctx.i32_counter_slots`, so it reads the f64 slot — the one the
        // `Update` lowering keeps at exact JS semantics. That is what makes a
        // guard failure (e.g. a bound past `INT32_MAX`) merely slow instead of
        // an infinite loop over a wrapped counter.
        let ctr_i32_slot = dyn_bound.counter_i32_slot.clone();
        let fast_idx = ctx.new_block(&format!("{label_prefix}.cond.fast"));
        let slow_idx = ctx.new_block(&format!("{label_prefix}.cond.slow"));
        let fast_label = ctx.block_label(fast_idx);
        let slow_label = ctx.block_label(slow_idx);
        let flag = ctx.block().load(I1, &dyn_bound.flag_slot);
        ctx.block().cond_br(&flag, &fast_label, &slow_label);

        // Fast path: integer induction variable + `icmp`.
        ctx.current_block = fast_idx;
        let ctr = ctx.block().load(I32, &ctr_i32_slot);
        let bound = ctx.block().load(I32, &dyn_bound.bound_i32_slot);
        let cmp = match dyn_bound.op {
            perry_hir::CompareOp::Le => ctx.block().icmp_sle(I32, &ctr, &bound),
            _ => ctx.block().icmp_slt(I32, &ctr, &bound),
        };
        ctx.block().cond_br(&cmp, &body_label, &exit_label);

        // Slow path: generic per-iteration comparison (full coercion).
        ctx.current_block = slow_idx;
        if let Some(cond_expr) = condition {
            let i1 = lower_test(ctx, cond_expr)?;
            emit_gc_loop_safepoint(ctx, &[], &[cond_expr]);
            ctx.block().cond_br(&i1, &body_label, &exit_label);
        } else {
            ctx.block().br(&body_label);
        }
        true
    } else {
        false
    };
    let mut condition_polled = false;
    if !used_i32_cond {
        if let Some(cond_expr) = condition {
            let i1 = lower_test(ctx, cond_expr)?;
            condition_polled = emit_gc_loop_safepoint(ctx, &[], &[cond_expr]);
            ctx.block().cond_br(&i1, &body_label, &exit_label);
        } else {
            // `for (;;)` — unconditional jump into the body. May be an
            // infinite loop unless the body contains a `break`.
            ctx.block().br(&body_label);
        }
    }

    // Push break/continue targets so nested `break`/`continue` know where
    // to jump. For for-loops, continue runs the update step.
    ctx.loop_targets
        .push((update_label.clone(), exit_label.clone(), ctx.try_depth));

    // If this for-loop has a pending label (from an enclosing Stmt::Labeled),
    // register it so `break label;` / `continue label;` resolve here.
    let consumed_labels = super::take_loop_labels(ctx, body);
    let previous_region_id = ctx.active_region_id.clone();
    for lbl in &consumed_labels {
        ctx.label_targets.insert(
            lbl.clone(),
            (update_label.clone(), exit_label.clone(), ctx.try_depth),
        );
    }
    if let Some(lbl) = consumed_labels.last() {
        ctx.active_region_id = Some(ctx.region_id_for_label(lbl));
    }
    let latch_tag = crate::inst::LoopTag::for_loop(
        consumed_labels
            .last()
            .map(|lbl| ctx.region_id_for_label(lbl)),
        byte_view_fallback,
    );

    // Body block.
    ctx.current_block = body_idx;
    super::versioned_indexed_loop::emit_iteration_guard(ctx);
    let loop_counter_id = match init {
        Some(Stmt::Let { id, .. }) => Some(*id),
        _ => None,
    };
    super::stable_packed_loop::emit_iteration_guard(ctx, loop_counter_id)?;
    if let Some(cond) = condition {
        let mut guarded =
            crate::expr::guarded_buffer_indices_for_condition(ctx, cond, loop_proof_scope_id);
        guarded.retain(|fact| loop_counter_bounds_are_safe(ctx, fact.index_local_id, update, body));
        ctx.guarded_buffer_index_pairs.extend(guarded);
    }
    lower_stmts(ctx, body)?;
    clear_loop_body_shadow_slots(ctx, body);
    // Issue #74: insert an empty `asm sideeffect` in bodies whose
    // statements are all LLVM-pure (local-only arithmetic, no calls,
    // no heap mutation). Without this, clang -O3's loop-deletion
    // pass folds patterns like `for (let i=0;i<N;i++) sum+=1;` to
    // `sum=N` and eliminates the loop entirely — so two `Date.now()`
    // calls bracketing the loop end up adjacent in the binary and
    // report 0ms wall-clock. The barrier emits zero machine
    // instructions but is opaque to IndVarSimplify.
    if !ctx.block().is_terminated() && body_needs_asm_barrier(body) {
        ctx.block().asm_sideeffect_barrier();
    }
    if !ctx.block().is_terminated() {
        emit_gc_loop_body_end_safepoint(ctx, body, condition_polled);
        ctx.block().br(&update_label);
    }

    // Update block.
    ctx.current_block = update_idx;
    if let Some(update_expr) = update {
        match overflow_exit {
            Some(state) => {
                // The fused exit flag needs a step that never decreases.
                let step_nonneg = match overflow_exit_step_operand(update_expr, state.counter_id) {
                    None => true,
                    Some(perry_hir::Expr::Integer(n)) => (0..=i64::from(i32::MAX)).contains(n),
                    Some(_) => false,
                };
                let guard = hoist_classification
                    .filter(|h| h.counter_id == state.counter_id && h.lhs_addend == 0)
                    .zip(i32_length_slot.as_deref())
                    .filter(|_| state.checked && step_nonneg)
                    .map(|(h, slot)| (slot, h.op));
                emit_overflow_exit_step(ctx, state, update_expr, guard)?
            }
            None => {
                let _ = lower_expr(ctx, update_expr)?;
            }
        }
        emit_gc_loop_safepoint(ctx, &[], &[update_expr]);
    }
    // #6072: a loop-private i32 counter is invisible to the `Update` lowering
    // (it is not in `ctx.i32_counter_slots`), so advance it here. The classifier
    // proved the update is exactly `counter++` and that nothing else writes the
    // counter, so this stays in lockstep with the f64 slot. The `add` wraps
    // (LLVM `add` without `nsw`) if the guard failed, but nothing reads this
    // slot then — only the fast cond block does, and it is unreachable with a
    // false flag.
    if let Some(ref dyn_bound) = dynamic_i32_bound {
        if dyn_bound.counter_is_private && !ctx.block().is_terminated() {
            let slot = dyn_bound.counter_i32_slot.clone();
            let blk = ctx.block();
            let cur = blk.load(I32, &slot);
            let next = blk.add(I32, &cur, "1");
            blk.store(I32, &next, &slot);
        }
    }
    if !ctx.block().is_terminated() {
        ctx.block().br_latch(&cond_label, latch_tag);
    }
    ctx.active_region_id = previous_region_id;

    ctx.loop_targets.pop();

    super::descriptor_read::uninstall(ctx, cold_arm);
    if ordinary_receiver_descriptor_installed {
        let arr_id = hoisted_length_arr_id.expect("installed descriptor has a length receiver");
        let removed = ctx.receiver_descriptors.dematerialize(arr_id);
        debug_assert!(removed, "loop owns the receiver descriptor it installed");
    }

    // Pop the hoisted-length entry so nested loops or sibling loops
    // don't see a stale slot. Repsel Phase 1: only when THIS site inserted
    // it — a canonical-i32 counter's slot is its ONLY storage and must
    // survive the loop (a Let-site parallel shadow is likewise maintained
    // by every write and stays registered).
    if hoist_counter_i32_was_fresh {
        if let Some(hoist) = hoist_classification {
            ctx.i32_counter_slots.remove(&hoist.counter_id);
        }
    }
    if hoisted_length_slot.is_some() {
        let arr_id = hoisted_length_arr_id.expect("a cached length has a receiver");
        let removed = ctx.receiver_descriptors.dematerialize_cached_length(arr_id);
        debug_assert!(removed, "loop must retire its cached-length descriptor");
    }
    if held_by_facts.is_some() {
        ctx.held_lens.pop();
    }
    let _ = hoisted_length_slot;
    // Pop the i32 counter slot we inserted for the `i < n` number-bound
    // path, but only if *we* were the ones that inserted it (the Let site
    // may have already provided a slot, which should outlive the loop).
    if local_bound_counter_i32_was_fresh {
        if let Some((counter_id, _, _)) = local_bound_classification {
            ctx.i32_counter_slots.remove(&counter_id);
        }
    }
    let _ = i32_local_bound_slot;
    // The runtime-guarded `any`-bound path needs no cleanup: it either reuses
    // the counter's existing (Let-site) i32 slot or keeps its own private one
    // out of `ctx.i32_counter_slots` entirely (#6072).
    let _ = dynamic_i32_bound;
    ctx.receiver_descriptors
        .dematerialize_scope(loop_proof_scope_id);
    ctx.bounded_buffer_index_pairs
        .retain(|fact| fact.scope_id != loop_proof_scope_id);
    ctx.guarded_buffer_index_pairs
        .retain(|fact| fact.scope_id != loop_proof_scope_id);
    ctx.int_range_facts
        .retain(|fact| fact.scope_id != loop_proof_scope_id);

    // Exit block — subsequent statements continue here.
    ctx.current_block = exit_idx;
    Ok(())
}

/// `while (cond) { body }` — classic 3-block CFG (cond / body / exit).
///
/// ```text
///   <current>:
///     br cond
///   while.cond:
///     <condition>
///     truthy → body, falsey → exit
///   while.body:
///     <body>
///     br cond                 ; if not already terminated
///   while.exit:
///     <continues here>
/// ```
///
/// No break/continue support yet — body must fall through to the next
/// loop iteration. Same limitation as `for`.
pub(crate) fn lower_while(
    ctx: &mut FnCtx<'_>,
    condition: &perry_hir::Expr,
    body: &[Stmt],
) -> Result<()> {
    let based = super::field_base::begin(ctx, Some(condition), &[condition], body)?;
    let lowered = lower_while_after_bases(ctx, condition, body);
    super::field_base::end(ctx, based);
    lowered
}

fn lower_while_after_bases(
    ctx: &mut FnCtx<'_>,
    condition: &perry_hir::Expr,
    body: &[Stmt],
) -> Result<()> {
    if crate::expr::rest_elems::in_loop(ctx, &[condition], body) {
        return super::cold_scoped(ctx, body, &[condition], |c| {
            lower_while_impl(c, condition, body)
        });
    }
    // A while loop is the same Number induction with no init/update clause.
    if super::number_local_loop::lower(ctx, None, Some(condition), None, body)? {
        return Ok(());
    }
    let region = super::region_loop::begin(ctx, Some(condition), body, None)?;
    let lowered = super::region_loop::lower_loop(ctx, region, &mut |ctx| {
        super::cold_scoped(ctx, body, &[condition], |c| {
            lower_while_impl(c, condition, body)
        })
    });
    super::region_loop::end(ctx, region);
    lowered
}

fn lower_while_impl(ctx: &mut FnCtx<'_>, condition: &perry_hir::Expr, body: &[Stmt]) -> Result<()> {
    let cond_idx = ctx.new_block("while.cond");
    let body_idx = ctx.new_block("while.body");
    let exit_idx = ctx.new_block("while.exit");

    let cond_label = ctx.block_label(cond_idx);
    let body_label = ctx.block_label(body_idx);
    let exit_label = ctx.block_label(exit_idx);

    ctx.block().br(&cond_label);

    ctx.current_block = cond_idx;
    let i1 = lower_test(ctx, condition)?;
    let condition_polled = emit_gc_loop_safepoint(ctx, &[], &[condition]);
    ctx.block().cond_br(&i1, &body_label, &exit_label);

    // For while-loops, continue jumps back to the cond block.
    ctx.loop_targets
        .push((cond_label.clone(), exit_label.clone(), ctx.try_depth));
    let loop_proof_scope_id = ctx.next_loop_proof_scope_id();

    // Consume pending label (from enclosing Stmt::Labeled).
    let consumed_labels = super::take_loop_labels(ctx, body);
    let previous_region_id = ctx.active_region_id.clone();
    for lbl in &consumed_labels {
        ctx.label_targets.insert(
            lbl.clone(),
            (cond_label.clone(), exit_label.clone(), ctx.try_depth),
        );
    }
    if let Some(lbl) = consumed_labels.last() {
        ctx.active_region_id = Some(ctx.region_id_for_label(lbl));
    }

    if let Some(fact) = crate::expr::while_condition_range_fact(ctx, condition, loop_proof_scope_id)
    {
        ctx.int_range_facts.push(fact);
    }
    let mut guarded =
        crate::expr::guarded_buffer_indices_for_condition(ctx, condition, loop_proof_scope_id);
    guarded.retain(|fact| !stmts_mutate_local(body, fact.index_local_id));
    ctx.guarded_buffer_index_pairs.extend(guarded);

    ctx.current_block = body_idx;
    lower_stmts(ctx, body)?;
    clear_loop_body_shadow_slots(ctx, body);
    // Issue #74: see lower_for for rationale.
    if !ctx.block().is_terminated() && body_needs_asm_barrier(body) {
        ctx.block().asm_sideeffect_barrier();
    }
    if !ctx.block().is_terminated() {
        emit_gc_loop_body_end_safepoint(ctx, body, condition_polled);
        let latch_tag = crate::inst::LoopTag::for_loop(
            consumed_labels
                .last()
                .map(|lbl| ctx.region_id_for_label(lbl)),
            false,
        );
        ctx.block().br_latch(&cond_label, latch_tag);
    }
    ctx.active_region_id = previous_region_id;

    ctx.loop_targets.pop();
    ctx.guarded_buffer_index_pairs
        .retain(|fact| fact.scope_id != loop_proof_scope_id);
    ctx.int_range_facts
        .retain(|fact| fact.scope_id != loop_proof_scope_id);

    ctx.current_block = exit_idx;
    Ok(())
}

/// `do { body } while (cond)` — body runs at least once. Same blocks as
/// `while`, but the initial branch goes to body, not cond.
pub(crate) fn lower_do_while(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    condition: &perry_hir::Expr,
) -> Result<()> {
    let based = super::field_base::begin(ctx, None, &[condition], body)?;
    if crate::expr::rest_elems::in_loop(ctx, &[condition], body) {
        let lowered = super::cold_scoped(ctx, body, &[condition], |c| {
            lower_do_while_impl(c, body, condition)
        });
        super::field_base::end(ctx, based);
        return lowered;
    }
    let region = super::region_loop::begin(ctx, Some(condition), body, None);
    let lowered = region.and_then(|region| {
        let lowered = super::region_loop::lower_loop(ctx, region, &mut |ctx| {
            super::cold_scoped(ctx, body, &[condition], |c| {
                lower_do_while_impl(c, body, condition)
            })
        });
        super::region_loop::end(ctx, region);
        lowered
    });
    super::field_base::end(ctx, based);
    lowered
}

fn lower_do_while_impl(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    condition: &perry_hir::Expr,
) -> Result<()> {
    let body_idx = ctx.new_block("dowhile.body");
    let cond_idx = ctx.new_block("dowhile.cond");
    let exit_idx = ctx.new_block("dowhile.exit");

    let body_label = ctx.block_label(body_idx);
    let cond_label = ctx.block_label(cond_idx);
    let exit_label = ctx.block_label(exit_idx);

    ctx.block().br(&body_label);

    // Push break/continue targets BEFORE compiling the body so nested
    // break/continue see them.
    ctx.loop_targets
        .push((cond_label.clone(), exit_label.clone(), ctx.try_depth));

    // Consume pending label (from enclosing Stmt::Labeled).
    let consumed_labels = super::take_loop_labels(ctx, body);
    let previous_region_id = ctx.active_region_id.clone();
    for lbl in &consumed_labels {
        ctx.label_targets.insert(
            lbl.clone(),
            (cond_label.clone(), exit_label.clone(), ctx.try_depth),
        );
    }
    if let Some(lbl) = consumed_labels.last() {
        ctx.active_region_id = Some(ctx.region_id_for_label(lbl));
    }

    ctx.current_block = body_idx;
    lower_stmts(ctx, body)?;
    clear_loop_body_shadow_slots(ctx, body);
    // Issue #74: see lower_for for rationale.
    if !ctx.block().is_terminated() && body_needs_asm_barrier(body) {
        ctx.block().asm_sideeffect_barrier();
    }
    if !ctx.block().is_terminated() {
        emit_gc_loop_safepoint(ctx, body, &[]);
        ctx.block().br(&cond_label);
    }

    ctx.current_block = cond_idx;
    let i1 = lower_test(ctx, condition)?;
    emit_gc_loop_safepoint(ctx, &[], &[condition]);
    let latch_tag = crate::inst::LoopTag::for_loop(
        consumed_labels
            .last()
            .map(|lbl| ctx.region_id_for_label(lbl)),
        false,
    );
    ctx.block()
        .cond_br_latch(&i1, &body_label, &exit_label, latch_tag);
    ctx.active_region_id = previous_region_id;

    ctx.loop_targets.pop();

    ctx.current_block = exit_idx;
    Ok(())
}

impl ObjectArrayWriteLoop {
    /// The header form predicted for the objects this record describes (`HeaderForm`:
    /// every ordinary object has the meta word today). Sites take their slot base
    /// from here, never from the type byte.
    pub(crate) fn form(&self) -> crate::target_layout::HeaderForm {
        crate::target_layout::HeaderForm::Meta
    }
}
