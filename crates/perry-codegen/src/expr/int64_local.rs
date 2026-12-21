//! INT64D phase 2: a local the whole-program facts give `I64`
//! (`FactsRep::I64`, wpfacts `int_webs`) lives in an `i64` slot.
//!
//! The facts prove every value the local holds is an integer inside its
//! interval (`ElisionFacts::int64_ranges`, within ±(2^53 - 1), never a `-0`
//! a use observes), and the body's integer web decided that holding it as an
//! integer saves more conversions than it costs. The interval does not fit
//! int32, so the slot is an `i64`: the JavaScript value is the machine
//! integer, exactly.
//!
//! The i64 slot is the local's only storage (`FnCtx::i64_local_slots`, rep
//! `SlotRep::I64`): there is no double slot and nothing to bind as a GC root,
//! since the value is a Number. A double context reads `sitofp` of the slot
//! and records the i64 beside it (`LlBlock::note_exact_double`), so a
//! consumer that wants the integer back (a key, an integer store, ToInt32)
//! takes the i64 and never converts double -> integer: LLVM does not fold
//! `fptosi (sitofp i64)`. Sums, differences, products, `Math.min`/`max` and
//! compares over such locals are integer operations where each operation's
//! own interval stays inside ±(2^53 - 1) (`i32_fast_path::exact`).
//!
//! The same lowering serves every target: on a 32-bit processor LLVM
//! legalizes the `i64` to a register pair, and the facts' web pass priced the
//! decision with that target's costs (`perry_wpfacts::IntCosts`).
//!
//! Check mode (`PERRY_VERIFY_FACTS=1`) lowers every store as a double and
//! witnesses it: integral, inside the interval, `-0` only where the facts
//! tolerate it. A miss reports the false proof and exits 86.
//!
//! `PERRY_FACTS_INT64_LOCALS=0` admits nothing (the local is a double).
//! Negative control `PERRY_FACTS_SABOTAGE=wide53`: the member bound is ±2^53
//! (one wider), so a local a sum may have rounded takes a slot; check mode
//! exits 86 at the store that reaches 2^53.

use anyhow::Result;
use perry_hir::{Expr, UpdateOp};

use super::i32_fast_path::exact;
use super::range_facts::IntRange;
use super::{FnCtx, SlotRep};
use crate::types::{DOUBLE, I1, I32, I64};

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_FACTS_INT64_LOCALS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// 2^53: a double holds every integer of smaller magnitude exactly.
const SAFE: i64 = 1 << 53;

/// Negative control `PERRY_FACTS_SABOTAGE=wide53` (wpfacts `int_webs::
/// collect`): an interval that ends at ±2^53 is taken too. The witness keeps
/// the true bound, so check mode reports the store that reaches 2^53.
fn sabotaged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("wide53"))
}

/// The facts' interval of local `id` when they give it `I64`.
fn facts_range(ctx: &FnCtx<'_>, id: u32) -> Option<IntRange> {
    if !enabled()
        || crate::codegen::facts_rep::local(ctx, id) != Some(crate::codegen::FactsRep::I64)
    {
        return None;
    }
    let &(min, max) = ctx.wpfacts.int64_ranges.get(&id)?;
    let edge = i64::from(sabotaged());
    (min > -SAFE - edge && max < SAFE + edge && min <= max).then_some(IntRange { min, max })
}

/// Local `id` may take an i64 slot in this body: the facts give it `I64`
/// with an interval, and it is none of the bindings that live elsewhere (a
/// box, a module global, a closure's capture) or already have storage.
pub(crate) fn admits(ctx: &FnCtx<'_>, id: u32) -> bool {
    facts_range(ctx, id).is_some()
        && ctx.repsel_context_allows_canonical_i32
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !ctx.repsel_closure_ref_locals.contains(&id)
        && !ctx.array_row_aliases.contains_key(&id)
        && !ctx.i32_counter_slots.contains_key(&id)
        && !ctx.local_slot_reps.contains_key(&id)
        && !ctx.numeric_accumulator_f64_slots.contains_key(&id)
        // An overflow-exit counter is lowered by its own tier, which owns
        // the counter's int32 storage (`stmt/loops/overflow_exit`).
        && !ctx.native_facts.overflow_exit_counters().contains(&id)
}

/// Local `id` is held in an i64 slot.
pub(crate) fn is_slot(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.i64_local_slots.contains_key(&id)
}

/// The interval of i64-slot local `id`: every value it holds, at every read.
pub(crate) fn range(ctx: &FnCtx<'_>, id: u32) -> Option<IntRange> {
    if !is_slot(ctx, id) {
        return None;
    }
    facts_range(ctx, id)
}

/// Give admitted local `id` ([`admits`]) its i64 slot: an entry-block alloca
/// seeded 0, so a `let` a branch skipped reads 0 as an i32 slot does.
pub(crate) fn declare(ctx: &mut FnCtx<'_>, id: u32) -> String {
    let slot = ctx.func.alloca_entry(I64);
    ctx.func.entry_allocas_push_store(I64, "0", &slot);
    ctx.i64_local_slots.insert(id, slot.clone());
    ctx.local_slot_reps.insert(id, SlotRep::I64);
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::Int32Input,
        || serde_json::json!({ "local": id, "width": 64 }),
    );
    crate::facts_consumed::used();
    slot
}

/// The i64 of local `id`, when it has an i64 slot.
pub(crate) fn load(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let slot = ctx.i64_local_slots.get(&id).cloned()?;
    Some(ctx.block().load(I64, &slot))
}

/// `k` as its Number, recorded with `k` as its source.
fn number_of(ctx: &mut FnCtx<'_>, k: &str) -> String {
    let blk = ctx.block();
    let d = blk.sitofp(I64, k, DOUBLE);
    blk.note_exact_double(&d, k);
    d
}

/// The Number of local `id` at a double use, when it has an i64 slot.
pub(crate) fn load_double(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let k = load(ctx, id)?;
    Some(number_of(ctx, &k))
}

/// Check mode: the double `value` entering the slot of local `id` is an
/// integer inside the facts' interval, and `-0` only where they tolerate it.
fn witness(ctx: &mut FnCtx<'_>, value: &str, id: u32) {
    if !crate::verify_facts::enabled() {
        return;
    }
    let Some(range) = range(ctx, id) else {
        return;
    };
    let tolerant = ctx.wpfacts.zero_tolerant_locals.contains(&id);
    // The slot holds an integer of the interval, and never one a double
    // may have rounded to: inside ±(2^53 - 1) whatever the facts say.
    let (min, max) = (range.min.max(1 - SAFE), range.max.min(SAFE - 1));
    let blk = ctx.block();
    let ge = blk.fcmp("oge", value, &crate::nanbox::double_literal(min as f64));
    let le = blk.fcmp("ole", value, &crate::nanbox::double_literal(max as f64));
    let inside = blk.and(I1, &ge, &le);
    // Outside the interval (or NaN) the conversion would be poison: test 0.
    let safe = blk.select(I1, &inside, DOUBLE, value, "0.0");
    let k = blk.fresh_reg();
    blk.emit_raw(format!("{k} = fptosi double {safe} to i64"));
    let back = blk.sitofp(I64, &k, DOUBLE);
    let integral = blk.fcmp("oeq", &back, &safe);
    let mut ok = blk.and(I1, &inside, &integral);
    if !tolerant {
        let bits = blk.bitcast_double_to_i64(value);
        let not_nz = blk.icmp_ne(I64, &bits, "-9223372036854775808");
        ok = blk.and(I1, &ok, &not_nz);
    }
    crate::verify_facts::tick(ctx);
    admit(ctx, &ok, id, value);
}

/// Check mode: the stepped integer `k` of local `id` is inside the facts'
/// interval. An integer is integral and never `-0`, so this is the whole
/// claim of [`witness`]. It is not counted (`verify_facts::tick`): the
/// local's first store is, and a counted step would make an empty counter
/// loop pay an atomic add per iteration.
fn witness_step(ctx: &mut FnCtx<'_>, k: &str, id: u32) {
    let Some(range) = range(ctx, id) else {
        return;
    };
    let (min, max) = (range.min.max(1 - SAFE), range.max.min(SAFE - 1));
    let blk = ctx.block();
    let ge = blk.icmp_sge(I64, k, &min.to_string());
    let le = blk.icmp_sle(I64, k, &max.to_string());
    let ok = blk.and(I1, &ge, &le);
    let miss = ctx.new_cold_block("int64.local.verify_miss");
    let next = ctx.new_block("int64.local.admitted");
    let miss_l = ctx.block_label(miss);
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let value = ctx.block().sitofp(I64, k, DOUBLE);
    report(ctx, id, &value);
    ctx.current_block = next;
}

/// Branch on `ok`: the miss arm reports `value` and stops.
fn admit(ctx: &mut FnCtx<'_>, ok: &str, id: u32, value: &str) {
    let miss = ctx.new_cold_block("int64.local.verify_miss");
    let next = ctx.new_block("int64.local.admitted");
    let miss_l = ctx.block_label(miss);
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(ok, &next_l, &miss_l);
    ctx.current_block = miss;
    report(ctx, id, value);
    ctx.current_block = next;
}

/// The miss arm of a check on local `id`: report `value`, never return.
fn report(ctx: &mut FnCtx<'_>, id: u32, value: &str) {
    crate::verify_facts::int32_checked(id);
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("int64 local {id}"),
        crate::verify_facts::Fact::Int32Input,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
}

/// Store the lowered double `value` into the i64 slot of local `id`; `false`
/// when it has none. The facts prove the value an integer of the interval,
/// so the conversion is exact (and is the recorded i64 where `value` was made
/// from one). The HIR's release of a temp (`x = undefined` after its last
/// read, which the facts skip) stores nothing.
pub(crate) fn store_double(
    ctx: &mut FnCtx<'_>,
    id: u32,
    value: &str,
    rhs: Option<&Expr>,
) -> bool {
    let Some(slot) = ctx.i64_local_slots.get(&id).cloned() else {
        return false;
    };
    if matches!(rhs, Some(Expr::Undefined)) {
        return true;
    }
    witness(ctx, value, id);
    let blk = ctx.block();
    let k = blk.fptosi(DOUBLE, value, I64);
    blk.store(I64, &k, &slot);
    true
}

/// A bulk loop kernel left counter `id` at the integer `value` (an `i32` or
/// an `i64` inside the local's interval): stored into the i64 slot, when the
/// local has one.
pub(crate) fn store_int(
    ctx: &mut FnCtx<'_>,
    id: u32,
    ty: crate::types::LlvmType,
    value: &str,
) -> bool {
    let Some(slot) = ctx.i64_local_slots.get(&id).cloned() else {
        return false;
    };
    let k = if ty == I64 {
        value.to_string()
    } else {
        ctx.block().sext(ty, value, I64)
    };
    if crate::verify_facts::enabled() {
        witness_step(ctx, &k, id);
    }
    ctx.block().store(I64, &k, &slot);
    true
}

/// `id = value` for a local with an i64 slot: the assignment's Number, or
/// `None` when the local has no such slot. An exact integer chain is
/// computed and stored as an i64; check mode takes the double path, which
/// witnesses the store.
pub(crate) fn lower_set(ctx: &mut FnCtx<'_>, id: u32, value: &Expr) -> Result<Option<String>> {
    let Some(slot) = ctx.i64_local_slots.get(&id).cloned() else {
        return Ok(None);
    };
    if !matches!(value, Expr::Undefined)
        && !crate::verify_facts::enabled()
        && exact::int_bits(ctx, value).is_some()
    {
        let k = exact::lower(ctx, value, exact::Width::I64)?;
        ctx.block().store(I64, &k, &slot);
        return Ok(Some(number_of(ctx, &k)));
    }
    let v = super::lower_expr(ctx, value)?;
    store_double(ctx, id, &v, Some(value));
    Ok(Some(v))
}

/// A `let` of local `id`: `true` when it is lowered into an i64 slot (a new
/// one, or the one an earlier `let` of the same id made: a hoisted `var`
/// lowers as two).
pub(crate) fn lower_let(ctx: &mut FnCtx<'_>, id: u32, init: Option<&Expr>) -> Result<bool> {
    if !is_slot(ctx, id) {
        if !admits(ctx, id) || ctx.locals.contains_key(&id) {
            return Ok(false);
        }
        declare(ctx, id);
    }
    if let Some(init) = init {
        lower_set(ctx, id, init)?;
    }
    Ok(true)
}

/// `id++` / `id--` (and the prefix forms) on a local with an i64 slot: one
/// integer step. The interval holds both the old and the new value, so the
/// step cannot wrap.
pub(crate) fn lower_update(
    ctx: &mut FnCtx<'_>,
    id: u32,
    op: UpdateOp,
    prefix: bool,
) -> Option<String> {
    let slot = ctx.i64_local_slots.get(&id).cloned()?;
    let blk = ctx.block();
    let old = blk.load(I64, &slot);
    let new = blk.fresh_reg();
    let step = match op {
        UpdateOp::Increment => "add",
        UpdateOp::Decrement => "sub",
    };
    blk.emit_raw(format!("{new} = {step} nsw i64 {old}, 1"));
    blk.store(I64, &new, &slot);
    if crate::verify_facts::enabled() {
        witness_step(ctx, &new, id);
    }
    Some(number_of(ctx, if prefix { &new } else { &old }))
}

/// Give parameter `id`, a Number on every entry and at every write of the
/// body, its i64 slot, seeded from the entry value; `false` when it takes none.
pub(crate) fn bind_param(ctx: &mut FnCtx<'_>, id: u32) -> bool {
    if !admits(ctx, id) {
        return false;
    }
    let Some(entry) = ctx.locals.get(&id).cloned() else {
        return false;
    };
    let value = ctx.block().load(DOUBLE, &entry);
    declare(ctx, id);
    store_double(ctx, id, &value, None)
}
