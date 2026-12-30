//! The one-time receiver validation an ordinary `i < arr.length` loop may consume.

use super::*;
use crate::collectors::receiver_regions::ArraySlots;
use crate::expr::{
    TypedFeedbackContract, TypedFeedbackKind, emit_typed_feedback_register_site,
    expr_has_numeric_pointer_free_array_layout,
};
use crate::types::{DOUBLE, I32, I64};

/// #9254 phase 3: prove the dynamic extent in which an ordinary
/// `i < arr.length` loop may consume a one-time receiver validation.
///
/// Only the exact bounded `arr[i]` operation is replaced by the descriptor's
/// non-dispatching load. Its children and every surrounding operation retain
/// the conservative region classification. The outer back-edge poll is added
/// explicitly because the caller passes the loop body rather than a `Stmt::For`
/// node; nested-loop polls are discovered by the statement walker itself.
fn ordinary_counted_array_region_enders(
    ctx: &FnCtx<'_>,
    hoist: LengthHoist,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<Vec<crate::collectors::RegionEnder>> {
    use std::cell::Cell;

    if !matches!(hoist.op, perry_hir::CompareOp::Lt)
        || hoist.lhs_addend != 0
        || !loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
    {
        return None;
    }

    let saw_bounded_read = Cell::new(false);
    let is_trusted_operation = |expr: &perry_hir::Expr| {
        let trusted = matches!(
            expr,
            perry_hir::Expr::IndexGet { object, index , .. } | perry_hir::Expr::RegionOut { object, index, .. }
                if matches!(object.as_ref(), perry_hir::Expr::LocalGet(id) if *id == hoist.arr_id)
                    && matches!(index.as_ref(), perry_hir::Expr::LocalGet(id) if *id == hoist.counter_id)
        );
        if trusted {
            saw_bounded_read.set(true);
        }
        trusted
    };
    let is_inert = |expr: &perry_hir::Expr| crate::quiet::inert_operation(ctx, expr);
    let controls: Vec<&perry_hir::Expr> = update.into_iter().collect();
    let mut enders = crate::collectors::region_enders_in_stmts_with_trusted_operations(
        body,
        &controls,
        &is_inert,
        &is_trusted_operation,
    );
    if !saw_bounded_read.get()
        || enders
            .iter()
            .any(|ender| !matches!(ender, crate::collectors::RegionEnder::BackEdgePoll))
    {
        return None;
    }
    enders.push(crate::collectors::RegionEnder::BackEdgePoll);
    Some(enders)
}

/// Materialize the address half shared by packed clones and phase 3 ordinary
/// counted loops. The returned box is a precise root, while the handle slot is
/// refreshed from it after every fired loop poll.
pub(crate) fn create_poll_refreshed_receiver_cache(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
) -> Option<(String, String, String)> {
    let source_ref = if let Some(slot) = ctx.locals.get(&arr_id) {
        slot.clone()
    } else {
        // The descriptor re-reads `source_ref` after polls. An immutable-leaf
        // transfer binding has no single agent-correct address to re-read, so
        // it keeps the ordinary (unhoisted) route.
        if ctx.module_global_transfers.contains_key(&arr_id) {
            return None;
        }
        format!("@{}", ctx.module_globals.get(&arr_id)?)
    };
    let current = ctx.block().load(DOUBLE, &source_ref);
    let rooted_box_slot = ctx.func.alloca_entry(DOUBLE);
    let base_handle_slot = ctx.func.alloca_entry(I64);
    // `root_entry_alloca` hoists the bind into entry setup, so seed the cache
    // before that bind can make the collector dereference it. The later store
    // publishes the live receiver and the bind makes evacuation rewrite this
    // cache itself.
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    ctx.func
        .entry_allocas_push_store(DOUBLE, &undefined, &rooted_box_slot);
    ctx.block().store(DOUBLE, &current, &rooted_box_slot);
    crate::expr::root_entry_alloca(ctx, &rooted_box_slot);
    {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&current);
        let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        blk.store(I64, &handle, &base_handle_slot);
    }
    Some((rooted_box_slot, base_handle_slot, source_ref))
}

/// Attach a numeric-array validation to an ordinary counted loop. This is
/// intentionally narrower than the descriptor model: phase 3 targets the
/// numeric `arr[i]` shape whose guarded header chain dominates matmul-style
/// kernels. A false one-time guard keeps the established per-read fallback;
/// a true guard makes every exact bounded read a raw load from the refreshed
/// handle slot.
pub(super) fn materialize_ordinary_counted_array_descriptor(
    ctx: &mut FnCtx<'_>,
    hoist: LengthHoist,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> bool {
    if ctx.receiver_descriptors.contains(hoist.arr_id)
        || !expr_has_numeric_pointer_free_array_layout(
            ctx,
            &perry_hir::Expr::LocalGet(hoist.arr_id),
        )
    {
        return false;
    }
    let Some(enders) = ordinary_counted_array_region_enders(ctx, hoist, update, body) else {
        return false;
    };
    let Some((rooted_box_slot, base_handle_slot, source_root)) =
        create_poll_refreshed_receiver_cache(ctx, hoist.arr_id)
    else {
        return false;
    };

    let feedback_site_id = emit_typed_feedback_register_site(
        ctx,
        TypedFeedbackKind::ArrayElement,
        "array[index].receiver_region",
        TypedFeedbackContract::numeric_array_get_index(),
    );
    let receiver = ctx.block().load(DOUBLE, &rooted_box_slot);
    let guard_i32 = ctx.block().call(
        I32,
        "js_typed_feedback_numeric_array_index_get_guard",
        &[
            (I64, &feedback_site_id),
            (DOUBLE, &receiver),
            // Receiver-only validation: the surrounding strict length bound
            // supplies the per-use index proof.
            (I32, "0"),
            (I32, "0"),
        ],
    );
    let valid_i1 = ctx.block().icmp_ne(I32, &guard_i32, "0");

    // The numeric guard is non-collecting, but it may verify/rewrite boxed
    // numeric slots into raw-f64 representation. Derive the cached handle
    // after that operation so the ordering is explicit in the IR contract.
    {
        let blk = ctx.block();
        let fresh = blk.load(DOUBLE, &rooted_box_slot);
        let bits = blk.bitcast_double_to_i64(&fresh);
        let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        blk.store(I64, &handle, &base_handle_slot);
    }

    ctx.receiver_descriptors
        .materialize_region_validated_array(
            hoist.arr_id,
            ArraySlots {
                rooted_box_slot,
                base_handle_slot,
                source_root,
            },
            crate::collectors::ReceiverArrayValidationKind::Numeric,
            valid_i1,
            &enders,
        )
        .expect("region analysis admitted only poll-refreshable boundaries")
}
