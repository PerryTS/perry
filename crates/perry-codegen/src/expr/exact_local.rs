//! R-U32-LANE: a `const` whose value is an exact integer wider than int32
//! keeps that integer in an `i64` slot beside its own slot.
//!
//! **The source.** A DataView integer read at a facts-proven site
//! (`dataview_intrinsic::int_read_bits`) returns an integer Number of the
//! element type's range or throws, and its lowering records the integer it
//! loaded beside the Number it returns (`LlBlock::note_exact_double`): an
//! `i64` whose `sitofp` is that Number. A conditional whose two arms carry
//! such a record (or are `sitofp` of an `i32`) carries the `phi` of the two
//! integers (`lower_conditional`): exactly one arm ran, and its value is the
//! conditional's.
//!
//! **The local.** `const x = <source>` where `x` is a plain binding (no box,
//! no capture, no module global, no other slot form, not in an async or
//! generator body) and never reassigned: the declaration lowers the
//! initializer once, stores its Number into the binding's own slot as before
//! and, when the lowered Number carries a record, stores the recorded `i64`
//! into an entry slot (`FnCtx::exact_lane_locals`). Both slots are written by
//! the one declaration from the one lowered value, so at every later read
//! the `i64` slot holds exactly the integer the binding's Number is. Nothing
//! is assumed and no fact is consumed here: the proof of the read was
//! consumed where the read was lowered.
//!
//! **The reads.** A read of the binding loads its Number as before and
//! records the load of the `i64` slot beside it. Every consumer that already
//! takes a recorded integer then does: ToInt32 (`toint32_wrap`: the low 32
//! bits, a `trunc`), `Math.imul` (ToUint32 shares those bits), an element
//! key, an integer store. Two more take the slot directly:
//! - an exact sum or compare (`i32_fast_path::exact`): the local is a leaf of
//!   `bits` magnitude bits, so `+`, `-`, a multiply by a positive literal and
//!   `< <= > >= === !==` against another exact chain are `i64` operations
//!   while the chain's bound stays below 2^53; past it the chain is refused
//!   and the operation is the double one it was;
//! - the binding is a Number by construction
//!   (`type_analysis::local_is_number`), so an operator over it needs no
//!   ToNumeric and no dynamic arm.
//!
//! Any other use (a call argument, a return, a store into an object, a
//! division) reads the binding's own slot: the Number. An exact integer is
//! never `-0`, NaN or a fraction, so no such case exists for the slot.
//!
//! **What it leaves alone.** A binding the existing paths may give an int32
//! slot (`may_take_int32_slot`: the whole-program facts give it `I32`, or
//! the collectors prove it integer-valued) keeps those paths. Its value is
//! an int32, so the int32 slot already is its integer; and its initializer
//! keeps its own lowering there (an i32 chain, a conditional of two i32
//! arms as an `i32` `phi`, a recorded integer entering the slot as a
//! `trunc`), which a declaration over a copied Number would lose.
//!
//! The registration ends with the statement list of the declaration
//! (`end_lets`), like a lane local of R-U8-ARITH. A binding that is read
//! under a dead-zone test lives in a box and takes no slot.
//!
//! The rule is on by default. `PERRY_U32_LANE=0` (`off`, `false`) turns it
//! off: the declaration stays as it was and the conditional keeps no integer
//! `phi`. Negative control
//! `PERRY_FACTS_SABOTAGE=u32lane`: the slot keeps only the low 31 bits, so a
//! value at or past 2^31 reads wrong; a facts-verification build compares
//! every read of the slot with the binding's own slot (`Fact::LaneLocal`)
//! and exits 86.

use anyhow::Result;
use perry_hir::Expr;

use super::FnCtx;
use crate::types::{DOUBLE, I32, I64};

/// The `i64` slot of a `const` and the magnitude bound of its value.
#[derive(Clone, Debug)]
pub(crate) struct ExactLocal {
    pub slot: String,
    /// `|v| < 2^bits` for every value the binding holds.
    pub bits: u32,
}

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_U32_LANE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

fn sabotaged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("PERRY_FACTS_SABOTAGE")
            .is_ok_and(|v| v.split(',').any(|r| r.trim() == "u32lane"))
    })
}

/// The magnitude bits of local `id` when it has a slot here.
pub(crate) fn bits(ctx: &FnCtx<'_>, id: u32) -> Option<u32> {
    ctx.exact_lane_locals.get(&id).map(|l| l.bits)
}

/// `|v| < 2^bits` for an initializer the declaration may shadow: a proven
/// DataView integer read, or a conditional whose arms are such
/// initializers, slot locals or exact integer chains. Syntactic: the slot is
/// made only when the lowered value really carries its integer.
fn init_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if let Some(b) = crate::lower_call::dataview_intrinsic::int_read_bits(ctx, e) {
        return Some(b);
    }
    match e {
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => Some(arm_bits(ctx, then_expr)?.max(arm_bits(ctx, else_expr)?)),
        _ => None,
    }
}

fn arm_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if let Expr::LocalGet(id) = e {
        if let Some(b) = bits(ctx, *id) {
            return Some(b);
        }
    }
    init_bits(ctx, e).or_else(|| super::i32_fast_path::exact::int_bits(ctx, e))
}

/// `const id = init`: when `init` is a source (the module docs), lower the
/// declaration with its `i64` slot. `false`: nothing was emitted.
pub(crate) fn lower_let(
    ctx: &mut FnCtx<'_>,
    id: u32,
    name: &str,
    init: &Expr,
    ty: &perry_hir::types::Type,
    mutable: bool,
) -> Result<bool> {
    if !enabled()
        || ctx.is_async_fn
        || !ctx.repsel_context_allows_canonical_i32
        || ctx.locals.contains_key(&id)
        || ctx.exact_lane_locals.contains_key(&id)
        || ctx.u8_lane_locals.contains_key(&id)
        || ctx.boxed_vars.contains(&id)
        || ctx.closure_captures.contains_key(&id)
        || ctx.repsel_closure_ref_locals.contains(&id)
        || ctx.module_globals.contains_key(&id)
        || ctx.i32_counter_slots.contains_key(&id)
        || ctx.i64_local_slots.contains_key(&id)
        || ctx.local_slot_reps.contains_key(&id)
        || ctx.numeric_accumulator_f64_slots.contains_key(&id)
        || ctx.strings.tdz_seeded.contains(&id)
        || crate::expr::int64_local::admits(ctx, id)
        || may_take_int32_slot(ctx, id)
    {
        return Ok(false);
    }
    let Some(bits) = init_bits(ctx, init) else {
        return Ok(false);
    };
    let value = super::lower_expr(ctx, init)?;
    let int = ctx.block().exact_double_source(&value);
    let value_slot = ctx.func.alloca_entry(DOUBLE);
    ctx.block().store(DOUBLE, &value, &value_slot);
    // The declaration proper, over a private binding that holds the value.
    let mut carrier = u32::MAX - 1;
    while ctx.locals.contains_key(&carrier)
        || ctx
            .scoped_temp_roots
            .iter()
            .any(|(bound, _)| *bound == carrier)
    {
        carrier -= 1;
    }
    ctx.locals.insert(carrier, value_slot);
    let declared =
        crate::stmt::lower_let(ctx, id, name, Some(&Expr::LocalGet(carrier)), ty, mutable);
    ctx.locals.remove(&carrier);
    declared?;
    let Some(int) = int else {
        return Ok(true);
    };
    // Only beside a plain slot: a declaration that chose another form for
    // the binding reads it its own way.
    if !ctx.locals.contains_key(&id)
        || ctx.boxed_vars.contains(&id)
        || ctx.i32_counter_slots.contains_key(&id)
        || ctx.i64_local_slots.contains_key(&id)
        || ctx.local_slot_reps.contains_key(&id)
    {
        return Ok(true);
    }
    let slot = ctx.func.alloca_entry(I64);
    ctx.func.entry_allocas_push_store(I64, "0", &slot);
    let blk = ctx.block();
    let int = if sabotaged() {
        blk.and(I64, &int, "2147483647")
    } else {
        int
    };
    blk.store(I64, &int, &slot);
    ctx.exact_lane_locals.insert(id, ExactLocal { slot, bits });
    Ok(true)
}

/// The declaration of `id` may choose an int32 slot: the canonical i32/u32
/// slot needs the facts' `I32` or the collectors' integer proof, the
/// parallel i32 slot the collectors' proof (`stmt::let_stmt::lower_let`).
pub(crate) fn may_take_int32_slot(ctx: &FnCtx<'_>, id: u32) -> bool {
    matches!(
        crate::codegen::facts_rep::local(ctx, id),
        Some(crate::codegen::FactsRep::I32)
    ) || ctx.integer_locals.contains(&id)
        || ctx.unsigned_i32_locals.contains(&id)
}

/// The registrations of the declarations `ids` end (their statement list is
/// lowered).
pub(crate) fn end_lets(ctx: &mut FnCtx<'_>, ids: &[u32]) {
    for id in ids {
        ctx.exact_lane_locals.remove(id);
    }
}

/// The `i64` of slot local `id`, when it has one. A facts-verification build
/// compares it with the binding's own slot.
pub(crate) fn load(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let slot = ctx.exact_lane_locals.get(&id)?.slot.clone();
    let int = ctx.block().load(I64, &slot);
    if crate::verify_facts::enabled() {
        if let Some(own) = ctx.locals.get(&id).cloned() {
            let own = ctx.block().load(DOUBLE, &own);
            witness(ctx, id, &int, &own);
        }
    }
    Some(int)
}

/// The low 32 bits of slot local `id`: its ToInt32 and its ToUint32.
pub(crate) fn load_i32(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let int = load(ctx, id)?;
    Some(ctx.block().trunc(I64, &int, I32))
}

/// A `Math.imul` operand that is an exact integer Number with its integer
/// at hand: a slot local or a facts-proven DataView integer read.
/// `Math.imul` takes ToUint32 of each operand (ECMA-262 21.3.2.19), the low
/// 32 bits of the integer, and ToNumber of a Number runs no code.
pub(crate) fn imul_operand(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    enabled()
        && match e {
            Expr::LocalGet(id) => ctx.exact_lane_locals.contains_key(id),
            _ => crate::lower_call::dataview_intrinsic::int_read_bits(ctx, e).is_some(),
        }
}

/// The i32 of an [`imul_operand`]: the slot's low 32 bits, or ToInt32 of the
/// read's Number, the `trunc` of the integer its lowering recorded.
pub(crate) fn lower_imul_operand(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    if let Expr::LocalGet(id) = e {
        if let Some(low) = load_i32(ctx, *id) {
            return Ok(low);
        }
    }
    let d = super::lower_expr(ctx, e)?;
    Ok(ctx.toint32_wrap(&d))
}

/// `value` is the Number just loaded from the own slot of local `id`:
/// record the slot's integer beside it.
pub(crate) fn note_read(ctx: &mut FnCtx<'_>, id: u32, value: &str) {
    let Some(local) = ctx.exact_lane_locals.get(&id) else {
        return;
    };
    let slot = local.slot.clone();
    let int = ctx.block().load(I64, &slot);
    if crate::verify_facts::enabled() {
        witness(ctx, id, &int, value);
    }
    ctx.block().note_exact_double(value, &int);
}

/// Check mode: the slot's integer is the Number `own` of the binding.
fn witness(ctx: &mut FnCtx<'_>, id: u32, int: &str, own: &str) {
    let blk = ctx.block();
    let lane = blk.sitofp(I64, int, DOUBLE);
    let a = blk.bitcast_double_to_i64(&lane);
    let b = blk.bitcast_double_to_i64(own);
    let same = blk.icmp_eq(I64, &a, &b);
    witness_that(ctx, id, &same, own);
}

/// Check mode: `same` holds, or the run ends naming local `id` and `own`.
pub(super) fn witness_that(ctx: &mut FnCtx<'_>, id: u32, same: &str, own: &str) {
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("u32.local.verify_miss");
    let next = ctx.new_block("u32.local.verified");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(same, &next_l, &miss_l);
    ctx.current_block = miss;
    crate::verify_facts::lane_local_checked(id);
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("exact integer local {id}"),
        crate::verify_facts::Fact::LaneLocal,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, own)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
