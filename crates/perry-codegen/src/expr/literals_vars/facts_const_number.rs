//! N6: a read of a module global the facts prove one Number is that Number.
//!
//! wpfacts exports the module `const`s whose every value is one integer
//! Number (`ElisionFacts::const_numbers`: a NUM-only binding with a point
//! interval, e.g. `const EP = 1 << 17`). A read of such a binding yields
//! that Number or is never reached: a read that can run before the
//! declarator is preceded by its own TDZ check (`tdz_module_check`, which
//! tests the cell itself and is not this read). So the read is the constant
//! instead of a load of `@perry_global_*`, and everything downstream (a
//! ToInt32 range test, a compare) folds on the immediate.
//!
//! A binding whose storage is a module global is folded: its cell holds the
//! value itself, and its dead zone is the separate check. R-CONST-CELL: so is
//! a function-scope binding that lives in a cell (a box or a scope slot, read
//! in its function or by a closure that captures it) when no
//! `PreallocateTdzBoxes` seeds that cell (`codegen::tdz_names`): the cell
//! then never holds the dead-zone sentinel, so a read yields a value the
//! binding holds, and the facts say that is the one Number. A local cell a
//! `PreallocateTdzBoxes` seeds is not folded: its read is its own dead-zone
//! test. A local without a cell is not folded here (its slot is an SSA value
//! the backend already propagates).
//!
//! Check mode (`PERRY_VERIFY_FACTS=1`): the read still loads the cell and
//! compares its bits with the constant's; a difference is a false proof
//! (exit 86, `Fact::ConstNumber`).
//!
//! `PERRY_FACTS_CONST_NUMBERS=0` withholds the facts (wpfacts exports none).

use super::FnCtx;
use crate::types::{DOUBLE, I32, I64};

thread_local! {
    /// The local whose check-mode witness is lowering its ordinary read
    /// (`witness_cell`): that read must not fold again.
    static WITNESSING: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// The constant the facts give module global `id`.
fn of(ctx: &FnCtx<'_>, id: u32) -> Option<i64> {
    if ctx.wpfacts_off || !ctx.module_globals.contains_key(&id) {
        return None;
    }
    ctx.wpfacts.const_numbers.get(&id).copied()
}

/// The constant the facts give the cell-held local `id` (module docs).
fn of_cell(ctx: &FnCtx<'_>, id: u32) -> Option<i64> {
    if ctx.wpfacts_off
        || ctx.module_globals.contains_key(&id)
        || !ctx.boxed_vars.contains(&id)
        || ctx.strings.tdz_seeded.contains(&id)
        || WITNESSING.with(|w| w.get()) == Some(id)
    {
        return None;
    }
    ctx.wpfacts.const_numbers.get(&id).copied()
}

/// R-CONST-LEAF: the integer every read of `id` yields when [`read`] folds
/// it (a module global or a cell-held local the facts prove one Number), for
/// the i32 chain, which takes such a read as a literal leaf. The leaf's
/// lowering still goes through [`read`], so check mode keeps its witness.
pub(crate) fn leaf(ctx: &FnCtx<'_>, id: u32) -> Option<i64> {
    of_cell(ctx, id).or_else(|| of(ctx, id))
}

/// The integer the facts prove module global `id` holds, for a consumer
/// that still lowers the read itself (`read`, for its dead-zone check).
pub(crate) fn value(ctx: &FnCtx<'_>, id: u32) -> Option<i64> {
    of(ctx, id)
}

/// The value of `LocalGet(id)` when the facts prove it a constant Number.
pub(crate) fn read(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    if let Some(value) = of_cell(ctx, id) {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::ConstNumber,
            || serde_json::json!({ "local": id, "value": value }),
        );
        crate::facts_consumed::used();
        let constant = value as f64;
        if crate::verify_facts::enabled() {
            witness_cell(ctx, id, value, constant);
        }
        return Some(crate::nanbox::double_literal(constant));
    }
    let value = of(ctx, id)?;
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::ConstNumber,
        || serde_json::json!({ "local": id, "value": value }),
    );
    crate::facts_consumed::used();
    let constant = value as f64;
    if crate::verify_facts::enabled() {
        witness(ctx, id, value, constant);
    }
    Some(crate::nanbox::double_literal(constant))
}

/// Check mode: the cell of module global `id` holds exactly `constant`.
fn witness(ctx: &mut FnCtx<'_>, id: u32, value: i64, constant: f64) {
    let Some(global_name) = ctx.module_globals.get(&id).cloned() else {
        return;
    };
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ConstNumber,
        || serde_json::json!({ "local": id, "value": value }),
    );
    let held = crate::codegen::global_transfer::load_module_global(ctx, id, &global_name);
    compare(ctx, id, value, constant, &held);
}

/// Check mode: `held` has exactly the bits of `constant`, or the run stops
/// with the miss for local `id`.
fn compare(ctx: &mut FnCtx<'_>, id: u32, value: i64, constant: f64, held: &str) {
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(held);
    let same = blk.icmp_eq(I64, &bits, &(constant.to_bits() as i64).to_string());
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("const_number.verify_miss");
    let next = ctx.new_block("const_number.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&same, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("constant number {value} local {id}"),
        crate::verify_facts::Fact::ConstNumber,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, held)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// Check mode for a cell-held local: its ordinary read (box or scope slot,
/// with any test it carries) yields exactly `constant`.
fn witness_cell(ctx: &mut FnCtx<'_>, id: u32, value: i64, constant: f64) {
    WITNESSING.with(|w| w.set(Some(id)));
    let held = crate::expr::lower_expr(ctx, &perry_hir::Expr::LocalGet(id));
    WITNESSING.with(|w| w.set(None));
    let Ok(held) = held else {
        return;
    };
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ConstNumber,
        || serde_json::json!({ "local": id, "value": value }),
    );
    compare(ctx, id, value, constant, &held);
}
