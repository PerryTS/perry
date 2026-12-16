//! Check mode, −0 tolerance (wpfacts PR D, `internals/representation.md` §3).
//!
//! A local the facts make I32 by tolerance (`ElisionFacts::zero_tolerant_locals`)
//! may hold a `-0` that its i32 slot keeps as `0`. The facts claim that no
//! use of it observes the sign of a zero, so a sign-observing operation
//! (`/` and `**` of either operand, `%` of its dividend, `Math.sign`,
//! `Math.min`/`max`, `Math.pow`, `Math.atan2`, `Object.is`) never reads one.
//! Such a read, when it runs, is a false proof: the witness exits 86. With
//! a sound analysis this code is never emitted (the operation is a
//! zero-sign seed of the local); the negative control `zerosign` drops the
//! division's seed and must be caught here. The read may sit below
//! operations that carry the sign of a zero to their value (`x * 0.5`,
//! `-x`, `Math.floor(x)`, `sign_carriers`); the negative control
//! `zerosign-top` lets a ⊤ product absorb the sign and must be caught here.
use perry_hir::{BinaryOp, Expr, UnaryOp};

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32};

/// The operands of `e` whose zero sign the operation observes.
fn observed(e: &Expr) -> Vec<&Expr> {
    match e {
        Expr::Binary {
            op: BinaryOp::Div | BinaryOp::Pow,
            left,
            right,
            ..
        } => vec![left.as_ref(), right.as_ref()],
        Expr::Binary {
            op: BinaryOp::Mod,
            left,
            ..
        } => vec![left.as_ref()],
        Expr::MathSign(x) => vec![x.as_ref()],
        Expr::MathPow(a, b) | Expr::MathAtan2(a, b) | Expr::ObjectIs(a, b) => {
            vec![a.as_ref(), b.as_ref()]
        }
        Expr::MathMin(xs) | Expr::MathMax(xs) => xs.iter().collect(),
        _ => Vec::new(),
    }
}

/// The locals whose zero sign reaches the value of `e` whenever they may
/// hold `-0`: `e` itself, through `*` (either operand: `-0 * y` and `0 * y`
/// differ in sign for every finite `y`), unary `-` and `+`, `Number(x)`, the
/// roundings, a conditional's branches and a sequence's value. The facts'
/// integer rules give each of these a result with the `-0` bit or ⊤ when an
/// operand has the bit, and pass its zero-sign demand on (wpfacts
/// `zero_sign::classify`), so with a sound analysis no tolerated local is
/// found below a sign-observing operation. `+` and `-` are left out: their
/// result is `-0` only for some other operands, which the facts may prove.
fn sign_carriers<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match e {
        Expr::LocalGet(_) => out.push(e),
        Expr::Binary {
            op: BinaryOp::Mul,
            left,
            right,
            ..
        } => {
            sign_carriers(left, out);
            sign_carriers(right, out);
        }
        Expr::Unary {
            op: UnaryOp::Neg | UnaryOp::Pos,
            operand,
        } => sign_carriers(operand, out),
        Expr::MathFloor(x)
        | Expr::MathCeil(x)
        | Expr::MathRound(x)
        | Expr::MathTrunc(x)
        | Expr::NumberCoerce(x) => sign_carriers(x, out),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            sign_carriers(then_expr, out);
            sign_carriers(else_expr, out);
        }
        Expr::Sequence(xs) => {
            if let Some(x) = xs.last() {
                sign_carriers(x, out);
            }
        }
        _ => {}
    }
}

/// Check mode: before `e` runs, a tolerated local whose zero sign reaches
/// one of its sign-observed operands (`sign_carriers`) is a false proof.
pub(crate) fn witness(ctx: &mut FnCtx<'_>, e: &Expr) {
    if !super::enabled() || ctx.wpfacts.zero_tolerant_locals.is_empty() {
        return;
    }
    let mut reads = Vec::new();
    for o in observed(e) {
        sign_carriers(o, &mut reads);
    }
    for o in reads {
        let Expr::LocalGet(id) = o else {
            continue;
        };
        if !ctx.wpfacts.zero_tolerant_locals.contains(id) {
            continue;
        }
        super::covered(super::Fact::ZeroSign, || serde_json::json!({ "local": id }));
        let site = super::site_arg(
            ctx,
            &format!("zero sign of local {id}: observed by a tolerated read"),
            super::Fact::ZeroSign,
            &[],
        );
        let _ = super::check(
            ctx,
            I32,
            "perry_wpfacts_check_miss",
            &[(DOUBLE, "0.0")],
            &site,
        );
    }
}
