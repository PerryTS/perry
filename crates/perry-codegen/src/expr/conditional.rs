//! Ternary conditional.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

use anyhow::Result;
use perry_hir::Expr;

use crate::lower_conditional::lower_conditional;

use super::FnCtx;

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr, value_discarded: bool) -> Result<String> {
    match expr {
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            // #12643: a guarded namespace call.
            if let Expr::NamespacePatched(ns) = condition.as_ref() {
                return crate::builtin_proto::lower_namespace_guard(ctx, ns, then_expr, else_expr);
            }
            // #11910: `recv.m?.(args)` reads `recv.m` once.
            if let Some(r) = crate::lower_call::try_lower_optional_method_call(
                ctx, condition, then_expr, else_expr,
            )? {
                return Ok(r);
            }
            lower_conditional(ctx, condition, then_expr, else_expr, value_discarded)
        }

        // `arr.push(x)` (Phase B.7) — special HIR variant that already
        // tells us the array LocalId and the value. We load the array
        // from its slot, unbox, push, NaN-box the (possibly-reallocated)
        // pointer, and store it back into the slot so subsequent uses
        // see the up-to-date pointer.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}
