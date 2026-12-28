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

use super::FnCtx;
use super::ta_element_read::{self, Want};
use crate::types::{DOUBLE, I1, I64};
use anyhow::{Result, anyhow};
use perry_hir::{BinaryOp, Expr, LogicalOp};

/// The receiver and key of an element read.
fn element_read(e: &Expr) -> Option<(&Expr, &Expr)> {
    match e {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            Some((object, index))
        }
        Expr::Uint8ArrayGet { array, index, .. } => Some((array, index)),
        Expr::BufferIndexGet { buffer, index, .. } => Some((buffer, index)),
        _ => None,
    }
}

/// `Sequence([check(id), inner])`: a read of a module binding that may run
/// in its temporal dead zone (`perry_hir::tdz_check`). The check runs first
/// and throws there; otherwise the value is `inner`'s.
fn tdz_guarded(e: &Expr) -> Option<(&Expr, &Expr)> {
    let Expr::Sequence(parts) = e else {
        return None;
    };
    let [check @ Expr::Call { callee, args, .. }, inner] = parts.as_slice() else {
        return None;
    };
    (matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == perry_hir::tdz_check::TDZ_CHECK)
        && matches!(args.first(), Some(Expr::LocalGet(_))))
    .then_some((check, inner))
}

/// An element read, seen through the TDZ checks around it or around its
/// receiver binding: the checks (in evaluation order), the receiver and the
/// key. Lowering runs the checks before the read, which is the order the
/// unwrapped tree evaluates in: the receiver's check precedes the key.
fn read_parts(e: &Expr) -> Option<([Option<&Expr>; 2], &Expr, &Expr)> {
    let (outer, e) = match tdz_guarded(e) {
        Some((check, inner)) => (Some(check), inner),
        None => (None, e),
    };
    let (object, index) = element_read(e)?;
    match tdz_guarded(object) {
        Some((check, binding @ Expr::LocalGet(_))) => Some(([outer, Some(check)], binding, index)),
        _ => Some(([outer, None], object, index)),
    }
}

fn is_read(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    read_parts(e).is_some_and(|(_, object, index)| {
        ta_element_read::applies(ctx, object, index, read_offset(e))
    })
}

/// The element-fact site of the read `e` (under its dead-zone check).
fn read_offset(e: &Expr) -> u32 {
    let inner = tdz_guarded(e).map_or(e, |(_, inner)| inner);
    ta_element_read::element_offset_of(inner)
}

/// The element read `e` (any receiver, any HIR spelling) may yield
/// `undefined`: no proof puts its index below the receiver's length.
///
/// A typed-array kind, a num-array fact or an element type says what an
/// element IS, not that there is one: past the end (or at a hole) the read is
/// `undefined`. Its box is a NaN, and an IEEE operation carries a NaN
/// operand's payload through, so a consumer that takes a proven Number's JS
/// value as its f64 must convert such a read first (ToNumber(`undefined`) is
/// NaN): `1000 + ta[99]` printed `undefined`. A proven in-bounds read (a loop
/// region's guard, a masked window, `i < a.length`, a static range below the
/// allocation, a flat-const table, a present at-rest slot) answers `false`
/// and stays one load. `a || b` / `a && b` / `a ?? b` pass one operand's
/// value through.
pub(crate) fn element_read_may_be_undefined(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. } => {
            !ta_element_read::byte_read_is_in_bounds(ctx, e)
        }
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            !(crate::stmt::stable_packed_loop::has_numeric_index_fact(ctx, e)
                || super::rest_elems::number_read(ctx, e)
                || super::flat_const_index_get_target(ctx, object).is_some()
                || element_index_in_bounds(ctx, object, index))
        }
        Expr::Logical { left, right, .. } => {
            element_read_may_be_undefined(ctx, left) || element_read_may_be_undefined(ctx, right)
        }
        _ => false,
    }
}

/// `object[index]` holds an element: the guard of a masked window found no
/// hole in it, or the index is in bounds of a typed array, which has no holes.
/// An index below the length of an array is no such proof, because the array
/// may have a hole there.
pub(crate) fn element_is_present(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    let Expr::LocalGet(id) = object else {
        return false;
    };
    super::masked_window_fact_for_index(ctx, *id, index).is_some()
        || (ctx.receiver_descriptors.buffer_view(id).is_some()
            && element_index_in_bounds(ctx, object, index))
}

/// The local receiver `object`'s length bounds `index` (see
/// [`element_read_may_be_undefined`]).
fn element_index_in_bounds(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    let Expr::LocalGet(id) = object else {
        return false;
    };
    if super::masked_window_fact_for_index(ctx, *id, index).is_some() {
        return true;
    }
    if matches!(index, Expr::LocalGet(i) if ctx.receiver_descriptors.has_bounded_index(*id, *i)) {
        return true;
    }
    if ctx.native_facts.num_array_local(*id).is_some_and(|fact| {
        super::ptr_numarray_access::num_array_index_statically_in_bounds(ctx, fact, index)
    }) {
        return true;
    }
    !ctx.disable_buffer_fast_path
        && ctx.receiver_descriptors.buffer_view(id).is_some()
        && super::bounds_for_buffer_access_width(ctx, *id, index, 1).allows_inbounds()
}

/// ToNumber of `value`, the JS value of the operand `e` whose every value is
/// a Number or (an [`element_read_may_be_undefined`] read) `undefined`: one
/// compare and one select, no call. Any other operand is its own f64.
pub(crate) fn number_or_undefined_f64(ctx: &mut FnCtx<'_>, e: &Expr, value: String) -> String {
    if !element_read_may_be_undefined(ctx, e) {
        return value;
    }
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(&value);
    let is_undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    blk.select(I1, &is_undef, DOUBLE, "0x7FF8000000000000", &value)
}

/// An operand of an R-OOB-NAN consumer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// An element read lowered in [`Want::NumberRead`] form.
    Read,
    /// A value that is a canonical Number on every path (never a NaN box).
    Number,
    /// `read || b` with `b` a Number that evaluating early cannot observe
    /// (a literal or a local): `read` when truthy, else `b`.
    OrRead,
}

/// A Number operand whose evaluation has no effect: a literal, or a local
/// that is a canonical Number.
fn pure_number(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    matches!(e, Expr::Number(_) | Expr::Integer(_) | Expr::LocalGet(_))
        && side(ctx, e) == Some(Side::Number)
}

fn side(ctx: &FnCtx<'_>, e: &Expr) -> Option<Side> {
    if is_read(ctx, e) {
        return Some(Side::Read);
    }
    if let Expr::Logical {
        op: LogicalOp::Or,
        left,
        right,
        ..
    } = e
    {
        if is_read(ctx, left) && pure_number(ctx, right) {
            return Some(Side::OrRead);
        }
    }
    (crate::type_analysis::is_numeric_expr(ctx, e)
        && !crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(ctx, e)
        && crate::type_analysis::expr_produces_canonical_raw_f64(ctx, e))
    .then_some(Side::Number)
}

/// Both operands qualify and at least one is an element read.
fn sides(ctx: &FnCtx<'_>, left: &Expr, right: &Expr) -> Option<[Side; 2]> {
    let (l, r) = (side(ctx, left)?, side(ctx, right)?);
    (l != Side::Number || r != Side::Number).then_some([l, r])
}

/// Lower one operand: its JS value (rooted by the caller's group) and its
/// `(number, exotic)` pair.
fn lower_side(ctx: &mut FnCtx<'_>, e: &Expr, side: Side) -> Result<(String, (String, String))> {
    match side {
        Side::Read => {
            let (checks, object, index) = read_parts(e).expect("Side::Read is an element read");
            for check in checks.into_iter().flatten() {
                super::lower_expr(ctx, check)?;
            }
            let read = ta_element_read::try_lower_want(
                ctx,
                object,
                index,
                read_offset(e),
                Want::NumberRead,
            )?
            .ok_or_else(|| anyhow!("R-OOB-NAN: element read declined after applies()"))?;
            Ok((read.raw, (read.num, read.exotic)))
        }
        Side::Number => {
            let v = super::lower_expr(ctx, e)?;
            Ok((v.clone(), (v, "false".to_owned())))
        }
        Side::OrRead => {
            let Expr::Logical { left, right, .. } = e else {
                unreachable!("Side::OrRead is a Logical");
            };
            let (raw, (num, exotic)) = lower_side(ctx, left, Side::Read)?;
            let b = super::lower_expr(ctx, right)?;
            // A Number is truthy unless 0 or NaN (`undefined` read as NaN).
            let truthy_num = ctx.block().fcmp("one", &num, "0.0");
            let truthy = if exotic == "false" {
                truthy_num
            } else {
                let hot_end = ctx.block().label.clone();
                let cold_b = ctx.new_cold_block("oobnan.or.cold");
                let join_b = ctx.new_block("oobnan.or.join");
                let (cold_l, join_l) = (ctx.block_label(cold_b), ctx.block_label(join_b));
                ctx.block().cond_br(&exotic, &cold_l, &join_l);
                ctx.current_block = cold_b;
                let t = ctx
                    .block()
                    .call(crate::types::I32, "js_is_truthy", &[(DOUBLE, &raw)]);
                let truthy_raw = ctx.block().icmp_ne(crate::types::I32, &t, "0");
                let cold_end = ctx.block().label.clone();
                ctx.block().br(&join_l);
                ctx.current_block = join_b;
                ctx.block()
                    .phi(I1, &[(&truthy_num, &hot_end), (&truthy_raw, &cold_end)])
            };
            let num = ctx.block().select(I1, &truthy, DOUBLE, &num, &b);
            let raw = ctx.block().select(I1, &truthy, DOUBLE, &raw, &b);
            let exotic = if exotic == "false" {
                exotic
            } else {
                ctx.block().and(I1, &exotic, &truthy)
            };
            Ok((raw, (num, exotic)))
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
            let generic_b = ctx.new_cold_block("oobnan.generic");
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
pub(crate) fn try_lower_add(
    ctx: &mut FnCtx<'_>,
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

/// `a - b`, `a * b`, `a / b` over element reads and Numbers: ToNumber
/// consumers like `+` of two Numbers, so the same split. The hot arms are
/// one `fsub` / `fmul` / `fdiv` with no tag test; a cold arm's exotic value
/// (a string, an object, a BigInt) takes `helper` on the raw values, which
/// runs the complete ToNumeric (a BigInt mix still throws).
pub(crate) fn try_lower_arith(
    ctx: &mut FnCtx<'_>,
    op: BinaryOp,
    helper: &'static str,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    if !matches!(op, BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div) {
        return Ok(None);
    }
    let Some(sides) = sides(ctx, left, right) else {
        return Ok(None);
    };
    lower_split(
        ctx,
        left,
        right,
        sides,
        DOUBLE,
        move |ctx, l, r| {
            crate::verify_facts::zero_sign::absorb_ops(ctx, left, right, l, r);
            match op {
                BinaryOp::Sub => ctx.block().fsub(l, r),
                BinaryOp::Mul => ctx.block().fmul(l, r),
                _ => ctx.block().fdiv(l, r),
            }
        },
        move |ctx, l, r| {
            ctx.block()
                .call(DOUBLE, helper, &[(DOUBLE, l), (DOUBLE, r)])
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
            let result = ctx
                .block()
                .call(DOUBLE, helper, &[(DOUBLE, l), (DOUBLE, r)]);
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
        Expr::Uint8ArrayGet {
            array: object,
            index,
            ..
        }
        | Expr::BufferIndexGet {
            buffer: object,
            index,
            ..
        },
    ) = (matches!(op, BinaryOp::Add), e)
    {
        let offset = ta_element_read::element_offset_of(e);
        if ta_element_read::applies(ctx, object, index, offset) {
            if let Some(v) = ta_element_read::try_lower(ctx, object, index, offset, true)? {
                return Ok((v, true));
            }
        }
    }
    otherwise(ctx, e)
}
