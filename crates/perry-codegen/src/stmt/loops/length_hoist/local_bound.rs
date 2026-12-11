//! Whether a `for` test's local bound may be read once before the loop.

use super::*;
use crate::native_value::LengthSource;

/// Inspect a `for` loop's condition and return `Some((counter_id, bound_id,
/// op))` if the condition is the shape `counter < bound` (or `<=`) where
/// both sides are `LocalGet` ids, the counter is in `integer_locals`, and the
/// bound is an accessible, loop-invariant local that is statically safe to
/// materialize as signed i32.
///
/// Used by `lower_for` to enable the same i32 counter specialization as
/// the `i < arr.length` peephole (`classify_for_length_hoist`) on the
/// common case where the loop bound is a local variable with a proven i32
/// representation. Ambiguous `number`/`any` bounds are handled by the guarded
/// dynamic classifier or the generic JS comparison path instead.
pub(crate) fn classify_for_local_bound(
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    ctx: &crate::expr::FnCtx<'_>,
) -> Option<(u32, u32, perry_hir::CompareOp)> {
    use perry_hir::{CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let counter_id = match left {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    let bound_id = match right {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    // Counter must be provably integer-valued (initialized from integer
    // literal, only mutated by Update ++/--).
    // #11052: the i32 condition path is only valid when every update can keep
    // its shadow in sync. A captured mutable counter lives in a heap box;
    // `Update` writes that box and deliberately returns before touching
    // `i32_counter_slots`. Installing a fresh stack shadow for such a counter
    // leaves the condition reading its initial value forever. Captures and
    // module globals likewise do not own ordinary local storage that this
    // optimization may shadow.
    if !ctx.integer_locals.contains(&counter_id)
        || !local_has_readable_slot(ctx, counter_id)
        || ctx.boxed_vars.contains(&counter_id)
        || ctx.closure_captures.contains_key(&counter_id)
        || ctx.module_globals.contains_key(&counter_id)
    {
        return None;
    }
    // Bound is safe to hoist only when it is both i32-proven and loop
    // invariant. A `number`-typed local can hold 1.5/NaN/Infinity at runtime;
    // using unguarded `fptosi` for those values changes JS trip counts.
    if !local_bound_storage_accessible(ctx, bound_id)
        || !local_bound_is_loop_invariant(cond, update, body, bound_id)
        || !local_bound_can_use_static_i32(ctx, bound_id)
    {
        return None;
    }
    Some((counter_id, bound_id, op))
}

/// Like [`classify_for_local_bound`], but for the case the static classifier
/// deliberately rejects: an `i < n` / `i <= n` loop whose bound `n` is an
/// accessible (unboxed, non-module-global), loop-invariant local that is not
/// statically proven safe for unguarded `fptosi`.
///
/// The caller emits a one-time finite-integral-i32 guard at the loop head and
/// runs the `icmp slt/sle i32` fast loop only when the guard holds. Non-number,
/// NaN, infinity, fractional, and out-of-i32-range bounds fall back to the
/// generic per-iteration comparison, preserving JS semantics.
pub(crate) fn classify_for_local_bound_dynamic(
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    ctx: &crate::expr::FnCtx<'_>,
) -> Option<(u32, u32, perry_hir::CompareOp)> {
    use perry_hir::{CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let counter_id = match left {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    let bound_id = match right {
        Expr::LocalGet(id) => *id,
        _ => return None,
    };
    // An int32 counter shares its i32 slot with the loop. Any other counter is
    // still admissible when it can take a loop-PRIVATE i32 copy: the guard
    // then range-checks its runtime value as well as the bound's, so the copy
    // is exact whenever the fast loop runs, and the f64 slot stays the value
    // everywhere else.
    // Inside a nopoll fast copy (`stmt/loops/nopoll_clone.rs`) a canonical
    // i32 counter (its i32 slot is its only storage) is admitted too: the
    // guard reads that shared slot, and a bound that is not an exact int32
    // at entry keeps the generic compare.
    let canonical_in_nopoll_copy = ctx.nopoll_clone_depth > 0
        && ctx.local_slot_reps.get(&counter_id) == Some(&crate::expr::SlotRep::I32)
        && ctx.i32_counter_slots.contains_key(&counter_id);
    if !canonical_in_nopoll_copy
        && !ctx.integer_locals.contains(&counter_id)
        && !dynamic_bound_private_counter_is_safe(ctx, counter_id, update, body)
    {
        return None;
    }
    if !local_bound_storage_accessible(ctx, bound_id)
        || !local_bound_is_loop_invariant(cond, update, body, bound_id)
    {
        return None;
    }
    Some((counter_id, bound_id, op))
}

fn local_bound_storage_accessible(ctx: &crate::expr::FnCtx<'_>, bound_id: u32) -> bool {
    // Repsel Phase 1: a canonical-i32 bound has no `ctx.locals` entry; its
    // i32 slot is directly readable storage (better, even — no conversion).
    local_has_readable_slot(ctx, bound_id)
        && !ctx.boxed_vars.contains(&bound_id)
        && !ctx.module_globals.contains_key(&bound_id)
}

/// Does `local_id` own function-local storage a loop matcher can read back
/// directly (as opposed to a closure capture or a stale HIR id)?
///
/// Both registries have to be consulted. Representation-selection Phase 1
/// (`expr/slot_rep.rs`) made the canonical i32 slot the **only** storage for a
/// proven-integer local: such a local is registered in `ctx.local_slot_reps`
/// (with its alloca in `ctx.i32_counter_slots`) and has **no** `ctx.locals`
/// entry at all. A bare `ctx.locals.contains_key(..)` test therefore stopped
/// admitting exactly the locals the loop matchers are written for — integer
/// counters and integer bounds — the moment Phase 1 landed.
///
/// That is how #7287 happened: the #5093 class-field versioned loop gated on
/// `ctx.locals` for both its counter and its bound, so after Phase 1 it matched
/// nothing, and `09_method_calls` paid the per-access guard diamond on every
/// iteration with no hoisted form to fall into. It was unreachable in the other
/// configuration too — under the pre-Phase-1 parallel-shadow model a `++`
/// counter never earned an i32 shadow, which the lowering separately requires.
/// `class_field_versioned_loop_fires_for_module_scope_counter` is the assertion
/// that the lowering is live; keep it that way (CLAUDE.md, "a gate must assert
/// its subject was live").
pub(in crate::stmt) fn local_has_readable_slot(
    ctx: &crate::expr::FnCtx<'_>,
    local_id: u32,
) -> bool {
    ctx.locals.contains_key(&local_id) || ctx.local_slot_reps.contains_key(&local_id)
}

pub(in crate::stmt) fn local_bound_is_loop_invariant(
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    bound_id: u32,
) -> bool {
    !expr_mutates_local(cond, bound_id)
        && update.is_none_or(|expr| !expr_mutates_local(expr, bound_id))
        && !stmts_mutate_local(body, bound_id)
}

fn local_bound_can_use_static_i32(ctx: &crate::expr::FnCtx<'_>, bound_id: u32) -> bool {
    if ctx.integer_locals.contains(&bound_id)
        && crate::expr::int_range_expr(ctx, &perry_hir::Expr::LocalGet(bound_id))
            .is_some_and(|range| range.min >= i32::MIN as i64 && range.max <= i32::MAX as i64)
    {
        return true;
    }
    min_length_bound_can_use_static_i32(ctx, bound_id)
}

fn min_length_bound_can_use_static_i32(ctx: &crate::expr::FnCtx<'_>, bound_id: u32) -> bool {
    let Some(buffer_ids) = ctx.min_length_bounds.get(&bound_id) else {
        return false;
    };
    !buffer_ids.is_empty()
        && buffer_ids.iter().all(|buffer_id| {
            ctx.receiver_descriptors
                .buffer_view(buffer_id)
                .and_then(|view| view.length_source.as_ref())
                .is_some_and(|source| length_source_can_use_static_i32(ctx, source))
        })
}

fn length_source_can_use_static_i32(ctx: &crate::expr::FnCtx<'_>, source: &LengthSource) -> bool {
    match source {
        LengthSource::Constant(n) => (0..=i64::from(i32::MAX)).contains(n),
        LengthSource::Local { id, addend } => {
            let Some(range) = crate::expr::int_range_expr(ctx, &perry_hir::Expr::LocalGet(*id))
            else {
                return false;
            };
            range
                .min
                .checked_add(*addend)
                .zip(range.max.checked_add(*addend))
                .is_some_and(|(min, max)| min >= 0 && max <= i64::from(i32::MAX))
        }
        LengthSource::Unknown => false,
    }
}
