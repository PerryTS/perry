//! R-U8-ARITH: integer element arithmetic stored into an integer typed array
//! is computed in `i32`, with no Number round trip.
//!
//! **The proof.** An element read whose site the facts prove (R-TA-SITE /
//! R-TA-KIND: every receiver value is an owner of one integer kind, never a
//! view, never `null` or `undefined`) and whose key is a Number on every
//! evaluation (`ta_element_read::key_is_number`) yields one of two things:
//! the element, an exact integer in the kind's range, or `undefined` (the key
//! is no index in bounds: negative, fractional, past the live length, or the
//! owner was detached and has length 0). A Number key never reaches a
//! property of the prototype chain (it is a canonical numeric string), so no
//! other value can come out.
//!
//! **The lane.** A tree over such reads and integer literals, with `+` and
//! `-` (each node's range is tracked and must stay inside int32, so the
//! Number result is exact and equals the `i32` result) and the bitwise
//! operators `& | ^ << >> >>>` with a literal shift count (ToInt32 of an
//! exact int32 is itself, ToInt32(NaN) is 0), is lowered as a pair
//! `(v: i32, nan: i1)`: `nan` is true exactly when the Number value is NaN
//! (an `undefined` read reached a `+` or `-`), and otherwise `v` is the
//! value. No other value is possible: no fraction, no infinity, no -0.
//!
//! **The consumer.** A store into an element of a proven integer kind that
//! wraps (every integer kind but Uint8Clamped): ToInt8/ToUint8/ToInt16/
//! ToUint16/ToInt32/ToUint32 of the Number are the low bits of its ToInt32,
//! and ToInt32 of the value is `nan ? 0 : v`. So the stored element is a
//! `select` and a `trunc`; the f64 conversions, the exponent test of the
//! Number lane and its `fptosi` are gone. The store's cold `[[Set]]` exit
//! and the assignment's own value take the Number `nan ? NaN : sitofp v`.
//! A value that is a bare read (no operator converted it) is no Number when
//! the read missed: the exit (an ordinary property under a key that is a
//! string or a symbol at run time) and the assignment's value take
//! `nan ? undefined : sitofp v` ([`to_value`]); the stored element is the
//! same, ToNumber(undefined) being NaN.
//!
//! Not a guarded copy: every arm the lane emits is the arm the read emits
//! anyway (its bounds test and one cold `[[Get]]` exit); the lane only
//! changes the representation of what the arms carry.
//!
//! `PERRY_U8_ARITH=0` lowers nothing here (A/B arm).
use super::FnCtx;
use crate::types::{DOUBLE, I1, I32};
use anyhow::Result;
use perry_hir::{BinaryOp, Expr};

pub(crate) fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_U8_ARITH").ok().as_deref(),
        Some("0") | Some("off") | Some("false")
    )
}

const I32_MIN: i64 = i32::MIN as i64;
const I32_MAX: i64 = i32::MAX as i64;

/// The closed range of a lane node's value (when it is not NaN).
type Range = (i64, i64);

fn in_i32((lo, hi): Range) -> Option<Range> {
    (lo >= I32_MIN && hi <= I32_MAX).then_some((lo, hi))
}

/// An element read of the lane: `(object, index, element_offset)`.
fn read_parts(e: &Expr) -> Option<(&Expr, &Expr, u32)> {
    match e {
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        } => Some((object, index, *element_offset)),
        Expr::Uint8ArrayGet {
            array,
            index,
            element_offset,
            ..
        } => Some((array, index, *element_offset)),
        Expr::BufferIndexGet {
            buffer,
            index,
            element_offset,
            ..
        } => Some((buffer, index, *element_offset)),
        _ => None,
    }
}

/// An integer literal in int32 range (never -0).
fn literal(e: &Expr) -> Option<i64> {
    match e {
        Expr::Integer(i) if (I32_MIN..=I32_MAX).contains(i) => Some(*i),
        Expr::Number(f)
            if f.fract() == 0.0
                && *f >= I32_MIN as f64
                && *f <= I32_MAX as f64
                && !(*f == 0.0 && f.is_sign_negative()) =>
        {
            Some(*f as i64)
        }
        _ => None,
    }
}

/// A literal shift count (`x >> k` shifts by `k & 31`).
fn shift_count(e: &Expr) -> Option<u32> {
    literal(e).map(|k| (k as u32) & 31)
}

/// The value range of a lane node, or `None` when `e` is no lane node.
fn range(ctx: &FnCtx<'_>, e: &Expr) -> Option<Range> {
    if let Some(i) = literal(e) {
        return Some((i, i));
    }
    if let Some((object, index, offset)) = read_parts(e) {
        let kind = super::typed_element::proven_int_read_kind(ctx, object, index, offset)?;
        return Some(super::typed_element::int_kind_range(kind));
    }
    let Expr::Binary {
        op, left, right, ..
    } = e
    else {
        return None;
    };
    let full = (I32_MIN, I32_MAX);
    match op {
        BinaryOp::Add | BinaryOp::Sub => {
            let (a, b) = (range(ctx, left)?, range(ctx, right)?);
            let r = if *op == BinaryOp::Add {
                (a.0 + b.0, a.1 + b.1)
            } else {
                (a.0 - b.1, a.1 - b.0)
            };
            in_i32(r)
        }
        BinaryOp::BitAnd => {
            let (a, b) = (range(ctx, left)?, range(ctx, right)?);
            // ToInt32(NaN) is 0, inside every range below.
            if b.0 >= 0 {
                Some((0, b.1))
            } else if a.0 >= 0 {
                Some((0, a.1))
            } else {
                Some(full)
            }
        }
        BinaryOp::BitOr | BinaryOp::BitXor => {
            range(ctx, left)?;
            range(ctx, right)?;
            Some(full)
        }
        BinaryOp::Shl => {
            range(ctx, left)?;
            shift_count(right)?;
            Some(full)
        }
        BinaryOp::Shr => {
            let a = range(ctx, left)?;
            let k = shift_count(right)?;
            // NaN gives 0: widen to include it.
            Some(((a.0.min(0)) >> k, (a.1.max(0)) >> k))
        }
        BinaryOp::UShr => {
            let a = range(ctx, left)?;
            let k = shift_count(right)?;
            // Only a non-negative operand: the Number result is then the
            // int32 shift, inside int32.
            (a.0 >= 0).then(|| (0, a.1 >> k))
        }
        _ => None,
    }
}

fn has_read(e: &Expr) -> bool {
    if read_parts(e).is_some() {
        return true;
    }
    match e {
        Expr::Binary { left, right, .. } => has_read(left) || has_read(right),
        _ => false,
    }
}

/// Is `value`, stored into an element of integer kind `kind`, lowered by the
/// lane? (Pure.)
pub(crate) fn store_applies(ctx: &FnCtx<'_>, kind: u8, value: &Expr) -> bool {
    enabled()
        && super::typed_element::wrapping_int_kind(kind)
        && has_read(value)
        && range(ctx, value).is_some()
}

/// Lower a lane node (`range(e)` is `Some`): `(v, nan)`.
pub(crate) fn lower(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<(String, String)> {
    if let Some(i) = literal(e) {
        return Ok((i.to_string(), "false".to_owned()));
    }
    if let Some((object, index, offset)) = read_parts(e) {
        return super::typed_element::try_lower_read_lane(ctx, object, index, offset)?
            .ok_or_else(|| anyhow::anyhow!("R-U8-ARITH: lane read declined after range()"));
    }
    let Expr::Binary {
        op, left, right, ..
    } = e
    else {
        anyhow::bail!("R-U8-ARITH: not a lane node");
    };
    let (lv, ln) = lower(ctx, left)?;
    let (rv, rn) = lower(ctx, right)?;
    let blk = ctx.block();
    // ToInt32 of an operand of a bitwise operator: 0 for NaN.
    let int32 = |blk: &mut crate::block::LlBlock, v: &str, nan: &str| -> String {
        if nan == "false" {
            v.to_owned()
        } else {
            blk.select(I1, nan, I32, "0", v)
        }
    };
    let nan_or = |blk: &mut crate::block::LlBlock, a: &str, b: &str| -> String {
        match (a, b) {
            ("false", x) | (x, "false") => x.to_owned(),
            _ => blk.or(I1, a, b),
        }
    };
    Ok(match op {
        BinaryOp::Add => (blk.add(I32, &lv, &rv), nan_or(blk, &ln, &rn)),
        BinaryOp::Sub => (blk.sub(I32, &lv, &rv), nan_or(blk, &ln, &rn)),
        _ => {
            let a = int32(blk, &lv, &ln);
            let b = int32(blk, &rv, &rn);
            let v = match op {
                BinaryOp::BitAnd => blk.and(I32, &a, &b),
                BinaryOp::BitOr => blk.or(I32, &a, &b),
                BinaryOp::BitXor => blk.xor(I32, &a, &b),
                BinaryOp::Shl => blk.shl(I32, &a, &(shift_count(right).unwrap_or(0)).to_string()),
                BinaryOp::Shr => blk.ashr(I32, &a, &(shift_count(right).unwrap_or(0)).to_string()),
                BinaryOp::UShr => blk.lshr(I32, &a, &(shift_count(right).unwrap_or(0)).to_string()),
                _ => anyhow::bail!("R-U8-ARITH: operator {op:?} is no lane node"),
            };
            (v, "false".to_owned())
        }
    })
}

/// ToInt32 of a lane value: `nan ? 0 : v`.
pub(crate) fn to_int32(blk: &mut crate::block::LlBlock, v: &str, nan: &str) -> String {
    if nan == "false" {
        v.to_owned()
    } else {
        blk.select(I1, nan, I32, "0", v)
    }
}

/// `value` is a bare element read: its lane's `nan` says the read gave
/// `undefined`, which no operator made a Number.
pub(crate) fn is_read(value: &Expr) -> bool {
    read_parts(value).is_some()
}

/// The JS value of a lane value: the Number `nan ? NaN : v`, or for a bare
/// read (`read`, [`is_read`]) `nan ? undefined : v`.
pub(crate) fn to_value(blk: &mut crate::block::LlBlock, v: &str, nan: &str, read: bool) -> String {
    let num = blk.sitofp(I32, v, DOUBLE);
    if nan == "false" {
        return num;
    }
    let miss = if read {
        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    } else {
        "0x7FF8000000000000".to_owned()
    };
    blk.select(I1, nan, DOUBLE, &miss, &num)
}
