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

/// The double slot an enclosing scope keeps local `id` in for now, in place
/// of its own.
fn scoped_slot<'a>(ctx: &'a FnCtx<'_>, id: u32) -> Option<&'a str> {
    ctx.numeric_accumulator_f64_slots
        .get(&id)
        .map(String::as_str)
        .or_else(|| ctx.receiver_descriptors.rooted_box_slot(id))
}

/// R-REGION-CAPTURE: a binding the region only reads. A closure's capture is
/// one where the closure holds the value itself: no code runs in the region
/// that could write it.
pub(super) fn readable_binding(ctx: &FnCtx<'_>, id: u32) -> bool {
    plain_binding(ctx, id) || crate::expr::literals_vars::is_unboxed_capture(ctx, id)
}

pub(super) fn boxed_binding(ctx: &mut FnCtx<'_>, id: u32) -> String {
    if ctx.closure_captures.contains_key(&id) {
        return crate::expr::literals_vars::read_unboxed_capture(ctx, id);
    }
    if let Some(slot) = scoped_slot(ctx, id).map(str::to_owned) {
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

/// `PERRY_REGION_INT_REP=0` turns R-REGION-INT-REP off: every scalar enters
/// the region as the double of its binding. So does every one of a check build
/// (`verify_facts`), whose stores at the exit witness the double.
pub(super) fn int_rep() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("PERRY_REGION_INT_REP") && !crate::verify_facts::enabled())
}

/// R-REGION-INT-REP: local `id` lives in an integer slot (a canonical int32
/// or uint32 slot, or an i64 slot with the interval the facts give it), and
/// that slot is what [`boxed_binding`] would read.
pub(super) fn integer_slot(ctx: &FnCtx<'_>, id: u32) -> bool {
    int_rep()
        && scoped_slot(ctx, id).is_none()
        && (crate::expr::int64_local::range(ctx, id).is_some()
            || crate::expr::canonical_local_i32_slot(ctx, id).is_some())
}

/// R-REGION-INT-REP: the value of local `id` as the integer its slot holds
/// ([`integer_slot`]). The region reads it where the ordinary loop does, and
/// builds no double of it: a use that needs the Number converts there.
pub(super) fn integer_binding(ctx: &mut FnCtx<'_>, id: u32) -> Option<Number> {
    if !integer_slot(ctx, id) {
        return None;
    }
    if let Some(range) = crate::expr::int64_local::range(ctx, id) {
        let wide = crate::expr::int64_local::load(ctx, id)?;
        let low = ctx.block().trunc(I64, &wide, I32);
        return Some(Number::Wide {
            wide,
            low,
            min: range.min as f64,
            max: range.max as f64,
        });
    }
    let (slot, rep) = crate::expr::canonical_local_i32_slot(ctx, id)?;
    let bits = ctx.block().load(I32, &slot);
    Some(if rep == crate::expr::SlotRep::U32 {
        Number::U(bits)
    } else {
        Number::I(bits)
    })
}

/// `PERRY_REGION_PAIR=0`: a local with a pair (R-INT-OR-MISS) enters a region
/// as the double of its binding. So does every one of a check build.
pub(super) fn pairs() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("PERRY_REGION_PAIR") && !crate::verify_facts::enabled())
}

/// R-REGION-PAIR: local `id` as the integer of its pair. The double of the
/// binding is that integer, or no integer where the bit is set, so one test of
/// the bit stands for the test that the double is a Number and the one that it
/// is an integer. A missed local runs the ordinary loop, as before.
pub(super) fn pair_binding(ctx: &mut FnCtx<'_>, id: u32, slow: &str) -> Option<Number> {
    if !pairs() || scoped_slot(ctx, id).is_some() {
        return None;
    }
    let pair = crate::expr::int_or_miss::entering(ctx, id)?;
    if let Some(miss) = &pair.miss {
        let hit = ctx.block().xor(I1, miss, "true");
        branch_guard(ctx, &hit, slow);
    }
    let low = ctx.block().trunc(I64, &pair.v, I32);
    Some(Number::Wide {
        wide: pair.v,
        low,
        min: pair.min as f64,
        max: pair.max as f64,
    })
}

/// Whether [`integer_input`] has local `id`.
pub(super) fn integer_source(ctx: &FnCtx<'_>, id: u32) -> bool {
    let pair = pairs() && scoped_slot(ctx, id).is_none();
    integer_slot(ctx, id) || (pair && crate::expr::int_or_miss::has_pair(ctx, id))
}

/// Local `id` as an integer, from its integer slot or its pair.
pub(super) fn integer_input(ctx: &mut FnCtx<'_>, id: u32, slow: &str) -> Option<Number> {
    integer_binding(ctx, id).or_else(|| pair_binding(ctx, id, slow))
}

/// R-REGION-INT-REP: the invariant `e` (a bound or a start) as an integer,
/// where its leaves are held as integers and its sums stay exact.
pub(super) fn integer_invariant(
    ctx: &mut FnCtx<'_>,
    e: &Expr,
    values: &BTreeMap<u32, Number>,
) -> Option<Number> {
    if let Expr::Integer(n) = e {
        return i32::try_from(*n).ok().map(|n| Number::I(n.to_string()));
    }
    if let Expr::LocalGet(id) = e {
        return values
            .get(id)
            .filter(|v| v.integer_range().is_some())
            .cloned();
    }
    let Expr::Binary {
        op: op @ (BinaryOp::Add | BinaryOp::Sub),
        left,
        right,
        ..
    } = e
    else {
        return None;
    };
    let l = integer_invariant(ctx, left, values)?;
    let r = integer_invariant(ctx, right, values)?;
    let ((a, b), (c, d)) = (l.integer_range()?, r.integer_range()?);
    let range = if matches!(op, BinaryOp::Add) {
        (a + c, b + d)
    } else {
        (a - d, b - c)
    };
    Number::exact(ctx, *op, &l, &r, Some(range))
}

/// [`integer_extent`] of a value held as an integer: it is an exact integer
/// already, so only its interval is left to decide. Inside
/// `least..=INT32_MAX` by its range, nothing is tested; otherwise the i64 is
/// compared with the two ends.
pub(super) fn held_extent(ctx: &mut FnCtx<'_>, n: &Number, least: i32, slow: &str) -> String {
    let (min, max) = n.integer_range().expect("held as an integer");
    if min >= f64::from(least) && max <= f64::from(i32::MAX) {
        return n.i32(ctx);
    }
    let wide = n.wide(ctx);
    let low = ctx.block().icmp_sge(I64, &wide, &least.to_string());
    let high = ctx.block().icmp_sle(I64, &wide, &i32::MAX.to_string());
    let ok = ctx.block().and(I1, &low, &high);
    branch_guard(ctx, &ok, slow);
    ctx.block().trunc(I64, &wide, I32)
}

/// R-REGION-INT-REP: store `value`, loaded from the integer lane `lane`,
/// into the integer slot of local `id`; `false` when the pair has no direct
/// integer store.
pub(super) fn write_back_integer(ctx: &mut FnCtx<'_>, id: u32, lane: Lane, value: &Number) -> bool {
    if !integer_slot(ctx, id) {
        return false;
    }
    match (lane, value) {
        (Lane::I64 { .. }, Number::Wide { wide, .. }) => {
            crate::expr::int64_local::store_int(ctx, id, I64, wide)
        }
        (Lane::I32, Number::I(bits)) | (Lane::U32, Number::U(bits)) => {
            if lane == Lane::I32 && crate::expr::int64_local::store_int(ctx, id, I32, bits) {
                return true;
            }
            match crate::expr::canonical_local_i32_slot(ctx, id) {
                // The value is one of the slot's, whose low word it is.
                Some((slot, _)) => {
                    ctx.block().store(I32, bits, &slot);
                    true
                }
                None => false,
            }
        }
        _ => false,
    }
}

/// Store the scalar `id`'s last value `v` in its ordinary slot, and in the
/// integer pair a local may have beside it (R-INT-OR-MISS).
pub(super) fn write_back(ctx: &mut FnCtx<'_>, id: u32, v: &str) {
    crate::expr::int_or_miss::written_back(ctx, id, v);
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
        if let Stmt::Let { id, .. } = s
            && !ids.insert(*id)
        {
            written.insert(*id);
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
