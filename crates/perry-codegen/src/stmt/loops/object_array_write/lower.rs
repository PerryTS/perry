//! Lowering a matched object-array write loop to its guarded clone and slow path.

use super::*;
use crate::types::{DOUBLE, I1, I8, I32, I64};

/// Slots, array pointer and values of one group.
type GroupPlan<'a> = (
    &'a Vec<(String, String)>,
    &'a String,
    &'a Vec<ObjectArrayWriteNumber>,
);

/// Whole-nest versioning for a dense array of same-shape objects.
///
/// The runtime helper validates every receiver and resolves all bounded slots
/// before the first store. The successful clone contains no calls,
/// allocations, barriers, or side exits, so all raw pointers remain valid for
/// the complete outer × inner nest. A failed proof enters the untouched
/// generic clone.
pub(in crate::stmt::loops) fn lower_object_array_write_versioned_for(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    let Some(mut matched) = match_object_array_write_loop(ctx, init, condition, update, body)
    else {
        return Ok(false);
    };

    // #6812 (w13): peel outer iteration #1 through the ordinary lowering
    // before versioning. A first-write loop (`o[7] = v` where "7" is a new
    // key) appends the key to every receiver — a shape transition — so a
    // preflight taken before any iteration rejects with "target key is
    // absent from the shared shape" and the ENTIRE nest runs generically.
    // The peeled round primes the shapes with exact source semantics; the
    // guard then proves the remaining [start+1, bound) rounds, which run in
    // the call-free clone. When the guard would have passed anyway the cost
    // is one ordinary outer round of a multi-round nest. The peel calls
    // `lower_for_after_init` directly, so it cannot re-enter this
    // versioning path. Non-zero starts use the range preflight below, so the
    // peel and the proof cover the same active receiver suffix.
    let mut peeled_init_stmt: Option<Stmt> = None;
    if matched.outer_start < matched.outer_bound {
        let Some(Stmt::Let {
            id,
            name,
            ty,
            mutable,
            ..
        }) = init
        else {
            // match_constant_counted_for only admits a Let-counted for;
            // defensive rather than unreachable.
            return Ok(false);
        };
        let peel_cond = perry_hir::Expr::Compare {
            byte_offset: 0, /*HPOS*/
            op: perry_hir::CompareOp::Lt,
            left: Box::new(perry_hir::Expr::LocalGet(*id)),
            right: Box::new(perry_hir::Expr::Integer(i64::from(matched.outer_start) + 1)),
        };
        lower_for_after_init(
            ctx,
            init,
            Some(&peel_cond),
            update,
            body,
            "for.object_array_write_peel",
        )?;
        matched.outer_start += 1;
        peeled_init_stmt = Some(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: *id,
            name: name.clone(),
            ty: ty.clone(),
            mutable: *mutable,
            init: Some(perry_hir::Expr::Integer(i64::from(matched.outer_start))),
        });
    }
    // Both the guard-fail fallback and the fast nest must cover only the
    // un-peeled rounds.
    let init = peeled_init_stmt.as_ref().or(init);

    let slow_pre_idx = ctx.new_cold_block("object_array_write.loop.slow.preheader");
    let merge_idx = ctx.new_block("object_array_write.loop.merge");
    let slow_pre_label = ctx.block_label(slow_pre_idx);
    let merge_label = ctx.block_label(merge_idx);

    let array_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(matched.array_id))?;
    let mut key_boxes = Vec::with_capacity(MAX_OBJECT_ARRAY_WRITE_FIELDS);
    for property in &matched.properties {
        let key_idx = ctx.strings.intern(property);
        let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        key_boxes.push(ctx.block().load(DOUBLE, &key_global));
    }
    let zero = crate::nanbox::double_literal(0.0);
    while key_boxes.len() < MAX_OBJECT_ARRAY_WRITE_FIELDS {
        key_boxes.push(zero.clone());
    }
    let field_count = matched.properties.len().to_string();
    // Dynamic-bound loops pass the u32::MAX sentinel: the guard validates the
    // array FIRST, then resolves the scan length from its header (rejecting
    // > 16M), so the fast nest can never outrun the proven prefix.
    let inner_bound = if matched.inner_bound_from_length {
        u32::MAX.to_string()
    } else {
        matched.inner_bound.to_string()
    };
    // #6812 (w12): the table-driven lane resolves its slots through the
    // key-table wrapper into a stack table; the classic form keeps the
    // packed-lane guard. Either result funnels into the same nonzero
    // guard-ok test (the wrapper's i32 is zext'd).
    let mut keytable_state: Option<(String, String)> = None; // (out_alloca, required_len)
    let packed_slots = if let Some(kt) = &matched.key_table {
        let table_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(kt.table_id))?;
        let out_alloca = ctx.func.alloca_entry_array(I64, 4);
        let required_len = kt.required_len.to_string();
        ctx.pending_declares.push((
            "js_object_array_keytable_write_guard".to_string(),
            I32,
            vec![DOUBLE, DOUBLE, I32, I32, crate::types::PTR],
        ));
        let ret = ctx.block().call(
            I32,
            "js_object_array_keytable_write_guard",
            &[
                (DOUBLE, &array_box),
                (DOUBLE, &table_box),
                (I32, &required_len),
                (I32, &inner_bound),
                (crate::types::PTR, &out_alloca),
            ],
        );
        keytable_state = Some((out_alloca, required_len));
        ctx.block().zext(I32, &ret, I64)
    } else {
        let blk = ctx.block();
        if matched.inner_start == 0 {
            blk.call(
                I64,
                "js_object_array_numeric_write_guard",
                &[
                    (DOUBLE, &array_box),
                    (DOUBLE, &key_boxes[0]),
                    (DOUBLE, &key_boxes[1]),
                    (DOUBLE, &key_boxes[2]),
                    (DOUBLE, &key_boxes[3]),
                    (I32, &field_count),
                    (I32, &inner_bound),
                ],
            )
        } else {
            let inner_start = matched.inner_start.to_string();
            blk.call(
                I64,
                "js_object_array_numeric_write_range_guard",
                &[
                    (DOUBLE, &array_box),
                    (DOUBLE, &key_boxes[0]),
                    (DOUBLE, &key_boxes[1]),
                    (DOUBLE, &key_boxes[2]),
                    (DOUBLE, &key_boxes[3]),
                    (I32, &field_count),
                    (I32, &inner_start),
                    (I32, &inner_bound),
                ],
            )
        }
    };
    // #6812 (w9): one preflight guard call per extra group — each group is
    // monomorphic on its own array, so the single-shape guard applies
    // verbatim. Multi-group bodies are constant-bound (the matcher rejects
    // dynamic-length multi-group), so the same inner_bound literal is
    // correct for every call.
    let mut extra_guards: Vec<(String, String)> = Vec::new();
    for group in &matched.extra_groups {
        let g_box = lower_expr(ctx, &perry_hir::Expr::LocalGet(group.array_id))?;
        let mut g_keys = Vec::with_capacity(MAX_OBJECT_ARRAY_WRITE_FIELDS);
        for property in &group.properties {
            let key_idx = ctx.strings.intern(property);
            let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
            g_keys.push(ctx.block().load(DOUBLE, &key_global));
        }
        while g_keys.len() < MAX_OBJECT_ARRAY_WRITE_FIELDS {
            g_keys.push(zero.clone());
        }
        let g_field_count = group.properties.len().to_string();
        let g_packed = {
            let blk = ctx.block();
            if matched.inner_start == 0 {
                blk.call(
                    I64,
                    "js_object_array_numeric_write_guard",
                    &[
                        (DOUBLE, &g_box),
                        (DOUBLE, &g_keys[0]),
                        (DOUBLE, &g_keys[1]),
                        (DOUBLE, &g_keys[2]),
                        (DOUBLE, &g_keys[3]),
                        (I32, &g_field_count),
                        (I32, &inner_bound),
                    ],
                )
            } else {
                let inner_start = matched.inner_start.to_string();
                blk.call(
                    I64,
                    "js_object_array_numeric_write_range_guard",
                    &[
                        (DOUBLE, &g_box),
                        (DOUBLE, &g_keys[0]),
                        (DOUBLE, &g_keys[1]),
                        (DOUBLE, &g_keys[2]),
                        (DOUBLE, &g_keys[3]),
                        (I32, &g_field_count),
                        (I32, &inner_start),
                        (I32, &inner_bound),
                    ],
                )
            }
        };
        extra_guards.push((g_packed, g_box));
    }
    let preheader_idx = ctx.current_block;

    // Emit the fallback first. Besides preserving the original semantics, this
    // creates the ordinary local slots for the nested counter, allowing the
    // fast completion block to synchronize loop variables before the merge.
    ctx.current_block = slow_pre_idx;
    lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        body,
        "for.object_array_write_slow",
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    let fast_entry_idx = ctx.new_block("object_array_write.loop.fast.entry");
    let fast_outer_cond_idx = ctx.new_block("object_array_write.loop.fast.outer.cond");
    let fast_inner_pre_idx = ctx.new_block("object_array_write.loop.fast.inner.preheader");
    let fast_inner_cond_idx = ctx.new_block("object_array_write.loop.fast.inner.cond");
    let fast_inner_body_idx = ctx.new_block("object_array_write.loop.fast.inner.body");
    // #6812 spill lanes: the per-lane store chain ends in a `done` block, so
    // the inner back-edge needs a dedicated latch — the counter phi must
    // name its true predecessor.
    let fast_inner_latch_idx = ctx.new_block("object_array_write.loop.fast.inner.latch");
    let fast_inner_exit_idx = ctx.new_block("object_array_write.loop.fast.inner.exit");
    let fast_done_idx = ctx.new_block("object_array_write.loop.fast.done");
    let fast_entry_label = ctx.block_label(fast_entry_idx);
    let fast_outer_cond_label = ctx.block_label(fast_outer_cond_idx);
    let fast_inner_pre_label = ctx.block_label(fast_inner_pre_idx);
    let fast_inner_cond_label = ctx.block_label(fast_inner_cond_idx);
    let fast_inner_body_label = ctx.block_label(fast_inner_body_idx);
    let fast_inner_latch_label = ctx.block_label(fast_inner_latch_idx);
    let fast_inner_exit_label = ctx.block_label(fast_inner_exit_idx);
    let fast_done_label = ctx.block_label(fast_done_idx);

    let (slots, array_ptr) = {
        let blk = ctx
            .func
            .block_mut(preheader_idx)
            .expect("object-array preheader block must exist");
        let mut slots = Vec::with_capacity(matched.values.len());
        let decode_lanes = if matched.key_table.is_some() {
            0
        } else {
            matched.values.len()
        };
        for index in 0..decode_lanes {
            let shifted = if index == 0 {
                packed_slots.clone()
            } else {
                blk.lshr(I64, &packed_slots, &(index * 16).to_string())
            };
            let encoded = blk.and(I64, &shifted, "65535");
            // #6812 spill lanes: bit 15 of a lane means the store goes
            // through the object-owned spill buffer (obj → meta → buffer);
            // the low 15 bits carry slot + 1 (find_slot caps slots at 4096,
            // so the +1 packing can never carry into the flag).
            let spill_flag = blk.and(I64, &encoded, "32768");
            let low = blk.and(I64, &encoded, "32767");
            slots.push((blk.sub(I64, &low, "1"), spill_flag));
        }
        let array_bits = blk.bitcast_double_to_i64(&array_box);
        let array_handle = blk.and(I64, &array_bits, crate::nanbox::POINTER_MASK_I64);
        let array_ptr = blk.inttoptr(I64, &array_handle);
        (slots, array_ptr)
    };
    // #6812 (w9): lane decode + array pointer per extra group, same scheme.
    let mut extra_lanes: Vec<(Vec<(String, String)>, String)> = Vec::new();
    for (group, (g_packed, g_box)) in matched.extra_groups.iter().zip(&extra_guards) {
        let blk = ctx
            .func
            .block_mut(preheader_idx)
            .expect("object-array preheader block must exist");
        let mut g_slots = Vec::with_capacity(group.values.len());
        for index in 0..group.values.len() {
            let shifted = if index == 0 {
                g_packed.clone()
            } else {
                blk.lshr(I64, g_packed, &(index * 16).to_string())
            };
            let encoded = blk.and(I64, &shifted, "65535");
            let spill_flag = blk.and(I64, &encoded, "32768");
            let low = blk.and(I64, &encoded, "32767");
            g_slots.push((blk.sub(I64, &low, "1"), spill_flag));
        }
        let g_bits = blk.bitcast_double_to_i64(g_box);
        let g_handle = blk.and(I64, &g_bits, crate::nanbox::POINTER_MASK_I64);
        let g_ptr = blk.inttoptr(I64, &g_handle);
        extra_lanes.push((g_slots, g_ptr));
    }

    let fast_scan_start = fast_entry_idx;
    let (outer_next, inner_next) = {
        let blk = ctx
            .func
            .block_mut(preheader_idx)
            .expect("object-array preheader block must exist");
        (blk.fresh_reg(), blk.fresh_reg())
    };
    // Guard-ok entry: the array is proven live/dense here, so a length load
    // is safe. Constant-bound loops use the compile-time bound unchanged.
    ctx.current_block = fast_entry_idx;
    let inner_bound_operand = if matched.inner_bound_from_length {
        let bits = ctx.block().bitcast_double_to_i64(&array_box);
        let handle = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        let len_ptr = ctx.block().inttoptr(I64, &handle);
        ctx.block().load(I32, &len_ptr)
    } else {
        matched.inner_bound.to_string()
    };
    ctx.block().br(&fast_outer_cond_label);

    ctx.current_block = fast_outer_cond_idx;
    let outer = ctx.block().phi(
        I32,
        &[
            (&matched.outer_start.to_string(), &fast_entry_label),
            (&outer_next, &fast_inner_exit_label),
        ],
    );
    let outer_double = ctx.block().sitofp(I32, &outer, DOUBLE);
    let outer_more = ctx
        .block()
        .icmp_slt(I32, &outer, &matched.outer_bound.to_string());
    ctx.block()
        .cond_br(&outer_more, &fast_inner_pre_label, &fast_done_label);

    ctx.current_block = fast_inner_pre_idx;
    ctx.block().br(&fast_inner_cond_label);

    ctx.current_block = fast_inner_cond_idx;
    let inner = ctx.block().phi(
        I32,
        &[
            (&matched.inner_start.to_string(), &fast_inner_pre_label),
            (&inner_next, &fast_inner_latch_label),
        ],
    );
    let inner_more = ctx.block().icmp_slt(I32, &inner, &inner_bound_operand);
    ctx.block()
        .cond_br(&inner_more, &fast_inner_body_label, &fast_inner_exit_label);

    ctx.current_block = fast_inner_body_idx;
    let inner_double = ctx.block().sitofp(I32, &inner, DOUBLE);
    // #6812 (w9): interleave every group's stores in the shared inner body —
    // each group loads ITS array's element and stores its own proven lanes.
    let group_plans: Vec<GroupPlan<'_>> = {
        let mut plans = vec![(&slots, &array_ptr, &matched.values)];
        for ((g_slots, g_ptr), group) in extra_lanes.iter().zip(&matched.extra_groups) {
            plans.push((g_slots, g_ptr, &group.values));
        }
        plans
    };
    let object_header_size =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, matched.form());
    // Address inline slots in bytes. #8047 makes both layouts 16 bytes, while
    // retaining this target-derived form prevents future silent truncation.
    let header_bytes = object_header_size.to_string();
    // `meta` is the LAST ObjectHeader field (a documented invariant of the
    // header layout): a POINTER-WIDTH field at byte offset
    // (header_size - pointer_size). On ILP32 (arm64_32) the header is 16
    // bytes with a 4-byte `meta` at offset 12 — neither 8-byte-word-indexable
    // nor i64-loadable — so the spill path addresses it by BYTE offset and
    // loads pointer-width, mirroring the `new.rs` allocator's meta store.
    let meta_ptr_size: u64 = if crate::target_layout::target_is_ilp32(ctx.target_triple) {
        4
    } else {
        8
    };
    let meta_byte_off = (object_header_size - meta_ptr_size).to_string();
    let meta_load_ty = if meta_ptr_size == 4 { I32 } else { I64 };
    // #6812 (w12): the table-driven lane loads its slot from the guard's
    // resolved table (index expression is range-proven < required_len, so
    // no bounds check), then reuses the same inline/spill store shape as a
    // compile-time lane — with runtime slot/flag registers.
    if let (Some(kt), Some((out_alloca, _))) = (&matched.key_table, &keytable_state) {
        let object_ptr = {
            let blk = ctx.block();
            let inner_i64 = blk.sext(I32, &inner, I64);
            let handle = blk.ptrtoint(&array_ptr, I64);
            let elements = blk.array_elements_addr(&handle);
            let elements_ptr = blk.inttoptr(I64, &elements);
            let element_ptr = blk.gep_inbounds(I64, &elements_ptr, &[(I64, &inner_i64)]);
            let object_box = blk.load(DOUBLE, &element_ptr);
            let object_bits = blk.bitcast_double_to_i64(&object_box);
            let object_handle = blk.and(I64, &object_bits, crate::nanbox::POINTER_MASK_I64);
            blk.inttoptr(I64, &object_handle)
        };
        let value =
            emit_object_array_write_number(ctx, &matched.values[0], &outer_double, &inner_double);
        let idx_i64 = emit_object_array_write_index_i64(ctx, &kt.index, &outer, &inner);
        let (lane, spill_flag, slot) = {
            let blk = ctx.block();
            let lane_ptr = blk.gep(I64, out_alloca, &[(I64, &idx_i64)]);
            let lane = blk.load(I64, &lane_ptr);
            let spill_flag = blk.and(I64, &lane, "32768");
            let low = blk.and(I64, &lane, "32767");
            let slot = blk.sub(I64, &low, "1");
            (lane, spill_flag, slot)
        };
        let _ = lane;
        let spill_idx = ctx.new_block("object_array_write.loop.fast.store.keytable.spill");
        let inline_idx = ctx.new_block("object_array_write.loop.fast.store.keytable.inline");
        let done_idx = ctx.new_block("object_array_write.loop.fast.store.keytable.done");
        let spill_label = ctx.block_label(spill_idx);
        let inline_label = ctx.block_label(inline_idx);
        let done_label = ctx.block_label(done_idx);
        let is_spill = ctx.block().icmp_ne(I64, &spill_flag, "0");
        ctx.block().cond_br(&is_spill, &spill_label, &inline_label);

        ctx.current_block = inline_idx;
        let field_ptr = {
            let blk = ctx.block();
            let slot_bytes = blk.shl(I64, &slot, "3");
            let field_off = blk.add(I64, &slot_bytes, &header_bytes);
            blk.gep_inbounds(I8, &object_ptr, &[(I64, &field_off)])
        };
        // GC_STORE_AUDIT(POINTER_FREE): finite numeric values only, proven
        // by the entry guard's range analysis.
        ctx.block().store(DOUBLE, &value, &field_ptr);
        ctx.block().br(&done_label);

        ctx.current_block = spill_idx;
        {
            let blk = ctx.block();
            let meta_slot_ptr = blk.gep(I8, &object_ptr, &[(I64, &meta_byte_off)]);
            let meta_loaded = blk.load(meta_load_ty, &meta_slot_ptr);
            let meta_i64 = if meta_ptr_size == 4 {
                blk.zext(I32, &meta_loaded, I64)
            } else {
                meta_loaded
            };
            let meta_ptr = blk.inttoptr(I64, &meta_i64);
            let spill_slot_ptr = blk.gep_inbounds(I64, &meta_ptr, &[(I64, "4")]);
            let spill_i64 = blk.load(I64, &spill_slot_ptr);
            let spill_ptr = blk.inttoptr(I64, &spill_i64);
            let elem_word = blk.add(I64, &slot, "1");
            let elem_ptr = blk.gep_inbounds(I64, &spill_ptr, &[(I64, &elem_word)]);
            // GC_STORE_AUDIT(POINTER_FREE): as above — numeric bits into a
            // guard-proven live spill slot.
            blk.store(DOUBLE, &value, &elem_ptr);
        }
        ctx.block().br(&done_label);
        ctx.current_block = done_idx;
    }
    for (group_index, (g_slots, g_array_ptr, g_values)) in group_plans.iter().enumerate() {
        let object_ptr = {
            let blk = ctx.block();
            let inner_i64 = blk.sext(I32, &inner, I64);
            let handle = blk.ptrtoint(g_array_ptr, I64);
            let elements = blk.array_elements_addr(&handle);
            let elements_ptr = blk.inttoptr(I64, &elements);
            let element_ptr = blk.gep_inbounds(I64, &elements_ptr, &[(I64, &inner_i64)]);
            let object_box = blk.load(DOUBLE, &element_ptr);
            let object_bits = blk.bitcast_double_to_i64(&object_box);
            let object_handle = blk.and(I64, &object_bits, crate::nanbox::POINTER_MASK_I64);
            blk.inttoptr(I64, &object_handle)
        };
        for (lane_index, ((slot, spill_flag), value)) in
            g_slots.iter().zip(g_values.iter()).enumerate()
        {
            let value = emit_object_array_write_number(ctx, value, &outer_double, &inner_double);
            // #6812 spill lanes: the guard proved every receiver holds this
            // lane's slot on the SAME side (inline vs spill), so the flag is
            // loop-invariant — LLVM unswitches the branch out of the nest. Both
            // paths remain call-free raw stores, preserving the guard's no-GC
            // interval.
            let spill_idx = ctx.new_block(&format!(
                "object_array_write.loop.fast.store.spill.{group_index}.{lane_index}"
            ));
            let inline_idx = ctx.new_block(&format!(
                "object_array_write.loop.fast.store.inline.{group_index}.{lane_index}"
            ));
            let done_idx = ctx.new_block(&format!(
                "object_array_write.loop.fast.store.done.{group_index}.{lane_index}"
            ));
            let spill_label = ctx.block_label(spill_idx);
            let inline_label = ctx.block_label(inline_idx);
            let done_label = ctx.block_label(done_idx);
            let is_spill = ctx.block().icmp_ne(I64, spill_flag, "0");
            ctx.block().cond_br(&is_spill, &spill_label, &inline_label);

            ctx.current_block = inline_idx;
            let field_ptr = {
                let blk = ctx.block();
                let slot_bytes = blk.shl(I64, slot, "3");
                let field_off = blk.add(I64, &slot_bytes, &header_bytes);
                blk.gep_inbounds(I8, &object_ptr, &[(I64, &field_off)])
            };
            // GC_STORE_AUDIT(POINTER_FREE): the versioned loop emits only numeric
            // values into fields proven numeric by the entry guard.
            ctx.block().store(DOUBLE, &value, &field_ptr);
            ctx.block().br(&done_label);

            ctx.current_block = spill_idx;
            {
                let blk = ctx.block();
                let meta_slot_ptr = blk.gep(I8, &object_ptr, &[(I64, &meta_byte_off)]);
                let meta_loaded = blk.load(meta_load_ty, &meta_slot_ptr);
                let meta_i64 = if meta_ptr_size == 4 {
                    blk.zext(I32, &meta_loaded, I64)
                } else {
                    meta_loaded
                };
                let meta_ptr = blk.inttoptr(I64, &meta_i64);
                // ObjectMeta layout word 4 = `spill`; buffer elements start one
                // word past the 8-byte ArrayHeader. Both offsets are locked by
                // const assertions next to the runtime structs
                // (perry-runtime/src/object/mod.rs, #6812 spill lanes).
                let spill_slot_ptr = blk.gep_inbounds(I64, &meta_ptr, &[(I64, "4")]);
                let spill_i64 = blk.load(I64, &spill_slot_ptr);
                let spill_ptr = blk.inttoptr(I64, &spill_i64);
                let elem_word = blk.add(I64, slot, "1");
                let elem_ptr = blk.gep_inbounds(I64, &spill_ptr, &[(I64, &elem_word)]);
                // GC_STORE_AUDIT(POINTER_FREE): finite numeric bits into a
                // guard-proven live spill slot; numbers create no references,
                // so no barrier or layout note is needed (same argument as the
                // inline lane above).
                blk.store(DOUBLE, &value, &elem_ptr);
            }
            ctx.block().br(&done_label);

            ctx.current_block = done_idx;
        }
    }
    ctx.block().br(&fast_inner_latch_label);
    ctx.current_block = fast_inner_latch_idx;
    ctx.block()
        .emit_raw(format!("{} = add i32 {}, 1", inner_next, inner));
    ctx.block().br(&fast_inner_cond_label);

    ctx.current_block = fast_inner_exit_idx;
    ctx.block()
        .emit_raw(format!("{} = add i32 {}, 1", outer_next, outer));
    ctx.block().br(&fast_outer_cond_label);

    // Keep the ordinary counter slots coherent on the fast edge. The values
    // are normally block-scoped, but this also preserves transformed `var`
    // cases and future HIR consumers without adding work inside either loop.
    ctx.current_block = fast_done_idx;
    let inner_final: String = if matched.inner_bound_from_length {
        // Dynamic bound: the post-loop counter value is the length register
        // (fast_done is dominated by fast_entry, so it is in scope).
        inner_bound_operand.clone()
    } else {
        matched.inner_bound.to_string()
    };
    for (id, final_i32) in [
        (matched.outer_counter_id, matched.outer_bound.to_string()),
        (matched.inner_counter_id, inner_final),
    ] {
        if let Some(slot) = ctx.locals.get(&id).cloned() {
            let value = ctx.block().sitofp(I32, &final_i32, DOUBLE);
            crate::expr::int_or_miss::store_number(ctx, id, &value, &slot);
        }
        if let Some(slot) = ctx.i32_counter_slots.get(&id).cloned() {
            ctx.block().store(I32, &final_i32, &slot);
        }
        crate::expr::int64_local::store_int(ctx, id, I32, &final_i32);
    }
    ctx.block().br(&merge_label);

    let fast_call_free = (fast_scan_start..ctx.func.num_blocks())
        .all(|idx| !ctx.func.blocks()[idx].contains_gc_unsafe_call());
    if !fast_call_free {
        // Reached when the matcher ADMITTED the loop but an emitted block in
        // the clone carries a call, so the clone is built and never entered.
        // That is invisible from the matcher's own rejection reasons, which is
        // why it gets its own trace line.
        let _ = packed_loop_reject("fast_clone_not_call_free");
    }
    ctx.current_block = preheader_idx;
    let mut guard_ok = ctx.block().icmp_ne(I64, &packed_slots, "0");
    for (g_packed, _) in &extra_guards {
        let g_ok = ctx.block().icmp_ne(I64, g_packed, "0");
        guard_ok = ctx.block().and(I1, &guard_ok, &g_ok);
    }
    if fast_call_free {
        ctx.block()
            .cond_br(&guard_ok, &fast_entry_label, &slow_pre_label);
    } else {
        ctx.block().br(&slow_pre_label);
    }

    ctx.current_block = merge_idx;
    Ok(true)
}
