//! The typed-array masked-window tier of a range loop.

use super::*;
use crate::expr::{TypedFeedbackContract, TypedFeedbackKind, emit_typed_feedback_register_site};
use crate::stmt::loops::for_loop::generic::ForParts;
use crate::types::{DOUBLE, I1, I32, I64};

/// #6750 follow-up: one `js_typed_feedback_masked_window_ta_kind` probe call
/// per accessed array (O(1) each: registry lookup + length compare). Returns
/// the first array's kind code plus an i1 "every array probed to the same
/// code" (None for a single array). The caller branches into the matching
/// typed-array fast copy only when all arrays agree on a non-NONE code —
/// heterogeneous mixes fall through to the plain-array guard tiers.
pub(super) fn emit_masked_window_ta_probes(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
) -> Result<(String, Option<String>)> {
    let mut first_kind: Option<String> = None;
    let mut all_same: Option<String> = None;
    for access in &matched.arrays {
        let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(access.array_id))?;
        let feedback_site_id = emit_typed_feedback_register_site(
            ctx,
            TypedFeedbackKind::ArrayElement,
            "array[masked_window_ta_probe]",
            TypedFeedbackContract::masked_window_ta_probe(),
        );
        let (lo, hi) = access
            .stat
            .expect("TA tier probes require static-window accesses");
        let min_idx = lo.to_string();
        let max_idx = (hi + 1).to_string();
        let kind = ctx.block().call(
            I32,
            "js_typed_feedback_masked_window_ta_kind",
            &[
                (I64, &feedback_site_id),
                (DOUBLE, &arr_box),
                (I32, &min_idx),
                (I32, &max_idx),
            ],
        );
        match &first_kind {
            None => first_kind = Some(kind),
            Some(first) => {
                let first = first.clone();
                let same = ctx.block().icmp_eq(I32, &kind, &first);
                all_same = Some(match all_same.take() {
                    None => same,
                    Some(prev) => ctx.block().and(I1, &prev, &same),
                });
            }
        }
    }
    Ok((
        first_kind.expect("range loop matcher requires >= 1 array"),
        all_same,
    ))
}

/// The guard, bound and labels of the tier.
#[derive(Clone, Copy)]
pub(crate) struct WindowTier<'a> {
    pub(crate) guard_id: &'a str,
    pub(crate) loop_label: &'a str,
    pub(crate) values_i32: bool,
    pub(crate) make_elem: fn(String) -> crate::expr::MaskedWindowElem,
    pub(crate) bound_i32: &'a str,
    pub(crate) slow_label: &'a str,
    pub(crate) merge_label: &'a str,
}

/// Lower one masked-window typed-array fast copy: hoist each array's element-0
/// data pointer (`js_typed_array_masked_window_data_ptr` — stable for the
/// call-free copy), push per-array facts carrying the tier's element kind, and
/// emit the loop with the shared i32 bound.
pub(super) fn lower_masked_window_ta_tier(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    ForParts {
        init,
        condition,
        update,
        body,
    }: ForParts<'_>,
    WindowTier {
        guard_id,
        loop_label,
        values_i32,
        make_elem,
        bound_i32,
        slow_label,
        merge_label,
    }: WindowTier<'_>,
) -> Result<()> {
    let mut hoisted: Vec<(u32, crate::expr::MaskedWindowElem)> = Vec::new();
    for access in &matched.arrays {
        let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(access.array_id))?;
        let data_ptr = ctx.block().call(
            I64,
            "js_typed_array_masked_window_data_ptr",
            &[(DOUBLE, &arr_box)],
        );
        hoisted.push((access.array_id, make_elem(data_ptr)));
    }
    let scope_id = ctx.next_loop_proof_scope_id();
    for (access, (arr_id, elem)) in matched.arrays.iter().zip(hoisted) {
        let (lo, hi) = access
            .stat
            .expect("TA tiers require static-window accesses");
        ctx.receiver_descriptors.materialize_masked_window_array(
            crate::expr::MaskedWindowArrayFact {
                array_local_id: arr_id,
                scope_id,
                guard_id: guard_id.to_string(),
                min_idx: lo,
                max_idx_exclusive: hi + 1,
                values_i32,
                elem,
                allows_stores: false,
                elements_slot: None,
            },
        );
    }
    let copy = clone_body::begin_copy(ctx);
    clone_body::lower_checked_copy(ctx, |ctx| {
        lower_for_after_init_with_i32_bound(
            ctx,
            init,
            condition,
            update,
            body,
            loop_label,
            Some((matched.counter_id, bound_i32.to_string())),
        )
    })?;
    clone_body::enter_only_if_leaf(ctx, copy, "range_ta", matched.counter_id, slow_label);
    ctx.receiver_descriptors.dematerialize_scope(scope_id);
    if !ctx.block().is_terminated() {
        ctx.block().br(merge_label);
    }
    Ok(())
}
