//! R-REGION-BISECT: a bisection over a typed array as an indexed-owner region.
//!
//! ```ts
//! while (lo < hi) {
//!   const m = (lo + hi) >>> 1;
//!   if (pages[g + 4 + 2 * m] < k) lo = m + 1;
//!   else hi = m;
//! }
//! ```
//!
//! The shape is R-LOOP-BISECT's (`nopoll_clone::bisection`): at most 32 tests
//! of the condition once `lo` and `hi` are integers in `[0, 2^31)`, so the
//! region needs no poll. Its entry proves what a counted region's does: every
//! scalar input a Number, one live owner (or plain view) per receiver, and
//! every index inside its receiver for every `m` in `[lo, hi - 1]`, the only
//! values `m` takes. The loop then holds `lo`, `hi` and `m` as int32 and the
//! step is two selects. Any test failing runs the ordinary loop; nothing has
//! run yet. The body only reads, and the exit stores `lo` and `hi`.
use super::*;
use crate::expr::record_value::ValueRecord;

/// `PERRY_REGION_BISECT=0` lowers every bisection as an ordinary `while`.
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::switch_on("PERRY_REGION_BISECT"))
}

/// Lower an admitted bisection: the region, and `ordinary` where its entry
/// tests fail. False (nothing emitted) for any other loop.
pub(in crate::stmt) fn lower(
    ctx: &mut FnCtx<'_>,
    condition: &Expr,
    body: &[Stmt],
    ordinary: impl FnOnce(&mut FnCtx<'_>) -> Result<()>,
) -> Result<bool> {
    if !enabled()
        || ctx.is_async_fn
        || ctx.disable_buffer_fast_path
        || !ctx.pending_labels.is_empty()
        || ctx.block().is_terminated()
    {
        return ordinary(ctx).map(|()| false);
    }
    let Some(shape) = crate::stmt::loops::nopoll_clone::bisection(condition, body) else {
        return ordinary(ctx).map(|()| false);
    };
    let Some((p, test, lets)) = admit(ctx, &shape, body) else {
        return ordinary(ctx).map(|()| false);
    };
    let (lo_id, hi_id, mid) = (shape.lo, shape.hi, shape.mid);

    let slow = ctx.new_cold_block("indexed.owner.slow");
    let slow_l = ctx.block_label(slow);
    let done = ctx.new_block("indexed.owner.done");
    let done_l = ctx.block_label(done);
    let mut integers = BTreeSet::new();
    for (_, index, _) in &p.indices {
        index_locals(&p.expand(ctx, index), &mut integers);
    }
    let mut values = admit_inputs(ctx, &p, &integers, &slow_l);
    let lo = match integer_input(ctx, lo_id, &slow_l) {
        Some(held) => held_extent(ctx, &held, 0, &slow_l),
        None => {
            let before = boxed_binding(ctx, lo_id);
            // `lo` may leave unwritten and is stored back from an int32,
            // which has no -0. (`hi` is above `lo` here, and `m` is never -0.)
            let bits = ctx.block().bitcast_double_to_i64(&before);
            let whole = ctx.block().icmp_ne(I64, &bits, &i64::MIN.to_string());
            branch_guard(ctx, &whole, &slow_l);
            extent_of(ctx, lo_id, &before, &slow_l)
        }
    };
    let hi = match integer_input(ctx, hi_id, &slow_l) {
        Some(held) => held_extent(ctx, &held, 0, &slow_l),
        None => {
            let hi = boxed_binding(ctx, hi_id);
            extent_of(ctx, hi_id, &hi, &slow_l)
        }
    };
    // An empty interval runs nothing and writes nothing.
    let nonempty = ctx.new_block("indexed.owner.nonempty");
    let nonempty_l = ctx.block_label(nonempty);
    let runs = ctx.block().icmp_slt(I32, &lo, &hi);
    ctx.block().cond_br(&runs, &nonempty_l, &done_l);
    ctx.current_block = nonempty;
    let mut storage = BTreeMap::new();
    for (id, kind) in &p.arrays {
        let mut s = admit_owner(ctx, *id, *kind, &slow_l);
        // One copy of the loop serves both: a bisection is never vectorized,
        // and an unordered load is a plain load on every 64-bit target.
        if s.shared.is_some() {
            s.mem = LaneMem::Unordered;
        }
        storage.insert(*id, s);
    }
    for id in &p.data_views {
        storage.insert(*id, data_view::admit(ctx, *id, &slow_l));
    }
    let first = ctx.block().zext(I32, &lo, I64);
    let end = ctx.block().zext(I32, &hi, I64);
    let last = ctx.block().sub(I64, &end, "1");
    let mut windows = Windows {
        values: &values,
        counter: (first, last),
        leaves: BTreeMap::new(),
        slow: &slow_l,
    };
    let mut native_indices = BTreeSet::new();
    for (id, index, reach) in &p.indices {
        windows.guard(ctx, &p, &p.expand(ctx, index), *reach, &storage[id].len);
        index_locals(index, &mut native_indices);
    }

    let lo_slot = ctx.func.alloca_entry(I32);
    let hi_slot = ctx.func.alloca_entry(I32);
    ctx.block().store(I32, &lo, &lo_slot);
    ctx.block().store(I32, &hi, &hi_slot);
    let admission = ctx.current_block;
    let scan = ctx.func.num_blocks();
    let step = ctx.new_block("indexed.owner.bisect");
    let step_l = ctx.block_label(step);
    let exit = ctx.new_block("indexed.owner.exit");
    let exit_l = ctx.block_label(exit);
    ctx.current_block = step;
    let lo = ctx.block().load(I32, &lo_slot);
    let hi = ctx.block().load(I32, &hi_slot);
    // `lo + hi` is below 2^32: its uint32 bits are the sum.
    let sum = ctx.block().add(I32, &lo, &hi);
    let m = ctx.block().lshr(I32, &sum, "1");
    values.insert(mid, Number::I(m.clone()));
    emit_body(
        ctx,
        &p,
        &lets,
        &mut values,
        &storage,
        &BTreeMap::new(),
        &native_indices,
    );
    let up = compare(ctx, &p, test, &mut values, &storage);
    let above = ctx.block().add(I32, &m, "1");
    let (if_up, if_down) = if shape.then_raises_lo {
        ((above.as_str(), hi.as_str()), (lo.as_str(), m.as_str()))
    } else {
        ((lo.as_str(), m.as_str()), (above.as_str(), hi.as_str()))
    };
    let lo = ctx.block().select(I1, &up, I32, if_up.0, if_down.0);
    let hi = ctx.block().select(I1, &up, I32, if_up.1, if_down.1);
    ctx.block().store(I32, &lo, &lo_slot);
    ctx.block().store(I32, &hi, &hi_slot);
    let more = ctx.block().icmp_slt(I32, &lo, &hi);
    ctx.block().cond_br(&more, &step_l, &exit_l);

    ctx.current_block = exit;
    for (id, slot) in [(lo_id, &lo_slot), (hi_id, &hi_slot)] {
        let int = ctx.block().load(I32, slot);
        let v = ctx.block().sitofp(I32, &int, DOUBLE);
        write_back(ctx, id, &v);
        if pairs() {
            let wide = ctx.block().sext(I32, &int, I64);
            crate::expr::int_or_miss::written_back_integer(ctx, id, &wide);
        }
    }
    ctx.block().br(&done_l);
    // The emitted region is checked, as `indexed_owner_loop::lower` checks
    // its own: a call would invalidate the storage admitted at entry.
    let safe =
        (scan..ctx.func.num_blocks()).all(|b| !ctx.func.blocks()[b].contains_gc_unsafe_call());
    ctx.current_block = admission;
    ctx.block().br(if safe { &step_l } else { &slow_l });
    if safe {
        let marker = crate::native_value::LoweredValue::js_value("0.0");
        ctx.record_lowered_value(
            "IndexedOwnerLoop",
            Some(mid),
            "IndexedOwnerLoop.bisection",
            &marker,
            ValueRecord {
                bounds_state: None,
                alias_state: None,
                materialization_reason: None,
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: vec![
                    format!("owners={:?};data_views={:?}", p.arrays, p.data_views),
                    format!("index_windows={}", p.indices.len()),
                ],
            },
        );
    }

    ctx.current_block = slow;
    crate::expr::ta_hold::sink_entry(ctx);
    let made = ctx.func.num_blocks();
    ordinary(ctx)?;
    let made = made..ctx.func.num_blocks();
    ctx.func.region_miss_paths.push((slow, made));
    if !ctx.block().is_terminated() {
        ctx.block().br(&done_l);
    }
    ctx.current_block = done;
    Ok(true)
}

/// The region's plan, the bisection's test, and the body's other bindings.
fn admit<'a>(
    ctx: &FnCtx<'_>,
    shape: &crate::stmt::loops::nopoll_clone::Bisection,
    body: &'a [Stmt],
) -> Option<(Plan, &'a Expr, Vec<Stmt>)> {
    for id in [shape.lo, shape.hi] {
        if !plain_binding(ctx, id)
            || ctx.module_globals.contains_key(&id)
            || !(ctx.locals.contains_key(&id) || ctx.local_slot_reps.contains_key(&id))
        {
            return None;
        }
    }
    let (Stmt::If { condition, .. }, lets) = body.split_last()? else {
        return None;
    };
    // A `var` outlives the loop; the region stores `lo` and `hi` only.
    if lets.iter().any(
        |s| matches!(s, Stmt::Let { id, lexical, .. } if (!*lexical && already_bound(ctx, *id)) || ctx.boxed_vars.contains(id)),
    ) {
        return None;
    }
    let mut p = Plan {
        // Every index window is over `m`, which `[lo, hi - 1]` holds.
        counter: shape.mid,
        single_step: true,
        body_bindings: declared(body),
        ..Default::default()
    };
    let lets: Vec<Stmt> = lets
        .iter()
        .filter(|s| !matches!(s, Stmt::Let { id, .. } if *id == shape.mid))
        .cloned()
        .collect();
    let admitted = p.body(ctx, &lets)
        && matches!(condition, Expr::Compare { .. })
        && p.condition(ctx, condition)
        && !p.indices.is_empty()
        && p.strings.is_empty()
        && p.sarrays.is_empty()
        && p.stores.is_empty()
        && p.writes.is_empty()
        && p.carried.is_empty()
        && p.nested.is_empty()
        && !p.data_views.iter().any(|id| p.inputs.contains(id))
        && !p.inputs.contains(&shape.lo)
        && !p.inputs.contains(&shape.hi)
        && p.indices
            .iter()
            .all(|(_, e, _)| p.window(&p.expand(ctx, e)).is_some());
    admitted.then_some((p, condition, lets))
}
