//! Statement codegen — Phase 2.
//!
//! Supports: Expr, Return(Some|None), If (with/without else), Let. Enough
//! for a recursive fibonacci function plus `console.log(fibonacci(N))` at
//! top level. Loops and Date.now land in Phase 2.1.

use crate::expr::record_value::ValueRecord;
use anyhow::{Result, anyhow, bail};
use perry_hir::Stmt;

use crate::expr::{FnCtx, lower_expr, lower_expr_value, materialize_js_value};
use crate::native_value::{LoweredValue, MaterializationReason};
use crate::types::DOUBLE;

mod array_pattern;
pub(crate) mod walk_end;
#[cfg(test)]
mod walk_end_tests;
pub(crate) use array_pattern::{binds_elements_directly, is_private};
#[cfg(test)]
mod array_pattern_tests;
pub(crate) mod binding_cell;
#[cfg(test)]
mod binding_cell_tests;
#[cfg(test)]
mod boxed_continuation_tests;
pub(crate) mod boxed_frame_release;
#[cfg(test)]
mod boxed_frame_release_tests;
mod boxed_local_init;
#[cfg(test)]
mod boxed_slot_no_root_tests;
mod byte_view_loop;
#[cfg(test)]
mod class_field_loop_tests;
mod class_first_loop;
#[cfg(test)]
mod compound_alias_fold_tests;
mod const_array_walk;
#[cfg(test)]
mod const_array_walk_tests;
#[cfg(test)]
mod constant_loop_read_tests;
#[cfg(test)]
mod contents_stable_ir_tests;
mod counter_range;
pub(crate) mod eh_actions;
mod element_shape_carried;
mod element_shape_loop;
#[cfg(test)]
mod element_shape_loop_tests;
mod element_shape_native;
pub(crate) mod field_base;
#[cfg(test)]
mod field_base_tests;
pub(crate) mod fn_base;
#[cfg(test)]
mod fn_base_tests;
mod held_len;
mod if_stmt;
pub(crate) mod indexed_owner_loop;
mod iterator_record;
#[cfg(test)]
mod known_value_tests;
mod let_buffer_views;
mod let_object_facts;
mod let_scalar_new;
#[cfg(test)]
mod let_scalar_new_locals_tests;
#[cfg(test)]
mod let_scalar_new_param_tests;
mod let_stmt;
mod let_stmt_facts;
#[cfg(test)]
mod let_stmt_var_redeclare_tests;
mod loops;
pub(crate) use crate::expr::index_get::descriptor_read;
pub(crate) use crate::expr::index_get::descriptor_read::scoped as cold_scoped;
pub(crate) use loops::bounded_poll;
pub(crate) use loops::create_poll_refreshed_receiver_cache;
pub(crate) use loops::this_field_fast_off;
pub(crate) use loops::{NopollPrivate, block_successors};
mod int_lane_loop;
#[cfg(test)]
mod int_lane_loop_tests;
mod masked_window_region;
mod number_local_loop;
pub(crate) use number_local_loop::numeric_callbacks;
#[cfg(test)]
mod number_local_loop_tests;
#[cfg(test)]
mod numeric_callback_contract_tests;
#[cfg(test)]
mod packed_range_global_cache_rooting_tests;
#[cfg(test)]
mod prealloc_module_global_tests;
#[cfg(test)]
mod prealloc_tdz_path_tests;
#[cfg(test)]
mod range_loop_dense_store_tests;
pub(crate) mod region_loop;
pub(crate) mod stable_packed_accumulator;
pub(crate) mod stable_packed_loop;
#[cfg(all(test, feature = "llvm-inprocess"))]
mod stable_packed_loop_tests;
mod stable_packed_typed_array;
mod string_length_loop;
mod switch_stmt;
pub(crate) mod try_stmt;
mod unused_expr;
mod versioned_indexed_loop;
mod wasm_eh;

pub(crate) use if_stmt::lower_if;
pub(crate) use let_stmt::lower_let;
pub(crate) use loops::{emit_js_value_is_number, lower_do_while, lower_for, lower_while};
pub(crate) use switch_stmt::lower_switch;
pub(crate) use try_stmt::{emit_throw, lower_try};

pub(crate) fn record_boxed_slot_js_value_bits(
    ctx: &mut FnCtx<'_>,
    local_id: u32,
    box_ptr: &str,
    consumer: &'static str,
) {
    let lowered = LoweredValue::js_value_bits(box_ptr);
    ctx.record_lowered_value(
        "BoxedLocalSlot",
        Some(local_id),
        consumer,
        &lowered,
        ValueRecord {
            bounds_state: None,
            alias_state: None,
            materialization_reason: None,
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec!["raw_box_pointer_carried_as_i64".to_string()],
        },
    );
}

/// Lower a sequence of statements into the current block of `ctx`. If any
/// statement splits control flow, `ctx.current_block` is updated to the
/// "fall-through" block after the split.
pub(crate) fn lower_stmts(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) -> Result<()> {
    crate::expr::ta_element_read::prepare_loop_accesses(ctx, stmts);
    // Step 4b: a loop / body region's body lowers as F-body + G-body.
    if let Some(idx) = region_loop::pending_for(ctx, stmts) {
        return region_loop::lower_split(ctx, stmts, idx, lower_region_list);
    }
    lower_stmts_inner(ctx, stmts, false)
}

/// The split's own list lowering: never re-enters the region hook.
fn lower_region_list(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) -> Result<()> {
    lower_stmts_inner(ctx, stmts, false)
}

/// Lower a user function's top-level statement list and apply the conservative
/// shadow-slot clear plan computed for that exact list. Nested statement lists
/// use `lower_stmts`, so this slice never clears inside loop/branch bodies.
pub(crate) fn lower_top_level_stmts(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) -> Result<()> {
    lower_stmts_inner(ctx, stmts, true)
}

pub(crate) fn lower_async_rejecting_stmts(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) -> Result<()> {
    lower_async_rejecting_stmts_inner(ctx, stmts, false)
}

pub(crate) fn lower_async_rejecting_top_level_stmts(
    ctx: &mut FnCtx<'_>,
    stmts: &[Stmt],
) -> Result<()> {
    lower_async_rejecting_stmts_inner(ctx, stmts, true)
}

fn lower_async_rejecting_stmts_inner(
    ctx: &mut FnCtx<'_>,
    stmts: &[Stmt],
    emit_shadow_clears: bool,
) -> Result<()> {
    use crate::types::I64;

    // Direct async functions that were not rewritten into generator state
    // machines still need the ECMAScript async boundary: any abrupt
    // completion before the first await rejects the returned Promise instead
    // of escaping as a host exception.
    let body_idx = ctx.new_block("async.body");
    let catch_idx = ctx.new_block("async.catch");
    let merge_idx = ctx.new_block("async.merge");

    let body_label = ctx.block_label(body_idx);
    let catch_label = ctx.block_label(catch_idx);
    let merge_label = ctx.block_label(merge_idx);

    // Handler dispatch — shared with `lower_try` so the per-triple shape
    // (Itanium landing pad vs SEH funclet) is decided in exactly one place.
    // The landing pad reads no locals; the unwind edges keep SSA values live
    // where LLVM's ordinary EH liveness says so.
    let life_depth = crate::verify_facts::life_measure::try_depth(ctx);
    let scope = try_stmt::emit_eh_dispatch(ctx, &catch_label, &body_label);

    ctx.current_block = body_idx;
    ctx.try_depth += 1;
    ctx.func.push_eh_scope_entry(scope);
    lower_stmts_inner(ctx, stmts, emit_shadow_clears)?;
    ctx.func.pop_eh_scope();
    ctx.try_depth -= 1;
    if !ctx.block().is_terminated() {
        try_stmt::emit_try_end(ctx);
        ctx.block().br(&merge_label);
    }

    ctx.current_block = catch_idx;
    try_stmt::emit_try_end(ctx);
    crate::verify_facts::life_measure::caught(ctx, &life_depth);
    let exc = ctx.block().call(DOUBLE, "js_get_exception", &[]);
    let handle = ctx
        .block()
        .call(I64, "js_promise_rejected", &[(DOUBLE, &exc)]);
    ctx.block().call_void("js_clear_exception", &[]);
    let boxed = crate::expr::nanbox_pointer_inline_pub(ctx.block(), &handle);
    ctx.block().ret(DOUBLE, &boxed);

    ctx.current_block = merge_idx;
    Ok(())
}

/// #11759 (c′): one copy of a function body's versioned tail
/// (`class_first_loop::try_lower_versioned_tail`). It never versions again on
/// its own first statement.
fn lower_stmts_versioned_tail(
    ctx: &mut FnCtx<'_>,
    stmts: &[Stmt],
    emit_shadow_clears: bool,
) -> Result<()> {
    lower_stmts_from(ctx, stmts, emit_shadow_clears, false)
}

fn lower_stmts_inner(ctx: &mut FnCtx<'_>, stmts: &[Stmt], emit_shadow_clears: bool) -> Result<()> {
    crate::expr::ta_element_read::prepare_loop_accesses(ctx, stmts);
    lower_stmts_from(ctx, stmts, emit_shadow_clears, emit_shadow_clears)
}

fn lower_stmts_from(
    ctx: &mut FnCtx<'_>,
    stmts: &[Stmt],
    emit_shadow_clears: bool,
    version_tails: bool,
) -> Result<()> {
    // The list's frame of cell roots its direct statements initialize
    // (`binding_cell::ReadyCellRoots`).
    ctx.ready_cell_roots.push_list();
    ctx.initialized_lets.ready.push_list();
    crate::verify_facts::life::list_begin(ctx, stmts);
    crate::verify_facts::life_measure::list_begin(ctx, stmts);
    let iom = crate::expr::int_or_miss::list_enter(ctx, stmts);
    let nonnegative = ctx.nonnegative_integer_locals.clone();
    let starts = std::mem::take(&mut ctx.nonnegative_integer_starts);
    let lowered = lower_stmts_list(ctx, stmts, emit_shadow_clears, version_tails);
    // The list may be one branch of several, not run at all, or be left in the
    // middle (`break`, a throw into `catch`): the code after it keeps only what
    // held in front of it and never ended in it. What ended and started again
    // is among the starts.
    let started = std::mem::replace(&mut ctx.nonnegative_integer_starts, starts);
    ctx.nonnegative_integer_locals
        .retain(|id| nonnegative.contains(id) && !started.contains(id));
    crate::expr::int_or_miss::list_exit(ctx, iom);
    crate::verify_facts::life::list_end(ctx, stmts, lowered.is_ok());
    crate::verify_facts::life_measure::list_end(ctx, stmts, lowered.is_ok());
    // N2: a function-level base installed in this lowering of the list ends
    // with it.
    fn_base::end_list(ctx, stmts);
    // A class-guard run never outlives its statement list.
    crate::expr::class_guard_memo::close(ctx);
    crate::expr::map_entry_fusion::close_list(ctx, stmts);
    end_var_proofs(ctx, stmts);
    let_buffer_views::end_views_of_only_stores(ctx, stmts);
    ctx.ready_cell_roots.pop_list();
    ctx.initialized_lets.ready.pop_list();
    lowered
}

/// `stmts` is lowered: what its declarators prove about a `var` that a read
/// outside the list can see without them ends here.
fn end_var_proofs(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) {
    if ctx.var_proof_scopes.is_empty() {
        return;
    }
    for id in crate::collectors::var_proof_scope::declared_in_list(stmts) {
        if ctx.var_proof_scopes.contains_key(&id) {
            crate::expr::forget_var_proofs(ctx, id);
        }
    }
}

fn lower_stmts_list(
    ctx: &mut FnCtx<'_>,
    stmts: &[Stmt],
    emit_shadow_clears: bool,
    version_tails: bool,
) -> Result<()> {
    crate::array_record_stack::prepare(ctx, stmts);
    let mut i = 0;
    // Statements before this index had their closures born by one birth
    // table (`closure_births::try_lower_let_run`).
    let mut born_until = 0;
    // The declarations of this list that may hold a lane pair (R-U8-ARITH).
    let mut lane_lets = Vec::new();
    let mut exact_lets = Vec::new();
    while i < stmts.len() {
        // N2: the held suffix of a method body starts here.
        fn_base::at_stmt(ctx, stmts, i)?;
        ctx.ready_cell_roots.discard_notes();
        // A typed array this statement may expose is untrusted from here on,
        // and no run lowered as one unit may reach past the next statement
        // that may expose one (`let_buffer_views::late_exposure_limit`).
        let_buffer_views::distrust_views_the_stmt_may_expose(ctx, &stmts[i]);
        let limit = let_buffer_views::late_exposure_limit(ctx, stmts, i);
        // #11759 (c′): the rest of a function body after `let c = new C()`
        // through a repeatable class declaration's binding tests the
        // declaration's first evaluation once (`class_first_loop`).
        let born = i < born_until;
        if !born
            && version_tails
            && limit == stmts.len()
            && class_first_loop::try_lower_versioned_tail(ctx, &stmts[i..], i, emit_shadow_clears)?
        {
            crate::expr::u8_arith::end_lets(ctx, &lane_lets);
            crate::expr::exact_local::end_lets(ctx, &exact_lets);
            return Ok(());
        }
        // Channel-reduction fusion: detect a length-3-or-4 sequence of
        // `acc[c] += arr[idx + c] * k` accumulator updates and emit a
        // single `<4 x i32>` SIMD multiply-add. The canonical hot shape
        // is image_convolution's blur kernel inner body. Detection is
        // narrow (consecutive integer offsets, identical array, identical
        // factor, distinct integer-stable accumulators) so the fusion
        // won't fire on shapes like `r += a[i]*k1; g += a[i]*k2;`
        // (different factors) or `acc += a[i]*k1; acc += a[i+1]*k2;`
        // (same accumulator).
        //
        // The fusion only fires when the array has a `buffer_data_slot`
        // entry — without the pre-computed data ptr we'd have to derive
        // it inline, which costs the same as the scalar Uint8ArrayGet
        // and gives up the win.
        // Skip the manual `<4 x i32>` channel reduction in functions whose
        // body was expanded by `perry_transform::unroll_static_loops`.
        // After the unroll, `KERNEL[ky+2][kx+2]` constant-folds to integer
        // literals and LLVM has enough info to (a) replace mul-by-1 with
        // no-op, (b) replace mul-by-power-of-2 with a shift, (c) choose
        // its own vectorization shape across the 25-chunk unrolled body.
        // Forcing `<4 x i32>` per chunk pre-commits to a vectorization
        // that fights all three. Image_convolution measured 350-360 ms
        // with manual SIMD vs 310-320 ms without (post-unroll) — a -50 ms
        // savings on the canonical workload.
        //
        // Pre-unroll (no constant-foldable k), the manual reduction is
        // still a 10 ms win (817c4b56) so we keep it as the default
        // fallback for non-unrolled functions.
        if !born
            && !ctx.was_unrolled
            && let Some(reduction) =
                crate::expr::try_match_channel_reduction(&stmts[..limit], i, ctx.integer_locals)
            && ctx.buffer_data_slots.contains_key(&reduction.array_id)
        {
            crate::expr::lower_channel_reduction(
                ctx,
                &reduction,
                &stmts[i..i + reduction.acc_ids.len()],
            )?;
            let last_lowered_idx = i + reduction.acc_ids.len() - 1;
            i += reduction.acc_ids.len();
            if emit_shadow_clears && !ctx.block().is_terminated() {
                emit_shadow_clears_after_stmt(ctx, last_lowered_idx);
            }
            if ctx.block().is_terminated() {
                break;
            }
            continue;
        }
        // #6750 follow-up: masked-window versioning for straight-line runs
        // of scalar statements (bcryptjs ships `_encipher` fully unrolled —
        // ~130 consecutive `S[l >>> 24]`-shaped reads with no loop for the
        // range-loop tiers to version). Probes the accessed arrays once at
        // region entry and branches into a fast copy whose masked reads are
        // bare inline loads; consumes the whole region on a match.
        // I32 at rest: the region's fast copy reads element words raw.
        let rest = crate::expr::rest_elems::in_loop(ctx, &[], &stmts[i..limit]);
        if let Some(region) = (!born && !rest)
            .then(|| masked_window_region::try_match_masked_window_region(ctx, &stmts[i..limit]))
            .flatten()
        {
            let end = i + region.len;
            masked_window_region::lower_masked_window_region(
                ctx,
                &stmts[i..end],
                i,
                emit_shadow_clears,
                &region,
            )?;
            i = end;
            if ctx.block().is_terminated() {
                break;
            }
            continue;
        }
        // Decision 69: a straight-line run of typed-array view accesses (an
        // unrolled loop) proves its indices against the length once, at its
        // top, like a loop region does per loop.

        if !born && let Some(len) = array_pattern::try_lower(ctx, &stmts[i..limit])? {
            walk_end::pattern(ctx);
            if emit_shadow_clears && !ctx.block().is_terminated() {
                for lowered in i..i + len {
                    emit_shadow_clears_after_stmt(ctx, lowered);
                }
            }
            i += len;
            continue;
        }
        // A run of closure declarations bound in scope slots is born from one
        // table; each declaration is then lowered as usual, minus its birth.
        if !born {
            born_until = i + crate::closure_births::try_lower_let_run(ctx, &stmts[i..limit])?;
        }
        if i < born_until
            && let Stmt::Let { id, .. } = &stmts[i]
        {
            ctx.born_let = Some(*id);
        }
        crate::expr::class_guard_memo::before_stmt(ctx, stmts, i);
        crate::expr::map_entry_fusion::before_stmt(ctx, stmts, i);
        crate::layout_desc::create_families::before_stmt(ctx, stmts, i);
        let lane_let = crate::expr::u8_arith::lane_only_let(stmts, i);
        ctx.u8_lane_let = lane_let;
        let lowered = lower_stmt(ctx, &stmts[i]);
        ctx.u8_lane_let = None;
        lane_lets.extend(lane_let);
        if let Stmt::Let { id, .. } = &stmts[i]
            && ctx.exact_lane_locals.contains_key(id)
            && !exact_lets.contains(id)
        {
            exact_lets.push(*id);
        }
        crate::layout_desc::create_families::after_stmt(ctx);
        crate::expr::class_guard_memo::after_stmt(ctx);
        crate::expr::map_entry_fusion::after_stmt(ctx, stmts, i);
        lowered?;
        let_buffer_views::start_view_at_only_store(ctx, stmts, i)?;
        if let Some(id) = ctx.born_let.take() {
            anyhow::bail!("closure birth table: declaration of local {id} was not lowered as born");
        }
        let declared = binding_cell::declared_cell_roots(ctx, &stmts[i]);
        ctx.ready_cell_roots.settle(declared);
        if let Stmt::Let {
            id, init: Some(_), ..
        } = &stmts[i]
        {
            ctx.initialized_lets.ready.note_stored(*id);
            ctx.initialized_lets.ready.settle([*id]);
            if let Some(flag) = ctx.initialized_lets.flags.get(id).cloned()
                && !ctx.block().is_terminated()
            {
                ctx.block().store(crate::types::I1, "true", &flag);
            }
        }
        if let [Stmt::Let { id, .. }, next, ..] = &stmts[i..]
            && indexed_owner_loop::is_var_head(&stmts[i], next)
        {
            ctx.var_heads.insert(*id);
        }
        region_loop::after_stmt(ctx, &stmts[i]);
        // Representation-selection Phase 2: a TOP-LEVEL `Stmt::Let` of a
        // pre-pass-proven typed-array binding makes the binding "ready" — the
        // dominance mirror of the collector's sequential judgment. Later call
        // sites (at any nesting below later top-level statements, but never
        // inside closures, which get their own empty set) may then match the
        // binding against a `TaPtr` slot. Nested Lets never insert.
        if emit_shadow_clears
            && let Stmt::Let { id, .. } = &stmts[i]
            && ctx.spec_ta_bindings.contains_key(id)
        {
            ctx.spec_ta_ready.insert(*id);
        }
        // If an earlier statement already terminated the current block
        // (e.g. return in a straight-line sequence), any following statement
        // would emit dead code. Anvil silently drops these at the block
        // level; we do the same here to avoid tripping LLVM's verifier.
        if ctx.block().is_terminated() {
            break;
        }
        if emit_shadow_clears {
            emit_shadow_clears_after_stmt(ctx, i);
            if ctx.block().is_terminated() {
                break;
            }
        }
        i += 1;
    }
    crate::expr::u8_arith::end_lets(ctx, &lane_lets);
    crate::expr::exact_local::end_lets(ctx, &exact_lets);
    Ok(())
}

pub(crate) fn emit_shadow_clears_after_stmt(ctx: &mut FnCtx<'_>, stmt_idx: usize) {
    let Some(slots) = ctx.shadow_slot_clears_after_stmt.get(&stmt_idx).cloned() else {
        return;
    };
    emit_shadow_slot_clears(ctx, &slots);
}

pub(crate) fn emit_shadow_slot_clears(ctx: &mut FnCtx<'_>, slots: &[u32]) {
    for &slot_idx in slots {
        crate::expr::emit_shadow_slot_clear(ctx, slot_idx);
    }
}

fn lower_return_expr(ctx: &mut FnCtx<'_>, expr: &perry_hir::Expr) -> Result<String> {
    if let Some(lowered) = lower_expr_value(ctx, expr)? {
        return Ok(materialize_js_value(
            ctx,
            lowered,
            MaterializationReason::ReturnAbi,
        ));
    }
    lower_expr(ctx, expr)
}

pub(crate) fn lower_stmt(ctx: &mut FnCtx<'_>, stmt: &Stmt) -> Result<()> {
    walk_end::around(ctx, stmt, lower_stmt_unmarked)
}

fn lower_stmt_unmarked(ctx: &mut FnCtx<'_>, stmt: &Stmt) -> Result<()> {
    if let Some(border) = perry_hir::CopiedFrame::of(stmt) {
        match border {
            perry_hir::CopiedFrame::Start(func) => {
                let symbol = ctx.func_names.get(&func).cloned().ok_or_else(|| {
                    anyhow::anyhow!("statements copied from function {func}, which has no symbol")
                })?;
                ctx.func.enter_copied_frame(&symbol);
            }
            perry_hir::CopiedFrame::End => ctx.func.leave_copied_frame(),
            perry_hir::CopiedFrame::Emptied => {
                ctx.block().call_void("llvm.trap", &[]);
                ctx.block().unreachable();
            }
        }
        return Ok(());
    }
    // A receiver run is straight-line code; it never enters or
    // leaves a branch, a loop or a handler.
    let straight = matches!(stmt, Stmt::Expr(_) | Stmt::Let { .. } | Stmt::Return(_, _));
    if !straight {
        crate::expr::layout_read::end_run(ctx);
    }
    let held = matches!(
        stmt,
        Stmt::For { .. } | Stmt::While { .. } | Stmt::DoWhile { .. }
    ) && crate::expr::ta_hold::enter_loop(ctx, stmt);
    let starts = match stmt {
        Stmt::Expr(expr) => crate::expr::starts_nonnegative(ctx, expr),
        _ => None,
    };
    crate::codegen::helpers::forget_entry_callees(ctx, stmt);
    let lowered = lower_stmt_family(ctx, stmt);
    if let Some(id) = starts {
        crate::expr::start_nonnegative(ctx, id);
    }
    if held {
        crate::expr::ta_hold::exit_loop(ctx);
    }
    if lowered.is_ok() {
        crate::expr::ta_resolve::declared(ctx, stmt);
    }
    if !straight {
        crate::expr::layout_read::end_run(ctx);
    }
    lowered
}

fn lower_stmt_family(ctx: &mut FnCtx<'_>, stmt: &Stmt) -> Result<()> {
    // Object model step 2c: a constructor body's run of family stores ends
    // at any statement that is not a `this.k = v` store
    // (`expr::layout_read::family_run_plan`), on both sides of it: a store
    // nested in it (a branch, a loop body) starts its own run, which ends
    // with the statement.
    if is_this_key_store(stmt) {
        return lower_stmt_inner(ctx, stmt);
    }
    end_family_run(ctx);
    let lowered = lower_stmt_inner(ctx, stmt);
    end_family_run(ctx);
    lowered
}

fn end_family_run(ctx: &mut FnCtx<'_>) {
    if let Some(body) = ctx.inline_ctor_return.last_mut() {
        body.family_run = None;
    }
    ctx.fn_ctor_run = None;
}

fn lower_stmt_inner(ctx: &mut FnCtx<'_>, stmt: &Stmt) -> Result<()> {
    // A typed array exposed by this statement is untrusted from here on.
    let_buffer_views::distrust_views_the_stmt_may_expose(ctx, stmt);
    // #11759 (c′): a loop holding first-evaluation guards on a binding it
    // cannot rebind tests once, before the loop.
    if matches!(
        stmt,
        Stmt::For { .. } | Stmt::While { .. } | Stmt::DoWhile { .. }
    ) && class_first_loop::try_lower_versioned_loop(ctx, stmt)?
    {
        return Ok(());
    }
    match stmt {
        Stmt::Expr(e) => {
            // The protocol step already published the record's output. Only
            // the indexed representation needs a transfer here; avoid loading
            // and republishing the same GC edge on every override step.
            if let perry_hir::Expr::LocalSet(id, value) = e
                && let perry_hir::Expr::NativeMethodCall {
                    module,
                    method,
                    args,
                    ..
                } = value.as_ref()
                && module == "__perry_runtime"
                && method == "arrayRecordForValue"
                && args.len() == 3
                && matches!(args[1], perry_hir::Expr::LocalGet(output) if output == *id)
            {
                if crate::array_record_stack::has_fused_value(ctx, *id) {
                    return Ok(());
                }
                return lower_if(
                    ctx,
                    &perry_hir::Expr::Compare {
                        byte_offset: 0, /*HPOS*/
                        op: perry_hir::CompareOp::Eq,
                        left: Box::new(args[0].clone()),
                        right: Box::new(perry_hir::Expr::Bool(false)),
                    },
                    &[Stmt::Expr(perry_hir::Expr::LocalSet(
                        *id,
                        Box::new(args[2].clone()),
                    ))],
                    None,
                );
            }
            // #10185: the element-shape fast clone's carried-index statements
            // (the recurrence and its trailing write-back) are lowered
            // VIRTUALLY, exactly like the `Let` bindings in `let_stmt.rs` —
            // the generic lowering of `c = (c * 17 + 7) % length` is an
            // `frem` libcall, and a call inside the clone DELETES it (#7690).
            // Outside a clone the fact vector is empty and this is a no-op.
            if element_shape_carried::lower_virtual_carried_stmt(ctx, e)? {
                return Ok(());
            }
            let prev_discard = ctx.discard_expr_value;
            ctx.discard_expr_value = true;
            // #7590: the non-leaking companion. `lower_expr` takes this at the
            // top of its dispatch, so only `e` itself sees it — an operand of
            // `e` (`sink(a.push(10))`) reads `false` and keeps its value.
            ctx.discard_this_expr = true;
            let result = lower_expr(ctx, e);
            ctx.discard_this_expr = false;
            ctx.discard_expr_value = prev_discard;
            let _ = result?;
            Ok(())
        }

        Stmt::Return(Some(e), _) => {
            // Inside an inlined constructor body, an explicit `return <value>`
            // applies spec return-override semantics and yields the `new`
            // expression's value — it must NOT emit a function-level `ret`
            // (that would terminate the ENCLOSING function, e.g. `main`).
            if let Some(target) = ctx.inline_ctor_return.last().cloned() {
                // Store the RAW returned value and branch to the construction
                // completion block. The spec return-override check (object? /
                // derived-primitive TypeError) is applied THERE, not here —
                // it must run as part of [[Construct]] completion, OUTSIDE any
                // `try` in the body, so `try { return 0; } catch {}` in a
                // derived ctor throws uncaught (the catch can't see it).
                let ret_val = lower_expr(ctx, e)?;
                ctx.block().store(DOUBLE, &ret_val, &target.result_slot);
                // Pop any open try frames before leaving the body (mirrors the
                // ordinary `return` path below).
                for _ in 0..ctx.try_depth {
                    try_stmt::emit_try_end(ctx);
                }
                ctx.block().br(&target.after_label);
                return Ok(());
            }
            // VR-3b: a record `$sig` returns its result lanes.
            if let Some(r) = ctx.sig_record_return {
                return crate::codegen::record_sig::lower_return(ctx, r, Some(e));
            }
            let v = lower_return_expr(ctx, e)?;
            let v = crate::verify_facts::life::at_return(ctx, v)?;
            let v = crate::verify_facts::life_measure::at_return(ctx, v)?;
            // Phase E: async functions wrap their return value in
            // js_async_fn_result so callers can await the result. Unlike
            // js_promise_resolved (whose Promise.resolve(p) === p identity
            // is spec for Promise.resolve only), an async fn returning a
            // promise must produce a FRESH promise that adopts the inner
            // via the two-tick thenable job (V8 microtask-hop parity).
            let final_v = if ctx.is_async_fn {
                let blk = ctx.block();
                let handle = blk.call(crate::types::I64, "js_async_fn_result", &[(DOUBLE, &v)]);
                crate::expr::nanbox_pointer_inline_pub(blk, &handle)
            } else {
                v
            };
            // Pop any currently-open try frames before returning so WASI's
            // setjmp handler stack stays balanced (a landing-pad `try` on
            // native targets has nothing to pop; `emit_try_end` emits
            // nothing there).
            for _ in 0..ctx.try_depth {
                try_stmt::emit_try_end(ctx);
            }
            if ctx.shared_super_scope_active {
                ctx.block().call_void("js_derived_super_scope_pop", &[]);
            }
            crate::expr::private_resume_frame::write_out_kind(ctx)?;
            crate::expr::resume_locals::write_back(ctx)?;
            if let Some(rep) = ctx.sig_return {
                // P2: a typed entry returns in its signature's `ret`.
                crate::codegen::signature_entry::witness_return(ctx, rep, &final_v);
                if rep == crate::codegen::FactsRep::I32 {
                    let raw = ctx.block().fptosi(DOUBLE, &final_v, crate::types::I32);
                    ctx.block().ret(crate::types::I32, &raw);
                    return Ok(());
                }
            }
            ctx.block().ret(DOUBLE, &final_v);
            Ok(())
        }
        Stmt::Return(None, _) => {
            // Inside an inlined constructor body, a bare `return;` keeps the
            // implicit `this` and jumps to the shared after-block — never a
            // function-level `ret`. Leaving the result slot untouched is what
            // expresses that: it holds `undefined`, and the construction
            // completion's `js_ctor_return_override` maps `undefined` to the
            // re-read `this` (#7154 — the slot is a plain alloca the collector
            // does not rewrite, so it must never carry an instance address).
            if let Some(target) = ctx.inline_ctor_return.last().cloned() {
                for _ in 0..ctx.try_depth {
                    try_stmt::emit_try_end(ctx);
                }
                ctx.block().br(&target.after_label);
                return Ok(());
            }
            // VR-3b: `return;` of a record `$sig` is the absent
            // record.
            if let Some(r) = ctx.sig_record_return {
                return crate::codegen::record_sig::lower_return(ctx, r, None);
            }
            crate::verify_facts::life_measure::at_return(ctx, String::new())?;
            // Bare `return;` returns the NaN-boxed `undefined` value
            // (TAG_UNDEFINED). For async functions, wrap it in a
            // resolved promise.
            let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            if ctx.is_async_fn {
                let blk = ctx.block();
                let handle = blk.call(
                    crate::types::I64,
                    "js_promise_resolved",
                    &[(DOUBLE, &undef)],
                );
                let boxed = crate::expr::nanbox_pointer_inline_pub(blk, &handle);
                // Pop open try frames first (see above).
                for _ in 0..ctx.try_depth {
                    try_stmt::emit_try_end(ctx);
                }
                if ctx.shared_super_scope_active {
                    ctx.block().call_void("js_derived_super_scope_pop", &[]);
                }
                ctx.block().ret(DOUBLE, &boxed);
            } else {
                // Pop open try frames first (see above).
                for _ in 0..ctx.try_depth {
                    try_stmt::emit_try_end(ctx);
                }
                if ctx.shared_super_scope_active {
                    ctx.block().call_void("js_derived_super_scope_pop", &[]);
                }
                crate::expr::resume_locals::write_back(ctx)?;
                if ctx.sig_return == Some(crate::codegen::FactsRep::I32) {
                    // The facts prove no `return;` completes an I32 entry.
                    crate::codegen::signature_entry::witness_return(
                        ctx,
                        crate::codegen::FactsRep::I32,
                        &undef,
                    );
                    ctx.block().unreachable();
                    return Ok(());
                }
                ctx.block().ret(DOUBLE, &undef);
            }
            Ok(())
        }

        Stmt::Let {
            id,
            name,
            init,
            ty,
            mutable,
            ..
        } => {
            if !*mutable
                && init
                    .as_ref()
                    .is_some_and(|init| crate::expr::typed_element::yields_element(ctx, init))
            {
                ctx.typed_element_locals.insert(*id);
            }
            // A binding a later loop pushes into births its `[]` with the
            // larger append reserve (`collectors::loop_pushed_arrays`). The
            // flag is taken by that birth; clear it if another path bound
            // the value without one.
            ctx.pushed_array_birth = if matches!(init, Some(perry_hir::Expr::Array(elems, _)) if elems.is_empty())
            {
                crate::expr::inline_birth::list_slots(ctx, *id)
            } else {
                0
            };
            let snap_frame = crate::expr::snap_env_site::enter_let(ctx, *id, init.as_ref());
            crate::expr::int_twin::enter_let(ctx, *id, init.as_ref());
            let lowered = lower_let(ctx, *id, name, init.as_ref(), ty, *mutable);
            if ctx.var_proof_scopes.get(id)
                == Some(&crate::collectors::var_proof_scope::ProofScope::Nowhere)
            {
                crate::expr::forget_var_proofs(ctx, *id);
            }
            crate::expr::int_twin::exit_let(ctx, *id);
            ctx.snap_lowering = snap_frame;
            ctx.pushed_array_birth = 0;
            lowered?;
            // A `charCodeAt` cursor follows this binding's new string.
            crate::lower_string_method::reset_utf16_cursor(ctx, *id);
            // A `const` the body uses as a bitwise operand: its ToInt32 once;
            // as an arithmetic operand: its ToNumber once.
            if !*mutable && init.is_some() {
                crate::expr::int32_shadow::materialize(ctx, *id)?;
                crate::expr::number_shadow::materialize(ctx, *id)?;
            }
            // Object model step 1: a family prototype's birth.
            crate::layout_desc::create_families::lower_binding(ctx, *id)?;
            // Without an initializer the value comes with a later store
            // (`bind_lowered_value_to_local`), and a plan publishes once.
            if init.is_some() {
                crate::codegen::global_transfer::emit_publish(ctx, *id);
            }
            if ctx.suffix_cursor_locals.contains(id) {
                crate::expr::suffix_cursor::initialize(ctx, *id);
            }
            Ok(())
        }

        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => lower_if(ctx, condition, then_branch, else_branch.as_deref()),

        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            let polls = loops::bounded_poll::begin(
                ctx,
                loops::bounded_poll::Loop::For {
                    condition: condition.as_ref(),
                    update: update.as_ref(),
                    body,
                },
            );
            let lowered = lower_for(
                ctx,
                init.as_deref(),
                condition.as_ref(),
                update.as_ref(),
                body,
            );
            crate::verify_facts::life_measure::iteration(ctx, body);
            loops::bounded_poll::end(ctx, polls);
            lowered
        }

        // `while (cond) { body }` — same CFG as for-loop without init/update.
        Stmt::While { condition, body } => {
            let polls = loops::bounded_poll::begin(
                ctx,
                loops::bounded_poll::Loop::While { condition, body },
            );
            let lowered = lower_while(ctx, condition, body);
            crate::verify_facts::life_measure::iteration(ctx, body);
            loops::bounded_poll::end(ctx, polls);
            lowered
        }

        // `do { body } while (cond)` — body runs at least once, then cond.
        Stmt::DoWhile { body, condition } => {
            let polls = loops::bounded_poll::begin(
                ctx,
                loops::bounded_poll::Loop::DoWhile { body, condition },
            );
            let lowered = lower_do_while(ctx, body, condition);
            crate::verify_facts::life_measure::iteration(ctx, body);
            loops::bounded_poll::end(ctx, polls);
            lowered
        }

        // `break;` — branch to the innermost loop's exit block. The
        // current block becomes terminated; subsequent statements in
        // the same scope are dead code and `lower_stmts` skips them.
        Stmt::Break => {
            let (break_label, target_depth) = ctx
                .loop_targets
                .last()
                .map(|(_c, b, d)| (b.clone(), *d))
                .ok_or_else(|| anyhow!("break statement outside any loop"))?;
            let exit = ctx.loop_targets.len().checked_sub(1);
            crate::verify_facts::life::at_exit(ctx, exit);
            // Pop any `try` frames this break jumps OUT of so WASI's setjmp
            // handler stack stays balanced. The loop recorded the try_depth
            // at its entry; any frames opened since (the difference) are
            // escaped by the branch and must be closed first (mirrors
            // Stmt::Return).
            for _ in target_depth..ctx.try_depth {
                try_stmt::emit_try_end(ctx);
            }
            ctx.block().br(&break_label);
            Ok(())
        }

        // `continue;` — branch to the innermost loop's continue target
        // (which is the update block for `for`, the cond block for
        // `while`/`do-while`).
        Stmt::Continue => {
            // Scan outward past switch frames: a switch pushes a loop_targets
            // entry with an EMPTY cont slot (it is a break target only), so
            // `continue` inside a switch must resolve to the innermost real
            // LOOP, not the switch exit (#5989 — see switch_stmt.rs).
            let (loop_index, (cont_label, target_depth)) = ctx
                .loop_targets
                .iter()
                .enumerate()
                .rev()
                .find(|(_i, (c, _b, _d))| !c.is_empty())
                .map(|(i, (c, _b, d))| (i, (c.clone(), *d)))
                .ok_or_else(|| anyhow!("continue statement outside any loop"))?;
            let cont_label = crate::expr::resume_locals::direct_dispatch_target(ctx, loop_index)
                .unwrap_or(cont_label);
            crate::verify_facts::life::at_exit(ctx, Some(loop_index));
            // Pop try frames escaped by jumping back to the loop header
            // (see Stmt::Break / Stmt::Return for the balancing rationale).
            for _ in target_depth..ctx.try_depth {
                try_stmt::emit_try_end(ctx);
            }
            ctx.block().br(&cont_label);
            Ok(())
        }

        // `switch (disc) { case A: ... case B: ... default: ... }` —
        // lowered as a tower of test/body blocks with explicit fall-through
        // (each body block falls into the next body block, not the next
        // test). `break` inside a case branches to the exit block (we
        // push a (exit, exit) entry onto loop_targets so `break` works
        // even though there's no continue target).
        //
        // Layout for `switch (d) { case A: ...; break; case B: ...; default: ... }`:
        //
        //   <pre>:
        //     %dv = <discriminant>
        //     br test_A
        //   test_A:
        //     %cmp = fcmp oeq %dv, A
        //     br i1 %cmp, body_A, test_B
        //   body_A:
        //     ...
        //     br exit            ; from `break`
        //   test_B:
        //     %cmp = fcmp oeq %dv, B
        //     br i1 %cmp, body_B, body_default
        //   body_B:
        //     ...
        //     br body_default    ; fall-through
        //   body_default:
        //     ...
        //     br exit
        //   exit:
        //
        // Default position is preserved (it goes wherever it appears in
        // source order) — falling-through into the default case from the
        // preceding case is valid JS.
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => lower_switch(ctx, discriminant, cases),

        // Labeled statement: set the pending label so the next loop
        // lowered (for/while/do-while) can register itself in
        // `label_targets` under this name.
        Stmt::Labeled { label, body } => {
            // A label no `break`/`continue` targets only names the loop's
            // region: lower the loop exactly as unlabelled (every tier
            // admits it) and let the latch carry the region ID.
            if let Some(loop_body) = region_only_loop_body(&ctx.pending_labels, label, body) {
                let previous = ctx
                    .region_only_label
                    .replace((label.clone(), loop_body.as_ptr() as usize));
                let previous_region_id = ctx.active_region_id.clone();
                ctx.active_region_id = Some(ctx.region_id_for_label(label));
                let lowered = lower_stmt(ctx, body);
                ctx.active_region_id = previous_region_id;
                ctx.region_only_label = previous;
                ctx.label_targets.remove(label);
                return lowered;
            }
            // Stack this label onto any pending ones from an enclosing
            // `Stmt::Labeled` so a chain (`outer: inner: for (...)`) hands the
            // loop *both* labels to register. The loop/switch consumes the
            // whole stack via `mem::take`.
            ctx.pending_labels.push(label.clone());
            lower_stmt(ctx, body)?;
            // If the body wasn't a loop/switch that consumed the pending
            // labels, clear them to avoid leaking into subsequent statements.
            ctx.pending_labels.clear();
            // Clean up the label target now that we've exited the labeled
            // statement's scope.
            ctx.label_targets.remove(label);
            Ok(())
        }
        Stmt::LabeledBreak(label) => {
            let (target, target_depth) =
                if let Some((_cont, brk, depth)) = ctx.label_targets.get(label).cloned() {
                    (brk, depth)
                } else {
                    // Fallback: use innermost loop (for unresolved labels).
                    ctx.loop_targets
                        .last()
                        .map(|(_c, b, d)| (b.clone(), *d))
                        .ok_or_else(|| anyhow!("labeled break '{}' outside any loop", label))?
                };
            let exit = ctx
                .loop_targets
                .iter()
                .rposition(|(_c, b, _d)| *b == target);
            crate::verify_facts::life::at_exit(ctx, exit);
            // Pop any try frames escaped by this labeled break (the target
            // loop/label may sit outside one or more open `try` frames —
            // e.g. a state-machine suspend `break`s out of the dispatch
            // loop's real try). See Stmt::Break for the rationale.
            for _ in target_depth..ctx.try_depth {
                try_stmt::emit_try_end(ctx);
            }
            ctx.block().br(&target);
            Ok(())
        }
        Stmt::LabeledContinue(label) => {
            let (target, target_depth) =
                if let Some((cont, _brk, depth)) = ctx.label_targets.get(label).cloned() {
                    (cont, depth)
                } else {
                    // Fallback: innermost real LOOP — skip switch frames, whose
                    // cont slot is the empty break-only sentinel (#5989).
                    ctx.loop_targets
                        .iter()
                        .rev()
                        .find(|(c, _b, _d)| !c.is_empty())
                        .map(|(c, _b, d)| (c.clone(), *d))
                        .ok_or_else(|| anyhow!("labeled continue '{}' outside any loop", label))?
                };
            let exit = ctx
                .loop_targets
                .iter()
                .rposition(|(c, _b, _d)| *c == target);
            crate::verify_facts::life::at_exit(ctx, exit);
            for _ in target_depth..ctx.try_depth {
                try_stmt::emit_try_end(ctx);
            }
            ctx.block().br(&target);
            Ok(())
        }

        // `throw expr` evaluates the expression, calls js_throw(value)
        // which raises through the unwinder to the innermost handler
        // (#7302; the call becomes an `invoke` when a handler scope is
        // active), and emits an LLVM `unreachable` terminator (js_throw
        // never returns).
        //
        // Spec-corner: inside an async function with no enclosing
        // `try { ... }` frame, a thrown value must reject the returned
        // promise instead of propagating as an uncaught exception. The
        // async-to-generator pre-pass bails out on functions whose body
        // contains a capturing closure (very common — any `.then(cb)`,
        // `forEach`, etc.), leaving them as `is_async: true` with no
        // state-machine wrapper. Without this guard, `async function f() {
        // throw new Error("x"); }` would terminate the process instead
        // of producing a rejected promise the caller can `.catch()`.
        Stmt::Throw(expr) => {
            let val = lower_expr(ctx, expr)?;
            // Inside a packed fast clone the loop-carried accumulators live in
            // allocas, and an unwind edge does not pass through the exit block
            // that writes them back. Flush AFTER lowering the operand (which
            // may itself read or write an accumulator through the redirect) and
            // BEFORE the throw, since invoke-EH creates the unwind edge inside
            // the call. A no-op outside a clone: the side tables are empty.
            crate::stmt::loops::flush_packed_accumulator_locals(ctx);
            if ctx.is_async_fn && ctx.try_depth == 0 {
                let blk = ctx.block();
                let handle = blk.call(crate::types::I64, "js_promise_rejected", &[(DOUBLE, &val)]);
                let boxed = crate::expr::nanbox_pointer_inline_pub(blk, &handle);
                blk.ret(DOUBLE, &boxed);
            } else {
                crate::expr::resume_locals::write_back(ctx)?;
                try_stmt::emit_throw(ctx, &val);
            }
            Ok(())
        }

        // try/catch/finally via invoke/landingpad (#7302) — see
        // `stmt/try_stmt.rs` for the CFG shape and the per-triple
        // dispatch (Itanium landing pads / SEH funclets).
        Stmt::Try {
            body,
            catch,
            finally,
            byte_offset,
            ..
        } => lower_try(ctx, body, catch.as_ref(), finally.as_deref(), *byte_offset),

        // Issue #569: pre-allocate slot+box for hoisted FnDecl ids and any
        // function-body let/const captured by a hoisted closure. Each id
        // gets an alloca'd entry-block slot whose value is a pointer to a
        // `js_box_alloc_bits(undefined_bits)` heap cell. Subsequent `Stmt::Let`s for
        // these ids skip the allocation and only `js_box_set` the init
        // value. `LocalGet` / `LocalSet` / `Update` already route through
        // the box because the id is in `ctx.boxed_vars`.
        Stmt::PreallocateBoxes(ids) => emit_preallocate_boxes(ctx, ids, false),

        // Temporal Dead Zone variant: identical to `PreallocateBoxes` but
        // seeds each JSValue box with the TAG_TDZ sentinel so a
        // read-before-declaration throws a spec ReferenceError. See the HIR
        // `Stmt::PreallocateTdzBoxes` doc and the runtime `js_box_get_bits`
        // choke point.
        // A second writer of TAG_TDZ into a slot a `LocalGet` reads must also
        // enter its ids in `tdz_seeded`: `u8_arith::runs_no_code` relies on it.
        Stmt::PreallocateTdzBoxes(ids) => emit_preallocate_boxes(ctx, ids, true),

        // #7933 follow-up (async-state RSS accumulation): a plain-async
        // activation's terminal states hand its complete frame to runtime
        // lifetime tracking. Uncaptured cells publish after queued/running
        // steps drain; captured cells wait for their last GC closure.
        Stmt::ReleaseBoxes(ids) => emit_release_boxes(ctx, ids),

        // #853: every current `perry_hir::Stmt` variant is matched above.
        // Keep this catch-all so HIR additions land as a clear compile-time
        // diagnostic instead of a silent codegen drop.
        #[allow(unreachable_patterns)]
        other => bail!(
            "perry-codegen Phase B.12: Stmt {} not yet supported",
            stmt_variant_name(other)
        ),
    }
}

fn emit_preallocate_boxes(ctx: &mut FnCtx<'_>, ids: &[u32], tdz: bool) -> Result<()> {
    // Scope context object: the ids of this statement that `ScopeMap` groups
    // share ONE allocation and ONE root (`crate::scope_env`).
    let mut scoped: Vec<u32> = ids
        .iter()
        .copied()
        .filter(|id| crate::scope_env::access::slot(ctx, *id).is_some())
        .collect();
    if let Some(slot) = scoped
        .first()
        .and_then(|id| crate::scope_env::access::slot(ctx, *id))
    {
        // A body's top-level group also holds its captured-and-mutated
        // parameters, which the statement does not name.
        let params: Vec<u32> = ctx
            .scope_map
            .members(slot.rep)
            .iter()
            .copied()
            .filter(|id| crate::scope_env::is_seeded_param(ctx.scope_map, *id))
            .collect();
        scoped.extend(params);
    }
    if !scoped.is_empty() {
        emit_scope_object(ctx, &scoped, tdz);
    }
    let ids: Vec<u32> = ids
        .iter()
        .copied()
        .filter(|id| !scoped.contains(id))
        .collect();
    let ids = ids.as_slice();
    // #10464: a generator/async activation frame's list names its
    // compiler-private control cells. That list runs once per frame, and a
    // plain-async step closure holds its cells without a counted capture edge,
    // so it never releases a "previous iteration" cell.
    for id in ids {
        // #7521: a module-level binding promoted to `@perry_global_<mod>__<id>`
        // ALREADY has the shared, forward-visible, GC-rooted cell a prealloc box
        // would provide, and every read/write site in codegen treats
        // `module_globals` as winning over `boxed_vars` (`ctx.boxed_vars
        // .contains(id) && !ctx.module_globals.contains_key(id)`). Allocating a
        // box here anyway is not merely redundant — it registers a
        // `ctx.locals` slot for the id, and `ctx.locals` is consulted BEFORE
        // `ctx.module_globals` on both the `Stmt::Let` reuse path
        // (`let_stmt.rs`) and the `LocalGet`/`LocalSet` store paths
        // (`expr/literals_vars.rs`). The declaration then writes the value into
        // the local box-pointer slot and the module global is never stored, so
        // any function or closure that reads the binding through the global
        // sees the `undefined` it was defined with. That is how a strict-mode
        // block-scoped `function` declaration lost its entire captured
        // environment once #7105 started emitting `PreallocateBoxes` for
        // module-top-level blocks (`{ const events = []; function t(){
        // events.push(x) } }` in any ES module — every push landed nowhere).
        //
        // The global is statically initialized to `TAG_UNDEFINED`, which is
        // exactly what a non-TDZ prealloc box seeds. The TDZ variant is skipped
        // too: module-global reads are raw `load double @g` with no
        // `js_box_get_bits` choke point, so seeding `TAG_TDZ` there would leak
        // the sentinel into arithmetic instead of throwing a ReferenceError —
        // strictly worse than the `undefined` a forward read gets today.
        if ctx.module_globals.contains_key(id) {
            continue;
        }
        if !tdz && ctx.locals.contains_key(id) {
            // Ordinary preallocation preserves a shared function-scoped cell.
            ctx.prealloc_boxes.insert(*id);
            ctx.boxed_vars.insert(*id);
            continue;
        }
        // #10051: a TDZ statement creates this entry's lexical environment.
        // Emit its allocation even when an earlier COPY of the statement was
        // lowered already (normal/exceptional finally paths, for example).
        // Reuse the stack slot, but never the previous entry's heap cell:
        // retained closures must keep their original binding and value.
        let slot = if let Some(slot) = ctx.locals.get(id) {
            slot.clone()
        } else {
            let slot = ctx.func.alloca_entry(crate::types::I64);
            // perry#4926: PreallocateBoxes can sit nested inside an If/Try/Labeled
            // body (e.g. the async state-machine wrapper), so this block's
            // box-pointer store doesn't necessarily dominate every load of the
            // slot. Null-init the raw pointer home so paths bypassing this
            // statement see an empty cell. TDZ/undefined are JSValue sentinels
            // inside the cell, independently of the pointer home's encoding.
            ctx.func
                .entry_allocas_push_store(crate::types::I64, "0", &slot);
            slot
        };
        let box_ptr = binding_cell::mint_box_cell(ctx, *id, tdz);
        ctx.block().store(crate::types::I64, &box_ptr, &slot);
        ctx.ready_cell_roots.note_stored(*id);
        record_boxed_slot_js_value_bits(ctx, *id, &box_ptr, "preallocate_boxes.box_ptr_slot");
        ctx.locals.insert(*id, slot);
        ctx.prealloc_boxes.insert(*id);
        ctx.boxed_vars.insert(*id);
        if tdz {
            ctx.tdz_boxes.insert(*id);
        }
        crate::expr::emit_shadow_slot_bind_for_local(ctx, *id);
    }
    Ok(())
}

/// Allocate the scope object for one preallocation statement's grouped ids
/// and publish it into the group's single frame root. Every member's
/// `ctx.locals` entry is that root. Re-lowering the statement (a finally body
/// copied onto two paths, a loop body clone) allocates again, exactly as the
/// per-binding cells did: each execution creates a fresh environment.
fn emit_scope_object(ctx: &mut FnCtx<'_>, members: &[u32], tdz: bool) {
    use crate::types::{DOUBLE, I64};
    let slot0 = crate::scope_env::access::slot(ctx, members[0]).expect("scoped");
    let rep = slot0.rep;
    // Parameters still in their entry value slots (not yet moved into an
    // object by this statement): the object is seeded from them.
    let params: Vec<(u32, String)> = members
        .iter()
        .filter(|id| {
            crate::scope_env::is_seeded_param(ctx.scope_map, **id)
                && !ctx.prealloc_boxes.contains(*id)
        })
        .filter_map(|id| ctx.locals.get(id).map(|slot| (*id, slot.clone())))
        .collect();
    let root = if let Some(root) = ctx
        .locals
        .get(&rep)
        .filter(|_| !params.iter().any(|(id, _)| *id == rep))
    {
        root.clone()
    } else {
        let root = ctx.func.alloca_entry(I64);
        // A path that bypasses this statement (a sibling branch of an async
        // wrapper, a skipped hoisted declaration) sees a null pointer
        // sentinel. A closure born on such a path mints the object itself
        // (`binding_cell::ensure_capture_cells`), so no capture slot ever holds
        // the sentinel.
        ctx.func.entry_allocas_push_store(I64, "0", &root);
        root
    };
    let base = binding_cell::mint_scope_object(ctx, members, tdz);
    // The allocation can collect: read each parameter from its rooted entry
    // slot after it, then clear the slot so it retains nothing.
    let seeds: Vec<(u32, String)> = params
        .iter()
        .map(|(id, slot)| {
            let value = ctx.block().load(DOUBLE, slot);
            let undefined =
                crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            ctx.block().store(DOUBLE, &undefined, slot);
            (*id, ctx.block().bitcast_double_to_i64(&value))
        })
        .collect();
    ctx.block().store(I64, &base, &root);
    ctx.ready_cell_roots.note_stored(rep);
    record_boxed_slot_js_value_bits(ctx, rep, &base, "scope_object.root_slot");
    for (id, bits) in &seeds {
        let slot = crate::scope_env::access::slot(ctx, *id).expect("scoped");
        crate::scope_env::access::write_cell_bits(ctx, *id, slot, &base, bits);
    }
    for id in members {
        ctx.locals.insert(*id, root.clone());
        ctx.prealloc_boxes.insert(*id);
        ctx.boxed_vars.insert(*id);
        if tdz {
            ctx.tdz_boxes.insert(*id);
        }
    }
    ctx.locals.insert(rep, root);
    crate::expr::emit_shadow_slot_bind_for_local(ctx, rep);
}

/// Lower `Stmt::ReleaseBoxes`: for each id, load the box-cell pointer (local
/// prealloc slot or closure capture slot — the async step body's case) and
/// call the matching `js_*box_release`. Kind selection mirrors
/// `emit_preallocate_boxes` exactly: the compiler-private i32/i1 control
/// cells release through their own registries.
///
/// The statement is a reclamation HINT: an id with no visible cell here
/// (module global, not boxed, no slot/capture) is skipped, which is always
/// sound — the cell just stays live.
fn emit_release_boxes(ctx: &mut FnCtx<'_>, ids: &[u32]) -> Result<()> {
    // The runtime's release ends the activation's lifecycle token and ignores
    // the cell, so one call covers every scoped id of the statement.
    if ids
        .iter()
        .any(|id| ctx.boxed_vars.contains(id) && crate::scope_env::access::slot(ctx, *id).is_some())
    {
        ctx.block()
            .call_void("js_box_release", &[(crate::types::I64, "0")]);
    }
    for id in ids {
        if ctx.module_globals.contains_key(id)
            || !ctx.boxed_vars.contains(id)
            || crate::scope_env::access::slot(ctx, *id).is_some()
        {
            continue;
        }
        let Some(box_ptr) = crate::expr::load_boxed_local_pointer(ctx, *id)? else {
            continue;
        };
        let release_fn = if crate::expr::is_compiler_private_async_i32_control_local(ctx, *id) {
            "js_i32_box_release"
        } else if crate::expr::is_compiler_private_async_i1_control_local(ctx, *id) {
            "js_bool_box_release"
        } else {
            "js_box_release"
        };
        ctx.block()
            .call_void(release_fn, &[(crate::types::I64, &box_ptr)]);
    }
    Ok(())
}

fn stmt_variant_name(s: &Stmt) -> &'static str {
    match s {
        Stmt::Expr(_) => "Expr",
        Stmt::Let { .. } => "Let",
        Stmt::Return(_, _) => "Return",
        Stmt::If { .. } => "If",
        Stmt::While { .. } => "While",
        Stmt::DoWhile { .. } => "DoWhile",
        Stmt::For { .. } => "For",
        Stmt::Labeled { .. } => "Labeled",
        Stmt::Break => "Break",
        Stmt::Continue => "Continue",
        Stmt::LabeledBreak(_) => "LabeledBreak",
        Stmt::LabeledContinue(_) => "LabeledContinue",
        Stmt::Throw(_) => "Throw",
        Stmt::Try { .. } => "Try",
        Stmt::Switch { .. } => "Switch",
        Stmt::PreallocateBoxes(_) => "PreallocateBoxes",
        Stmt::PreallocateTdzBoxes(_) => "PreallocateTdzBoxes",
        Stmt::ReleaseBoxes(_) => "ReleaseBoxes",
    }
}

// Silence the unused-import lint if lower_expr is not directly used here
// (it is used via the `use` above, but rustc's dead-code checker can be
// strict about helpers that only get called transitively).
fn _keep_anyhow_in_scope() -> anyhow::Error {
    anyhow!("")
}

/// `this.k = v` with a literal key `k`, as an expression statement.
fn is_this_key_store(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Expr(perry_hir::Expr::PropertySet { object, .. }) => {
            matches!(object.as_ref(), perry_hir::Expr::This)
        }
        Stmt::Expr(perry_hir::Expr::PutValueSet {
            target,
            key,
            receiver,
            ..
        }) => {
            matches!(target.as_ref(), perry_hir::Expr::This)
                && matches!(receiver.as_ref(), perry_hir::Expr::This)
                && matches!(key.as_ref(), perry_hir::Expr::String(_))
        }
        _ => false,
    }
}

/// The body of the loop `label` names when the label only names a region:
/// the labelled statement is a `for`/`while`/`do … while` loop, no enclosing
/// label chain is pending, and no `break label` / `continue label` anywhere
/// in the loop (nested loops and switches included; closures cannot target
/// it) targets it. Such a label has no runtime meaning, so the loop must
/// lower exactly as without it.
fn region_only_loop_body<'s>(
    pending_labels: &[String],
    label: &str,
    body: &'s Stmt,
) -> Option<&'s [Stmt]> {
    if !pending_labels.is_empty() {
        return None;
    }
    let loop_body = match body {
        Stmt::For { body, .. } | Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => body,
        _ => return None,
    };
    let mut targeted = false;
    perry_hir::tdz_check::for_each_stmt_shallow(std::slice::from_ref(body), &mut |stmt| {
        if let Stmt::LabeledBreak(l) | Stmt::LabeledContinue(l) = stmt {
            targeted |= l == label;
        }
    });
    (!targeted).then_some(loop_body.as_slice())
}

/// The labels a generic loop lowering consumes: the pending label chain, or
/// else the region-only label of exactly this loop (matched by its body
/// address; read, not taken, so every copy of a versioned loop carries it).
pub(crate) fn take_loop_labels(ctx: &mut FnCtx<'_>, body: &[Stmt]) -> Vec<String> {
    let labels = std::mem::take(&mut ctx.pending_labels);
    if !labels.is_empty() {
        return labels;
    }
    match &ctx.region_only_label {
        Some((label, addr)) if *addr == body.as_ptr() as usize => vec![label.clone()],
        _ => Vec::new(),
    }
}
