//! INTSUM1 R-EXACT-SUM: an Add/Sub chain (and a multiply by an integer
//! literal) whose leaves are *exactly* integers, by value, and whose
//! magnitude stays below 2^53, is computed in integers, never in doubles.
//!
//! Exact leaves (the JS value equals the machine integer):
//! - an integer literal with |n| <= 2^53 - 1;
//! - an exact int32 ([`super::temps::exact`]: a canonical signed-i32 local, a
//!   range-proven expression, a bitwise result `& | ^ << >>` with an operand
//!   that is not a BigInt, a selection of those);
//! - `x >>> k`: a uint32 (a BigInt operand throws), zero-extended;
//! - `a.length` of a receiver the facts prove an Array: a uint32.
//!
//! A bare `integer_locals` local is no leaf (#7232: its i32 is only the low
//! 32 bits of its value).
//!
//! With magnitude bits `b` (`combine_i32_chain_bits`: Add/Sub +1, Mul sums,
//! capped at 53) every intermediate JS value is an integer a double holds
//! exactly, so the JS result is the mathematical one, which `i64` (or `i32`
//! when `b <= 31`) computes without overflow. The leaves are lowered by
//! their own lowering, in order, so effects are unchanged.
//!
//! Consumers: a double context gets the exact double sum of the leaves, with
//! the i64 beside it ([`source_of`] gives the integer back to a key
//! normalizer or an i32 store; the unused form is dead code); typed-array
//! keys take the integer directly (`typed_element`); a compare of two exact
//! chains is one `icmp`.
//!
//! An integer has no -0. Where the facts claim an operation's result is never
//! -0 although an operand may be one, check mode tests the claim at the
//! integer operation (`verify_facts::zero_sign::absorb_int`).
//!
//! `PERRY_EXACT_SUM=0` restores the double lowering. Negative control
//! `PERRY_FACTS_SABOTAGE=isum`: the cap is one bit higher (54), so a chain
//! that passes 2^53 is wrongly taken as exact.

use anyhow::Result;
use perry_hir::{BinaryOp, CompareOp, Expr};

use super::{F64_EXACT_INTEGER_BITS, FnCtx, I32_CHAIN_LEAF_BITS, integer_magnitude_bits};
use crate::types::{DOUBLE, I32, I64, LlvmType};

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_EXACT_SUM").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

fn cap() -> u32 {
    static CAP: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        let sabotage = std::env::var("PERRY_FACTS_SABOTAGE")
            .is_ok_and(|v| v.split(',').any(|r| r.trim() == "isum"));
        F64_EXACT_INTEGER_BITS + u32::from(sabotage)
    })
}

/// `PERRY_ISUM_DUMP=1` (or `PERRY_FACTS_DUMP`): one `# isum` line per site
/// that switches; `PERRY_ISUM_DUMP=2` also prints the sum sites that do not,
/// with the first leaf that is not exact.
fn dump_level() -> u8 {
    static L: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *L.get_or_init(|| match std::env::var("PERRY_ISUM_DUMP").as_deref() {
        Ok("2") => 2,
        Ok(_) => 1,
        Err(_) if std::env::var_os("PERRY_FACTS_DUMP").is_some() => 1,
        Err(_) => 0,
    })
}

/// The width an exact chain is computed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Width {
    I32,
    I64,
}

impl Width {
    pub(crate) fn ty(self) -> LlvmType {
        match self {
            Width::I32 => I32,
            Width::I64 => I64,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaf {
    /// A literal.
    Lit(i64),
    /// An exact int32.
    I32,
    /// An exact uint32 (`>>>`, the `length` of a proven Array).
    U32,
    /// INT64D: a local held in an i64 slot (`int64_local`).
    I64(u32),
    /// R-U32-LANE: a `const` with an i64 slot beside its own
    /// (`exact_local`).
    Lane(u32),
    /// R-U32-LANE: a facts-proven DataView integer read; its lowering
    /// records the integer it loaded.
    Read,
    /// `Math.min` / `Math.max` of exact operands: a selection, so it makes
    /// no value its operands did not have.
    Sel,
}

/// `|v| < 2^bits` for every `v` in `[min, max]`.
fn range_bits(range: crate::expr::range_facts::IntRange) -> u32 {
    integer_magnitude_bits(range.min).max(integer_magnitude_bits(range.max))
}

fn leaf(ctx: &FnCtx<'_>, e: &Expr) -> Option<(Leaf, u32)> {
    match e {
        Expr::Integer(n) => {
            (n.unsigned_abs() < (1u64 << 53)).then(|| (Leaf::Lit(*n), integer_magnitude_bits(*n)))
        }
        Expr::Binary {
            op: BinaryOp::UShr, ..
        } => Some((Leaf::U32, I32_CHAIN_LEAF_BITS)),
        // The `length` of a receiver the facts give `Arr`: the length of an
        // Array is an integer in [0, 2^32 - 1] (ECMA-262 10.4.2). Check
        // mode keeps the generic read, which this proof does not cover.
        Expr::PropertyGet {
            object, property, ..
        } if property == "length"
            && !crate::verify_facts::enabled()
            && crate::expr::index_get::proven_array::receiver_rep(ctx, object).is_some() =>
        {
            Some((Leaf::U32, I32_CHAIN_LEAF_BITS))
        }
        // Before the int32 leaf: a loop fact may bound the local inside
        // int32 here, but its integer is the slot, not a conversion.
        Expr::LocalGet(id) if ctx.i64_local_slots.contains_key(id) => {
            let range = crate::expr::int64_local::range(ctx, *id)?;
            Some((Leaf::I64(*id), range_bits(range)))
        }
        Expr::LocalGet(id) if crate::expr::exact_local::bits(ctx, *id).is_some() => {
            Some((Leaf::Lane(*id), crate::expr::exact_local::bits(ctx, *id)?))
        }
        Expr::Call { .. }
            if crate::expr::exact_local::enabled()
                && crate::lower_call::dataview_intrinsic::int_read_bits(ctx, e).is_some() =>
        {
            Some((
                Leaf::Read,
                crate::lower_call::dataview_intrinsic::int_read_bits(ctx, e)?,
            ))
        }
        _ if super::temps::exact(ctx, e) => Some((
            Leaf::I32,
            // The chain's own bound where it has one (`x & 0xffff`: 16).
            super::region_i32_chain_bits(ctx, e)
                .map_or(I32_CHAIN_LEAF_BITS, |b| b.min(I32_CHAIN_LEAF_BITS)),
        )),
        Expr::MathMin(args) | Expr::MathMax(args)
            if !args.is_empty() && super::temps::enabled() =>
        {
            let mut out = 0;
            for a in args {
                out = out.max(bits(ctx, a)?);
            }
            Some((Leaf::Sel, out))
        }
        _ => None,
    }
}

fn is_sum_op(op: BinaryOp) -> bool {
    matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
}

/// `|v| < 2^bits` for an exact chain or leaf `e`.
fn bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    chain_bits(ctx, e).or_else(|| leaf(ctx, e).map(|(_, b)| b))
}

/// [`bits`] of an operation node. A multiply needs a positive integer
/// literal operand: `0 * -1` is -0, which no integer holds, and a positive
/// factor makes 0 only from +0.
fn chain_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    let Expr::Binary {
        op, left, right, ..
    } = e
    else {
        return None;
    };
    if !is_sum_op(*op) {
        return None;
    }
    if *op == BinaryOp::Mul
        && !matches!(left.as_ref(), Expr::Integer(n) if *n > 0)
        && !matches!(right.as_ref(), Expr::Integer(n) if *n > 0)
    {
        return None;
    }
    let l = bits(ctx, left)?;
    let r = bits(ctx, right)?;
    let b = if *op == BinaryOp::Mul {
        l + r
    } else {
        l.max(r) + 1
    };
    if b <= cap() {
        return Some(b);
    }
    // The operand widths alone pass 2^53: the operation's own interval,
    // where the range proofs have one, is the mathematical result's (every
    // operand is an exact integer), and inside 2^53 that is the JS value.
    let own = range_bits(crate::expr::range_facts::int_range_expr(ctx, e)?);
    (own <= F64_EXACT_INTEGER_BITS).then_some(own)
}

/// `e` (an exact chain or leaf) reads an i64-slot local.
fn has_wide(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Binary { .. } if chain_bits(ctx, e).is_some() => {
            perry_hir::walker::any_expr_child(e, |child| has_wide(ctx, child))
        }
        Expr::LocalGet(id) => {
            ctx.i64_local_slots.contains_key(id) || ctx.exact_lane_locals.contains_key(id)
        }
        Expr::MathMin(args) | Expr::MathMax(args)
            if matches!(leaf(ctx, e), Some((Leaf::Sel, _))) =>
        {
            args.iter().any(|a| has_wide(ctx, a))
        }
        Expr::Call { .. } => matches!(leaf(ctx, e), Some((Leaf::Read, _))),
        _ => false,
    }
}

/// The magnitude bits of `e` when it is an exact chain or an exact leaf.
pub(crate) fn int_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if !enabled() {
        return None;
    }
    bits(ctx, e)
}

/// [`int_bits`] where every leaf is an integer already ([`native_leaves`]).
pub(super) fn native_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    int_bits(ctx, e).filter(|_| native_leaves(ctx, e))
}

/// The magnitude bits of `e` when it is an exact chain with an operation
/// ([`sum_bits`]), or any exact form that reads an i64-slot local (a bare
/// one included: its integer is at hand).
pub(crate) fn wide_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    sum_bits(ctx, e).or_else(|| {
        if enabled() && has_wide(ctx, e) {
            bits(ctx, e)
        } else {
            None
        }
    })
}

/// The magnitude bits of `e` when it is an exact chain with at least one
/// operation (a bare leaf is its own consumer's business).
pub(crate) fn sum_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if !enabled() {
        return None;
    }
    match e {
        Expr::Binary { op, .. } if is_sum_op(*op) => chain_bits(ctx, e),
        _ => None,
    }
}

/// `e` (an exact chain or leaf) as an integer of `width`. The caller checked
/// [`bits`] fits `width`.
pub(crate) fn lower(ctx: &mut FnCtx<'_>, e: &Expr, width: Width) -> Result<String> {
    let ty = width.ty();
    if let Expr::Binary {
        op, left, right, ..
    } = e
    {
        if chain_bits(ctx, e).is_some() {
            let l = lower(ctx, left, width)?;
            let r = lower(ctx, right, width)?;
            crate::verify_facts::zero_sign::absorb_int(ctx, e, ty, &l, &r);
            let name = match op {
                BinaryOp::Add => "add",
                BinaryOp::Sub => "sub",
                _ => "mul",
            };
            let blk = ctx.block();
            let dst = blk.fresh_reg();
            blk.emit_raw(format!("{dst} = {name} nsw {ty} {l}, {r}"));
            return Ok(dst);
        }
    }
    let Some((kind, _)) = leaf(ctx, e) else {
        anyhow::bail!("exact_sum: not an exact leaf");
    };
    match kind {
        Leaf::Lit(n) => Ok(n.to_string()),
        Leaf::I32 => {
            let int = lower_i32_leaf(ctx, e)?;
            Ok(match width {
                Width::I32 => int,
                Width::I64 => ctx.block().sext(I32, &int, I64),
            })
        }
        Leaf::U32 => {
            // A uint32 is 32 bits wide, so its chain is i64.
            if let Some(bits) = super::lower_ushr_u32(ctx, e)? {
                return Ok(ctx.block().zext(I32, &bits, I64));
            }
            let d = crate::expr::lower_expr(ctx, e)?;
            Ok(ctx.block().fptosi(DOUBLE, &d, I64))
        }
        Leaf::I64(id) => {
            let Some(k) = crate::expr::int64_local::load(ctx, id) else {
                anyhow::bail!("exact_sum: i64 leaf without a slot");
            };
            Ok(match width {
                // The caller's bound fits i32, so the low half is the value.
                Width::I32 => ctx.block().trunc(I64, &k, I32),
                Width::I64 => k,
            })
        }
        Leaf::Lane(id) => {
            let Some(k) = crate::expr::exact_local::load(ctx, id) else {
                anyhow::bail!("exact_sum: lane leaf without a slot");
            };
            Ok(match width {
                Width::I32 => ctx.block().trunc(I64, &k, I32),
                Width::I64 => k,
            })
        }
        Leaf::Read => {
            let (k, _) = lower_read(ctx, e)?;
            Ok(match width {
                Width::I32 => ctx.block().trunc(I64, &k, I32),
                Width::I64 => k,
            })
        }
        Leaf::Sel => {
            let (Expr::MathMin(args) | Expr::MathMax(args)) = e else {
                anyhow::bail!("exact_sum: not a selection");
            };
            // `lower_expr` tests the operands of a selection it lowers; a
            // nested one is lowered here.
            crate::verify_facts::zero_sign::witness(ctx, e);
            let f = if matches!(e, Expr::MathMin(_)) {
                "smin"
            } else {
                "smax"
            };
            // Every argument is evaluated, in order.
            let mut vals = Vec::with_capacity(args.len());
            for a in args {
                vals.push(lower(ctx, a, width)?);
            }
            let mut acc = vals[0].clone();
            for v in &vals[1..] {
                let blk = ctx.block();
                let r = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{r} = call {ty} @llvm.{f}.{ty}({ty} {acc}, {ty} {v})"
                ));
                acc = r;
            }
            Ok(acc)
        }
    }
}

/// A [`Leaf::Read`] leaf, lowered once by its own lowering: its integer and
/// its Number. The integer is the one the read recorded; a read that took
/// the runtime entry alone recorded none, and its Number, an integer of at
/// most 32 bits, converts exactly.
fn lower_read(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<(String, String)> {
    let d = crate::expr::lower_expr(ctx, e)?;
    let k = match ctx.block().exact_double_source(&d) {
        Some(k) => k,
        None => ctx.block().fptosi(DOUBLE, &d, I64),
    };
    Ok((k, d))
}

/// A [`Leaf::I32`] leaf as its i32.
fn lower_i32_leaf(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    if super::can_lower_expr_as_i32_in_current_region(ctx, e) {
        return super::lower_expr_as_i32(ctx, e);
    }
    let d = crate::expr::lower_expr(ctx, e)?;
    let blk = ctx.block();
    Ok(match blk.widened_i32_source(&d) {
        Some(i) => i,
        // An exact int32 Number: `fptosi` is exact.
        None => blk.fptosi(DOUBLE, &d, I32),
    })
}

/// The leaves of the exact chain `e` that are not literals (each one a
/// conversion in the double form).
fn converted_leaves(ctx: &FnCtx<'_>, e: &Expr) -> u32 {
    match e {
        Expr::Binary { left, right, .. } if chain_bits(ctx, e).is_some() => {
            converted_leaves(ctx, left) + converted_leaves(ctx, right)
        }
        Expr::Integer(_) => 0,
        _ => 1,
    }
}

/// `e` (an exact chain or leaf) as its i64 and as its double, both from the
/// same leaves, each lowered once. The double is the sum in doubles over the
/// leaves' own doubles (`sitofp i32`), as the double lowering makes it: every
/// intermediate is an integer below 2^53, so each `fadd`/`fsub`/`fmul` is
/// exact and the double equals `sitofp` of the i64. A double consumer then
/// costs what it cost before (and shares a leaf's `sitofp` with the leaf's
/// other double uses); a consumer that takes the integer ([`source_of`]) uses
/// the i64. The form nobody uses is dead code.
fn lower_pair(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<(String, String)> {
    if let Expr::Binary {
        op, left, right, ..
    } = e
    {
        if chain_bits(ctx, e).is_some() {
            let (lk, ld) = lower_pair(ctx, left)?;
            let (rk, rd) = lower_pair(ctx, right)?;
            crate::verify_facts::zero_sign::absorb_int(ctx, e, I64, &lk, &rk);
            let name = match op {
                BinaryOp::Add => "add",
                BinaryOp::Sub => "sub",
                _ => "mul",
            };
            let blk = ctx.block();
            let k = blk.fresh_reg();
            blk.emit_raw(format!("{k} = {name} nsw i64 {lk}, {rk}"));
            let d = match op {
                BinaryOp::Add => blk.fadd(&ld, &rd),
                BinaryOp::Sub => blk.fsub(&ld, &rd),
                _ => blk.fmul(&ld, &rd),
            };
            return Ok((k, d));
        }
    }
    let Some((kind, _)) = leaf(ctx, e) else {
        anyhow::bail!("exact_sum: not an exact leaf");
    };
    match kind {
        Leaf::Lit(n) => Ok((n.to_string(), crate::nanbox::double_literal(n as f64))),
        Leaf::I32 => {
            let int = lower_i32_leaf(ctx, e)?;
            let blk = ctx.block();
            let k = blk.sext(I32, &int, I64);
            let d = blk.sitofp(I32, &int, DOUBLE);
            Ok((k, d))
        }
        Leaf::U32 => {
            let d = crate::expr::lower_expr(ctx, e)?;
            let k = ctx.block().fptosi(DOUBLE, &d, I64);
            Ok((k, d))
        }
        Leaf::Read => lower_read(ctx, e),
        Leaf::I64(_) | Leaf::Lane(_) | Leaf::Sel => {
            let k = lower(ctx, e, Width::I64)?;
            let d = ctx.block().sitofp(I64, &k, DOUBLE);
            Ok((k, d))
        }
    }
}

/// The exact chain `e` as an i64, when it is one ([`sum_bits`]), with a
/// `# isum` dump line for `consumer`.
pub(crate) fn try_lower_i64(
    ctx: &mut FnCtx<'_>,
    e: &Expr,
    consumer: &str,
) -> Result<Option<String>> {
    let Some(b) = wide_bits(ctx, e) else {
        miss(ctx, e, consumer);
        return Ok(None);
    };
    note(ctx, e, b, consumer, Width::I64);
    Ok(Some(lower(ctx, e, Width::I64)?))
}

/// `e`'s Number (as the double lowering makes it) is never -0, so the
/// integer (which has no -0) is its value. A range-proven leaf may be a -0
/// the interval tolerates; an i32-slot local reads as `sitofp` of its slot.
/// `a + b` is -0 only for -0 + -0, `a - b` only for -0 - (+0), `a * k`
/// (k > 0) only for -0 * k.
pub(crate) fn never_neg_zero(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Integer(_) => true,
        Expr::LocalGet(id) => {
            matches!(
                ctx.local_slot_reps.get(id),
                Some(crate::expr::SlotRep::I32 | crate::expr::SlotRep::I64)
            ) || (ctx.i32_counter_slots.contains_key(id)
                && !ctx.numeric_accumulator_f64_slots.contains_key(id)
                && ctx.receiver_descriptors.rooted_box_slot(*id).is_none())
        }
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr => true,
            BinaryOp::Add => never_neg_zero(ctx, left) || never_neg_zero(ctx, right),
            BinaryOp::Sub => never_neg_zero(ctx, left),
            BinaryOp::Mul if matches!(left.as_ref(), Expr::Integer(_)) => {
                never_neg_zero(ctx, right)
            }
            BinaryOp::Mul => never_neg_zero(ctx, left),
            _ => false,
        },
        // A selection of operands none of which is -0.
        Expr::MathMin(_) | Expr::MathMax(_) => {
            perry_hir::walker::all_expr_children(e, |child| never_neg_zero(ctx, child))
        }
        _ => false,
    }
}

/// Every leaf of `e` is an integer already (a literal, an i32-slot local,
/// a bitwise result the i32 chain lowers natively): the double context then
/// pays one `sitofp` for the sum and none per leaf. A leaf held as a double
/// would add an `fptosi` per leaf, more than the double sum it replaces.
fn native_leaves(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Binary { op, .. } if chain_bits(ctx, e).is_some() && is_sum_op(*op) => {
            perry_hir::walker::all_expr_children(e, |child| native_leaves(ctx, child))
        }
        Expr::Integer(_) => true,
        Expr::LocalGet(id) if ctx.exact_lane_locals.contains_key(id) => true,
        Expr::Call { .. } => matches!(leaf(ctx, e), Some((Leaf::Read, _))),
        Expr::LocalGet(_) => never_neg_zero(ctx, e),
        Expr::MathMin(args) | Expr::MathMax(args)
            if matches!(leaf(ctx, e), Some((Leaf::Sel, _))) =>
        {
            args.iter().all(|a| native_leaves(ctx, a))
        }
        Expr::Binary {
            op:
                BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl | BinaryOp::Shr,
            ..
        } => super::can_lower_expr_as_i32_in_current_region(ctx, e),
        // Its own lowering makes the i32 product and widens it: the `fptosi`
        // of that `sitofp` folds away.
        Expr::MathImul(..) => matches!(leaf(ctx, e), Some((Leaf::I32, _))),
        _ => false,
    }
}

/// Double context: an exact chain past int32 (bits 32..=53) that is never
/// -0, as its exact double ([`lower_pair`]). The double is recorded with its
/// i64 source ([`source_of`]).
pub(crate) fn try_lower_double(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<String>> {
    let Some(b) = sum_bits(ctx, e) else {
        if dump_level() >= 2 {
            miss(ctx, e, "dbl");
        }
        return Ok(None);
    };
    if !native_leaves(ctx, e) {
        if dump_level() >= 2 {
            eprintln!(
                "# isum-miss {} {} consumer=dbl leaf=double",
                ctx.func.name,
                render(e)
            );
        }
        return Ok(None);
    }
    if !never_neg_zero(ctx, e) {
        if dump_level() >= 1 {
            eprintln!(
                "# isum-miss {} {} consumer=dbl leaf=negzero",
                ctx.func.name,
                render(e)
            );
        }
        return Ok(None);
    }
    // A chain inside int32 is the i32 chain's, unless it reads an i64 slot:
    // its integer is then at hand, and a double sum of it would convert.
    if b <= 31 && !has_wide(ctx, e) {
        return Ok(None);
    }
    note(ctx, e, b, "dbl", Width::I64);
    // The double form converts each leaf that is not a literal; the integer
    // form converts once. With one such leaf the double form costs no more
    // conversions, needs no `sext`, and shares the leaf's conversion with its
    // other double uses (`len + 4 <= max` beside `len < max`); with two or
    // more the integer form converts fewer times.
    let (k, d) = if converted_leaves(ctx, e) >= 2 {
        let k = lower(ctx, e, Width::I64)?;
        let d = ctx.block().sitofp(I64, &k, DOUBLE);
        (k, d)
    } else {
        lower_pair(ctx, e)?
    };
    ctx.block().note_exact_double(&d, &k);
    Ok(Some(d))
}

/// The i64 an exact-chain double was made from ([`try_lower_double`]), when
/// `d` is that double. The i64 is defined beside `d`, so it dominates every
/// use of `d`. `LlBlock::fptosi` to i64 of `d` gives it too.
pub(crate) fn source_of(ctx: &mut FnCtx<'_>, d: &str) -> Option<String> {
    ctx.block().exact_double_source(d)
}

/// `left <op> right` as one `icmp` of two exact chains, at least one of them
/// past int32 (narrower ones are `temps::try_lower_compare`'s).
pub(crate) fn try_lower_compare(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<String>> {
    if !enabled() {
        return Ok(None);
    }
    let Expr::Compare {
        op, left, right, ..
    } = e
    else {
        return Ok(None);
    };
    let pred = match op {
        CompareOp::Lt => "slt",
        CompareOp::Le => "sle",
        CompareOp::Gt => "sgt",
        CompareOp::Ge => "sge",
        CompareOp::Eq => "eq",
        CompareOp::Ne => "ne",
        _ => return Ok(None),
    };
    let (Some(l), Some(r)) = (bits(ctx, left), bits(ctx, right)) else {
        return Ok(None);
    };
    if sum_bits(ctx, left).max(sum_bits(ctx, right)).unwrap_or(0) <= 31
        && !has_wide(ctx, left)
        && !has_wide(ctx, right)
    {
        return Ok(None);
    }
    note(ctx, e, l.max(r), "cmp", Width::I64);
    let a = lower(ctx, left, Width::I64)?;
    let b = lower(ctx, right, Width::I64)?;
    let blk = ctx.block();
    let dst = blk.fresh_reg();
    blk.emit_raw(format!("{dst} = icmp {pred} i64 {a}, {b}"));
    Ok(Some(dst))
}

fn render(e: &Expr) -> String {
    match e {
        Expr::Integer(n) => n.to_string(),
        Expr::LocalGet(id) => format!("l{id}"),
        Expr::Binary { .. } | Expr::Compare { .. } | Expr::IndexGet { .. } => {
            let mut parts = Vec::with_capacity(2);
            perry_hir::walker::walk_expr_children(e, &mut |child| parts.push(render(child)));
            if let Expr::Binary { op, .. } = e {
                format!("({} {op:?} {})", parts[0], parts[1])
            } else if let Expr::Compare { op, .. } = e {
                format!("({} {op:?} {})", parts[0], parts[1])
            } else {
                format!("{}[{}]", parts[0], parts[1])
            }
        }
        Expr::Call { .. } => "call".to_string(),
        _ => "?".to_string(),
    }
}

fn note(ctx: &FnCtx<'_>, e: &Expr, bits: u32, consumer: &str, width: Width) {
    if dump_level() >= 1 {
        eprintln!(
            "# isum {} {} bits={bits} consumer={consumer} width={width:?}",
            ctx.func.name,
            render(e)
        );
    }
}

/// A sum site that does not switch: the first leaf that is not exact.
fn miss(ctx: &FnCtx<'_>, e: &Expr, consumer: &str) {
    if dump_level() < 1 || !enabled() {
        return;
    }
    let Expr::Binary { op, .. } = e else {
        return;
    };
    if !matches!(op, BinaryOp::Add | BinaryOp::Sub) {
        return;
    }
    fn first_bad<'e>(ctx: &FnCtx<'_>, e: &'e Expr) -> Option<&'e Expr> {
        match e {
            Expr::Binary {
                op, left, right, ..
            } if is_sum_op(*op) => first_bad(ctx, left).or_else(|| first_bad(ctx, right)),
            _ if leaf(ctx, e).is_some() => None,
            _ => Some(e),
        }
    }
    let why = first_bad(ctx, e).map_or_else(|| "bits".to_string(), render);
    eprintln!(
        "# isum-miss {} {} consumer={consumer} leaf={why}",
        ctx.func.name,
        render(e)
    );
}
