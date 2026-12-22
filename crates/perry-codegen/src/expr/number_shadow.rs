//! The ToNumber of an immutable local that holds only Numbers and
//! `undefined`, computed once where the local is initialized (#10777).
//!
//! `const v = a[0]` over a `Float64Array` is a Number, or `undefined` when
//! the index is out of bounds. Used as an arithmetic operand in a loop
//! (`h += v`), each use tested the value's tag and kept a cold
//! `js_dynamic_string_or_number_add` arm, although the value cannot change
//! between uses.
//!
//! For a Number-or-`undefined` value, ToNumber runs no user code and depends
//! on nothing but the value: the Number itself, or NaN for `undefined`. The
//! conversion is one plain-number test and a select to the canonical NaN
//! (`facts_number::arith_to_number`): `undefined` is a quiet-NaN word in the
//! tag band, and an IEEE operation would propagate that payload, so it must
//! not reach an `fadd` unconverted. A `+` / `-` / `*` / `/` operand that reads
//! the local reads the double slot instead (`facts_number::Operand::Shadow`);
//! every other read still sees `undefined`.
//!
//! Admission ([`plan`], per body): the local is a direct operand of one of
//! those operators and no `LocalSet` / update names it. At [`materialize`]:
//! the facts prove it Number-or-`undefined` and not a Number
//! (`ElisionFacts::undef_number_inputs`, `number_inputs`), and it is no boxed
//! capture, module global or TDZ-checked binding.
//!
//! Check mode (`PERRY_VERIFY_FACTS=1`): the value is tested "a plain double
//! or `undefined`" before it is converted (`Fact::CanonicalNumber`).

use std::collections::HashSet;

use anyhow::Result;
use perry_hir::{BinaryOp, Expr, Stmt};

use super::FnCtx;
use crate::types::DOUBLE;

/// The locals of `body` that are a direct operand of `+ - * /` (closure
/// bodies excluded: they are other functions) and never assigned.
pub(crate) fn plan(body: &[Stmt]) -> HashSet<u32> {
    fn in_expr(e: &Expr, uses: &mut HashSet<u32>) {
        match e {
            Expr::Closure { .. } => return,
            Expr::Binary {
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div,
                left,
                right,
                ..
            } => {
                for side in [left, right] {
                    if let Expr::LocalGet(id) = side.as_ref() {
                        uses.insert(*id);
                    }
                }
            }
            _ => {}
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| in_expr(c, uses));
    }
    let mut uses = HashSet::new();
    for s in body {
        perry_hir::walker::stmt_any_expr(s, &mut |e| {
            in_expr(e, &mut uses);
            false
        });
    }
    if uses.is_empty() {
        return uses;
    }
    let mut written = HashSet::new();
    crate::collectors::collect_written_locals(body, &mut written);
    uses.retain(|id| !written.contains(id));
    uses
}

/// Local `id` has just been initialized by its `const`: give it its shadow
/// when it is admitted (module docs).
pub(crate) fn materialize(ctx: &mut FnCtx<'_>, id: u32) -> Result<()> {
    if !ctx.number_shadow_plan.contains(&id)
        || ctx.wpfacts_off
        || !ctx.wpfacts.undef_number_inputs.contains(&id)
        || ctx.wpfacts.number_inputs.contains(&id)
        || ctx.boxed_vars.contains(&id)
        || ctx.module_globals.contains_key(&id)
        || ctx.tdz_boxes.contains(&id)
        || ctx.closure_captures.contains_key(&id)
    {
        return Ok(());
    }
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::CanonicalNumber,
        || serde_json::json!({ "number shadow": id }),
    );
    crate::facts_consumed::used();
    let value = super::lower_expr(ctx, &Expr::LocalGet(id))?;
    super::facts_canonical::witness(
        ctx,
        &value,
        super::facts_canonical::Num::NumberOrUndefined,
        "number shadow",
    )?;
    let is_num = crate::stmt::emit_js_value_is_number(ctx, &value);
    let nan = crate::nanbox::double_literal(f64::from_bits(0x7FF8_0000_0000_0000));
    let number = super::facts_number::number_or_nan(ctx, &is_num, &value, &nan);
    let slot = match ctx.number_shadows.get(&id) {
        Some(slot) => slot.clone(),
        None => {
            let slot = ctx.func.alloca_entry(DOUBLE);
            // A `switch` case can jump past the binding to a later read.
            ctx.func.entry_allocas_push_store(DOUBLE, &nan, &slot);
            ctx.number_shadows.insert(id, slot.clone());
            slot
        }
    };
    ctx.block().store(DOUBLE, &number, &slot);
    Ok(())
}

/// `e` reads a local with a shadow: its ToNumber is the shadow's double.
pub(crate) fn is_shadowed(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    matches!(e, Expr::LocalGet(id) if ctx.number_shadows.contains_key(id))
}

/// The shadow's double for `e` ([`is_shadowed`]).
pub(crate) fn load(ctx: &mut FnCtx<'_>, e: &Expr) -> Option<String> {
    let Expr::LocalGet(id) = e else {
        return None;
    };
    let slot = ctx.number_shadows.get(id)?.clone();
    Some(ctx.block().load(DOUBLE, &slot))
}
