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
//! R-U32-LANE: where the interval lies in [0, 2^32 - 1] and the body writes
//! the local only as a uint32 (`collectors::collect_u32_lane_locals`: `x >>> k`,
//! an element, a non-negative literal, a copy), the slot is an `i32` that
//! holds the value's bits, read unsigned ([`IntSlot::u32`]). The local keeps
//! every other rule of this module: its integer is the `zext` of the slot, so
//! a chain, a compare or a key sees the same exact i64 as from an i64 slot,
//! and it is in no i32-slot table, whose readers sign-extend. The interval
//! alone is the proof; the write shapes decide profit only (a counter stepped
//! by `i + 1` stays an i64, whose `nsw` step LLVM widens indices with).
//! `(a + b) >>> 0` over such locals is one wrapping `add i32`
//! (`i32_fast_path::int_slot_operand_bits`). `PERRY_U32_LANE=0` turns the
//! uint32 slot off with the rest of R-U32-LANE (`exact_local::enabled`).
//!
//! BIGINT64: a local whose every value is a BigInt of one 64-bit carrier
//! (`collectors::bigint64_locals`, interval [`IntSlot::big`]) takes the same
//! `i64` slot holding the value's low 64 bits, read zero- or sign-extended
//! by the carrier. Its writes are wrapping chains (`expr::bigint64`); a
//! JavaScript use allocates the BigInt (`NativeRep::SmallBigInt`). It is a
//! BigInt, never a Number: the Number-slot accessors ([`load`],
//! [`load_low32`], [`range`], the stores of loop kernels) decline it.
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
use crate::collectors::bigint64_locals::Fit;
use crate::types::{DOUBLE, I1, I32, I64};

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_FACTS_INT64_LOCALS"))
}

/// The storage of a local held as an integer (`FnCtx::i64_local_slots`).
#[derive(Clone, Debug)]
pub(crate) struct IntSlot {
    ptr: String,
    /// The slot is an `i32` holding a uint32 (R-U32-LANE), not an `i64`.
    u32: bool,
    /// BIGINT64: the slot holds the low 64 bits of a BigInt in this interval.
    big: Option<Fit>,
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

/// Local `id` may take a BigInt slot in this body: the collector proves
/// its carrier, and it lives nowhere else (as [`admits`]).
fn admits_bigint(ctx: &FnCtx<'_>, id: u32) -> Option<Fit> {
    let fit = *ctx.native_facts.representation.bigint64_locals.get(&id)?;
    (enabled()
        && ctx.repsel_context_allows_canonical_i32
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !ctx.repsel_closure_ref_locals.contains(&id)
        && !ctx.local_slot_reps.contains_key(&id)
        && !ctx.strings.tdz_seeded.contains(&id))
    .then_some(fit)
}

/// The carrier of BigInt-slot local `id`.
pub(crate) fn bigint_fit(ctx: &FnCtx<'_>, id: u32) -> Option<Fit> {
    ctx.i64_local_slots.get(&id)?.big
}

/// The low 64 bits of BigInt-slot local `id`.
pub(crate) fn load_bigint_bits(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let slot = ctx.i64_local_slots.get(&id).cloned()?;
    slot.big?;
    Some(ctx.block().load(I64, &slot.ptr))
}

/// Number slot: an i64-slot local that holds a Number.
fn number_slot(ctx: &FnCtx<'_>, id: u32) -> Option<IntSlot> {
    ctx.i64_local_slots
        .get(&id)
        .filter(|s| s.big.is_none())
        .cloned()
}

/// Local `id` is held in an i64 slot.
pub(crate) fn is_slot(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.i64_local_slots.contains_key(&id)
}

/// The interval of i64-slot local `id`: every value it holds, at every read.
pub(crate) fn range(ctx: &FnCtx<'_>, id: u32) -> Option<IntRange> {
    number_slot(ctx, id)?;
    facts_range(ctx, id)
}

/// Every value local `id` holds is a uint32, and it has an integer slot.
pub(crate) fn holds_u32(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.i64_local_slots.get(&id).is_some_and(|slot| slot.u32)
        || range(ctx, id).is_some_and(is_u32_range)
}

fn is_u32_range(range: IntRange) -> bool {
    range.min >= 0 && range.max <= i64::from(u32::MAX)
}

/// Give admitted local `id` ([`admits`]) its slot: an entry-block alloca
/// seeded 0, so a `let` a branch skipped reads 0 as an i32 slot does.
fn declare(ctx: &mut FnCtx<'_>, id: u32, big: Option<Fit>) {
    let lane = &ctx.native_facts.representation.u32_lane_locals;
    let u32 = big.is_none()
        && crate::expr::exact_local::enabled()
        && lane.contains(&id)
        && facts_range(ctx, id).is_some_and(is_u32_range);
    let ty = if u32 { I32 } else { I64 };
    let ptr = ctx.func.alloca_entry(ty);
    ctx.func.entry_allocas_push_store(ty, "0", &ptr);
    ctx.i64_local_slots.insert(id, IntSlot { ptr, u32, big });
    ctx.local_slot_reps.insert(id, SlotRep::I64);
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::Int32Input,
        || serde_json::json!({ "local": id, "width": 64 }),
    );
    crate::facts_consumed::used();
}

/// The integer of local `id` as an i64, when it has an integer slot.
pub(crate) fn load(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let slot = number_slot(ctx, id)?;
    let blk = ctx.block();
    Some(if slot.u32 {
        let bits = blk.load(I32, &slot.ptr);
        blk.zext(I32, &bits, I64)
    } else {
        blk.load(I64, &slot.ptr)
    })
}

/// ToInt32 (and ToUint32) of local `id`, when it has an integer slot: the
/// low 32 bits of its integer.
pub(crate) fn load_low32(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let slot = number_slot(ctx, id)?;
    let blk = ctx.block();
    Some(if slot.u32 {
        blk.load(I32, &slot.ptr)
    } else {
        let k = blk.load(I64, &slot.ptr);
        blk.trunc(I64, &k, I32)
    })
}

/// Store the integer `k` (an i64 inside the local's interval).
fn store(ctx: &mut FnCtx<'_>, slot: &IntSlot, k: &str) {
    let blk = ctx.block();
    if slot.u32 {
        let bits = blk.trunc(I64, k, I32);
        blk.store(I32, &bits, &slot.ptr);
    } else {
        blk.store(I64, k, &slot.ptr);
    }
}

/// Store `bits`, a uint32 the local's interval admits; `false` when the
/// local has no integer slot.
pub(crate) fn store_u32(ctx: &mut FnCtx<'_>, id: u32, bits: &str) -> bool {
    let Some(slot) = number_slot(ctx, id) else {
        return false;
    };
    let blk = ctx.block();
    if slot.u32 {
        blk.store(I32, bits, &slot.ptr);
    } else {
        let k = blk.zext(I32, bits, I64);
        blk.store(I64, &k, &slot.ptr);
    }
    true
}

/// `bits`, a uint32, as its Number, recorded with its i64.
fn number_of_u32(ctx: &mut FnCtx<'_>, bits: &str) -> String {
    let blk = ctx.block();
    let k = blk.zext(I32, bits, I64);
    let d = blk.uitofp(I32, bits, DOUBLE);
    blk.note_exact_double(&d, &k);
    d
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
    if let Some(fit) = bigint_fit(ctx, id) {
        let bits = load_bigint_bits(ctx, id)?;
        let lowered = super::bigint64::small_bigint(ctx, &bits, fit);
        return Some(crate::native_value::materialize_js_value(
            ctx,
            lowered,
            crate::native_value::MaterializationReason::RuntimeApi,
        ));
    }
    if ctx.i64_local_slots.get(&id)?.u32 {
        let bits = load_low32(ctx, id)?;
        return Some(number_of_u32(ctx, &bits));
    }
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
pub(crate) fn store_double(ctx: &mut FnCtx<'_>, id: u32, value: &str, rhs: Option<&Expr>) -> bool {
    let Some(slot) = ctx.i64_local_slots.get(&id).cloned() else {
        return false;
    };
    if matches!(rhs, Some(Expr::Undefined)) {
        return true;
    }
    if slot.big.is_some() {
        // The collector proved the value a BigInt of the carrier.
        let bits = super::bigint64::unbox_low_bits(ctx, value);
        ctx.block().store(I64, &bits, &slot.ptr);
        return true;
    }
    witness(ctx, value, id);
    let blk = ctx.block();
    let k = blk.fptosi(DOUBLE, value, I64);
    store(ctx, &slot, &k);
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
    let Some(slot) = number_slot(ctx, id) else {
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
    store(ctx, &slot, &k);
    true
}

/// A counter that [`narrow`] moved: its i64 slot, and the i32 slot it has now.
pub(crate) struct Narrowed {
    wide: IntSlot,
    slot: String,
}

/// Hold counter `id` in an i32 slot instead of its i64 slot, for a loop copy
/// whose proof keeps the counter inside int32. [`widen`] ends it on the normal
/// exit and before the slow copy. A `return` or a jump to an outer label leaves
/// the i64 slot stale: the counter must be the loop's own `let`, dead there.
/// `None` when the local has no i64 slot.
pub(crate) fn narrow(ctx: &mut FnCtx<'_>, id: u32) -> Option<Narrowed> {
    let low = load_low32(ctx, id)?;
    let ptr = ctx.func.alloca_entry(I32);
    ctx.block().store(I32, &low, &ptr);
    ctx.i32_counter_slots.insert(id, ptr.clone());
    ctx.local_slot_reps.insert(id, SlotRep::I32);
    let wide = ctx.i64_local_slots.remove(&id)?;
    Some(Narrowed { wide, slot: ptr })
}

/// Give counter `id` its i64 slot back and store the value of its i32 slot
/// there. Nothing for a counter that [`narrow`] did not move. A check build ends
/// the current block here: go on in the one this leaves.
pub(crate) fn widen(ctx: &mut FnCtx<'_>, id: u32, narrowed: Option<&Narrowed>) {
    let Some(Narrowed { wide, slot }) = narrowed else {
        return;
    };
    ctx.i32_counter_slots.remove(&id);
    ctx.i64_local_slots.insert(id, wide.clone());
    ctx.local_slot_reps.insert(id, SlotRep::I64);
    if !ctx.block().is_terminated() {
        let value = ctx.block().load(I32, slot);
        store_int(ctx, id, I32, &value);
    }
}

/// `id = value` for a local with an i64 slot: the assignment's Number, or
/// `None` when the local has no such slot. An exact integer chain is
/// computed and stored as an i64; check mode takes the double path, which
/// witnesses the store.
pub(crate) fn lower_set(
    ctx: &mut FnCtx<'_>,
    id: u32,
    value: &Expr,
    discarded: bool,
) -> Result<Option<String>> {
    let Some(slot) = ctx.i64_local_slots.get(&id).cloned() else {
        return Ok(None);
    };
    if let Some(fit) = slot.big {
        let bits = if super::bigint64::wraps(ctx, value) {
            super::bigint64::lower_bits(ctx, value)?
        } else {
            let v = super::lower_expr(ctx, value)?;
            super::bigint64::unbox_low_bits(ctx, &v)
        };
        ctx.block().store(I64, &bits, &slot.ptr);
        if discarded {
            return Ok(Some(crate::nanbox::double_literal(f64::from_bits(
                crate::nanbox::TAG_UNDEFINED,
            ))));
        }
        let lowered = super::bigint64::small_bigint(ctx, &bits, fit);
        return Ok(Some(crate::native_value::materialize_js_value(
            ctx,
            lowered,
            crate::native_value::MaterializationReason::RuntimeApi,
        )));
    }
    let native = !matches!(value, Expr::Undefined) && !crate::verify_facts::enabled();
    // R-U32-LANE: `x >>> k` is the unsigned value of its i32 chain.
    if native
        && slot.u32
        && let Some(bits) = super::i32_fast_path::lower_ushr_u32(ctx, value)?
    {
        ctx.block().store(I32, &bits, &slot.ptr);
        return Ok(Some(number_of_u32(ctx, &bits)));
    }
    if native && exact::int_bits(ctx, value).is_some() {
        let k = exact::lower(ctx, value, exact::Width::I64)?;
        store(ctx, &slot, &k);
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
        if ctx.locals.contains_key(&id) {
            return Ok(false);
        }
        if admits(ctx, id) {
            declare(ctx, id, None);
        } else if let Some(fit) = admits_bigint(ctx, id) {
            declare(ctx, id, Some(fit));
        } else {
            return Ok(false);
        }
    }
    if let Some(init) = init {
        lower_set(ctx, id, init, true)?;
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
    let slot = number_slot(ctx, id)?;
    let old = load(ctx, id)?;
    let blk = ctx.block();
    let new = blk.fresh_reg();
    let step = match op {
        UpdateOp::Increment => "add",
        UpdateOp::Decrement => "sub",
    };
    blk.emit_raw(format!("{new} = {step} nsw i64 {old}, 1"));
    store(ctx, &slot, &new);
    if crate::verify_facts::enabled() {
        witness_step(ctx, &new, id);
    }
    Some(number_of(ctx, if prefix { &new } else { &old }))
}

/// Give parameter `id`, a Number on every entry and at every write of the
/// body, its i64 slot, seeded from the entry value; `false` when it takes none.
/// The i64 slot is then its only storage, as for a `let` (`lower_let` takes
/// no local that has a `ctx.locals` entry): a store writes the i64 slot
/// alone, so the entry double leaves `ctx.locals` and no reader of a local's
/// double slot (a hoisted loop bound) can take the value passed in.
pub(crate) fn bind_param(ctx: &mut FnCtx<'_>, id: u32) -> bool {
    if !admits(ctx, id) {
        return false;
    }
    let Some(entry) = ctx.locals.get(&id).cloned() else {
        return false;
    };
    let value = ctx.block().load(DOUBLE, &entry);
    declare(ctx, id, None);
    let stored = store_double(ctx, id, &value, None);
    ctx.locals.remove(&id);
    stored
}
