//! The `for` tier cascade: each specialised tier in order, then the generic loop.

use super::*;
use crate::native_value::{BoundedBufferIndex, BoundsProof, BoundsState};
use crate::stmt::loops::for_loop::generic::ForParts;

/// For-loop lowering: classic init / cond / body / update / exit CFG.
///
/// ```text
///   <current>:
///     <init>
///     br cond
///   for.cond:
///     <condition>          ; if missing, treat as `true` (infinite loop)
///     fcmp one cond, 0.0
///     br i1, body, exit
///   for.body:
///     <body>
///     br update            ; if not already terminated
///   for.update:
///     <update>
///     br cond              ; if not already terminated
///   for.exit:
///     <continues here>
/// ```
///
/// The generic loop pushes its targets on `FnCtx::loop_targets`: `break`
/// branches to `for.exit`, `continue` to `for.update`.
pub(crate) fn lower_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    if let Some(Stmt::Let { id, .. }) = init
        && ctx.native_facts.overflow_exit_counters().contains(id)
    {
        return lower_overflow_exit_for(ctx, init, condition, update, body);
    }
    // Init runs once in the current block. A `let i = 0` here adds `i` to
    // ctx.locals, which the body can then load via LocalGet.
    if let Some(init_stmt) = init {
        lower_stmt(ctx, init_stmt)?;
    }
    crate::expr::loop_carried::enter(ctx, condition, update, body);
    // PR-D: the element bases this loop holds (`stmt::field_base`).
    let controls: Vec<&perry_hir::Expr> = condition.into_iter().chain(update).collect();
    let based = super::field_base::begin(ctx, condition, &controls, body)?;
    let lowered = super::super::nopoll_clone::lower(
        ctx,
        init,
        condition,
        update,
        body,
        lower_for_after_bases,
    );
    super::field_base::end(ctx, based);
    lowered
}

fn lower_for_after_bases(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    let began = crate::collection_record::begin(ctx, condition);
    lower_for_in_its_tier(ctx, init, condition, update, body)?;
    crate::collection_record::end(ctx, began)
}

fn lower_for_in_its_tier(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    if iterator_record::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // The record already merges the indexed and protocol values before one
    // body. Regional clones here would split that body again and add a
    // learned receiver guard to a compiler-owned traversal boundary.
    if crate::array_record_stack::fused_condition(ctx, condition) {
        return lower_for_after_init(ctx, init, condition, update, body, "for");
    }
    lower_for_tiers(ctx, init, condition, update, body)
}

/// `lower_for` after its init: every counted-loop tier, then the plain loop.
fn lower_for_tiers(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    // I32 at rest: the tiers below read element words raw; a loop with an
    // at-rest site keeps only the counter tiers (`expr::rest_elems`).
    let controls: Vec<&perry_hir::Expr> = condition.into_iter().chain(update).collect();
    if crate::expr::rest_elems::in_loop(ctx, &controls, body) {
        return lower_static_counter_versioned(ctx, init, condition, update, body, &mut |ctx| {
            match i32_counter::lower(ctx, init, condition, update, body)? {
                true => Ok(()),
                false => lower_for_after_init(ctx, init, condition, update, body, "for"),
            }
        });
    }
    // A byte loop over a Buffer/Uint8Array parameter whose body cannot run
    // JS: one receiver admission proves the whole loop (`byte_view_loop`).
    if super::byte_view_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // #9160: `sum += strings[maskedIndex].length`. A one-time receiver,
    // window, element-tag, and accumulator check admits a clone whose array
    // access is a raw boxed-slot load and whose length dispatch is SSO/heap
    // only. The ordinary loop below remains the semantic fallback.
    if super::string_length_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // #6809/#6812: validate a dense, same-shape object array once and run a
    // bounded one-to-four-field numeric write nest without receiver/shape
    // guards or runtime calls in either hot loop.
    if lower_object_array_write_versioned_for(ctx, init, condition, update, body)? {
        return Ok(());
    }

    if let Some(matched) = match_numeric_bulk_fill_loop(ctx, init, condition, update, body)
        && lower_numeric_bulk_fill_loop(ctx, matched)?
    {
        return Ok(());
    }

    if let Some(matched) = match_numeric_range_add_loop(ctx, init, condition, update, body)
        && lower_numeric_range_add_loop(ctx, matched, init, condition, update, body)?
    {
        return Ok(());
    }

    // The sieve idiom: `for (j = <anything>; j < B; j += S) arr[j] = <const>`.
    // One bulk-kernel call replaces a per-element inline guard chain over a
    // receiver that cannot change mid-loop. Init shape is irrelevant — it was
    // lowered above, so the counter local already holds the start value and
    // the kernel reads it from there (the same trick `numeric_range_add`
    // uses for `j = i * i`).
    if let Some(matched) = match_strided_tagged_fill_loop(ctx, condition, update, body)
        && lower_strided_tagged_fill_loop(ctx, matched, init, condition, update, body)?
    {
        return Ok(());
    }

    // In front of the indexed-owner region, which takes every counted loop
    // with an integer index and leaves string reads to its ordinary copy.
    if super::int_lane_loop::lower(ctx, condition, update, body, &mut |ctx| {
        lower_for_owner_tiers(ctx, init, condition, update, body)
    })? {
        return Ok(());
    }
    lower_for_owner_tiers(ctx, init, condition, update, body)
}

/// `lower_for` from the indexed-owner region on.
fn lower_for_owner_tiers(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    // R-TA-KIND: a receiver the facts prove a typed-array owner is never a
    // packed Array: its loop goes to the indexed-owner region below.
    let typed_owner = super::indexed_owner_loop::indexes_proven_owner(ctx, body);
    let typed_declared =
        !typed_owner && super::indexed_owner_loop::indexes_declared_typed(ctx, body);
    if typed_declared && super::indexed_owner_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }
    if !typed_owner && lower_packed_f64_versioned_for(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // #6011: `i < N`-bounded loops (N an integer literal or loop-invariant
    // local/module-global) with `a[i ± c]` accesses — EMA-style recurrences.
    // Tried only after the `i < arr.length` matcher above declined.
    if !typed_owner && lower_packed_f64_range_versioned_for(ctx, init, condition, update, body)? {
        return Ok(());
    }

    if !typed_declared && super::indexed_owner_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    if super::versioned_indexed_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    lower_for_after_element_region(ctx, init, condition, update, body)
}

/// `lower_for` from the element-shape tier on: today's chain for a loop the
/// element region did not take, and the plain copy of one it did.
fn lower_for_after_element_region(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<()> {
    // repsel #7480 / #5093: `sum += arr[i].field` over an array carrying the
    // homogeneous element-shape invariant. Tried last, so every array-shaped
    // matcher above keeps precedence on the loops it already owns.
    if super::element_shape_loop::lower_element_shape_versioned_for(
        ctx, init, condition, update, body,
    )? {
        return Ok(());
    }

    // #8690 owns only loops left over after the established packed-number,
    // indexed-method, and homogeneous element-shape clones have
    // had first refusal. Its runtime admission is deliberately broader, so
    // trying it earlier would steal those specialized access shapes.
    if super::stable_packed_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // The existing Number-local tier also admits typed byte indices. It
    // proves the loop-carried Number; checked receiver reads still use B4.
    if super::number_local_loop::lower(ctx, init, condition, update, body)? {
        return Ok(());
    }

    // Step 4b (#10884): every specialised tier above declined; a loop (or
    // body) region guards its receivers once here, in the preheader, and
    // splits the body when the tier below lowers it (`stmt::region_loop`).
    // Named class-field loops use the same fresh shape/representation proof
    // as other receiver loops. Straight-line Ptr<Shape> facts stay recorded,
    // but must not bypass the region's exact R/store admission. All specialized
    // array/storage tiers above retain first refusal (element receivers
    // excepted, see `lower_for`).
    let saved_ptr_shape_context = ctx.repsel_context_allows_ptr_shape;
    ctx.repsel_context_allows_ptr_shape = false;
    let region = match super::region_loop::begin(ctx, condition, body, update) {
        Ok(r) => r,
        Err(e) => {
            ctx.repsel_context_allows_ptr_shape = saved_ptr_shape_context;
            return Err(e);
        }
    };
    ctx.repsel_context_allows_ptr_shape = saved_ptr_shape_context;
    lower_for_in_region(ctx, region, init, condition, update, body, &mut |ctx| {
        lower_static_counter_versioned(ctx, init, condition, update, body, &mut |ctx| {
            if i32_counter::lower(ctx, init, condition, update, body)? {
                Ok(())
            } else {
                lower_for_after_init(ctx, init, condition, update, body, "for")
            }
        })
    })
}

/// Counter versioning for a `for` whose int32 counter needs no overflow exit
/// (its step statically stays inside i32 under the guard). It uses the entry
/// check of the overflow-exit loops (`counter_entry_check`), on the actual
/// values of the counter slot, the guard bound and each fixed-length view the
/// body indexes by the counter. When the check passes, the copy lowered under
/// it takes every counter-indexed access as in bounds; when it fails, the
/// loop is the ordinary one, with a real check per access. A loop that
/// indexes no view by its counter has nothing to hoist and is not copied.
fn lower_static_counter_versioned(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    lower_copy: &mut dyn FnMut(&mut FnCtx<'_>) -> Result<()>,
) -> Result<()> {
    use perry_hir::{Expr, UpdateOp};
    let (
        Some(Stmt::Let {
            id: counter_id,
            init: Some(_),
            ..
        }),
        Some(update),
    ) = (init, update)
    else {
        return lower_copy(ctx);
    };
    let counter_id = *counter_id;
    // Up-steps only: `i++`, `i = i + s`, `i = s + i`.
    let steps_up = match update {
        Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } => *id == counter_id,
        other => overflow_exit_step_operand(other, counter_id).is_some(),
    };
    if !steps_up
        || !ctx.i32_counter_slots.contains_key(&counter_id)
        || ctx
            .native_facts
            .overflow_exit_counters()
            .contains(&counter_id)
    {
        return lower_copy(ctx);
    }
    // Decide before emitting anything: a loop with no counter-indexed view
    // gets no entry check, not even a dead one.
    let mut views = Vec::new();
    collect_counter_indexed_views(ctx, body, counter_id, &mut views);
    if views.is_empty() && rest_counter::collect(ctx, body, counter_id).is_empty() {
        return lower_copy(ctx);
    }
    let Some(entry) = counter_entry_check(ctx, counter_id, None, condition, Some(update), body)?
    else {
        return lower_copy(ctx);
    };
    lower_counter_versions(ctx, counter_id, entry, &mut |ctx, _fast| lower_copy(ctx))
}

/// Branch on a counter entry check. `lower_copy(ctx, true)` lowers the fast
/// copy, with an `EntryGuard` proof for each view the check covered;
/// `lower_copy(ctx, false)` lowers the ordinary copy. Both fall to one merge.
pub(in crate::stmt::loops) fn lower_counter_versions(
    ctx: &mut FnCtx<'_>,
    counter_id: u32,
    entry: CounterEntryCheck,
    lower_copy: &mut dyn FnMut(&mut FnCtx<'_>, bool) -> Result<()>,
) -> Result<()> {
    let fast_idx = ctx.new_block("for.counter.fast");
    let slow_idx = ctx.new_block("for.counter.checked");
    let merge_idx = ctx.new_block("for.counter.merge");
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&entry.passed, &fast_label, &slow_label);

    ctx.current_block = fast_idx;
    let scope_id = ctx.next_loop_proof_scope_id();
    for &(local, _) in &entry.rest {
        ctx.rest_counter.push((counter_id, local, scope_id));
    }
    for buffer_local_id in &entry.views {
        ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
            index_local_id: counter_id,
            buffer_local_id: *buffer_local_id,
            scope_id,
            bounds_width_units: 1,
            bounds: BoundsState::Proven {
                proof: BoundsProof::EntryGuard,
            },
        });
    }
    let lowered = lower_copy(ctx, true);
    ctx.rest_counter.retain(|&(_, _, scope)| scope != scope_id);
    lowered?;
    ctx.bounded_buffer_index_pairs
        .retain(|fact| fact.scope_id != scope_id);
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = slow_idx;
    lower_copy(ctx, false)?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }
    ctx.current_block = merge_idx;
    Ok(())
}

/// Lower a `for` (after its init) under the region `region` from
/// `region_loop::begin*`: its split copy is the counter tier / plain loop
/// with the body split, its plain copy (a failed guard) is `plain`. With no
/// region, `plain` alone. Restores the Ptr<Shape> context both when
/// lowering succeeds and when it fails.
fn lower_for_in_region(
    ctx: &mut FnCtx<'_>,
    region: Option<u64>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    plain: &mut dyn FnMut(&mut FnCtx<'_>) -> Result<()>,
) -> Result<()> {
    let saved_ptr_shape_context = ctx.repsel_context_allows_ptr_shape;
    let saved_ptr_shape_denial = ctx.repsel_ptr_shape_context_denial;
    let prepared_counter = None;
    let lowered = {
        // With no region there is no F/G extent: ordinary loop lowering can
        // consume its pre-existing straight-line receiver facts as before.
        if region.is_some() {
            ctx.repsel_context_allows_ptr_shape = false;
            if saved_ptr_shape_context {
                // Planning alone is not a refusal. Only an admitted region
                // owns the accesses lowered below, and its handoff must be
                // visible.
                ctx.repsel_ptr_shape_context_denial = Some(crate::expr::PTR_SHAPE_REGION_AUTHORITY);
            }
        }
        let lowered = super::region_loop::lower_loop(ctx, region, &mut |ctx| {
            // The split copy: the region is registered while it lowers.
            if region.is_some_and(|t| super::region_loop::is_registered(ctx, t)) {
                if let Some((id, guard)) = &prepared_counter {
                    i32_counter::lower_proven(
                        ctx,
                        *id,
                        guard,
                        &[],
                        ForParts {
                            init,
                            condition,
                            update,
                            body,
                        },
                    )
                } else if i32_counter::lower(ctx, init, condition, update, body)? {
                    Ok(())
                } else {
                    lower_for_after_init(ctx, init, condition, update, body, "for")
                }
            } else {
                plain(ctx)
            }
        });
        super::region_loop::end(ctx, region);
        lowered
    };
    ctx.repsel_context_allows_ptr_shape = saved_ptr_shape_context;
    ctx.repsel_ptr_shape_context_denial = saved_ptr_shape_denial;
    lowered
}

pub(in crate::stmt) fn lower_for_after_init(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    label_prefix: &str,
) -> Result<()> {
    lower_for_after_init_with_i32_bound(ctx, init, condition, update, body, label_prefix, None)
}

/// #6011: like [`lower_for_after_init`], but the range-versioned fast copy can
/// hand down its already-materialized (finite-integral-validated) i32 loop
/// bound so the condition block emits `icmp slt i32` instead of re-lowering
/// the generic `i < N` comparison (a module-global load + `fcmp` per
/// iteration that LLVM cannot hoist past the loop's raw element stores). The
/// value must dominate the block this is emitted from — only the fast
/// preheader of the range-versioned loop qualifies.
pub(in crate::stmt) fn lower_for_after_init_with_i32_bound(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    label_prefix: &str,
    precomputed_i32_bound: Option<(u32, String)>,
) -> Result<()> {
    lower_for_after_init_impl(
        ctx,
        ForParts {
            init,
            condition,
            update,
            body,
        },
        label_prefix,
        precomputed_i32_bound,
        true,
        None,
    )
}
