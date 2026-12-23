//! Reduce-accumulator admission for the stable-packed fast clone.
//!
//! Split out of `stable_packed_loop.rs` to keep it under the 2,000-line file
//! gate. The entry point is [`collect_numeric_accumulators`]; the fact it
//! feeds is consumed by `type_analysis::is_numeric_expr`'s `LocalGet` arm and
//! the tag tests the caller emits in the fast preheader.

use perry_hir::{Expr, Stmt};

use crate::expr::FnCtx;

/// `PERRY_PACKED_LOOP_NUMERIC_ACCUMULATOR` gate (default on): admit reduce
/// accumulators into the fast clone's numeric proof. `=0`/`off`/`false` keeps
/// the pre-existing lowering (dynamic `+` per element) for A/B bisection.
pub(super) fn packed_loop_numeric_accumulators_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_PACKED_LOOP_NUMERIC_ACCUMULATOR").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// Fail-closed walk: is `expr` numeric with every leaf provable numeric
/// INSIDE the fast clone? Leaves are literals, the exact `array[counter]`
/// read (proven raw f64 by the clone's guard — the caller only admits
/// accumulators when `numeric_elements` is set), locals that are numeric on
/// their own, and the candidate accumulators themselves (the induction
/// hypothesis — the preheader tag test is the base case). Anything else —
/// calls, property reads, other indexed reads, closures — declines the
/// accumulator. `Add` is safe here for the same reason the element-shape walk
/// documents: with every admitted leaf numeric, string concatenation is
/// unreachable.
fn accumulator_rhs_is_numeric(
    ctx: &FnCtx<'_>,
    expr: &Expr,
    array_ids: &std::collections::BTreeSet<u32>,
    counter_id: u32,
    offset_reads_inlined: bool,
    masked_reads_validated: bool,
    affine_reads: bool,
    // The tier lowers `a[outer]` with `outer` an enclosing loop's i32 counter
    // as a bounds-tested load that side-exits before producing a value
    // (`index_get::foreign_packed_loop_read`).
    foreign_reads_tested: bool,
    candidates: &std::collections::BTreeSet<u32>,
) -> bool {
    match expr {
        Expr::Number(_) | Expr::Integer(_) => true,
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            let Expr::LocalGet(a) = object.as_ref() else {
                return false;
            };
            if !array_ids.contains(a) {
                return false;
            }
            match index.as_ref() {
                // `a[outer]`: the same read the numeric tier's body walk
                // admits (`is_packed_f64_loop_foreign_read_index`), lowered as
                // a bounds-tested load of the tested array.
                Expr::LocalGet(i) if *i != counter_id => {
                    foreign_reads_tested
                        && super::loops::is_packed_f64_loop_foreign_read_index(
                            ctx, object, index, *a, counter_id,
                        )
                }
                Expr::LocalGet(_) => true,
                // `a[counter +/- c]`. Admissible only when the caller's tier
                // emits an INLINE packed load for an offset index, because
                // that load is what makes the value a Number: the range tier
                // publishes `window_validated`, so its guard proved the whole
                // window, and its hole-tolerant loads side-exit before
                // producing a value. A tier that falls back to a generic read
                // for the offset can yield `undefined`, and admitting that as
                // numeric would be a wrong answer rather than a missed
                // optimisation — so the caller states which it is.
                //
                // Without this the read is not numeric, the accumulator never
                // earns its number proof, and every `+` in the enclosing
                // expression lowers to a tag-test diamond over
                // `js_dynamic_string_or_number_add`.
                // A separate `_ if offset_reads_inlined` arm above the masked arm would swallow every
                // non-offset index whenever the flag is set, leaving the masked test below it
                // unreachable; one combined catch-all keeps both reachable.
                _ => {
                    (offset_reads_inlined
                        && crate::expr::packed_f64_loop_index_parts(index)
                            .is_some_and(|(i, _)| i == counter_id))
                        // Dense masked mode: the entry guard validated the
                        // union of every static window hole-free, so an
                        // in-window read is a genuine Number.
                        || (masked_reads_validated
                            && crate::collectors::static_index_window(index).is_some())
                        // Classic affine mode (#9253 family): the read is
                        // either a window-proven raw load or a checked load
                        // that side-exits before producing a value — numeric
                        // either way. Admission must mirror the matcher's,
                        // via the shared predicate.
                        || (affine_reads
                            && super::loops::affine_leaf_admissible(ctx, index, counter_id))
                }
            }
        }
        Expr::LocalGet(id) => {
            candidates.contains(id) || crate::type_analysis::is_numeric_expr(ctx, expr)
        }
        Expr::Binary { left, right, .. } => {
            accumulator_rhs_is_numeric(
                ctx,
                left,
                array_ids,
                counter_id,
                offset_reads_inlined,
                masked_reads_validated,
                affine_reads,
                foreign_reads_tested,
                candidates,
            ) && accumulator_rhs_is_numeric(
                ctx,
                right,
                array_ids,
                counter_id,
                offset_reads_inlined,
                masked_reads_validated,
                affine_reads,
                foreign_reads_tested,
                candidates,
            )
        }
        // `a ?? b` with a numeric `a` is `a`: a Number is never nullish.
        Expr::Logical {
            op: perry_hir::LogicalOp::Coalesce,
            left,
            ..
        } if !super::this_field_fast_off() => accumulator_rhs_is_numeric(
            ctx,
            left,
            array_ids,
            counter_id,
            offset_reads_inlined,
            masked_reads_validated,
            affine_reads,
            foreign_reads_tested,
            candidates,
        ),
        Expr::NumberCoerce(operand) => accumulator_rhs_is_numeric(
            ctx,
            operand,
            array_ids,
            counter_id,
            offset_reads_inlined,
            masked_reads_validated,
            affine_reads,
            foreign_reads_tested,
            candidates,
        ),
        Expr::Unary { op, operand } => {
            matches!(
                op,
                perry_hir::UnaryOp::Neg | perry_hir::UnaryOp::Pos | perry_hir::UnaryOp::BitNot
            ) && accumulator_rhs_is_numeric(
                ctx,
                operand,
                array_ids,
                counter_id,
                offset_reads_inlined,
                masked_reads_validated,
                affine_reads,
                foreign_reads_tested,
                candidates,
            )
        }
        Expr::MathAbs(v)
        | Expr::MathSqrt(v)
        | Expr::MathFloor(v)
        | Expr::MathCeil(v)
        | Expr::MathRound(v)
        | Expr::MathTrunc(v)
        | Expr::MathSign(v)
        | Expr::MathFround(v) => accumulator_rhs_is_numeric(
            ctx,
            v,
            array_ids,
            counter_id,
            offset_reads_inlined,
            masked_reads_validated,
            affine_reads,
            foreign_reads_tested,
            candidates,
        ),
        Expr::MathImul(l, r) | Expr::MathPow(l, r) => {
            accumulator_rhs_is_numeric(
                ctx,
                l,
                array_ids,
                counter_id,
                offset_reads_inlined,
                masked_reads_validated,
                affine_reads,
                foreign_reads_tested,
                candidates,
            ) && accumulator_rhs_is_numeric(
                ctx,
                r,
                array_ids,
                counter_id,
                offset_reads_inlined,
                masked_reads_validated,
                affine_reads,
                foreign_reads_tested,
                candidates,
            )
        }
        Expr::MathMin(values) | Expr::MathMax(values) => values.iter().all(|v| {
            accumulator_rhs_is_numeric(
                ctx,
                v,
                array_ids,
                counter_id,
                offset_reads_inlined,
                masked_reads_validated,
                affine_reads,
                foreign_reads_tested,
                candidates,
            )
        }),
        _ => false,
    }
}

/// Collect every write (`LocalSet` / `Update`) per local in `body`, without
/// descending into nested closures (their writes go through boxes, and a
/// boxed local is excluded from admission anyway).
pub(crate) fn collect_local_writes<'a>(
    stmts: &'a [Stmt],
    out: &mut std::collections::BTreeMap<u32, Vec<Option<&'a Expr>>>,
) {
    fn walk_expr<'a>(
        expr: &'a Expr,
        out: &mut std::collections::BTreeMap<u32, Vec<Option<&'a Expr>>>,
    ) {
        match expr {
            Expr::LocalSet(id, value) => {
                out.entry(*id).or_default().push(Some(value));
                walk_expr(value, out);
            }
            Expr::Update { id, .. } => {
                out.entry(*id).or_default().push(None);
            }
            Expr::Closure { .. } => {}
            other => {
                perry_hir::walker::walk_expr_children(other, &mut |child| walk_expr(child, out));
            }
        }
    }
    fn walk_stmt<'a>(
        stmt: &'a Stmt,
        out: &mut std::collections::BTreeMap<u32, Vec<Option<&'a Expr>>>,
    ) {
        match stmt {
            Stmt::Let { init, .. } => {
                if let Some(init) = init {
                    walk_expr(init, out);
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => walk_expr(e, out),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    walk_expr(e, out);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                walk_expr(condition, out);
                for s in then_branch {
                    walk_stmt(s, out);
                }
                if let Some(body) = else_branch {
                    for s in body {
                        walk_stmt(s, out);
                    }
                }
            }
            Stmt::While { condition, body } => {
                walk_expr(condition, out);
                for s in body {
                    walk_stmt(s, out);
                }
            }
            Stmt::DoWhile { body, condition } => {
                for s in body {
                    walk_stmt(s, out);
                }
                walk_expr(condition, out);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    walk_stmt(init, out);
                }
                if let Some(condition) = condition {
                    walk_expr(condition, out);
                }
                if let Some(update) = update {
                    walk_expr(update, out);
                }
                for s in body {
                    walk_stmt(s, out);
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                for s in body {
                    walk_stmt(s, out);
                }
                if let Some(catch) = catch {
                    for s in &catch.body {
                        walk_stmt(s, out);
                    }
                }
                if let Some(body) = finally {
                    for s in body {
                        walk_stmt(s, out);
                    }
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                walk_expr(discriminant, out);
                for case in cases {
                    if let Some(test) = &case.test {
                        walk_expr(test, out);
                    }
                    for s in &case.body {
                        walk_stmt(s, out);
                    }
                }
            }
            Stmt::Labeled { body, .. } => walk_stmt(body, out),
            Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }
    for stmt in stmts {
        walk_stmt(stmt, out);
    }
}

/// Reduce accumulators the fast clone may prove numeric: plain uncaptured
/// locals whose every write in `body` is numeric-preserving under the
/// fixpoint. `Update` writes preserve Number-ness on a Number (BigInt cannot
/// appear: the preheader proves the base case and no admitted write produces
/// one). Fail-closed at every step.
pub(super) fn collect_numeric_accumulators(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    array_ids: &std::collections::BTreeSet<u32>,
    counter_id: u32,
    offset_reads_inlined: bool,
    masked_reads_validated: bool,
    // Reads with an affine index over the counter qualify as numeric leaves:
    // inside the clone they are either window-proven raw loads or checked
    // loads whose failure side-exits before producing a value. The predicate
    // must match the matcher's admission exactly (the #9259 drift rule) —
    // `affine_leaf_admissible` is shared for that reason.
    affine_reads: bool,
    foreign_reads_tested: bool,
) -> Vec<u32> {
    collect_numeric_accumulators_over(
        ctx,
        body,
        array_ids,
        counter_id,
        offset_reads_inlined,
        masked_reads_validated,
        affine_reads,
        foreign_reads_tested,
        &std::collections::BTreeSet::new(),
    )
}

/// Element bindings the fast clone may prove numeric: the leading `Let`s of
/// `body` initialized by exactly `array[counter]` and never written again,
/// the shape `const x = a[k]` that a for-of walk (`for_of_guard`) and a
/// hand-written counted read both open with. The init is the same leaf
/// [`accumulator_rhs_is_numeric`] admits for every tier, and each iteration
/// runs the binding before anything else in the body, so every read of it
/// inside the clone sees that iteration's Number. Only a prefix of the body
/// qualifies: a later binding could be read before it runs.
pub(super) fn collect_numeric_element_lets(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    array_ids: &std::collections::BTreeSet<u32>,
    counter_id: u32,
) -> std::collections::BTreeSet<u32> {
    let mut lets = std::collections::BTreeSet::new();
    if !packed_loop_numeric_accumulators_enabled() {
        return lets;
    }
    let mut writes = std::collections::BTreeMap::new();
    collect_local_writes(body, &mut writes);
    let declared = declared_locals(body);
    for stmt in body {
        let Stmt::Let {
            id,
            init: Some(Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }),
            ..
        } = stmt
        else {
            break;
        };
        // An element binding is a NEW binding of each iteration: its own
        // `Let` is its only write, and the local is not bound before the
        // loop. A `var x = a[i]` declarator stores into the function's one
        // binding of `x`, which a read after the loop (or before it in the
        // next iteration) sees, so it is no element binding.
        let admitted = matches!(object.as_ref(), Expr::LocalGet(a) if array_ids.contains(a))
            && matches!(index.as_ref(), Expr::LocalGet(i) if *i == counter_id)
            && !writes.contains_key(id)
            && declared.get(id) == Some(&1)
            && !crate::stmt::let_stmt::local_is_bound(ctx, *id)
            && !ctx.boxed_vars.contains(id)
            && !ctx.closure_captures.contains_key(id)
            && !ctx.module_globals.contains_key(id);
        if !admitted {
            break;
        }
        lets.insert(*id);
    }
    lets
}

/// [`collect_numeric_accumulators`] with `element_lets`
/// ([`collect_numeric_element_lets`]) as additional numeric leaves. The caller
/// opens the clone's Number scope over them too; they are not accumulators
/// (no preheader tag test, no write-back).
pub(super) fn collect_numeric_accumulators_over(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    array_ids: &std::collections::BTreeSet<u32>,
    counter_id: u32,
    offset_reads_inlined: bool,
    masked_reads_validated: bool,
    affine_reads: bool,
    foreign_reads_tested: bool,
    element_lets: &std::collections::BTreeSet<u32>,
) -> Vec<u32> {
    if !packed_loop_numeric_accumulators_enabled() {
        return Vec::new();
    }
    let mut writes = std::collections::BTreeMap::new();
    collect_local_writes(body, &mut writes);
    let declared = declared_locals(body);
    let mut candidates: std::collections::BTreeSet<u32> = writes
        .keys()
        .copied()
        .filter(|id| {
            // A declaration in the body writes the local too (a `var`
            // declarator stores into the binding the loop carries); such a
            // local is no accumulator.
            !declared.contains_key(id)
                && !array_ids.contains(id)
                && *id != counter_id
                && ctx.locals.contains_key(id)
                && !ctx.boxed_vars.contains(id)
                && !ctx.closure_captures.contains_key(id)
                && !ctx.module_globals.contains_key(id)
                && !ctx.i32_counter_slots.contains_key(id)
                && ctx.shadow_slot_map.contains_key(id)
        })
        .collect();
    loop {
        // The induction hypothesis (the candidates) plus the element lets.
        let leaves: std::collections::BTreeSet<u32> =
            candidates.union(element_lets).copied().collect();
        let rejected: Vec<u32> = candidates
            .iter()
            .copied()
            .filter(|id| {
                !writes[id].iter().all(|write| match write {
                    Some(rhs) => accumulator_rhs_is_numeric(
                        ctx,
                        rhs,
                        array_ids,
                        counter_id,
                        offset_reads_inlined,
                        masked_reads_validated,
                        affine_reads,
                        foreign_reads_tested,
                        &leaves,
                    ),
                    // `Update` (++/--): ToNumeric(Number) ± 1 is a Number.
                    None => true,
                })
            })
            .collect();
        if rejected.is_empty() {
            break;
        }
        for id in rejected {
            candidates.remove(&id);
        }
    }
    candidates.into_iter().collect()
}

/// How many times each local is declared (`Stmt::Let`) in `stmts`, nested
/// statements included, closure bodies not. A declaration writes its local
/// (`perry_hir::walker::stmt_writes_local_itself`): the write sets above
/// hold assignments and updates only, so a scan that needs every write of a
/// local reads both.
pub(crate) fn declared_locals(stmts: &[Stmt]) -> std::collections::BTreeMap<u32, u32> {
    fn walk(s: &Stmt, out: &mut std::collections::BTreeMap<u32, u32>) {
        if let Stmt::Let { id, .. } = s {
            *out.entry(*id).or_default() += 1;
        }
        perry_hir::walker::stmt_for_each_child(s, &mut |c| walk(c, out));
    }
    let mut out = std::collections::BTreeMap::new();
    stmts.iter().for_each(|s| walk(s, &mut out));
    out
}
