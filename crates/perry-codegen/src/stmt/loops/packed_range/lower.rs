//! Lowering a matched range loop to its guarded fast clone and slow path.

use super::*;
use crate::stmt::loops::for_loop::generic::ForParts;
use crate::stmt::loops::packed_range::guards::RangeProofs;
use crate::stmt::loops::packed_range::masked_window_tier::WindowTier;
use crate::stmt::stable_packed_accumulator::ProvenReads;
use crate::types::{DOUBLE, I1, I32};

/// Collect the body's numeric reduce accumulators for a packed fast clone
/// and emit one Number tag test each in the current (fast preheader) block,
/// branching to the slow preheader when any holds a non-Number — the
/// induction base case, exactly like the stable-packed clone's admission.
/// The returned ids open the clone's 5L Number scope
/// (`materialize_number_locals`), which `local_is_number` answers from so `s += arr[i]` lowers to a native
/// `fadd` instead of `js_dynamic_string_or_number_add` per iteration.
/// Range-loop wrapper: accumulators are collected against the loop's single
/// counter-accessed array (the `arr[counter]` leaf of the accumulator walk).
/// Multiple counter-accessed arrays decline — no admitted leaf would span
/// them all.
fn emit_range_loop_accumulator_admission(
    ctx: &mut FnCtx<'_>,
    matched: &PackedF64RangeLoop,
    body: &[Stmt],
    slow_pre_label: &str,
    block_prefix: &str,
) -> PackedAccumulatorScope {
    // The accumulator walk now takes the whole guarded array SET — the old
    // single-array restriction ("no admitted leaf spans them all") was the
    // reason `sum = sum + a[..] * b[..]` never earned its number proof, and
    // every k-iteration of matmul wrote `sum` through a boxed shadow-slot
    // store with a barrier. Every array in the set is validated by the same
    // AND-reduced entry guard, so a read of any of them inside the clone is a
    // Number by the same argument that held for one.
    let array_ids: std::collections::BTreeSet<u32> =
        matched.arrays.iter().map(|a| a.array_id).collect();
    let masked_reads_validated = matched.arrays.iter().any(|a| a.stat.is_some());
    let affine_reads = matched.arrays.iter().any(|a| a.affine);
    let scope = emit_packed_numeric_accumulator_admission(
        ctx,
        body,
        &array_ids,
        matched.counter_id,
        slow_pre_label,
        block_prefix,
        ProvenReads {
            // The range tier publishes `window_validated: true` and its loads are
            // hole-checked, so an `a[i +/- c]` read is lowered inline and yields a
            // Number. See `accumulator_rhs_is_numeric`.
            offset_reads_inlined: true,
            masked_reads_validated,
            affine_reads,
            foreign_reads_tested: false,
        },
    );
    clone_body::assert_tested_as_judged(&scope.accumulators, matched.counter_id, &matched.numbers);
    scope
}

pub(in crate::stmt::loops) fn lower_packed_f64_range_versioned_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    let Some(matched) = match_packed_f64_range_loop(ctx, init, condition, update, body) else {
        return Ok(false);
    };
    // The inline load/store fast paths read the counter through its i32
    // shadow slot; without one the versioned copy would win nothing.
    let mut counter_i32_was_fresh = false;
    if !ctx.i32_counter_slots.contains_key(&matched.counter_id) {
        // The Let site only allocates the shadow for *directly* index-used
        // locals; a masked index (`S[i & 1023]`) hides the counter from that
        // analysis. With a CONSTANT bound the counter provably stays in i32
        // range (the matcher caps constants at `i32::MAX - 64`), so allocate
        // the parallel slot here — mirroring the `i < n` local-bound path in
        // `lower_for`. Runtime local bounds keep requiring a pre-existing
        // slot (their range is only proven inside this lowering, after the
        // slot would already be live).
        if !matches!(matched.bound, PackedF64RangeLoopBound::Constant(_))
            || !ctx.integer_locals.contains(&matched.counter_id)
        {
            return Ok(false);
        }
        let Some(counter_slot) = ctx.locals.get(&matched.counter_id).cloned() else {
            return Ok(false);
        };
        let i32_slot = ctx.func.alloca_entry(I32);
        let cur_dbl = ctx.block().load(DOUBLE, &counter_slot);
        let cur_i32 = ctx.block().fptosi(DOUBLE, &cur_dbl, I32);
        ctx.block().store(I32, &cur_i32, &i32_slot);
        ctx.i32_counter_slots.insert(matched.counter_id, i32_slot);
        counter_i32_was_fresh = true;
    }

    // Cache loop-invariant module-global reads (e.g. `alpha` in the EMA
    // recurrence) into entry stack slots and alias them into `ctx.locals`
    // for the duration of both loop copies. The matched body cannot write
    // them (its only writable target is the top-level LocalSet, which is
    // excluded) and contains no calls/closures/awaits, so the cached value
    // is exact for the whole loop — and, unlike a `@perry_global_*` load,
    // a non-escaping alloca is promotable to a register even with the fast
    // loop's raw inttoptr element stores in the way.
    //
    // #10743: the GUARDED CLONES lower `fast_body` — the body as written
    // unless the compound-assignment alias fold rewrote it. The SLOW clone
    // always lowers `body`, so a failed guard executes the evaluation order
    // the specification requires. Caching a module global is shared by both
    // copies, which stays correct for the folded shape by the same argument
    // as for every other matched body: it contains no call, closure or await,
    // so nothing can write the global between the two loop entries.
    let fast_body: &[Stmt] = matched.fast_body.as_deref().unwrap_or(body);
    let written_local = match fast_body {
        [Stmt::Expr(perry_hir::Expr::LocalSet(id, _))] => Some(*id),
        _ => None,
    };
    let mut global_override_ids: Vec<u32> = Vec::new();
    for gid in packed_f64_range_loop_invariant_global_reads(ctx, fast_body, written_local) {
        let Some(global_name) = ctx.module_globals.get(&gid).cloned() else {
            continue;
        };
        let slot = ctx.func.alloca_entry(DOUBLE);
        // #11590: the cache is a COPY of a GC root, so it must be a root too.
        // Both clones' entry guards are runtime calls, and the SLOW clone
        // polls on its back-edge and reaches `js_dyn_index_set_strict` (which
        // grows the array) every iteration. An evacuating minor rewrites
        // `@perry_global_*` but not a bare alloca, so an unrooted cache of a
        // heap receiver (`let d: any = []; for (…) d[j] = …` with `d` read by
        // some function) handed from-space to the very next store. A value
        // proven non-pointer by the shared shadow-slot predicate stays a bare,
        // register-promotable alloca, which is what the cache exists for.
        let may_hold_pointer = !crate::expr::expr_is_known_non_pointer_shadow_value(
            ctx,
            &perry_hir::Expr::LocalGet(gid),
        );
        if may_hold_pointer {
            // `root_entry_alloca` hoists the bind into entry setup, so seed
            // the slot before the collector can dereference it.
            let undefined =
                crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            ctx.func.entry_allocas_push_store(DOUBLE, &undefined, &slot);
        }
        let val = crate::codegen::global_transfer::load_module_global(ctx, gid, &global_name);
        ctx.block().store(DOUBLE, &val, &slot);
        if may_hold_pointer {
            crate::expr::root_entry_alloca(ctx, &slot);
        }
        ctx.locals.insert(gid, slot);
        global_override_ids.push(gid);
    }

    let fast_pre_idx = ctx.new_block("packed_f64_range.loop.fast.preheader");
    let slow_pre_idx = ctx.new_cold_block("packed_f64_range.loop.slow.preheader");
    let merge_idx = ctx.new_block("packed_f64_range.loop.merge");
    let fast_pre_label = ctx.block_label(fast_pre_idx);
    let slow_pre_label = ctx.block_label(slow_pre_idx);
    let merge_label = ctx.block_label(merge_idx);

    let bound_i32: String = match matched.bound {
        PackedF64RangeLoopBound::Constant(k) => k.to_string(),
        PackedF64RangeLoopBound::Local(bound_id) => {
            // One-time finite-integral-i32 materialization of the bound.
            // Non-number / NaN / fractional / out-of-range bounds keep full
            // JS trip-count semantics in the slow loop. The upper cap leaves
            // room for `bound + max_offset` in i32. The fptosi lives in its
            // own guarded block so its result is never poison when used.
            let bound_d = lower_expr(ctx, &perry_hir::Expr::LocalGet(bound_id))?;
            let is_number = emit_js_value_is_number(ctx, &bound_d);
            let range_idx = ctx.new_block("packed_f64_range.bound.range");
            let convert_idx = ctx.new_block("packed_f64_range.bound.convert");
            let guards_idx = ctx.new_block("packed_f64_range.guards");
            let range_label = ctx.block_label(range_idx);
            let convert_label = ctx.block_label(convert_idx);
            let guards_label = ctx.block_label(guards_idx);
            ctx.block()
                .cond_br(&is_number, &range_label, &slow_pre_label);

            ctx.current_block = range_idx;
            let ge_zero = ctx.block().fcmp("oge", &bound_d, "0.0");
            let le_max = {
                let max_literal = format!(
                    "{:.1}",
                    (i64::from(i32::MAX) - PACKED_F64_RANGE_LOOP_MAX_OFFSET) as f64
                );
                ctx.block().fcmp("ole", &bound_d, &max_literal)
            };
            let in_range = ctx.block().and(I1, &ge_zero, &le_max);
            ctx.block()
                .cond_br(&in_range, &convert_label, &slow_pre_label);

            ctx.current_block = convert_idx;
            let bound_i32 = ctx.block().fptosi(DOUBLE, &bound_d, I32);
            let roundtrip = ctx.block().sitofp(I32, &bound_i32, DOUBLE);
            let is_integral = ctx.block().fcmp("oeq", &roundtrip, &bound_d);
            ctx.block()
                .cond_br(&is_integral, &guards_label, &slow_pre_label);

            ctx.current_block = guards_idx;
            bound_i32
        }
    };

    if matched.dense {
        // #6750 follow-up: typed-array tiers ahead of the plain-array guard
        // chain, for loops whose accessed bindings include at least one with
        // no usable static type (an `any` parameter — the bcryptjs shape; a
        // declared `number[]` loop keeps exactly the previous tier chain and
        // never pays a probe). One O(1) probe per array classifies the actual
        // runtime receiver; when every array agrees on Int32Array / Uint32Array
        // / Float64Array the matching fast copy loads elements inline through
        // the hoisted data pointer (width-correct, no per-access call). Any
        // disagreement or non-TA receiver falls through to the plain tiers,
        // whose runtime guards reject typed arrays. Counter-offset accesses
        // keep assuming plain raw-f64 storage, so the TA tiers require every
        // access to carry a static window.
        let has_stores = matched.arrays.iter().any(|access| access.written);
        // The TA tiers' fast copies hoist a data pointer and serve READS only;
        // a store-admitting body would fall to a generic per-store call inside
        // the "call-free" copy. Store loops skip straight to the plain tiers.
        //
        // Their preheaders test no accumulator either.
        let ta_tiers_apply = !has_stores
            && matched.proven_without_number_tests
            && matched
                .arrays
                .iter()
                .all(|access| access.counter.is_none() && access.stat.is_some())
            && matched
                .arrays
                .iter()
                .any(|access| !local_is_number_array(ctx, access.array_id));
        if ta_tiers_apply {
            let ta_i32_pre_idx = ctx.new_block("packed_f64_range.loop.ta_i32.preheader");
            let ta_u32_pre_idx = ctx.new_block("packed_f64_range.loop.ta_u32.preheader");
            let ta_f64_pre_idx = ctx.new_block("packed_f64_range.loop.ta_f64.preheader");
            let ta_try_u32_idx = ctx.new_block("packed_f64_range.ta.try_u32");
            let ta_try_f64_idx = ctx.new_block("packed_f64_range.ta.try_f64");
            let ta_plain_idx = ctx.new_block("packed_f64_range.ta.plain");
            let ta_i32_pre_label = ctx.block_label(ta_i32_pre_idx);
            let ta_u32_pre_label = ctx.block_label(ta_u32_pre_idx);
            let ta_f64_pre_label = ctx.block_label(ta_f64_pre_idx);
            let ta_try_u32_label = ctx.block_label(ta_try_u32_idx);
            let ta_try_f64_label = ctx.block_label(ta_try_f64_idx);
            let ta_plain_label = ctx.block_label(ta_plain_idx);

            let (kind0, all_same) = emit_masked_window_ta_probes(ctx, &matched)?;
            // Kind codes: keep in sync with MASKED_WINDOW_TA_KIND_* in
            // perry-runtime/src/typed_feedback.rs.
            let tier_select = |ctx: &mut FnCtx<'_>, code: &str| {
                let is_code = ctx.block().icmp_eq(I32, &kind0, code);
                match &all_same {
                    Some(same) => ctx.block().and(I1, same, &is_code),
                    None => is_code,
                }
            };
            let is_i32 = tier_select(ctx, "1");
            ctx.block()
                .cond_br(&is_i32, &ta_i32_pre_label, &ta_try_u32_label);
            ctx.current_block = ta_try_u32_idx;
            let is_u32 = tier_select(ctx, "2");
            ctx.block()
                .cond_br(&is_u32, &ta_u32_pre_label, &ta_try_f64_label);
            ctx.current_block = ta_try_f64_idx;
            let is_f64 = tier_select(ctx, "3");
            ctx.block()
                .cond_br(&is_f64, &ta_f64_pre_label, &ta_plain_label);

            ctx.current_block = ta_i32_pre_idx;
            lower_masked_window_ta_tier(
                ctx,
                &matched,
                ForParts {
                    init,
                    condition,
                    update,
                    body: fast_body,
                },
                WindowTier {
                    guard_id: "masked_window_ta_i32",
                    loop_label: "for.packed_f64_range_fast_ta_i32",
                    values_i32: true,
                    make_elem: |data_ptr| crate::expr::MaskedWindowElem::TaI32 { data_ptr },
                    bound_i32: &bound_i32,
                    slow_label: &slow_pre_label,
                    merge_label: &merge_label,
                },
            )?;
            ctx.current_block = ta_u32_pre_idx;
            lower_masked_window_ta_tier(
                ctx,
                &matched,
                ForParts {
                    init,
                    condition,
                    update,
                    body: fast_body,
                },
                WindowTier {
                    guard_id: "masked_window_ta_u32",
                    loop_label: "for.packed_f64_range_fast_ta_u32",
                    values_i32: false,
                    make_elem: |data_ptr| crate::expr::MaskedWindowElem::TaU32 { data_ptr },
                    bound_i32: &bound_i32,
                    slow_label: &slow_pre_label,
                    merge_label: &merge_label,
                },
            )?;
            ctx.current_block = ta_f64_pre_idx;
            lower_masked_window_ta_tier(
                ctx,
                &matched,
                ForParts {
                    init,
                    condition,
                    update,
                    body: fast_body,
                },
                WindowTier {
                    guard_id: "masked_window_ta_f64",
                    loop_label: "for.packed_f64_range_fast_ta_f64",
                    values_i32: false,
                    make_elem: |data_ptr| crate::expr::MaskedWindowElem::TaF64 { data_ptr },
                    bound_i32: &bound_i32,
                    slow_label: &slow_pre_label,
                    merge_label: &merge_label,
                },
            )?;
            ctx.current_block = ta_plain_idx;
        }

        // Read-only dense mode: two guard tiers. The i32 tier additionally
        // proves every window value is an i32-representable integer, so its
        // fast copy materializes loads with a bare exact `fptosi` (bit-mixing
        // chains stay in integer registers); the f64 tier keeps raw-double
        // loads for float lookup tables. Either failing falls through.
        //
        // A store-admitting dense loop uses ONLY the f64 tier: a store of a
        // genuine double could break the i32 tier's all-slots-i32 loading
        // proof mid-loop, and the f64 tier's raw loads/stores need no such
        // claim.
        if has_stores {
            let (ok_f64, _) = emit_packed_f64_range_guards(
                ctx,
                &matched,
                &bound_i32,
                "js_typed_feedback_packed_f64_range_loop_guard_dense",
                "packed_f64_range_loop_guard_dense",
            )?;
            ctx.block()
                .cond_br(&ok_f64, &fast_pre_label, &slow_pre_label);
        } else {
            let try_f64_idx = ctx.new_block("packed_f64_range.dense.try_f64");
            let try_f64_label = ctx.block_label(try_f64_idx);
            let fast_i32_pre_idx = ctx.new_block("packed_f64_range.loop.fast_i32.preheader");
            let fast_i32_pre_label = ctx.block_label(fast_i32_pre_idx);

            let (ok_i32, _) = emit_packed_f64_range_guards(
                ctx,
                &matched,
                &bound_i32,
                "js_typed_feedback_packed_f64_range_loop_guard_dense_i32",
                "packed_f64_range_loop_guard_dense_i32",
            )?;
            ctx.block()
                .cond_br(&ok_i32, &fast_i32_pre_label, &try_f64_label);

            ctx.current_block = try_f64_idx;
            let (ok_f64, _) = emit_packed_f64_range_guards(
                ctx,
                &matched,
                &bound_i32,
                "js_typed_feedback_packed_f64_range_loop_guard_dense",
                "packed_f64_range_loop_guard_dense",
            )?;
            ctx.block()
                .cond_br(&ok_f64, &fast_pre_label, &slow_pre_label);

            ctx.current_block = fast_i32_pre_idx;
            let scope_i32 = ctx.next_loop_proof_scope_id();
            let mut acc_scope = emit_range_loop_accumulator_admission(
                ctx,
                &matched,
                fast_body,
                &slow_pre_label,
                "packed_f64_range.fast_i32",
            );
            let range_receiver_ids: Vec<u32> = matched
                .arrays
                .iter()
                .map(|access| access.array_id)
                .collect();
            acc_scope.hoist_receivers(ctx, &range_receiver_ids);
            let fact_side_exit = acc_scope.fact_side_exit(&slow_pre_label);
            push_packed_f64_range_facts(
                ctx,
                &matched,
                scope_i32,
                "packed_f64_range_loop_guard_dense_i32",
                &fact_side_exit,
                RangeProofs {
                    values_i32: true,
                    allow_masked_stores: false,
                    numeric_accumulators: &acc_scope.accumulators,
                    affine_window_proven: &Default::default(),
                },
            );
            let saved_stride = ctx.poll_stride_counter_slot.take();
            ctx.poll_stride_counter_slot = ctx.i32_counter_slots.get(&matched.counter_id).cloned();
            let copy = clone_body::begin_copy(ctx);
            clone_body::lower_checked_copy(ctx, |ctx| {
                lower_for_after_init_with_i32_bound(
                    ctx,
                    init,
                    condition,
                    update,
                    fast_body,
                    "for.packed_f64_range_fast_i32",
                    Some((matched.counter_id, bound_i32.clone())),
                )
            })?;
            clone_body::enter_only_if_leaf(ctx, copy, "range", matched.counter_id, &slow_pre_label);
            ctx.poll_stride_counter_slot = saved_stride;
            ctx.receiver_descriptors.dematerialize_scope(scope_i32);
            acc_scope.finish(ctx);
            if !ctx.block().is_terminated() {
                ctx.block().br(&merge_label);
            }
        }

        ctx.current_block = fast_pre_idx;
        let scope_f64 = ctx.next_loop_proof_scope_id();
        let mut acc_scope = emit_range_loop_accumulator_admission(
            ctx,
            &matched,
            fast_body,
            &slow_pre_label,
            "packed_f64_range.fast",
        );
        let range_receiver_ids: Vec<u32> = matched
            .arrays
            .iter()
            .map(|access| access.array_id)
            .collect();
        acc_scope.hoist_receivers(ctx, &range_receiver_ids);
        let fact_side_exit = acc_scope.fact_side_exit(&slow_pre_label);
        push_packed_f64_range_facts(
            ctx,
            &matched,
            scope_f64,
            "packed_f64_range_loop_guard_dense",
            &fact_side_exit,
            RangeProofs {
                values_i32: false,
                allow_masked_stores: has_stores,
                numeric_accumulators: &acc_scope.accumulators,
                affine_window_proven: &Default::default(),
            },
        );
        let saved_stride = ctx.poll_stride_counter_slot.take();
        ctx.poll_stride_counter_slot = ctx.i32_counter_slots.get(&matched.counter_id).cloned();
        let copy = clone_body::begin_copy(ctx);
        clone_body::lower_checked_copy(ctx, |ctx| {
            lower_for_after_init_with_i32_bound(
                ctx,
                init,
                condition,
                update,
                fast_body,
                "for.packed_f64_range_fast",
                Some((matched.counter_id, bound_i32.clone())),
            )
        })?;
        clone_body::enter_only_if_leaf(ctx, copy, "range", matched.counter_id, &slow_pre_label);
        ctx.poll_stride_counter_slot = saved_stride;
        ctx.receiver_descriptors.dematerialize_scope(scope_f64);
        acc_scope.finish(ctx);
        if !ctx.block().is_terminated() {
            ctx.block().br(&merge_label);
        }
    } else {
        let (all_guards_ok, affine_window_proven) = emit_packed_f64_range_guards(
            ctx,
            &matched,
            &bound_i32,
            "js_typed_feedback_packed_f64_range_loop_guard",
            "packed_f64_range_loop_guard",
        )?;
        ctx.block()
            .cond_br(&all_guards_ok, &fast_pre_label, &slow_pre_label);

        let packed_scope_id = ctx.next_loop_proof_scope_id();

        ctx.current_block = fast_pre_idx;
        let mut acc_scope = emit_range_loop_accumulator_admission(
            ctx,
            &matched,
            fast_body,
            &slow_pre_label,
            "packed_f64_range.classic",
        );
        let range_receiver_ids: Vec<u32> = matched
            .arrays
            .iter()
            .map(|access| access.array_id)
            .collect();
        acc_scope.hoist_receivers(ctx, &range_receiver_ids);
        let fact_side_exit = acc_scope.fact_side_exit(&slow_pre_label);
        push_packed_f64_range_facts(
            ctx,
            &matched,
            packed_scope_id,
            "packed_f64_range_loop_guard",
            &fact_side_exit,
            RangeProofs {
                values_i32: false,
                allow_masked_stores: false,
                numeric_accumulators: &acc_scope.accumulators,
                affine_window_proven: &affine_window_proven,
            },
        );
        let saved_stride = ctx.poll_stride_counter_slot.take();
        ctx.poll_stride_counter_slot = ctx.i32_counter_slots.get(&matched.counter_id).cloned();
        let copy = clone_body::begin_copy(ctx);
        clone_body::lower_checked_copy(ctx, |ctx| {
            lower_for_after_init_with_i32_bound(
                ctx,
                init,
                condition,
                update,
                fast_body,
                "for.packed_f64_range_fast",
                Some((matched.counter_id, bound_i32.clone())),
            )
        })?;
        clone_body::enter_only_if_leaf(ctx, copy, "range", matched.counter_id, &slow_pre_label);
        ctx.poll_stride_counter_slot = saved_stride;
        ctx.receiver_descriptors
            .dematerialize_scope(packed_scope_id);
        acc_scope.finish(ctx);
        if !ctx.block().is_terminated() {
            ctx.block().br(&merge_label);
        }
    }

    ctx.current_block = slow_pre_idx;
    // The arrays this tier refused (not packed numbers) may still be region
    // arrays (S3): their element reads are then bare in the split loop.
    lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        body,
        "for.packed_f64_range_slow",
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    for gid in &global_override_ids {
        ctx.locals.remove(gid);
    }
    if counter_i32_was_fresh {
        ctx.i32_counter_slots.remove(&matched.counter_id);
    }
    ctx.current_block = merge_idx;
    Ok(true)
}
