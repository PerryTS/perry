//! BigInt values that fit 64 bits, computed in `i64` registers.
//!
//! The proof is `collectors::bigint64_locals` ([`fit`], [`wraps`]); this
//! module lowers what it proves. A wrapping chain is one LLVM instruction per
//! operator over the operands' low 64 bits; `BigInt.asUintN(64, x)` and
//! `BigInt.asIntN(64, x)` are the register itself, narrower widths a mask or
//! a shift pair. A BigInt object is allocated only where a value leaves the
//! chain as a JavaScript value (`NativeRep::SmallBigInt`, materialized by
//! `native_value`): a store, an argument, a print. A compare of two fitting
//! values is an `icmp` and `Number(x)` an integer conversion, both picked by
//! the carrier the intervals share.
//!
//! Locals the collector admits live in an `i64` slot (`int64_local`), read
//! with the carrier's extension at a JavaScript use.

use anyhow::Result;
use perry_hir::{BinaryOp, CompareOp, Expr, UnaryOp};

use super::FnCtx;
use crate::collectors::bigint64_locals::{self as proof, Env, Fit};
use crate::native_value::LoweredValue;
use crate::types::{DOUBLE, I1, I128, I64};

/// The lowering's view of the proof environment.
struct Ctx<'a, 'b>(&'a FnCtx<'b>);

impl Env for Ctx<'_, '_> {
    fn local(&self, id: u32) -> Option<Fit> {
        super::int64_local::bigint_fit(self.0, id)
    }
    fn int_local(&self, id: u32) -> Option<(i64, i64)> {
        if self.0.native_facts.integer_locals().contains(&id) {
            return Some((i32::MIN.into(), i32::MAX.into()));
        }
        if self.0.wpfacts_off {
            return None;
        }
        proof::program_int_range(&self.0.wpfacts, id)
    }
    fn elements(&self, object: &Expr) -> Option<Fit> {
        let Expr::LocalGet(id) = object else {
            return None;
        };
        if self.0.reassigned_locals.contains(id) || self.0.disable_buffer_fast_path {
            return None;
        }
        match self.0.stable_local_type_proof(id)? {
            perry_hir::types::Type::Named(n) if n == "BigInt64Array" => Some(Fit::I64),
            perry_hir::types::Type::Named(n) if n == "BigUint64Array" => Some(Fit::U64),
            _ => None,
        }
    }
    fn opaque(&self, e: &Expr) -> Option<Fit> {
        let Expr::Call { callee, .. } = e else {
            return None;
        };
        let Expr::PropertyGet { property, .. } = callee.as_ref() else {
            return None;
        };
        let f = match property.as_str() {
            "getBigInt64" => Fit::I64,
            "getBigUint64" => Fit::U64,
            _ => return None,
        };
        crate::builtin_proto::native_member_proven(self.0, callee).then_some(f)
    }
}

pub(crate) fn fit(ctx: &FnCtx<'_>, e: &Expr) -> Option<Fit> {
    proof::fit(&Ctx(ctx), e)
}

pub(crate) fn wraps(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    proof::wraps(&Ctx(ctx), e)
}

/// An operand of a throwing consumer: its bits, and for an element read
/// the flag that it gave a BigInt.
fn lower_operand(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<(String, Option<String>)> {
    if let Some((f, object, index)) = proof::element(&Ctx(ctx), e) {
        let (bits, ok) =
            super::typed_element::bigint::lower_bits(ctx, object, index, f.unsigned())?;
        return Ok((bits, Some(ok)));
    }
    Ok((lower_bits(ctx, e)?, None))
}

/// The consumer of element reads throws, after evaluating all its operands,
/// unless each gave a BigInt: `throw` emits the throw.
fn require_bigints(
    ctx: &mut FnCtx<'_>,
    oks: &[Option<String>],
    throw: impl FnOnce(&mut FnCtx<'_>),
) {
    let mut all: Option<String> = None;
    for ok in oks.iter().flatten() {
        all = Some(match all {
            Some(a) => ctx.block().and(I1, &a, ok),
            None => ok.clone(),
        });
    }
    let Some(all) = all else {
        return;
    };
    let fail = ctx.new_cold_block("bigint64.not_bigint");
    let next = ctx.new_block("bigint64.operands");
    let fail_l = ctx.block_label(fail);
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(&all, &next_l, &fail_l);
    ctx.current_block = fail;
    throw(ctx);
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// `undefined` met a BigInt in an operator: its TypeError, from the
/// runtime's own operator.
fn throw_mix(ctx: &mut FnCtx<'_>) {
    let zero = LoweredValue::small_bigint("0");
    let zero = crate::native_value::materialize_js_value(
        ctx,
        zero,
        crate::native_value::MaterializationReason::RuntimeApi,
    );
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    ctx.block().call(
        DOUBLE,
        "js_dynamic_bitxor",
        &[(DOUBLE, &undefined), (DOUBLE, &zero)],
    );
}

/// `BigInt.asUintN(n, undefined)`: ToBigInt's TypeError.
fn throw_to_bigint(ctx: &mut FnCtx<'_>) {
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    ctx.block().call(
        DOUBLE,
        "js_bigint_as_uint_n_call",
        &[
            (DOUBLE, &crate::nanbox::double_literal(64.0)),
            (DOUBLE, &undefined),
        ],
    );
}

/// The low 64 bits of `e`, which [`wraps`]. Operands are evaluated left to
/// right, as the generic lowering does.
pub(crate) fn lower_bits(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    if Ctx(ctx).opaque(e).is_some() {
        let value = super::lower_expr(ctx, e)?;
        return Ok(unbox_low_bits(ctx, &value));
    }
    if let Some((signed, bits, value)) = proof::as_n(e) {
        let (v, ok) = lower_operand(ctx, value)?;
        require_bigints(ctx, &[ok], throw_to_bigint);
        let blk = ctx.block();
        return Ok(match (signed, bits) {
            (_, 0) => "0".to_string(),
            (_, 64) => v,
            (false, n) => blk.and(I64, &v, &((1u64 << n) - 1).to_string()),
            (true, n) => {
                let k = (64 - n).to_string();
                let up = blk.shl(I64, &v, &k);
                blk.ashr(I64, &up, &k)
            }
        });
    }
    match e {
        Expr::Unary { op, operand } => {
            let v = lower_bits(ctx, operand)?;
            let blk = ctx.block();
            Ok(match op {
                UnaryOp::Neg => blk.sub(I64, "0", &v),
                UnaryOp::BitNot => blk.xor(I64, &v, "-1"),
                _ => anyhow::bail!("bigint64: operator {op:?}"),
            })
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
                let c = proof::shift_count(right)
                    .ok_or_else(|| anyhow::anyhow!("bigint64: shift count"))?;
                let unsigned = *op == BinaryOp::Shr
                    && proof::element(&Ctx(ctx), left)
                        .map(|(f, ..)| f)
                        .or_else(|| fit(ctx, left))
                        .is_some_and(Fit::unsigned);
                let (v, ok) = lower_operand(ctx, left)?;
                require_bigints(ctx, &[ok], throw_mix);
                let blk = ctx.block();
                return Ok(match op {
                    BinaryOp::Shl => blk.shl(I64, &v, &c.to_string()),
                    // Past the width an unsigned value is 0 and a signed one
                    // its sign; LLVM's shifts by 64 or more are poison.
                    _ if unsigned && c >= 64 => "0".to_string(),
                    _ if unsigned => blk.lshr(I64, &v, &c.to_string()),
                    _ => blk.ashr(I64, &v, &c.min(63).to_string()),
                });
            }
            let (l, lok) = lower_operand(ctx, left)?;
            let (r, rok) = lower_operand(ctx, right)?;
            require_bigints(ctx, &[lok, rok], throw_mix);
            let blk = ctx.block();
            Ok(match op {
                BinaryOp::Add => blk.add(I64, &l, &r),
                BinaryOp::Sub => blk.sub(I64, &l, &r),
                BinaryOp::Mul => blk.mul(I64, &l, &r),
                BinaryOp::BitAnd => blk.and(I64, &l, &r),
                BinaryOp::BitOr => blk.or(I64, &l, &r),
                BinaryOp::BitXor => blk.xor(I64, &l, &r),
                _ => anyhow::bail!("bigint64: operator {op:?}"),
            })
        }
        _ => lower_leaf(ctx, e),
    }
}

/// The 64 bits of an operand-free value ([`proof::leaf`]'s cases).
fn lower_leaf(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    match e {
        Expr::BigInt(raw) => {
            let v = proof::literal(raw).ok_or_else(|| anyhow::anyhow!("bigint64: literal"))?;
            Ok((v as i64).to_string())
        }
        Expr::LocalGet(id) => super::int64_local::load_bigint_bits(ctx, *id)
            .ok_or_else(|| anyhow::anyhow!("bigint64: local {id} has no slot")),
        Expr::BigIntCoerce(arg) => {
            // An integral Number below 2^53 in magnitude: exact.
            let d = super::lower_expr(ctx, arg)?;
            Ok(ctx.block().fptosi(DOUBLE, &d, I64))
        }
        _ => anyhow::bail!("bigint64: no wrapping form"),
    }
}

/// `bits` of a value in `f` as the `SmallBigInt` carrier.
pub(crate) fn small_bigint(ctx: &mut FnCtx<'_>, bits: &str, f: Fit) -> LoweredValue {
    let blk = ctx.block();
    let wide = if f.unsigned() {
        blk.zext(I64, bits, I128)
    } else {
        blk.sext(I64, bits, I128)
    };
    LoweredValue::small_bigint(wide)
}

/// The value of a fitting expression that a JavaScript use needs. A bare
/// literal keeps its own lowering.
pub(crate) fn try_lower_value(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<LoweredValue>> {
    let worth = match e {
        Expr::LocalGet(id) => super::int64_local::bigint_fit(ctx, *id).is_some(),
        Expr::Binary { .. } | Expr::Unary { .. } | Expr::BigIntCoerce(_) => true,
        Expr::NativeMethodCall { .. } => proof::as_n(e).is_some(),
        _ => false,
    };
    if !worth {
        return Ok(None);
    }
    let Some(f) = fit(ctx, e) else {
        return Ok(None);
    };
    let bits = lower_bits(ctx, e)?;
    Ok(Some(small_bigint(ctx, &bits, f)))
}

/// `left op right` over two fitting values of one carrier: the `i1`.
pub(crate) fn try_lower_compare(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    let (Some(a), Some(b)) = (fit(ctx, left), fit(ctx, right)) else {
        return Ok(None);
    };
    let unsigned = if a.unsigned() && b.unsigned() {
        true
    } else if a.signed() && b.signed() {
        false
    } else {
        return Ok(None);
    };
    let l = lower_bits(ctx, left)?;
    let r = lower_bits(ctx, right)?;
    let blk = ctx.block();
    Ok(Some(match (op, unsigned) {
        (CompareOp::Eq | CompareOp::LooseEq, _) => blk.icmp_eq(I64, &l, &r),
        (CompareOp::Ne | CompareOp::LooseNe, _) => blk.icmp_ne(I64, &l, &r),
        (CompareOp::Lt, true) => blk.icmp_ult(I64, &l, &r),
        (CompareOp::Le, true) => blk.icmp_ule(I64, &l, &r),
        (CompareOp::Gt, true) => blk.icmp_ugt(I64, &l, &r),
        (CompareOp::Ge, true) => blk.icmp_uge(I64, &l, &r),
        (CompareOp::Lt, false) => blk.icmp_slt(I64, &l, &r),
        (CompareOp::Le, false) => blk.icmp_sle(I64, &l, &r),
        (CompareOp::Gt, false) => blk.icmp_sgt(I64, &l, &r),
        (CompareOp::Ge, false) => blk.icmp_sge(I64, &l, &r),
    }))
}

/// `Number(x)` of a fitting value: the nearest double, as `uitofp` /
/// `sitofp` round (ties to even).
pub(crate) fn try_lower_number(ctx: &mut FnCtx<'_>, operand: &Expr) -> Result<Option<String>> {
    let Some(f) = fit(ctx, operand) else {
        return Ok(None);
    };
    let bits = lower_bits(ctx, operand)?;
    let blk = ctx.block();
    Ok(Some(if f.unsigned() {
        blk.uitofp(I64, &bits, DOUBLE)
    } else {
        blk.sitofp(I64, &bits, DOUBLE)
    }))
}

/// The low 64 bits of `value`, a BigInt JavaScript value whose 64-bit
/// carrier the collector proved: its lowest limb (`BigIntHeader.limbs[0]`,
/// after the `limb_count` word).
pub(crate) fn unbox_low_bits(ctx: &mut FnCtx<'_>, value: &str) -> String {
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(value);
    let addr = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
    let ptr = blk.inttoptr(I64, &addr);
    let limb = blk.gep(crate::types::I8, &ptr, &[(I64, "8")]);
    blk.load(I64, &limb)
}

/// Tag-boxed `i1` as the JavaScript boolean.
pub(crate) fn boolean(ctx: &mut FnCtx<'_>, bit: &str) -> String {
    let blk = ctx.block();
    let tagged = blk.select(
        I1,
        bit,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    blk.bitcast_i64_to_double(&tagged)
}

#[cfg(test)]
#[path = "bigint64_tests.rs"]
mod tests;
