//! Lowering of a counted loop whose i32 counter exits instead of overflowing.

use super::*;
use crate::types::{DOUBLE, I1, I32, I64};

/// The state of a loop whose counter is int32 only through the overflow-exit
/// rule (`collectors/exact_i32_range.rs::overflow_exit_counter`): `flag_slot`
/// is set when the exact value of the counter's init or step left i32, which
/// for this counter means the loop guard is false.
pub(in crate::stmt) struct OverflowExitLoop {
    pub(in crate::stmt) counter_id: u32,
    pub(in crate::stmt) flag_slot: String,
    /// `false` in the fast copy of a counter-versioned loop, whose entry
    /// check proved that no step can leave i32: the step is a plain
    /// `add nsw` and the flag is not re-tested.
    pub(in crate::stmt) checked: bool,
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
pub(in crate::stmt::loops) fn lower_overflow_exit_for(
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
                lexical: false,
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

/// The step operand of an overflow-exit update: `None` for `i++`, `s` for
/// `i = i + s` / `i = s + i`.
pub(in crate::stmt::loops) fn overflow_exit_step_operand(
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
        crate::expr::int_or_miss::store_number(ctx, counter_id, &as_double, &slot);
    }
}

pub(super) fn load_overflow_exit_counter(ctx: &mut FnCtx<'_>, counter_id: u32) -> String {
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
pub(in crate::stmt::loops) fn emit_overflow_exit_step(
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
