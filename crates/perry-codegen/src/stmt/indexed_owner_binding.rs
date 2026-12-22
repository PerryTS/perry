//! The bindings of an indexed-owner region (`indexed_owner_loop`): how it
//! reads one at entry and stores one at exit, and which of its body's
//! bindings outlive it or keep one value.
use super::*;

/// `PERRY_REGION_VAR=0` runs a `for (var ...)` of a function, and a loop
/// around one, as ordinary loops.
pub(super) fn nested_vars() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("PERRY_REGION_VAR"))
}

pub(super) fn boxed_binding(ctx: &mut FnCtx<'_>, id: u32) -> String {
    if let Some(slot) = ctx.numeric_accumulator_f64_slots.get(&id).cloned() {
        return ctx.block().load(DOUBLE, &slot);
    }
    if let Some(slot) = ctx
        .receiver_descriptors
        .rooted_box_slot(id)
        .map(str::to_owned)
    {
        return ctx.block().load(DOUBLE, &slot);
    }

    if let Some(v) = crate::expr::load_canonical_local_boxed(ctx, id) {
        return v;
    }
    let slot = ctx
        .locals
        .get(&id)
        .cloned()
        .unwrap_or_else(|| format!("@{}", ctx.module_globals[&id]));
    ctx.block().load(DOUBLE, &slot)
}

/// Store the scalar `id`'s last value `v` in its ordinary slot.
pub(super) fn write_back(ctx: &mut FnCtx<'_>, id: u32, v: &str) {
    if let Some(slot) = ctx.numeric_accumulator_f64_slots.get(&id).cloned() {
        ctx.block().store(DOUBLE, v, &slot);
        return;
    }
    let v = crate::expr::nanbox_inline::canonicalize_lane_f64(ctx.block(), v);
    if !crate::expr::store_canonical_local_from_double(ctx, id, &v, None) {
        let slot = ctx.locals[&id].clone();
        ctx.block().store(DOUBLE, &v, &slot);
        if let Some(shadow) = ctx.i32_counter_slots.get(&id).cloned() {
            let i = ctx.toint32_wrap(&v);
            ctx.block().store(I32, &i, &shadow);
        }
    }
}

/// Every binding a `let`, `const` or `var` in `body` declares.
pub(super) fn declared(body: &[Stmt]) -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    perry_hir::tdz_check::for_each_stmt_deep(body, &mut |s| {
        if let Stmt::Let { id, .. } = s {
            ids.insert(*id);
        }
    });
    ids
}

/// The bindings `body` declares once and never assigns.
pub(super) fn fixed(body: &[Stmt]) -> BTreeSet<u32> {
    let mut ids = BTreeSet::new();
    let mut written = BTreeSet::new();
    perry_hir::tdz_check::for_each_stmt_deep(body, &mut |s| {
        if let Stmt::Let { id, .. } = s {
            if !ids.insert(*id) {
                written.insert(*id);
            }
        }
    });
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| {
        if let Expr::LocalSet(id, _) | Expr::Update { id, .. } = e {
            written.insert(*id);
        }
    });
    &ids - &written
}

/// R-REGION-VAR: `head` is the declarator of the `for (var j = a; ...; j++)`
/// at `next`. HIR hoists such a `var` and lowers its declarator before the
/// loop, which runs the same steps (ECMA-262 14.7.4.2).
pub(in crate::stmt) fn is_var_head(head: &Stmt, next: &Stmt) -> bool {
    matches!((head, next), (
        Stmt::Let { id, lexical: false, init: Some(_), .. },
        Stmt::For { init: None, update: Some(Expr::Update { id: counter, .. }), .. },
    ) if id == counter)
}

/// `body` with every [`is_var_head`] back in the init of its `for`; `None`
/// when there is none.
pub(super) fn with_var_heads(body: &[Stmt]) -> Option<Vec<Stmt>> {
    let mut out: Vec<Stmt> = Vec::with_capacity(body.len());
    let mut changed = false;
    for stmt in body {
        let mut stmt = stmt.clone();
        let headed = out.last().is_some_and(|head| is_var_head(head, &stmt));
        if let Stmt::For { init, body, .. } = &mut stmt {
            if headed {
                *init = out.pop().map(Box::new);
                changed = true;
            }
            if let Some(folded) = with_var_heads(body) {
                *body = folded;
                changed = true;
            }
        }
        out.push(stmt);
    }
    changed.then_some(out)
}

/// The function has already declared `id` where the loop starts: a `var`
/// (its hoisted declaration runs at function entry), or a body binding a
/// first lowering of the same loop declared.
pub(super) fn already_bound(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.locals.contains_key(&id)
        || ctx.local_slot_reps.contains_key(&id)
        || ctx.module_globals.contains_key(&id)
        || ctx.boxed_vars.contains(&id)
}
