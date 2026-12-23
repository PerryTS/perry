//! The native form of a direct call to a clamp helper
//! (`collectors/clamp_detect.rs`):
//!
//! ```text
//! clamp3(v, lo, hi): if (v < lo) return lo; if (v > hi) return hi; return v;
//! clampU8(v):        if (v < 0) return 0; if (v > 255) return 255; return v | 0;
//! ```
//!
//! The call is replaced only where the arguments are proven:
//!
//! - exact integers by value ([`super::temps::exact`], [`super::exact`]): the
//!   body is two integer compares. An i32 chain that computes only the low 32
//!   bits of its value (`a + b` past 2^31, `x >>> 0`) is no exact int32: it is
//!   clamped in i64, or not here;
//! - for clampU8 also any proven Number: the body is then exactly the
//!   saturating conversion to a byte (`llvm.fptoui.sat.i8`): below 0 gives 0,
//!   above 255 gives 255, NaN gives 0, the rest truncates;
//! - for clampU8 also a read the facts prove a Number, Boolean, null or
//!   `undefined` (`facts_number::operand`). Each compare and `v | 0` of the
//!   body apply ToNumber to it, which runs no user code for these, so the
//!   result is the clamp of ToNumber(v).
//!
//! Every other argument takes the ordinary call, whose compiled body has the
//! source's own semantics: `valueOf` at each compare, string conversion, the
//! BigInt TypeError of `v | 0`.
//!
//! Check mode lowers a proven argument as its double and tests the claim.
//! Negative control `PERRY_FACTS_SABOTAGE=clamparg`: every argument counts as
//! an exact int32.

use anyhow::Result;
use perry_hir::{BinaryOp, Expr, UnaryOp};

use super::exact::{self, Width};
use super::{FnCtx, I32ChainEnv};
use crate::expr::{facts_canonical, facts_number};
use crate::types::{DOUBLE, I1, I32, I64, I8};

fn sabotaged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("clamparg"))
}

/// The operators whose result is an int32 Number once the chain admits them.
pub(super) fn is_int32_operator(e: &Expr) -> bool {
    match e {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::Binary { op, .. } => matches!(
            op,
            BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl | BinaryOp::Shr
        ),
        Expr::Unary {
            op: UnaryOp::BitNot,
            ..
        }
        | Expr::MathImul(..) => true,
        _ => false,
    }
}

/// The magnitude bound of an admitted helper call in the ctx-free chain
/// (`bits` is the chain's own rule). A clamp compares its arguments, so each
/// must be an exact int32, not only right in its low 32 bits.
pub(super) fn chain_bits(
    fid: u32,
    args: &[Expr],
    env: I32ChainEnv<'_>,
    bits: fn(&Expr, I32ChainEnv<'_>) -> Option<u32>,
) -> Option<u32> {
    let exact = |a: &Expr| bits(a, env).filter(|&b| b <= 31 || is_int32_operator(a));
    match args {
        [v, lo, hi] if env.clamp3_fns.contains(&fid) => {
            Some(exact(v)?.max(exact(lo)?).max(exact(hi)?))
        }
        [v] if env.clamp_u8_fns.contains(&fid) => exact(v).map(|_| 8),
        // `return x` or `return x | 0`: the argument's own bound.
        [x] if env.integer_returning_fns.contains(&fid) && env.i32_identity_fns.contains(&fid) => {
            bits(x, env)
        }
        _ => None,
    }
}

/// [`chain_bits`] with the proofs of the current region.
pub(super) fn region_bits(ctx: &FnCtx<'_>, fid: u32, args: &[Expr]) -> Option<u32> {
    match args {
        [_, _, _] if ctx.clamp3_functions.contains(&fid) => {
            let mut out = 0;
            for a in args {
                if int_width(ctx, a)? != Width::I32 {
                    return None;
                }
                out = out.max(
                    super::region_i32_chain_bits(ctx, a).unwrap_or(super::I32_CHAIN_LEAF_BITS),
                );
            }
            Some(out)
        }
        [v] if ctx.clamp_u8_functions.contains(&fid) => u8_form(ctx, v).map(|_| 8),
        [x] if ctx.i32_identity_functions.contains(&fid)
            && !super::ta_read_maybe_undefined(ctx, x) =>
        {
            super::region_i32_chain_bits(ctx, x)
        }
        _ => None,
    }
}

/// `e` lowers through the i32 chain and its value is that int32.
fn is_exact_int32(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    let Some(bits) = super::region_i32_chain_bits(ctx, e) else {
        return false;
    };
    if super::ta_read_maybe_undefined(ctx, e) {
        return false;
    }
    bits <= 31 || is_int32_operator(e) || super::temps::exact(ctx, e) || is_int32_element(ctx, e)
}

/// An element read proven in bounds of an int8..int32 view.
fn is_int32_element(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            super::ta_int_elem_load_is_i32_provable(ctx, object, index)
                || super::super::masked_window::masked_window_i32_load_is_provable(
                    ctx, object, index,
                )
        }
        _ => super::byte_read_is_bounds_proven(ctx, e),
    }
}

/// The width the exact integer `e` is computed in; `None` without a proof.
fn int_width(ctx: &FnCtx<'_>, e: &Expr) -> Option<Width> {
    if sabotaged() || is_exact_int32(ctx, e) {
        return Some(Width::I32);
    }
    exact::native_bits(ctx, e).map(|b| if b <= 31 { Width::I32 } else { Width::I64 })
}

#[derive(Clone, Copy)]
enum U8Form {
    Int(Width),
    Number,
    /// ToNumber of a fact-proven primitive.
    Facts(facts_number::Operand),
}

fn u8_form(ctx: &FnCtx<'_>, v: &Expr) -> Option<U8Form> {
    if let Some(width) = int_width(ctx, v) {
        return Some(U8Form::Int(width));
    }
    if crate::expr::dispatch::math_operand_is_proven_number(ctx, v) {
        return Some(U8Form::Number);
    }
    facts_number::operand(ctx, v).map(U8Form::Facts)
}

/// The exact integer `e` ([`int_width`]) at `width`.
fn lower_int(ctx: &mut FnCtx<'_>, e: &Expr, width: Width) -> Result<String> {
    if crate::verify_facts::enabled() || sabotaged() {
        let d = crate::expr::lower_expr(ctx, e)?;
        witness_int(ctx, &d, int_width(ctx, e) == Some(Width::I32));
        return Ok(ctx.block().fptosi(DOUBLE, &d, width.ty()));
    }
    if is_exact_int32(ctx, e) {
        let v = super::lower_expr_as_i32(ctx, e)?;
        return Ok(match width {
            Width::I32 => v,
            Width::I64 => ctx.block().sext(I32, &v, I64),
        });
    }
    exact::lower(ctx, e, width)
}

fn minmax(ctx: &mut FnCtx<'_>, name: &str, ty: &str, a: &str, b: &str) -> String {
    let blk = ctx.block();
    let r = blk.fresh_reg();
    blk.emit_raw(format!(
        "{r} = call {ty} @llvm.{name}.{ty}({ty} {a}, {ty} {b})"
    ));
    r
}

/// `clamp3(v, lo, hi)` over exact integers. `lo` wins where `lo > hi`, as in
/// the body; `smax`/`smin` say the same once `lo <= hi` is proven.
fn lower_clamp3(ctx: &mut FnCtx<'_>, args: &[Expr]) -> Result<Option<(String, Width)>> {
    let mut width = Width::I32;
    for a in args {
        match int_width(ctx, a) {
            None => return Ok(None),
            Some(Width::I64) => width = Width::I64,
            Some(Width::I32) => {}
        }
    }
    let range = |e: &Expr| crate::expr::range_facts::int_range_expr(ctx, e);
    let ordered =
        matches!((range(&args[1]), range(&args[2])), (Some(lo), Some(hi)) if lo.max <= hi.min);
    let v = lower_int(ctx, &args[0], width)?;
    let lo = lower_int(ctx, &args[1], width)?;
    let hi = lower_int(ctx, &args[2], width)?;
    let ty = width.ty();
    if ordered {
        let low = minmax(ctx, "smax", ty, &v, &lo);
        return Ok(Some((minmax(ctx, "smin", ty, &low, &hi), width)));
    }
    let top = minmax(ctx, "smin", ty, &v, &hi);
    let blk = ctx.block();
    let below = blk.icmp_slt(ty, &v, &lo);
    Ok(Some((blk.select(I1, &below, ty, &lo, &top), width)))
}

/// `clamp3(..)` as the i32 of its value; `None` takes the ordinary call.
pub(super) fn try_lower_clamp3_i32(ctx: &mut FnCtx<'_>, args: &[Expr]) -> Result<Option<String>> {
    Ok(lower_clamp3(ctx, args)?.map(|(v, width)| match width {
        Width::I32 => v,
        Width::I64 => ctx.block().trunc(I64, &v, I32),
    }))
}

/// `clamp3(..)` as its Number. The call returns an argument itself, so none
/// may be `-0`, which no integer holds.
pub(crate) fn try_lower_clamp3_number(
    ctx: &mut FnCtx<'_>,
    args: &[Expr],
) -> Result<Option<String>> {
    if !args.iter().all(|a| never_neg_zero(ctx, a)) {
        return Ok(None);
    }
    Ok(lower_clamp3(ctx, args)?.map(|(v, width)| ctx.block().sitofp(width.ty(), &v, DOUBLE)))
}

fn never_neg_zero(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        // A constant binding (the facts' constant is never `-0`).
        Expr::LocalGet(id)
            if super::FactConstLeaf::fact_const_leaf(ctx, *id).is_some()
                || ctx
                    .const_number_locals
                    .get(id)
                    .is_some_and(|v| *v != 0.0 || !v.is_sign_negative()) =>
        {
            true
        }
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => never_neg_zero(ctx, left) || never_neg_zero(ctx, right),
        Expr::Binary {
            op: BinaryOp::Sub,
            left,
            ..
        } => never_neg_zero(ctx, left),
        _ => is_int32_operator(e) || is_int32_element(ctx, e) || exact::never_neg_zero(ctx, e),
    }
}

fn saturate_u8(ctx: &mut FnCtx<'_>, d: &str) -> String {
    let blk = ctx.block();
    let b = blk.call(I8, "llvm.fptoui.sat.i8.f64", &[(DOUBLE, d)]);
    blk.zext(I8, &b, I32)
}

/// `clampU8(v)` as an i32 in [0, 255]; `None` takes the ordinary call.
pub(crate) fn try_lower_clamp_u8(ctx: &mut FnCtx<'_>, v: &Expr) -> Result<Option<String>> {
    let Some(form) = u8_form(ctx, v) else {
        return Ok(None);
    };
    Ok(Some(match form {
        U8Form::Int(width) => {
            let x = lower_int(ctx, v, width)?;
            let low = minmax(ctx, "smax", width.ty(), &x, "0");
            let r = minmax(ctx, "smin", width.ty(), &low, "255");
            match width {
                Width::I32 => r,
                Width::I64 => ctx.block().trunc(I64, &r, I32),
            }
        }
        U8Form::Number => {
            let d = crate::expr::lower_expr(ctx, v)?;
            if crate::verify_facts::enabled() {
                let ok = crate::codegen::emit_plain_number_test(ctx.block(), &d);
                stop_unless(ctx, &ok, &d, crate::verify_facts::Fact::NumberInput);
            }
            saturate_u8(ctx, &d)
        }
        // `undefined` is a NaN word, which saturates to 0: the value of
        // `undefined | 0`. No conversion is needed.
        U8Form::Facts(facts_number::Operand::NumOrUndef) => {
            let d = crate::expr::lower_expr(ctx, v)?;
            facts_canonical::witness(
                ctx,
                &d,
                facts_canonical::Num::NumberOrUndefined,
                "clamp argument",
            )?;
            saturate_u8(ctx, &d)
        }
        U8Form::Facts(k) => {
            let d = facts_number::lower_to_number(ctx, v, k)?;
            saturate_u8(ctx, &d)
        }
    }))
}

/// Check mode: `d` is an integer Number, an int32 (`narrow`) or below 2^53 in
/// magnitude. Tagged words are NaNs and fail the ordered compares.
fn witness_int(ctx: &mut FnCtx<'_>, d: &str, narrow: bool) {
    if !crate::verify_facts::enabled() {
        return;
    }
    let (min, max) = if narrow {
        (-2147483648.0, 2147483647.0)
    } else {
        (-9007199254740992.0, 9007199254740992.0)
    };
    let blk = ctx.block();
    let whole = blk.call(DOUBLE, "llvm.floor.f64", &[(DOUBLE, d)]);
    let is_whole = blk.fcmp("oeq", &whole, d);
    let above = blk.fcmp("oge", d, &crate::nanbox::double_literal(min));
    let below = blk.fcmp("ole", d, &crate::nanbox::double_literal(max));
    let inside = blk.and(I1, &above, &below);
    let ok = blk.and(I1, &is_whole, &inside);
    stop_unless(ctx, &ok, d, crate::verify_facts::Fact::Int32Input);
}

fn stop_unless(ctx: &mut FnCtx<'_>, ok: &str, value: &str, fact: crate::verify_facts::Fact) {
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("clamp.arg.verify_miss");
    let next = ctx.new_block("clamp.arg.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(ctx, "clamp argument", fact, &[]);
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
