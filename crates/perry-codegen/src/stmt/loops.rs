//! `Stmt::For`, `Stmt::While`, `Stmt::DoWhile` lowering and supporting helpers.

mod accumulator_scope;
pub(crate) mod bounded_poll;
mod i32_counter;
mod iterator_record;
mod named_len;
mod rest_counter;
mod walk_bound;
pub(crate) use accumulator_scope::flush_packed_accumulator_locals;
use accumulator_scope::{emit_packed_numeric_accumulator_admission, PackedAccumulatorScope};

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

fn match_indexed_store_shape(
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

#[derive(Clone, Copy)]
struct LengthHoist {
    arr_id: u32,
    counter_id: u32,
    op: perry_hir::CompareOp,
    lhs_addend: i32,
    buffer_bounds_width_units: Option<u32>,
    /// The walker kept the loop only with the facts' word that no store
    /// through another name reaches the receiver (`named_len`).
    named: bool,
    /// The walker asked the facts whether the loop's reads, stores and
    /// operators run program code (`crate::quiet`), and kept the loop.
    quiet: bool,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoopArrayLengthEffect {
    Preserves,
    AliasLengthMutation,
    ArrayLengthMutation,
    DynamicPropertyWrite,
    UnknownCallEscape,
    AsyncMicrotask,
    AggregateAliasEscape,
    MaterializationHazard,
    Reassignment,
    UnsupportedExpression,
}

impl LoopArrayLengthEffect {
    fn detail(self) -> &'static str {
        match self {
            Self::Preserves => "preserves_array_length",
            Self::AliasLengthMutation => "alias_may_mutate_array_length",
            Self::ArrayLengthMutation => "array_length_may_change",
            Self::DynamicPropertyWrite => "dynamic_property_write",
            Self::UnknownCallEscape => "unknown_call_escape",
            Self::AsyncMicrotask => "async_microtask_escape",
            Self::AggregateAliasEscape => "aggregate_alias_escape",
            Self::MaterializationHazard => "materialization_hazard",
            Self::Reassignment => "tracked_local_reassignment",
            Self::UnsupportedExpression => "unsupported_effect",
        }
    }

    fn materialization_reason(self) -> Option<MaterializationReason> {
        match self {
            Self::Preserves => None,
            Self::AliasLengthMutation | Self::AggregateAliasEscape => {
                Some(MaterializationReason::UnknownAlias)
            }
            Self::MaterializationHazard => Some(MaterializationReason::UnknownAlias),
            Self::DynamicPropertyWrite => Some(MaterializationReason::DynamicPropertyAccess),
            Self::UnknownCallEscape | Self::AsyncMicrotask => {
                Some(MaterializationReason::UnknownCallEscape)
            }
            Self::Reassignment => Some(MaterializationReason::Reassignment),
            Self::ArrayLengthMutation | Self::UnsupportedExpression => {
                Some(MaterializationReason::UnknownBounds)
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct LengthHoistRejection {
    arr_id: u32,
    effect: LoopArrayLengthEffect,
}

/// Runtime-guarded i32 specialization for `i < n` loops whose bound `n` is a
/// directly accessible local but not statically proven to be an invariant i32.
/// The guard flag and `fptosi(n)` value are hoisted to stack slots once before
/// the loop; the cond block branches on the flag to choose the `icmp slt i32`
/// fast loop or the generic per-iteration comparison. The `fptosi` is emitted
/// only on a guard-passing block so NaN, infinities, fractional values, and
/// out-of-i32-range values keep JS comparison semantics.
pub(super) struct DynamicI32Bound {
    pub(super) op: perry_hir::CompareOp,
    /// `i1` slot: true when the guard proved, at loop entry, that the whole
    /// `icmp` loop stays inside i32 — see [`emit_guarded_i32_bound`].
    pub(super) flag_slot: String,
    /// `i32` slot holding `fptosi(n)` (valid only when `flag_slot` is true).
    pub(super) bound_i32_slot: String,
    /// `i32` slot the fast cond block compares against `bound_i32_slot`.
    pub(super) counter_i32_slot: String,
    /// True when `counter_i32_slot` is loop-private: allocated here and
    /// initially outside `ctx.i32_counter_slots`. Ordinary dynamic-bound loops
    /// keep it private (#6072). A range-guarded canonical clone can publish it
    /// only inside its admitted branch and resynchronize on normal exits.
    pub(super) counter_is_private: bool,
}

#[derive(Clone)]
struct PackedF64VersionedLoop {
    counter_id: u32,
    array_id: u32,
    array_kind: PackedNumericLoopKind,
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

/// Collect the body's numeric reduce accumulators for a packed fast clone
/// and emit one Number tag test each in the current (fast preheader) block,
/// branching to the slow preheader when any holds a non-Number — the
/// induction base case, exactly like the stable-packed clone's admission.
/// The returned ids open the clone's 5L Number scope
/// (`materialize_number_locals`), which `local_is_number` answers from so `s += arr[i]` lowers to a native
/// `fadd` instead of `js_dynamic_string_or_number_add` per iteration.
/// Range-loop wrapper: accumulators are collected against the loop's single
/// counter-accessed array (the `arr[counter]` leaf of the accumulator walk).
/// Multiple counter-accessed arrays decline — no admitted leaf would span
/// them all.
fn emit_range_loop_accumulator_admission(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    body: &[Stmt],
    slow_pre_label: &str,
    block_prefix: &str,
) -> PackedAccumulatorScope {
    // The accumulator walk now takes the whole guarded array SET — the old
    // single-array restriction ("no admitted leaf spans them all") was the
    // reason `sum = sum + a[..] * b[..]` never earned its number proof, and
    // every k-iteration of matmul wrote `sum` through a boxed shadow-slot
    // store with a barrier. Every array in the set is validated by the same
    // AND-reduced entry guard, so a read of any of them inside the clone is a
    // Number by the same argument that held for one.
    let array_ids: std::collections::BTreeSet<u32> =
        matched.arrays.iter().map(|a| a.array_id).collect();
    let masked_reads_validated = matched.arrays.iter().any(|a| a.stat.is_some());
    let affine_reads = matched.arrays.iter().any(|a| a.affine);
    emit_packed_numeric_accumulator_admission(
        ctx,
        body,
        &array_ids,
        matched.counter_id,
        slow_pre_label,
        block_prefix,
        // The range tier publishes `window_validated: true` and its loads are
        // hole-checked, so an `a[i +/- c]` read is lowered inline and yields a
        // Number. See `accumulator_rhs_is_numeric`.
        true,
        masked_reads_validated,
        affine_reads,
    )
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

fn lower_packed_f64_versioned_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    lower_packed_f64_versioned_for_with_protocol(ctx, init, condition, update, body, None)
}

fn lower_packed_f64_versioned_for_with_protocol(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    protocol: Option<(
        &perry_hir::Expr,
        &perry_hir::Expr,
        &perry_hir::Expr,
        &[Stmt],
    )>,
) -> Result<bool> {
    let Some(matched) =
        match_packed_f64_versioned_loop(ctx, init, condition, update, body, protocol.is_some())
    else {
        return Ok(false);
    };

    let arr_expr = perry_hir::Expr::LocalGet(matched.array_id);
    let arr_box = lower_expr(ctx, &arr_expr)?;
    let guard_id = match matched.array_kind {
        PackedNumericLoopKind::F64 => "packed_f64_array_loop_guard",
        PackedNumericLoopKind::I32 => "packed_i32_array_loop_guard",
        PackedNumericLoopKind::U32 => "packed_u32_array_loop_guard",
    };
    let feedback_site_id = emit_typed_feedback_register_site(
        ctx,
        TypedFeedbackKind::ArrayElement,
        match matched.array_kind {
            PackedNumericLoopKind::F64 => "array[packed_f64_loop]",
            PackedNumericLoopKind::I32 => "array[packed_i32_loop]",
            PackedNumericLoopKind::U32 => "array[packed_u32_loop]",
        },
        match matched.array_kind {
            PackedNumericLoopKind::F64 => TypedFeedbackContract::packed_f64_array_loop(),
            PackedNumericLoopKind::I32 => TypedFeedbackContract::packed_i32_array_loop(),
            PackedNumericLoopKind::U32 => TypedFeedbackContract::packed_u32_array_loop(),
        },
    );
    // A record's counted entry already admitted (or refused) this live head
    // beside its shape proof; an overridden iterator never sets the bit.
    let record_admission = protocol
        .filter(|_| matches!(matched.array_kind, PackedNumericLoopKind::F64))
        .and_then(|_| ctx.record_packed_admissions.get(&matched.array_id).cloned())
        .or_else(|| {
            // A for-of source walk's counted entry admitted its source temp
            // just before this loop (`native_runtime_branch`). One entry, one
            // loop: the admission is consumed here.
            (protocol.is_none() && matches!(matched.array_kind, PackedNumericLoopKind::F64))
                .then(|| ctx.record_packed_admissions.remove(&matched.array_id))
                .flatten()
        });
    let guard_ok = if let Some(slot) = record_admission {
        ctx.block().load(I1, &slot)
    } else {
        // An overridden iterator never attempts indexed admission. The captured
        // entry verdict short-circuits the existing numeric receiver guard.
        let indexed_gate = if let Some((mode, _, _, _)) = protocol {
            let mode = lower_expr(ctx, mode)?;
            let bits = ctx.block().bitcast_double_to_i64(&mode);
            let indexed = ctx
                .block()
                .icmp_eq(I64, &bits, &crate::nanbox::TAG_FALSE.to_string());
            let from = ctx.block().label.clone();
            let inspect = ctx.new_block("record.indexed.guards");
            let merge = ctx.new_block("record.indexed.guards.merge");
            let inspect_label = ctx.block_label(inspect);
            let merge_label = ctx.block_label(merge);
            ctx.block().cond_br(&indexed, &inspect_label, &merge_label);
            ctx.current_block = inspect;
            Some((from, merge, merge_label))
        } else {
            None
        };
        let mut guard_ok = {
            let blk = ctx.block();
            let guard_fn = match matched.array_kind {
                PackedNumericLoopKind::F64 => "js_typed_feedback_packed_f64_array_loop_guard",
                PackedNumericLoopKind::I32 => "js_typed_feedback_packed_i32_array_loop_guard",
                PackedNumericLoopKind::U32 => "js_typed_feedback_packed_u32_array_loop_guard",
            };
            let guard_i32 = blk.call(
                I32,
                guard_fn,
                &[(I64, &feedback_site_id), (DOUBLE, &arr_box)],
            );
            blk.icmp_ne(I32, &guard_i32, "0")
        };
        if let Some((from, merge, merge_label)) = indexed_gate {
            let inspected = ctx.block().label.clone();
            ctx.block().br(&merge_label);
            ctx.current_block = merge;
            guard_ok = ctx
                .block()
                .phi(I1, &[("false", &from), (&guard_ok, &inspected)]);
        }
        guard_ok
    };

    record_packed_f64_loop_guard_artifacts(
        ctx,
        matched.array_id,
        &arr_box,
        guard_id,
        matched.array_kind,
    );

    let loop_label = matched.array_kind.loop_label();
    let fast_pre_idx = ctx.new_block(&format!("{loop_label}.loop.fast.preheader"));
    let slow_pre_idx = ctx.new_block(&format!("{loop_label}.loop.slow.preheader"));
    let merge_idx = ctx.new_block(&format!("{loop_label}.loop.merge"));
    let fast_pre_label = ctx.block_label(fast_pre_idx);
    let slow_pre_label = ctx.block_label(slow_pre_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block()
        .cond_br(&guard_ok, &fast_pre_label, &slow_pre_label);

    let packed_scope_id = ctx.next_loop_proof_scope_id();

    ctx.current_block = fast_pre_idx;
    let mut acc_scope = emit_packed_numeric_accumulator_admission(
        ctx,
        body,
        &std::collections::BTreeSet::from([matched.array_id]),
        matched.counter_id,
        &slow_pre_label,
        loop_label,
        // This tier publishes `window_validated: false`, so
        // `packed_f64_loop_fact_for_index` declines a non-zero offset and the
        // read takes the generic path — which can produce `undefined`. #9259
        // is the work that would make an offset read inline here.
        false,
        // No masked windows either: this tier's guard proves the receiver and
        // the length bound, not a hole-free window.
        false,
        // And no affine reads: this tier's facts publish affine_indices:false.
        false,
    );
    acc_scope.hoist_receivers(ctx, &[matched.array_id]);
    ctx.receiver_descriptors
        .materialize_packed_f64_loop(PackedF64LoopFact {
            index_local_id: matched.counter_id,
            array_local_id: matched.array_id,
            scope_id: packed_scope_id,
            guard_id: guard_id.to_string(),
            store_side_exit_label: acc_scope.fact_side_exit(&slow_pre_label),
            array_kind: matched.array_kind,
            allow_holes: false,
            window_validated: false,
            affine_indices: false,
        });
    ctx.receiver_descriptors
        .materialize_number_locals(packed_scope_id, &acc_scope.accumulators);
    // The guard just proved a live, non-forwarded plain array, and the
    // matched body cannot change its length (in-bounds stores only, no
    // calls/closures/awaits) — so hoist the length ONCE as the fast clone's
    // i32 bound instead of re-evaluating `i < arr.length` per iteration
    // (the un-hoisted condition paid ~20 inline instructions per iteration:
    // handle decode + GC-header checks + the length load, which LLVM cannot
    // hoist past the body's raw element stores). A mid-loop GC move changes
    // the array's ADDRESS, never its length, so the hoisted VALUE stays
    // correct. Same mechanism as the range-versioned fast copy (#6011).
    let hoisted_len_i32 = {
        let blk = ctx.block();
        let arr_bits = blk.bitcast_double_to_i64(&arr_box);
        let arr_handle = blk.and(I64, &arr_bits, crate::nanbox::POINTER_MASK_I64);
        let len_ptr = blk.inttoptr(I64, &arr_handle);
        blk.load(I32, &len_ptr)
    };
    let record_shadow =
        if protocol.is_some() && !ctx.i32_counter_slots.contains_key(&matched.counter_id) {
            let slot = ctx.func.alloca_entry(I32);
            let counter = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.counter_id))?;
            let value = ctx.block().fptosi(DOUBLE, &counter, I32);
            ctx.block().store(I32, &value, &slot);
            ctx.i32_counter_slots.insert(matched.counter_id, slot);
            ctx.local_slot_reps
                .insert(matched.counter_id, crate::expr::SlotRep::I32);
            true
        } else {
            false
        };
    let saved_stride = ctx.poll_stride_counter_slot.take();
    ctx.poll_stride_counter_slot = ctx.i32_counter_slots.get(&matched.counter_id).cloned();
    lower_for_after_init_with_i32_bound(
        ctx,
        init,
        condition,
        update,
        body,
        &format!("for.{loop_label}_fast"),
        Some((matched.counter_id, hoisted_len_i32)),
    )?;
    ctx.poll_stride_counter_slot = saved_stride;
    // The bounded private record counter uses the same canonical i32 view
    // as a counted loop. Close reads that view while inside the native copy;
    // synchronize its full-range Number storage once on the normal exit.
    if record_shadow && !ctx.block().is_terminated() {
        let slot = ctx.i32_counter_slots[&matched.counter_id].clone();
        let counter = ctx.block().load(I32, &slot);
        let value = ctx.block().sitofp(I32, &counter, DOUBLE);
        let destination = ctx.locals[&matched.counter_id].clone();
        ctx.block().store(DOUBLE, &value, &destination);
    }
    if !ctx.block().is_terminated() {
        if let Some((_, original_condition, _, _)) = protocol {
            if let perry_hir::Expr::Compare { right, .. } = original_condition {
                if let perry_hir::Expr::NativeMethodCall { args, .. } = right.as_ref() {
                    if let perry_hir::Expr::LocalSet(state, _) = &args[4] {
                        lower_expr(
                            ctx,
                            &perry_hir::Expr::Conditional {
                                byte_offset: 0, /*HPOS*/
                                condition: Box::new(perry_hir::Expr::Compare {
                                    byte_offset: 0, /*HPOS*/
                                    op: perry_hir::CompareOp::Eq,
                                    left: Box::new(perry_hir::Expr::LocalGet(*state)),
                                    right: Box::new(perry_hir::Expr::Number(0.0)),
                                }),
                                then_expr: Box::new(args[4].clone()),
                                else_expr: Box::new(perry_hir::Expr::Number(0.0)),
                            },
                        )?;
                    }
                }
            }
        }
    }
    ctx.receiver_descriptors
        .dematerialize_scope(packed_scope_id);
    acc_scope.finish(ctx);
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    if record_shadow {
        ctx.local_slot_reps.remove(&matched.counter_id);
        ctx.i32_counter_slots.remove(&matched.counter_id);
    }
    ctx.current_block = slow_pre_idx;
    let slow_condition = protocol.map_or(condition, |(_, condition, _, _)| Some(condition));
    let slow_body = protocol.map_or(body, |(_, _, _, body)| body);
    lower_for_after_init(
        ctx,
        init,
        slow_condition,
        protocol.map_or(update, |(_, _, update, _)| Some(update)),
        slow_body,
        &format!("for.{loop_label}_slow"),
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = merge_idx;
    Ok(true)
}

/// #6011: cap on the |constant offset| accepted in `arr[i ± c]` accesses by
/// the range-preguarded packed-f64 loop matcher.
const PACKED_F64_RANGE_LOOP_MAX_OFFSET: i64 = 64;

#[derive(Clone, Copy)]
enum PackedF64RangeLoopBound {
    /// `i < <integer literal>`.
    Constant(i64),
    /// `i < b` where `b` is a loop-invariant plain local or module global.
    Local(u32),
}

#[derive(Clone)]
pub(super) struct PackedF64RangeArrayAccess {
    pub(super) array_id: u32,
    /// Counter-relative accesses: smallest / largest constant offset `c` over
    /// all `arr[i ± c]` accesses.
    pub(super) counter: Option<(i32, i32)>,
    /// Merged static index windows `(lo, hi)` over masked accesses
    /// (`arr[e & K]`, `arr[K1 + (e >>> k & K2)]`, … — see
    /// `collectors::static_index_window`). Dense mode only.
    pub(super) stat: Option<(i64, i64)>,
    /// #9253: at least one access used an AFFINE index — an integer-producing
    /// expression over the counter and loop-invariant integer locals, such as
    /// `a[i * size + k]`. Such an index has no compile-time window, so the
    /// entry guard proves only the receiver (shape / raw-f64 packedness /
    /// integrity) and each read pays an inline `icmp ult idx, len` with a side
    /// exit. Classic mode only: dense mode's loads carry no side exit.
    pub(super) affine: bool,
    /// The affine index trees themselves, recorded so the entry guard can try
    /// to prove the loop's whole index WINDOW: a tree linear in the counter
    /// takes its extremes at the loop's endpoints, so two preheader
    /// evaluations (counter = start, counter = bound - 1) bound every index
    /// the loop touches, and one unsigned compare each against the length
    /// licenses bounds-free raw loads in the clone. #9318's magnitude bound
    /// makes the preheader evaluations wrap-free by construction.
    pub(super) affine_exprs: Vec<perry_hir::Expr>,
    pub(super) written: bool,
}

struct PackedF64RangeLoop {
    counter_id: u32,
    /// Loop-entry counter value (`let i = <start>`), proven in `0..=i32::MAX`.
    start: i64,
    bound: PackedF64RangeLoopBound,
    /// Per-array access windows, ordered by array local id (deterministic).
    arrays: Vec<PackedF64RangeArrayAccess>,
    /// True for the read-only masked-index mode: the body may hold several
    /// scalar statements and statically-windowed (`e & K`-shaped) reads, the
    /// entry guard is the DENSE variant (window must be hole-free), and the
    /// fast loop's loads carry no hole check and no side exit (a
    /// mid-iteration side exit could double-apply earlier statement effects
    /// on re-execution).
    dense: bool,
    /// #10743: the body the GUARDED CLONES are lowered from, when it is not
    /// the body as written. Set only by the compound-assignment alias fold
    /// (`packed_f64_range_loop_compound_alias_fold`); `None` means both
    /// clones lower the same statements. The slow clone always lowers the
    /// original body, so a failed guard executes the specified evaluation
    /// order.
    fast_body: Option<Vec<Stmt>>,
}

/// #6011: range-preguarded packed-f64 versioned loop.
///
/// Matches `for (let i = k0; i < B; i++) <single statement>` where `B` is an
/// integer literal or a loop-invariant local/module-global, and every array
/// access in the body is `a[i]` / `a[i ± c]` (|c| ≤ 64) on eligible
/// number-array locals. Unlike [`match_packed_f64_versioned_loop`] the bound
/// is NOT `arr.length`, so bounds cannot be proven per-array statically —
/// instead a runtime guard validates the whole static index window
/// `[k0 + min_offset, B + max_offset)` against each array's length at loop
/// entry (hole-tolerantly: `new Array(n)` slots start as TAG_HOLE).
///
/// The body is restricted to ONE statement whose only side effect (a tracked
/// array store, or a scalar `LocalSet`/`Update`) completes after every
/// potential side exit (hole-checked loads / the store's numeric-RHS check),
/// so a side exit into the slow loop re-executes the current iteration
/// without duplicating effects.
/// Diagnostic twin of [`packed_loop_reject`] for the #6011 range matcher.
///
/// Same reasoning: the admission decision is a chain of independent
/// conditions, and when a loop unexpectedly stays on the generic path there is
/// no way to tell WHICH one declined it by reading the code. #9204 gave the
/// versioned matcher this treatment after three attempts on #9151 each guessed
/// a different gate; the range matcher had no equivalent, so #9248 guessed too
/// — and widened a predicate that was never the thing rejecting the loop.
fn range_loop_reject(reason: &'static str) -> Option<PackedF64RangeLoop> {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1")) {
        eprintln!("[range-loop] rejected: {reason}");
    }
    None
}
/// Positive twin of [`range_loop_reject`]: the decline traces say which gate
/// said no, and nothing said yes. A fixture that claims to exercise a guarded
/// fast path needs to be able to show it REACHED it — #10746 shipped a GC
/// stress whose fixtures were all declined at `body_not_admissible` before the
/// guard under test ever ran, and the traces available at the time could not
/// have revealed that.
fn range_loop_trace(what: &str) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1")) {
        eprintln!("[range-loop] admitted: {what}");
    }
}

fn match_packed_f64_range_loop(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<PackedF64RangeLoop> {
    use perry_hir::{CompareOp, Expr, UpdateOp};
    if !ctx.pending_labels.is_empty() {
        return range_loop_reject("pending_labels");
    }
    let (counter_id, start) = match init? {
        Stmt::Let {
            id,
            init: Some(init_expr),
            ..
        } => {
            let start = match init_expr {
                Expr::Integer(n) => *n,
                Expr::Number(n) if n.is_finite() && n.fract() == 0.0 => *n as i64,
                _ => return range_loop_reject("init_not_integer_literal"),
            };
            (*id, start)
        }
        _ => return range_loop_reject("init_not_a_let"),
    };
    if !(0..=i64::from(i32::MAX)).contains(&start) {
        return range_loop_reject("start_out_of_i32_range");
    }
    let (op, left, right) = match condition? {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return range_loop_reject("condition_not_compare"),
    };
    if !matches!(op, CompareOp::Lt) || !matches!(left, Expr::LocalGet(id) if *id == counter_id) {
        return range_loop_reject("compare_not_lt_on_counter");
    }
    let bound = match right {
        // Cap constants at i32::MAX - 64 so `bound + max_offset` cannot
        // overflow the guard's i32 argument.
        Expr::Integer(k)
            if (0..=i64::from(i32::MAX) - PACKED_F64_RANGE_LOOP_MAX_OFFSET).contains(k) =>
        {
            PackedF64RangeLoopBound::Constant(*k)
        }
        Expr::LocalGet(bound_id) if *bound_id != counter_id => {
            // Boxed bounds live behind a closure cell the once-per-entry load
            // below does not model. Plain locals AND module globals are fine:
            // the body walk rejects every call/await/closure, so nothing can
            // mutate the global mid-loop, and direct writes to `bound_id` in
            // cond/update/body are rejected by the invariance walker.
            if ctx.boxed_vars.contains(bound_id) {
                return range_loop_reject("bound_local_boxed");
            }
            // Repsel Phase 1: canonical-i32 bounds read through `LocalGet`
            // (materialized from the i32 slot) — accessible storage.
            if !ctx.locals.contains_key(bound_id)
                && !ctx.local_slot_reps.contains_key(bound_id)
                && !ctx.module_globals.contains_key(bound_id)
            {
                return range_loop_reject("bound_local_not_addressable");
            }
            if !local_bound_is_loop_invariant(condition?, update, body, *bound_id) {
                return range_loop_reject("bound_not_loop_invariant");
            }
            PackedF64RangeLoopBound::Local(*bound_id)
        }
        _ => return range_loop_reject("bound_shape_unsupported"),
    };
    if !matches!(
        update?,
        Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } if *id == counter_id
    ) {
        return range_loop_reject("update_not_counter_increment");
    }
    // Repsel Phase 1: canonical-i32 counters qualify — they already own the
    // shared i32 slot the versioned copies read, and the `Update`/`LocalGet`
    // lowerings maintain it.
    if !(ctx.locals.contains_key(&counter_id) || ctx.local_slot_reps.contains_key(&counter_id))
        || ctx.boxed_vars.contains(&counter_id)
        || !ctx.integer_locals.contains(&counter_id)
        || !loop_counter_bounds_are_safe(ctx, counter_id, update, body)
        || !loop_counter_entry_i32_range_is_safe(init, counter_id)
    {
        return range_loop_reject("counter_not_integer");
    }

    let bound_local = match bound {
        PackedF64RangeLoopBound::Local(b) => Some(b),
        PackedF64RangeLoopBound::Constant(_) => None,
    };
    let mut accesses: std::collections::BTreeMap<u32, PackedF64RangeArrayAccess> =
        std::collections::BTreeMap::new();
    // #9253: a leaf of an affine index (`a[i * size + k]`) is admissible when
    // it is an integer-valued local that the loop body never writes. The
    // counter is handled by the recogniser itself. Invariance is required
    // because the fast clone recomputes the index in i64 from the leaves'
    // slots: a leaf written mid-body would make the recomputation and the
    // source expression disagree.
    let affine_leaf_ok = |id: u32| -> bool {
        // The lowering materialises each leaf from its shared i32 shadow, so
        // require that shadow HERE. Matcher and lowering must admit exactly
        // the same shapes: admitting one the lowering declines emits a helper
        // call, and the clone's call-free scan then discards the whole clone
        // (the #9259 cascade).
        ctx.integer_locals.contains(&id)
            && ctx.i32_counter_slots.contains_key(&id)
            && !stmts_mutate_local(body, id)
            && !ctx.boxed_vars.contains(&id)
            && !ctx.closure_captures.contains_key(&id)
    };
    let mut fast_body: Option<Vec<Stmt>> = None;
    let dense = if packed_f64_range_loop_body_collect(
        body,
        counter_id,
        bound_local,
        &mut accesses,
        Some(&affine_leaf_ok),
    ) {
        false
    } else if let Some(folded) = packed_f64_range_loop_compound_alias_fold(body).filter(|folded| {
        // #10743: `a[i] += 1` is three statements only because of its
        // spec-mandated alias temporaries. Retry the CLASSIC walk on the
        // folded statement; everything else about the tier is unchanged.
        accesses.clear();
        packed_f64_range_loop_body_collect(
            folded,
            counter_id,
            bound_local,
            &mut accesses,
            Some(&affine_leaf_ok),
        )
    }) {
        range_loop_trace("compound_assign_alias_fold");
        fast_body = Some(folded);
        false
    } else {
        // The classic shape (one statement, counter-offset indices, stores
        // allowed, hole-tolerant with side exits) didn't match. Try the
        // read-only DENSE mode: several scalar statements, masked
        // statically-windowed indices, no stores, no side exits.
        accesses.clear();
        let mut pending_accumulators = std::collections::BTreeSet::new();
        if !packed_f64_range_loop_dense_body_collect(
            ctx,
            body,
            counter_id,
            bound_local,
            &mut accesses,
            &mut pending_accumulators,
        ) {
            // #10718: `a[i] += x; s += a[i]` reaches here as alias `Let`s
            // followed by the store, so the store's receiver is the alias,
            // not a tracked array. Fold every compound-assign alias run into
            // the statement it was minted for (the same fold the classic
            // walk retries with, generalised to several statements) and
            // retry the dense walk on the folded body. The folded body is
            // what the guarded clones lower; the slow clone keeps the
            // statements as written.
            accesses.clear();
            pending_accumulators.clear();
            let folded = packed_f64_range_loop_compound_alias_fold_all(body).filter(|folded| {
                packed_f64_range_loop_dense_body_collect(
                    ctx,
                    folded,
                    counter_id,
                    bound_local,
                    &mut accesses,
                    &mut pending_accumulators,
                )
            });
            let Some(folded) = folded else {
                return range_loop_reject("body_not_admissible");
            };
            range_loop_trace("dense_compound_assign_alias_fold");
            fast_body = Some(folded);
        }
        let collected_body: &[Stmt] = fast_body.as_deref().unwrap_or(body);
        if !pending_accumulators.is_empty() {
            // The peel above assumed each pending local numeric; that holds
            // only if the lowering will actually admit it (entry tag check +
            // numeric-preserving writes). Verify with the SAME collector and
            // the SAME array selection `emit_range_loop_accumulator_admission`
            // uses -- if the two disagree, the clone would contain a dynamic
            // `+` (a collecting call) under facts that forbid one.
            //
            // #10718: the verification passes exactly the arguments the
            // lowering's `emit_range_loop_accumulator_admission` derives —
            // the whole guarded array set and the same masked/affine flags —
            // so the two cannot disagree. (It used to demand a single array,
            // a leftover from before the accumulator walk took the set, which
            // kept `a[i] = a[i] + b[i]; s += a[i]` off the tier.)
            let array_ids: std::collections::BTreeSet<u32> = accesses.keys().copied().collect();
            let masked_reads_validated = accesses.values().any(|a| a.stat.is_some());
            let affine_reads = accesses.values().any(|a| a.affine);
            let admitted = super::stable_packed_accumulator::collect_numeric_accumulators(
                ctx,
                collected_body,
                &array_ids,
                counter_id,
                true,
                masked_reads_validated,
                affine_reads,
            );
            if !pending_accumulators.iter().all(|id| admitted.contains(id)) {
                return range_loop_reject("accumulator_not_provable");
            }
        }
        true
    };
    // The walkers admit `this.P` reads structurally. Only a proven raw-f64
    // lane is a plain load; anything else could run a getter, which in the
    // classic tier would re-run when a hole side-exits to the slow copy.
    if !body_this_reads_are_raw_f64(ctx, fast_body.as_deref().unwrap_or(body)) {
        return range_loop_reject("this_read_not_raw_f64");
    }
    if accesses.is_empty() {
        // No tracked array access — nothing for the versioned loop to win.
        return range_loop_reject("no_tracked_array_access");
    }
    for access in accesses.values() {
        let arr_id = access.array_id;
        // Written arrays keep the full fact-graph eligibility (below). Reads
        // only need a declared number-array binding in addressable storage:
        // the range guard re-validates the ACTUAL runtime array — plain-array
        // shape, raw-f64 packedness, frozen/descriptor/prototype state, and
        // the whole index window — at loop entry, and the matched body admits
        // no store/call/closure/await, so nothing can reshape the array (even
        // through an alias) between the guard and the last iteration. In
        // particular this must NOT consult the materialization-hazard /
        // array-kind facts: `mark_unknown_call_escape` blanket-hazards every
        // function-local tracked array when the function contains ANY call
        // (e.g. a `console.log` after the loop), which would keep every
        // locally-built lookup table (`const S: number[] = new Array(1024)`
        // + fill loop — the Blowfish S-box shape) off the fast path forever.
        // A wrong static hint costs one failed guard → slow loop, never
        // correctness.
        if access.written {
            if dense {
                // Dense written arrays take the READ rule (addressable, not
                // scalar-replaced) rather than the full fact-graph
                // eligibility: the same `mark_unknown_call_escape` blanket
                // hazard the comment above describes fires for the
                // `new Array(n).fill(0)` CONSTRUCTION calls of a locally
                // built buffer, which would keep every such array off the
                // store tier forever. The dense guard re-validates the ACTUAL
                // runtime array at loop entry — plain shape, raw-f64
                // packedness, integrity flags, the whole hole-free window —
                // and the matched body admits no call/closure/await, so no
                // alias can reshape it mid-loop; a store the matcher admitted
                // writes a genuine double into a validated slot, preserving
                // every guarded property. A wrong static hint costs one
                // failed guard -> slow loop, never correctness. Classic
                // (hole-tolerant) written arrays keep the full eligibility.
                if !packed_loop_array_binding_storage_is_addressable(ctx, arr_id)
                    || ctx.scalar_replaced_arrays.contains_key(&arr_id)
                {
                    return range_loop_reject("dense_written_not_addressable");
                }
            } else if !packed_loop_array_binding_is_eligible(ctx, arr_id)
                && !written_untyped_binding_is_guardable(ctx, arr_id)
            {
                return range_loop_reject("written_binding_not_eligible");
            }
        } else if !packed_loop_array_binding_storage_is_addressable(ctx, arr_id)
            || ctx.scalar_replaced_arrays.contains_key(&arr_id)
        {
            return range_loop_reject("read_binding_not_addressable");
        }
        // The guard takes i32 window endpoints; make sure `start + offset`
        // still fits (bound-side overflow is prevented by the constant cap /
        // runtime bound range check).
        if let Some((min_offset, max_offset)) = access.counter {
            let min_idx = start + i64::from(min_offset);
            let max_base = start + i64::from(max_offset);
            if !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&min_idx)
                || !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&max_base)
            {
                return range_loop_reject("counter_window_out_of_i32");
            }
        }
        if let Some((lo, hi)) = access.stat {
            // `hi + 1` must fit the guard's i32 `max_idx_exclusive` argument.
            if lo < 0 || hi >= i64::from(i32::MAX) {
                return range_loop_reject("static_window_out_of_i32");
            }
        }
        if access.counter.is_none() && access.stat.is_none() && !access.affine {
            return range_loop_reject("access_has_no_window");
        }
        // #9253: an affine index has no compile-time window by construction,
        // so its entry guard proves the RECEIVER only and each read pays an
        // inline bounds check with a side exit. Dense mode's loads have no
        // side exit, so the two are mutually exclusive; the matcher only ever
        // sets `affine` on the classic path, and this makes that explicit
        // rather than implicit in which caller passed the leaf predicate.
        if access.affine && dense {
            return range_loop_reject("affine_index_in_dense_mode");
        }
        if access.affine && access.written {
            // A store through an affine index would need the side exit to be
            // replay-safe, which the classic mode only guarantees for a single
            // statement whose one side effect happens last. Reads only.
            return range_loop_reject("affine_index_store");
        }
        if access.written {
            // Dense written arrays need only the declared number[]-ness: the
            // static fact set `packed_f64_eligible_for_guarded_store` consults
            // (PackedF64 kind, noalias, no materialization hazard) exists to
            // justify guard-FREE static claims, and its hazard bit trips on
            // the very construction calls (`new Array(n).fill(0)`) that build
            // these buffers. The dense guard re-validates the ACTUAL array —
            // shape, raw-f64 packedness, integrity, the hole-free window — at
            // every loop entry, so those static facts are not load-bearing
            // here; a wrong hint is one failed guard -> slow loop. Classic
            // (side-exiting, hole-tolerant) written arrays keep the full set.
            // #10718 store side: the two remaining tests below are DECLARED
            // STATIC TYPE / static fact-graph tests standing in front of a
            // tier whose every correctness obligation is discharged at
            // runtime. `written_untyped_binding_is_guardable` admits the
            // ordinary untyped-JavaScript array binding alongside them — see
            // that function for why the guard, not the hint, is what holds.
            let untyped_guardable = written_untyped_binding_is_guardable(ctx, arr_id);
            if !local_allows_packed_f64_loop_store(ctx, arr_id) && !untyped_guardable {
                return range_loop_reject("store_local_not_allowed");
            }
            if !dense
                && !ctx
                    .native_facts
                    .packed_f64_eligible_for_guarded_store(arr_id)
                && !untyped_guardable
            {
                return range_loop_reject("store_not_fact_eligible");
            }
        } else if !local_is_number_array(ctx, arr_id)
            && !local_is_guardable_untyped_array(ctx, arr_id)
        {
            // #6750 follow-up: read-only accesses also admit bindings with no
            // usable static ELEMENT type — an `any` parameter (the bcryptjs
            // S-box shape) and, since #10718, the ordinary untyped-JavaScript
            // `const a = new Array(n)` / `const a = []` binding, whose element
            // type erases to `any`. The entry guards/probes re-validate the
            // ACTUAL runtime value — plain-array shape, descriptors, prototype
            // pollution, frozen/sealed, the whole index window, and raw-f64
            // (hole-tolerant) packedness — so a wrong hint costs one failed
            // guard → slow loop, never correctness. Known non-array and
            // known-non-numeric static types stay excluded so ordinary
            // object/string index loops don't grow dead guard chains.
            return range_loop_reject("array_static_type_excluded");
        }
    }
    Some(PackedF64RangeLoop {
        counter_id,
        start,
        bound,
        arrays: accesses.into_values().collect(),
        dense,
        fast_body,
    })
}

/// #10743: fold a compound member assignment's alias `Let`s into its store.
///
/// HIR's `hoist_compound_member_assign` lowers `a[i] += 1` into two immutable
/// alias bindings followed by the store:
///
/// ```text
/// Let __cmpd_base_7 = LocalGet(a)
/// Let __cmpd_key_8  = LocalGet(i)
/// Expr(IndexSet { object: LocalGet(7), index: LocalGet(8),
///                 value: Binary { Add, IndexGet { LocalGet(7), LocalGet(8) }, 1 } })
/// ```
///
/// Those temporaries are LOAD-BEARING in HIR and must not be removed there.
/// The specification evaluates the base and the key exactly once and BEFORE
/// the right-hand side, and an RHS call can reassign the very bindings they
/// were read from — `a[i] += (() => { i = 1; return 5; })()` must store at the
/// index `i` held before the arrow ran. Deleting the spill in the lowering is
/// a spec violation, not an optimisation, which is why this lives in the
/// matcher instead.
///
/// Inside the matched subset the aliases are provably redundant.
/// [`packed_f64_range_loop_pure_expr_collect`] is a WHITELIST walk: it admits
/// no call, no closure, no `await`, no `Update` and no assignment anywhere in
/// the statement, and [`packed_f64_range_loop_store_collect`] routes every
/// part of the store through it. So nothing between the alias binding and the
/// store can write the locals the aliases read, and the folded statement has
/// exactly the semantics of the three it replaces.
///
/// The fold is used ONLY for the guarded fast clones. The slow clone keeps
/// the statements as written, so a failed guard — and every side exit — still
/// executes the specified evaluation order.
///
/// Why it is worth a pass of its own: `a[i] += 1` measured 277 instructions
/// per element against 24 for the byte-identical `a[i] = a[i] + 1`, purely
/// because the lowering hands the matcher three statements and the matcher
/// takes one. Unlike the general multi-statement tier (#10741) this needs no
/// mid-iteration side-exit discipline, because the folded-away statements
/// perform no stores: there is nothing to un-do when a guard fails partway.
pub(super) fn packed_f64_range_loop_compound_alias_fold(body: &[Stmt]) -> Option<Vec<Stmt>> {
    use perry_hir::Expr;
    // A computed key spills two temps, a static property (`o.f += 1`) one.
    // Anything longer is not this shape.
    if body.len() < 2 || body.len() > 3 {
        return None;
    }
    let (aliases, last) = body.split_at(body.len() - 1);
    let mut map: std::collections::HashMap<u32, Expr> = std::collections::HashMap::new();
    for stmt in aliases {
        let Stmt::Let {
            id,
            name,
            mutable: false,
            init: Some(init),
            ..
        } = stmt
        else {
            return None;
        };
        // The compiler's own compound-assign spills only. A user `const` in
        // the loop body is the general multi-statement tier's problem, not
        // this one, and admitting it here would widen the claim above beyond
        // what the name guarantees (these temps are read only by the one
        // statement they were minted for).
        if !name.starts_with("__cmpd_") {
            return None;
        }
        if !packed_f64_range_loop_alias_init_is_stable(init) {
            return None;
        }
        // Fold through the aliases bound earlier, so the replacement stored
        // here is itself alias-free; a repeated id would make that untrue.
        let mut init = init.clone();
        packed_f64_range_loop_substitute_locals(&mut init, &map);
        if map.insert(*id, init).is_some() {
            return None;
        }
    }
    if map.is_empty() {
        return None;
    }
    let [Stmt::Expr(expr)] = last else {
        return None;
    };
    let mut folded = expr.clone();
    packed_f64_range_loop_substitute_locals(&mut folded, &map);
    // Defence in depth rather than a witnessed guard, and labelled as such:
    // a WRITE to an alias (`LocalSet`/`Update`) carries its target in a field
    // the substitution above does not visit, so a surviving mention would
    // mean the fold was partial. No shape reaching here from source can
    // produce one — `pure_expr_collect` rejects both nodes outright — so this
    // cannot be made to fail by a fixture, and it is a structural assertion,
    // not a check the differential suite witnesses.
    if map
        .keys()
        .any(|id| packed_f64_range_loop_expr_touches_local(&folded, *id))
    {
        return None;
    }
    Some(vec![Stmt::Expr(folded)])
}

/// The grammar an alias initialiser may take for
/// [`packed_f64_range_loop_compound_alias_fold`]: local reads, numeric
/// literals, and `+`/`-`/`*` over them.
///
/// Two properties are needed and both follow from the grammar. The tree is
/// side-effect-free, so the folded statement may evaluate a key twice — once
/// for the read index, once for the store index — where the original
/// evaluated it once. And its value cannot change between those two
/// evaluations, because the admitted statement writes no local at all.
/// #10718: [`packed_f64_range_loop_compound_alias_fold`] over a whole
/// statement list, for the DENSE walk. Every run of compiler-minted
/// `__cmpd_*` alias `Let`s is folded into the one statement that follows it;
/// every other statement is kept as written. `None` when nothing was folded,
/// when a run cannot be folded, or when an alias is still mentioned anywhere
/// in the result.
///
/// The single-statement fold's argument carries over per run: the aliases
/// are bound immediately before their statement, nothing runs between the
/// binding and the statement, and the statement itself is a whitelisted
/// walk that writes no local. The last check makes the "read only by the
/// statement they were minted for" property structural rather than assumed:
/// a later statement that read an alias would read a slot the fast clone
/// never writes, so it rejects the fold instead.
pub(super) fn packed_f64_range_loop_compound_alias_fold_all(body: &[Stmt]) -> Option<Vec<Stmt>> {
    fn is_alias_let(stmt: &Stmt) -> Option<u32> {
        match stmt {
            Stmt::Let {
                id,
                name,
                mutable: false,
                init: Some(_),
                ..
            } if name.starts_with("__cmpd_") => Some(*id),
            _ => None,
        }
    }
    fn stmts_touch_local(stmts: &[Stmt], id: u32) -> bool {
        stmts.iter().any(|stmt| match stmt {
            Stmt::Let { init: None, .. } => false,
            Stmt::Let {
                id: bound,
                init: Some(init),
                ..
            } => *bound == id || packed_f64_range_loop_expr_touches_local(init, id),
            Stmt::Expr(expr) => packed_f64_range_loop_expr_touches_local(expr, id),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                packed_f64_range_loop_expr_touches_local(condition, id)
                    || stmts_touch_local(then_branch, id)
                    || else_branch
                        .as_deref()
                        .is_some_and(|branch| stmts_touch_local(branch, id))
            }
            // Any other statement is outside the dense grammar; answer
            // conservatively so the fold is refused rather than trusted.
            _ => true,
        })
    }
    let mut out = Vec::with_capacity(body.len());
    let mut aliases = Vec::new();
    let mut index = 0;
    while index < body.len() {
        if is_alias_let(&body[index]).is_none() {
            out.push(body[index].clone());
            index += 1;
            continue;
        }
        let start = index;
        while index < body.len() {
            match is_alias_let(&body[index]) {
                Some(id) => aliases.push(id),
                None => break,
            }
            index += 1;
        }
        if index == body.len() {
            return None;
        }
        out.extend(packed_f64_range_loop_compound_alias_fold(
            &body[start..=index],
        )?);
        index += 1;
    }
    if aliases.is_empty() || aliases.iter().any(|id| stmts_touch_local(&out, *id)) {
        return None;
    }
    Some(out)
}

fn packed_f64_range_loop_alias_init_is_stable(init: &perry_hir::Expr) -> bool {
    use perry_hir::{BinaryOp, Expr};
    match init {
        Expr::LocalGet(_) | Expr::Integer(_) | Expr::Number(_) => true,
        Expr::Binary {
            op, left, right, ..
        } => {
            matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
                && packed_f64_range_loop_alias_init_is_stable(left)
                && packed_f64_range_loop_alias_init_is_stable(right)
        }
        _ => false,
    }
}

/// Replace every `LocalGet(id)` in `expr` with `map[id]`. Replacements are
/// alias-free by construction, so a substituted subtree is not re-walked.
fn packed_f64_range_loop_substitute_locals(
    expr: &mut perry_hir::Expr,
    map: &std::collections::HashMap<u32, perry_hir::Expr>,
) {
    use perry_hir::Expr;
    if let Expr::LocalGet(id) = expr {
        if let Some(replacement) = map.get(id) {
            *expr = replacement.clone();
            return;
        }
    }
    perry_hir::walker::walk_expr_children_mut(expr, &mut |child| {
        packed_f64_range_loop_substitute_locals(child, map);
    });
}

/// Does `expr` mention `id` in ANY position — read, write, or update?
/// Wider than [`expr_mentions_local`], which only sees reads.
fn packed_f64_range_loop_expr_touches_local(expr: &perry_hir::Expr, id: u32) -> bool {
    use perry_hir::Expr;
    let hit = match expr {
        Expr::LocalGet(found) | Expr::LocalSet(found, _) | Expr::Update { id: found, .. } => {
            *found == id
        }
        _ => false,
    };
    if hit {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found {
            found = packed_f64_range_loop_expr_touches_local(child, id);
        }
    });
    found
}

/// #9253: is `index` an integer-producing expression over the loop counter and
/// loop-invariant integer locals — `k`, `i * size + k`, `k * size + j`?
///
/// This is a KIND proof, not a range proof. It deliberately does not try to
/// bound the value: `size` is typically a parameter with no callsite summary,
/// so `int_range_expr` answers `None` and any static window is unobtainable.
/// The read instead pays an unsigned `icmp ult idx, len` against the live
/// length, which rejects a negative index as a huge unsigned one and takes the
/// side exit — so non-negativity is not needed as a static fact either.
///
/// What IS needed is that the value materialises without wrapping, which the
/// lowering guarantees by computing the index in i64 from operands that are
/// each a proven i32 (`emit_object_array_write_index_i64` is the existing
/// precedent for the same arithmetic).
///
/// Leaves: the counter, any local proven integer-valued, and integer literals.
/// A non-counter local must additionally be loop-invariant — checked by the
/// caller, which has the loop body — because a leaf written inside the body
/// would make the index and the emitted i64 recomputation disagree.
/// Does `expr` read `id` anywhere? Used to keep the affine index arm to
/// counter-dependent indices; a wholly loop-invariant index belongs to a tier
/// that can prove a compile-time window for it.
fn expr_mentions_local(expr: &perry_hir::Expr, id: u32) -> bool {
    use perry_hir::Expr;
    if matches!(expr, Expr::LocalGet(found) if *found == id) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found {
            found = expr_mentions_local(child, id);
        }
    });
    found
}

/// The one affine-index admissibility test shared by the range matcher, the
/// read lowering, and the accumulator walk. If any of the three drifts, the
/// clone can contain a read the others assumed away (#9259's cascade shape),
/// so they all call this.
pub(super) fn affine_leaf_admissible(
    ctx: &FnCtx<'_>,
    index: &perry_hir::Expr,
    counter_id: u32,
) -> bool {
    let leaf_ok = |id: u32| -> bool {
        ctx.integer_locals.contains(&id)
            && ctx.i32_counter_slots.contains_key(&id)
            && !ctx.boxed_vars.contains(&id)
            && !ctx.closure_captures.contains_key(&id)
    };
    packed_f64_range_loop_index_is_affine_with(index, counter_id, &leaf_ok)
        && expr_mentions_local(index, counter_id)
        && crate::expr::affine_index_fits_i64(index)
}

fn packed_f64_range_loop_index_is_affine_with(
    index: &perry_hir::Expr,
    counter_id: u32,
    leaf_ok: &dyn Fn(u32) -> bool,
) -> bool {
    use perry_hir::{BinaryOp, Expr};
    match index {
        Expr::Integer(v) => i32::try_from(*v).is_ok(),
        Expr::Number(n) => {
            n.fract() == 0.0 && *n >= f64::from(i32::MIN) && *n <= f64::from(i32::MAX)
        }
        Expr::LocalGet(id) => *id == counter_id || leaf_ok(*id),
        // Only the operators whose i64 recomputation is exact. `Div`/`Mod`/
        // shifts are excluded: they are not wrong here so much as unproven,
        // and admitting a shape the lowering then declines would emit a helper
        // call and cost the whole clone (the #9259 cascade).
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
            left,
            right,
            ..
        } => {
            packed_f64_range_loop_index_is_affine_with(left, counter_id, leaf_ok)
                && packed_f64_range_loop_index_is_affine_with(right, counter_id, leaf_ok)
        }
        _ => false,
    }
}

/// Record an affine (window-less) access. Unlike the counter/static recorders
/// this widens nothing: there is no window to merge, and the entry guard will
/// prove the receiver rather than a range.
fn record_packed_f64_range_affine_access(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    index: &perry_hir::Expr,
) {
    let entry = accesses
        .entry(array_id)
        .or_insert(PackedF64RangeArrayAccess {
            array_id,
            counter: None,
            stat: None,
            affine: false,
            affine_exprs: Vec::new(),
            written: false,
        });
    entry.affine = true;
    entry.affine_exprs.push(index.clone());
}

fn record_packed_f64_range_access(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    offset: i32,
    written: bool,
) {
    let entry = accesses
        .entry(array_id)
        .or_insert(PackedF64RangeArrayAccess {
            array_id,
            counter: None,
            stat: None,
            affine: false,
            affine_exprs: Vec::new(),
            written,
        });
    entry.counter = Some(match entry.counter {
        None => (offset, offset),
        Some((min, max)) => (min.min(offset), max.max(offset)),
    });
    entry.written |= written;
}

/// Record a masked STORE's static window: same merge as the read recorder,
/// but the access is marked written so the matcher tail applies the written
/// eligibility set and the lowering knows the window is mutated.
fn record_packed_f64_range_static_store(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    lo: i64,
    hi: i64,
) {
    record_packed_f64_range_static_access(accesses, array_id, lo, hi);
    if let Some(entry) = accesses.get_mut(&array_id) {
        entry.written = true;
    }
}

pub(super) fn record_packed_f64_range_static_access(
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    array_id: u32,
    lo: i64,
    hi: i64,
) {
    let entry = accesses
        .entry(array_id)
        .or_insert(PackedF64RangeArrayAccess {
            array_id,
            counter: None,
            stat: None,
            affine: false,
            affine_exprs: Vec::new(),
            written: false,
        });
    entry.stat = Some(match entry.stat {
        None => (lo, hi),
        Some((cur_lo, cur_hi)) => (cur_lo.min(lo), cur_hi.max(hi)),
    });
}

/// `i` → 0, `i + c` / `c + i` → c, `i - c` → -c, with |result| ≤ 64.
fn packed_f64_range_loop_index_offset(index: &perry_hir::Expr, counter_id: u32) -> Option<i32> {
    use perry_hir::{BinaryOp, Expr};
    let offset = match index {
        Expr::LocalGet(id) if *id == counter_id => Some(0i64),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(c)) if *id == counter_id => {
                if matches!(op, BinaryOp::Sub) {
                    c.checked_neg()
                } else {
                    Some(*c)
                }
            }
            (Expr::Integer(c), Expr::LocalGet(id))
                if *id == counter_id && matches!(op, BinaryOp::Add) =>
            {
                Some(*c)
            }
            _ => None,
        },
        _ => None,
    }?;
    if offset.unsigned_abs() > PACKED_F64_RANGE_LOOP_MAX_OFFSET as u64 {
        return None;
    }
    i32::try_from(offset).ok()
}

/// Body walk for [`match_packed_f64_range_loop`]: exactly one expression
/// statement whose single side effect happens after all potential side exits.
pub(super) fn packed_f64_range_loop_body_collect(
    body: &[Stmt],
    counter_id: u32,
    bound_local: Option<u32>,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    affine_leaf_ok: Option<&dyn Fn(u32) -> bool>,
) -> bool {
    use perry_hir::Expr;
    let [Stmt::Expr(expr)] = body else {
        return false;
    };
    match expr {
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => packed_f64_range_loop_store_collect(object, index, value, counter_id, accesses),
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
            packed_f64_range_loop_store_collect(target, key, value, counter_id, accesses)
        }
        // Scalar accumulator: `sum = <pure>` / `sum += a[i]`. The LocalSet
        // completes after its RHS fully evaluates, so a hole-read side exit
        // in the RHS re-executes the iteration without a double-update. The
        // counter/bound are already proven unwritten by the walkers above;
        // the "target is not a tracked array" half is validated by the
        // caller once the access map is complete.
        Expr::LocalSet(id, value) => {
            *id != counter_id
                && Some(*id) != bound_local
                && packed_f64_range_loop_pure_expr_collect(
                    value,
                    counter_id,
                    false,
                    accesses,
                    affine_leaf_ok,
                )
                && !accesses.contains_key(id)
        }
        _ => packed_f64_range_loop_pure_expr_collect(
            expr,
            counter_id,
            false,
            accesses,
            affine_leaf_ok,
        ),
    }
}

/// #6011: module globals READ (and provably never written — the matched
/// body's only possible write target is the top-level `LocalSet`, which the
/// caller passes as `written_local`) inside the matched loop body. The
/// versioned lowering caches these into entry stack slots so LLVM can keep
/// them in registers: the raw inttoptr element stores in the fast loop
/// otherwise force a re-load of every `@perry_global_*` each iteration.
fn packed_f64_range_loop_invariant_global_reads(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    written_local: Option<u32>,
) -> Vec<u32> {
    use perry_hir::Expr;
    let [Stmt::Expr(expr)] = body else {
        return Vec::new();
    };
    let mut globals = std::collections::BTreeSet::new();
    fn walk(
        ctx: &FnCtx<'_>,
        expr: &perry_hir::Expr,
        written_local: Option<u32>,
        globals: &mut std::collections::BTreeSet<u32>,
    ) {
        if let Expr::LocalGet(id) = expr {
            if Some(*id) != written_local
                && !ctx.locals.contains_key(id)
                && ctx.module_globals.contains_key(id)
            {
                globals.insert(*id);
            }
        }
        perry_hir::walker::walk_expr_children(expr, &mut |child| {
            walk(ctx, child, written_local, globals);
        });
    }
    walk(ctx, expr, written_local, &mut globals);
    globals.into_iter().collect()
}

fn packed_f64_range_loop_store_collect(
    object: &perry_hir::Expr,
    index: &perry_hir::Expr,
    value: &perry_hir::Expr,
    counter_id: u32,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
) -> bool {
    use perry_hir::Expr;
    let Expr::LocalGet(arr_id) = object else {
        return false;
    };
    let Some(offset) = packed_f64_range_loop_index_offset(index, counter_id) else {
        return false;
    };
    if !packed_f64_range_loop_pure_expr_collect(value, counter_id, false, accesses, None) {
        return false;
    }
    record_packed_f64_range_access(accesses, *arr_id, offset, true);
    true
}

/// Body walk for the read-only DENSE range-loop mode: any number of scalar
/// statements — `const a = <pure>` / `sum = <pure>` / `n++` / bare pure
/// expressions — where every tracked array access is a READ with a
/// counter-offset or statically-windowed index. No store to a tracked array,
/// no call/closure/await, and the written scalars must be disjoint from the
/// tracked arrays, the counter, and the bound. Because the fast loop's loads
/// have no side exits, multi-statement bodies are safe: an iteration either
/// runs entirely in the fast copy or entirely in the slow copy.
fn packed_f64_range_loop_dense_body_collect(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    bound_local: Option<u32>,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    pending_accumulators: &mut std::collections::BTreeSet<u32>,
) -> bool {
    let mut written: std::collections::HashSet<u32> = std::collections::HashSet::new();
    packed_f64_range_loop_dense_stmts_collect(
        ctx,
        body,
        counter_id,
        bound_local,
        accesses,
        &mut written,
        pending_accumulators,
    )
        // Written arrays are allowed (masked stores above); a scalar `let`/set
        // shadowing a tracked array id still rejects.
        && !accesses.is_empty()
        && accesses.keys().all(|arr_id| !written.contains(arr_id))
}

/// The statement walk behind [`packed_f64_range_loop_dense_body_collect`],
/// split out so a conditional's branches can recurse into it.
///
/// `written` is threaded rather than rebuilt per branch: a scalar assigned
/// inside an `if` still shadows a tracked array id for the caller's
/// disjointness check, and rebuilding it per branch would lose that.
fn packed_f64_range_loop_dense_stmts_collect(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    bound_local: Option<u32>,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    written: &mut std::collections::HashSet<u32>,
    pending_accumulators: &mut std::collections::BTreeSet<u32>,
) -> bool {
    use perry_hir::Expr;
    for stmt in body {
        match stmt {
            Stmt::Let {
                id,
                init: Some(init),
                ..
            } => {
                if !masked_window_expression_is_non_collecting(ctx, init)
                    || !packed_f64_range_loop_pure_expr_collect(
                        init, counter_id, true, accesses, None,
                    )
                {
                    return false;
                }
                written.insert(*id);
            }
            Stmt::Let { id, init: None, .. } => {
                written.insert(*id);
            }
            Stmt::Expr(Expr::LocalSet(id, value)) => {
                if *id == counter_id || Some(*id) == bound_local {
                    return false;
                }
                // First try the plain proof; a self-accumulating write whose
                // only unprovable leaf is the target itself retries with the
                // target treated as numeric and records it as PENDING. The
                // caller then verifies every pending id against
                // `collect_numeric_accumulators` -- the same walk the lowering
                // runs -- and rejects the whole dense match otherwise, so the
                // clone never contains a write this assumption cannot cover.
                if masked_window_expression_proof(ctx, value, None).is_none() {
                    if masked_window_expression_proof(ctx, value, Some(*id)).is_none() {
                        return false;
                    }
                    pending_accumulators.insert(*id);
                }
                if !packed_f64_range_loop_pure_expr_collect(value, counter_id, true, accesses, None)
                {
                    return false;
                }
                written.insert(*id);
            }
            Stmt::Expr(expr @ Expr::Update { id, .. }) => {
                if *id == counter_id || Some(*id) == bound_local {
                    return false;
                }
                if !masked_window_expression_is_non_collecting(ctx, expr) {
                    return false;
                }
                written.insert(*id);
            }
            // `this.P = <int32>` on a raw-f64 lane of a proven `this`: the
            // value is a finite int32 by construction, so `property_set` emits
            // the plain store with no finite check and no fallback call, and
            // the store has no side exit — an iteration still runs entirely
            // in one copy.
            Stmt::Expr(Expr::PropertySet {
                object,
                property,
                value,
                ..
            }) if matches!(object.as_ref(), Expr::This) => {
                let lane = this_raw_f64_field(ctx, property);
                let i32_value = crate::expr::is_known_i32_range(ctx, value);
                let proof = masked_window_expression_proof(ctx, value, None)
                    .is_some_and(|p| p.inert && p.numeric);
                if !lane || !i32_value || !proof {
                    range_loop_reject(if !lane {
                        "this_field_not_raw_f64"
                    } else if !i32_value {
                        "this_field_store_not_i32"
                    } else {
                        "this_field_store_not_inert"
                    });
                    return false;
                }
                if !packed_f64_range_loop_pure_expr_collect(value, counter_id, true, accesses, None)
                {
                    range_loop_reject("this_field_store_not_pure");
                    return false;
                }
            }
            Stmt::Expr(expr) => {
                // Masked STORE: `a[e & K] = <RHS>` where the RHS provably
                // materializes a genuine (unboxed) double — dense mode has no
                // side exits, so a per-store value check is impossible and the
                // proof must be static. The index and RHS walks also record
                // any nested in-window reads, so the entry guard validates
                // every window the statement touches.
                if let Some((object, index, value)) = match_indexed_store_shape(expr) {
                    let perry_hir::Expr::LocalGet(arr_id) = object else {
                        return false;
                    };
                    // #10718: a COUNTER-offset store (`a[i] = a[i] + 1`,
                    // `a[i + 1] = …`) takes the same rule as a masked one.
                    // The dense guard validates the counter window
                    // `[start + min, bound + max)` exactly as it validates a
                    // static window — in bounds, hole-free, raw-f64, plain,
                    // integrity-clean — and the RHS must be a statically
                    // genuine double, so the store has no value check and no
                    // side exit. That is what makes a store legal in a
                    // multi-statement dense body: an iteration still runs
                    // entirely in one copy, so a store that already ran can
                    // never be replayed by the slow copy.
                    if let Some(offset) = packed_f64_range_loop_index_offset(index, counter_id) {
                        if !masked_window_expression_is_non_collecting(ctx, value)
                            || !dense_masked_store_rhs_is_admissible(
                                ctx, value, counter_id, accesses,
                            )
                            || !packed_f64_range_loop_pure_expr_collect(
                                value, counter_id, true, accesses, None,
                            )
                        {
                            return false;
                        }
                        record_packed_f64_range_access(accesses, *arr_id, offset, true);
                        continue;
                    }
                    if !masked_window_expression_is_non_collecting(ctx, index)
                        || !masked_window_expression_is_non_collecting(ctx, value)
                        || !dense_masked_store_rhs_is_admissible(ctx, value, counter_id, accesses)
                        || !packed_f64_range_loop_pure_expr_collect(
                            index, counter_id, true, accesses, None,
                        )
                        || !packed_f64_range_loop_pure_expr_collect(
                            value, counter_id, true, accesses, None,
                        )
                    {
                        return false;
                    }
                    let Some((lo, hi)) = crate::collectors::static_index_window(index) else {
                        return false;
                    };
                    if lo < 0 || hi >= i64::from(i32::MAX) {
                        return false;
                    }
                    record_packed_f64_range_static_store(accesses, *arr_id, lo, hi);
                    continue;
                }
                if !masked_window_expression_is_non_collecting(ctx, expr)
                    || !packed_f64_range_loop_pure_expr_collect(
                        expr, counter_id, true, accesses, None,
                    )
                {
                    return false;
                }
            }
            // #9275: a conditional whose branches are themselves admitted
            // scalar statements. The versioned tier already accepts this shape
            // (`expr_is_packed_f64_loop_safe` recurses through `Expr::Compare`,
            // and integer `c++` accumulators admit independently), so
            // `for (k = 1; k < N; k++) if (a[k] > a[k-1]) c++` got a packed
            // clone when its bound was written `arr.length` and none when it
            // was written as a literal — 4ms against 31ms for identical work.
            //
            // Dense mode is where this belongs, and its own safety argument
            // carries over unchanged: the fast loop's loads have no side
            // exits, so an iteration runs entirely in the fast copy or
            // entirely in the slow one, and a branch cannot leave a
            // half-applied iteration behind. The classic mode above cannot
            // take this — it permits a hole-read side exit that re-executes
            // the iteration, which is why it insists on a single statement
            // whose one side effect happens last.
            //
            // Reads from BOTH branches are recorded, so the entry guard
            // validates the union of the windows rather than the taken path's.
            // That is the conservative direction: a window only reachable on
            // the untaken branch can make the guard decline a loop it would
            // have run correctly, costing the clone and never correctness.
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if !masked_window_expression_is_non_collecting(ctx, condition)
                    || !packed_f64_range_loop_pure_expr_collect(
                        condition, counter_id, true, accesses, None,
                    )
                {
                    return false;
                }
                if !packed_f64_range_loop_dense_stmts_collect(
                    ctx,
                    then_branch,
                    counter_id,
                    bound_local,
                    accesses,
                    written,
                    pending_accumulators,
                ) {
                    return false;
                }
                if let Some(else_branch) = else_branch {
                    if !packed_f64_range_loop_dense_stmts_collect(
                        ctx,
                        else_branch,
                        counter_id,
                        bound_local,
                        accesses,
                        written,
                        pending_accumulators,
                    ) {
                        return false;
                    }
                }
            }
            // `break` / `continue` stay rejected here: dense mode's guarantee
            // is that the whole iteration runs in one copy, and an early exit
            // out of a branch is a shape this walk has not reasoned about.
            _ => return false,
        }
    }
    true
}

/// Match-time twin of `masked_window::masked_store_rhs_is_genuine_f64`: at
/// match time no facts are pushed yet, so an in-window read qualifies when its
/// index has a static window over a tracked LocalGet array (the collector
/// records it, so the entry guard will validate that window too), and the
/// counter local qualifies because the range matcher requires (or creates) its
/// shared i32 shadow, making every fast-clone read `sitofp i32 -> double`.
fn dense_masked_store_rhs_is_admissible(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    counter_id: u32,
    _accesses: &std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::Number(_) | Expr::Integer(_) => true,
        Expr::LocalGet(id) => *id == counter_id || ctx.i32_counter_slots.contains_key(id),
        // A counter-offset read (`a[i]`, `a[i ± c]`) is admitted too: the
        // pure walk records its window for the same dense guard, and the
        // lowering serves it from the clone's `PackedF64LoopFact` as a raw
        // load of a slot that guard proved holds a raw-f64 number (#10718).
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            matches!(object.as_ref(), Expr::LocalGet(_))
                && (packed_f64_range_loop_index_offset(index, counter_id).is_some()
                    || crate::collectors::static_index_window(index)
                        .is_some_and(|(lo, hi)| lo >= 0 && hi < i64::from(i32::MAX)))
        }
        // Float arithmetic over admitted operands — see the lowering-side
        // twin (`masked_store_rhs_is_genuine_f64`) for the argument. `%`/`**`
        // stay excluded (runtime-helper lowerings).
        Expr::Binary {
            op, left, right, ..
        } => {
            matches!(
                op,
                perry_hir::BinaryOp::Add
                    | perry_hir::BinaryOp::Sub
                    | perry_hir::BinaryOp::Mul
                    | perry_hir::BinaryOp::Div
            ) && dense_masked_store_rhs_is_admissible(ctx, left, counter_id, _accesses)
                && dense_masked_store_rhs_is_admissible(ctx, right, counter_id, _accesses)
        }
        Expr::Unary {
            op: perry_hir::UnaryOp::Neg,
            operand,
        } => dense_masked_store_rhs_is_admissible(ctx, operand, counter_id, _accesses),
        _ => false,
    }
}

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
pub(super) fn masked_window_expression_is_non_collecting(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
) -> bool {
    masked_window_expression_proof(ctx, expr, None).is_some()
}

/// Facts about a value whose evaluation has also been proved non-collecting.
/// `inert` means coercing the result cannot dispatch user code; `numeric` is
/// the stronger fact needed to distinguish numeric `+` from concatenation.
#[derive(Clone, Copy)]
struct MaskedWindowExpressionProof {
    inert: bool,
    numeric: bool,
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
fn body_this_reads_are_raw_f64(ctx: &FnCtx<'_>, stmts: &[Stmt]) -> bool {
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

fn masked_window_expression_proof(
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

/// Effect-free expression walk: tracked `a[i ± c]` reads, locals, literals and
/// pure arithmetic/Math only. Any store, call, update, closure, or index read
/// with an unrecognized receiver/index shape bails the whole match.
/// `allow_static` (dense mode) additionally admits reads whose index carries a
/// static value window (`a[e & K]`, `a[K1 + (e >>> k & K2)]`, …).
pub(super) fn packed_f64_range_loop_pure_expr_collect(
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
        // `masked_window_expression_proof` (dense mode) — and the clone's
        // call-free scan discards any copy where it lowered to a call.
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

/// #6011: lowering for [`match_packed_f64_range_loop`], modeled on
/// [`lower_packed_f64_versioned_for`]. The bound is materialized to i32 once
/// (with a runtime finite-integral check for local/global bounds), one range
/// guard runs per accessed array, and the AND of the guards picks the fast
/// loop (hole-tolerant `PackedF64LoopFact` per array; side exits resume at
/// the current `i` in the slow copy) or the slow loop.
/// Emit one range-guard call per accessed array (window endpoints merged
/// from the counter part `[start + min_offset, bound + max_offset)` and the
/// static part `[lo, hi]`), AND-reduced into a single i1.
/// #10514: heal a growth-forwarded receiver binding before the packed-range
/// loop guard judges it. The guard rejects a forwarding stub (the clone reads
/// `length` and the elements base straight off the binding), so an Array that
/// was grown by `a[i] = v` or `push` through ANOTHER reference — a parameter,
/// a field it was read from, a module global — sent every later loop over it
/// to the per-access slow clone for the rest of the program (~6x the
/// instructions per read). The repair is the element-shape preheader's
/// (#7480): follow the chain once with `js_array_refresh_local_head` and write
/// the live head back to the loop's own slot. It is gated inline on the
/// binding actually holding a forwarded `GC_TYPE_ARRAY`, so a live head pays
/// one header load and no call. Boxed bindings are skipped: their slot holds
/// the box, not the value (#11335). The guard re-loads the binding after this.
fn emit_packed_range_receiver_forwarding_repair(ctx: &mut FnCtx<'_>, array_id: u32) {
    if ctx.boxed_vars.contains(&array_id) {
        return;
    }
    let Some(slot) = ctx.locals.get(&array_id).cloned() else {
        return;
    };
    let Ok(arr0) = lower_expr(ctx, &perry_hir::Expr::LocalGet(array_id)) else {
        return;
    };
    let header_idx = ctx.new_block("packed_f64_range.fwd.header");
    let repair_idx = ctx.new_block("packed_f64_range.fwd.repair");
    let done_idx = ctx.new_block("packed_f64_range.fwd.done");
    let header_label = ctx.block_label(header_idx);
    let repair_label = ctx.block_label(repair_idx);
    let done_label = ctx.block_label(done_idx);
    let handle = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&arr0);
        let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        let tag = blk.lshr(I64, &bits, "48");
        let is_pointer = blk.icmp_eq(I64, &tag, crate::nanbox::POINTER_TAG_TOP16_I64);
        let above_band = blk.icmp_ugt(
            I64,
            &handle,
            crate::expr::receiver_range::HANDLE_BAND_TOP_LITERAL,
        );
        let below_limit = blk.icmp_ult(I64, &handle, "140737488355328");
        let ok = blk.and(I1, &is_pointer, &above_band);
        let ok = blk.and(I1, &ok, &below_limit);
        blk.cond_br(&ok, &header_label, &done_label);
        handle
    };
    ctx.current_block = header_idx;
    {
        let blk = ctx.block();
        let type_addr = blk.sub(I64, &handle, "8");
        let type_ptr = blk.inttoptr(I64, &type_addr);
        let gc_type = blk.load(I8, &type_ptr);
        let is_array = crate::target_layout::emit_gc_type_is_array(blk, I8, &gc_type);
        let flags_addr = blk.sub(I64, &handle, "7");
        let flags_ptr = blk.inttoptr(I64, &flags_addr);
        let flags = blk.load(I8, &flags_ptr);
        let forwarded_bits = blk.and(I8, &flags, "128");
        let forwarded = blk.icmp_ne(I8, &forwarded_bits, "0");
        let stale = blk.and(I1, &is_array, &forwarded);
        blk.cond_br(&stale, &repair_label, &done_label);
    }
    ctx.current_block = repair_idx;
    {
        let blk = ctx.block();
        let fresh = blk.call(DOUBLE, "js_array_refresh_local_head", &[(DOUBLE, &arr0)]);
        blk.store(DOUBLE, &fresh, &slot);
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

fn emit_packed_f64_range_guards(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    bound_i32: &str,
    guard_fn: &str,
    guard_id: &str,
) -> Result<(String, std::collections::BTreeSet<u32>)> {
    let mut all_guards_ok: Option<String> = None;
    let mut affine_window_proven: std::collections::BTreeSet<u32> = Default::default();
    for access in &matched.arrays {
        emit_packed_range_receiver_forwarding_repair(ctx, access.array_id);
        let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(access.array_id))?;
        let feedback_site_id = emit_typed_feedback_register_site(
            ctx,
            TypedFeedbackKind::ArrayElement,
            "array[packed_f64_range_loop]",
            TypedFeedbackContract::packed_f64_array_loop(),
        );
        // #9253: an affine access has no static window. A PURELY affine
        // array takes the 2-arg receiver guard (plain-array shape, raw-f64
        // packedness, integrity, the 16M sanity bounds — the per-iteration
        // instructions the issue measured). An array that ALSO has counter
        // or masked accesses must NOT skip the windowed guard below: #9294
        // took this `continue` for mixed arrays too, which left their
        // counter windows unvalidated while the counter fact still said
        // `window_validated: true` — `a[k + 1]` then read one raw slot past
        // the end at the boundary. Mixed arrays now fall through to the
        // 4-arg windowed guard, and the affine endpoint proof is appended
        // to either path.
        let purely_affine = access.affine && access.counter.is_none() && access.stat.is_none();
        if purely_affine {
            let guard_i32 = ctx.block().call(
                I32,
                "js_typed_feedback_packed_f64_array_loop_guard",
                &[(I64, &feedback_site_id), (DOUBLE, &arr_box)],
            );
            let guard_ok = ctx.block().icmp_ne(I32, &guard_i32, "0");
            all_guards_ok = Some(match all_guards_ok {
                None => guard_ok,
                Some(prev) => ctx.block().and(I1, &prev, &guard_ok),
            });
            record_packed_f64_loop_guard_artifacts(
                ctx,
                access.array_id,
                &arr_box,
                guard_id,
                PackedNumericLoopKind::F64,
            );
        }
        // Affine WINDOW proof: a tree linear in the counter takes its
        // extremes at the endpoints, so evaluating it at `start` and at
        // `bound - 1` and unsigned-comparing both against the live length
        // bounds every index the loop touches — any coefficient sign, since
        // a linear function's extremes are at the interval's ends, and a
        // negative value reads as huge unsigned. Every leaf is i32 and the
        // #9318 magnitude bound admitted the tree, so the i64 endpoint
        // evaluations cannot wrap. Non-linear trees (`k * k`) keep their
        // per-read checks; the fact records which case this array is in.
        if access.affine {
            let all_linear = access
                .affine_exprs
                .iter()
                .all(|e| crate::expr::affine_counter_occurrences(e, matched.counter_id) == 1);
            if all_linear && !access.affine_exprs.is_empty() {
                let (len64, start_i64, end_minus_1) = {
                    let blk = ctx.block();
                    let arr_bits = blk.bitcast_double_to_i64(&arr_box);
                    let arr_handle = blk.and(I64, &arr_bits, crate::nanbox::POINTER_MASK_I64);
                    let arr_ptr = blk.inttoptr(I64, &arr_handle);
                    let len32 = blk.load(I32, &arr_ptr);
                    let len64 = blk.zext(I32, &len32, I64);
                    let end64 = blk.sext(I32, bound_i32, I64);
                    let end_minus_1 = blk.sub(I64, &end64, "1");
                    (len64, matched.start.to_string(), end_minus_1)
                };
                let mut window_ok: Option<String> = None;
                let mut window_failed = false;
                'exprs: for expr in &access.affine_exprs {
                    for endpoint in [start_i64.as_str(), end_minus_1.as_str()] {
                        let value = match crate::expr::emit_affine_index_i64_with(
                            ctx,
                            expr,
                            matched.counter_id,
                            Some(endpoint),
                        ) {
                            Some(value) => value,
                            None => {
                                window_failed = true;
                                break 'exprs;
                            }
                        };
                        let in_bounds = ctx.block().icmp_ult(I64, &value, &len64);
                        window_ok = Some(match window_ok {
                            None => in_bounds,
                            Some(prev) => ctx.block().and(I1, &prev, &in_bounds),
                        });
                    }
                }
                if window_failed {
                    window_ok = None;
                }
                if let Some(ok) = window_ok {
                    all_guards_ok = Some(match all_guards_ok {
                        None => ok,
                        Some(prev) => ctx.block().and(I1, &prev, &ok),
                    });
                    affine_window_proven.insert(access.array_id);
                }
            }
        }
        if purely_affine {
            continue;
        }
        let (min_idx, max_idx): (String, String) = match (access.counter, access.stat) {
            (Some((min_off, max_off)), None) => (
                (matched.start + i64::from(min_off)).to_string(),
                ctx.block().add(I32, bound_i32, &max_off.to_string()),
            ),
            (None, Some((lo, hi))) => (lo.to_string(), (hi + 1).to_string()),
            (Some((min_off, max_off)), Some((lo, hi))) => {
                let min_c = (matched.start + i64::from(min_off)).min(lo).to_string();
                let counter_max = ctx.block().add(I32, bound_i32, &max_off.to_string());
                let static_max = (hi + 1).to_string();
                let counter_wins = ctx.block().icmp_sgt(I32, &counter_max, &static_max);
                let max_r = ctx.block().select(
                    crate::types::I1,
                    &counter_wins,
                    I32,
                    &counter_max,
                    &static_max,
                );
                (min_c, max_r)
            }
            (None, None) => unreachable!("range-loop access with no window"),
        };
        let guard_i32 = ctx.block().call(
            I32,
            guard_fn,
            &[
                (I64, &feedback_site_id),
                (DOUBLE, &arr_box),
                (I32, &min_idx),
                (I32, &max_idx),
            ],
        );
        let guard_ok = ctx.block().icmp_ne(I32, &guard_i32, "0");
        all_guards_ok = Some(match all_guards_ok {
            None => guard_ok,
            Some(prev) => ctx.block().and(I1, &prev, &guard_ok),
        });
        record_packed_f64_loop_guard_artifacts(
            ctx,
            access.array_id,
            &arr_box,
            guard_id,
            PackedNumericLoopKind::F64,
        );
    }
    Ok((
        all_guards_ok.expect("range loop matcher requires >= 1 array"),
        affine_window_proven,
    ))
}

/// Push the per-array facts for one fast-loop copy: counter accesses get a
/// `PackedF64LoopFact` (hole-tolerant only in the classic non-dense mode),
/// masked accesses get a `MaskedWindowArrayFact` (`values_i32` selects the
/// i32-tier load lowering).
fn push_packed_f64_range_facts(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    scope_id: u32,
    guard_id: &str,
    slow_pre_label: &str,
    values_i32: bool,
    allow_masked_stores: bool,
    numeric_accumulators: &[u32],
    affine_window_proven: &std::collections::BTreeSet<u32>,
) {
    // The range guard tag-tested every admitted accumulator; the scope ends
    // with the caller's `dematerialize_scope(scope_id)`.
    ctx.receiver_descriptors
        .materialize_number_locals(scope_id, numeric_accumulators);
    for access in &matched.arrays {
        if access.counter.is_some() {
            ctx.receiver_descriptors
                .materialize_packed_f64_loop(PackedF64LoopFact {
                    index_local_id: matched.counter_id,
                    array_local_id: access.array_id,
                    scope_id,
                    guard_id: guard_id.to_string(),
                    store_side_exit_label: slow_pre_label.to_string(),
                    array_kind: PackedNumericLoopKind::F64,
                    // Dense mode proved the window hole-free — loads need no
                    // hole check / side exit. Classic range mode stays
                    // hole-tolerant.
                    allow_holes: !matched.dense,
                    window_validated: true,
                    affine_indices: false,
                });
        }
        // #9253: an affine access publishes a receiver-only fact. No window
        // was validated, so reads bounds-check per access; holes are excluded
        // because the receiver guard proves fully-packed raw f64.
        if access.affine {
            ctx.receiver_descriptors
                .materialize_packed_f64_loop(PackedF64LoopFact {
                    index_local_id: matched.counter_id,
                    array_local_id: access.array_id,
                    scope_id,
                    guard_id: guard_id.to_string(),
                    store_side_exit_label: slow_pre_label.to_string(),
                    array_kind: PackedNumericLoopKind::F64,
                    allow_holes: false,
                    // True when the entry guard proved this array's whole affine
                    // window at the loop's endpoints — the reads then skip both
                    // the range clamp and the per-read bounds check.
                    window_validated: affine_window_proven.contains(&access.array_id),
                    affine_indices: true,
                });
        }
        if let Some((lo, hi)) = access.stat {
            // The guard has passed: the array behind the poll-refreshed
            // handle cache is a validated plain array, so its element base
            // can be derived once here (and again after every fired poll).
            let elements_slot = (!crate::stmt::loops::this_field_fast_off())
                .then(|| {
                    ctx.receiver_descriptors
                        .base_handle_slot(access.array_id)
                        .map(str::to_owned)
                })
                .flatten()
                .map(|handle_slot| {
                    let slot = ctx.func.alloca_entry(I64);
                    let blk = ctx.block();
                    let handle = blk.load(I64, &handle_slot);
                    let elements = blk.array_elements_addr(&handle);
                    blk.store(I64, &elements, &slot);
                    slot
                });
            ctx.receiver_descriptors.materialize_masked_window_array(
                crate::expr::MaskedWindowArrayFact {
                    array_local_id: access.array_id,
                    scope_id,
                    guard_id: guard_id.to_string(),
                    min_idx: lo,
                    max_idx_exclusive: hi + 1,
                    values_i32,
                    elem: crate::expr::MaskedWindowElem::PlainF64,
                    allows_stores: allow_masked_stores,
                    elements_slot,
                },
            );
        }
    }
}

/// #6750 follow-up: one `js_typed_feedback_masked_window_ta_kind` probe call
/// per accessed array (O(1) each: registry lookup + length compare). Returns
/// the first array's kind code plus an i1 "every array probed to the same
/// code" (None for a single array). The caller branches into the matching
/// typed-array fast copy only when all arrays agree on a non-NONE code —
/// heterogeneous mixes fall through to the plain-array guard tiers.
fn emit_masked_window_ta_probes(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
) -> Result<(String, Option<String>)> {
    let mut first_kind: Option<String> = None;
    let mut all_same: Option<String> = None;
    for access in &matched.arrays {
        let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(access.array_id))?;
        let feedback_site_id = emit_typed_feedback_register_site(
            ctx,
            TypedFeedbackKind::ArrayElement,
            "array[masked_window_ta_probe]",
            TypedFeedbackContract::masked_window_ta_probe(),
        );
        let (lo, hi) = access
            .stat
            .expect("TA tier probes require static-window accesses");
        let min_idx = lo.to_string();
        let max_idx = (hi + 1).to_string();
        let kind = ctx.block().call(
            I32,
            "js_typed_feedback_masked_window_ta_kind",
            &[
                (I64, &feedback_site_id),
                (DOUBLE, &arr_box),
                (I32, &min_idx),
                (I32, &max_idx),
            ],
        );
        match &first_kind {
            None => first_kind = Some(kind),
            Some(first) => {
                let first = first.clone();
                let same = ctx.block().icmp_eq(I32, &kind, &first);
                all_same = Some(match all_same.take() {
                    None => same,
                    Some(prev) => ctx.block().and(I1, &prev, &same),
                });
            }
        }
    }
    Ok((
        first_kind.expect("range loop matcher requires >= 1 array"),
        all_same,
    ))
}

/// Lower one masked-window typed-array fast copy: hoist each array's element-0
/// data pointer (`js_typed_array_masked_window_data_ptr` — stable for the
/// call-free copy), push per-array facts carrying the tier's element kind, and
/// emit the loop with the shared i32 bound.
#[allow(clippy::too_many_arguments)]
fn lower_masked_window_ta_tier(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    guard_id: &str,
    loop_label: &str,
    values_i32: bool,
    make_elem: fn(String) -> crate::expr::MaskedWindowElem,
    bound_i32: &str,
    merge_label: &str,
) -> Result<()> {
    let mut hoisted: Vec<(u32, crate::expr::MaskedWindowElem)> = Vec::new();
    for access in &matched.arrays {
        let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(access.array_id))?;
        let data_ptr = ctx.block().call(
            I64,
            "js_typed_array_masked_window_data_ptr",
            &[(DOUBLE, &arr_box)],
        );
        hoisted.push((access.array_id, make_elem(data_ptr)));
    }
    let scope_id = ctx.next_loop_proof_scope_id();
    for (access, (arr_id, elem)) in matched.arrays.iter().zip(hoisted) {
        let (lo, hi) = access
            .stat
            .expect("TA tiers require static-window accesses");
        ctx.receiver_descriptors.materialize_masked_window_array(
            crate::expr::MaskedWindowArrayFact {
                array_local_id: arr_id,
                scope_id,
                guard_id: guard_id.to_string(),
                min_idx: lo,
                max_idx_exclusive: hi + 1,
                values_i32,
                elem,
                allows_stores: false,
                elements_slot: None,
            },
        );
    }
    lower_for_after_init_with_i32_bound(
        ctx,
        init,
        condition,
        update,
        body,
        loop_label,
        Some((matched.counter_id, bound_i32.to_string())),
    )?;
    ctx.receiver_descriptors.dematerialize_scope(scope_id);
    if !ctx.block().is_terminated() {
        ctx.block().br(merge_label);
    }
    Ok(())
}

fn lower_packed_f64_range_versioned_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    let Some(matched) = match_packed_f64_range_loop(ctx, init, condition, update, body) else {
        return Ok(false);
    };
    // The inline load/store fast paths read the counter through its i32
    // shadow slot; without one the versioned copy would win nothing.
    let mut counter_i32_was_fresh = false;
    if !ctx.i32_counter_slots.contains_key(&matched.counter_id) {
        // The Let site only allocates the shadow for *directly* index-used
        // locals; a masked index (`S[i & 1023]`) hides the counter from that
        // analysis. With a CONSTANT bound the counter provably stays in i32
        // range (the matcher caps constants at `i32::MAX - 64`), so allocate
        // the parallel slot here — mirroring the `i < n` local-bound path in
        // `lower_for`. Runtime local bounds keep requiring a pre-existing
        // slot (their range is only proven inside this lowering, after the
        // slot would already be live).
        if !matches!(matched.bound, PackedF64RangeLoopBound::Constant(_))
            || !ctx.integer_locals.contains(&matched.counter_id)
        {
            return Ok(false);
        }
        let Some(counter_slot) = ctx.locals.get(&matched.counter_id).cloned() else {
            return Ok(false);
        };
        let i32_slot = ctx.func.alloca_entry(I32);
        let cur_dbl = ctx.block().load(DOUBLE, &counter_slot);
        let cur_i32 = ctx.block().fptosi(DOUBLE, &cur_dbl, I32);
        ctx.block().store(I32, &cur_i32, &i32_slot);
        ctx.i32_counter_slots.insert(matched.counter_id, i32_slot);
        counter_i32_was_fresh = true;
    }

    // Cache loop-invariant module-global reads (e.g. `alpha` in the EMA
    // recurrence) into entry stack slots and alias them into `ctx.locals`
    // for the duration of both loop copies. The matched body cannot write
    // them (its only writable target is the top-level LocalSet, which is
    // excluded) and contains no calls/closures/awaits, so the cached value
    // is exact for the whole loop — and, unlike a `@perry_global_*` load,
    // a non-escaping alloca is promotable to a register even with the fast
    // loop's raw inttoptr element stores in the way.
    //
    // #10743: the GUARDED CLONES lower `fast_body` — the body as written
    // unless the compound-assignment alias fold rewrote it. The SLOW clone
    // always lowers `body`, so a failed guard executes the evaluation order
    // the specification requires. Caching a module global is shared by both
    // copies, which stays correct for the folded shape by the same argument
    // as for every other matched body: it contains no call, closure or await,
    // so nothing can write the global between the two loop entries.
    let fast_body: &[Stmt] = matched.fast_body.as_deref().unwrap_or(body);
    let written_local = match fast_body {
        [Stmt::Expr(perry_hir::Expr::LocalSet(id, _))] => Some(*id),
        _ => None,
    };
    let mut global_override_ids: Vec<u32> = Vec::new();
    for gid in packed_f64_range_loop_invariant_global_reads(ctx, fast_body, written_local) {
        let Some(global_name) = ctx.module_globals.get(&gid).cloned() else {
            continue;
        };
        let slot = ctx.func.alloca_entry(DOUBLE);
        // #11590: the cache is a COPY of a GC root, so it must be a root too.
        // Both clones' entry guards are runtime calls, and the SLOW clone
        // polls on its back-edge and reaches `js_dyn_index_set_strict` (which
        // grows the array) every iteration. An evacuating minor rewrites
        // `@perry_global_*` but not a bare alloca, so an unrooted cache of a
        // heap receiver (`let d: any = []; for (…) d[j] = …` with `d` read by
        // some function) handed from-space to the very next store. A value
        // proven non-pointer by the shared shadow-slot predicate stays a bare,
        // register-promotable alloca, which is what the cache exists for.
        let may_hold_pointer = !crate::expr::expr_is_known_non_pointer_shadow_value(
            ctx,
            &perry_hir::Expr::LocalGet(gid),
        );
        if may_hold_pointer {
            // `root_entry_alloca` hoists the bind into entry setup, so seed
            // the slot before the collector can dereference it.
            let undefined =
                crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            ctx.func.entry_allocas_push_store(DOUBLE, &undefined, &slot);
        }
        let val = crate::codegen::global_transfer::load_module_global(ctx, gid, &global_name);
        ctx.block().store(DOUBLE, &val, &slot);
        if may_hold_pointer {
            crate::expr::root_entry_alloca(ctx, &slot);
        }
        ctx.locals.insert(gid, slot);
        global_override_ids.push(gid);
    }

    let fast_pre_idx = ctx.new_block("packed_f64_range.loop.fast.preheader");
    let slow_pre_idx = ctx.new_block("packed_f64_range.loop.slow.preheader");
    let merge_idx = ctx.new_block("packed_f64_range.loop.merge");
    let fast_pre_label = ctx.block_label(fast_pre_idx);
    let slow_pre_label = ctx.block_label(slow_pre_idx);
    let merge_label = ctx.block_label(merge_idx);

    let bound_i32: String = match matched.bound {
        PackedF64RangeLoopBound::Constant(k) => k.to_string(),
        PackedF64RangeLoopBound::Local(bound_id) => {
            // One-time finite-integral-i32 materialization of the bound.
            // Non-number / NaN / fractional / out-of-range bounds keep full
            // JS trip-count semantics in the slow loop. The upper cap leaves
            // room for `bound + max_offset` in i32. The fptosi lives in its
            // own guarded block so its result is never poison when used.
            let bound_d = lower_expr(ctx, &perry_hir::Expr::LocalGet(bound_id))?;
            let is_number = emit_js_value_is_number(ctx, &bound_d);
            let range_idx = ctx.new_block("packed_f64_range.bound.range");
            let convert_idx = ctx.new_block("packed_f64_range.bound.convert");
            let guards_idx = ctx.new_block("packed_f64_range.guards");
            let range_label = ctx.block_label(range_idx);
            let convert_label = ctx.block_label(convert_idx);
            let guards_label = ctx.block_label(guards_idx);
            ctx.block()
                .cond_br(&is_number, &range_label, &slow_pre_label);

            ctx.current_block = range_idx;
            let ge_zero = ctx.block().fcmp("oge", &bound_d, "0.0");
            let le_max = {
                let max_literal = format!(
                    "{:.1}",
                    (i64::from(i32::MAX) - PACKED_F64_RANGE_LOOP_MAX_OFFSET) as f64
                );
                ctx.block().fcmp("ole", &bound_d, &max_literal)
            };
            let in_range = ctx.block().and(I1, &ge_zero, &le_max);
            ctx.block()
                .cond_br(&in_range, &convert_label, &slow_pre_label);

            ctx.current_block = convert_idx;
            let bound_i32 = ctx.block().fptosi(DOUBLE, &bound_d, I32);
            let roundtrip = ctx.block().sitofp(I32, &bound_i32, DOUBLE);
            let is_integral = ctx.block().fcmp("oeq", &roundtrip, &bound_d);
            ctx.block()
                .cond_br(&is_integral, &guards_label, &slow_pre_label);

            ctx.current_block = guards_idx;
            bound_i32
        }
    };

    if matched.dense {
        // #6750 follow-up: typed-array tiers ahead of the plain-array guard
        // chain, for loops whose accessed bindings include at least one with
        // no usable static type (an `any` parameter — the bcryptjs shape; a
        // declared `number[]` loop keeps exactly the previous tier chain and
        // never pays a probe). One O(1) probe per array classifies the actual
        // runtime receiver; when every array agrees on Int32Array / Uint32Array
        // / Float64Array the matching fast copy loads elements inline through
        // the hoisted data pointer (width-correct, no per-access call). Any
        // disagreement or non-TA receiver falls through to the plain tiers,
        // whose runtime guards reject typed arrays. Counter-offset accesses
        // keep assuming plain raw-f64 storage, so the TA tiers require every
        // access to carry a static window.
        let has_stores = matched.arrays.iter().any(|access| access.written);
        // The TA tiers' fast copies hoist a data pointer and serve READS only;
        // a store-admitting body would fall to a generic per-store call inside
        // the "call-free" copy. Store loops skip straight to the plain tiers.
        let ta_tiers_apply = !has_stores
            && matched
                .arrays
                .iter()
                .all(|access| access.counter.is_none() && access.stat.is_some())
            && matched
                .arrays
                .iter()
                .any(|access| !local_is_number_array(ctx, access.array_id));
        if ta_tiers_apply {
            let ta_i32_pre_idx = ctx.new_block("packed_f64_range.loop.ta_i32.preheader");
            let ta_u32_pre_idx = ctx.new_block("packed_f64_range.loop.ta_u32.preheader");
            let ta_f64_pre_idx = ctx.new_block("packed_f64_range.loop.ta_f64.preheader");
            let ta_try_u32_idx = ctx.new_block("packed_f64_range.ta.try_u32");
            let ta_try_f64_idx = ctx.new_block("packed_f64_range.ta.try_f64");
            let ta_plain_idx = ctx.new_block("packed_f64_range.ta.plain");
            let ta_i32_pre_label = ctx.block_label(ta_i32_pre_idx);
            let ta_u32_pre_label = ctx.block_label(ta_u32_pre_idx);
            let ta_f64_pre_label = ctx.block_label(ta_f64_pre_idx);
            let ta_try_u32_label = ctx.block_label(ta_try_u32_idx);
            let ta_try_f64_label = ctx.block_label(ta_try_f64_idx);
            let ta_plain_label = ctx.block_label(ta_plain_idx);

            let (kind0, all_same) = emit_masked_window_ta_probes(ctx, &matched)?;
            // Kind codes: keep in sync with MASKED_WINDOW_TA_KIND_* in
            // perry-runtime/src/typed_feedback.rs.
            let tier_select = |ctx: &mut FnCtx<'_>, code: &str| {
                let is_code = ctx.block().icmp_eq(I32, &kind0, code);
                match &all_same {
                    Some(same) => ctx.block().and(I1, same, &is_code),
                    None => is_code,
                }
            };
            let is_i32 = tier_select(ctx, "1");
            ctx.block()
                .cond_br(&is_i32, &ta_i32_pre_label, &ta_try_u32_label);
            ctx.current_block = ta_try_u32_idx;
            let is_u32 = tier_select(ctx, "2");
            ctx.block()
                .cond_br(&is_u32, &ta_u32_pre_label, &ta_try_f64_label);
            ctx.current_block = ta_try_f64_idx;
            let is_f64 = tier_select(ctx, "3");
            ctx.block()
                .cond_br(&is_f64, &ta_f64_pre_label, &ta_plain_label);

            ctx.current_block = ta_i32_pre_idx;
            lower_masked_window_ta_tier(
                ctx,
                &matched,
                init,
                condition,
                update,
                fast_body,
                "masked_window_ta_i32",
                "for.packed_f64_range_fast_ta_i32",
                true,
                |data_ptr| crate::expr::MaskedWindowElem::TaI32 { data_ptr },
                &bound_i32,
                &merge_label,
            )?;
            ctx.current_block = ta_u32_pre_idx;
            lower_masked_window_ta_tier(
                ctx,
                &matched,
                init,
                condition,
                update,
                fast_body,
                "masked_window_ta_u32",
                "for.packed_f64_range_fast_ta_u32",
                false,
                |data_ptr| crate::expr::MaskedWindowElem::TaU32 { data_ptr },
                &bound_i32,
                &merge_label,
            )?;
            ctx.current_block = ta_f64_pre_idx;
            lower_masked_window_ta_tier(
                ctx,
                &matched,
                init,
                condition,
                update,
                fast_body,
                "masked_window_ta_f64",
                "for.packed_f64_range_fast_ta_f64",
                false,
                |data_ptr| crate::expr::MaskedWindowElem::TaF64 { data_ptr },
                &bound_i32,
                &merge_label,
            )?;
            ctx.current_block = ta_plain_idx;
        }

        // Read-only dense mode: two guard tiers. The i32 tier additionally
        // proves every window value is an i32-representable integer, so its
        // fast copy materializes loads with a bare exact `fptosi` (bit-mixing
        // chains stay in integer registers); the f64 tier keeps raw-double
        // loads for float lookup tables. Either failing falls through.
        //
        // A store-admitting dense loop uses ONLY the f64 tier: a store of a
        // genuine double could break the i32 tier's all-slots-i32 loading
        // proof mid-loop, and the f64 tier's raw loads/stores need no such
        // claim.
        if has_stores {
            let (ok_f64, _) = emit_packed_f64_range_guards(
                ctx,
                &matched,
                &bound_i32,
                "js_typed_feedback_packed_f64_range_loop_guard_dense",
                "packed_f64_range_loop_guard_dense",
            )?;
            ctx.block()
                .cond_br(&ok_f64, &fast_pre_label, &slow_pre_label);
        } else {
            let try_f64_idx = ctx.new_block("packed_f64_range.dense.try_f64");
            let try_f64_label = ctx.block_label(try_f64_idx);
            let fast_i32_pre_idx = ctx.new_block("packed_f64_range.loop.fast_i32.preheader");
            let fast_i32_pre_label = ctx.block_label(fast_i32_pre_idx);

            let (ok_i32, _) = emit_packed_f64_range_guards(
                ctx,
                &matched,
                &bound_i32,
                "js_typed_feedback_packed_f64_range_loop_guard_dense_i32",
                "packed_f64_range_loop_guard_dense_i32",
            )?;
            ctx.block()
                .cond_br(&ok_i32, &fast_i32_pre_label, &try_f64_label);

            ctx.current_block = try_f64_idx;
            let (ok_f64, _) = emit_packed_f64_range_guards(
                ctx,
                &matched,
                &bound_i32,
                "js_typed_feedback_packed_f64_range_loop_guard_dense",
                "packed_f64_range_loop_guard_dense",
            )?;
            ctx.block()
                .cond_br(&ok_f64, &fast_pre_label, &slow_pre_label);

            ctx.current_block = fast_i32_pre_idx;
            let scope_i32 = ctx.next_loop_proof_scope_id();
            let mut acc_scope = emit_range_loop_accumulator_admission(
                ctx,
                &matched,
                fast_body,
                &slow_pre_label,
                "packed_f64_range.fast_i32",
            );
            let range_receiver_ids: Vec<u32> = matched
                .arrays
                .iter()
                .map(|access| access.array_id)
                .collect();
            acc_scope.hoist_receivers(ctx, &range_receiver_ids);
            let fact_side_exit = acc_scope.fact_side_exit(&slow_pre_label);
            push_packed_f64_range_facts(
                ctx,
                &matched,
                scope_i32,
                "packed_f64_range_loop_guard_dense_i32",
                &fact_side_exit,
                true,
                false,
                &acc_scope.accumulators,
                &Default::default(),
            );
            let saved_stride = ctx.poll_stride_counter_slot.take();
            ctx.poll_stride_counter_slot = ctx.i32_counter_slots.get(&matched.counter_id).cloned();
            lower_for_after_init_with_i32_bound(
                ctx,
                init,
                condition,
                update,
                fast_body,
                "for.packed_f64_range_fast_i32",
                Some((matched.counter_id, bound_i32.clone())),
            )?;
            ctx.poll_stride_counter_slot = saved_stride;
            ctx.receiver_descriptors.dematerialize_scope(scope_i32);
            acc_scope.finish(ctx);
            if !ctx.block().is_terminated() {
                ctx.block().br(&merge_label);
            }
        }

        ctx.current_block = fast_pre_idx;
        let scope_f64 = ctx.next_loop_proof_scope_id();
        let mut acc_scope = emit_range_loop_accumulator_admission(
            ctx,
            &matched,
            fast_body,
            &slow_pre_label,
            "packed_f64_range.fast",
        );
        let range_receiver_ids: Vec<u32> = matched
            .arrays
            .iter()
            .map(|access| access.array_id)
            .collect();
        acc_scope.hoist_receivers(ctx, &range_receiver_ids);
        let fact_side_exit = acc_scope.fact_side_exit(&slow_pre_label);
        push_packed_f64_range_facts(
            ctx,
            &matched,
            scope_f64,
            "packed_f64_range_loop_guard_dense",
            &fact_side_exit,
            false,
            has_stores,
            &acc_scope.accumulators,
            &Default::default(),
        );
        let saved_stride = ctx.poll_stride_counter_slot.take();
        ctx.poll_stride_counter_slot = ctx.i32_counter_slots.get(&matched.counter_id).cloned();
        lower_for_after_init_with_i32_bound(
            ctx,
            init,
            condition,
            update,
            fast_body,
            "for.packed_f64_range_fast",
            Some((matched.counter_id, bound_i32.clone())),
        )?;
        ctx.poll_stride_counter_slot = saved_stride;
        ctx.receiver_descriptors.dematerialize_scope(scope_f64);
        acc_scope.finish(ctx);
        if !ctx.block().is_terminated() {
            ctx.block().br(&merge_label);
        }
    } else {
        let (all_guards_ok, affine_window_proven) = emit_packed_f64_range_guards(
            ctx,
            &matched,
            &bound_i32,
            "js_typed_feedback_packed_f64_range_loop_guard",
            "packed_f64_range_loop_guard",
        )?;
        ctx.block()
            .cond_br(&all_guards_ok, &fast_pre_label, &slow_pre_label);

        let packed_scope_id = ctx.next_loop_proof_scope_id();

        ctx.current_block = fast_pre_idx;
        let mut acc_scope = emit_range_loop_accumulator_admission(
            ctx,
            &matched,
            fast_body,
            &slow_pre_label,
            "packed_f64_range.classic",
        );
        let range_receiver_ids: Vec<u32> = matched
            .arrays
            .iter()
            .map(|access| access.array_id)
            .collect();
        acc_scope.hoist_receivers(ctx, &range_receiver_ids);
        let fact_side_exit = acc_scope.fact_side_exit(&slow_pre_label);
        push_packed_f64_range_facts(
            ctx,
            &matched,
            packed_scope_id,
            "packed_f64_range_loop_guard",
            &fact_side_exit,
            false,
            false,
            &acc_scope.accumulators,
            &affine_window_proven,
        );
        let saved_stride = ctx.poll_stride_counter_slot.take();
        ctx.poll_stride_counter_slot = ctx.i32_counter_slots.get(&matched.counter_id).cloned();
        lower_for_after_init_with_i32_bound(
            ctx,
            init,
            condition,
            update,
            fast_body,
            "for.packed_f64_range_fast",
            Some((matched.counter_id, bound_i32.clone())),
        )?;
        ctx.poll_stride_counter_slot = saved_stride;
        ctx.receiver_descriptors
            .dematerialize_scope(packed_scope_id);
        acc_scope.finish(ctx);
        if !ctx.block().is_terminated() {
            ctx.block().br(&merge_label);
        }
    }

    ctx.current_block = slow_pre_idx;
    // The arrays this tier refused (not packed numbers) may still be region
    // arrays (S3): their element reads are then bare in the split loop.
    lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        body,
        "for.packed_f64_range_slow",
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    for gid in &global_override_ids {
        ctx.locals.remove(gid);
    }
    if counter_i32_was_fresh {
        ctx.i32_counter_slots.remove(&matched.counter_id);
    }
    ctx.current_block = merge_idx;
    Ok(true)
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

fn record_packed_f64_loop_guard_artifacts(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
    arr_box: &str,
    guard_id: &str,
    array_kind: PackedNumericLoopKind,
) {
    let guarded_arr = LoweredValue::js_value(arr_box.to_string());
    ctx.record_lowered_value_with_access_mode_and_facts(
        array_kind.guard_expr_kind(),
        Some(arr_id),
        array_kind.guard_consumer(),
        &guarded_arr,
        Some(BoundsState::Guarded {
            guard_id: guard_id.to_string(),
        }),
        None,
        Some(BufferAccessMode::CheckedNative),
        None,
        None,
        None,
        vec![
            array_kind_fact(
                Some(arr_id),
                "consumed",
                array_kind.array_kind_label(),
                None,
            ),
            raw_f64_layout_fact(Some(arr_id), "consumed", guard_id, None),
        ],
        Vec::new(),
        false,
        false,
        vec![
            format!("loop_versioning={}", array_kind.loop_label()),
            "index_range=nonnegative_i32".to_string(),
            "length_range=guarded_i32".to_string(),
            "storage_layout=raw_f64_numeric_slots".to_string(),
        ],
    );

    let fallback_arr = LoweredValue::js_value(arr_box.to_string());
    ctx.record_lowered_value_with_access_mode_and_facts(
        array_kind.guard_expr_kind(),
        Some(arr_id),
        array_kind.fallback_consumer(),
        &fallback_arr,
        Some(BoundsState::Unknown),
        None,
        Some(BufferAccessMode::DynamicFallback),
        Some(MaterializationReason::RuntimeApi),
        None,
        None,
        Vec::new(),
        vec![
            array_kind_fact(
                Some(arr_id),
                "rejected",
                array_kind.array_kind_label(),
                Some(MaterializationReason::RuntimeApi),
            ),
            raw_f64_layout_fact(
                Some(arr_id),
                "rejected",
                guard_id,
                Some(MaterializationReason::RuntimeApi),
            ),
            raw_f64_layout_fact(
                Some(arr_id),
                "invalidated",
                "runtime_api",
                Some(MaterializationReason::RuntimeApi),
            ),
        ],
        false,
        false,
        vec![format!(
            "loop_versioning={}_fallback",
            array_kind.loop_label()
        )],
    );
}

fn record_loop_array_length_effect(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
    effect: LoopArrayLengthEffect,
    consumed: bool,
) {
    let lowered = LoweredValue::js_value("0.0");
    let fact = effect_fact(
        Some(arr_id),
        if consumed { "consumed" } else { "rejected" },
        effect.detail(),
        effect.materialization_reason(),
    );
    let mut consumed_facts = Vec::new();
    let mut rejected_facts = Vec::new();
    if consumed {
        consumed_facts.push(fact);
    } else {
        rejected_facts.push(fact);
    }
    ctx.record_lowered_value_with_access_mode_and_facts(
        "LoopArrayLengthEffect",
        Some(arr_id),
        "loop_array_length_effect",
        &lowered,
        None,
        None,
        None,
        None,
        None,
        None,
        consumed_facts,
        rejected_facts,
        false,
        false,
        vec![
            format!("loop_length_effect={}", effect.detail()),
            format!(
                "loop_length_proof={}",
                if consumed { "accepted" } else { "rejected" }
            ),
        ],
    );
}

/// Diagnostic for `match_packed_f64_versioned_loop`'s rejection points.
///
/// The admission decision is a chain of independent conditions, and when a loop
/// unexpectedly stays on the generic path there is no way to tell WHICH one
/// declined it by reading the code — three separate attempts on #9151 each
/// found a different gate by guessing. `PERRY_PACKED_LOOP_TRACE=1` prints the
/// reason instead, turning that into one run.
fn packed_loop_reject(reason: &'static str) -> Option<PackedF64VersionedLoop> {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1")) {
        eprintln!("[packed-loop] rejected: {reason}");
    }
    None
}

fn match_packed_f64_versioned_loop(
    ctx: &FnCtx<'_>,
    init: Option<&perry_hir::Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    proven_record_counter: bool,
) -> Option<PackedF64VersionedLoop> {
    if !ctx.pending_labels.is_empty() {
        return packed_loop_reject("pending_labels");
    }
    // Check mode: a loop kept by a named length is witnessed in the
    // ordinary loop's condition block only (`named_len`).
    let unwitnessed = |hoist: &LengthHoist| hoist.named && crate::verify_facts::enabled();
    // The clone this match builds is entered only when no call survived in
    // its emitted blocks (`fast_clone_not_call_free`): that scan, not the
    // walker, is its proof that no program code runs, so the walker does
    // not ask (`crate::quiet`).
    let ordinary_hoist = condition
        .and_then(|cond| classify_for_length_hoist_impl(ctx, cond, update, body, false, false))
        .filter(|hoist| !unwitnessed(hoist));
    let hoist = ordinary_hoist
        .or_else(|| {
            condition
                .and_then(|cond| {
                    classify_for_length_hoist_impl(ctx, cond, update, body, true, false)
                })
                .filter(|hoist| !unwitnessed(hoist))
        })
        .or_else(|| {
            // #9253 flagged this as the one SILENT gate in the matcher: a loop
            // whose bound is not `arr.length` exits here before any of the named
            // rejects below can fire, which made every literal- or param-bounded
            // loop invisible to the trace.
            let _ = packed_loop_reject("no_length_hoist");
            None
        })?;
    if !matches!(hoist.op, perry_hir::CompareOp::Lt) || hoist.lhs_addend != 0 {
        return packed_loop_reject("compare_op_not_lt");
    }
    if (!ctx.integer_locals.contains(&hoist.counter_id) && !proven_record_counter)
        || !loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
        || !loop_counter_entry_i32_range_is_safe(init, hoist.counter_id)
    {
        return packed_loop_reject("counter_not_integer");
    }
    let store_array_kind =
        supported_packed_numeric_loop_store_kind(ctx, body, hoist.arr_id, hoist.counter_id);
    // A call-free READ body earns the same relaxation the store arm below
    // documents: the entry guard revalidates the actual receiver/layout and
    // the matched body cannot call out or invalidate it, so the conservative
    // whole-function materialization hazard (tripped by the very
    // `new Array(n).fill(0)` construction calls that build these buffers) is
    // not load-bearing. A wrong static hint is one failed guard -> slow
    // clone, never a wrong answer.
    let read_body_is_safe = store_array_kind.is_none()
        && body
            .iter()
            .all(|stmt| stmt_is_packed_f64_loop_safe(ctx, stmt, hoist.arr_id, hoist.counter_id));
    // The relaxed classifier above once served only the exact guarded store
    // loop; call-free read bodies now qualify by the argument above. Every
    // other body keeps the ordinary materialization-hazard gate.
    if ordinary_hoist.is_none() && store_array_kind.is_none() && !read_body_is_safe {
        return packed_loop_reject("body_not_admissible");
    }
    let binding_is_eligible = if store_array_kind.is_some() || read_body_is_safe {
        // A helper call that produced the binding marks it with the
        // conservative whole-function materialization hazard. For this exact
        // store-loop shape that history is irrelevant: the entry guard
        // validates the current receiver/layout, and the matched body cannot
        // call out, escape an alias, grow the array, or otherwise invalidate
        // the guard before the loop completes.
        packed_loop_array_binding_storage_is_addressable(ctx, hoist.arr_id)
            && !ctx.scalar_replaced_arrays.contains_key(&hoist.arr_id)
    } else {
        packed_loop_array_binding_is_eligible(ctx, hoist.arr_id)
    };
    if !binding_is_eligible {
        return packed_loop_reject("binding_not_eligible");
    }
    let array_kind = if let Some(store_array_kind) = store_array_kind {
        // The accepted store body is exactly `arr[i] = <numeric expression>`
        // with an in-bounds `i < arr.length` induction variable. It contains
        // no calls, alias writes, growth, or other side effects, and the
        // runtime loop-entry guard revalidates the actual array/layout before
        // entering the raw-slot clone. Requiring a whole-function no-alias
        // provenance fact here therefore rejected safe arrays returned by
        // helpers (the common `const arr = buildArray()` shape) even though
        // nothing can invalidate the guarded layout inside this loop.
        store_array_kind
    } else if ctx.native_facts.proves_packed_i32_array(hoist.arr_id)
        && local_is_int32_array(ctx, hoist.arr_id)
    {
        PackedNumericLoopKind::I32
    } else if ctx.native_facts.proves_packed_u32_array(hoist.arr_id)
        && local_is_u32_array(ctx, hoist.arr_id)
    {
        PackedNumericLoopKind::U32
    } else if ctx.native_facts.proves_packed_f64_array(hoist.arr_id) || read_body_is_safe {
        // Same relaxation as the binding gate above: for a call-free read
        // body the F64 guard re-proves the packed layout at entry, so the
        // whole-function provenance fact is a hint, not a requirement. (The
        // declared number-array check below still applies; a mis-hinted
        // non-packed array fails the guard into the slow clone.)
        PackedNumericLoopKind::F64
    } else {
        return packed_loop_reject("array_kind_unknown");
    };
    if !proven_record_counter && !local_is_number_array(ctx, hoist.arr_id) {
        return packed_loop_reject("guard_emit_declined");
    }
    let body_is_supported = store_array_kind.is_some() || read_body_is_safe;
    if !body_is_supported {
        return packed_loop_reject("clone_not_call_free");
    }
    Some(PackedF64VersionedLoop {
        counter_id: hoist.counter_id,
        array_id: hoist.arr_id,
        array_kind,
    })
}

/// #6011: element type of an array-typed local, accepting BOTH the
/// `Type::Array(elem)` spelling (`prices: number[]`) and the generic spelling
/// `Type::Generic { base: "Array", type_args: [elem] }` that `new
/// Array<number>(n)` declarations carry.
fn local_array_element_type<'t>(
    ctx: &'t FnCtx<'_>,
    local_id: u32,
) -> Option<&'t perry_hir::types::Type> {
    // This element type only selects versioned loop candidates. Every caller
    // validates the live receiver and element layout in a preheader guard
    // before entering the raw clone.
    match ctx.local_type_hint(&local_id) {
        Some(perry_hir::types::Type::Array(elem)) => Some(elem.as_ref()),
        Some(perry_hir::types::Type::Generic { base, type_args })
            if base == "Array" && type_args.len() == 1 =>
        {
            Some(&type_args[0])
        }
        _ => None,
    }
}

/// #6369: which *bindings* a packed-numeric loop may version on.
///
/// The lowered fast loop reads the array box out of the binding once per
/// iteration and then works on raw element slots, so the binding must be one
/// whose read is a plain load of the array value:
///
/// - a stack local (`ctx.locals`) — the original case; or
/// - a module-scope global (`@perry_global_*`) — the shape a bundle is made of
///   (`const rows: number[] = […]` at module scope, read from a function or an
///   arrow closure). Its read is a `load double, ptr @perry_global_*`, and the
///   matched loop body admits no call / `await` / closure, so nothing can rebind
///   the global or reshape the array between the entry guard and the last
///   iteration. Before this, a captured array was rejected here and fell to the
///   per-element guarded path (or, with no declared type reaching the body at
///   all, to fully generic `js_dyn_index_get`) — 27× slower than the identical
///   array passed as a parameter.
///
/// Still rejected: a BOXED stack slot (it holds a box pointer, not the array), a
/// closure-capture slot (its read is a `js_closure_get_capture_*` call, which the
/// raw-slot fast loop cannot host), a scalar-replaced array, and anything the
/// fact graph flagged with a materialization hazard.
///
/// The storage test mirrors `Expr::LocalGet`'s own precedence (capture slot →
/// box slot → alloca → module global) exactly, which is what makes the
/// module-global arm safe from the boxed set: `compile_closure` seeds
/// `ctx.boxed_vars` with the module-wide boxed UNION, so a module global that is
/// boxed *in some other scope* shows up as boxed here — while its read in this
/// body is still a plain `@perry_global_*` load, because the box slot arm needs
/// an alloca (`ctx.locals`) this body does not have. Reading the flag without
/// that distinction is what kept a captured `const rows: number[]` off the fast
/// loop in a closure while the same code in a plain function got it.
pub(super) fn packed_loop_array_binding_is_eligible(ctx: &FnCtx<'_>, arr_id: u32) -> bool {
    packed_loop_array_binding_storage_is_addressable(ctx, arr_id)
        && !ctx.scalar_replaced_arrays.contains_key(&arr_id)
        && !ctx.native_facts.has_materialization_hazard(arr_id)
}

/// The storage half of [`packed_loop_array_binding_is_eligible`]: the binding
/// read is a plain load (stack alloca or `@perry_global_*`), not a capture
/// slot or box.
pub(super) fn packed_loop_array_binding_storage_is_addressable(
    ctx: &FnCtx<'_>,
    arr_id: u32,
) -> bool {
    if ctx.closure_captures.contains_key(&arr_id) {
        false
    } else if ctx.locals.contains_key(&arr_id) {
        !ctx.boxed_vars.contains(&arr_id)
    } else {
        ctx.module_globals.contains_key(&arr_id)
    }
}

pub(super) fn local_is_number_array(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Number | perry_hir::types::Type::Int32)
    ) || matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Named(name)) if name == "PerryU32"
    )
}

/// #6750 follow-up: a binding whose static type gives the compiler nothing to
/// key on — an `any`/`unknown` function parameter (the bcryptjs S-box shape)
/// or a local with no recorded type at all. These are candidates for the
/// runtime-probed dense masked-window tiers: the loop-entry probes/guards
/// classify the ACTUAL runtime value (typed array kind, plain raw-f64
/// packedness, window bounds), so the missing static type only means we must
/// version the loop instead of proving anything at compile time. Known
/// non-array static types (string, object, declared non-number arrays) stay
/// ineligible — their guard chains would be dead weight.
pub(super) fn local_is_untyped_candidate(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        ctx.stable_local_type_proof(&local_id),
        None | Some(perry_hir::types::Type::Any | perry_hir::types::Type::Unknown)
    )
}

/// #10718: a READ-only range-loop receiver whose static type carries no usable
/// element proof, but which is not known to be a non-array or a non-numeric
/// array.
///
/// Two shapes qualify, and the difference matters:
///
/// * [`local_is_untyped_candidate`] — no stable type proof at all, or
///   `any`/`unknown`. This is #6750's population (an `any` parameter).
/// * an ARRAY binding whose element type erases to `any`/`unknown`. This is
///   what `const a = new Array(n)`, `const a = []` and every untyped
///   JavaScript array infer, and it was the gate that kept ordinary JS off
///   every hoisted element tier: annotating the identical program
///   `const a: number[] = new Array(n)` cost 13.4 instructions per element
///   against 87 for the same source without the annotation (#10718).
///
/// Admitting these is a hint, never a claim: `packed_f64_array_loop_range_guard`
/// re-proves plain-array shape, forwarding, index descriptors, `Array.prototype`
/// / `Object.prototype` index pollution, a recorded custom array prototype,
/// frozen / sealed / non-extensible flags, the capacity/length sanity bounds,
/// the whole index window against the LIVE length, and raw-f64-or-holes
/// packedness of every slot, at every loop entry — and the matched body admits
/// no call, closure or await, so nothing can invalidate that between the guard
/// and the last iteration. A receiver that is not what the hint suggested fails
/// the guard and runs the unchanged slow loop.
///
/// A declared non-numeric array (`string[]`, `Foo[]`) and every known non-array
/// type stay excluded: their guard would be dead weight on every loop entry.
fn local_is_guardable_untyped_array(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    local_is_untyped_candidate(ctx, local_id)
        || local_array_binding_element_type_is_erased(ctx, local_id)
}

/// True when the binding's type says "an Array" but says nothing usable about
/// its ELEMENT type.
///
/// `const a = new Array(n)` records `Generic { base: "Array", type_args: [] }`
/// — an `Array` with no type argument, i.e. `Array<any>`. `[]`, `any[]`,
/// `unknown[]`, `Array<any>` and `Array<unknown>` land here too. These are the
/// ordinary untyped-JavaScript array bindings; before #10718 every one of them
/// missed the hoisted element tiers, which is why `const a = new Array(400)`
/// cost 87 instructions per element and `const a: number[] = new Array(400)`
/// cost 13.4 on the identical program.
///
/// This reads `local_type_hint` rather than `stable_local_type_proof` on
/// purpose, and the read is a DISPATCH HINT ONLY: it selects which loops are
/// offered to the range tier, and every offered loop is admitted by
/// `js_typed_feedback_packed_f64_range_loop_guard`, which re-proves the live
/// receiver at loop entry (see [`local_is_guardable_untyped_array`]). A stale
/// or reassigned binding therefore fails the guard and runs the unchanged slow
/// loop; it can never produce a wrong element value.
fn element_type_is_erased(ty: &perry_hir::types::Type) -> bool {
    matches!(
        ty,
        perry_hir::types::Type::Any | perry_hir::types::Type::Unknown
    )
}

fn local_array_binding_element_type_is_erased(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    match ctx.local_type_hint(&local_id) {
        Some(perry_hir::types::Type::Array(elem)) => element_type_is_erased(elem.as_ref()),
        Some(perry_hir::types::Type::Generic { base, type_args }) if base == "Array" => {
            type_args.is_empty() || (type_args.len() == 1 && element_type_is_erased(&type_args[0]))
        }
        _ => false,
    }
}

/// #10718 store side: may a WRITTEN range-loop receiver be admitted on the
/// strength of the loop-entry guard alone, with no declared element type and
/// no static fact-graph claim?
///
/// #10731 widened the READ admission to ordinary untyped JavaScript arrays and
/// took `Array` element reads from 87 instructions to 13.5. It deliberately
/// left the STORE side alone, because a raw slot store on an unproven element
/// type pulls in frozen/sealed, the write barrier and the pointer-free layout
/// note. Every one of those is discharged, and none of them by a static hint:
///
/// * **frozen / sealed / non-extensible** — `packed_f64_array_loop_range_guard`
///   reads `OBJ_FLAG_FROZEN | OBJ_FLAG_SEALED | OBJ_FLAG_NO_EXTEND` off the GC
///   header at every loop entry and declines. A store that must be ignored in
///   sloppy mode or throw in strict mode therefore never reaches the fast copy
///   at all; it runs the unchanged generic store in the slow loop.
/// * **index accessors / `defineProperty` descriptors** — the same guard
///   declines on the array's named layout (`ArrayHeader.named`).
/// * **a setter on `Array.prototype` / `Object.prototype`, or a recorded custom
///   array prototype** — declined by the three prototype-pollution flags in
///   `plain_array_index_guard`. This is what makes a store INTO A HOLE safe:
///   with no inherited index property, defining the element on an in-bounds
///   index is exactly what `[[Set]]` does.
/// * **the write barrier** — the fast store writes a value the per-store check
///   proved is a genuine double. A double carries no heap edge, so there is no
///   edge for the barrier to record. A NaN-boxed non-double side-exits to the
///   slow loop BEFORE the store, where the generic path runs barrier and all.
/// * **the pointer-free layout note** — the guard proved every slot in the
///   window is raw f64 or `TAG_HOLE`, and the fast store only ever writes a
///   double, so the array's numeric layout is an invariant of the fast copy
///   rather than something a note must maintain.
/// * **growing through the store, and out-of-bounds** — the guard proves the
///   loop's whole static index window against the LIVE `length`, so no admitted
///   index is `>= length` and the fast copy can never need to extend.
/// * **a proxied / subclassed / `arguments`-like receiver** — `GC_TYPE_ARRAY`
///   plus the forwarding-flag test in `plain_array_index_guard`; a Proxy is not
///   a `GC_TYPE_ARRAY` head.
/// * **anything changing mid-loop** — the matched body admits no call, closure
///   or await, so no user code can run between the guard and the last
///   iteration to freeze, seal, `defineProperty` or pollute a prototype.
///
/// So the binding test that remains is a DISPATCH HINT: which loops are worth
/// offering the guard. Being wrong costs one failed guard and the unchanged
/// slow loop, never a wrong store. What it must still enforce is the two
/// STORAGE facts the guard cannot see — the binding is read by a plain load
/// (not a closure cell or box) and has not been scalar-replaced — because
/// those decide whether the emitted code is looking at the array the guard
/// validated.
fn written_untyped_binding_is_guardable(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    local_is_guardable_untyped_array(ctx, local_id)
        && packed_loop_array_binding_storage_is_addressable(ctx, local_id)
        && !ctx.scalar_replaced_arrays.contains_key(&local_id)
}

fn local_allows_packed_f64_loop_store(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Number)
    )
}

fn local_is_int32_array(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Int32)
    )
}

fn local_is_u32_array(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Named(name)) if name == "PerryU32"
    )
}

/// `PERRY_PACKED_LOOP_ABRUPT=0` restores the pre-#9151 behaviour, where any
/// abrupt statement kept the loop on the generic path.
fn packed_loop_abrupt_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_PACKED_LOOP_ABRUPT").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

fn stmt_is_packed_f64_loop_safe(
    ctx: &FnCtx<'_>,
    stmt: &Stmt,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    match stmt {
        Stmt::Expr(expr) => expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id),
        Stmt::Let { init, .. } => init
            .as_ref()
            .is_none_or(|expr| expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id)),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_is_packed_f64_loop_safe(ctx, condition, arr_id, counter_id)
                && then_branch
                    .iter()
                    .all(|stmt| stmt_is_packed_f64_loop_safe(ctx, stmt, arr_id, counter_id))
                && else_branch.as_ref().is_none_or(|branch| {
                    branch
                        .iter()
                        .all(|stmt| stmt_is_packed_f64_loop_safe(ctx, stmt, arr_id, counter_id))
                })
        }
        Stmt::Labeled { body, .. } => {
            stmt_is_packed_f64_loop_safe(ctx, body.as_ref(), arr_id, counter_id)
        }
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) => true,
        // Conservative: a box release clears cells; keep it out of packed
        // f64 loop bodies (it never appears in one today).
        Stmt::ReleaseBoxes(_) => false,
        // Leaving *this* loop early neither calls out nor touches the array, so
        // the relaxation the caller documents still holds: the entry guard has
        // already revalidated the receiver, and an iteration that exits simply
        // performs fewer reads than the guard admitted. `stmt_array_length_effect`
        // and `stmt_preserves_array_length` already answer `Preserves`/`true`
        // for these two.
        //
        // Unlabeled only. A nested loop is rejected below, so a bare `break` or
        // `continue` here can only target the loop being analysed, and the fast
        // clone's exit edge is the right destination. A LABELED break targets an
        // enclosing loop and must unwind past this one, which the clone does not
        // do: admitting it made
        //   outer: for (r…) { for (i…) { s += a[i]; if (a[i] === 10 && r === 2) break outer; } }
        // return 4032 instead of 4087, silently dropping the partial iteration.
        Stmt::Break | Stmt::Continue => packed_loop_abrupt_enabled(),
        // Same argument, once the returned expression itself is safe — it is
        // evaluated in the loop body like any other operand.
        Stmt::Return(value, _) => {
            packed_loop_abrupt_enabled()
                && value
                    .as_ref()
                    .is_none_or(|expr| expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id))
        }
        // `throw` stays out. Admitting it (#9185) was a silent wrong answer:
        // `break`/`continue`/`return` leave the clone through normal CFG edges
        // that flush the loop-carried locals back to their frame slots, but an
        // unwind edge does not, so anything reading such a local AFTER the
        // throw saw its stale pre-loop value:
        //
        //     let s = 0;
        //     try { for (let i = 0; i < arr.length; i++) {
        //             if (arr[i] === 40) throw PRE; s += arr[i]; } }
        //     catch (e) { return s; }   // gave 0, node gives 780
        //
        // #9185's tests missed it because none of them read a loop-carried
        // local after unwinding — they read the thrown value (which IS the
        // clone's live value, and was correct) or an untouched variable. A
        // closure-captured accumulator was also correct, being boxed rather
        // than register-promoted, which is what kept the bug this narrow.
        //
        // Admitted again now that `flush_packed_accumulator_locals` emits the
        // writeback AT the throw site (#9210). The operand is checked the same
        // way `Stmt::Return` checks its value; #9185 admitted any throw at all
        // and leaned on `stmt_array_length_effect` to reject the constructing
        // ones, which is a weaker guarantee than stating the requirement here.
        // The thrown operand is deliberately NOT required to be
        // `expr_is_packed_f64_loop_safe`. That predicate asks "can the clone
        // keep running after this", and after a throw it cannot: control
        // leaves the loop for a landing pad and never returns, so no later
        // iteration can observe a value the operand disturbed.
        //
        // What the operand still must not do is change `arr.length` before the
        // hoisted bound is used, and that IS checked — `stmt_preserves_array_length`
        // walks `Stmt::Throw(e)` into `e`, so `throw arr.pop()` is rejected
        // there. Keeping the two questions in their own predicates is what lets
        // a constructed operand (`new Error(…)`, `"bad " + i`) stay on the fast
        // path; requiring loop-safety here costs 8.4x for no correctness gain.
        //
        // The accumulator writeback this needs is emitted at the throw site by
        // `flush_packed_accumulator_locals`; without it this admission is the
        // #9185 wrong answer.
        Stmt::Throw(value) => {
            packed_loop_abrupt_enabled()
                && throw_operand_cannot_unwind(ctx, value, arr_id, counter_id)
        }
        Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::While { .. }
        | Stmt::DoWhile { .. }
        | Stmt::For { .. }
        | Stmt::Try { .. }
        | Stmt::Switch { .. } => false,
    }
}

fn supported_packed_numeric_loop_store_kind(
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

/// Can evaluating `expr` as a thrown operand UNWIND before the throw itself?
///
/// This is the guard on `flush_packed_accumulator_locals`. That flush is
/// emitted at the throw site, after the operand is lowered — so an operand that
/// unwinds on its own leaves the loop-carried accumulators stale, reproducing
/// #9185 one level deeper. `expr_is_packed_f64_loop_safe` is NOT sufficient
/// here: it accepts a bare `Expr::Binary` over locals, and `+` on an object
/// dispatches to a user `valueOf`/`toString` that can throw.
///
/// Throwing a value coerces nothing, so a bare local is fine. Anything that
/// COERCES — arithmetic, concatenation, an Error message being stringified —
/// must be provably free of user dispatch.
fn throw_operand_cannot_unwind(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::Expr;
    match expr {
        // Thrown as-is: no conversion, so no user code, whatever it holds.
        Expr::LocalGet(_)
        | Expr::String(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        Expr::ErrorNew(message) => message
            .as_ref()
            .is_none_or(|m| expr_is_coercion_free_primitive(ctx, m, arr_id, counter_id)),
        Expr::TypeErrorNew(message)
        | Expr::RangeErrorNew(message)
        | Expr::ReferenceErrorNew(message)
        | Expr::SyntaxErrorNew(message) => {
            expr_is_coercion_free_primitive(ctx, message, arr_id, counter_id)
        }
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            expr_is_coercion_free_primitive(ctx, left, arr_id, counter_id)
                && expr_is_coercion_free_primitive(ctx, right, arr_id, counter_id)
        }
        Expr::Unary { operand, .. } => {
            expr_is_coercion_free_primitive(ctx, operand, arr_id, counter_id)
        }
        _ => false,
    }
}

/// Can `expr` be stringified WITHOUT running user code?
///
/// Deliberately syntactic and much narrower than `expr_is_packed_f64_loop_safe`:
/// that predicate accepts a bare `Expr::LocalGet`, which is right for a value
/// that is merely thrown (throwing coerces nothing) but wrong for one that is
/// about to be stringified by an Error constructor, since the local may hold an
/// object with a user `toString`.
///
/// Admitted: literals, the loop counter, a read of the packed array being
/// iterated (both are numbers by the loop's own guards), and arithmetic or
/// concatenation over those. Anything else — including any other local — is
/// rejected, because proving it is not an object is not this predicate's job.
fn expr_is_coercion_free_primitive(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::String(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        // The counter is the loop's own i32 induction variable.
        Expr::LocalGet(id) => *id == counter_id,
        // An element of the packed f64 array is a genuine double: the versioned
        // loop only entered the fast clone after proving that layout.
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            matches!(object.as_ref(), Expr::LocalGet(id) if *id == arr_id)
                && expr_is_coercion_free_primitive(ctx, index, arr_id, counter_id)
        }
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            expr_is_coercion_free_primitive(ctx, left, arr_id, counter_id)
                && expr_is_coercion_free_primitive(ctx, right, arr_id, counter_id)
        }
        Expr::Unary { operand, .. } | Expr::NumberCoerce(operand) => {
            expr_is_coercion_free_primitive(ctx, operand, arr_id, counter_id)
        }
        _ => false,
    }
}

fn expr_is_packed_f64_loop_safe(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::{ArrayElement, Expr};
    match expr {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            is_packed_f64_loop_foreign_read_index(ctx, object, index, arr_id, counter_id)
        }
        // A numeric-store fallback can downgrade/invalidate raw-f64 layout.
        // Without a loop restart, later packed-loop loads would keep using the
        // loop-entry raw-f64 proof, so store-bearing loops stay on guarded paths.
        Expr::IndexSet { .. } | Expr::PutValueSet { .. } => false,
        Expr::LocalSet(id, value) => {
            *id != arr_id
                && *id != counter_id
                && expr_is_packed_f64_loop_safe(ctx, value, arr_id, counter_id)
        }
        Expr::Update { id, .. } => *id != arr_id && *id != counter_id,
        Expr::PropertyGet {
            object, property, ..
        } => {
            if matches!(object.as_ref(), Expr::LocalGet(id) if *id == arr_id) {
                property == "length"
            } else {
                false
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            expr_is_packed_f64_loop_safe(ctx, left, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, right, arr_id, counter_id)
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::NumberCoerce(operand)
        | Expr::BooleanCoerce(operand) => {
            expr_is_packed_f64_loop_safe(ctx, operand, arr_id, counter_id)
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            expr_is_packed_f64_loop_safe(ctx, condition, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, then_expr, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, else_expr, arr_id, counter_id)
        }
        Expr::MathImul(left, right) | Expr::MathPow(left, right) => {
            expr_is_packed_f64_loop_safe(ctx, left, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, right, arr_id, counter_id)
        }
        Expr::MathMin(values) | Expr::MathMax(values) => values
            .iter()
            .all(|expr| expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id)),
        Expr::MathAbs(value)
        | Expr::MathSqrt(value)
        | Expr::MathFloor(value)
        | Expr::MathCeil(value)
        | Expr::MathRound(value)
        | Expr::MathTrunc(value)
        | Expr::MathSign(value)
        | Expr::MathF16round(value) => expr_is_packed_f64_loop_safe(ctx, value, arr_id, counter_id),
        Expr::Array(elements, _) => elements
            .iter()
            .all(|expr| expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id)),
        Expr::ArraySpread(elements) => elements.iter().all(|element| match element {
            ArrayElement::Expr(expr) => expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id),
            ArrayElement::Spread(_) | ArrayElement::Hole => false,
        }),
        Expr::LocalGet(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        Expr::Call { .. }
        | Expr::RegionCall { .. }
        | Expr::NativeMethodCall { .. }
        | Expr::CallSpread { .. } => false,
        Expr::Closure { .. }
        | Expr::PropertySet { .. }
        | Expr::PropertyUpdate { .. }
        | Expr::IndexUpdate { .. }
        | Expr::ArrayPush { .. }
        | Expr::ArrayPushSpread { .. }
        | Expr::ArrayPop(_)
        | Expr::ArrayShift(_)
        | Expr::ArrayUnshift { .. }
        | Expr::ArraySplice { .. } => false,
        _ => false,
    }
}

/// `arr[i]` inside a READ-ONLY matched body where `i` is an i32 counter of an
/// ENCLOSING loop rather than this loop's own.
///
/// The clone's raw slot load is licensed by the counter being the loop's own
/// induction variable, which its bound proves in range. A foreign index has no
/// such proof, so the read site pays one inline `icmp ult idx, len` and takes
/// the fact's existing side exit when it fails — the same mid-body exit the
/// hole arm already uses.
///
/// Read-only bodies only, and that is what calling this from
/// `expr_is_packed_f64_loop_safe` (never from the store matchers) buys: a side
/// exit re-executes the iteration in the slow clone, which is harmless for
/// reads and would double-apply a store. `sum = sum + arr[i] + arr[j]` in
/// `benchmarks/suite/10_nested_loops.ts` is exactly this shape, and paid two
/// typed-feedback guard calls plus two boxed fallbacks per iteration for it.
fn is_packed_f64_loop_foreign_read_index(
    ctx: &FnCtx<'_>,
    object: &perry_hir::Expr,
    index: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    if is_packed_f64_loop_index(object, index, arr_id, counter_id) {
        return true;
    }
    let perry_hir::Expr::LocalGet(object_id) = object else {
        return false;
    };
    if *object_id != arr_id {
        return false;
    }
    // #9259: parse `j` and `j ± c` with the SAME parser the read lowering uses
    // (`packed_f64_loop_offset_read`). If the two disagree, the matcher admits
    // a shape the lowering declines, that read emits a helper call, and the
    // clone's call-free scan then discards the whole clone — which is exactly
    // the 9x this issue is about, arriving by a different route.
    let Some((index_id, offset)) = crate::expr::packed_f64_loop_index_parts(index) else {
        return false;
    };
    // The lowering loads the index from this slot; without it there is no i32
    // to bounds-check.
    if index_id == arr_id || !ctx.i32_counter_slots.contains_key(&index_id) {
        return false;
    }
    if index_id == counter_id {
        // The loop's OWN counter at a constant offset (`a[k - 1]`, the EMA
        // shape). The bound proves `k` in range, not `k ± c`, so this takes
        // the identical treatment a foreign counter gets below: one inline
        // `icmp ult` against the live length and the fact's existing side
        // exit. Offset 0 was already accepted above.
        return offset != 0;
    }
    ctx.integer_locals.contains(&index_id)
        && !ctx.boxed_vars.contains(&index_id)
        && !ctx.closure_captures.contains_key(&index_id)
}

fn is_packed_f64_loop_index(
    object: &perry_hir::Expr,
    index: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    matches!(
        (object, index),
        (perry_hir::Expr::LocalGet(object_id), perry_hir::Expr::LocalGet(index_id))
            if *object_id == arr_id && *index_id == counter_id
    )
}

/// Emit the one-time loop-entry guard behind the dynamic-bound `icmp` fast
/// loop, and pick the i32 counter it compares.
///
/// The counter comes from one of two places:
///
/// * It already owns a **shared** i32 shadow (`ctx.i32_counter_slots`, put
///   there at its `Let` site because it is index-used / strictly-i32-bounded).
///   Every read of the local in this loop already comes from that shadow, so
///   reusing it for the `icmp` introduces no new representation and no new
///   hazard — the array-index fast path keeps working exactly as before.
/// * It has no shadow. #6072: the old code installed one **into the shared
///   map** right here, with nothing proving that the counter stays inside i32.
///   A runtime bound above `INT32_MAX` — `for (let i = 2147483640; i < lim;
///   i++)` with `lim = 2147483653` — wrapped the shadow to `INT32_MIN`, and
///   because every `LocalGet` prefers the shadow over the f64 slot (issue #48),
///   the counter went negative and the loop spun forever. Even the *slow*
///   (guard-failed) cond read the wrapped shadow, so the runtime guard could
///   not save it. Now we allocate a **loop-private** i32 counter that never
///   enters the map: only the fast cond block reads it, the update block bumps
///   it, and the body / slow cond keep reading the f64 slot, which `Update`
///   maintains with exact JS semantics.
///
/// The guard proves, once, that the fast loop cannot leave i32 range:
///
/// * `n` is a number, integral, and `>= INT32_MIN`;
/// * `n <= INT32_MAX` for `i < n` — the counter is only bumped after a taken
///   `i < n`, so it tops out at `n`;
/// * `n <= INT32_MAX - 1` for `i <= n` — there the counter tops out at `n + 1`;
/// * (private counter only) the counter's entry value is itself an integral
///   number in i32 range, so the initial `fptosi` is well-defined and the
///   counter starts no higher than `INT32_MAX`.
///
/// Anything else (NaN, infinities, fractional or out-of-i32-range bounds,
/// non-numbers, a counter seeded past 2^31) leaves the flag false and runs the
/// generic per-iteration comparison with full JS semantics.
// `Some(extra)` is supplied only after the Number tier proves a stable strict
// bound and an increment-only body with that finite budget. It permits scoped
// canonical storage, requires nonnegative entry, and preserves -0 on a miss.
pub(super) fn emit_guarded_i32_bound(
    ctx: &mut FnCtx<'_>,
    counter_id: u32,
    bound_id: u32,
    op: perry_hir::CompareOp,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    label_prefix: &str,
    extra_body_increments: Option<u32>,
) -> Option<DynamicI32Bound> {
    emit_guarded_i32_bound_with_start(
        ctx,
        counter_id,
        bound_id,
        op,
        update,
        body,
        label_prefix,
        extra_body_increments,
        None,
    )
}

/// The int32 literal a `for` loop's own init leaves in `counter`: `let i = 0`,
/// `i = 0`, or a comma sequence whose last write to the counter is `i = 0`.
/// `None` when the init leaves anything else (or nothing) there.
pub(super) fn for_init_literal_counter(init: Option<&Stmt>, counter_id: u32) -> Option<i32> {
    use perry_hir::Expr;
    let literal = |e: &Expr| match e {
        Expr::Integer(n) => i32::try_from(*n).ok(),
        _ => None,
    };
    match init? {
        Stmt::Let {
            id,
            init: Some(start),
            ..
        } if *id == counter_id => literal(start),
        Stmt::Expr(Expr::LocalSet(id, value)) if *id == counter_id => literal(value),
        Stmt::Expr(Expr::Sequence(items)) => {
            let last = items
                .iter()
                .rposition(|e| matches!(e, Expr::LocalSet(id, _) if *id == counter_id))?;
            if items[last + 1..]
                .iter()
                .any(|e| expr_mutates_local(e, counter_id))
            {
                return None;
            }
            match &items[last] {
                Expr::LocalSet(_, value) => literal(value),
                _ => None,
            }
        }
        _ => None,
    }
}

/// [`emit_guarded_i32_bound`], told the counter's value at loop entry when the
/// loop's own init sets it to an int32 literal (`for_init_literal_counter`):
/// a private counter is then seeded with that literal instead of re-checking
/// its f64 slot at run time.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_guarded_i32_bound_with_start(
    ctx: &mut FnCtx<'_>,
    counter_id: u32,
    bound_id: u32,
    op: perry_hir::CompareOp,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    label_prefix: &str,
    extra_body_increments: Option<u32>,
    known_start: Option<i32>,
) -> Option<DynamicI32Bound> {
    let bound_slot = ctx.locals.get(&bound_id).cloned()?;
    // Repsel Phase 1: a canonical-i32 counter has no double slot — only the
    // loop-PRIVATE branch below needs one (it seeds from the f64 slot). The
    // shared-slot branch never touches the counter's double storage, so a
    // canonical counter (whose shared slot always exists) passes through.
    let shared_counter_i32 = ctx.i32_counter_slots.get(&counter_id).cloned();
    let counter_slot = match ctx.locals.get(&counter_id).cloned() {
        Some(slot) => slot,
        None if shared_counter_i32.is_some() && ctx.local_slot_reps.contains_key(&counter_id) => {
            // Unused: the shared branch returns before any counter load. The
            // sentinel register name makes any future misuse fail the LLVM
            // parser loudly instead of silently emitting an empty operand.
            "%repsel_canonical_counter_has_no_f64_slot".to_string()
        }
        None => return None,
    };
    let counter_is_private = shared_counter_i32.is_none();
    if counter_is_private
        && extra_body_increments.is_none()
        && !dynamic_bound_private_counter_is_safe(ctx, counter_id, update, body)
    {
        return None;
    }
    let counter_i32_slot = match shared_counter_i32 {
        Some(slot) => slot,
        None => ctx.func.alloca_entry(I32),
    };

    // `i <= n` bumps the counter one past the bound on the last iteration, so
    // the largest bound it can carry without overflowing is `INT32_MAX - 1`.
    let margin = extra_body_increments.unwrap_or(0) as i64
        + i64::from(matches!(op, perry_hir::CompareOp::Le));
    let max_bound = format!("{}.0", i32::MAX as i64 - margin);

    let flag_slot = ctx.func.alloca_entry(I1);
    let bound_i32_slot = ctx.func.alloca_entry(I32);
    ctx.block().store(I1, "false", &flag_slot);
    ctx.block().store(I32, "0", &bound_i32_slot);
    if counter_is_private {
        ctx.block().store(I32, "0", &counter_i32_slot);
    }

    let n_dbl = ctx.block().load(DOUBLE, &bound_slot);
    let is_number = emit_js_value_is_number(ctx, &n_dbl);

    let number_idx = ctx.new_block(&format!("{label_prefix}.bound_i32.number"));
    let convert_idx = ctx.new_block(&format!("{label_prefix}.bound_i32.convert"));
    let merge_idx = ctx.new_block(&format!("{label_prefix}.bound_i32.merge"));
    let number_label = ctx.block_label(number_idx);
    let convert_label = ctx.block_label(convert_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_number, &number_label, &merge_label);

    ctx.current_block = number_idx;
    let ge_min = ctx.block().fcmp("oge", &n_dbl, "-2147483648.0");
    let le_max = ctx.block().fcmp("ole", &n_dbl, &max_bound);
    let in_i32_range = ctx.block().and(I1, &ge_min, &le_max);
    ctx.block()
        .cond_br(&in_i32_range, &convert_label, &merge_label);

    ctx.current_block = convert_idx;
    let bound_i32 = ctx.block().fptosi(DOUBLE, &n_dbl, I32);
    let roundtrip = ctx.block().sitofp(I32, &bound_i32, DOUBLE);
    let is_integral = ctx.block().fcmp("oeq", &roundtrip, &n_dbl);
    ctx.block().store(I32, &bound_i32, &bound_i32_slot);
    if !counter_is_private {
        // The shared shadow was already seeded (and range-checked) at the
        // counter's `Let` site; only the bound needs proving here.
        ctx.block().store(I1, &is_integral, &flag_slot);
        ctx.block().br(&merge_label);
        ctx.current_block = merge_idx;
        return Some(DynamicI32Bound {
            op,
            flag_slot,
            bound_i32_slot,
            counter_i32_slot,
            counter_is_private,
        });
    }

    // A literal start needs no check: the init just stored it.
    if let Some(start) = known_start.filter(|s| extra_body_increments.is_none() || *s >= 0) {
        ctx.block()
            .store(I32, &start.to_string(), &counter_i32_slot);
        ctx.block().store(I1, &is_integral, &flag_slot);
        ctx.block().br(&merge_label);
        ctx.current_block = merge_idx;
        return Some(DynamicI32Bound {
            op,
            flag_slot,
            bound_i32_slot,
            counter_i32_slot,
            counter_is_private,
        });
    }
    // Private counter: seed it from the f64 slot, but only on a block the
    // range check dominates — `fptosi` of an out-of-range double is poison.
    // A non-number counter (every NaN-boxed tag is a NaN double) fails the
    // ordered compares below and takes the generic path.
    let counter_idx = ctx.new_block(&format!("{label_prefix}.counter_i32.range"));
    let counter_conv_idx = ctx.new_block(&format!("{label_prefix}.counter_i32.convert"));
    let counter_label = ctx.block_label(counter_idx);
    let counter_conv_label = ctx.block_label(counter_conv_idx);
    ctx.block()
        .cond_br(&is_integral, &counter_label, &merge_label);

    ctx.current_block = counter_idx;
    let c_dbl = ctx.block().load(DOUBLE, &counter_slot);
    let c_min = if extra_body_increments.is_some() {
        "0.0"
    } else {
        "-2147483648.0"
    };
    let c_ge_min = ctx.block().fcmp("oge", &c_dbl, c_min);
    let c_le_max = ctx.block().fcmp("ole", &c_dbl, "2147483647.0");
    let c_in_range = ctx.block().and(I1, &c_ge_min, &c_le_max);
    ctx.block()
        .cond_br(&c_in_range, &counter_conv_label, &merge_label);

    ctx.current_block = counter_conv_idx;
    let c_i32 = ctx.block().fptosi(DOUBLE, &c_dbl, I32);
    let c_roundtrip = ctx.block().sitofp(I32, &c_i32, DOUBLE);
    let mut c_is_integral = ctx.block().fcmp("oeq", &c_roundtrip, &c_dbl);
    if extra_body_increments.is_some() {
        // An empty loop must preserve an observable -0 counter.
        let bits = ctx.block().bitcast_double_to_i64(&c_dbl);
        let not_negative_zero = ctx.block().icmp_ne(I64, &bits, "9223372036854775808");
        c_is_integral = ctx.block().and(I1, &c_is_integral, &not_negative_zero);
    }
    ctx.block().store(I32, &c_i32, &counter_i32_slot);
    ctx.block().store(I1, &c_is_integral, &flag_slot);
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    Some(DynamicI32Bound {
        op,
        flag_slot,
        bound_i32_slot,
        counter_i32_slot,
        counter_is_private,
    })
}

/// Static preconditions for handing a dynamic-bound loop a *loop-private* i32
/// counter (#6072).
///
/// The private shadow is maintained by this loop alone — the update block bumps
/// it by hand, because the counter is not in `ctx.i32_counter_slots` and so the
/// generic `Update` / `LocalSet` lowerings never see it. That is only correct
/// when the loop's own `i++` is the *only* thing that ever advances the
/// counter, and when the counter lives in a plain f64 alloca (a boxed/captured
/// or module-global counter is read through a box/root helper, which a stack
/// shadow could not track).
fn dynamic_bound_private_counter_is_safe(
    ctx: &crate::expr::FnCtx<'_>,
    counter_id: u32,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> bool {
    use perry_hir::{Expr, UpdateOp};
    if !ctx.locals.contains_key(&counter_id)
        || ctx.boxed_vars.contains(&counter_id)
        || ctx.module_globals.contains_key(&counter_id)
    {
        return false;
    }
    let advanced_by_increment = matches!(
        update,
        Some(Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        }) if *id == counter_id
    );
    advanced_by_increment && !stmts_mutate_local(body, counter_id)
}

pub(crate) fn emit_js_value_is_number(ctx: &mut FnCtx<'_>, value: &str) -> String {
    let n_bits = ctx.block().bitcast_double_to_i64(value);
    // Every boxed tag occupies the positive suffix [0x7FF9_0000_0000_0000,
    // 0x7FFF_FFFF_FFFF_FFFF].
    //
    // The test ignores the sign bit, so it also rejects the MIRROR of the tag
    // band (negative NaNs whose magnitude lies in it). A value that passes
    // flows into raw-double arithmetic and may become a Number local, which
    // owns no root slot (step5 DESIGN §3.4): `fneg`/`fabs`/`copysign` flip only
    // the sign, and an IEEE operation on a NaN keeps its payload, so an
    // admitted negative `0xFFFD_...` NaN would reach a local as the pointer
    // tag `0x7FFD_...`. The admitted set, {x : |x| below the band}, is closed
    // under those operations, and it contains both default NaNs
    // (`0x7FF8_0000_0000_0000`, x86's `0xFFF8_0000_0000_0000`).
    crate::codegen::emit_plain_number_bits_test(ctx.block(), &n_bits)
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

/// The state of a loop whose counter is int32 only through the overflow-exit
/// rule (`collectors/exact_i32_range.rs::overflow_exit_counter`): `flag_slot`
/// is set when the exact value of the counter's init or step left i32, which
/// for this counter means the loop guard is false.
pub(super) struct OverflowExitLoop {
    counter_id: u32,
    flag_slot: String,
    /// `false` in the fast copy of a counter-versioned loop, whose entry
    /// check proved that no step can leave i32: the step is a plain
    /// `add nsw` and the flag is not re-tested.
    checked: bool,
}

/// Lower a `for` loop whose counter is an overflow-exit counter.
///
/// The counter's exact value leaves i32 only upward, past the guard's int32
/// bound, so the guard is false for every such value and the loop must exit.
/// The init and the step are computed exactly in i64; when either does not
/// fit i32, the flag is set
/// and the condition block leaves the loop before reading the counter. The
/// counter is the loop's own `let`, so no code after the loop reads it; every
/// value the loop reads is therefore exact.
///
/// The other `for` lowerings are skipped: they lower the update as an
/// ordinary (wrapping) write.
fn lower_overflow_exit_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    use perry_hir::{BinaryOp, Expr};
    let Some(Stmt::Let {
        id,
        name,
        ty,
        mutable,
        init: Some(start),
        ..
    }) = init
    else {
        unreachable!("an overflow-exit counter is the loop's own `let`");
    };
    let counter_id = *id;
    let flag_slot = ctx.func.alloca_entry(I1);
    let exact_operands = match start {
        Expr::Binary {
            op: op @ (BinaryOp::Add | BinaryOp::Mul),
            left,
            right,
            ..
        } if !matches!(left.as_ref(), Expr::Binary { .. })
            && !matches!(right.as_ref(), Expr::Binary { .. }) =>
        {
            Some((*op, left.as_ref(), right.as_ref()))
        }
        // Any other init was admitted because it fits i32 statically.
        _ => None,
    };
    let mut exact_init: Option<String> = None;
    if let Some((op, left, right)) = exact_operands {
        // Allocate the counter's storage, then write the exact init.
        lower_stmt(
            ctx,
            &Stmt::Let {
                byte_offset: 0, /*HPOS*/
                id: counter_id,
                name: name.clone(),
                ty: ty.clone(),
                mutable: *mutable,
                init: Some(Expr::Integer(0)),
            },
        )?;
        // Two int32 operands: their sum or product is exact in i64.
        let mut wide = Vec::with_capacity(2);
        for operand in [left, right] {
            let v = crate::expr::lower_expr_native(
                ctx,
                operand,
                crate::native_value::ExpectedNativeRep::I32,
            )?
            .value;
            wide.push(ctx.block().sext(I32, &v, I64));
        }
        let blk = ctx.block();
        let exact = match op {
            BinaryOp::Add => blk.add(I64, &wide[0], &wide[1]),
            _ => blk.mul(I64, &wide[0], &wide[1]),
        };
        // Opaque to SCEV: the init runs once per loop entry, and loop
        // strength reduction would otherwise rebuild it (`i * i`) as an
        // induction variable updated on every iteration of an enclosing loop.
        let exact_opaque = blk.fresh_reg();
        blk.emit_raw(format!(
            "{exact_opaque} = call i64 asm \"\", \"=r,0\"(i64 {exact})"
        ));
        let ge_min = blk.icmp_sge(I64, &exact_opaque, &i64::from(i32::MIN).to_string());
        let le_max = blk.icmp_sle(I64, &exact_opaque, &i64::from(i32::MAX).to_string());
        let fits = blk.and(I1, &ge_min, &le_max);
        let overflow = blk.xor(I1, &fits, "true");
        let value = blk.trunc(I64, &exact_opaque, I32);
        ctx.block().store(I1, &overflow, &flag_slot);
        store_overflow_exit_counter(ctx, counter_id, &value);
        exact_init = Some(exact_opaque);
    } else {
        lower_stmt(ctx, init.expect("checked above"))?;
        ctx.block().store(I1, "false", &flag_slot);
    }
    let state = OverflowExitLoop {
        counter_id,
        flag_slot,
        checked: true,
    };
    // An init already past the guard's bound runs no iteration, whatever the
    // loop's copies would do. Say so before the entry check, so a loop that
    // is skipped (a sieve's inner loop for most primes) pays one compare, not
    // the whole check. Only a bare `counter < B` / `counter <= B` guard: a
    // conjunction may evaluate other operands first.
    if let (Some(exact), Some(cond @ perry_hir::Expr::Compare { .. }), Some(upd)) =
        (&exact_init, condition, update)
    {
        if let Some((op, bound)) =
            crate::collectors::exact_i32_range::upper_guard_conjuncts(cond, counter_id)
                .into_iter()
                .next()
                .filter(|(_, bound)| {
                    counter_guard_operand_is_invariant_i32(ctx, bound, counter_id, body, cond, upd)
                })
        {
            let bound_i32 = match &bound {
                perry_hir::Expr::Integer(n) => n.to_string(),
                perry_hir::Expr::LocalGet(id) => {
                    let slot = ctx.i32_counter_slots[id].clone();
                    ctx.block().load(I32, &slot)
                }
                _ => unreachable!("checked invariant_i32"),
            };
            let blk = ctx.block();
            let bound_i64 = blk.sext(I32, &bound_i32, I64);
            let past = if matches!(op, perry_hir::CompareOp::Lt) {
                blk.icmp_sge(I64, exact, &bound_i64)
            } else {
                blk.icmp_sgt(I64, exact, &bound_i64)
            };
            let skip_idx = ctx.new_block("for.counter.skip");
            let go_idx = ctx.new_block("for.counter.go");
            let skip_label = ctx.block_label(skip_idx);
            let go_label = ctx.block_label(go_idx);
            ctx.block().cond_br(&past, &skip_label, &go_label);
            ctx.current_block = go_idx;
            let result =
                lower_overflow_exit_for_after_skip(ctx, init, condition, update, body, &state);
            result?;
            // The skip arm and the loop's exit meet after the loop.
            let after_idx = ctx.new_block("for.counter.after");
            let after_label = ctx.block_label(after_idx);
            if !ctx.block().is_terminated() {
                ctx.block().br(&after_label);
            }
            ctx.current_block = skip_idx;
            ctx.block().br(&after_label);
            ctx.current_block = after_idx;
            return Ok(());
        }
    }
    lower_overflow_exit_for_after_skip(ctx, init, condition, update, body, &state)
}

/// A guard operand the counter-versioned entry check may read once: an int32
/// literal, or an int32 slot that neither the body, the guard nor the update
/// writes.
fn counter_guard_operand_is_invariant_i32(
    ctx: &FnCtx<'_>,
    e: &perry_hir::Expr,
    counter_id: u32,
    body: &[Stmt],
    cond: &perry_hir::Expr,
    update: &perry_hir::Expr,
) -> bool {
    use perry_hir::Expr;
    match e {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::LocalGet(id) => {
            *id != counter_id
                && ctx.i32_counter_slots.contains_key(id)
                && !stmts_mutate_local(body, *id)
                && !expr_mutates_local(cond, *id)
                && !expr_mutates_local(update, *id)
        }
        _ => false,
    }
}

fn lower_overflow_exit_for_after_skip(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    state: &OverflowExitLoop,
) -> Result<()> {
    let state = OverflowExitLoop {
        counter_id: state.counter_id,
        flag_slot: state.flag_slot.clone(),
        checked: state.checked,
    };
    let counter_id = state.counter_id;
    let Some(entry) = counter_entry_check(
        ctx,
        counter_id,
        Some(&state.flag_slot),
        condition,
        update,
        body,
    )?
    else {
        return lower_for_after_init_impl(
            ctx,
            init,
            condition,
            update,
            body,
            "for",
            None,
            true,
            Some(&state),
        );
    };
    // Counter versioning: one check on the actual values selects a copy whose
    // steps cannot overflow and whose accesses indexed by the counter are in
    // bounds (`counter_entry_check`); the checked copy handles the rest.
    let fast_state = OverflowExitLoop {
        counter_id,
        flag_slot: state.flag_slot.clone(),
        checked: false,
    };
    let slow_state = OverflowExitLoop {
        counter_id,
        flag_slot: state.flag_slot,
        checked: true,
    };
    lower_counter_versions(ctx, counter_id, entry, &mut |ctx, fast| {
        let (state, prefix) = if fast {
            (&fast_state, "for.counter.fast")
        } else {
            (&slow_state, "for")
        };
        lower_for_after_init_impl(
            ctx,
            init,
            condition,
            update,
            body,
            prefix,
            None,
            true,
            Some(state),
        )
    })
}

/// The entry check of a counter-versioned loop.
struct CounterEntryCheck {
    /// `i1`: every condition below held at loop entry.
    passed: String,
    /// Buffer views the body indexes by the counter itself.
    views: Vec<u32>,
    /// At-rest locals the body indexes by the counter, with their floor
    /// (I32 at rest B2, `rest_counter::collect`).
    rest: Vec<(u32, u32)>,
}

/// Build the entry check that licenses the fast copy of an overflow-exit
/// loop, from the ACTUAL i32 values the loop compares and adds — not from
/// any range fact — so it holds whatever those values are:
///
/// * the init did not overflow and the counter is `>= 0`;
/// * the step is `>= 0` (the counter never decreases);
/// * `B + step` (`B - 1 + step` under `<`) fits i32 for the guard bound `B`:
///   the step runs only after `counter <= B` held this iteration, so it
///   cannot overflow;
/// * `B + 1 <= length` (`B <= length` under `<`) for every fixed-length view
///   indexed by the counter: every index the guard admits is in bounds;
/// * `B + 1 <= floor` (`B <= floor` under `<`) for every at-rest local the
///   body indexes by the counter (I32 at rest B2): every index the guard
///   admits is a present slot.
///
/// `B` and the step must be loop-invariant int32 slots or literals and the
/// body must not write the counter (the overflow-exit rule already requires
/// it). `None` when any piece is missing; the loop then has only its checked
/// copy. A labelled loop is not copied: the first copy would consume the
/// label.
fn counter_entry_check(
    ctx: &mut FnCtx<'_>,
    counter_id: u32,
    flag_slot: Option<&str>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<Option<CounterEntryCheck>> {
    use perry_hir::{CompareOp, Expr};
    let (Some(cond), Some(update)) = (condition, update) else {
        return Ok(None);
    };
    if !ctx.pending_labels.is_empty() || stmts_mutate_local(body, counter_id) {
        return Ok(None);
    }
    let invariant_i32 = |ctx: &FnCtx<'_>, e: &Expr| -> bool {
        counter_guard_operand_is_invariant_i32(ctx, e, counter_id, body, cond, update)
    };
    let Some((op, bound)) =
        crate::collectors::exact_i32_range::upper_guard_conjuncts(cond, counter_id)
            .into_iter()
            .find(|(_, bound)| invariant_i32(ctx, bound))
    else {
        return Ok(None);
    };
    let step = overflow_exit_step_operand(update, counter_id);
    if step.is_some_and(|s| !invariant_i32(ctx, s)) {
        return Ok(None);
    }
    let load_i32 = |ctx: &mut FnCtx<'_>, e: &Expr| -> String {
        match e {
            Expr::Integer(n) => n.to_string(),
            Expr::LocalGet(id) => {
                let slot = ctx.i32_counter_slots[id].clone();
                ctx.block().load(I32, &slot)
            }
            _ => unreachable!("checked invariant_i32"),
        }
    };
    let mut views = Vec::new();
    collect_counter_indexed_views(ctx, body, counter_id, &mut views);
    let rest = rest_counter::collect(ctx, body, counter_id);

    let bound_i32 = load_i32(ctx, &bound);
    let step_i32 = match step {
        Some(s) => load_i32(ctx, s),
        None => "1".to_string(),
    };
    let counter = load_overflow_exit_counter(ctx, counter_id);
    // A loop with no overflow exit has no flag: its init and step are exact.
    let overflowed = match flag_slot {
        Some(slot) => ctx.block().load(I1, slot),
        None => "false".to_string(),
    };
    let mut lengths = Vec::new();
    for view_id in &views {
        let view = ctx
            .receiver_descriptors
            .buffer_view(view_id)
            .cloned()
            .expect("collected view");
        let len = match (&view.length_slot, &view.length_source) {
            (Some(slot), _) => {
                let len = ctx.block().load(I32, slot);
                ctx.block().zext(I32, &len, I64)
            }
            (None, Some(crate::native_value::LengthSource::Constant(n))) => n.to_string(),
            _ => unreachable!("collected views carry a length"),
        };
        lengths.push(len);
    }
    lengths.extend(rest.iter().map(|&(_, floor)| floor.to_string()));
    let blk = ctx.block();
    let mut passed = blk.xor(I1, &overflowed, "true");
    let counter_nonneg = blk.icmp_sge(I32, &counter, "0");
    passed = blk.and(I1, &passed, &counter_nonneg);
    let step_nonneg = blk.icmp_sge(I32, &step_i32, "0");
    passed = blk.and(I1, &passed, &step_nonneg);
    let bound_i64 = blk.sext(I32, &bound_i32, I64);
    // The largest counter value the guard admits into the body.
    let last = if matches!(op, CompareOp::Lt) {
        blk.sub(I64, &bound_i64, "1")
    } else {
        bound_i64
    };
    let step_i64 = blk.sext(I32, &step_i32, I64);
    let after_step = blk.add(I64, &last, &step_i64);
    let step_fits = blk.icmp_sle(I64, &after_step, &i64::from(i32::MAX).to_string());
    passed = blk.and(I1, &passed, &step_fits);
    let end = blk.add(I64, &last, "1");
    for len in &lengths {
        let in_bounds = blk.icmp_sle(I64, &end, len);
        passed = blk.and(I1, &passed, &in_bounds);
    }
    Ok(Some(CounterEntryCheck {
        passed,
        views,
        rest,
    }))
}

/// The views a body indexes by exactly `counter` (or `counter | 0`): element
/// views with a length the native access itself checks against (its length
/// slot or constant) and a binding the body never writes, so that length is
/// the same at loop entry as at every access. The entry check then tests
/// exactly what each access would have tested.
fn collect_counter_indexed_views(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    out: &mut Vec<u32>,
) {
    use perry_hir::{BinaryOp, Expr};
    fn is_counter(e: &Expr, counter_id: u32) -> bool {
        match e {
            Expr::LocalGet(id) => *id == counter_id,
            Expr::Binary {
                op: BinaryOp::BitOr,
                left,
                right,
                ..
            } => matches!(right.as_ref(), Expr::Integer(0)) && is_counter(left, counter_id),
            _ => false,
        }
    }
    fn visit(ctx: &FnCtx<'_>, body: &[Stmt], e: &Expr, counter_id: u32, out: &mut Vec<u32>) {
        let access = match e {
            Expr::IndexGet { object, index, .. }
            | Expr::RegionOut { object, index, .. }
            | Expr::IndexSet { object, index, .. } => Some((object.as_ref(), index.as_ref())),
            Expr::Uint8ArrayGet { array, index } | Expr::Uint8ArraySet { array, index, .. } => {
                Some((array.as_ref(), index.as_ref()))
            }
            Expr::BufferIndexGet { buffer, index } | Expr::BufferIndexSet { buffer, index, .. } => {
                Some((buffer.as_ref(), index.as_ref()))
            }
            _ => None,
        };
        if let Some((Expr::LocalGet(view_id), index)) = access {
            let usable = ctx
                .receiver_descriptors
                .buffer_view(view_id)
                .is_some_and(|view| {
                    !stmts_mutate_local(body, *view_id)
                        // Byte-indexed views qualify when an element is one
                        // byte: the byte index is the element index.
                        && (view.index_unit == crate::native_value::BufferIndexUnit::Element
                            || view.element_width_bytes == 1)
                        && (view.length_slot.is_some()
                            || matches!(
                                view.length_source,
                                Some(crate::native_value::LengthSource::Constant(_))
                            ))
                });
            if usable && is_counter(index, counter_id) && !out.contains(view_id) {
                out.push(*view_id);
            }
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| visit(ctx, body, c, counter_id, out));
    }
    let mut exprs = Vec::new();
    collect_stmt_exprs(body, &mut exprs);
    for e in exprs {
        visit(ctx, body, e, counter_id, out);
    }
}

/// Every top-level expression of `stmts`, through nested blocks and loops.
fn collect_stmt_exprs<'a>(stmts: &'a [Stmt], out: &mut Vec<&'a perry_hir::Expr>) {
    for s in stmts {
        match s {
            Stmt::Let { init: Some(e), .. }
            | Stmt::Expr(e)
            | Stmt::Throw(e)
            | Stmt::Return(Some(e), _) => out.push(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                out.push(condition);
                collect_stmt_exprs(then_branch, out);
                if let Some(e) = else_branch {
                    collect_stmt_exprs(e, out);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                out.push(condition);
                collect_stmt_exprs(body, out);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    collect_stmt_exprs(std::slice::from_ref(i.as_ref()), out);
                }
                if let Some(c) = condition {
                    out.push(c);
                }
                if let Some(u) = update {
                    out.push(u);
                }
                collect_stmt_exprs(body, out);
            }
            Stmt::Labeled { body, .. } => {
                collect_stmt_exprs(std::slice::from_ref(body.as_ref()), out)
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_stmt_exprs(body, out);
                if let Some(c) = catch {
                    collect_stmt_exprs(&c.body, out);
                }
                if let Some(f) = finally {
                    collect_stmt_exprs(f, out);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                out.push(discriminant);
                for c in cases {
                    if let Some(t) = &c.test {
                        out.push(t);
                    }
                    collect_stmt_exprs(&c.body, out);
                }
            }
            _ => {}
        }
    }
}

/// The step operand of an overflow-exit update: `None` for `i++`, `s` for
/// `i = i + s` / `i = s + i`.
fn overflow_exit_step_operand(
    update: &perry_hir::Expr,
    counter_id: u32,
) -> Option<&perry_hir::Expr> {
    use perry_hir::{BinaryOp, Expr};
    match update {
        Expr::LocalSet(id, value) if *id == counter_id => match value.as_ref() {
            Expr::Binary {
                op: BinaryOp::Add,
                left,
                right,
                ..
            } => match (left.as_ref(), right.as_ref()) {
                (Expr::LocalGet(l), s) if *l == counter_id => Some(s),
                (s, Expr::LocalGet(r)) if *r == counter_id => Some(s),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// Write an overflow-exit counter: its i32 slot and, when it also has one,
/// its f64 slot (the parallel-shadow model, or a closure-read counter).
fn store_overflow_exit_counter(ctx: &mut FnCtx<'_>, counter_id: u32, value: &str) {
    let i32_slot = ctx.i32_counter_slots.get(&counter_id).cloned();
    let f64_slot = ctx.locals.get(&counter_id).cloned();
    assert!(
        i32_slot.is_some() || f64_slot.is_some(),
        "overflow-exit counter {counter_id} has no local storage"
    );
    let blk = ctx.block();
    if let Some(slot) = i32_slot {
        blk.store(I32, value, &slot);
    }
    if let Some(slot) = f64_slot {
        let as_double = blk.sitofp(I32, value, DOUBLE);
        blk.store(DOUBLE, &as_double, &slot);
    }
}

fn load_overflow_exit_counter(ctx: &mut FnCtx<'_>, counter_id: u32) -> String {
    if let Some(slot) = ctx.i32_counter_slots.get(&counter_id).cloned() {
        return ctx.block().load(I32, &slot);
    }
    let slot = ctx
        .locals
        .get(&counter_id)
        .cloned()
        .expect("overflow-exit counter has local storage");
    let blk = ctx.block();
    let value = blk.load(DOUBLE, &slot);
    // An int32 local's f64 slot holds an int32 value exactly.
    blk.fptosi(DOUBLE, &value, I32)
}

/// The overflow-checked step of an overflow-exit counter: `i++`, `i = i + s`
/// or `i = s + i` (`i += s`).
fn emit_overflow_exit_step(
    ctx: &mut FnCtx<'_>,
    state: &OverflowExitLoop,
    update: &perry_hir::Expr,
    guard: Option<(&str, perry_hir::CompareOp)>,
) -> Result<()> {
    use perry_hir::Expr;
    let counter_id = state.counter_id;
    debug_assert!(
        matches!(update, Expr::Update { id, .. } if *id == counter_id)
            || overflow_exit_step_operand(update, counter_id).is_some(),
        "overflow-exit step shape"
    );
    let step = overflow_exit_step_operand(update, counter_id);
    let step_i32 = match step {
        None => "1".to_string(),
        Some(s) => {
            crate::expr::lower_expr_native(ctx, s, crate::native_value::ExpectedNativeRep::I32)?
                .value
        }
    };
    crate::expr::invalidate_local_write_facts(ctx, counter_id);
    let current = load_overflow_exit_counter(ctx, counter_id);
    if !state.checked {
        // The fast copy's entry check proved this step stays inside i32.
        let next = ctx.block().fresh_reg();
        ctx.block()
            .emit_raw(format!("{next} = add nsw i32 {current}, {step_i32}"));
        store_overflow_exit_counter(ctx, counter_id, &next);
        return Ok(());
    }
    // The exact sum in i64 (no aggregate-returning overflow intrinsic: the
    // in-process IR reader has no struct types); LLVM folds it to `add`/`jo`.
    let blk = ctx.block();
    let current_wide = blk.sext(I32, &current, I64);
    let step_wide = blk.sext(I32, &step_i32, I64);
    let sum = blk.add(I64, &current_wide, &step_wide);
    let le_max = blk.icmp_sle(I64, &sum, &i64::from(i32::MAX).to_string());
    let ge_min = blk.icmp_sge(I64, &sum, &i64::from(i32::MIN).to_string());
    let fits = blk.and(I1, &le_max, &ge_min);
    let mut overflow = blk.xor(I1, &fits, "true");
    // A step that cannot decrease, with the loop's own `counter < len` /
    // `counter <= len` guard: the exit flag is "the exact next value fails
    // the guard", one i64 compare. The counter starts at or above i32::MIN
    // and the step is >= 0, so the sum is >= i32::MIN; a sum that passes the
    // guard is below an i32 length, so it fits i32 and `trunc` is exact. A sum
    // that overflowed is above i32::MAX >= len, so it fails the guard too:
    // the flag decides the same exit the overflow test and the guard would.
    if let Some((len_slot, op)) = guard {
        let len = blk.load(I32, len_slot);
        let len_wide = blk.sext(I32, &len, I64);
        let passes = match op {
            perry_hir::CompareOp::Le => blk.icmp_sle(I64, &sum, &len_wide),
            _ => blk.icmp_slt(I64, &sum, &len_wide),
        };
        overflow = blk.xor(I1, &passes, "true");
    }
    let next = blk.trunc(I64, &sum, I32);
    blk.store(I1, &overflow, &state.flag_slot);
    store_overflow_exit_counter(ctx, counter_id, &next);
    Ok(())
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

/// Whether to emit loop back-edge safepoint polls — **default ON since #7682**,
/// kill switch `PERRY_GC_MOVING_LOOP_POLLS=0`/`off`/`false`.
///
/// The objection this used to carry — "the poll emits a `js_gc_loop_safepoint()`
/// CALL at every loop back-edge, which defeats LLVM auto-vectorization and
/// violates the native-region 'no runtime calls in hot loop' proofs" — was
/// answered by its own stated condition: *"until the poll is emitted only in
/// loops that actually ALLOCATE"*. It is. [`emit_gc_loop_safepoint`] consults
/// `loop_purity::loop_may_allocate` and emits nothing for a body that cannot
/// allocate, so numeric and vectorizable loops stay call-free. A loop that
/// cannot allocate also cannot arm a GC trigger, so that is not a coverage hole
/// — it is the poll being placed where the pressure is.
///
/// Must match the runtime `gc_moving_loop_polls_enabled` (same env, same
/// predicate): a mismatch either defers collections that never drain, or emits
/// polls that nothing consumes. `policy::moving_loop_polls_enabled_from_env`
/// carries the full argument for the flip and for why leaving it off was the
/// more dangerous state after #7682.
fn moving_safepoint_polls_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        moving_safepoint_polls_enabled_from_env(
            std::env::var("PERRY_GC_MOVING_LOOP_POLLS").ok().as_deref(),
        )
    })
}

/// Pure env→emit decision, factored out so the default is testable without
/// touching process env or the cached `OnceLock`.
///
/// **Byte-for-byte the same predicate as the runtime's
/// `policy::moving_loop_polls_enabled_from_env`.** They are two crates and
/// cannot share a symbol, so `polls_default_matches_codegen_mirror` in
/// perry-runtime pins the pair against a copy of this table instead. Keep the
/// two in step: a codegen default of OFF against a runtime default of ON is not
/// a lost optimisation, it is a collector that defers nursery pressure to a
/// safepoint that is never emitted (see #7690's regression).
pub(crate) fn moving_safepoint_polls_enabled_from_env(value: Option<&str>) -> bool {
    !matches!(value, Some("0") | Some("off") | Some("false"))
}

#[cfg(test)]
mod moving_safepoint_poll_default {
    use super::moving_safepoint_polls_enabled_from_env as emit;

    /// Pins codegen's half of the pair. The runtime half is
    /// `gc::tests::triggers::polls_default_is_on`, and
    /// `polls_default_matches_codegen_mirror` pins that the two tables agree.
    ///
    /// Emitting no poll is not "one fewer instruction": it removes the only
    /// precise safepoint a compute-only loop ever reaches, so a nursery
    /// collection the runtime deferred has nowhere to drain.
    #[test]
    fn unset_emits_the_poll() {
        assert!(emit(None), "unset must emit the loop safepoint poll");
        for kill in ["0", "off", "false"] {
            assert!(!emit(Some(kill)), "{kill} must remain the kill switch");
        }
        for on in ["1", "on", "true"] {
            assert!(emit(Some(on)), "{on} must stay an explicit opt-in");
        }
        assert!(
            emit(Some("yes")),
            "only the documented kill-switch spellings may suppress the poll"
        );
    }
}

/// Emit a `js_gc_loop_safepoint()` after an allocating loop segment has
/// completed and only where the block is not terminated. Body calls must run
/// after `clear_loop_body_shadow_slots`; control calls run after their result
/// has been reduced or discarded. At either point every live heap value is a
/// named local on the shadow stack (no unspilled register temps) — a precise
/// root safepoint where a deferred copying minor can MOVE survivors.
///
/// COVERAGE (Phase 2, follow-up): currently wired into the generic `while`,
/// `do..while`, and `for` back-edges. The specialized/versioned `for`-loop
/// lowering paths in this file (i32-bound-optimized, packed-f64/i32/u32,
/// bulk-fill) and `for-of`/`for-in` do NOT yet emit it, so a hot allocating
/// loop that takes one of those paths won't drain a deferred moving minor until
/// the next event-loop safepoint. Adding the poll to every back-edge across
/// those paths is the remaining Phase 2 codegen work.
pub(crate) fn emit_gc_loop_safepoint(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    controls: &[&perry_hir::Expr],
) -> bool {
    emit_gc_loop_safepoint_unless(ctx, body, controls, false)
}

/// POLL-ONCE: the body-end poll of a loop whose condition poll was emitted.
/// Every iteration, `continue` included, passes the condition block and its
/// poll, so the loop still polls once per iteration and a deferred moving
/// minor waits at most one more iteration: the bound a loop with only a body
/// poll has. The trip-proof witness and the life measure still run.
pub(crate) fn emit_gc_loop_body_end_safepoint(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    condition_polled: bool,
) {
    emit_gc_loop_safepoint_unless(ctx, body, &[], condition_polled);
}

/// [`emit_gc_loop_safepoint`]; `covered` leaves out the poll itself (another
/// poll of the same iteration covers it). True when the segment needs a poll.
fn emit_gc_loop_safepoint_unless(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    controls: &[&perry_hir::Expr],
    covered: bool,
) -> bool {
    crate::verify_facts::life_measure::iteration(ctx, body);
    if !moving_safepoint_polls_enabled() || ctx.block().is_terminated() {
        return false;
    }
    // Check mode: the end of a body counts against the loop's trip proof.
    if controls.is_empty() {
        bounded_poll::witness(ctx);
    }
    // #7480 step 4: never inside a call-free-by-construction fast clone.
    //
    // `lower_element_shape_versioned_for`
    // and the stable-packed loop tier hoist a guard into a preheader and clone
    // the body against it. All rest on the SAME safety argument: the clone makes no call, therefore
    // allocates nothing, therefore cannot collect, therefore the pointer the
    // preheader cached cannot move. Each verifies that by scanning its own
    // emitted blocks afterwards, and a clone whose call-freeness is unproven is
    // never entered — the deref block branches unconditionally to the slow
    // clone and the fast blocks are left as unreachable code.
    //
    // A back-edge poll is a call. Emitting one into the clone therefore does
    // not make the clone slower; it deletes the clone, silently, with the fast
    // blocks still present in the IR for any census to find. #7690 turning
    // these polls back on by default did exactly that to the ELEMENT-SHAPE
    // clone: `churn_read.ts` went 0.03 s -> 0.54 s on the same compiler, every
    // `perry-codegen` test stayed green, and the only symptom was a benchmark
    // that did not move. That is the failure mode
    // `stmt/element_shape_loop.rs`'s module docs predicted in as many words,
    // and `assert_fast_clone_is_entered` is the assertion that now catches it.
    //
    // Skipping the poll here is not a new licence — it is the rule the line
    // below already applies. A poll exists so that an ALLOCATING loop can defer
    // a collection to a safe point; a body that cannot allocate does not need
    // one, which is precisely why `loop_may_allocate` gates the poll at all.
    // `loop_may_allocate` answers from the HIR body, before specialization, so
    // it cannot see that the clone's `arr[j].f` lowers to a bare load rather
    // than to the generic diamond. Inside a fact scope, it can: the clone is
    // call-free or it is not entered, and the slow clone — lowered after the
    // scope is popped — keeps its poll either way.
    if !ctx.element_shape_loop_facts.is_empty()
        || !ctx.stable_packed_loop_facts.is_empty()
        // #9379: the packed-f64 loop clone is the next body the paragraph above
        // predicted — "the next body shape admitted to the matcher that is not
        // provably inert would delete that clone the same way", except this one
        // IS provably inert and was simply not listed. Its entry guard proves a
        // live packed raw-f64 plain Array with the window in bounds, its reads
        // and writes lower to bare `double` load/store on existing slots (so no
        // growth, no realloc, no barrier), and its matcher admits no calls,
        // closures or awaits into the body. `loop_may_allocate` cannot see any
        // of that: it answers from the HIR, where `arr[i] = e` is a generic
        // `IndexSet` that CAN reallocate, which is why it demanded a poll here.
        //
        // The poll was not merely costing its own instructions. Its volatile
        // load is a clobber inside the loop, so the cached receiver base had to
        // be re-derived per element — which is why striding it 1-in-64 (#9316)
        // did not recover the loss and removing it does. Measured on
        // `bench_numeric_array_numeric`: 45 -> 38 ms against node's 38.
        || ctx.receiver_descriptors.has_packed_f64_loop_facts()
        || ctx.versioned_indexed_loop_facts.last().is_some_and(|fact| {
            matches!(
                fact.guard_mode,
                crate::expr::VersionedIndexedGuardMode::CallbackDeopt { .. }
            )
        })
    {
        return false;
    }
    // Only an ALLOCATING loop body can defer a collection to this poll; skip the
    // poll for pure (non-allocating) bodies so numeric/vectorizable loops stay
    // call-free (a poll defeats LLVM auto-vectorization — measured ~2x on a tight
    // scalar reduction). See `loop_may_allocate` for the safe-direction rationale.
    //
    // The coercing operators (`i < n`, `sum + 1`, `i++`) are alloc-free only
    // over operands `expr_is_inert_primitive` proves are non-pointer
    // primitives — a user-defined `valueOf` is arbitrary JS. The borrow of
    // `ctx` ends with the block so the poll emission below can take it
    // mutably.
    let needs_poll = {
        let guarded_byte_index =
            super::number_local_loop::has_guarded_byte_index(ctx, body, controls);
        let is_inert = |e: &perry_hir::Expr| crate::rooting::expr_is_inert_primitive(ctx, e);
        let body = if region_loop::body_cannot_collect(ctx, body) {
            &[][..]
        } else {
            body
        };
        guarded_byte_index || crate::loop_purity::loop_may_allocate(body, controls, &is_inert)
    };
    if !needs_poll {
        return false;
    }
    if !covered {
        emit_armed_gc_loop_safepoint(ctx);
    }
    true
}

/// The poll itself: a load of the runtime's arming word, and the call only on
/// the branch where it is non-zero.
///
/// A bare `call void @js_gc_loop_safepoint()` at every allocating back-edge is
/// what #7721 shipped, and it is the most-executed instruction sequence in an
/// allocating loop — 20 million times in `bench/churn_alloc.ts`, 200 million in
/// `churn_alloc_big.ts`. Its no-work path was an out-of-line call into two
/// `OnceLock` acquire loads, an unconditional atomic increment and a
/// thread-local read; on Darwin the last of those is itself a call to
/// `_tlv_get_addr`, Mach-O having no local-exec TLS model. Measured on the
/// quiet bench host that is ~3 ns of pure overhead per back-edge and it moved
/// three all-numeric benchmarks 15–30 %: `churn_alloc` 0.36 s -> 0.42,
/// `push_cls` 0.34 -> 0.40, `push_num` 0.13 -> 0.17.
///
/// `@PERRY_GC_POLL_ARMED == 0` is a PROOF from the runtime that the call would
/// return without doing anything (`perry-runtime/src/gc/poll_arm.rs`), so the
/// guard is not a heuristic and does not change when a collection happens: the
/// word is armed by the same transition that sets `GC_SAFEPOINT_PENDING`, and
/// under `PERRY_GC_SCHEDULE_SEED` it is armed for the life of the process so the
/// seeded schedule still sees every poll it is entitled to select.
///
/// The load is **volatile** for one reason: this word is written by the runtime
/// from calls LLVM cannot see through, and a poll whose load got hoisted out of
/// its loop or CSE'd across an allocating call would read a stale zero and
/// silently stop draining — the #7721 failure mode (a collector with no nursery
/// evacuation) returning as a codegen bug instead of a default. One `ldr` either
/// way; nothing is bought by leaving it to alias analysis.
///
/// The CALL survives in the IR, which is what `gc_call_effects` classifies,
/// what `scripts/gc_root_dominance_check.py` keys its MOVING classification on,
/// and what `tests/loop_safepoint_purity.rs` counts. It has moved into its own
/// block, and that is a real CFG change, not a cosmetic one — the checker's
/// windows are path-based, so a collection point on one arm of a diamond is
/// still a collection point on every path through it.
fn emit_armed_gc_loop_safepoint(ctx: &mut FnCtx<'_>) {
    // A loop with a trip proof may take this poll back when it is closed.
    let revocable = bounded_poll::poll_block(ctx);
    let poll_idx = ctx.new_block("gcpoll");
    let done_idx = ctx.new_block("gcpoll.done");
    let poll_label = ctx.block_label(poll_idx);
    let done_label = ctx.block_label(done_idx);
    // Packed fast clones stride the poll: the VOLATILE armed load
    // serializes, and its clobber potential forces the receiver-cache base
    // math to be re-derived on EVERY element (disassembly: the `ldr w, [x]`
    // + `cbz` pair plus a re-mask/re-add per element were the last fat in
    // an otherwise branchless fcsel loop). Gate it on `(i & 63) == 0` —
    // plain scalar ops LLVM folds through its unroller — so the volatile
    // load runs once per 64 iterations. Sound: the clone body is call-free,
    // the poll is its only collection point, and a 64-iteration drain delay
    // on a sub-nanosecond body is far inside the poll contract's tolerance
    // (the arm/drain handshake has no fixed-latency requirement, only
    // eventual progress — see gc/poll_arm.rs).
    if let Some(counter_slot) = ctx.poll_stride_counter_slot.clone() {
        let check_idx = ctx.new_block("gcpoll.stride_check");
        let check_label = ctx.block_label(check_idx);
        {
            let blk = ctx.block();
            let i = blk.load(I32, &counter_slot);
            let masked = blk.and(I32, &i, "63");
            let due_slot = blk.icmp_eq(I32, &masked, "0");
            blk.cond_br(&due_slot, &check_label, &done_label);
        }
        ctx.current_block = check_idx;
    }
    {
        let blk = ctx.block();
        let armed = blk.load_volatile(I32, "@PERRY_GC_POLL_ARMED");
        let due = blk.icmp_ne(I32, &armed, "0");
        blk.cond_br(&due, &poll_label, &done_label);
    }
    ctx.current_block = poll_idx;
    {
        let refresh = ctx
            .receiver_descriptors
            .poll_refreshes()
            .expect("every active receiver descriptor must admit a back-edge poll");
        let blk = ctx.block();
        blk.call_void("js_gc_loop_safepoint", &[]);
        // A fired poll may have MOVED every cached packed receiver — reload
        // each active cache (all scopes: an inner loop's poll must refresh
        // outer clones' caches too) from its GC-updated root before any
        // cached-base access runs again.
        for recipe in &refresh {
            let fresh = blk.load(DOUBLE, &recipe.source_root);
            blk.store(DOUBLE, &fresh, &recipe.rooted_box_slot);
        }
        for recipe in &refresh {
            let fresh = blk.load(DOUBLE, &recipe.rooted_box_slot);
            let bits = blk.bitcast_double_to_i64(&fresh);
            let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
            blk.store(I64, &handle, &recipe.base_handle_slot);
        }
    }
    // PR-D: the held element bases, from `this`'s GC-updated root.
    crate::expr::index_get::field_base::emit_poll_refresh(ctx)
        .expect("a held field base re-derives at the poll");
    // Cached element bases of validated windows, from their refreshed handles.
    let element_refresh: Vec<(String, String)> = ctx
        .receiver_descriptors
        .masked_window_array_facts()
        .filter_map(|fact| {
            let slot = fact.elements_slot.clone()?;
            let handle = ctx
                .receiver_descriptors
                .base_handle_slot(fact.array_local_id)?
                .to_owned();
            Some((handle, slot))
        })
        .collect();
    {
        let blk = ctx.block();
        for (handle_slot, elements_slot) in &element_refresh {
            let handle = blk.load(I64, handle_slot);
            let elements = blk.array_elements_addr(&handle);
            blk.store(I64, &elements, elements_slot);
        }
    }
    // Loop regions' array bases (S3), from the same GC-updated roots.

    ctx.block().br(&done_label);
    ctx.current_block = done_idx;
    if let Some(check) = revocable {
        bounded_poll::poll_emitted(ctx, check, done_idx);
    }
}

pub(crate) fn clear_loop_body_shadow_slots(ctx: &mut FnCtx<'_>, body: &[Stmt]) {
    if ctx.block().is_terminated() || ctx.shadow_slot_map.is_empty() {
        return;
    }
    let slots =
        crate::collectors::collect_declared_shadow_slots_in_stmts(body, &ctx.shadow_slot_map);
    if slots.is_empty() {
        return;
    }
    emit_shadow_slot_clears(ctx, &slots);
}

fn guarded_array_aliases_for_loop(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> std::collections::HashSet<u32> {
    let mut aliases = std::collections::HashSet::new();
    aliases.insert(arr_id);
    let guarded_root = crate::expr::local_value_alias_root(ctx, arr_id);
    aliases.insert(guarded_root);
    for alias_id in ctx.local_value_aliases.keys() {
        if crate::expr::local_value_alias_root(ctx, *alias_id) == guarded_root {
            aliases.insert(*alias_id);
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        if let Some(update) = update {
            changed |= collect_guarded_array_aliases_in_expr(ctx, arr_id, update, &mut aliases);
        }
        changed |= collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, &mut aliases);
    }
    aliases
}

fn local_may_alias_guarded_array(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    local_id: u32,
    aliases: &std::collections::HashSet<u32>,
) -> bool {
    aliases.contains(&local_id)
        || crate::expr::local_value_alias_root(ctx, local_id)
            == crate::expr::local_value_alias_root(ctx, arr_id)
}

fn expr_may_resolve_to_guarded_array_alias(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    expr: &perry_hir::Expr,
    aliases: &std::collections::HashSet<u32>,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::LocalGet(id) => local_may_alias_guarded_array(ctx, arr_id, *id, aliases),
        Expr::LocalSet(_, value) => {
            expr_may_resolve_to_guarded_array_alias(ctx, arr_id, value, aliases)
        }
        Expr::Sequence(exprs) => exprs.last().is_some_and(|expr| {
            expr_may_resolve_to_guarded_array_alias(ctx, arr_id, expr, aliases)
        }),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            expr_may_resolve_to_guarded_array_alias(ctx, arr_id, then_expr, aliases)
                || expr_may_resolve_to_guarded_array_alias(ctx, arr_id, else_expr, aliases)
        }
        _ => false,
    }
}

fn collect_guarded_array_alias_for_local_write(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    target_id: u32,
    value: &perry_hir::Expr,
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    target_id != arr_id
        && expr_may_resolve_to_guarded_array_alias(ctx, arr_id, value, aliases)
        && aliases.insert(target_id)
}

fn collect_guarded_array_aliases_in_stmts(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    stmts: &[perry_hir::Stmt],
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    stmts
        .iter()
        .any(|stmt| collect_guarded_array_aliases_in_stmt(ctx, arr_id, stmt, aliases))
}

fn collect_guarded_array_aliases_in_stmt(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    stmt: &perry_hir::Stmt,
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    use perry_hir::Stmt;
    match stmt {
        Stmt::Let { id, init, .. } => init.as_ref().is_some_and(|expr| {
            collect_guarded_array_alias_for_local_write(ctx, arr_id, *id, expr, aliases)
                | collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
        }),
        Stmt::Expr(expr) | Stmt::Return(Some(expr), _) | Stmt::Throw(expr) => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
        }
        Stmt::Return(None, _)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => false,
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, condition, aliases)
                | collect_guarded_array_aliases_in_stmts(ctx, arr_id, then_branch, aliases)
                | else_branch.as_ref().is_some_and(|body| {
                    collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
                })
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, condition, aliases)
                | collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_ref().is_some_and(|stmt| {
                collect_guarded_array_aliases_in_stmt(ctx, arr_id, stmt, aliases)
            }) | condition.as_ref().is_some_and(|expr| {
                collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
            }) | update.as_ref().is_some_and(|expr| {
                collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
            }) | collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
                | catch.as_ref().is_some_and(|catch| {
                    collect_guarded_array_aliases_in_stmts(ctx, arr_id, &catch.body, aliases)
                })
                | finally.as_ref().is_some_and(|body| {
                    collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
                })
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, discriminant, aliases)
                | cases.iter().any(|case| {
                    case.test.as_ref().is_some_and(|expr| {
                        collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
                    }) | collect_guarded_array_aliases_in_stmts(ctx, arr_id, &case.body, aliases)
                })
        }
        Stmt::Labeled { body, .. } => {
            collect_guarded_array_aliases_in_stmt(ctx, arr_id, body.as_ref(), aliases)
        }
    }
}

fn collect_guarded_array_aliases_in_expr(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    expr: &perry_hir::Expr,
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    use perry_hir::Expr;
    let mut changed = match expr {
        Expr::LocalSet(id, value) => {
            collect_guarded_array_alias_for_local_write(ctx, arr_id, *id, value, aliases)
        }
        _ => false,
    };
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        changed |= collect_guarded_array_aliases_in_expr(ctx, arr_id, child, aliases);
    });
    changed
}

/// Inspect a `for` loop's condition expression and body, and return
/// `Some(...)` if the loop is the well-known shape
/// `for (let i = ...; i < <arr>.length; ...) { body }` (or `<=`) AND the
/// body is provably free of operations that can change `arr.length`.
///
/// Also recognizes fixed-width native-buffer guards such as
/// `i + 4 <= buf.length`. The hoist descriptor keeps the LHS addend so the
/// fast condition remains `i + 4 <= len`, not `i <= len`.
///
/// The walker also accepts `arr[i] = expr` IndexSets where `i` is the
/// loop counter from a strict `<` condition — those are guaranteed
/// inbounds and therefore can't trigger the realloc slow path that would
/// extend `arr.length`. Under `<=`, `i == arr.length` is reachable, so
/// array writes must go through the normal extension-capable path.
///
/// The proof is intentionally disabled when the guarded array has a local alias
/// in scope, or when the loop/update creates one. The existing walker reasons
/// about one local id; accepting `const alias = arr; alias.push(...)` would let
/// a length mutation bypass both the cached-length slot and the derived
/// bounded-index facts.
///
/// `ask_quiet`: the walker asks of every read, store and operator whether
/// it runs program code (`crate::quiet`). Off for a versioned clone, whose
/// emitted blocks are scanned for calls instead.
fn classify_for_length_hoist_impl(
    ctx: &crate::expr::FnCtx<'_>,
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    allow_materialization_hazard: bool,
    ask_quiet: bool,
) -> Option<LengthHoist> {
    use perry_hir::{BinaryOp, CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let arr_id = match right {
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => match object.as_ref() {
            Expr::LocalGet(id) => *id,
            _ => return None,
        },
        _ => return None,
    };
    let receiver_is_eligible = if allow_materialization_hazard {
        // Module globals qualify alongside plain locals: the storage is a
        // registered root cell read with one load (the same addressable set
        // `packed_loop_array_binding_storage_is_addressable` admits), the
        // matched body is call-free so nothing can rebind the global
        // mid-loop, and the entry guard revalidates the live array either
        // way. Excluding them silently kept every module-global receiver's
        // `i < g.length` loop off the versioned clones (probe: 8.1 ns/el
        // for a count loop the local-receiver twin runs at 1.6).
        let plain_local = ctx.locals.contains_key(&arr_id)
            && !ctx.boxed_vars.contains(&arr_id)
            && !ctx.module_globals.contains_key(&arr_id);
        let module_global =
            !ctx.locals.contains_key(&arr_id) && ctx.module_globals.contains_key(&arr_id);
        (plain_local || module_global) && !ctx.scalar_replaced_arrays.contains_key(&arr_id)
    } else {
        array_length_receiver_is_loop_local(ctx, arr_id)
    };
    if !receiver_is_eligible {
        return None;
    }
    let mut names = named_len::Names::new(
        ctx,
        arr_id,
        guarded_array_aliases_for_loop(ctx, arr_id, update, body),
        ask_quiet,
    );
    let (bounded_idx_id, lhs_addend) = match left {
        Expr::LocalGet(id) => (*id, 0),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(addend)) => {
                let addend = if matches!(op, BinaryOp::Sub) {
                    addend.checked_neg()?
                } else {
                    *addend
                };
                if !(0..=i32::MAX as i64).contains(&addend) {
                    return None;
                }
                (*id, addend as i32)
            }
            (Expr::Integer(addend), Expr::LocalGet(id)) if matches!(op, BinaryOp::Add) => {
                if !(0..=i32::MAX as i64).contains(addend) {
                    return None;
                }
                (*id, *addend as i32)
            }
            _ => return None,
        },
        _ => return None,
    };
    let has_strict_bound = matches!(op, CompareOp::Lt) && lhs_addend == 0;
    // The bound's own read: `a.length` of a receiver that may run a getter
    // or a trap for it is read at every step.
    if names.quiet && !crate::quiet::site(ctx, right) {
        named_len::quiet_diag(ctx, arr_id, "refused:length-read");
        return None;
    }
    let preserved = |names: &named_len::Names| {
        body.iter().all(|s| {
            stmt_preserves_array_length(ctx, s, arr_id, bounded_idx_id, has_strict_bound, names)
        }) && update
            .is_none_or(|e| expr_preserves_array_length(ctx, e, arr_id, u32::MAX, false, names))
    };
    // First with every other receiver feared; a loop refused that way is
    // asked again with the facts' word on them (`named_len`).
    let mut named = false;
    if !preserved(&names) {
        let cleared = names.ask(ctx, arr_id);
        if cleared.is_none() || !preserved(&names) {
            // A loop only its implicit-code sites refuse (`crate::quiet`).
            if names.quiet && named_len::diag_on() {
                names.quiet = false;
                if preserved(&names) {
                    named_len::quiet_diag(ctx, arr_id, "refused:site");
                }
            }
            return None;
        }
        let cleared = cleared?;
        if !cleared {
            named_len::diag(ctx, arr_id, "refused:no-fact");
            return None;
        }
        named_len::diag(ctx, arr_id, "named");
        named = true;
    }
    let buffer_bounds_width_units = match op {
        CompareOp::Lt => i64::from(lhs_addend).checked_add(1),
        CompareOp::Le => Some(i64::from(lhs_addend)),
        _ => None,
    }
    .filter(|width| *width >= 1 && *width <= u32::MAX as i64)
    .map(|width| width as u32);
    if names.quiet {
        named_len::quiet_diag(ctx, arr_id, "kept");
    }
    Some(LengthHoist {
        arr_id,
        counter_id: bounded_idx_id,
        op,
        lhs_addend,
        buffer_bounds_width_units,
        named,
        quiet: names.quiet,
    })
}

fn classify_for_length_hoist_rejection(
    ctx: &crate::expr::FnCtx<'_>,
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> Option<LengthHoistRejection> {
    use perry_hir::{BinaryOp, CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let arr_id = match right {
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => match object.as_ref() {
            Expr::LocalGet(id) => *id,
            _ => return None,
        },
        _ => return None,
    };
    let receiver_has_materialization_hazard = ctx.native_facts.has_materialization_hazard(arr_id);
    if !array_length_receiver_is_loop_local(ctx, arr_id) && !receiver_has_materialization_hazard {
        return None;
    }
    let (bounded_idx_id, lhs_addend) = match left {
        Expr::LocalGet(id) => (*id, 0),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(addend)) => {
                let addend = if matches!(op, BinaryOp::Sub) {
                    addend.checked_neg()?
                } else {
                    *addend
                };
                if !(0..=i32::MAX as i64).contains(&addend) {
                    return None;
                }
                (*id, addend as i32)
            }
            (Expr::Integer(addend), Expr::LocalGet(id)) if matches!(op, BinaryOp::Add) => {
                if !(0..=i32::MAX as i64).contains(addend) {
                    return None;
                }
                (*id, *addend as i32)
            }
            _ => return None,
        },
        _ => return None,
    };
    let has_strict_bound = matches!(op, CompareOp::Lt) && lhs_addend == 0;
    let guarded_aliases = named_len::Names::new(
        ctx,
        arr_id,
        guarded_array_aliases_for_loop(ctx, arr_id, update, body),
        true,
    )
    .asked(ctx, arr_id);
    let body_effect = stmts_array_length_effect(
        ctx,
        body,
        arr_id,
        bounded_idx_id,
        has_strict_bound,
        &guarded_aliases,
    );
    if body_effect != LoopArrayLengthEffect::Preserves {
        return Some(LengthHoistRejection {
            arr_id,
            effect: body_effect,
        });
    }
    if let Some(update) = update {
        let update_effect =
            expr_array_length_effect(ctx, update, arr_id, u32::MAX, false, &guarded_aliases);
        if update_effect != LoopArrayLengthEffect::Preserves {
            return Some(LengthHoistRejection {
                arr_id,
                effect: update_effect,
            });
        }
    }
    if receiver_has_materialization_hazard {
        return Some(LengthHoistRejection {
            arr_id,
            effect: LoopArrayLengthEffect::MaterializationHazard,
        });
    }
    None
}

fn array_length_receiver_is_loop_local(ctx: &crate::expr::FnCtx<'_>, arr_id: u32) -> bool {
    // A typed-array annotation can name a getter-bearing object. Only an
    // owned sealed binding or a proven native view licenses a header length;
    // the generic path must evaluate a possibly observable getter each time.
    let object = perry_hir::Expr::LocalGet(arr_id);
    if crate::type_analysis::is_typed_array_expr(ctx, &object)
        && !ctx.sealed_buffer_locals.contains(&arr_id)
        && crate::expr::proven_view_receiver(ctx, &object).is_none()
    {
        return false;
    }
    ctx.locals.contains_key(&arr_id)
        && !ctx.boxed_vars.contains(&arr_id)
        && !ctx.module_globals.contains_key(&arr_id)
        && !ctx.scalar_replaced_arrays.contains_key(&arr_id)
        && !ctx.native_facts.has_materialization_hazard(arr_id)
}

/// Inspect a `for` loop's condition and return `Some((counter_id, bound_id,
/// op))` if the condition is the shape `counter < bound` (or `<=`) where
/// both sides are `LocalGet` ids, the counter is in `integer_locals`, and the
/// bound is an accessible, loop-invariant local that is statically safe to
/// materialize as signed i32.
///
/// Used by `lower_for` to enable the same i32 counter specialization as
/// the `i < arr.length` peephole (`classify_for_length_hoist`) on the
/// common case where the loop bound is a local variable with a proven i32
/// representation. Ambiguous `number`/`any` bounds are handled by the guarded
/// dynamic classifier or the generic JS comparison path instead.
pub(crate) fn classify_for_local_bound(
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    ctx: &crate::expr::FnCtx<'_>,
) -> Option<(u32, u32, perry_hir::CompareOp)> {
    use perry_hir::{CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let counter_id = match left {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    let bound_id = match right {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    // Counter must be provably integer-valued (initialized from integer
    // literal, only mutated by Update ++/--).
    // #11052: the i32 condition path is only valid when every update can keep
    // its shadow in sync. A captured mutable counter lives in a heap box;
    // `Update` writes that box and deliberately returns before touching
    // `i32_counter_slots`. Installing a fresh stack shadow for such a counter
    // leaves the condition reading its initial value forever. Captures and
    // module globals likewise do not own ordinary local storage that this
    // optimization may shadow.
    if !ctx.integer_locals.contains(&counter_id)
        || !local_has_readable_slot(ctx, counter_id)
        || ctx.boxed_vars.contains(&counter_id)
        || ctx.closure_captures.contains_key(&counter_id)
        || ctx.module_globals.contains_key(&counter_id)
    {
        return None;
    }
    // Bound is safe to hoist only when it is both i32-proven and loop
    // invariant. A `number`-typed local can hold 1.5/NaN/Infinity at runtime;
    // using unguarded `fptosi` for those values changes JS trip counts.
    if !local_bound_storage_accessible(ctx, bound_id)
        || !local_bound_is_loop_invariant(cond, update, body, bound_id)
        || !local_bound_can_use_static_i32(ctx, bound_id)
    {
        return None;
    }
    Some((counter_id, bound_id, op))
}

/// Like [`classify_for_local_bound`], but for the case the static classifier
/// deliberately rejects: an `i < n` / `i <= n` loop whose bound `n` is an
/// accessible (unboxed, non-module-global), loop-invariant local that is not
/// statically proven safe for unguarded `fptosi`.
///
/// The caller emits a one-time finite-integral-i32 guard at the loop head and
/// runs the `icmp slt/sle i32` fast loop only when the guard holds. Non-number,
/// NaN, infinity, fractional, and out-of-i32-range bounds fall back to the
/// generic per-iteration comparison, preserving JS semantics.
pub(crate) fn classify_for_local_bound_dynamic(
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    ctx: &crate::expr::FnCtx<'_>,
) -> Option<(u32, u32, perry_hir::CompareOp)> {
    use perry_hir::{CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let counter_id = match left {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    let bound_id = match right {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    // An int32 counter shares its i32 slot with the loop. Any other counter is
    // still admissible when it can take a loop-PRIVATE i32 copy: the guard
    // then range-checks its runtime value as well as the bound's, so the copy
    // is exact whenever the fast loop runs, and the f64 slot stays the value
    // everywhere else.
    if !ctx.integer_locals.contains(&counter_id)
        && !dynamic_bound_private_counter_is_safe(ctx, counter_id, update, body)
    {
        return None;
    }
    if !local_bound_storage_accessible(ctx, bound_id)
        || !local_bound_is_loop_invariant(cond, update, body, bound_id)
    {
        return None;
    }
    Some((counter_id, bound_id, op))
}

fn local_bound_storage_accessible(ctx: &crate::expr::FnCtx<'_>, bound_id: u32) -> bool {
    // Repsel Phase 1: a canonical-i32 bound has no `ctx.locals` entry; its
    // i32 slot is directly readable storage (better, even — no conversion).
    local_has_readable_slot(ctx, bound_id)
        && !ctx.boxed_vars.contains(&bound_id)
        && !ctx.module_globals.contains_key(&bound_id)
}

/// Does `local_id` own function-local storage a loop matcher can read back
/// directly (as opposed to a closure capture or a stale HIR id)?
///
/// Both registries have to be consulted. Representation-selection Phase 1
/// (`expr/slot_rep.rs`) made the canonical i32 slot the **only** storage for a
/// proven-integer local: such a local is registered in `ctx.local_slot_reps`
/// (with its alloca in `ctx.i32_counter_slots`) and has **no** `ctx.locals`
/// entry at all. A bare `ctx.locals.contains_key(..)` test therefore stopped
/// admitting exactly the locals the loop matchers are written for — integer
/// counters and integer bounds — the moment Phase 1 landed.
///
/// That is how #7287 happened: the #5093 class-field versioned loop gated on
/// `ctx.locals` for both its counter and its bound, so after Phase 1 it matched
/// nothing, and `09_method_calls` paid the per-access guard diamond on every
/// iteration with no hoisted form to fall into. It was unreachable in the other
/// configuration too — under the pre-Phase-1 parallel-shadow model a `++`
/// counter never earned an i32 shadow, which the lowering separately requires.
/// `class_field_versioned_loop_fires_for_module_scope_counter` is the assertion
/// that the lowering is live; keep it that way (CLAUDE.md, "a gate must assert
/// its subject was live").
pub(super) fn local_has_readable_slot(ctx: &crate::expr::FnCtx<'_>, local_id: u32) -> bool {
    ctx.locals.contains_key(&local_id) || ctx.local_slot_reps.contains_key(&local_id)
}

pub(super) fn local_bound_is_loop_invariant(
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    bound_id: u32,
) -> bool {
    !expr_mutates_local(cond, bound_id)
        && update.is_none_or(|expr| !expr_mutates_local(expr, bound_id))
        && !stmts_mutate_local(body, bound_id)
}

fn local_bound_can_use_static_i32(ctx: &crate::expr::FnCtx<'_>, bound_id: u32) -> bool {
    if ctx.integer_locals.contains(&bound_id)
        && crate::expr::int_range_expr(ctx, &perry_hir::Expr::LocalGet(bound_id))
            .is_some_and(|range| range.min >= i32::MIN as i64 && range.max <= i32::MAX as i64)
    {
        return true;
    }
    min_length_bound_can_use_static_i32(ctx, bound_id)
}

fn min_length_bound_can_use_static_i32(ctx: &crate::expr::FnCtx<'_>, bound_id: u32) -> bool {
    let Some(buffer_ids) = ctx.min_length_bounds.get(&bound_id) else {
        return false;
    };
    !buffer_ids.is_empty()
        && buffer_ids.iter().all(|buffer_id| {
            ctx.receiver_descriptors
                .buffer_view(buffer_id)
                .and_then(|view| view.length_source.as_ref())
                .is_some_and(|source| length_source_can_use_static_i32(ctx, source))
        })
}

fn length_source_can_use_static_i32(ctx: &crate::expr::FnCtx<'_>, source: &LengthSource) -> bool {
    match source {
        LengthSource::Constant(n) => (0..=i64::from(i32::MAX)).contains(n),
        LengthSource::Local { id, addend } => {
            let Some(range) = crate::expr::int_range_expr(ctx, &perry_hir::Expr::LocalGet(*id))
            else {
                return false;
            };
            range
                .min
                .checked_add(*addend)
                .zip(range.max.checked_add(*addend))
                .is_some_and(|(min, max)| min >= 0 && max <= i64::from(i32::MAX))
        }
        LengthSource::Unknown => false,
    }
}

pub(super) fn loop_counter_bounds_are_safe(
    ctx: &crate::expr::FnCtx<'_>,
    counter_id: u32,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> bool {
    loop_counter_is_nonnegative_at_entry(ctx, counter_id)
        && update_is_absent_or_counter_increment(update, counter_id)
        && !stmts_mutate_local(body, counter_id)
}

pub(super) fn loop_counter_entry_i32_range_is_safe(
    init: Option<&perry_hir::Stmt>,
    counter_id: u32,
) -> bool {
    use perry_hir::{Expr, Stmt};
    let Some(Stmt::Let {
        id,
        init: Some(init),
        ..
    }) = init
    else {
        return false;
    };
    if *id != counter_id {
        return false;
    }
    match init {
        Expr::Integer(n) => (0..=i64::from(i32::MAX)).contains(n),
        Expr::Number(n) => {
            n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= f64::from(i32::MAX)
        }
        _ => false,
    }
}

fn loop_counter_is_nonnegative_at_entry(ctx: &crate::expr::FnCtx<'_>, counter_id: u32) -> bool {
    ctx.nonnegative_integer_locals.contains(&counter_id)
        || crate::expr::int_range_expr(ctx, &perry_hir::Expr::LocalGet(counter_id))
            .is_some_and(|range| range.min >= 0)
}

fn update_is_absent_or_counter_increment(
    update: Option<&perry_hir::Expr>,
    counter_id: u32,
) -> bool {
    use perry_hir::{Expr, UpdateOp};
    update.is_none_or(|expr| {
        matches!(
            expr,
            Expr::Update {
                id,
                op: UpdateOp::Increment,
                ..
            } if *id == counter_id
        )
    })
}

pub(super) fn stmts_mutate_local(stmts: &[perry_hir::Stmt], local_id: u32) -> bool {
    stmts.iter().any(|stmt| stmt_mutates_local(stmt, local_id))
}

fn stmt_mutates_local(stmt: &perry_hir::Stmt, local_id: u32) -> bool {
    use perry_hir::Stmt;
    match stmt {
        Stmt::Let { init, .. } => init
            .as_ref()
            .is_some_and(|expr| expr_mutates_local(expr, local_id)),
        Stmt::Expr(expr) | Stmt::Return(Some(expr), _) | Stmt::Throw(expr) => {
            expr_mutates_local(expr, local_id)
        }
        Stmt::Return(None, _)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => false,
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_mutates_local(condition, local_id)
                || stmts_mutate_local(then_branch, local_id)
                || else_branch
                    .as_ref()
                    .is_some_and(|body| stmts_mutate_local(body, local_id))
        }
        Stmt::While { condition, body } => {
            expr_mutates_local(condition, local_id) || stmts_mutate_local(body, local_id)
        }
        Stmt::DoWhile { body, condition } => {
            stmts_mutate_local(body, local_id) || expr_mutates_local(condition, local_id)
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_ref()
                .is_some_and(|stmt| stmt_mutates_local(stmt.as_ref(), local_id))
                || condition
                    .as_ref()
                    .is_some_and(|expr| expr_mutates_local(expr, local_id))
                || update
                    .as_ref()
                    .is_some_and(|expr| expr_mutates_local(expr, local_id))
                || stmts_mutate_local(body, local_id)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            stmts_mutate_local(body, local_id)
                || catch
                    .as_ref()
                    .is_some_and(|catch| stmts_mutate_local(&catch.body, local_id))
                || finally
                    .as_ref()
                    .is_some_and(|body| stmts_mutate_local(body, local_id))
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            expr_mutates_local(discriminant, local_id)
                || cases.iter().any(|case| {
                    case.test
                        .as_ref()
                        .is_some_and(|expr| expr_mutates_local(expr, local_id))
                        || stmts_mutate_local(&case.body, local_id)
                })
        }
        Stmt::Labeled { body, .. } => stmt_mutates_local(body.as_ref(), local_id),
    }
}

pub(super) fn expr_mutates_local(expr: &perry_hir::Expr, local_id: u32) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::LocalSet(id, value) => *id == local_id || expr_mutates_local(value, local_id),
        Expr::Update { id, .. } => *id == local_id,
        Expr::Closure { params, body, .. } => {
            params.iter().any(|param| {
                param
                    .default
                    .as_ref()
                    .is_some_and(|expr| expr_mutates_local(expr, local_id))
            }) || stmts_mutate_local(body, local_id)
        }
        _ => {
            let mut found = false;
            perry_hir::walker::walk_expr_children(expr, &mut |child| {
                if !found && expr_mutates_local(child, local_id) {
                    found = true;
                }
            });
            found
        }
    }
}

fn first_blocking_loop_effect<I>(effects: I) -> LoopArrayLengthEffect
where
    I: IntoIterator<Item = LoopArrayLengthEffect>,
{
    effects
        .into_iter()
        .find(|effect| *effect != LoopArrayLengthEffect::Preserves)
        .unwrap_or(LoopArrayLengthEffect::Preserves)
}

fn stmts_array_length_effect(
    ctx: &crate::expr::FnCtx<'_>,
    stmts: &[perry_hir::Stmt],
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> LoopArrayLengthEffect {
    first_blocking_loop_effect(stmts.iter().map(|stmt| {
        stmt_array_length_effect(ctx, stmt, arr_id, bounded_idx_id, has_strict_bound, aliases)
    }))
}

fn stmt_array_length_effect(
    ctx: &crate::expr::FnCtx<'_>,
    s: &perry_hir::Stmt,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> LoopArrayLengthEffect {
    use perry_hir::Stmt;
    match s {
        Stmt::Expr(e) | Stmt::Throw(e) => {
            expr_array_length_effect(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }
        Stmt::Return(opt, _) => opt.as_ref().map_or(LoopArrayLengthEffect::Preserves, |e| {
            expr_array_length_effect(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::Let { init, .. } => init.as_ref().map_or(LoopArrayLengthEffect::Preserves, |e| {
            expr_array_length_effect(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => first_blocking_loop_effect(
            std::iter::once(expr_array_length_effect(
                ctx,
                condition,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ))
            .chain(then_branch.iter().map(|stmt| {
                stmt_array_length_effect(
                    ctx,
                    stmt,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }))
            .chain(else_branch.iter().flat_map(|body| {
                body.iter().map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })),
        ),
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            first_blocking_loop_effect(
                std::iter::once(expr_array_length_effect(
                    ctx,
                    condition,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                ))
                .chain(body.iter().map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })),
            )
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => first_blocking_loop_effect(
            init.iter()
                .map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
                .chain(condition.iter().map(|expr| {
                    expr_array_length_effect(
                        ctx,
                        expr,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                }))
                .chain(update.iter().map(|expr| {
                    expr_array_length_effect(
                        ctx,
                        expr,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                }))
                .chain(body.iter().map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })),
        ),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => first_blocking_loop_effect(
            body.iter()
                .map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
                .chain(catch.iter().flat_map(|catch| {
                    catch.body.iter().map(|stmt| {
                        stmt_array_length_effect(
                            ctx,
                            stmt,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    })
                }))
                .chain(finally.iter().flat_map(|body| {
                    body.iter().map(|stmt| {
                        stmt_array_length_effect(
                            ctx,
                            stmt,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    })
                })),
        ),
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => first_blocking_loop_effect(
            std::iter::once(expr_array_length_effect(
                ctx,
                discriminant,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ))
            .chain(cases.iter().flat_map(|case| {
                case.test
                    .iter()
                    .map(|expr| {
                        expr_array_length_effect(
                            ctx,
                            expr,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    })
                    .chain(case.body.iter().map(|stmt| {
                        stmt_array_length_effect(
                            ctx,
                            stmt,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    }))
            })),
        ),
        Stmt::Labeled { body, .. } => stmt_array_length_effect(
            ctx,
            body.as_ref(),
            arr_id,
            bounded_idx_id,
            has_strict_bound,
            aliases,
        ),
        Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {
            LoopArrayLengthEffect::Preserves
        }
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {
            LoopArrayLengthEffect::Preserves
        }
    }
}

fn expr_array_length_effect(
    ctx: &crate::expr::FnCtx<'_>,
    e: &perry_hir::Expr,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> LoopArrayLengthEffect {
    use perry_hir::{ArrayElement, Expr};
    let walk = |sub: &Expr| {
        expr_array_length_effect(ctx, sub, arr_id, bounded_idx_id, has_strict_bound, aliases)
    };
    // A site that may run program code is a call (`crate::quiet`).
    if aliases.quiet && !crate::quiet::site(ctx, e) {
        return LoopArrayLengthEffect::UnknownCallEscape;
    }
    match e {
        Expr::ArrayPush {
            array_id, value, ..
        } => {
            if aliases.local_may_be(ctx, arr_id, *array_id) {
                LoopArrayLengthEffect::AliasLengthMutation
            } else {
                walk(value)
            }
        }
        Expr::ArrayPop(id) | Expr::ArrayShift(id) => {
            if aliases.local_may_be(ctx, arr_id, *id) {
                LoopArrayLengthEffect::AliasLengthMutation
            } else {
                LoopArrayLengthEffect::Preserves
            }
        }
        Expr::ArraySplice {
            array_id,
            start,
            delete_count,
            items,
        } => {
            if aliases.local_may_be(ctx, arr_id, *array_id) {
                LoopArrayLengthEffect::AliasLengthMutation
            } else {
                first_blocking_loop_effect(
                    std::iter::once(walk(start))
                        .chain(delete_count.iter().map(|expr| walk(expr)))
                        .chain(items.iter().map(walk)),
                )
            }
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            if let Expr::LocalGet(id) = object.as_ref() {
                if aliases.local_may_be(ctx, arr_id, *id) {
                    if has_strict_bound
                        && matches!(index.as_ref(), Expr::LocalGet(idx_id) if *idx_id == bounded_idx_id)
                    {
                        return walk(value);
                    }
                    return LoopArrayLengthEffect::ArrayLengthMutation;
                }
            }
            if aliases.store_may_reach(ctx, arr_id, object) {
                return LoopArrayLengthEffect::AliasLengthMutation;
            }
            first_blocking_loop_effect([walk(object), walk(index), walk(value)])
        }
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } => {
            let target_is_arr = matches!(target.as_ref(), Expr::LocalGet(id) if aliases.local_may_be(ctx, arr_id, *id));
            let receiver_is_arr = matches!(receiver.as_ref(), Expr::LocalGet(id) if aliases.local_may_be(ctx, arr_id, *id));
            if target_is_arr || receiver_is_arr {
                if target_is_arr
                    && receiver_is_arr
                    && has_strict_bound
                    && matches!(key.as_ref(), Expr::LocalGet(idx_id) if *idx_id == bounded_idx_id)
                {
                    return walk(value);
                }
                return LoopArrayLengthEffect::DynamicPropertyWrite;
            }
            if aliases.store_may_reach(ctx, arr_id, target)
                || aliases.store_may_reach(ctx, arr_id, receiver)
            {
                return LoopArrayLengthEffect::AliasLengthMutation;
            }
            first_blocking_loop_effect([walk(target), walk(key), walk(value), walk(receiver)])
        }
        Expr::LocalSet(id, value) => {
            if *id == arr_id || *id == bounded_idx_id {
                LoopArrayLengthEffect::Reassignment
            } else {
                walk(value)
            }
        }
        Expr::Update { id, .. } => {
            if *id == arr_id || *id == bounded_idx_id {
                LoopArrayLengthEffect::Reassignment
            } else {
                LoopArrayLengthEffect::Preserves
            }
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                // Only a PROVEN reader or `equals` runs no program code: an
                // unproven one may dispatch to a patched `Buffer.prototype`
                // member.
                if (is_buffer_numeric_read_method(property) || property == "equals")
                    && is_static_buffer_receiver(ctx, object)
                    && crate::builtin_proto::native_member_proven(ctx, callee)
                {
                    return first_blocking_loop_effect(
                        std::iter::once(walk(object)).chain(args.iter().map(walk)),
                    );
                }
            }
            LoopArrayLengthEffect::UnknownCallEscape
        }
        Expr::NativeMethodCall { .. } | Expr::CallSpread { .. } => {
            LoopArrayLengthEffect::UnknownCallEscape
        }
        Expr::Closure { .. } => LoopArrayLengthEffect::UnknownCallEscape,
        Expr::Await(operand, _) | Expr::QueueMicrotask(operand) => {
            let operand_effect = walk(operand);
            if operand_effect != LoopArrayLengthEffect::Preserves {
                operand_effect
            } else {
                LoopArrayLengthEffect::AsyncMicrotask
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            first_blocking_loop_effect([walk(left), walk(right)])
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::Delete(operand)
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand)
        | Expr::ObjectCoerce(operand)
        | Expr::BooleanCoerce(operand)
        | Expr::NumberCoerce(operand) => walk(operand),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => first_blocking_loop_effect([walk(condition), walk(then_expr), walk(else_expr)]),
        Expr::PropertyGet { object, .. } => walk(object),
        Expr::PropertySet { .. } => LoopArrayLengthEffect::DynamicPropertyWrite,
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            first_blocking_loop_effect([walk(object), walk(index)])
        }
        Expr::Uint8ArrayGet { array, index } => {
            first_blocking_loop_effect([walk(array), walk(index)])
        }
        Expr::Uint8ArraySet {
            array,
            index,
            value,
        } => first_blocking_loop_effect([walk(array), walk(index), walk(value)]),
        Expr::BufferIndexGet { buffer, index } => {
            first_blocking_loop_effect([walk(buffer), walk(index)])
        }
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
        } => first_blocking_loop_effect([walk(buffer), walk(index), walk(value)]),
        Expr::MathImul(a, b) | Expr::MathPow(a, b) => {
            first_blocking_loop_effect([walk(a), walk(b)])
        }
        Expr::MathMin(elems) | Expr::MathMax(elems) => {
            first_blocking_loop_effect(elems.iter().map(walk))
        }
        Expr::MathAbs(a)
        | Expr::MathSqrt(a)
        | Expr::MathFloor(a)
        | Expr::MathCeil(a)
        | Expr::MathRound(a)
        | Expr::MathTrunc(a)
        | Expr::MathSign(a)
        | Expr::MathF16round(a) => walk(a),
        Expr::Array(elements, _) => first_blocking_loop_effect(elements.iter().map(|expr| {
            if expr_may_resolve_to_guarded_array_alias(ctx, arr_id, expr, &aliases.ids) {
                LoopArrayLengthEffect::AggregateAliasEscape
            } else {
                walk(expr)
            }
        })),
        Expr::ArraySpread(elements) => {
            first_blocking_loop_effect(elements.iter().map(|el| match el {
                ArrayElement::Expr(e) => {
                    if expr_may_resolve_to_guarded_array_alias(ctx, arr_id, e, &aliases.ids) {
                        LoopArrayLengthEffect::AggregateAliasEscape
                    } else {
                        walk(e)
                    }
                }
                ArrayElement::Spread(e) => walk(e),
                ArrayElement::Hole => LoopArrayLengthEffect::Preserves,
            }))
        }
        Expr::Object(fields) => first_blocking_loop_effect(fields.iter().map(|(_, value)| {
            if expr_may_resolve_to_guarded_array_alias(ctx, arr_id, value, &aliases.ids) {
                LoopArrayLengthEffect::AggregateAliasEscape
            } else {
                walk(value)
            }
        })),
        Expr::LocalGet(_)
        | Expr::GlobalGet(_)
        | Expr::FuncRef(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::String(_)
        | Expr::WtfString(_) => LoopArrayLengthEffect::Preserves,
        _ => LoopArrayLengthEffect::UnsupportedExpression,
    }
}

pub(crate) fn stmt_preserves_array_length(
    ctx: &crate::expr::FnCtx<'_>,
    s: &perry_hir::Stmt,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> bool {
    use perry_hir::Stmt;
    match s {
        Stmt::Expr(e) | Stmt::Throw(e) => {
            expr_preserves_array_length(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }
        Stmt::Return(opt, _) => opt.as_ref().is_none_or(|e| {
            expr_preserves_array_length(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::Let { init, .. } => init.as_ref().is_none_or(|e| {
            expr_preserves_array_length(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_preserves_array_length(
                ctx,
                condition,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ) && then_branch.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && else_branch.as_ref().is_none_or(|b| {
                b.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            expr_preserves_array_length(
                ctx,
                condition,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ) && body.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            })
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_ref().is_none_or(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && condition.as_ref().is_none_or(|e| {
                expr_preserves_array_length(
                    ctx,
                    e,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && update.as_ref().is_none_or(|e| {
                expr_preserves_array_length(
                    ctx,
                    e,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && body.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            })
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            body.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && catch.as_ref().is_none_or(|c| {
                c.body.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            }) && finally.as_ref().is_none_or(|b| {
                b.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            expr_preserves_array_length(
                ctx,
                discriminant,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ) && cases.iter().all(|c| {
                c.test.as_ref().is_none_or(|e| {
                    expr_preserves_array_length(
                        ctx,
                        e,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                }) && c.body.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })
        }
        Stmt::Labeled { body, .. } => stmt_preserves_array_length(
            ctx,
            body.as_ref(),
            arr_id,
            bounded_idx_id,
            has_strict_bound,
            aliases,
        ),
        Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => true,
        // Clearing box cells mutates no array.
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => true,
    }
}

fn is_static_buffer_receiver(ctx: &crate::expr::FnCtx<'_>, object: &perry_hir::Expr) -> bool {
    matches!(
        crate::type_analysis::static_type_of(ctx, object),
        Some(perry_hir::types::Type::Named(name)) if name == "Buffer"
    )
}

fn is_buffer_numeric_read_method(method: &str) -> bool {
    matches!(
        method,
        "readUInt8"
            | "readUint8"
            | "readInt8"
            | "readUInt16BE"
            | "readUint16BE"
            | "readUInt16LE"
            | "readUint16LE"
            | "readInt16BE"
            | "readInt16LE"
            | "readUInt32BE"
            | "readUint32BE"
            | "readUInt32LE"
            | "readUint32LE"
            | "readInt32BE"
            | "readInt32LE"
            | "readFloatBE"
            | "readFloatLE"
            | "readDoubleBE"
            | "readDoubleLE"
    )
}

pub(crate) fn expr_preserves_array_length(
    ctx: &crate::expr::FnCtx<'_>,
    e: &perry_hir::Expr,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> bool {
    use perry_hir::{ArrayElement, Expr};
    let walk = |sub: &Expr| {
        expr_preserves_array_length(ctx, sub, arr_id, bounded_idx_id, has_strict_bound, aliases)
    };
    // A site that may run program code is a call (`crate::quiet`): the
    // code it runs is not this loop's, and may change any length.
    if aliases.quiet && !crate::quiet::site(ctx, e) {
        return false;
    }
    match e {
        Expr::ArrayPush {
            array_id, value, ..
        } => !aliases.local_may_be(ctx, arr_id, *array_id) && walk(value),
        Expr::ArrayPop(id) | Expr::ArrayShift(id) => !aliases.local_may_be(ctx, arr_id, *id),
        Expr::ArraySplice {
            array_id,
            start,
            delete_count,
            items,
        } => {
            !aliases.local_may_be(ctx, arr_id, *array_id)
                && walk(start)
                && delete_count.as_ref().is_none_or(|e| walk(e))
                && items.iter().all(&walk)
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            // `arr[bounded_i] = expr` is the only IndexSet on `arr`
            // we accept, and only under a strict `i < arr.length`
            // guard. With `i <= arr.length`, `i == length` can extend
            // the array and invalidate a hoisted length.
            if let Expr::LocalGet(id) = object.as_ref() {
                if aliases.local_may_be(ctx, arr_id, *id) {
                    if has_strict_bound {
                        if let Expr::LocalGet(idx_id) = index.as_ref() {
                            if *idx_id == bounded_idx_id {
                                return walk(value);
                            }
                        }
                    }
                    return false;
                }
            }
            !aliases.store_may_reach(ctx, arr_id, object)
                && walk(object)
                && walk(index)
                && walk(value)
        }
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } => {
            let target_is_arr = matches!(target.as_ref(), Expr::LocalGet(id) if aliases.local_may_be(ctx, arr_id, *id));
            let receiver_is_arr = matches!(receiver.as_ref(), Expr::LocalGet(id) if aliases.local_may_be(ctx, arr_id, *id));
            if target_is_arr || receiver_is_arr {
                if target_is_arr && receiver_is_arr && has_strict_bound {
                    if let Expr::LocalGet(idx_id) = key.as_ref() {
                        if *idx_id == bounded_idx_id {
                            return walk(value);
                        }
                    }
                }
                return false;
            }
            !aliases.store_may_reach(ctx, arr_id, target)
                && !aliases.store_may_reach(ctx, arr_id, receiver)
                && walk(target)
                && walk(key)
                && walk(value)
                && walk(receiver)
        }
        // Reassigning the bounded index would invalidate the bound.
        // Reassigning the array variable would also invalidate (we'd
        // be tracking the wrong array).
        Expr::LocalSet(id, value) => *id != arr_id && *id != bounded_idx_id && walk(value),
        // Mutating either the array binding or the bounded index invalidates
        // the loop-local inbounds proof. The normal `for` update expression is
        // outside the body and is checked separately before facts are emitted.
        Expr::Update { id, .. } => *id != arr_id && *id != bounded_idx_id,
        // Calls are dynamic boundaries until an effect summary proves the
        // callee cannot mutate or expose the guarded array. Accepting
        // `mutate([arr])`, `mutate({ arr })`, or a closure captured from an
        // outer scope would make the cached length and bounded-index facts
        // unsound.
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                // Only a PROVEN reader runs no program code (see above).
                if (is_buffer_numeric_read_method(property) || property == "equals")
                    && is_static_buffer_receiver(ctx, object)
                    && crate::builtin_proto::native_member_proven(ctx, callee)
                {
                    return walk(object) && args.iter().all(&walk);
                }
            }
            false
        }
        // The Error-family construction nodes allocate an error object and
        // store their own message; none of them can reach an unrelated local
        // array, so they preserve `arr.length`. Together with the `Stmt::Throw`
        // admission above this is what keeps `if (bad) throw new Error(…)` —
        // the #9151 shape — on the packed fast path.
        //
        // Identity is not in question at this layer: HIR emits these nodes only
        // for the INTRINSIC constructor (`lower_new` gates them on
        // `!shadowed_by_user_binding`). A user `class Error { … }`, or any other
        // shadowing binding, lowers to `Expr::New`/`NewDynamic` instead and is
        // still rejected by the fallback below — checking the NAME here would be
        // a wrong-answer bug rather than a missed optimisation. The message and
        // options operands are arbitrary expressions and are still walked.
        Expr::ErrorNew(message) => message.as_ref().is_none_or(|m| walk(m)),
        Expr::TypeErrorNew(message)
        | Expr::RangeErrorNew(message)
        | Expr::ReferenceErrorNew(message)
        | Expr::SyntaxErrorNew(message) => walk(message),
        Expr::ErrorNewWithCause { message, cause } => walk(message) && walk(cause),
        Expr::ErrorNewWithOptions {
            message, options, ..
        } => walk(message) && walk(options),
        Expr::NativeMethodCall { .. } | Expr::CallSpread { .. } => false,
        Expr::Closure { .. } => false,
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => walk(left) && walk(right),
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::Delete(operand)
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand)
        | Expr::ObjectCoerce(operand)
        | Expr::BooleanCoerce(operand)
        | Expr::NumberCoerce(operand) => walk(operand),
        // Await can resume after user code/microtasks have run, so it cannot
        // preserve cached array length or bounded-index facts without a future
        // effect summary for the awaited value.
        Expr::Await(_, _) => false,
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => walk(condition) && walk(then_expr) && walk(else_expr),
        Expr::PropertyGet { object, .. } => walk(object),
        // A property write can be `arr.length = ...`, can hit a setter, or can
        // otherwise run dynamic object semantics. Keep length hoisting behind a
        // future effect summary instead of assuming writes preserve the guarded
        // array length.
        Expr::PropertySet { .. } => false,
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            walk(object) && walk(index)
        }
        // Buffer / Uint8Array reads + writes preserve the underlying array
        // length — Buffer.alloc allocates a fixed-capacity blob, and the
        // GEP-based fast path (`Expr::Uint8ArrayGet`/`Set`,
        // `Expr::BufferIndexGet`/`Set`) doesn't extend it. Without these
        // arms the default `_ => false` arm rejects bodies that touch
        // a Buffer, blocking the `i < dst.length` peephole on
        // `for (let i = 0; i < dst.length; i++) dst[i]` patterns —
        // image_convolution's FNV-1a checksum loop is the canonical
        // example, ~24M iterations through `fcmp olt double` instead of
        // `icmp slt i32`.
        Expr::Uint8ArrayGet { array, index } => walk(array) && walk(index),
        Expr::Uint8ArraySet {
            array,
            index,
            value,
        } => walk(array) && walk(index) && walk(value),
        Expr::BufferIndexGet { buffer, index } => walk(buffer) && walk(index),
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
        } => walk(buffer) && walk(index) && walk(value),
        // Pure arithmetic intrinsics — `Math.imul(a, b)` lowers to
        // `Expr::MathImul`, `Math.abs/sqrt/pow/floor/ceil/round` etc. all
        // bottom out as numeric ops with no side effects on the bounded
        // array. image_conv's FNV-1a body uses Math.imul and was rejecting
        // the peephole until this arm landed.
        Expr::MathImul(a, b) | Expr::MathPow(a, b) => walk(a) && walk(b),
        Expr::MathMin(elems) | Expr::MathMax(elems) => elems.iter().all(&walk),
        Expr::MathAbs(a)
        | Expr::MathSqrt(a)
        | Expr::MathFloor(a)
        | Expr::MathCeil(a)
        | Expr::MathRound(a)
        | Expr::MathTrunc(a)
        | Expr::MathSign(a)
        | Expr::MathF16round(a) => walk(a),
        Expr::Array(elements, _) => elements.iter().all(|expr| {
            !expr_may_resolve_to_guarded_array_alias(ctx, arr_id, expr, &aliases.ids) && walk(expr)
        }),
        Expr::ArraySpread(elements) => elements.iter().all(|el| match el {
            ArrayElement::Expr(e) => {
                !expr_may_resolve_to_guarded_array_alias(ctx, arr_id, e, &aliases.ids) && walk(e)
            }
            ArrayElement::Spread(e) => walk(e),
            ArrayElement::Hole => true,
        }),
        Expr::Object(fields) => fields.iter().all(|(_, v)| {
            !expr_may_resolve_to_guarded_array_alias(ctx, arr_id, v, &aliases.ids) && walk(v)
        }),
        Expr::LocalGet(_)
        | Expr::GlobalGet(_)
        | Expr::FuncRef(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::String(_)
        | Expr::WtfString(_) => true,
        // Default: conservative reject for HIR variants we haven't
        // analyzed. Better to lose the optimization than to silently
        // hoist past a body that mutates the array.
        _ => false,
    }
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
