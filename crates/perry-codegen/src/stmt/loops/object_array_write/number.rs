//! The number expressions an object-array write loop stores, and their lowering.

use super::*;
use crate::types::{I32, I64};

#[derive(Clone)]
pub(super) enum ObjectArrayWriteNumber {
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

pub(super) const MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES: usize = 64;

/// #6812 (w12): integer-valuedness for INDEX expressions — counters are
/// integers, integer constants stay integers, and Add/Sub/Mul/Mod preserve
/// integrality over them, so a proven tree can drive a table lookup through
/// `fptosi` without truncation changing semantics.
pub(super) fn object_array_write_number_integer_valued(root: &ObjectArrayWriteNumber) -> bool {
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
pub(super) fn object_array_write_number_node_count(root: &ObjectArrayWriteNumber) -> usize {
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

pub(super) fn match_object_array_write_number(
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
pub(super) fn object_array_write_number_finite_range(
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

/// #6812 (w12): integer-domain emission for INDEX expressions — every node
/// is integer-proven (`object_array_write_number_integer_valued`), so the
/// counters' native i32 registers drive i64 add/sub/mul/srem directly: no
/// float round-trip and, critically, no `frem` (which lowers to an fmod
/// LIBRARY CALL on AArch64 — ~10ns per element). `srem` equals JS `%` on
/// the proven domain (nonnegative dividend, positive divisor).
pub(super) fn emit_object_array_write_index_i64(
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

pub(super) fn emit_object_array_write_number(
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
