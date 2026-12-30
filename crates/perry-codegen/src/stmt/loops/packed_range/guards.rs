//! The entry guards of a range loop and the facts its fast clone consumes.

use super::*;
use crate::expr::{
    PackedF64LoopFact, PackedNumericLoopKind, TypedFeedbackContract, TypedFeedbackKind,
    emit_typed_feedback_register_site,
};
use crate::types::{DOUBLE, I1, I8, I32, I64};

/// #6011: lowering for [`match_packed_f64_range_loop`], modeled on
/// [`lower_packed_f64_versioned_for`]. The bound is materialized to i32 once
/// (with a runtime finite-integral check for local/global bounds), one range
/// guard runs per accessed array, and the AND of the guards picks the fast
/// loop (hole-tolerant `PackedF64LoopFact` per array; side exits resume at
/// the current `i` in the slow copy) or the slow loop.
/// Emit one range-guard call per accessed array (window endpoints merged
/// from the counter part `[start + min_offset, bound + max_offset)` and the
/// static part `[lo, hi]`), AND-reduced into a single i1.
/// #10514: heal a growth-forwarded receiver binding before the packed-range
/// loop guard judges it. The guard rejects a forwarding stub (the clone reads
/// `length` and the elements base straight off the binding), so an Array that
/// was grown by `a[i] = v` or `push` through ANOTHER reference — a parameter,
/// a field it was read from, a module global — sent every later loop over it
/// to the per-access slow clone for the rest of the program (~6x the
/// instructions per read). The repair is the element-shape preheader's
/// (#7480): follow the chain once with `js_array_refresh_local_head` and write
/// the live head back to the loop's own slot. It is gated inline on the
/// binding actually holding a forwarded `GC_TYPE_ARRAY`, so a live head pays
/// one header load and no call. Boxed bindings are skipped: their slot holds
/// the box, not the value (#11335). The guard re-loads the binding after this.
fn emit_packed_range_receiver_forwarding_repair(ctx: &mut FnCtx<'_>, array_id: u32) {
    if ctx.boxed_vars.contains(&array_id) {
        return;
    }
    let Some(slot) = ctx.locals.get(&array_id).cloned() else {
        return;
    };
    let Ok(arr0) = lower_expr(ctx, &perry_hir::Expr::LocalGet(array_id)) else {
        return;
    };
    let header_idx = ctx.new_block("packed_f64_range.fwd.header");
    let repair_idx = ctx.new_block("packed_f64_range.fwd.repair");
    let done_idx = ctx.new_block("packed_f64_range.fwd.done");
    let header_label = ctx.block_label(header_idx);
    let repair_label = ctx.block_label(repair_idx);
    let done_label = ctx.block_label(done_idx);
    let heap_limit =
        crate::target_layout::heap_addr_upper_bound_exclusive(ctx.target_triple).to_string();
    let handle = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&arr0);
        let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        let tag = blk.lshr(I64, &bits, "48");
        let is_pointer = blk.icmp_eq(I64, &tag, crate::nanbox::POINTER_TAG_TOP16_I64);
        let above_band = blk.icmp_ugt(
            I64,
            &handle,
            crate::expr::receiver_range::HANDLE_BAND_TOP_LITERAL,
        );
        let below_limit = blk.icmp_ult(I64, &handle, &heap_limit);
        let ok = blk.and(I1, &is_pointer, &above_band);
        let ok = blk.and(I1, &ok, &below_limit);
        blk.cond_br(&ok, &header_label, &done_label);
        handle
    };
    ctx.current_block = header_idx;
    {
        let blk = ctx.block();
        let type_addr = blk.sub(I64, &handle, "8");
        let type_ptr = blk.inttoptr(I64, &type_addr);
        let gc_type = blk.load(I8, &type_ptr);
        let is_array = crate::target_layout::emit_gc_type_is_array(blk, I8, &gc_type);
        let flags_addr = blk.sub(I64, &handle, "7");
        let flags_ptr = blk.inttoptr(I64, &flags_addr);
        let flags = blk.load(I8, &flags_ptr);
        let forwarded_bits = blk.and(I8, &flags, "128");
        let forwarded = blk.icmp_ne(I8, &forwarded_bits, "0");
        let stale = blk.and(I1, &is_array, &forwarded);
        blk.cond_br(&stale, &repair_label, &done_label);
    }
    ctx.current_block = repair_idx;
    {
        let blk = ctx.block();
        let fresh = blk.call(DOUBLE, "js_array_refresh_local_head", &[(DOUBLE, &arr0)]);
        blk.store(DOUBLE, &fresh, &slot);
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

pub(super) fn emit_packed_f64_range_guards(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    bound_i32: &str,
    guard_fn: &str,
    guard_id: &str,
) -> Result<(String, std::collections::BTreeSet<u32>)> {
    let mut all_guards_ok: Option<String> = None;
    let mut affine_window_proven: std::collections::BTreeSet<u32> = Default::default();
    for access in &matched.arrays {
        emit_packed_range_receiver_forwarding_repair(ctx, access.array_id);
        let arr_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(access.array_id))?;
        let feedback_site_id = emit_typed_feedback_register_site(
            ctx,
            TypedFeedbackKind::ArrayElement,
            "array[packed_f64_range_loop]",
            TypedFeedbackContract::packed_f64_array_loop(),
        );
        // #9253: an affine access has no static window. A PURELY affine
        // array takes the 2-arg receiver guard (plain-array shape, raw-f64
        // packedness, integrity, the 16M sanity bounds — the per-iteration
        // instructions the issue measured). An array that ALSO has counter
        // or masked accesses must NOT skip the windowed guard below: #9294
        // took this `continue` for mixed arrays too, which left their
        // counter windows unvalidated while the counter fact still said
        // `window_validated: true` — `a[k + 1]` then read one raw slot past
        // the end at the boundary. Mixed arrays now fall through to the
        // 4-arg windowed guard, and the affine endpoint proof is appended
        // to either path.
        let purely_affine = access.affine && access.counter.is_none() && access.stat.is_none();
        if purely_affine {
            let guard_i32 = ctx.block().call(
                I32,
                "js_typed_feedback_packed_f64_array_loop_guard",
                &[(I64, &feedback_site_id), (DOUBLE, &arr_box)],
            );
            let guard_ok = ctx.block().icmp_ne(I32, &guard_i32, "0");
            all_guards_ok = Some(match all_guards_ok {
                None => guard_ok,
                Some(prev) => ctx.block().and(I1, &prev, &guard_ok),
            });
            record_packed_f64_loop_guard_artifacts(
                ctx,
                access.array_id,
                &arr_box,
                guard_id,
                PackedNumericLoopKind::F64,
            );
        }
        // Affine WINDOW proof: a tree linear in the counter takes its
        // extremes at the endpoints, so evaluating it at `start` and at
        // `bound - 1` and unsigned-comparing both against the live length
        // bounds every index the loop touches — any coefficient sign, since
        // a linear function's extremes are at the interval's ends, and a
        // negative value reads as huge unsigned. Every leaf is i32 and the
        // #9318 magnitude bound admitted the tree, so the i64 endpoint
        // evaluations cannot wrap. Non-linear trees (`k * k`) keep their
        // per-read checks; the fact records which case this array is in.
        if access.affine {
            let all_linear = access
                .affine_exprs
                .iter()
                .all(|e| crate::expr::affine_counter_occurrences(e, matched.counter_id) == 1);
            if all_linear && !access.affine_exprs.is_empty() {
                let (len64, start_i64, end_minus_1) = {
                    let blk = ctx.block();
                    let arr_bits = blk.bitcast_double_to_i64(&arr_box);
                    let arr_handle = blk.and(I64, &arr_bits, crate::nanbox::POINTER_MASK_I64);
                    let arr_ptr = blk.inttoptr(I64, &arr_handle);
                    let len32 = blk.load(I32, &arr_ptr);
                    let len64 = blk.zext(I32, &len32, I64);
                    let end64 = blk.sext(I32, bound_i32, I64);
                    let end_minus_1 = blk.sub(I64, &end64, "1");
                    (len64, matched.start.to_string(), end_minus_1)
                };
                let mut window_ok: Option<String> = None;
                let mut window_failed = false;
                'exprs: for expr in &access.affine_exprs {
                    for endpoint in [start_i64.as_str(), end_minus_1.as_str()] {
                        let value = match crate::expr::emit_affine_index_i64_with(
                            ctx,
                            expr,
                            matched.counter_id,
                            Some(endpoint),
                        ) {
                            Some(value) => value,
                            None => {
                                window_failed = true;
                                break 'exprs;
                            }
                        };
                        let in_bounds = ctx.block().icmp_ult(I64, &value, &len64);
                        window_ok = Some(match window_ok {
                            None => in_bounds,
                            Some(prev) => ctx.block().and(I1, &prev, &in_bounds),
                        });
                    }
                }
                if window_failed {
                    window_ok = None;
                }
                if let Some(ok) = window_ok {
                    all_guards_ok = Some(match all_guards_ok {
                        None => ok,
                        Some(prev) => ctx.block().and(I1, &prev, &ok),
                    });
                    affine_window_proven.insert(access.array_id);
                }
            }
        }
        if purely_affine {
            continue;
        }
        let (min_idx, max_idx): (String, String) = match (access.counter, access.stat) {
            (Some((min_off, max_off)), None) => (
                (matched.start + i64::from(min_off)).to_string(),
                ctx.block().add(I32, bound_i32, &max_off.to_string()),
            ),
            (None, Some((lo, hi))) => (lo.to_string(), (hi + 1).to_string()),
            (Some((min_off, max_off)), Some((lo, hi))) => {
                let min_c = (matched.start + i64::from(min_off)).min(lo).to_string();
                let counter_max = ctx.block().add(I32, bound_i32, &max_off.to_string());
                let static_max = (hi + 1).to_string();
                let counter_wins = ctx.block().icmp_sgt(I32, &counter_max, &static_max);
                let max_r = ctx.block().select(
                    crate::types::I1,
                    &counter_wins,
                    I32,
                    &counter_max,
                    &static_max,
                );
                (min_c, max_r)
            }
            (None, None) => unreachable!("range-loop access with no window"),
        };
        let guard_i32 = ctx.block().call(
            I32,
            guard_fn,
            &[
                (I64, &feedback_site_id),
                (DOUBLE, &arr_box),
                (I32, &min_idx),
                (I32, &max_idx),
            ],
        );
        let guard_ok = ctx.block().icmp_ne(I32, &guard_i32, "0");
        all_guards_ok = Some(match all_guards_ok {
            None => guard_ok,
            Some(prev) => ctx.block().and(I1, &prev, &guard_ok),
        });
        record_packed_f64_loop_guard_artifacts(
            ctx,
            access.array_id,
            &arr_box,
            guard_id,
            PackedNumericLoopKind::F64,
        );
    }
    Ok((
        all_guards_ok.expect("range loop matcher requires >= 1 array"),
        affine_window_proven,
    ))
}

/// What is proven of the reads and stores.
#[derive(Clone, Copy)]
pub(crate) struct RangeProofs<'a> {
    pub(crate) values_i32: bool,
    pub(crate) allow_masked_stores: bool,
    pub(crate) numeric_accumulators: &'a [u32],
    pub(crate) affine_window_proven: &'a std::collections::BTreeSet<u32>,
}

/// Push the per-array facts for one fast-loop copy: counter accesses get a
/// `PackedF64LoopFact` (hole-tolerant only in the classic non-dense mode),
/// masked accesses get a `MaskedWindowArrayFact` (`values_i32` selects the
/// i32-tier load lowering).
pub(super) fn push_packed_f64_range_facts(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    scope_id: u32,
    guard_id: &str,
    slow_pre_label: &str,
    RangeProofs {
        values_i32,
        allow_masked_stores,
        numeric_accumulators,
        affine_window_proven,
    }: RangeProofs<'_>,
) {
    // The range guard tag-tested every admitted accumulator; the scope ends
    // with the caller's `dematerialize_scope(scope_id)`.
    ctx.receiver_descriptors
        .materialize_number_locals(scope_id, numeric_accumulators);
    for access in &matched.arrays {
        if access.counter.is_some() {
            ctx.receiver_descriptors
                .materialize_packed_f64_loop(PackedF64LoopFact {
                    index_local_id: matched.counter_id,
                    array_local_id: access.array_id,
                    scope_id,
                    guard_id: guard_id.to_string(),
                    store_side_exit_label: slow_pre_label.to_string(),
                    array_kind: PackedNumericLoopKind::F64,
                    // Dense mode proved the window hole-free — loads need no
                    // hole check / side exit. Classic range mode stays
                    // hole-tolerant.
                    allow_holes: !matched.dense,
                    window_validated: true,
                    affine_indices: false,
                });
        }
        // #9253: an affine access publishes a receiver-only fact. No window
        // was validated, so reads bounds-check per access; holes are excluded
        // because the receiver guard proves fully-packed raw f64.
        if access.affine {
            ctx.receiver_descriptors
                .materialize_packed_f64_loop(PackedF64LoopFact {
                    index_local_id: matched.counter_id,
                    array_local_id: access.array_id,
                    scope_id,
                    guard_id: guard_id.to_string(),
                    store_side_exit_label: slow_pre_label.to_string(),
                    array_kind: PackedNumericLoopKind::F64,
                    allow_holes: false,
                    // True when the entry guard proved this array's whole affine
                    // window at the loop's endpoints — the reads then skip both
                    // the range clamp and the per-read bounds check.
                    window_validated: affine_window_proven.contains(&access.array_id),
                    affine_indices: true,
                });
        }
        if let Some((lo, hi)) = access.stat {
            // The guard has passed: the array behind the poll-refreshed
            // handle cache is a validated plain array, so its element base
            // can be derived once here (and again after every fired poll).
            let elements_slot = (!crate::stmt::loops::this_field_fast_off())
                .then(|| {
                    ctx.receiver_descriptors
                        .base_handle_slot(access.array_id)
                        .map(str::to_owned)
                })
                .flatten()
                .map(|handle_slot| {
                    let slot = ctx.func.alloca_entry(I64);
                    let blk = ctx.block();
                    let handle = blk.load(I64, &handle_slot);
                    let elements = blk.array_elements_addr(&handle);
                    blk.store(I64, &elements, &slot);
                    slot
                });
            ctx.receiver_descriptors.materialize_masked_window_array(
                crate::expr::MaskedWindowArrayFact {
                    array_local_id: access.array_id,
                    scope_id,
                    guard_id: guard_id.to_string(),
                    min_idx: lo,
                    max_idx_exclusive: hi + 1,
                    values_i32,
                    elem: crate::expr::MaskedWindowElem::PlainF64,
                    allows_stores: allow_masked_stores,
                    elements_slot,
                },
            );
        }
    }
}
