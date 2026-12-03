//! Walking a range loop body: its reads, its stores and its dense masked stores.

use super::*;

/// Body walk for [`match_packed_f64_range_loop`]: exactly one expression
/// statement whose single side effect happens after all potential side exits.
pub(in crate::stmt) fn packed_f64_range_loop_body_collect(
    body: &[Stmt],
    counter_id: u32,
    bound_local: Option<u32>,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    affine_leaf_ok: Option<&dyn Fn(u32) -> bool>,
) -> bool {
    use perry_hir::Expr;
    let [Stmt::Expr(expr)] = body else {
        return false;
    };
    match expr {
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => packed_f64_range_loop_store_collect(object, index, value, counter_id, accesses),
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } if matches!(
            (target.as_ref(), receiver.as_ref()),
            (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b
        ) =>
        {
            packed_f64_range_loop_store_collect(target, key, value, counter_id, accesses)
        }
        // Scalar accumulator: `sum = <pure>` / `sum += a[i]`. The LocalSet
        // completes after its RHS fully evaluates, so a hole-read side exit
        // in the RHS re-executes the iteration without a double-update. The
        // counter/bound are already proven unwritten by the walkers above;
        // the "target is not a tracked array" half is validated by the
        // caller once the access map is complete.
        Expr::LocalSet(id, value) => {
            *id != counter_id
                && Some(*id) != bound_local
                && packed_f64_range_loop_pure_expr_collect(
                    value,
                    counter_id,
                    false,
                    accesses,
                    affine_leaf_ok,
                )
                && !accesses.contains_key(id)
        }
        _ => packed_f64_range_loop_pure_expr_collect(
            expr,
            counter_id,
            false,
            accesses,
            affine_leaf_ok,
        ),
    }
}

/// #6011: module globals READ (and provably never written — the matched
/// body's only possible write target is the top-level `LocalSet`, which the
/// caller passes as `written_local`) inside the matched loop body. The
/// versioned lowering caches these into entry stack slots so LLVM can keep
/// them in registers: the raw inttoptr element stores in the fast loop
/// otherwise force a re-load of every `@perry_global_*` each iteration.
pub(super) fn packed_f64_range_loop_invariant_global_reads(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    written_local: Option<u32>,
) -> Vec<u32> {
    use perry_hir::Expr;
    let [Stmt::Expr(expr)] = body else {
        return Vec::new();
    };
    let mut globals = std::collections::BTreeSet::new();
    fn walk(
        ctx: &FnCtx<'_>,
        expr: &perry_hir::Expr,
        written_local: Option<u32>,
        globals: &mut std::collections::BTreeSet<u32>,
    ) {
        if let Expr::LocalGet(id) = expr {
            if Some(*id) != written_local
                && !ctx.locals.contains_key(id)
                && ctx.module_globals.contains_key(id)
            {
                globals.insert(*id);
            }
        }
        perry_hir::walker::walk_expr_children(expr, &mut |child| {
            walk(ctx, child, written_local, globals);
        });
    }
    walk(ctx, expr, written_local, &mut globals);
    globals.into_iter().collect()
}

fn packed_f64_range_loop_store_collect(
    object: &perry_hir::Expr,
    index: &perry_hir::Expr,
    value: &perry_hir::Expr,
    counter_id: u32,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
) -> bool {
    use perry_hir::Expr;
    let Expr::LocalGet(arr_id) = object else {
        return false;
    };
    let Some(offset) = packed_f64_range_loop_index_offset(index, counter_id) else {
        return false;
    };
    if !packed_f64_range_loop_pure_expr_collect(value, counter_id, false, accesses, None) {
        return false;
    }
    record_packed_f64_range_access(accesses, *arr_id, offset, true);
    true
}

/// Body walk for the read-only DENSE range-loop mode: any number of scalar
/// statements — `const a = <pure>` / `sum = <pure>` / `n++` / bare pure
/// expressions — where every tracked array access is a READ with a
/// counter-offset or statically-windowed index. No store to a tracked array,
/// no call/closure/await, and the written scalars must be disjoint from the
/// tracked arrays, the counter, and the bound. Because the fast loop's loads
/// have no side exits, multi-statement bodies are safe: an iteration either
/// runs entirely in the fast copy or entirely in the slow copy.
pub(super) fn packed_f64_range_loop_dense_body_collect(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    bound_local: Option<u32>,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    pending_accumulators: &mut std::collections::BTreeSet<u32>,
) -> bool {
    let mut written: std::collections::HashSet<u32> = std::collections::HashSet::new();
    packed_f64_range_loop_dense_stmts_collect(
        ctx,
        body,
        counter_id,
        bound_local,
        accesses,
        &mut written,
        pending_accumulators,
    )
        // Written arrays are allowed (masked stores above); a scalar `let`/set
        // shadowing a tracked array id still rejects.
        && !accesses.is_empty()
        && accesses.keys().all(|arr_id| !written.contains(arr_id))
}

/// The statement walk behind [`packed_f64_range_loop_dense_body_collect`],
/// split out so a conditional's branches can recurse into it.
///
/// `written` is threaded rather than rebuilt per branch: a scalar assigned
/// inside an `if` still shadows a tracked array id for the caller's
/// disjointness check, and rebuilding it per branch would lose that.
fn packed_f64_range_loop_dense_stmts_collect(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    bound_local: Option<u32>,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
    written: &mut std::collections::HashSet<u32>,
    pending_accumulators: &mut std::collections::BTreeSet<u32>,
) -> bool {
    use perry_hir::Expr;
    for stmt in body {
        match stmt {
            Stmt::Let {
                id,
                init: Some(init),
                ..
            } => {
                if !masked_window_expression_is_non_collecting(ctx, init)
                    || !packed_f64_range_loop_pure_expr_collect(
                        init, counter_id, true, accesses, None,
                    )
                {
                    return false;
                }
                written.insert(*id);
            }
            Stmt::Let { id, init: None, .. } => {
                written.insert(*id);
            }
            Stmt::Expr(Expr::LocalSet(id, value)) => {
                if *id == counter_id || Some(*id) == bound_local {
                    return false;
                }
                // First try the plain proof; a self-accumulating write whose
                // only unprovable leaf is the target itself retries with the
                // target treated as numeric and records it as PENDING. The
                // caller then verifies every pending id against
                // `collect_numeric_accumulators` -- the same walk the lowering
                // runs -- and rejects the whole dense match otherwise, so the
                // clone never contains a write this assumption cannot cover.
                if masked_window_expression_proof(ctx, value, None).is_none() {
                    if masked_window_expression_proof(ctx, value, Some(*id)).is_none() {
                        return false;
                    }
                    pending_accumulators.insert(*id);
                }
                if !packed_f64_range_loop_pure_expr_collect(value, counter_id, true, accesses, None)
                {
                    return false;
                }
                written.insert(*id);
            }
            Stmt::Expr(expr @ Expr::Update { id, .. }) => {
                if *id == counter_id || Some(*id) == bound_local {
                    return false;
                }
                if !masked_window_expression_is_non_collecting(ctx, expr) {
                    return false;
                }
                written.insert(*id);
            }
            // `this.P = <int32>` on a raw-f64 lane of a proven `this`: the
            // value is a finite int32 by construction, so `property_set` emits
            // the plain store with no finite check and no fallback call, and
            // the store has no side exit — an iteration still runs entirely
            // in one copy.
            Stmt::Expr(Expr::PropertySet {
                object,
                property,
                value,
                ..
            }) if matches!(object.as_ref(), Expr::This) => {
                let lane = this_raw_f64_field(ctx, property);
                let i32_value = crate::expr::is_known_i32_range(ctx, value);
                let proof = masked_window_expression_proof(ctx, value, None)
                    .is_some_and(|p| p.inert && p.numeric);
                if !lane || !i32_value || !proof {
                    range_loop_reject(if !lane {
                        "this_field_not_raw_f64"
                    } else if !i32_value {
                        "this_field_store_not_i32"
                    } else {
                        "this_field_store_not_inert"
                    });
                    return false;
                }
                if !packed_f64_range_loop_pure_expr_collect(value, counter_id, true, accesses, None)
                {
                    range_loop_reject("this_field_store_not_pure");
                    return false;
                }
            }
            Stmt::Expr(expr) => {
                // Masked STORE: `a[e & K] = <RHS>` where the RHS provably
                // materializes a genuine (unboxed) double — dense mode has no
                // side exits, so a per-store value check is impossible and the
                // proof must be static. The index and RHS walks also record
                // any nested in-window reads, so the entry guard validates
                // every window the statement touches.
                if let Some((object, index, value)) = match_indexed_store_shape(expr) {
                    let perry_hir::Expr::LocalGet(arr_id) = object else {
                        return false;
                    };
                    // #10718: a COUNTER-offset store (`a[i] = a[i] + 1`,
                    // `a[i + 1] = …`) takes the same rule as a masked one.
                    // The dense guard validates the counter window
                    // `[start + min, bound + max)` exactly as it validates a
                    // static window — in bounds, hole-free, raw-f64, plain,
                    // integrity-clean — and the RHS must be a statically
                    // genuine double, so the store has no value check and no
                    // side exit. That is what makes a store legal in a
                    // multi-statement dense body: an iteration still runs
                    // entirely in one copy, so a store that already ran can
                    // never be replayed by the slow copy.
                    if let Some(offset) = packed_f64_range_loop_index_offset(index, counter_id) {
                        if !masked_window_expression_is_non_collecting(ctx, value)
                            || !dense_masked_store_rhs_is_admissible(
                                ctx, value, counter_id, accesses,
                            )
                            || !packed_f64_range_loop_pure_expr_collect(
                                value, counter_id, true, accesses, None,
                            )
                        {
                            return false;
                        }
                        record_packed_f64_range_access(accesses, *arr_id, offset, true);
                        continue;
                    }
                    if !masked_window_expression_is_non_collecting(ctx, index)
                        || !masked_window_expression_is_non_collecting(ctx, value)
                        || !dense_masked_store_rhs_is_admissible(ctx, value, counter_id, accesses)
                        || !packed_f64_range_loop_pure_expr_collect(
                            index, counter_id, true, accesses, None,
                        )
                        || !packed_f64_range_loop_pure_expr_collect(
                            value, counter_id, true, accesses, None,
                        )
                    {
                        return false;
                    }
                    let Some((lo, hi)) = crate::collectors::static_index_window(index) else {
                        return false;
                    };
                    if lo < 0 || hi >= i64::from(i32::MAX) {
                        return false;
                    }
                    record_packed_f64_range_static_store(accesses, *arr_id, lo, hi);
                    continue;
                }
                if !masked_window_expression_is_non_collecting(ctx, expr)
                    || !packed_f64_range_loop_pure_expr_collect(
                        expr, counter_id, true, accesses, None,
                    )
                {
                    return false;
                }
            }
            // #9275: a conditional whose branches are themselves admitted
            // scalar statements. The versioned tier already accepts this shape
            // (`expr_is_packed_f64_loop_safe` recurses through `Expr::Compare`,
            // and integer `c++` accumulators admit independently), so
            // `for (k = 1; k < N; k++) if (a[k] > a[k-1]) c++` got a packed
            // clone when its bound was written `arr.length` and none when it
            // was written as a literal — 4ms against 31ms for identical work.
            //
            // Dense mode is where this belongs, and its own safety argument
            // carries over unchanged: the fast loop's loads have no side
            // exits, so an iteration runs entirely in the fast copy or
            // entirely in the slow one, and a branch cannot leave a
            // half-applied iteration behind. The classic mode above cannot
            // take this — it permits a hole-read side exit that re-executes
            // the iteration, which is why it insists on a single statement
            // whose one side effect happens last.
            //
            // Reads from BOTH branches are recorded, so the entry guard
            // validates the union of the windows rather than the taken path's.
            // That is the conservative direction: a window only reachable on
            // the untaken branch can make the guard decline a loop it would
            // have run correctly, costing the clone and never correctness.
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                if !masked_window_expression_is_non_collecting(ctx, condition)
                    || !packed_f64_range_loop_pure_expr_collect(
                        condition, counter_id, true, accesses, None,
                    )
                {
                    return false;
                }
                if !packed_f64_range_loop_dense_stmts_collect(
                    ctx,
                    then_branch,
                    counter_id,
                    bound_local,
                    accesses,
                    written,
                    pending_accumulators,
                ) {
                    return false;
                }
                if let Some(else_branch) = else_branch {
                    if !packed_f64_range_loop_dense_stmts_collect(
                        ctx,
                        else_branch,
                        counter_id,
                        bound_local,
                        accesses,
                        written,
                        pending_accumulators,
                    ) {
                        return false;
                    }
                }
            }
            // `break` / `continue` stay rejected here: dense mode's guarantee
            // is that the whole iteration runs in one copy, and an early exit
            // out of a branch is a shape this walk has not reasoned about.
            _ => return false,
        }
    }
    true
}

/// Match-time twin of `masked_window::masked_store_rhs_is_genuine_f64`: at
/// match time no facts are pushed yet, so an in-window read qualifies when its
/// index has a static window over a tracked LocalGet array (the collector
/// records it, so the entry guard will validate that window too), and the
/// counter local qualifies because the range matcher requires (or creates) its
/// shared i32 shadow, making every fast-clone read `sitofp i32 -> double`.
fn dense_masked_store_rhs_is_admissible(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    counter_id: u32,
    _accesses: &std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::Number(_) | Expr::Integer(_) => true,
        Expr::LocalGet(id) => *id == counter_id || ctx.i32_counter_slots.contains_key(id),
        // A counter-offset read (`a[i]`, `a[i ± c]`) is admitted too: the
        // pure walk records its window for the same dense guard, and the
        // lowering serves it from the clone's `PackedF64LoopFact` as a raw
        // load of a slot that guard proved holds a raw-f64 number (#10718).
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            matches!(object.as_ref(), Expr::LocalGet(_))
                && (packed_f64_range_loop_index_offset(index, counter_id).is_some()
                    || crate::collectors::static_index_window(index)
                        .is_some_and(|(lo, hi)| lo >= 0 && hi < i64::from(i32::MAX)))
        }
        // Float arithmetic over admitted operands — see the lowering-side
        // twin (`masked_store_rhs_is_genuine_f64`) for the argument. `%`/`**`
        // stay excluded (runtime-helper lowerings).
        Expr::Binary {
            op, left, right, ..
        } => {
            matches!(
                op,
                perry_hir::BinaryOp::Add
                    | perry_hir::BinaryOp::Sub
                    | perry_hir::BinaryOp::Mul
                    | perry_hir::BinaryOp::Div
            ) && dense_masked_store_rhs_is_admissible(ctx, left, counter_id, _accesses)
                && dense_masked_store_rhs_is_admissible(ctx, right, counter_id, _accesses)
        }
        Expr::Unary {
            op: perry_hir::UnaryOp::Neg,
            operand,
        } => dense_masked_store_rhs_is_admissible(ctx, operand, counter_id, _accesses),
        _ => false,
    }
}
