//! The generic `for` loop: init, test, body, update and back edge.

use super::*;
use crate::loop_purity::body_needs_asm_barrier;
use crate::lower_conditional::lower_test;
use crate::native_value::{BoundedBufferIndex, BoundsProof, BoundsState, LengthSource};
use crate::stmt::loops::counter_bound::CountedLoop;
use crate::types::{DOUBLE, I1, I32};

/// The parts of a `for` statement.
#[derive(Clone, Copy)]
pub(crate) struct ForParts<'a> {
    pub(crate) init: Option<&'a Stmt>,
    pub(crate) condition: Option<&'a perry_hir::Expr>,
    pub(crate) update: Option<&'a perry_hir::Expr>,
    pub(crate) body: &'a [Stmt],
}

pub(in crate::stmt::loops) fn lower_for_after_init_impl(
    ctx: &mut FnCtx<'_>,
    ForParts {
        init,
        condition,
        update,
        body,
    }: ForParts<'_>,
    label_prefix: &str,
    precomputed_i32_bound: Option<(u32, String)>,
    try_dynamic_bound: bool,
    overflow_exit: Option<&OverflowExitLoop>,
) -> Result<()> {
    crate::expr::loop_carried::enter(ctx, condition, update, body);
    let loop_proof_scope_id = ctx.next_loop_proof_scope_id();
    let byte_view_fallback = std::mem::take(&mut ctx.byte_view_fallback_loop);

    // Loop-invariant length hoisting peephole. Detect the very common
    // shape `for (...; i < arr.length; ...)` where `arr` is a local
    // that the body never mutates length-wise, and pre-load
    // `arr.length` into a stack slot before entering the cond block.
    // The length load inside the cond is then replaced with a load
    // from the slot — saves two instructions per iteration (the
    // `and` to unbox arr + the `ldr` of the length field) and lets
    // LLVM hoist a couple more downstream loads now that the slot
    // is the loop-invariant source of truth.
    //
    // Without this, LLVM's LICM declines to hoist the length load
    // because the loop body's `IndexSet` slow path (`js_array_set_f64
    // _extend`) is an external call that LLVM can't prove won't
    // modify the array's length field. We do the analysis ourselves
    // and only hoist when our (more domain-specific) walker can
    // prove the body won't change `arr.length`.
    //
    // Saves ~25-30% on `for (let i = 0; i < arr.length; i++) arr[i] = i`
    // and `for (let i = 0; i < arr.length; i++) for (let j = 0; j <
    // arr.length; j++) ...` patterns.
    // A precomputed bound replaces only the emitted length LOAD. Keep the
    // structural classification: bounded-index facts, buffer-width facts and
    // the counter's i32 slot are independent proofs consumed inside clones.
    let in_call_free_clone = !ctx.element_shape_loop_facts.is_empty()
        || !ctx.stable_packed_loop_facts.is_empty()
        || precomputed_i32_bound.is_some();
    // Inside a versioned clone the emitted blocks are scanned for calls and
    // the clone is dropped when one survived: the walker asks the facts
    // about program code (`crate::quiet`) only for the ordinary loop.
    let raw_hoist_classification: Option<LengthHoist> = condition
        .and_then(|cond| {
            classify_for_length_hoist_impl(ctx, cond, update, body, false, !in_call_free_clone)
        })
        // Check mode: a loop kept by a named length is one whose condition
        // block holds the witness (`named_len::witness`).
        .filter(|hoist| !(hoist.named && in_call_free_clone && crate::verify_facts::enabled()));
    // The facts hold the length where the walker stops (`held_len`).
    let held_by_facts = if raw_hoist_classification.is_none()
        && precomputed_i32_bound.is_none()
        && ctx.element_shape_loop_facts.is_empty()
        && ctx.stable_packed_loop_facts.is_empty()
    {
        condition.and_then(|cond| super::held_len::classify(ctx, cond, update, body))
    } else {
        None
    };
    let raw_hoist_classification =
        raw_hoist_classification.or(held_by_facts.map(|h| LengthHoist {
            arr_id: h.arr,
            counter_id: h.counter,
            op: perry_hir::CompareOp::Lt,
            lhs_addend: 0,
            buffer_bounds_width_units: None,
            named: false,
            quiet: false,
        }));
    let hoist_rejection = if raw_hoist_classification.is_none() && precomputed_i32_bound.is_none() {
        condition.and_then(|cond| classify_for_length_hoist_rejection(ctx, cond, update, body))
    } else {
        None
    };
    let hoist_classification: Option<LengthHoist> = raw_hoist_classification
        // `__arr_N` is the for-of desugar's holder — an ALIAS of the user's
        // iterable local. Body mutations go through the user's name
        // (`array.push(1)` → ArrayPush on the user id), so the walker above
        // can't see them against the holder id. Spec ForOf reads the live
        // length every step (array-expand/contract in test262), so never
        // hoist for desugared for-of loops; user-written `i < arr.length`
        // loops keep the peephole.
        .filter(|hoist| {
            !ctx.local_id_to_name
                .get(&hoist.arr_id)
                .is_some_and(|n| n.starts_with("__arr_"))
        });
    let held_by_facts = held_by_facts.filter(|_| hoist_classification.is_some());
    if let Some(held) = held_by_facts {
        ctx.held_lens.push(held);
    }
    if let Some(hoist) = hoist_classification {
        record_loop_array_length_effect(ctx, hoist.arr_id, LoopArrayLengthEffect::Preserves, true);
    } else if let Some(rejection) = hoist_rejection {
        record_loop_array_length_effect(ctx, rejection.arr_id, rejection.effect, false);
    }
    let hoisted_length_arr_id: Option<u32> = hoist_classification.map(|hoist| hoist.arr_id);
    // A facts-held loop's bounded read is `held_len`'s own.
    let hoisted_index_bounds_are_safe = held_by_facts.is_none()
        && hoist_classification.is_some_and(|hoist| {
            matches!(hoist.op, perry_hir::CompareOp::Lt)
                && hoist.lhs_addend == 0
                && loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
        });
    let hoisted_buffer_bounds_width = hoist_classification.and_then(|hoist| {
        hoist.buffer_bounds_width_units.filter(|_| {
            ctx.receiver_descriptors.contains_buffer_view(hoist.arr_id)
                && loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
        })
    });
    // Whether THIS site allocated the counter's i32 slot (vs. the Let site or
    // repsel Phase 1 having done so). Only the inserter removes at loop exit.
    let mut hoist_counter_i32_was_fresh = false;
    // #7480 step 4: inside a call-free-by-construction fast clone
    // (`lower_element_shape_versioned_for`)
    // the caller has ALREADY materialized the trip count and passed it in
    // `precomputed_i32_bound`, so the cond block never reads this slot. The
    // hoist would emit a `js_value_length_f64` call whose result nothing
    // consumes — and a call inside one of those clones does not make it slower,
    // it DELETES it: the clone's own call-free scan fails and the guard branches
    // unconditionally to the slow clone, leaving the fast blocks as unreachable
    // code with every IR-census assertion still passing. That is precisely how
    // `for (let j = 0; j < keep.length; j++) acc += keep[j].v` — #7480's own
    // kernel, and the reason the clone exists — got a clone it never entered.
    //
    // Only the LOAD is skipped. The bounded-index / buffer-width facts and the
    // i32 counter slot below are proofs and storage, not emitted work, and the
    // clone's other lowering may depend on them; suppressing those too would
    // trade one silent loss for another.
    let hoisted_length_slot: Option<String> = if let Some(hoist) = hoist_classification {
        let hoisted_slot = if in_call_free_clone {
            None
        } else {
            let arr_box_loaded = lower_expr(
                ctx,
                &perry_hir::Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(perry_hir::Expr::LocalGet(hoist.arr_id)),
                    property: "length".to_string(),
                },
            )?;
            let slot = ctx.func.alloca_entry(DOUBLE);
            ctx.block().store(DOUBLE, &arr_box_loaded, &slot);
            let installed = ctx
                .receiver_descriptors
                .materialize_cached_length(hoist.arr_id, slot.clone());
            debug_assert!(installed, "loop must own its cached-length descriptor");
            Some(slot)
        };
        // Also tell `lower_index_set_fast` (and similar sites) that
        // `arr[counter_id]` is statically inbounds for this body, so
        // it can skip the runtime length-load + bound check.
        if hoisted_index_bounds_are_safe {
            ctx.receiver_descriptors.materialize_bounded_index(
                hoist.arr_id,
                hoist.counter_id,
                loop_proof_scope_id,
            );
        }
        if let Some(bounds_width_units) = hoisted_buffer_bounds_width {
            ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
                index_local_id: hoist.counter_id,
                buffer_local_id: hoist.arr_id,
                scope_id: loop_proof_scope_id,
                bounds_width_units,
                bounds: BoundsState::Proven {
                    proof: BoundsProof::LoopGuard,
                },
            });
        }

        // If the counter is provably integer-valued (initialized from
        // an Integer literal, only mutated via Update ++/--), allocate
        // a parallel i32 slot. The Update lowering will keep it in sync,
        // and IndexGet/IndexSet will load the i32 directly instead of
        // emitting a `fptosi double → i32` on every iteration.
        //
        // Repsel Phase 1: when the counter ALREADY owns a slot — a
        // canonical-i32 counter (whose i32 slot is its only storage) or a
        // Let-site parallel shadow — reuse it instead of replacing it, and
        // track freshness so loop exit only removes what this site inserted.
        // Removing a canonical counter's slot at loop exit would strand the
        // local with no storage at all (every write keeps a reused slot in
        // sync, so keeping it registered is always valid).
        if ctx.integer_locals.contains(&hoist.counter_id)
            && !ctx.i32_counter_slots.contains_key(&hoist.counter_id)
            && let Some(counter_slot) = ctx.locals.get(&hoist.counter_id).cloned()
        {
            let i32_slot = ctx.func.alloca_entry(I32);
            // Initialize from the current double value.
            let cur_dbl = ctx.block().load(DOUBLE, &counter_slot);
            let cur_i32 = ctx.block().fptosi(DOUBLE, &cur_dbl, I32);
            ctx.block().store(I32, &cur_i32, &i32_slot);
            ctx.i32_counter_slots.insert(hoist.counter_id, i32_slot);
            hoist_counter_i32_was_fresh = true;
        }

        hoisted_slot
    } else {
        None
    };

    // If we have an i32 counter AND a hoisted length, pre-compute the
    // length as i32 so the loop condition can use `icmp slt/sle i32`
    // instead of `fcmp olt/ole double`. This eliminates the float counter fadd +
    // fcmp per iteration — saves ~2 instructions on the inner loop of
    // nested_loops and similar patterns.
    // Check mode: a facts-held loop keeps the condition's read of the
    // length, where the held length is compared with the live one
    // (`held_len::length_read`).
    let witnessed = held_by_facts.is_some() && crate::verify_facts::enabled();
    let i32_length_slot: Option<String> = if let Some(hoist) = hoist_classification {
        if let (false, Some(_), Some(len_dbl_slot)) = (
            witnessed,
            ctx.i32_counter_slots.get(&hoist.counter_id).cloned(),
            hoisted_length_slot.as_ref(),
        ) {
            let len_dbl = ctx.block().load(DOUBLE, len_dbl_slot);
            // A length past int32 has no `i32` (`held_len`): the counter's
            // `i32` never passes `i32::MAX`, so that is its bound.
            let len_dbl = match held_by_facts {
                Some(_) => super::held_len::int32_bound(ctx, &len_dbl),
                None => len_dbl,
            };
            let len_i32 = ctx.block().fptosi(DOUBLE, &len_dbl, I32);
            let slot = ctx.func.alloca_entry(I32);
            ctx.block().store(I32, &len_i32, &slot);
            Some(slot)
        } else {
            None
        }
    } else {
        None
    };

    // #9254 phase 3: once both the strict loop bound and its i32 storage are
    // concrete, validate a numeric receiver once for the dynamic extent of
    // this ordinary loop. Specialized clones keep precedence and own their
    // existing descriptors; this path is for the generic counted-loop tier.
    let ordinary_receiver_descriptor_installed = if !in_call_free_clone
        && held_by_facts.is_none()
        && hoisted_length_slot.is_some()
        && i32_length_slot.is_some()
    {
        hoist_classification.is_some_and(|hoist| {
            materialize_ordinary_counted_array_descriptor(ctx, hoist, update, body)
        })
    } else {
        false
    };
    // b2: cold-arm descriptors for the loop's other array reads.
    let skip = in_call_free_clone || ordinary_receiver_descriptor_installed;
    let cold_arm = super::descriptor_read::install_for(ctx, skip, condition, update, body);

    // Issue #168: when the `i < arr.length` peephole didn't fire, also
    // detect the simpler `i < n` shape where `n` is a statically proven
    // loop-invariant i32 local. Emitting `fptosi(n)` once at the loop head
    // and using `icmp slt i32 %i, %n.i32` in the condition block replaces
    // `fcmp olt double`, letting LLVM's SCEV model `i` as a clean integer
    // induction variable.
    let local_bound_classification: Option<(u32, u32, perry_hir::CompareOp)> =
        if hoist_classification.is_none() && precomputed_i32_bound.is_none() {
            condition.and_then(|cond| classify_for_local_bound(cond, update, body, ctx))
        } else {
            None
        };
    // Track whether *we* allocated the counter's i32 slot (vs. the Let
    // site having done so already).  Only the site that inserted should
    // remove it at loop exit to avoid disturbing a pre-existing slot.
    let local_bound_counter_i32_was_fresh: bool;
    let i32_local_bound_slot: Option<String> = if let Some((counter_id, bound_id, _op)) =
        local_bound_classification
    {
        // Allocate a parallel i32 slot for the counter if not already
        // present.  Counters that fall outside `integer_locals`
        // (e.g. `for (let i = 0; i < arr.length; i++)` where `i` is
        // captured by a closure or escapes) skip the Let-site
        // allocation; providing one here enables both `icmp slt i32`
        // in the condition and `add i32 1` in Update.
        let fresh = if !ctx.i32_counter_slots.contains_key(&counter_id) {
            if let Some(counter_slot) = ctx.locals.get(&counter_id).cloned() {
                let i32_slot = ctx.func.alloca_entry(I32);
                let cur_dbl = ctx.block().load(DOUBLE, &counter_slot);
                let cur_i32 = ctx.block().fptosi(DOUBLE, &cur_dbl, I32);
                ctx.block().store(I32, &cur_i32, &i32_slot);
                ctx.i32_counter_slots.insert(counter_id, i32_slot);
                true
            } else {
                false
            }
        } else {
            false
        };
        local_bound_counter_i32_was_fresh = fresh;
        // Hoist `fptosi(n)` to a fresh i32 alloca before the cond block
        // so LLVM sees a loop-invariant integer bound — critical for
        // SCEV / LoopVectorizer to recognize the induction variable.
        // Repsel Phase 1: a canonical-i32 bound has no double slot — its
        // i32 slot already holds the exact value, no conversion needed.
        if let Some((bound_i32_slot, _rep)) = crate::expr::canonical_local_i32_slot(ctx, bound_id) {
            let bound_i32 = ctx.block().load(I32, &bound_i32_slot);
            let slot = ctx.func.alloca_entry(I32);
            ctx.block().store(I32, &bound_i32, &slot);
            Some(slot)
        } else if let Some(bound_slot) = ctx.locals.get(&bound_id).cloned() {
            let bound_dbl = ctx.block().load(DOUBLE, &bound_slot);
            let bound_i32 = ctx.block().fptosi(DOUBLE, &bound_dbl, I32);
            let slot = ctx.func.alloca_entry(I32);
            ctx.block().store(I32, &bound_i32, &slot);
            Some(slot)
        } else {
            None
        }
    } else {
        local_bound_counter_i32_was_fresh = false;
        None
    };
    // Issue #168 follow-up: when neither the `arr.length` hoist nor the static
    // `i < n` peephole fired, try the runtime-guarded path. We emit a
    // finite-integral-i32 guard and `fptosi(n)` once here, in the pre-loop
    // block, so the cond block can pick an `icmp slt/sle i32` fast loop when
    // safe and fall back to the generic comparison otherwise.
    let dynamic_i32_bound: Option<DynamicI32Bound> = if try_dynamic_bound
        && hoist_classification.is_none()
        && local_bound_classification.is_none()
        && precomputed_i32_bound.is_none()
    {
        condition
            .and_then(|cond| classify_for_local_bound_dynamic(cond, update, body, ctx))
            .and_then(|(counter_id, bound_id, op)| {
                emit_guarded_i32_bound_with_start(
                    ctx,
                    CountedLoop {
                        counter_id,
                        bound_id,
                        op,
                        update,
                        body,
                    },
                    label_prefix,
                    None,
                    entry_literal_counter(ctx, init, counter_id),
                )
            })
    } else {
        None
    };
    let local_bound_index_bounds_are_safe =
        local_bound_classification.is_some_and(|(counter_id, _, op)| {
            matches!(op, perry_hir::CompareOp::Lt)
                && loop_counter_bounds_are_safe(ctx, counter_id, update, body)
        });
    if let Some((counter_id, bound_id, _op)) = local_bound_classification
        && local_bound_index_bounds_are_safe
    {
        if let Some(buffer_ids) = ctx.min_length_bounds.get(&bound_id).cloned() {
            for buffer_local_id in buffer_ids {
                // `Math.min(a.length, ...)` read the length once; the body
                // may run JS, which can detach a receiver whose length is
                // not fixed.
                if ctx
                    .receiver_descriptors
                    .buffer_view(buffer_local_id)
                    .is_some_and(|view| view.length_fixed)
                {
                    ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
                        index_local_id: counter_id,
                        buffer_local_id,
                        scope_id: loop_proof_scope_id,
                        bounds_width_units: 1,
                        bounds: BoundsState::Proven {
                            proof: BoundsProof::MinLength,
                        },
                    });
                }
            }
        }
        let alloc_bound_ids: Vec<u32> = ctx
            .receiver_descriptors
            .buffer_views()
            .filter_map(|(buffer_local_id, view)| match &view.length_source {
                Some(LengthSource::Local { id, addend }) if *id == bound_id && *addend >= 0 => {
                    Some(buffer_local_id)
                }
                _ => None,
            })
            .collect();
        for buffer_local_id in alloc_bound_ids {
            ctx.bounded_buffer_index_pairs.push(BoundedBufferIndex {
                index_local_id: counter_id,
                buffer_local_id,
                scope_id: loop_proof_scope_id,
                bounds_width_units: 1,
                bounds: BoundsState::Proven {
                    proof: BoundsProof::LoopGuard,
                },
            });
        }
    }
    if let Some(fact) = super::counter_range::classify_for_counter_range(
        init,
        condition,
        update,
        body,
        ctx,
        loop_proof_scope_id,
    ) {
        ctx.int_range_facts.push(fact);
    }

    // The loop over an immutable Number array (`walk_bound`): its counter is
    // below the Array's length in the body, and no other tier has the bound.
    let walk = if overflow_exit.is_none() {
        let bound = hoist_classification.is_none()
            && precomputed_i32_bound.is_none()
            && local_bound_classification.is_none()
            && dynamic_i32_bound.is_none();
        let scope = loop_proof_scope_id;
        walk_bound::install(ctx, init, condition, update, body, scope, bound)?
    } else {
        None
    };

    let cond_idx = ctx.new_block(&format!("{label_prefix}.cond"));
    let body_idx = ctx.new_block(&format!("{label_prefix}.body"));
    let update_idx = ctx.new_block(&format!("{label_prefix}.update"));
    let exit_idx = ctx.new_block(&format!("{label_prefix}.exit"));

    let cond_label = ctx.block_label(cond_idx);
    let body_label = ctx.block_label(body_idx);
    let update_label = ctx.block_label(update_idx);
    let exit_label = ctx.block_label(exit_idx);
    if let Some(fact) = ctx
        .stable_packed_loop_facts
        .last_mut()
        .filter(|fact| fact.u32_component_bound.is_some())
    {
        fact.u32_out_of_bounds_label = Some(update_label.clone());
    }

    // Branch from the block holding the init into the cond block.
    // R-POLL-AT-CALL: through the re-entry block, which a fired latch poll
    // also branches to, so the poll is outside the loop the optimizer sees.
    let reenter_idx = ctx.new_block(&format!("{label_prefix}.reenter"));
    let reenter_label = ctx.block_label(reenter_idx);
    ctx.block().br(&reenter_label);
    ctx.current_block = reenter_idx;
    ctx.block().br(&cond_label);

    // Cond block — fast i32 path when both counter and length are i32.
    ctx.current_block = cond_idx;
    // An overflow-exit counter whose exact value left i32 fails its guard:
    // leave before anything reads it.
    if let Some(state) = overflow_exit.filter(|state| state.checked) {
        let overflowed = ctx.block().load(I1, &state.flag_slot);
        let go_idx = ctx.new_block(&format!("{label_prefix}.cond.in_range"));
        let go_label = ctx.block_label(go_idx);
        ctx.block().cond_br(&overflowed, &exit_label, &go_label);
        ctx.current_block = go_idx;
    }
    if let Some(hoist) = hoist_classification.filter(|hoist| hoist.named || hoist.quiet) {
        named_len::witness(
            ctx,
            hoist.arr_id,
            hoisted_length_slot.as_deref(),
            hoist.named,
        )?;
    }
    let used_precomputed_i32_cond = if let Some((counter_id, bound_i32)) = &precomputed_i32_bound {
        // #6011: range-versioned fast copy — the caller already materialized
        // and validated the loop bound as i32 (finite, integral, in range),
        // and the matcher proved the strict `i < bound` shape with an
        // increment-only integer counter, so `icmp slt i32` is trip-count
        // exact.
        if let Some(ctr_i32_slot) = ctx.i32_counter_slots.get(counter_id).cloned() {
            let ctr = ctx.block().load(I32, &ctr_i32_slot);
            let cmp = ctx.block().icmp_slt(I32, &ctr, bound_i32);
            ctx.block().cond_br(&cmp, &body_label, &exit_label);
            true
        } else {
            false
        }
    } else {
        false
    };
    let used_i32_cond = if used_precomputed_i32_cond {
        true
    } else if let Some(walk) = &walk {
        walk_bound::emit_cond(ctx, walk, &body_label, &exit_label);
        true
    } else if let (Some(hoist), Some(len_i32_slot)) = (hoist_classification, &i32_length_slot) {
        // Existing path: `i < arr.length` / `i <= arr.length` with
        // hoisted i32 length.
        if let Some(ctr_i32_slot) = ctx.i32_counter_slots.get(&hoist.counter_id).cloned() {
            let mut ctr = ctx.block().load(I32, &ctr_i32_slot);
            if hoist.lhs_addend != 0 {
                ctr = ctx.block().add(I32, &ctr, &hoist.lhs_addend.to_string());
            }
            let len = ctx.block().load(I32, len_i32_slot);
            let cmp = match hoist.op {
                perry_hir::CompareOp::Le => ctx.block().icmp_sle(I32, &ctr, &len),
                _ => ctx.block().icmp_slt(I32, &ctr, &len),
            };
            ctx.block().cond_br(&cmp, &body_label, &exit_label);
            true
        } else {
            false
        }
    } else if let (Some((counter_id, _, op)), Some(bound_i32_slot)) =
        (local_bound_classification, &i32_local_bound_slot)
    {
        // Issue #168: `i < n` / `i <= n` where `n` is statically proven
        // safe for unguarded i32 materialization. The fptosi(n) was
        // hoisted above; use icmp i32.
        if let Some(ctr_i32_slot) = ctx.i32_counter_slots.get(&counter_id).cloned() {
            let ctr = ctx.block().load(I32, &ctr_i32_slot);
            let bound = ctx.block().load(I32, bound_i32_slot);
            let cmp = match op {
                perry_hir::CompareOp::Le => ctx.block().icmp_sle(I32, &ctr, &bound),
                _ => ctx.block().icmp_slt(I32, &ctr, &bound),
            };
            ctx.block().cond_br(&cmp, &body_label, &exit_label);
            true
        } else {
            false
        }
    } else if let Some(ref dyn_bound) = dynamic_i32_bound {
        // Issue #168 follow-up: `i < n` / `i <= n` with a runtime-guarded
        // local bound. Branch on the one-time guard flag hoisted above: the
        // fast loop uses `icmp`, and the slow loop keeps full JS comparison
        // semantics. The branch is loop-invariant, so LLVM's LoopUnswitch peels
        // it into two loops at -O2+; even unswitched, the hot path executes
        // pure integer compares with no per-iteration `sitofp` / call.
        //
        // #6072: when the counter's i32 slot is loop-private, the slow cond
        // below re-lowers the condition with the counter absent from
        // `ctx.i32_counter_slots`, so it reads the f64 slot — the one the
        // `Update` lowering keeps at exact JS semantics. That is what makes a
        // guard failure (e.g. a bound past `INT32_MAX`) merely slow instead of
        // an infinite loop over a wrapped counter.
        let ctr_i32_slot = dyn_bound.counter_i32_slot.clone();
        let fast_idx = ctx.new_block(&format!("{label_prefix}.cond.fast"));
        let slow_idx = ctx.new_block(&format!("{label_prefix}.cond.slow"));
        let fast_label = ctx.block_label(fast_idx);
        let slow_label = ctx.block_label(slow_idx);
        let flag = ctx.block().load(I1, &dyn_bound.flag_slot);
        ctx.block().cond_br(&flag, &fast_label, &slow_label);

        // Fast path: integer induction variable + `icmp`.
        ctx.current_block = fast_idx;
        let ctr = ctx.block().load(I32, &ctr_i32_slot);
        let bound = ctx.block().load(I32, &dyn_bound.bound_i32_slot);
        let cmp = match dyn_bound.op {
            perry_hir::CompareOp::Le => ctx.block().icmp_sle(I32, &ctr, &bound),
            _ => ctx.block().icmp_slt(I32, &ctr, &bound),
        };
        ctx.block().cond_br(&cmp, &body_label, &exit_label);

        // Slow path: generic per-iteration comparison (full coercion).
        ctx.current_block = slow_idx;
        if let Some(cond_expr) = condition {
            let i1 = lower_test(ctx, cond_expr)?;
            ctx.block().cond_br(&i1, &body_label, &exit_label);
        } else {
            ctx.block().br(&body_label);
        }
        true
    } else {
        false
    };
    if !used_i32_cond {
        if let Some(cond_expr) = condition {
            let i1 = lower_test(ctx, cond_expr)?;
            ctx.block().cond_br(&i1, &body_label, &exit_label);
        } else {
            // `for (;;)` — unconditional jump into the body. May be an
            // infinite loop unless the body contains a `break`.
            ctx.block().br(&body_label);
        }
    }

    // Push break/continue targets so nested `break`/`continue` know where
    // to jump. For for-loops, continue runs the update step.
    ctx.loop_targets
        .push((update_label.clone(), exit_label.clone(), ctx.try_depth));

    // If this for-loop has a pending label (from an enclosing Stmt::Labeled),
    // register it so `break label;` / `continue label;` resolve here.
    let consumed_labels = super::take_loop_labels(ctx, body);
    let previous_region_id = ctx.active_region_id.clone();
    for lbl in &consumed_labels {
        ctx.label_targets.insert(
            lbl.clone(),
            (update_label.clone(), exit_label.clone(), ctx.try_depth),
        );
    }
    if let Some(lbl) = consumed_labels.last() {
        ctx.active_region_id = Some(ctx.region_id_for_label(lbl));
    }
    let latch_tag = crate::inst::LoopTag::for_loop(
        consumed_labels
            .last()
            .map(|lbl| ctx.region_id_for_label(lbl)),
        byte_view_fallback,
    );

    // Body block.
    ctx.current_block = body_idx;
    super::versioned_indexed_loop::emit_iteration_guard(ctx);
    let loop_counter_id = match init {
        Some(Stmt::Let { id, .. }) => Some(*id),
        _ => None,
    };
    super::stable_packed_loop::emit_iteration_guard(ctx, loop_counter_id)?;
    if let Some(cond) = condition {
        let mut guarded =
            crate::expr::guarded_buffer_indices_for_condition(ctx, cond, loop_proof_scope_id);
        guarded.retain(|fact| loop_counter_bounds_are_safe(ctx, fact.index_local_id, update, body));
        ctx.guarded_buffer_index_pairs.extend(guarded);
    }
    lower_stmts(ctx, body)?;
    clear_loop_body_shadow_slots(ctx, body);
    // Issue #74: insert an empty `asm sideeffect` in bodies whose
    // statements are all LLVM-pure (local-only arithmetic, no calls,
    // no heap mutation). Without this, clang -O3's loop-deletion
    // pass folds patterns like `for (let i=0;i<N;i++) sum+=1;` to
    // `sum=N` and eliminates the loop entirely — so two `Date.now()`
    // calls bracketing the loop end up adjacent in the binary and
    // report 0ms wall-clock. The barrier emits zero machine
    // instructions but is opaque to IndVarSimplify.
    if !ctx.block().is_terminated() && body_needs_asm_barrier(body) {
        ctx.block().asm_sideeffect_barrier();
    }
    if !ctx.block().is_terminated() {
        ctx.block().br(&update_label);
    }

    // Update block.
    ctx.current_block = update_idx;
    if let Some(update_expr) = update {
        match overflow_exit {
            Some(state) => {
                // The fused exit flag needs a step that never decreases.
                let step_nonneg = match overflow_exit_step_operand(update_expr, state.counter_id) {
                    None => true,
                    Some(perry_hir::Expr::Integer(n)) => (0..=i64::from(i32::MAX)).contains(n),
                    Some(_) => false,
                };
                let guard = hoist_classification
                    .filter(|h| h.counter_id == state.counter_id && h.lhs_addend == 0)
                    .zip(i32_length_slot.as_deref())
                    .filter(|_| state.checked && step_nonneg)
                    .map(|(h, slot)| (slot, h.op));
                emit_overflow_exit_step(ctx, state, update_expr, guard)?
            }
            None => {
                // The update's value is discarded (`FnCtx::discard_this_expr`).
                ctx.discard_this_expr = true;
                let _ = lower_expr(ctx, update_expr)?;
            }
        }
    }
    // #6072: a loop-private i32 counter is invisible to the `Update` lowering
    // (it is not in `ctx.i32_counter_slots`), so advance it here. The classifier
    // proved the update is exactly `counter++` and that nothing else writes the
    // counter, so this stays in lockstep with the f64 slot. The `add` wraps
    // (LLVM `add` without `nsw`) if the guard failed, but nothing reads this
    // slot then — only the fast cond block does, and it is unreachable with a
    // false flag.
    if let Some(ref dyn_bound) = dynamic_i32_bound
        && dyn_bound.counter_is_private
        && !ctx.block().is_terminated()
    {
        let slot = dyn_bound.counter_i32_slot.clone();
        let blk = ctx.block();
        let cur = blk.load(I32, &slot);
        let next = blk.add(I32, &cur, "1");
        blk.store(I32, &next, &slot);
    }
    if !ctx.block().is_terminated() {
        let controls: Vec<&perry_hir::Expr> = condition.into_iter().chain(update).collect();
        super::safepoint::emit_gc_loop_latch_safepoint(ctx, body, &controls, &reenter_label);
        ctx.block().br_latch(&cond_label, latch_tag);
    }
    ctx.active_region_id = previous_region_id;

    ctx.loop_targets.pop();

    super::descriptor_read::uninstall(ctx, cold_arm);
    if ordinary_receiver_descriptor_installed {
        let arr_id = hoisted_length_arr_id.expect("installed descriptor has a length receiver");
        let removed = ctx.receiver_descriptors.dematerialize(arr_id);
        debug_assert!(removed, "loop owns the receiver descriptor it installed");
    }

    // Pop the hoisted-length entry so nested loops or sibling loops
    // don't see a stale slot. Repsel Phase 1: only when THIS site inserted
    // it — a canonical-i32 counter's slot is its ONLY storage and must
    // survive the loop (a Let-site parallel shadow is likewise maintained
    // by every write and stays registered).
    if hoist_counter_i32_was_fresh && let Some(hoist) = hoist_classification {
        ctx.i32_counter_slots.remove(&hoist.counter_id);
    }
    if hoisted_length_slot.is_some() {
        let arr_id = hoisted_length_arr_id.expect("a cached length has a receiver");
        let removed = ctx.receiver_descriptors.dematerialize_cached_length(arr_id);
        debug_assert!(removed, "loop must retire its cached-length descriptor");
    }
    if held_by_facts.is_some() {
        ctx.held_lens.pop();
    }
    let _ = hoisted_length_slot;
    // Pop the i32 counter slot we inserted for the `i < n` number-bound
    // path, but only if *we* were the ones that inserted it (the Let site
    // may have already provided a slot, which should outlive the loop).
    if local_bound_counter_i32_was_fresh
        && let Some((counter_id, _, _)) = local_bound_classification
    {
        ctx.i32_counter_slots.remove(&counter_id);
    }
    let _ = i32_local_bound_slot;
    // The runtime-guarded `any`-bound path needs no cleanup: it either reuses
    // the counter's existing (Let-site) i32 slot or keeps its own private one
    // out of `ctx.i32_counter_slots` entirely (#6072).
    let _ = dynamic_i32_bound;
    ctx.receiver_descriptors
        .dematerialize_scope(loop_proof_scope_id);
    ctx.bounded_buffer_index_pairs
        .retain(|fact| fact.scope_id != loop_proof_scope_id);
    ctx.guarded_buffer_index_pairs
        .retain(|fact| fact.scope_id != loop_proof_scope_id);
    ctx.int_range_facts
        .retain(|fact| fact.scope_id != loop_proof_scope_id);

    // Exit block — subsequent statements continue here.
    ctx.current_block = exit_idx;
    Ok(())
}
