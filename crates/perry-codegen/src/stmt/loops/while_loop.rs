//! `Stmt::While` and `Stmt::DoWhile` lowering.

use super::*;
use crate::loop_purity::body_needs_asm_barrier;
use crate::lower_conditional::lower_test;

/// `while (cond) { body }` — classic 3-block CFG (cond / body / exit).
///
/// ```text
///   <current>:
///     br cond
///   while.cond:
///     <condition>
///     truthy → body, falsey → exit
///   while.body:
///     <body>
///     br cond                 ; if not already terminated
///   while.exit:
///     <continues here>
/// ```
///
/// The loop pushes its targets on `FnCtx::loop_targets`: `break` branches to
/// `while.exit`, `continue` to `while.cond`.
pub(crate) fn lower_while(
    ctx: &mut FnCtx<'_>,
    condition: &perry_hir::Expr,
    body: &[Stmt],
) -> Result<()> {
    crate::expr::loop_carried::enter(ctx, Some(condition), None, body);
    let based = super::field_base::begin(ctx, Some(condition), &[condition], body)?;
    let lowered = super::indexed_owner_loop::lower_bisection(ctx, condition, body, |ctx| {
        super::nopoll_clone::lower_while(ctx, condition, body, while_rest)
    });
    super::field_base::end(ctx, based);
    lowered.map(|_| ())
}

/// [`lower_while_after_bases`] in the shape of a `for` lowering, for
/// `nopoll_clone::lower_while` (no init, no update).
fn while_rest(
    ctx: &mut FnCtx<'_>,
    _init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    _update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    let condition = condition.expect("a while loop has a condition");
    lower_while_after_bases(ctx, condition, body)
}

fn lower_while_after_bases(
    ctx: &mut FnCtx<'_>,
    condition: &perry_hir::Expr,
    body: &[Stmt],
) -> Result<()> {
    if crate::expr::rest_elems::in_loop(ctx, &[condition], body) {
        return super::cold_scoped(ctx, body, &[condition], |c| {
            lower_while_impl(c, condition, body)
        });
    }
    if super::int_lane_loop::lower(ctx, Some(condition), None, body, &mut |ctx| {
        lower_while_number_tiers(ctx, condition, body)
    })? {
        return Ok(());
    }
    lower_while_number_tiers(ctx, condition, body)
}

fn lower_while_number_tiers(
    ctx: &mut FnCtx<'_>,
    condition: &perry_hir::Expr,
    body: &[Stmt],
) -> Result<()> {
    // A while loop is the same Number induction with no init/update clause.
    if super::number_local_loop::lower(ctx, None, Some(condition), None, body)? {
        return Ok(());
    }
    let region = super::region_loop::begin(ctx, Some(condition), body, None)?;
    let lowered = super::region_loop::lower_loop(ctx, region, &mut |ctx| {
        super::cold_scoped(ctx, body, &[condition], |c| {
            lower_while_impl(c, condition, body)
        })
    });
    super::region_loop::end(ctx, region);
    lowered
}

fn lower_while_impl(ctx: &mut FnCtx<'_>, condition: &perry_hir::Expr, body: &[Stmt]) -> Result<()> {
    crate::expr::loop_carried::enter(ctx, Some(condition), None, body);
    let cond_idx = ctx.new_block("while.cond");
    let body_idx = ctx.new_block("while.body");
    let exit_idx = ctx.new_block("while.exit");

    let cond_label = ctx.block_label(cond_idx);
    let body_label = ctx.block_label(body_idx);
    let exit_label = ctx.block_label(exit_idx);

    // R-POLL-AT-CALL: one poll in a latch block every iteration passes
    // (`continue` included); when it fires it leaves the loop through the
    // re-entry block in front of the condition.
    let reenter_idx = ctx.new_block("while.reenter");
    let latch_idx = ctx.new_block("while.latch");
    let reenter_label = ctx.block_label(reenter_idx);
    let continue_label = ctx.block_label(latch_idx);
    ctx.block().br(&reenter_label);
    ctx.current_block = reenter_idx;
    ctx.block().br(&cond_label);

    ctx.current_block = cond_idx;
    let i1 = lower_test(ctx, condition)?;
    // R-LOOP-NOPOLL-STRIDE: only inside a while loop's call-free copy.
    if !super::safepoint::emit_stride_test(ctx, &i1, &body_label, &exit_label) {
        ctx.block().cond_br(&i1, &body_label, &exit_label);
    }

    // `continue` jumps to the latch, which holds the iteration's poll.
    ctx.loop_targets
        .push((continue_label.clone(), exit_label.clone(), ctx.try_depth));
    let loop_proof_scope_id = ctx.next_loop_proof_scope_id();

    // Consume pending label (from enclosing Stmt::Labeled).
    let consumed_labels = super::take_loop_labels(ctx, body);
    let previous_region_id = ctx.active_region_id.clone();
    for lbl in &consumed_labels {
        ctx.label_targets.insert(
            lbl.clone(),
            (continue_label.clone(), exit_label.clone(), ctx.try_depth),
        );
    }
    if let Some(lbl) = consumed_labels.last() {
        ctx.active_region_id = Some(ctx.region_id_for_label(lbl));
    }

    if let Some(fact) = crate::expr::while_condition_range_fact(ctx, condition, loop_proof_scope_id)
    {
        ctx.int_range_facts.push(fact);
    }
    let mut guarded =
        crate::expr::guarded_buffer_indices_for_condition(ctx, condition, loop_proof_scope_id);
    guarded.retain(|fact| !stmts_mutate_local(body, fact.index_local_id));
    ctx.guarded_buffer_index_pairs.extend(guarded);

    ctx.current_block = body_idx;
    lower_stmts(ctx, body)?;
    clear_loop_body_shadow_slots(ctx, body);
    // Issue #74: see lower_for for rationale.
    if !ctx.block().is_terminated() && body_needs_asm_barrier(body) {
        ctx.block().asm_sideeffect_barrier();
    }
    if !ctx.block().is_terminated() {
        ctx.block().br(&continue_label);
    }
    ctx.current_block = latch_idx;
    super::safepoint::emit_gc_loop_latch_safepoint(ctx, body, &[condition], &reenter_label);
    if !ctx.block().is_terminated() {
        let latch_tag = crate::inst::LoopTag::for_loop(
            consumed_labels
                .last()
                .map(|lbl| ctx.region_id_for_label(lbl)),
            false,
        );
        ctx.block().br_latch(&cond_label, latch_tag);
    }
    ctx.active_region_id = previous_region_id;

    ctx.loop_targets.pop();
    ctx.guarded_buffer_index_pairs
        .retain(|fact| fact.scope_id != loop_proof_scope_id);
    ctx.int_range_facts
        .retain(|fact| fact.scope_id != loop_proof_scope_id);

    ctx.current_block = exit_idx;
    Ok(())
}

/// `do { body } while (cond)` — body runs at least once. Same blocks as
/// `while`, but the initial branch goes to body, not cond.
pub(crate) fn lower_do_while(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    condition: &perry_hir::Expr,
) -> Result<()> {
    crate::expr::loop_carried::enter(ctx, Some(condition), None, body);
    let based = super::field_base::begin(ctx, None, &[condition], body)?;
    if crate::expr::rest_elems::in_loop(ctx, &[condition], body) {
        let lowered = super::cold_scoped(ctx, body, &[condition], |c| {
            lower_do_while_impl(c, body, condition)
        });
        super::field_base::end(ctx, based);
        return lowered;
    }
    let region = super::region_loop::begin(ctx, Some(condition), body, None);
    let lowered = region.and_then(|region| {
        let lowered = super::region_loop::lower_loop(ctx, region, &mut |ctx| {
            super::cold_scoped(ctx, body, &[condition], |c| {
                lower_do_while_impl(c, body, condition)
            })
        });
        super::region_loop::end(ctx, region);
        lowered
    });
    super::field_base::end(ctx, based);
    lowered
}

fn lower_do_while_impl(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    condition: &perry_hir::Expr,
) -> Result<()> {
    crate::expr::loop_carried::enter(ctx, Some(condition), None, body);
    let body_idx = ctx.new_block("dowhile.body");
    let cond_idx = ctx.new_block("dowhile.cond");
    let exit_idx = ctx.new_block("dowhile.exit");

    let body_label = ctx.block_label(body_idx);
    let cond_label = ctx.block_label(cond_idx);
    let exit_label = ctx.block_label(exit_idx);

    ctx.block().br(&body_label);

    // Push break/continue targets BEFORE compiling the body so nested
    // break/continue see them.
    ctx.loop_targets
        .push((cond_label.clone(), exit_label.clone(), ctx.try_depth));

    // Consume pending label (from enclosing Stmt::Labeled).
    let consumed_labels = super::take_loop_labels(ctx, body);
    let previous_region_id = ctx.active_region_id.clone();
    for lbl in &consumed_labels {
        ctx.label_targets.insert(
            lbl.clone(),
            (cond_label.clone(), exit_label.clone(), ctx.try_depth),
        );
    }
    if let Some(lbl) = consumed_labels.last() {
        ctx.active_region_id = Some(ctx.region_id_for_label(lbl));
    }

    ctx.current_block = body_idx;
    lower_stmts(ctx, body)?;
    clear_loop_body_shadow_slots(ctx, body);
    // Issue #74: see lower_for for rationale.
    if !ctx.block().is_terminated() && body_needs_asm_barrier(body) {
        ctx.block().asm_sideeffect_barrier();
    }
    if !ctx.block().is_terminated() {
        emit_gc_loop_safepoint(ctx, body, &[]);
        ctx.block().br(&cond_label);
    }

    ctx.current_block = cond_idx;
    let i1 = lower_test(ctx, condition)?;
    emit_gc_loop_safepoint(ctx, &[], &[condition]);
    let latch_tag = crate::inst::LoopTag::for_loop(
        consumed_labels
            .last()
            .map(|lbl| ctx.region_id_for_label(lbl)),
        false,
    );
    ctx.block()
        .cond_br_latch(&i1, &body_label, &exit_label, latch_tag);
    ctx.active_region_id = previous_region_id;

    ctx.loop_targets.pop();

    ctx.current_block = exit_idx;
    Ok(())
}
