use super::*;
use crate::stmt::loops::counter_bound::CountedLoop;
use crate::stmt::loops::for_loop::generic::ForParts;
use crate::types::{DOUBLE, I1, I32, I64};

/// Select the counter representation once, rather than hoping LLVM unswitches
/// the dynamic-bound flag past the body's calls / safepoint polls. The entry
/// guard proves `start <= INT32_MAX` and `n <= INT32_MAX`; with only `++` and
/// strict `<`, every taken update ends at most at `n`, so no overflow edge is
/// reachable in the integer version. Larger bounds use doubles from entry.
///
/// The body may branch, call and nest loops, but every edge that leaves the
/// integer copy while the frame lives must reach the double
/// resynchronization at its exit: unlabelled `break` and labels declared in
/// the body stay inside the loop (`jumps_stay_in_loop`), `return` / `throw`
/// leave the frame (no `try` around the loop here, so no catch observes a
/// stale slot), and the loop itself carries no label. Captures and async
/// contexts retain their existing storage protocol.
///
/// The start may be any value (R-I32-START): `let i = start`, `i = a + b`, or
/// no init at all. An int32 literal init (`let i = 0`, `i = 0`,
/// `i = 0, n = a.length`) seeds the counter directly; any other start is in
/// the counter's Number slot when this runs (the init is already lowered) and
/// is admitted once per entry by the same bit-exact test as a carried local:
/// -0, NaN, fractions, out-of-range values and non-Numbers take the slow copy.
///
/// Loop-carried int32 locals (DESIGN-FLOOR C1) ride in the same copy: a
/// local every write of which inside the loop is an exact int32
/// ([`carried_int32_locals`]) lives in a scoped i32 slot there, like the
/// counter. Its value at entry is not proven, so the entry decision tests it
/// once per loop entry, bit-exactly ([`emit_exact_int32_entry`]); -0, NaN,
/// fractions, out-of-range values and non-Numbers take the slow copy, which
/// is the ordinary lowering.
pub(super) fn lower(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<bool> {
    let Some((counter_id, guard)) = prepare(ctx, init, condition, update, body, false) else {
        return Ok(false);
    };
    let mut carried = Vec::new();
    for id in carried_int32_locals(ctx, counter_id, condition, update, body) {
        let slot = emit_exact_int32_entry(ctx, id, &guard.flag_slot)?;
        carried.push((id, slot));
    }
    let carried_ids: Vec<u32> = carried.iter().map(|(id, _)| *id).collect();
    for (id, steps) in stepped_int32_locals(ctx, counter_id, condition, update, body, &carried_ids)
    {
        let slot = emit_exact_int32_entry(ctx, id, &guard.flag_slot)?;
        emit_step_headroom(ctx, &guard, &slot, steps);
        carried.push((id, slot));
    }
    let fast_idx = ctx.new_block("for.iv.fast.preheader");
    let slow_idx = ctx.new_cold_block("for.iv.slow.preheader");
    let merge_idx = ctx.new_block("for.iv.merge");
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    let flag = ctx.block().load(I1, &guard.flag_slot);
    ctx.block().cond_br(&flag, &fast_label, &slow_label);

    ctx.current_block = fast_idx;
    lower_proven(
        ctx,
        counter_id,
        &guard,
        &carried,
        ForParts {
            init,
            condition,
            update,
            body,
        },
    )?;
    ctx.block().br(&merge_label);

    ctx.current_block = slow_idx;
    crate::stmt::int_lane_loop::in_rare_copy(ctx, |ctx| {
        lower_for_after_init_impl(
            ctx,
            ForParts {
                init,
                condition,
                update,
                body,
            },
            "for.iv.slow",
            None,
            false,
            None,
        )
    })?;
    ctx.block().br(&merge_label);
    ctx.current_block = merge_idx;
    Ok(true)
}

/// A receiver region can include this range proof in its existing entry
/// decision. Its plain loop is already the semantic fallback; emitting a
/// second pair of integer/double loops inside that region would copy it again.
pub(super) fn prepare(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    bindings: bool,
) -> Option<(u32, DynamicI32Bound)> {
    use perry_hir::{CompareOp, Expr};
    let Some((counter_id, bound_id, CompareOp::Lt)) =
        condition.and_then(|cond| classify_for_local_bound_dynamic(cond, update, body, ctx))
    else {
        return None;
    };
    // `None`: a non-literal start, tested at entry below.
    let start = entry_literal_counter(ctx, init, counter_id);
    let canonical = bindings
        && ctx.local_slot_reps.get(&counter_id) == Some(&crate::expr::SlotRep::I32)
        && ctx.i32_counter_slots.contains_key(&counter_id);
    let private_update = canonical
        && !ctx.boxed_vars.contains(&counter_id)
        && !ctx.module_globals.contains_key(&counter_id)
        && matches!(update, Some(Expr::Update {
            id, op: perry_hir::UpdateOp::Increment, ..
        }) if *id == counter_id)
        && !stmts_mutate_local(body, counter_id);
    if !crate::expr::canonical_i32_locals_enabled()
        || !ctx.repsel_context_allows_canonical_i32
        || ctx.try_depth != 0
        || !ctx.pending_labels.is_empty()
        || ctx.repsel_closure_ref_locals.contains(&counter_id)
        || ctx.closure_captures.contains_key(&counter_id)
        || (!bindings && ctx.i32_counter_slots.contains_key(&counter_id))
        || (ctx.local_slot_reps.contains_key(&counter_id) && !canonical)
        || !jumps_stay_in_loop(body)
        || !(private_update || dynamic_bound_private_counter_is_safe(ctx, counter_id, update, body))
        || ctx.closure_captures.contains_key(&bound_id)
    {
        return None;
    }
    // A native i32 bound already carries the range/integrality contract.
    // Reuse its slot, including specialized entries that have no double
    // storage. An int32 start plus strict `<` proves every increment fits.
    let mut guard =
        if bindings && ctx.local_slot_reps.get(&bound_id) == Some(&crate::expr::SlotRep::I32) {
            let bound_i32_slot = ctx.i32_counter_slots.get(&bound_id)?.clone();
            let shared = ctx.i32_counter_slots.get(&counter_id).cloned();
            let counter_is_private = shared.is_none();
            let flag_slot = ctx.func.alloca_entry(I1);
            ctx.block().store(I1, "true", &flag_slot);
            let counter_i32_slot = match (shared, start) {
                (Some(slot), _) => slot,
                (None, Some(start)) => {
                    let slot = ctx.func.alloca_entry(I32);
                    ctx.block().store(I32, &start.to_string(), &slot);
                    slot
                }
                (None, None) => emit_exact_int32_entry(ctx, counter_id, &flag_slot).ok()?,
            };
            DynamicI32Bound {
                op: CompareOp::Lt,
                flag_slot,
                bound_i32_slot,
                counter_i32_slot,
                counter_is_private,
            }
        } else {
            emit_guarded_i32_bound_with_start(
                ctx,
                CountedLoop {
                    counter_id,
                    bound_id,
                    op: CompareOp::Lt,
                    update,
                    body,
                },
                "for.iv",
                None,
                start,
            )?
        };
    if canonical {
        // An entry miss may have a bound beyond i32. Give the checked
        // loop Number storage instead of leaving `++` on a canonical i32
        // slot that would wrap at 2^31. The fast copy borrows the old slot
        // only under its range guard and resynchronizes this Number slot.
        let slot = ctx.func.alloca_entry(DOUBLE);
        let current = ctx.block().load(I32, &guard.counter_i32_slot);
        let number = ctx.block().sitofp(I32, &current, DOUBLE);
        ctx.block().store(DOUBLE, &number, &slot);
        ctx.locals.insert(counter_id, slot);
        ctx.local_slot_reps.remove(&counter_id);
        ctx.i32_counter_slots.remove(&counter_id);
        guard.counter_is_private = true;
    }
    Some((counter_id, guard))
}

/// Called only in a branch dominated by the prepared guard's passing flag.
pub(super) fn lower_proven(
    ctx: &mut FnCtx<'_>,
    counter_id: u32,
    guard: &DynamicI32Bound,
    carried: &[(u32, String)],
    ForParts {
        init,
        condition,
        update,
        body,
    }: ForParts<'_>,
) -> Result<()> {
    let bound = ctx.block().load(I32, &guard.bound_i32_slot);
    // Scoped canonical storage: LocalGet materializes a double only where
    // used, and Update touches only i32. Never publish this slot to the slow
    // version: its counter may legitimately cross 2^31 (the #6072 regression).
    ctx.i32_counter_slots
        .insert(counter_id, guard.counter_i32_slot.clone());
    let previous_rep = ctx
        .local_slot_reps
        .insert(counter_id, crate::expr::SlotRep::I32);
    // The i32 slot is the counter's only storage inside this copy, exactly
    // as for a canonical-i32 local (which has no `ctx.locals` entry): a
    // nested loop, call argument or branch in the body can then never read
    // the double slot, which is stale until the exit below.
    let double_slot = if previous_rep != Some(crate::expr::SlotRep::I32) {
        ctx.locals.remove(&counter_id)
    } else {
        None
    };
    // Carried int32 locals: the same scoped protocol. Each has a plain
    // double slot and no rep outside (`carried_int32_locals`).
    let carried_doubles: Vec<(u32, String, Option<String>)> = carried
        .iter()
        .map(|(id, slot)| {
            ctx.i32_counter_slots.insert(*id, slot.clone());
            ctx.local_slot_reps.insert(*id, crate::expr::SlotRep::I32);
            (*id, slot.clone(), ctx.locals.remove(id))
        })
        .collect();
    let preheader = ctx.current_block;
    let clone_start = ctx.func.num_blocks();
    let lowered = lower_for_after_init_impl(
        ctx,
        ForParts {
            init,
            condition,
            update,
            body,
        },
        "for.iv.fast",
        Some((counter_id, bound)),
        false,
        None,
    );
    if lowered.is_ok() {
        // Inside a call-free loop copy the copy also leaves in the middle,
        // and the ordinary loop resumes from the double slots.
        let mut private: Vec<(u32, String, String, Option<_>)> = carried_doubles
            .iter()
            .filter_map(|(id, slot, double)| {
                let shadow = ctx.shadow_slot_map.get(id).copied();
                Some((*id, slot.clone(), double.clone()?, shadow))
            })
            .collect();
        if let Some(double) = &double_slot {
            private.push((
                counter_id,
                guard.counter_i32_slot.clone(),
                double.clone(),
                None,
            ));
        }
        super::note_private_clone(ctx, preheader, clone_start, move |ctx| {
            for (id, slot, double, shadow) in private {
                let value = ctx.block().load(I32, &slot);
                let value = ctx.block().sitofp(I32, &value, DOUBLE);
                crate::expr::int_or_miss::store_number(ctx, id, &value, &double);
                if let Some(shadow) = shadow {
                    crate::expr::emit_shadow_slot_clear(ctx, shadow);
                }
            }
        });
    }
    // Write-back at the copy's one exit block (below); `return` / `throw`
    // leave the frame, where no closure, catch or resumed frame can read
    // the stale double slot (`carried_int32_locals`, `prepare`).
    for (id, slot, double_slot) in carried_doubles {
        if let Some(double_slot) = double_slot {
            if lowered.is_ok() && !ctx.block().is_terminated() {
                let value = ctx.block().load(I32, &slot);
                let value = ctx.block().sitofp(I32, &value, DOUBLE);
                crate::expr::int_or_miss::store_number(ctx, id, &value, &double_slot);
                if let Some(shadow) = ctx.shadow_slot_map.get(&id).copied() {
                    crate::expr::emit_shadow_slot_clear(ctx, shadow);
                }
            }
            ctx.locals.insert(id, double_slot);
        }
        ctx.local_slot_reps.remove(&id);
        ctx.i32_counter_slots.remove(&id);
    }
    if let Some(double_slot) = double_slot {
        // The copy's one exit block: the failed cond, `break`, and labels
        // declared in the body all land here (`jumps_stay_in_loop`).
        if lowered.is_ok() && !ctx.block().is_terminated() {
            let counter = ctx.block().load(I32, &guard.counter_i32_slot);
            let counter_double = ctx.block().sitofp(I32, &counter, DOUBLE);
            crate::expr::int_or_miss::store_number(ctx, counter_id, &counter_double, &double_slot);
        }
        ctx.locals.insert(counter_id, double_slot);
    }
    match previous_rep {
        Some(rep) => {
            ctx.local_slot_reps.insert(counter_id, rep);
        }
        None => {
            ctx.local_slot_reps.remove(&counter_id);
        }
    }
    if guard.counter_is_private {
        ctx.i32_counter_slots.remove(&counter_id);
    }
    lowered
}

/// Loop-carried int32 locals of the counted loop: locals other than the
/// counter that the loop writes only by `LocalSet`, every value of which is an
/// exact int32 when the carried set and the counter are i32 slots
/// (`is_exact_int32_write`, pruned to a fixed point). `++`/`--` (which can
/// leave int32) and writes from closures are out, and so is any local whose
/// storage is not one plain double slot: boxed, captured, closure-referenced
/// (a closure snapshots the double slot), module globals, scope-env and
/// elided-arguments bindings, locals that already have a representation, and
/// locals whose int32 fact is witnessed in check mode.
fn carried_int32_locals(
    ctx: &FnCtx<'_>,
    counter_id: u32,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Vec<u32> {
    use perry_hir::Expr;
    use std::collections::{BTreeMap, HashMap, HashSet};
    fn deep<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr)) {
        f(e);
        perry_hir::walker::walk_expr_children(e, &mut |child| deep(child, f));
    }
    let mut writes: BTreeMap<u32, Vec<Expr>> = BTreeMap::new();
    let mut stepped: HashSet<u32> = HashSet::new();
    let mut note = |e: &Expr| match e {
        Expr::LocalSet(id, value) => writes.entry(*id).or_default().push((**value).clone()),
        Expr::Update { id, .. } => {
            stepped.insert(*id);
        }
        _ => {}
    };
    perry_hir::tdz_check::for_each_stmts_expr_shallow(body, &mut note);
    for e in condition.into_iter().chain(update) {
        deep(e, &mut note);
    }
    // A declaration in the loop writes its local too (a `var` declarator
    // stores into the binding the loop carries): no carried slot for it.
    fn lets<'a>(stmts: &'a [Stmt], f: &mut dyn FnMut(u32, &'a Expr)) {
        fn one<'a>(s: &'a Stmt, f: &mut dyn FnMut(u32, &'a Expr)) {
            if let Stmt::Let { id, init, .. } = s {
                f(*id, perry_hir::walker::let_stored_value(init));
            }
            perry_hir::walker::stmt_for_each_child(s, &mut |c| one(c, f));
        }
        stmts.iter().for_each(|s| one(s, f));
    }
    lets(body, &mut |id, _| {
        stepped.insert(id);
    });
    let plain = |id: u32| !stepped.contains(&id) && plain_carried_slot(ctx, counter_id, id);
    let mut set: Vec<u32> = writes.keys().copied().filter(|id| plain(*id)).collect();
    loop {
        let slots: HashMap<u32, String> = set
            .iter()
            .chain(std::iter::once(&counter_id))
            .map(|id| (*id, String::new()))
            .collect();
        let before = set.len();
        set.retain(|id| {
            writes[id]
                .iter()
                .all(|value| crate::expr::is_exact_int32_write(ctx, value, &slots))
        });
        if set.len() == before {
            return set;
        }
    }
}

/// A local of the copy that can live in a scoped i32 slot: one plain double
/// slot and no representation outside (see [`carried_int32_locals`]).
fn plain_carried_slot(ctx: &FnCtx<'_>, counter_id: u32, id: u32) -> bool {
    id != counter_id
        && ctx.locals.contains_key(&id)
        && !ctx.local_slot_reps.contains_key(&id)
        && !ctx.i32_counter_slots.contains_key(&id)
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !ctx.repsel_closure_ref_locals.contains(&id)
        && !ctx.array_row_aliases.contains_key(&id)
        && !ctx.unsigned_i32_locals.contains(&id)
        && !ctx.elided_arguments.contains_key(&id)
        && crate::scope_env::access::slot(ctx, id).is_none()
        && !crate::codegen::facts_int32_locals::checked(ctx, id)
}

/// Stepped int32 locals (R-STEP-CARRIED): a local the copy writes ONLY by
/// `++`, at a fixed number `k` of places that each run at most once per
/// iteration (none inside a nested loop, none in the loop's own condition or
/// update), with `k` returned. Over the copy's at most `n - start`
/// iterations it grows by at most `k * (n - start)`, so an entry value
/// `p0` with `p0 + k * max(0, n - start) <= INT32_MAX`
/// ([`emit_step_headroom`]) keeps every `++` an exact int32: the i32 slot
/// never wraps. Any other entry takes the slow copy, the ordinary lowering.
fn stepped_int32_locals(
    ctx: &FnCtx<'_>,
    counter_id: u32,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    carried: &[u32],
) -> Vec<(u32, u32)> {
    use perry_hir::{Expr, UpdateOp};
    let mut ids = std::collections::BTreeSet::new();
    perry_hir::tdz_check::for_each_stmts_expr_shallow(body, &mut |e| {
        if let Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } = e
        {
            ids.insert(*id);
        }
    });
    ids.into_iter()
        .filter(|id| !carried.contains(id) && plain_carried_slot(ctx, counter_id, *id))
        .filter(|id| {
            !condition.is_some_and(|e| expr_mutates_local(e, *id))
                && !update.is_some_and(|e| expr_mutates_local(e, *id))
        })
        .filter_map(|id| {
            let steps = step_count(body, id)?;
            // Bounded so the headroom product stays far inside i64.
            (1..=1024).contains(&steps).then_some((id, steps))
        })
        .collect()
}

/// The number of `++id` / `id++` sites in `stmts` that run at most once per
/// pass, or `None` when `stmts` writes `id` any other way or inside a loop.
fn step_count(stmts: &[Stmt], id: u32) -> Option<u32> {
    use perry_hir::{Expr, UpdateOp};
    fn in_expr(e: &Expr, id: u32, n: &mut u32, bad: &mut bool) {
        match e {
            Expr::Update { id: target, op, .. } if *target == id => match op {
                UpdateOp::Increment => *n += 1,
                UpdateOp::Decrement => *bad = true,
            },
            Expr::LocalSet(target, _) if *target == id => *bad = true,
            // A closure runs an unknown number of times. The slot test
            // already refuses a closure-referenced local; this keeps the
            // count exact on its own.
            Expr::Closure { .. } => *bad |= expr_mutates_local(e, id),
            _ => perry_hir::walker::walk_expr_children(e, &mut |c| in_expr(c, id, n, bad)),
        }
    }
    let mut n = 0u32;
    let mut bad = false;
    for stmt in stmts {
        match stmt {
            Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => {
                if stmts_mutate_local(std::slice::from_ref(stmt), id) {
                    return None;
                }
            }
            Stmt::Labeled { body, .. } => n += step_count(std::slice::from_ref(&**body), id)?,
            Stmt::Let { init, .. } => {
                bad |= perry_hir::walker::stmt_writes_local_itself(stmt, id);
                if let Some(e) = init {
                    in_expr(e, id, &mut n, &mut bad);
                }
            }
            Stmt::Expr(e) | Stmt::Return(Some(e), _) | Stmt::Throw(e) => {
                in_expr(e, id, &mut n, &mut bad)
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                in_expr(condition, id, &mut n, &mut bad);
                n += step_count(then_branch, id)?;
                if let Some(branch) = else_branch {
                    n += step_count(branch, id)?;
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                n += step_count(body, id)?;
                if let Some(clause) = catch {
                    n += step_count(&clause.body, id)?;
                }
                if let Some(body) = finally {
                    n += step_count(body, id)?;
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                in_expr(discriminant, id, &mut n, &mut bad);
                for case in cases {
                    if let Some(test) = &case.test {
                        in_expr(test, id, &mut n, &mut bad);
                    }
                    n += step_count(&case.body, id)?;
                }
            }
            Stmt::Return(None, _)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
        if bad {
            return None;
        }
    }
    Some(n)
}

/// The entry headroom test of a stepped local (R-STEP-CARRIED): with the
/// copy's bound `n` and counter start `s` (both int32 when the flag holds),
/// `p0 + k * max(0, n - s) <= INT32_MAX`, computed in i64 (each term is
/// below 2^33, `k <= 1024`: no overflow). ANDed into the entry flag.
fn emit_step_headroom(ctx: &mut FnCtx<'_>, guard: &DynamicI32Bound, slot: &str, steps: u32) {
    let blk = ctx.block();
    let n = blk.load(I32, &guard.bound_i32_slot);
    let s = blk.load(I32, &guard.counter_i32_slot);
    let p0 = blk.load(I32, slot);
    let n = blk.sext(I32, &n, I64);
    let s = blk.sext(I32, &s, I64);
    let p0 = blk.sext(I32, &p0, I64);
    let span = blk.sub(I64, &n, &s);
    let ahead = blk.icmp_sgt(I64, &span, "0");
    let span = blk.select(I1, &ahead, I64, &span, "0");
    let grow = blk.mul(I64, &span, &steps.to_string());
    let last = blk.add(I64, &p0, &grow);
    let fits = blk.icmp_sle(I64, &last, &i32::MAX.to_string());
    let flag = blk.load(I1, &guard.flag_slot);
    let flag = blk.and(I1, &flag, &fits);
    blk.store(I1, &flag, &guard.flag_slot);
}

/// The loop-entry representation test of one carried local (DESIGN-FLOOR
/// C1, owner Q1): its current value is a Number whose bits are exactly
/// `sitofp(fptosi(v))` with `|v| < 2^31`. A tagged value is a NaN and fails
/// the ordered compare; `-0` fails the bitwise compare; the conversion only
/// sees a value the compare admitted (a `select`, so no poison). The result
/// is ANDed into the copy's entry flag and the i32 seeds the local's slot.
fn emit_exact_int32_entry(ctx: &mut FnCtx<'_>, id: u32, flag_slot: &str) -> Result<String> {
    let value = crate::expr::lower_expr(ctx, &perry_hir::Expr::LocalGet(id))?;
    let blk = ctx.block();
    let magnitude = blk.call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, &value)]);
    let in_range = blk.fcmp("olt", &magnitude, "0x41E0000000000000");
    let safe = blk.select(I1, &in_range, DOUBLE, &value, "0.0");
    let int = blk.fptosi(DOUBLE, &safe, I32);
    let back = blk.sitofp(I32, &int, DOUBLE);
    let back_bits = blk.bitcast_double_to_i64(&back);
    let bits = blk.bitcast_double_to_i64(&value);
    let same = blk.icmp_eq(I64, &back_bits, &bits);
    let exact = blk.and(I1, &in_range, &same);
    let flag = blk.load(I1, flag_slot);
    let flag = blk.and(I1, &flag, &exact);
    blk.store(I1, &flag, flag_slot);
    let slot = ctx.func.alloca_entry(I32);
    ctx.block().store(I32, &int, &slot);
    Ok(slot)
}

/// Every labelled `break` / `continue` in `body` (closures excluded: they
/// cannot jump out of this frame) names a label declared inside `body`, so
/// no jump bypasses the loop's own exit or update block.
fn jumps_stay_in_loop(body: &[Stmt]) -> bool {
    let mut declared = Vec::new();
    let mut targets = Vec::new();
    perry_hir::tdz_check::for_each_stmt_shallow(body, &mut |stmt| match stmt {
        Stmt::Labeled { label, .. } => declared.push(label.clone()),
        Stmt::LabeledBreak(label) | Stmt::LabeledContinue(label) => targets.push(label.clone()),
        _ => {}
    });
    targets.iter().all(|label| declared.contains(label))
}
