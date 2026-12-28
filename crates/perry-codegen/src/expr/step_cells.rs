//! The private words of one entry of a plain-async step
//! (`build_async_step_driver_direct`).
//!
//! The driver writes `(value, done)` where the body leaves (`IterResultSet`)
//! and reads them back right after it, in the same activation: every one of
//! these expressions stands in the step closure's own body, which first binds
//! `CurrentStepClosure`, and `codegen::split_regions` keeps them there. So the
//! pair needs no thread-local cell: it lives in two entry allocas, the value
//! in a rooted one. The step's own closure is the running closure, whose
//! rooted slot answers `CurrentStepClosure`.
//!
//! Generators, whose driver reads the pair in another function, have no such
//! binding and keep the runtime's cell.
use super::*;
use crate::types::{DOUBLE, I1, I32, PTR};

#[derive(Clone)]
pub(crate) struct StepCells {
    value: String,
    done: String,
}

/// Whether `body` is the body of a plain-async step closure.
fn is_step_body(body: &[perry_hir::Stmt]) -> bool {
    matches!(
        body.first(),
        Some(perry_hir::Stmt::Let {
            init: Some(Expr::CurrentStepClosure),
            ..
        })
    )
}

/// The cells of a step closure's activation, in its entry block.
pub(crate) fn enter(
    lf: &mut crate::function::LlFunction,
    body: &[perry_hir::Stmt],
) -> Option<StepCells> {
    if !is_step_body(body) {
        return None;
    }
    let idx = lf.reserve_shadow_slot()?;
    let blk = lf.block_mut(0).expect("closure body has an entry block");
    let value = blk.alloca(DOUBLE);
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    blk.store(DOUBLE, &undefined, &value);
    blk.call_void(
        "js_shadow_slot_bind",
        &[(I32, &idx.to_string()), (PTR, &value)],
    );
    let done = blk.alloca(I32);
    blk.store(I32, "0", &done);
    Some(StepCells { value, done })
}

/// `IterResultSet(value, done)`.
pub(crate) fn set(
    ctx: &mut FnCtx<'_>,
    cells: &StepCells,
    value: &Expr,
    done: bool,
) -> Result<String> {
    let value = lower_expr(ctx, value)?;
    let blk = ctx.block();
    blk.store(DOUBLE, &value, &cells.value);
    blk.store(I32, if done { "1" } else { "0" }, &cells.done);
    Ok(crate::nanbox::double_literal(f64::from_bits(
        crate::nanbox::TAG_UNDEFINED,
    )))
}

/// `IterResultGetValue`, as the JS value.
pub(crate) fn value(ctx: &mut FnCtx<'_>, cells: &StepCells) -> String {
    ctx.block().load(DOUBLE, &cells.value)
}

/// `IterResultGetDone`, as a JS boolean.
pub(crate) fn done(ctx: &mut FnCtx<'_>, cells: &StepCells) -> String {
    let blk = ctx.block();
    let done = blk.load(I32, &cells.done);
    let done = blk.icmp_ne(I32, &done, "0");
    let boxed = blk.select(
        I1,
        &done,
        I64,
        &(crate::nanbox::TAG_TRUE as i64).to_string(),
        &(crate::nanbox::TAG_FALSE as i64).to_string(),
    );
    blk.bitcast_i64_to_double(&boxed)
}

/// Publish the pair in the runtime's cell for a reader that takes the value
/// in a native representation (`js_iter_result_get_value_f64` and siblings).
pub(crate) fn publish(ctx: &mut FnCtx<'_>) {
    if let Some(cells) = ctx.step_cells.clone() {
        let value = value(ctx, &cells);
        ctx.block().call(
            DOUBLE,
            "js_iter_result_set",
            &[(DOUBLE, &value), (I32, "0")],
        );
    }
}
