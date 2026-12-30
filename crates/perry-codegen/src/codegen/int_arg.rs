//! R-INT-ARG: an argument that is an integer or `undefined` crosses a direct
//! call in an integer register.
//!
//! **The proof.** `undef_integer_ranges` (wpfacts `BindingFacts::int_range`):
//! every value the parameter holds, on every entry of the function, is
//! `undefined` or an integer of an interval inside ±(2^53 - 1), and never
//! `-0`, NaN or a fraction. The facts are of the whole program, so they
//! cover an entry through a value, `apply` or an export as well; a function
//! they cannot see every caller of has no such interval.
//!
//! **The form.** One `i64`: the integer, or [`MISSING`] for `undefined`. No
//! integer of the interval is that value. The JavaScript value of the
//! register is `undefined` or the integer as a double, so the parameter's own
//! slot stays exact and every other use reads it as before.
//!
//! **Where.** Only in a body that a direct call already enters through its
//! own symbol: a specialized entry (`spec_abi`, static dispatch) and a typed
//! function (`signature_entry`), whose boxed entry converts. No body is
//! emitted for this rule. A parameter the body writes or a closure names, one
//! with a default, and async and generator functions keep their slot.
//!
//! `PERRY_INT_ARG=0` turns it off. Negative control
//! `PERRY_FACTS_SABOTAGE=intarg`: `undefined` crosses as the integer 0.

use crate::codegen::param_registers::param_register;
use std::collections::HashMap;

use perry_hir::Function;

use super::opts::CrossModuleCtx;
use super::{SpecDispatch, SpecFnPlan};
use crate::block::LlBlock;
use crate::collectors::SpecParamRep;
use crate::expr::FnCtx;
use crate::nanbox::double_literal;
use crate::types::{DOUBLE, I1, I32, I64};
use crate::verify_facts::Fact;

/// The register of `undefined`.
const MISSING: &str = "-9223372036854775808";
const SAFE: i64 = (1 << 53) - 1;

fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_INT_ARG"))
}

fn undefined() -> String {
    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
}

/// Give the slots of `f`'s plan the integer form where the facts prove it.
pub(crate) fn raise(cm: &mut CrossModuleCtx, f: &Function) {
    if !enabled() || f.is_async || f.is_generator || f.was_plain_async || !f.captures.is_empty() {
        return;
    }
    let ranges = &cm.wpfacts.undef_integer_ranges;
    let Some(plan) = cm.spec_abi_functions.get_mut(&f.id) else {
        return;
    };
    if plan.record.is_some() || plan.dispatch != SpecDispatch::Static {
        return;
    }
    // A specialized entry of boxed slots alone is there for its guards and
    // may still be dropped or take a contract of its own.
    if plan.signature.is_none() && !super::spec_abi::spec_tuple_is_viable(&plan.reps) {
        return;
    }
    let demoted = crate::collectors::callee_demoted_params(f);
    for (i, p) in f.params.iter().enumerate() {
        if plan.reps.get(i) != Some(&SpecParamRep::Boxed)
            || plan.guards[i].is_some()
            || demoted[i]
            || p.default.is_some()
            || p.is_rest
            || p.arguments_object.is_some()
        {
            continue;
        }
        if let Some(&(lo, hi)) = ranges.get(&p.id)
            && -SAFE <= lo
            && lo <= hi
            && hi <= SAFE
        {
            plan.reps[i] = SpecParamRep::IntOrUndefined { lo, hi };
        }
    }
}

/// The register of double `value`, an integer below 2^53 or `undefined`.
pub(crate) fn encode(blk: &mut LlBlock, value: &str) -> String {
    let missing = blk.fcmp("uno", value, value);
    let number = blk.select(I1, &missing, DOUBLE, "0.0", value);
    let int = blk.fptosi(DOUBLE, &number, I64);
    let sabotaged = std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("intarg");
    let none = if sabotaged { "0" } else { MISSING };
    blk.select(I1, &missing, I64, none, &int)
}

/// The JavaScript value of register `reg`.
pub(crate) fn decode(blk: &mut LlBlock, reg: &str) -> String {
    let missing = blk.icmp_eq(I64, reg, MISSING);
    let number = blk.sitofp(I64, reg, DOUBLE);
    blk.select(I1, &missing, DOUBLE, &undefined(), &number)
}

/// The pair of register `reg` (`expr::int_or_miss`): the integer, 0 for
/// `undefined`, and whether it is `undefined`.
pub(crate) fn pair(blk: &mut LlBlock, reg: &str) -> (String, String) {
    let missing = blk.icmp_eq(I64, reg, MISSING);
    (blk.select(I1, &missing, I64, "0", reg), missing)
}

/// The parameters of `f`'s entry that come in such a register, by id.
pub(crate) fn registers(f: &Function, plan: &SpecFnPlan) -> HashMap<u32, String> {
    f.params
        .iter()
        .zip(&plan.reps)
        .enumerate()
        .filter(|(_, (_, rep))| matches!(rep, SpecParamRep::IntOrUndefined { .. }))
        .map(|(i, (p, _))| (p.id, param_register(i)))
        .collect()
}

/// Check mode: `value` is `undefined` or an integer of the interval, not `-0`.
pub(crate) fn emit_test(blk: &mut LlBlock, lo: i64, hi: i64, value: &str) -> String {
    let bits = blk.bitcast_double_to_i64(value);
    let missing = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let ge = blk.fcmp("oge", value, &double_literal(lo as f64));
    let le = blk.fcmp("ole", value, &double_literal(hi as f64));
    let inside = blk.and(I1, &ge, &le);
    let safe = blk.select(I1, &inside, DOUBLE, value, "0.0");
    let int = blk.fptosi(DOUBLE, &safe, I64);
    let back = blk.sitofp(I64, &int, DOUBLE);
    // The bits, so `-0` is no integer 0.
    let back = blk.bitcast_double_to_i64(&back);
    let exact = blk.icmp_eq(I64, &back, &bits);
    let ok = blk.and(I1, &inside, &exact);
    blk.or(I1, &missing, &ok)
}

/// Check mode, at a call site: [`emit_test`]; a miss exits 86.
pub(crate) fn witness(ctx: &mut FnCtx<'_>, (lo, hi): (i64, i64), value: &str, what: &str) {
    if !crate::verify_facts::enabled() {
        return;
    }
    crate::verify_facts::covered(Fact::Signature, || serde_json::json!({ "what": what }));
    crate::verify_facts::tick(ctx);
    let ok = emit_test(ctx.block(), lo, hi, value);
    let miss = ctx.new_cold_block("int_arg.verify_miss");
    let next = ctx.new_block("int_arg.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(ctx, what, Fact::Signature, &[]);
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
