//! Which statements and expressions a packed numeric loop clone admits.

use super::*;

/// With `PERRY_PACKED_LOOP_ABRUPT=0`, any abrupt statement keeps the loop on the generic
/// path.
fn packed_loop_abrupt_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_PACKED_LOOP_ABRUPT").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

pub(super) fn stmt_is_packed_f64_loop_safe(
    ctx: &FnCtx<'_>,
    stmt: &Stmt,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    if perry_hir::walker::stmt_writes_local_itself(stmt, arr_id)
        || perry_hir::walker::stmt_writes_local_itself(stmt, counter_id)
    {
        return false;
    }
    match stmt {
        Stmt::Expr(expr) => expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id),
        Stmt::Let { init, .. } => init
            .as_ref()
            .is_none_or(|expr| expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id)),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_is_packed_f64_loop_safe(ctx, condition, arr_id, counter_id)
                && then_branch
                    .iter()
                    .all(|stmt| stmt_is_packed_f64_loop_safe(ctx, stmt, arr_id, counter_id))
                && else_branch.as_ref().is_none_or(|branch| {
                    branch
                        .iter()
                        .all(|stmt| stmt_is_packed_f64_loop_safe(ctx, stmt, arr_id, counter_id))
                })
        }
        Stmt::Labeled { body, .. } => {
            stmt_is_packed_f64_loop_safe(ctx, body.as_ref(), arr_id, counter_id)
        }
        // Boxes are heap cells: allocating one may collect, releasing one
        // clears it. Neither appears in a packed body today.
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => false,
        // Leaving *this* loop early neither calls out nor touches the array, so
        // the relaxation the caller documents still holds: the entry guard has
        // already revalidated the receiver, and an iteration that exits simply
        // performs fewer reads than the guard admitted. `stmt_array_length_effect`
        // and `stmt_preserves_array_length` already answer `Preserves`/`true`
        // for these two.
        //
        // Unlabeled only. A nested loop is rejected below, so a bare `break` or
        // `continue` here can only target the loop being analysed, and the fast
        // clone's exit edge is the right destination. A LABELED break targets an
        // enclosing loop and must unwind past this one, which the clone does not
        // do: admitting it made
        //   outer: for (r…) { for (i…) { s += a[i]; if (a[i] === 10 && r === 2) break outer; } }
        // return 4032 instead of 4087, silently dropping the partial iteration.
        Stmt::Break | Stmt::Continue => packed_loop_abrupt_enabled(),
        // Same argument, once the returned expression itself is safe — it is
        // evaluated in the loop body like any other operand.
        Stmt::Return(value, _) => {
            packed_loop_abrupt_enabled()
                && value
                    .as_ref()
                    .is_none_or(|expr| expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id))
        }
        // `throw` stays out. Admitting it (#9185) was a silent wrong answer:
        // `break`/`continue`/`return` leave the clone through normal CFG edges
        // that flush the loop-carried locals back to their frame slots, but an
        // unwind edge does not, so anything reading such a local AFTER the
        // throw saw its stale pre-loop value:
        //
        //     let s = 0;
        //     try { for (let i = 0; i < arr.length; i++) {
        //             if (arr[i] === 40) throw PRE; s += arr[i]; } }
        //     catch (e) { return s; }   // gave 0, node gives 780
        //
        // #9185's tests missed it because none of them read a loop-carried
        // local after unwinding — they read the thrown value (which IS the
        // clone's live value, and was correct) or an untouched variable. A
        // closure-captured accumulator was also correct, being boxed rather
        // than register-promoted, which is what kept the bug this narrow.
        //
        // Admitted again now that `flush_packed_accumulator_locals` emits the
        // writeback AT the throw site (#9210). The operand is checked the same
        // way `Stmt::Return` checks its value; #9185 admitted any throw at all
        // and leaned on `stmt_array_length_effect` to reject the constructing
        // ones, which is a weaker guarantee than stating the requirement here.
        // The thrown operand is deliberately NOT required to be
        // `expr_is_packed_f64_loop_safe`. That predicate asks "can the clone
        // keep running after this", and after a throw it cannot: control
        // leaves the loop for a landing pad and never returns, so no later
        // iteration can observe a value the operand disturbed.
        //
        // What the operand still must not do is change `arr.length` before the
        // hoisted bound is used, and that IS checked — `stmt_preserves_array_length`
        // walks `Stmt::Throw(e)` into `e`, so `throw arr.pop()` is rejected
        // there. Keeping the two questions in their own predicates is what lets
        // a constructed operand (`new Error(…)`, `"bad " + i`) stay on the fast
        // path; requiring loop-safety here costs 8.4x for no correctness gain.
        //
        // The accumulator writeback this needs is emitted at the throw site by
        // `flush_packed_accumulator_locals`; without it this admission is the
        // #9185 wrong answer.
        Stmt::Throw(value) => {
            packed_loop_abrupt_enabled()
                && throw_operand_cannot_unwind(ctx, value, arr_id, counter_id)
        }
        Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::While { .. }
        | Stmt::DoWhile { .. }
        | Stmt::For { .. }
        | Stmt::Try { .. }
        | Stmt::Switch { .. } => false,
    }
}

/// Can evaluating `expr` as a thrown operand UNWIND before the throw itself?
///
/// This is the guard on `flush_packed_accumulator_locals`. That flush is
/// emitted at the throw site, after the operand is lowered — so an operand that
/// unwinds on its own leaves the loop-carried accumulators stale, reproducing
/// #9185 one level deeper. `expr_is_packed_f64_loop_safe` is NOT sufficient
/// here: it accepts a bare `Expr::Binary` over locals, and `+` on an object
/// dispatches to a user `valueOf`/`toString` that can throw.
///
/// Throwing a value coerces nothing, so a bare local is fine. Anything that
/// COERCES — arithmetic, concatenation, an Error message being stringified —
/// must be provably free of user dispatch.
fn throw_operand_cannot_unwind(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::Expr;
    match expr {
        // Thrown as-is: no conversion, so no user code, whatever it holds.
        Expr::LocalGet(_)
        | Expr::String(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        Expr::ErrorNew(message, _) => message
            .as_ref()
            .is_none_or(|m| expr_is_coercion_free_primitive(ctx, m, arr_id, counter_id)),
        Expr::TypeErrorNew(message, _)
        | Expr::RangeErrorNew(message, _)
        | Expr::ReferenceErrorNew(message, _)
        | Expr::SyntaxErrorNew(message, _) => {
            expr_is_coercion_free_primitive(ctx, message, arr_id, counter_id)
        }
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            expr_is_coercion_free_primitive(ctx, left, arr_id, counter_id)
                && expr_is_coercion_free_primitive(ctx, right, arr_id, counter_id)
        }
        Expr::Unary { operand, .. } => {
            expr_is_coercion_free_primitive(ctx, operand, arr_id, counter_id)
        }
        _ => false,
    }
}

/// Can `expr` be stringified WITHOUT running user code?
///
/// Deliberately syntactic and much narrower than `expr_is_packed_f64_loop_safe`:
/// that predicate accepts a bare `Expr::LocalGet`, which is right for a value
/// that is merely thrown (throwing coerces nothing) but wrong for one that is
/// about to be stringified by an Error constructor, since the local may hold an
/// object with a user `toString`.
///
/// Admitted: literals, the loop counter, a read of the packed array being
/// iterated (both are numbers by the loop's own guards), and arithmetic or
/// concatenation over those. Anything else — including any other local — is
/// rejected, because proving it is not an object is not this predicate's job.
fn expr_is_coercion_free_primitive(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::String(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        // The counter is the loop's own i32 induction variable.
        Expr::LocalGet(id) => *id == counter_id,
        // An element of the packed f64 array is a genuine double: the versioned
        // loop only entered the fast clone after proving that layout.
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            matches!(object.as_ref(), Expr::LocalGet(id) if *id == arr_id)
                && expr_is_coercion_free_primitive(ctx, index, arr_id, counter_id)
        }
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            expr_is_coercion_free_primitive(ctx, left, arr_id, counter_id)
                && expr_is_coercion_free_primitive(ctx, right, arr_id, counter_id)
        }
        Expr::Unary { operand, .. } | Expr::NumberCoerce(operand) => {
            expr_is_coercion_free_primitive(ctx, operand, arr_id, counter_id)
        }
        _ => false,
    }
}

fn expr_is_packed_f64_loop_safe(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            is_packed_f64_loop_foreign_read_index(ctx, object, index, arr_id, counter_id)
        }
        // A numeric-store fallback can downgrade/invalidate raw-f64 layout.
        // Without a loop restart, later packed-loop loads would keep using the
        // loop-entry raw-f64 proof, so store-bearing loops stay on guarded paths.
        Expr::IndexSet { .. } | Expr::PutValueSet { .. } => false,
        Expr::LocalSet(id, value) => {
            *id != arr_id
                && *id != counter_id
                && expr_is_packed_f64_loop_safe(ctx, value, arr_id, counter_id)
        }
        Expr::Update { id, .. } => *id != arr_id && *id != counter_id,
        Expr::PropertyGet {
            object, property, ..
        } => {
            if matches!(object.as_ref(), Expr::LocalGet(id) if *id == arr_id) {
                property == "length"
            } else {
                false
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            expr_is_packed_f64_loop_safe(ctx, left, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, right, arr_id, counter_id)
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::NumberCoerce(operand)
        | Expr::BooleanCoerce(operand) => {
            expr_is_packed_f64_loop_safe(ctx, operand, arr_id, counter_id)
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            expr_is_packed_f64_loop_safe(ctx, condition, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, then_expr, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, else_expr, arr_id, counter_id)
        }
        Expr::MathImul(left, right) | Expr::MathPow(left, right) => {
            expr_is_packed_f64_loop_safe(ctx, left, arr_id, counter_id)
                && expr_is_packed_f64_loop_safe(ctx, right, arr_id, counter_id)
        }
        Expr::MathMin(values) | Expr::MathMax(values) => values
            .iter()
            .all(|expr| expr_is_packed_f64_loop_safe(ctx, expr, arr_id, counter_id)),
        Expr::MathAbs(value)
        | Expr::MathSqrt(value)
        | Expr::MathFloor(value)
        | Expr::MathCeil(value)
        | Expr::MathRound(value)
        | Expr::MathTrunc(value)
        | Expr::MathSign(value)
        | Expr::MathF16round(value) => expr_is_packed_f64_loop_safe(ctx, value, arr_id, counter_id),
        Expr::LocalGet(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        Expr::Call { .. }
        | Expr::RegionCall { .. }
        | Expr::NativeMethodCall { .. }
        | Expr::CallSpread { .. } => false,
        Expr::Closure { .. }
        | Expr::PropertySet { .. }
        | Expr::PropertyUpdate { .. }
        | Expr::IndexUpdate { .. }
        | Expr::ArrayPush { .. }
        | Expr::ArrayPushSpread { .. }
        | Expr::ArrayPop(_)
        | Expr::ArrayShift(_)
        | Expr::ArrayUnshift { .. }
        | Expr::ArraySplice { .. } => false,
        _ => false,
    }
}

/// `arr[i]` inside a READ-ONLY matched body where `i` is an i32 counter of an
/// ENCLOSING loop rather than this loop's own.
///
/// The clone's raw slot load is licensed by the counter being the loop's own
/// induction variable, which its bound proves in range. A foreign index has no
/// such proof, so the read site pays one inline `icmp ult idx, len` and takes
/// the fact's existing side exit when it fails — the same mid-body exit the
/// hole arm already uses.
///
/// Read-only bodies only, and that is what calling this from
/// `expr_is_packed_f64_loop_safe` (never from the store matchers) buys: a side
/// exit re-executes the iteration in the slow clone, which is harmless for
/// reads and would double-apply a store. `sum = sum + arr[i] + arr[j]` in
/// `benchmarks/suite/10_nested_loops.ts` is exactly this shape, and paid two
/// typed-feedback guard calls plus two boxed fallbacks per iteration for it.
pub(in crate::stmt) fn is_packed_f64_loop_foreign_read_index(
    ctx: &FnCtx<'_>,
    object: &perry_hir::Expr,
    index: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    if is_packed_f64_loop_index(object, index, arr_id, counter_id) {
        return true;
    }
    let perry_hir::Expr::LocalGet(object_id) = object else {
        return false;
    };
    if *object_id != arr_id {
        return false;
    }
    // #9259: parse `j` and `j ± c` with the SAME parser the read lowering uses
    // (`packed_f64_loop_offset_read`). If the two disagree, the matcher admits
    // a shape the lowering declines, that read emits a helper call, and the
    // clone's call-free scan then discards the whole clone — which is exactly
    // the 9x this issue is about, arriving by a different route.
    let Some((index_id, offset)) = crate::expr::packed_f64_loop_index_parts(index) else {
        return false;
    };
    // The lowering loads the index from this slot; without it there is no i32
    // to bounds-check.
    if index_id == arr_id || !ctx.i32_counter_slots.contains_key(&index_id) {
        return false;
    }
    if index_id == counter_id {
        // The loop's OWN counter at a constant offset (`a[k - 1]`, the EMA
        // shape). The bound proves `k` in range, not `k ± c`, so this takes
        // the identical treatment a foreign counter gets below: one inline
        // `icmp ult` against the live length and the fact's existing side
        // exit. Offset 0 was already accepted above.
        return offset != 0;
    }
    ctx.integer_locals.contains(&index_id)
        && !ctx.boxed_vars.contains(&index_id)
        && !ctx.closure_captures.contains_key(&index_id)
}

pub(super) fn is_packed_f64_loop_index(
    object: &perry_hir::Expr,
    index: &perry_hir::Expr,
    arr_id: u32,
    counter_id: u32,
) -> bool {
    matches!(
        (object, index),
        (perry_hir::Expr::LocalGet(object_id), perry_hir::Expr::LocalGet(index_id))
            if *object_id == arr_id && *index_id == counter_id
    )
}

/// Whether every read of `arr_id` that can leave the copy mid-iteration runs
/// before any write to a local that outlives the iteration.
///
/// A read other than `arr[counter]` (`a[k - 1]`, `a[outer]`) tests its index
/// and, out of range, takes the fact's side exit, which re-runs the WHOLE
/// iteration in the ordinary loop. A write to a carried local that already ran
/// in that iteration (`c = c + 1; s = s + a[k - 1]`) would then run twice. A
/// binding the re-run gives the same value again is not carried
/// (`nopoll_clone::per_iteration_bindings`); the `Let` of any other binding
/// (a `var` that reads itself or sits in a branch) is a write after its
/// initializer.
/// Evaluation order is followed through expressions and statements; a write
/// in either branch of an `if` or `?:` counts as having run after it.
pub(super) fn exit_reads_precede_carried_writes(
    condition: Option<&perry_hir::Expr>,
    body: &[Stmt],
    arr_id: u32,
    counter_id: u32,
) -> bool {
    use perry_hir::Expr;
    struct Walk {
        arr_id: u32,
        counter_id: u32,
        declared: std::collections::HashSet<u32>,
        written: bool,
        ok: bool,
    }
    fn expr(w: &mut Walk, e: &Expr) {
        match e {
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                expr(w, object);
                expr(w, index);
                let exits = matches!(object.as_ref(), Expr::LocalGet(id) if *id == w.arr_id)
                    && !matches!(index.as_ref(), Expr::LocalGet(id) if *id == w.counter_id);
                if exits && w.written {
                    w.ok = false;
                }
            }
            Expr::LocalSet(id, value) => {
                expr(w, value);
                if !w.declared.contains(id) {
                    w.written = true;
                }
            }
            Expr::Update { id, .. } => {
                if !w.declared.contains(id) {
                    w.written = true;
                }
            }
            other => perry_hir::walker::walk_expr_children(other, &mut |child| expr(w, child)),
        }
    }
    fn stmts(w: &mut Walk, body: &[Stmt]) {
        for stmt in body {
            match stmt {
                Stmt::Expr(e) | Stmt::Throw(e) => expr(w, e),
                Stmt::Let { id, init, .. } => {
                    if let Some(e) = init {
                        expr(w, e);
                    }
                    if !w.declared.contains(id) {
                        w.written = true;
                    }
                }
                Stmt::Return(value, _) => {
                    if let Some(e) = value {
                        expr(w, e);
                    }
                }
                Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    expr(w, condition);
                    stmts(w, then_branch);
                    if let Some(branch) = else_branch {
                        stmts(w, branch);
                    }
                }
                Stmt::Labeled { body, .. } => stmts(w, std::slice::from_ref(body.as_ref())),
                // Any other statement is outside the tier's body walk.
                _ => {}
            }
        }
    }
    let mut w = Walk {
        arr_id,
        counter_id,
        declared: super::super::nopoll_clone::per_iteration_bindings(condition, body),
        written: false,
        ok: true,
    };
    stmts(&mut w, body);
    w.ok
}
