//! R-OOB-NAN (owner 12-15): a typed-array element read consumed by `+` or by
//! `< <= > >=` is read in number form.
//!
//! An integer-kind read yields a Number or, out of bounds, `undefined`. Both
//! consumers apply ToNumber to it whenever the other operand is a Number or
//! another such read, and ToNumber(`undefined`) is NaN: so the out-of-bounds
//! arm yields NaN and the consumer is one `fadd` / ordered `fcmp`, with no tag
//! test, no string branch and no helper on any hot arm. The read's cold arms
//! (another kind's cell, a lying receiver, a key that is no array index) keep
//! the complete `[[Get]]`; when that gives anything but a Number or
//! `undefined` the consumer runs its own generic helper on the raw values
//! ([`ta_element_read::NumberRead`]), so `+` still concatenates a string and
//! `<` still compares two strings. Every program gets the result it got
//! before. Every other consumer (`===`, `typeof`, a string concat with a
//! literal, a call argument, an array element, a store) is untouched and
//! still sees `undefined`.
//!
//! `- * / %` already read their operands in number context
//! ([`arith_operand`] adds the byte reads the HIR spells
//! `Uint8ArrayGet` / `BufferIndexGet` without a numeric-result proof).

use super::ta_element_read::{self, Want};
use super::FnCtx;
use crate::types::{DOUBLE, I1, I64};
use anyhow::{anyhow, Result};
use perry_hir::{BinaryOp, Expr};

/// The receiver and key of an element read.
fn element_read(e: &Expr) -> Option<(&Expr, &Expr)> {
    match e {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            Some((object, index))
        }
        Expr::Uint8ArrayGet { array, index } => Some((array, index)),
        Expr::BufferIndexGet { buffer, index } => Some((buffer, index)),
        _ => None,
    }
}

/// An operand of an R-OOB-NAN consumer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// An element read lowered in [`Want::NumberRead`] form.
    Read,
    /// A value that is a canonical Number on every path (never a NaN box).
    Number,
}

fn side(ctx: &FnCtx<'_>, e: &Expr) -> Option<Side> {
    if element_read(e).is_some_and(|(object, index)| ta_element_read::applies(ctx, object, index)) {
        return Some(Side::Read);
    }
    (crate::type_analysis::is_numeric_expr(ctx, e)
        && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(ctx, e)
        && crate::type_analysis::expr_produces_canonical_raw_f64(ctx, e))
    .then_some(Side::Number)
}

/// Both operands qualify and at least one is an element read.
fn sides(ctx: &FnCtx<'_>, left: &Expr, right: &Expr) -> Option<[Side; 2]> {
    let (l, r) = (side(ctx, left)?, side(ctx, right)?);
    (l == Side::Read || r == Side::Read).then_some([l, r])
}

/// Lower one operand: its JS value (rooted by the caller's group) and its
/// `(number, exotic)` pair.
fn lower_side(ctx: &mut FnCtx<'_>, e: &Expr, side: Side) -> Result<(String, (String, String))> {
    match side {
        Side::Read => {
            let (object, index) = element_read(e).expect("Side::Read is an element read");
            let read = ta_element_read::try_lower_want(ctx, object, index, Want::NumberRead)?
                .ok_or_else(|| anyhow!("R-OOB-NAN: element read declined after applies()"))?;
            Ok((read.raw, (read.num, read.exotic)))
        }
        Side::Number => {
            let v = super::lower_expr(ctx, e)?;
            Ok((v.clone(), (v, "false".to_owned())))
        }
    }
}

/// Lower both operands, then `fast` over the two numbers unless either read
/// was exotic, in which case `generic` over the two JS values.
fn lower_split(
    ctx: &mut FnCtx<'_>,
    left: &Expr,
    right: &Expr,
    sides: [Side; 2],
    ty: crate::types::LlvmType,
    fast: impl FnOnce(&mut FnCtx<'_>, &str, &str) -> String,
    generic: impl FnOnce(&mut FnCtx<'_>, &str, &str) -> String,
) -> Result<String> {
    let mut next = 0;
    crate::rooting::with_operands_rooted_lowered(
        ctx,
        &[left, right],
        |ctx, e| {
            let side = sides[next];
            next += 1;
            lower_side(ctx, e, side)
        },
        |ctx, raws, pairs| {
            let ((ln, lx), (rn, rx)) = (&pairs[0], &pairs[1]);
            let exotic = match (lx.as_str(), rx.as_str()) {
                ("false", "false") => return Ok(fast(ctx, ln, rn)),
                ("false", x) | (x, "false") => x.to_owned(),
                (a, b) => ctx.block().or(I1, a, b),
            };
            let generic_b = ctx.new_block("oobnan.generic");
            let fast_b = ctx.new_block("oobnan.fast");
            let done_b = ctx.new_block("oobnan.done");
            let (generic_l, fast_l, done_l) = (
                ctx.block_label(generic_b),
                ctx.block_label(fast_b),
                ctx.block_label(done_b),
            );
            ctx.block().cond_br(&exotic, &generic_l, &fast_l);
            ctx.current_block = fast_b;
            let fast_v = fast(ctx, ln, rn);
            let fast_end = ctx.block().label.clone();
            ctx.block().br(&done_l);
            ctx.current_block = generic_b;
            let generic_v = generic(ctx, &raws[0], &raws[1]);
            let generic_end = ctx.block().label.clone();
            ctx.block().br(&done_l);
            ctx.current_block = done_b;
            Ok(ctx
                .block()
                .phi(ty, &[(&fast_v, &fast_end), (&generic_v, &generic_end)]))
        },
    )
}

/// `a + b` over element reads and Numbers: one `fadd`.
pub(crate) fn try_lower_add(ctx: &mut FnCtx<'_>, left: &Expr, right: &Expr) -> Result<Option<String>> {
    let Some(sides) = sides(ctx, left, right) else {
        return Ok(None);
    };
    lower_split(
        ctx,
        left,
        right,
        sides,
        DOUBLE,
        |ctx, l, r| ctx.block().fadd(l, r),
        |ctx, l, r| {
            ctx.block().call(
                DOUBLE,
                "js_dynamic_string_or_number_add",
                &[(DOUBLE, l), (DOUBLE, r)],
            )
        },
    )
    .map(Some)
}

/// `a < b` (`pred` / `helper` name the operator) over element reads and
/// Numbers: one ordered `fcmp`, an `i1`.
pub(crate) fn try_lower_relational(
    ctx: &mut FnCtx<'_>,
    pred: &str,
    helper: &str,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    let Some(sides) = sides(ctx, left, right) else {
        return Ok(None);
    };
    lower_split(
        ctx,
        left,
        right,
        sides,
        I1,
        |ctx, l, r| ctx.block().fcmp(pred, l, r),
        |ctx, l, r| {
            let result = ctx.block().call(DOUBLE, helper, &[(DOUBLE, l), (DOUBLE, r)]);
            let bits = ctx.block().bitcast_double_to_i64(&result);
            ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64)
        },
    )
    .map(Some)
}

/// An arithmetic operand of `- * / %` (a ToNumber consumer that needs
/// nothing else): a byte read without a numeric-result proof is the guarded
/// inline read in number context, NaN out of bounds, the coercion on its cold
/// arms only; anything else (and every `+` operand) goes to `otherwise`.
pub(crate) fn arith_operand(
    ctx: &mut FnCtx<'_>,
    op: BinaryOp,
    e: &Expr,
    otherwise: fn(&mut FnCtx<'_>, &Expr) -> Result<(String, bool)>,
) -> Result<(String, bool)> {
    if let (
        false,
        Expr::Uint8ArrayGet { array: object, index }
        | Expr::BufferIndexGet {
            buffer: object,
            index,
        },
    ) = (matches!(op, BinaryOp::Add), e)
    {
        if ta_element_read::applies(ctx, object, index) {
            if let Some(v) = ta_element_read::try_lower(ctx, object, index, true)? {
                return Ok((v, true));
            }
        }
    }
    otherwise(ctx, e)
}
