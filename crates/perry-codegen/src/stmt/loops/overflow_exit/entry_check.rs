//! The entry check that proves a counter stays in i32 for the whole loop.

use super::*;
use crate::types::{I1, I32, I64};

/// A guard operand the counter-versioned entry check may read once: an int32
/// literal, or an int32 slot that neither the body, the guard nor the update
/// writes.
pub(super) fn counter_guard_operand_is_invariant_i32(
    ctx: &FnCtx<'_>,
    e: &perry_hir::Expr,
    counter_id: u32,
    body: &[Stmt],
    cond: &perry_hir::Expr,
    update: &perry_hir::Expr,
) -> bool {
    use perry_hir::Expr;
    match e {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::LocalGet(id) => {
            *id != counter_id
                && ctx.i32_counter_slots.contains_key(id)
                && !stmts_mutate_local(body, *id)
                && !expr_mutates_local(cond, *id)
                && !expr_mutates_local(update, *id)
        }
        _ => false,
    }
}

/// The entry check of a counter-versioned loop.
pub(in crate::stmt::loops) struct CounterEntryCheck {
    /// `i1`: every condition below held at loop entry.
    pub(in crate::stmt::loops) passed: String,
    /// Buffer views the body indexes by the counter itself.
    pub(in crate::stmt::loops) views: Vec<u32>,
    /// At-rest locals the body indexes by the counter, with their floor
    /// (I32 at rest B2, `rest_counter::collect`).
    pub(in crate::stmt::loops) rest: Vec<(u32, u32)>,
}

/// Build the entry check that licenses the fast copy of an overflow-exit
/// loop, from the ACTUAL i32 values the loop compares and adds — not from
/// any range fact — so it holds whatever those values are:
///
/// * the init did not overflow and the counter is `>= 0`;
/// * the step is `>= 0` (the counter never decreases);
/// * `B + step` (`B - 1 + step` under `<`) fits i32 for the guard bound `B`:
///   the step runs only after `counter <= B` held this iteration, so it
///   cannot overflow;
/// * `B + 1 <= length` (`B <= length` under `<`) for every fixed-length view
///   indexed by the counter: every index the guard admits is in bounds;
/// * `B + 1 <= floor` (`B <= floor` under `<`) for every at-rest local the
///   body indexes by the counter (I32 at rest B2): every index the guard
///   admits is a present slot.
///
/// `B` and the step must be loop-invariant int32 slots or literals and the
/// body must not write the counter (the overflow-exit rule already requires
/// it). `None` when any piece is missing; the loop then has only its checked
/// copy. A labelled loop is not copied: the first copy would consume the
/// label.
pub(in crate::stmt::loops) fn counter_entry_check(
    ctx: &mut FnCtx<'_>,
    counter_id: u32,
    flag_slot: Option<&str>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Result<Option<CounterEntryCheck>> {
    use perry_hir::{CompareOp, Expr};
    let (Some(cond), Some(update)) = (condition, update) else {
        return Ok(None);
    };
    if !ctx.pending_labels.is_empty() || stmts_mutate_local(body, counter_id) {
        return Ok(None);
    }
    let invariant_i32 = |ctx: &FnCtx<'_>, e: &Expr| -> bool {
        counter_guard_operand_is_invariant_i32(ctx, e, counter_id, body, cond, update)
    };
    let Some((op, bound)) =
        crate::collectors::exact_i32_range::upper_guard_conjuncts(cond, counter_id)
            .into_iter()
            .find(|(_, bound)| invariant_i32(ctx, bound))
    else {
        return Ok(None);
    };
    let step = overflow_exit_step_operand(update, counter_id);
    if step.is_some_and(|s| !invariant_i32(ctx, s)) {
        return Ok(None);
    }
    let load_i32 = |ctx: &mut FnCtx<'_>, e: &Expr| -> String {
        match e {
            Expr::Integer(n) => n.to_string(),
            Expr::LocalGet(id) => {
                let slot = ctx.i32_counter_slots[id].clone();
                ctx.block().load(I32, &slot)
            }
            _ => unreachable!("checked invariant_i32"),
        }
    };
    let mut views = Vec::new();
    collect_counter_indexed_views(ctx, body, counter_id, &mut views);
    let rest = rest_counter::collect(ctx, body, counter_id);

    let bound_i32 = load_i32(ctx, &bound);
    let step_i32 = match step {
        Some(s) => load_i32(ctx, s),
        None => "1".to_string(),
    };
    let counter = load_overflow_exit_counter(ctx, counter_id);
    // A loop with no overflow exit has no flag: its init and step are exact.
    let overflowed = match flag_slot {
        Some(slot) => ctx.block().load(I1, slot),
        None => "false".to_string(),
    };
    let mut lengths = Vec::new();
    for view_id in &views {
        let view = ctx
            .receiver_descriptors
            .buffer_view(view_id)
            .cloned()
            .expect("collected view");
        let len = match (&view.length_slot, &view.length_source) {
            (Some(slot), _) => {
                let len = ctx.block().load(I32, slot);
                ctx.block().zext(I32, &len, I64)
            }
            (None, Some(crate::native_value::LengthSource::Constant(n))) => n.to_string(),
            _ => unreachable!("collected views carry a length"),
        };
        lengths.push(len);
    }
    lengths.extend(rest.iter().map(|&(_, floor)| floor.to_string()));
    let blk = ctx.block();
    let mut passed = blk.xor(I1, &overflowed, "true");
    let counter_nonneg = blk.icmp_sge(I32, &counter, "0");
    passed = blk.and(I1, &passed, &counter_nonneg);
    let step_nonneg = blk.icmp_sge(I32, &step_i32, "0");
    passed = blk.and(I1, &passed, &step_nonneg);
    let bound_i64 = blk.sext(I32, &bound_i32, I64);
    // The largest counter value the guard admits into the body.
    let last = if matches!(op, CompareOp::Lt) {
        blk.sub(I64, &bound_i64, "1")
    } else {
        bound_i64
    };
    let step_i64 = blk.sext(I32, &step_i32, I64);
    let after_step = blk.add(I64, &last, &step_i64);
    let step_fits = blk.icmp_sle(I64, &after_step, &i64::from(i32::MAX).to_string());
    passed = blk.and(I1, &passed, &step_fits);
    let end = blk.add(I64, &last, "1");
    for len in &lengths {
        let in_bounds = blk.icmp_sle(I64, &end, len);
        passed = blk.and(I1, &passed, &in_bounds);
    }
    Ok(Some(CounterEntryCheck {
        passed,
        views,
        rest,
    }))
}

/// The views a body indexes by exactly `counter` (or `counter | 0`): element
/// views with a length the native access itself checks against (its length
/// slot or constant) and a binding the body never writes, so that length is
/// the same at loop entry as at every access. The entry check then tests
/// exactly what each access would have tested.
pub(in crate::stmt::loops) fn collect_counter_indexed_views(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    out: &mut Vec<u32>,
) {
    use perry_hir::{BinaryOp, Expr};
    fn is_counter(e: &Expr, counter_id: u32) -> bool {
        match e {
            Expr::LocalGet(id) => *id == counter_id,
            Expr::Binary {
                op: BinaryOp::BitOr,
                left,
                right,
                ..
            } => matches!(right.as_ref(), Expr::Integer(0)) && is_counter(left, counter_id),
            _ => false,
        }
    }
    fn visit(ctx: &FnCtx<'_>, body: &[Stmt], e: &Expr, counter_id: u32, out: &mut Vec<u32>) {
        let access = match e {
            Expr::IndexGet { object, index, .. }
            | Expr::RegionOut { object, index, .. }
            | Expr::IndexSet { object, index, .. } => Some((object.as_ref(), index.as_ref())),
            Expr::Uint8ArrayGet { array, index } | Expr::Uint8ArraySet { array, index, .. } => {
                Some((array.as_ref(), index.as_ref()))
            }
            Expr::BufferIndexGet { buffer, index } | Expr::BufferIndexSet { buffer, index, .. } => {
                Some((buffer.as_ref(), index.as_ref()))
            }
            _ => None,
        };
        if let Some((Expr::LocalGet(view_id), index)) = access {
            let usable = ctx
                .receiver_descriptors
                .buffer_view(view_id)
                .is_some_and(|view| {
                    !stmts_mutate_local(body, *view_id)
                        // Byte-indexed views qualify when an element is one
                        // byte: the byte index is the element index.
                        && (view.index_unit == crate::native_value::BufferIndexUnit::Element
                            || view.element_width_bytes == 1)
                        && (view.length_slot.is_some()
                            || matches!(
                                view.length_source,
                                Some(crate::native_value::LengthSource::Constant(_))
                            ))
                });
            if usable && is_counter(index, counter_id) && !out.contains(view_id) {
                out.push(*view_id);
            }
        }
        perry_hir::walker::walk_expr_children(e, &mut |c| visit(ctx, body, c, counter_id, out));
    }
    let mut exprs = Vec::new();
    collect_stmt_exprs(body, &mut exprs);
    for e in exprs {
        visit(ctx, body, e, counter_id, out);
    }
}

/// Every top-level expression of `stmts`, through nested blocks and loops.
pub(in crate::stmt::loops) fn collect_stmt_exprs<'a>(
    stmts: &'a [Stmt],
    out: &mut Vec<&'a perry_hir::Expr>,
) {
    for s in stmts {
        match s {
            Stmt::Let { init: Some(e), .. }
            | Stmt::Expr(e)
            | Stmt::Throw(e)
            | Stmt::Return(Some(e), _) => out.push(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                out.push(condition);
                collect_stmt_exprs(then_branch, out);
                if let Some(e) = else_branch {
                    collect_stmt_exprs(e, out);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                out.push(condition);
                collect_stmt_exprs(body, out);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    collect_stmt_exprs(std::slice::from_ref(i.as_ref()), out);
                }
                if let Some(c) = condition {
                    out.push(c);
                }
                if let Some(u) = update {
                    out.push(u);
                }
                collect_stmt_exprs(body, out);
            }
            Stmt::Labeled { body, .. } => {
                collect_stmt_exprs(std::slice::from_ref(body.as_ref()), out)
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_stmt_exprs(body, out);
                if let Some(c) = catch {
                    collect_stmt_exprs(&c.body, out);
                }
                if let Some(f) = finally {
                    collect_stmt_exprs(f, out);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                out.push(discriminant);
                for c in cases {
                    if let Some(t) = &c.test {
                        out.push(t);
                    }
                    collect_stmt_exprs(&c.body, out);
                }
            }
            _ => {}
        }
    }
}
