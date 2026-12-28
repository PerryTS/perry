//! An int32 sum over array elements that keeps the running value an integer.

use anyhow::Result;
use perry_hir::{BinaryOp, Expr};

use super::{lower_expr_native_i32, region_i32_chain_magnitude_bits};
use crate::expr::facts_number::{self, Operand};
use crate::expr::{FnCtx, lower_expr, typed_element};
use crate::types::{DOUBLE, I32, I64};

/// ToInt32 of `k + a[i]`, `a[i] + k` or `k - a[i]`, where `k` is an integer
/// local and `a[i]` an element proven a Number, or a Number or `undefined`.
///
/// An element equal to an int32 `x` (-0 is 0 here: `k + -0` is `k`) makes the
/// sum an integer below 2^53, exact as a double, and ToInt32 of it is the
/// wrapping sum of the operands' low 32 bits (7.1.6). That keeps the running
/// value in an integer register: the double sum would convert it there and
/// back in the chain from one iteration to the next. Any other element takes
/// the double sum, `undefined` too: its word is a NaN, equal to nothing.
pub(super) fn try_lower_int32_element_sum(
    ctx: &mut FnCtx<'_>,
    sum: &Expr,
) -> Result<Option<String>> {
    let Expr::Binary {
        op: op @ (BinaryOp::Add | BinaryOp::Sub),
        left,
        right,
        ..
    } = sum
    else {
        return Ok(None);
    };
    let element = |ctx: &FnCtx<'_>, e: &Expr| {
        if !matches!(e, Expr::IndexGet { .. } | Expr::RegionOut { .. })
            || region_i32_chain_magnitude_bits(ctx, e).is_some()
        {
            return None;
        }
        facts_number::operand(ctx, e)
            .filter(|kind| matches!(kind, Operand::Number | Operand::NumOrUndef))
    };
    let local = |ctx: &FnCtx<'_>, e: &Expr| {
        matches!(e, Expr::LocalGet(_))
            && region_i32_chain_magnitude_bits(ctx, e).is_some_and(|bits| bits < 52)
    };
    let (element_first, kind) = if local(ctx, left) {
        (false, element(ctx, right))
    } else if *op == BinaryOp::Add && local(ctx, right) {
        (true, element(ctx, left))
    } else {
        return Ok(None);
    };
    let Some(kind) = kind else {
        return Ok(None);
    };
    // Each operand is read once, in source order: both arms use these values.
    let (k_expr, a_expr) = if element_first {
        (right, left)
    } else {
        (left, right)
    };
    let early = if element_first {
        Some(lower_expr(ctx, a_expr)?)
    } else {
        None
    };
    let k = lower_expr_native_i32(ctx, k_expr)?.value;
    let k_number = lower_expr(ctx, k_expr)?;
    let d = match early {
        Some(d) => d,
        None => lower_expr(ctx, a_expr)?,
    };
    let wide = typed_element::emit_integral_index(ctx, &d);
    let x = ctx.block().trunc(I64, &wide, I32);
    let back = ctx.block().sitofp(I32, &x, DOUBLE);
    let same = ctx.block().fcmp("oeq", &d, &back);
    let int32 = ctx.new_block("intsum.int32");
    let other = ctx.new_cold_block("intsum.double");
    let done = ctx.new_block("intsum.done");
    let (int32_l, other_l, done_l) = (
        ctx.block_label(int32),
        ctx.block_label(other),
        ctx.block_label(done),
    );
    ctx.block().cond_br(&same, &int32_l, &other_l);

    ctx.current_block = int32;
    let exact = match op {
        BinaryOp::Add => ctx.block().add(I32, &k, &x),
        _ => ctx.block().sub(I32, &k, &x),
    };
    ctx.block().br(&done_l);

    ctx.current_block = other;
    // Without the barrier LLVM computes this arm for every element and selects:
    // the running value would then wait for the double sum all the same.
    ctx.block().asm_sideeffect_barrier();
    let number = facts_number::arith_to_number(ctx, a_expr, kind, &d)?;
    let total = match op {
        BinaryOp::Add => ctx.block().fadd(&k_number, &number),
        _ => ctx.block().fsub(&k_number, &number),
    };
    let wrapped = ctx.toint32_wrap(&total);
    let other_end = ctx.block().label.clone();
    ctx.block().br(&done_l);

    ctx.current_block = done;
    Ok(Some(
        ctx.block()
            .phi(I32, &[(&exact, &int32_l), (&wrapped, &other_end)]),
    ))
}
