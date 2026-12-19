//! R-DEAD-NULLTEST: `x === null`, `x !== undefined`, `x == null` (either
//! order) where `x` is a proven Number is decided at compile time.
//!
//! A Number is never `null` or `undefined`, and it is loosely equal to
//! neither (IsLooselyEqual, ECMA-262 7.2.14: only `null` and `undefined` are
//! loosely equal to each other). So `===`/`==` is `false` and `!==`/`!=` is
//! `true`. The operand is still evaluated, once and in source order, for its
//! effects: in `while ((bit = readBit()) !== null)` the call and the store run
//! every iteration, and only the compare and its branch fold.
//!
//! The proof is the one the arithmetic paths already trust
//! ([`crate::expr::dispatch::math_operand_is_proven_number`]), extended to an
//! assignment: `(x = v)` yields `v`, the value written to `x`, so it is a
//! Number when `x` is a Number local (every value it is ever given is a
//! Number) or when `v` is a proven Number.

use anyhow::Result;
use perry_hir::{CompareOp, Expr};

use super::{lower_expr, FnCtx};

/// The decided compare's boxed Boolean, or `None` when the compare is not
/// one of these.
pub(super) fn try_lower(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    let nullish = |e: &Expr| matches!(e, Expr::Null | Expr::Undefined);
    let operand = match (nullish(left), nullish(right)) {
        (false, true) => left,
        (true, false) => right,
        _ => return Ok(None),
    };
    let equal = match op {
        CompareOp::Eq | CompareOp::LooseEq => false,
        CompareOp::Ne | CompareOp::LooseNe => true,
        _ => return Ok(None),
    };
    if !never_nullish(ctx, operand) {
        return Ok(None);
    }
    // The literal side has no effects; the operand keeps its own.
    let _ = lower_expr(ctx, operand)?;
    let tag = if equal {
        crate::nanbox::TAG_TRUE_I64
    } else {
        crate::nanbox::TAG_FALSE_I64
    };
    Ok(Some(ctx.block().bitcast_i64_to_double(tag)))
}

/// `e` evaluates to a Number (module docs).
fn never_nullish(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::LocalSet(id, value) => number_local(ctx, *id) || never_nullish(ctx, value),
        Expr::LocalGet(id) => number_local(ctx, *id),
        _ => crate::expr::dispatch::math_operand_is_proven_number(ctx, e),
    }
}

/// Local `id` holds only Numbers: an int32 counter slot, an i64 slot
/// (`int64_local`: the facts price the test of such a local as no compare,
/// wpfacts `int_webs`), or a local the numeric analysis proves
/// (`is_numeric_expr`).
fn number_local(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.i32_counter_slots.contains_key(&id)
        || crate::expr::int64_local::is_slot(ctx, id)
        || crate::expr::dispatch::math_operand_is_proven_number(ctx, &Expr::LocalGet(id))
}
