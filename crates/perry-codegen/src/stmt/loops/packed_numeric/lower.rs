//! Lowering a matched packed numeric loop to its guarded raw clone and slow path.

use super::*;
use crate::expr::record_value::FactsRecord;
use crate::expr::{
    PackedF64LoopFact, PackedNumericLoopKind, TypedFeedbackContract, TypedFeedbackKind,
    array_kind_fact, emit_typed_feedback_register_site, raw_f64_layout_fact,
};
use crate::native_value::{BoundsState, BufferAccessMode, LoweredValue, MaterializationReason};
use crate::stmt::stable_packed_accumulator::ProvenReads;
use crate::types::{DOUBLE, I1, I32, I64};

pub(in crate::stmt::loops) fn lower_packed_f64_versioned_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    lower_packed_f64_versioned_for_with_protocol(ctx, init, condition, update, body, None)
}

pub(in crate::stmt::loops) fn lower_packed_f64_versioned_for_with_protocol(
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
    // A record's counter without an integer slot gets one for the fast copy,
    // which writes the counter back to its own stack slot at the end. A module
    // variable, a captured one and a boxed one have no such slot.
    if protocol.is_some()
        && !ctx.i32_counter_slots.contains_key(&matched.counter_id)
        && (!ctx.locals.contains_key(&matched.counter_id)
            || ctx.closure_captures.contains_key(&matched.counter_id)
            || ctx.boxed_vars.contains(&matched.counter_id))
    {
        return Ok(false);
    }

    // Before the guard: a copy that gives up in the middle of the loop, and a
    // refused guard, both reach the slow preheader, which reads this slot.
    let narrowed = crate::expr::int64_local::narrow(ctx, matched.counter_id);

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
        ProvenReads {
            // This tier publishes `window_validated: false`, so
            // `packed_f64_loop_fact_for_index` declines a non-zero offset and the
            // read takes the generic path — which can produce `undefined`. #9259
            // is the work that would make an offset read inline here.
            offset_reads_inlined: false,
            // No masked windows either: this tier's guard proves the receiver and
            // the length bound, not a hole-free window.
            masked_reads_validated: false,
            // And no affine reads: this tier's facts publish affine_indices:false.
            affine_reads: false,
            // Its fact holds no holes and no validated window, so `a[outer]`
            // takes the bounds-tested foreign-counter load.
            foreign_reads_tested: true,
        },
    );
    clone_body::assert_tested_as_judged(
        &acc_scope.accumulators,
        matched.counter_id,
        &matched.numbers,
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
    let copy = clone_body::begin_copy(ctx);
    clone_body::lower_checked_copy(ctx, |ctx| {
        lower_for_after_init_with_i32_bound(
            ctx,
            init,
            condition,
            update,
            body,
            &format!("for.{loop_label}_fast"),
            Some((matched.counter_id, hoisted_len_i32)),
        )
    })?;
    clone_body::enter_only_if_leaf(ctx, copy, "numeric", matched.counter_id, &slow_pre_label);
    ctx.poll_stride_counter_slot = saved_stride;
    // The bounded private record counter uses the same canonical i32 view
    // as a counted loop. Close reads that view while inside the native copy;
    // synchronize its full-range Number storage once on the normal exit.
    if record_shadow && !ctx.block().is_terminated() {
        let slot = ctx.i32_counter_slots[&matched.counter_id].clone();
        let counter = ctx.block().load(I32, &slot);
        let value = ctx.block().sitofp(I32, &counter, DOUBLE);
        let destination = ctx.locals[&matched.counter_id].clone();
        crate::expr::int_or_miss::store_number(ctx, matched.counter_id, &value, &destination);
    }
    if !ctx.block().is_terminated()
        && let Some((_, original_condition, _, _)) = protocol
        && let perry_hir::Expr::Compare { right, .. } = original_condition
        && let perry_hir::Expr::NativeMethodCall { args, .. } = right.as_ref()
        && let perry_hir::Expr::LocalSet(state, _) = &args[4]
    {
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
    ctx.receiver_descriptors
        .dematerialize_scope(packed_scope_id);
    acc_scope.finish(ctx);
    crate::expr::int64_local::widen(ctx, matched.counter_id, narrowed.as_ref());
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    if record_shadow {
        ctx.local_slot_reps.remove(&matched.counter_id);
        ctx.i32_counter_slots.remove(&matched.counter_id);
    }
    ctx.current_block = slow_pre_idx;
    crate::expr::int64_local::widen(ctx, matched.counter_id, narrowed.as_ref());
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

pub(in crate::stmt::loops) fn record_packed_f64_loop_guard_artifacts(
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
        FactsRecord {
            bounds_state: Some(BoundsState::Guarded {
                guard_id: guard_id.to_string(),
            }),
            alias_state: None,
            access_mode: Some(BufferAccessMode::CheckedNative),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: vec![
                array_kind_fact(
                    Some(arr_id),
                    "consumed",
                    array_kind.array_kind_label(),
                    None,
                ),
                raw_f64_layout_fact(Some(arr_id), "consumed", guard_id, None),
            ],
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("loop_versioning={}", array_kind.loop_label()),
                "index_range=nonnegative_i32".to_string(),
                "length_range=guarded_i32".to_string(),
                "storage_layout=raw_f64_numeric_slots".to_string(),
            ],
        },
    );

    let fallback_arr = LoweredValue::js_value(arr_box.to_string());
    ctx.record_lowered_value_with_access_mode_and_facts(
        array_kind.guard_expr_kind(),
        Some(arr_id),
        array_kind.fallback_consumer(),
        &fallback_arr,
        FactsRecord {
            bounds_state: Some(BoundsState::Unknown),
            alias_state: None,
            access_mode: Some(BufferAccessMode::DynamicFallback),
            materialization_reason: Some(MaterializationReason::RuntimeApi),
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: Vec::new(),
            extra_rejected_facts: vec![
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
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![format!(
                "loop_versioning={}_fallback",
                array_kind.loop_label()
            )],
        },
    );
}
