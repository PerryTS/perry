//! A counted loop's guarded i32 bound and the range its counter enters with.

use super::*;
use crate::types::{DOUBLE, I1, I32, I64};

/// Runtime-guarded i32 specialization for `i < n` loops whose bound `n` is a
/// directly accessible local but not statically proven to be an invariant i32.
/// The guard flag and `fptosi(n)` value are hoisted to stack slots once before
/// the loop; the cond block branches on the flag to choose the `icmp slt i32`
/// fast loop or the generic per-iteration comparison. The `fptosi` is emitted
/// only on a guard-passing block so NaN, infinities, fractional values, and
/// out-of-i32-range values keep JS comparison semantics.
pub(in crate::stmt) struct DynamicI32Bound {
    pub(in crate::stmt) op: perry_hir::CompareOp,
    /// `i1` slot: true when the guard proved, at loop entry, that the whole
    /// `icmp` loop stays inside i32 — see [`emit_guarded_i32_bound`].
    pub(in crate::stmt) flag_slot: String,
    /// `i32` slot holding `fptosi(n)` (valid only when `flag_slot` is true).
    pub(in crate::stmt) bound_i32_slot: String,
    /// `i32` slot the fast cond block compares against `bound_i32_slot`.
    pub(in crate::stmt) counter_i32_slot: String,
    /// True when `counter_i32_slot` is loop-private: allocated here and
    /// initially outside `ctx.i32_counter_slots`. Ordinary dynamic-bound loops
    /// keep it private (#6072). A range-guarded canonical clone can publish it
    /// only inside its admitted branch and resynchronize on normal exits.
    pub(in crate::stmt) counter_is_private: bool,
}

/// The loop and its bound.
#[derive(Clone, Copy)]
pub(crate) struct CountedLoop<'a> {
    pub(crate) counter_id: u32,
    pub(crate) bound_id: u32,
    pub(crate) op: perry_hir::CompareOp,
    pub(crate) update: Option<&'a perry_hir::Expr>,
    pub(crate) body: &'a [perry_hir::Stmt],
}

/// Emit the one-time loop-entry guard behind the dynamic-bound `icmp` fast
/// loop, and pick the i32 counter it compares.
///
/// The counter comes from one of two places:
///
/// * It already owns a **shared** i32 shadow (`ctx.i32_counter_slots`, put
///   there at its `Let` site because it is index-used / strictly-i32-bounded).
///   Every read of the local in this loop already comes from that shadow, so
///   reusing it for the `icmp` introduces no new representation and no new
///   hazard.
/// * It has no shadow (#6072). It gets a **loop-private** i32 counter that never enters
///   the shared map: only the fast cond block reads it, the update block bumps it, and
///   the body / slow cond keep reading the f64 slot, which `Update` maintains with exact
///   JS semantics. A shadow in the shared map would wrap at a runtime bound above
///   `INT32_MAX`, and every `LocalGet` prefers the shadow over the f64 slot (issue #48).
///
/// The guard proves, once, that the fast loop cannot leave i32 range:
///
/// * `n` is a number, integral, and `>= INT32_MIN`;
/// * `n <= INT32_MAX` for `i < n` — the counter is only bumped after a taken
///   `i < n`, so it tops out at `n`;
/// * `n <= INT32_MAX - 1` for `i <= n` — there the counter tops out at `n + 1`;
/// * (private counter only) the counter's entry value is itself an integral
///   number in i32 range, so the initial `fptosi` is well-defined and the
///   counter starts no higher than `INT32_MAX`.
///
/// Anything else (NaN, infinities, fractional or out-of-i32-range bounds,
/// non-numbers, a counter seeded past 2^31) leaves the flag false and runs the
/// generic per-iteration comparison with full JS semantics.
// `Some(extra)` is supplied only after the Number tier proves a stable strict
// bound and an increment-only body with that finite budget. It permits scoped
// canonical storage, requires nonnegative entry, and preserves -0 on a miss.
pub(in crate::stmt) fn emit_guarded_i32_bound(
    ctx: &mut FnCtx<'_>,
    CountedLoop {
        counter_id,
        bound_id,
        op,
        update,
        body,
    }: CountedLoop<'_>,
    label_prefix: &str,
    extra_body_increments: Option<u32>,
) -> Option<DynamicI32Bound> {
    emit_guarded_i32_bound_with_start(
        ctx,
        CountedLoop {
            counter_id,
            bound_id,
            op,
            update,
            body,
        },
        label_prefix,
        extra_body_increments,
        None,
    )
}

/// The int32 literal a `for` loop's own init leaves in `counter`: `let i = 0`,
/// `i = 0`, or a comma sequence whose last write to the counter is `i = 0`.
/// `None` when the init leaves anything else (or nothing) there.
pub(in crate::stmt) fn for_init_literal_counter(
    init: Option<&Stmt>,
    counter_id: u32,
) -> Option<i32> {
    use perry_hir::Expr;
    let literal = |e: &Expr| match e {
        Expr::Integer(n) => i32::try_from(*n).ok(),
        _ => None,
    };
    match init? {
        Stmt::Let {
            id,
            init: Some(start),
            ..
        } if *id == counter_id => literal(start),
        Stmt::Expr(Expr::LocalSet(id, value)) if *id == counter_id => literal(value),
        Stmt::Expr(Expr::Sequence(items)) => {
            let last = items
                .iter()
                .rposition(|e| matches!(e, Expr::LocalSet(id, _) if *id == counter_id))?;
            if items[last + 1..]
                .iter()
                .any(|e| expr_mutates_local(e, counter_id))
            {
                return None;
            }
            match &items[last] {
                Expr::LocalSet(_, value) => literal(value),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether the loop of `init` is being lowered as the generic copy of a split
/// loop (`nopoll_clone`). A cut enters that copy mid-loop, so its counter
/// starts at the value in its slot, not at what `init` stored.
pub(in crate::stmt) fn resumes_mid_loop(ctx: &FnCtx<'_>, init: Option<&Stmt>) -> bool {
    init.is_some_and(|s| ctx.nopoll_resumed_init == Some(std::ptr::from_ref(s) as usize))
}

/// The int32 a private counter may be seeded with at loop entry:
/// [`for_init_literal_counter`], unless the copy [`resumes_mid_loop`].
pub(in crate::stmt) fn entry_literal_counter(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    counter_id: u32,
) -> Option<i32> {
    if resumes_mid_loop(ctx, init) {
        return None;
    }
    for_init_literal_counter(init, counter_id)
}

/// [`emit_guarded_i32_bound`], told the counter's value at loop entry when the
/// loop's own init sets it to an int32 literal (`for_init_literal_counter`):
/// a private counter is then seeded with that literal instead of re-checking
/// its f64 slot at run time. Without one, the private counter is seeded from
/// the f64 slot under a bit-exact int32 test (range, integral, not -0).
pub(in crate::stmt) fn emit_guarded_i32_bound_with_start(
    ctx: &mut FnCtx<'_>,
    CountedLoop {
        counter_id,
        bound_id,
        op,
        update,
        body,
    }: CountedLoop<'_>,
    label_prefix: &str,
    extra_body_increments: Option<u32>,
    known_start: Option<i32>,
) -> Option<DynamicI32Bound> {
    let bound_slot = ctx.locals.get(&bound_id).cloned()?;
    // Repsel Phase 1: a canonical-i32 counter has no double slot — only the
    // loop-PRIVATE branch below needs one (it seeds from the f64 slot). The
    // shared-slot branch never touches the counter's double storage, so a
    // canonical counter (whose shared slot always exists) passes through.
    let shared_counter_i32 = ctx.i32_counter_slots.get(&counter_id).cloned();
    let counter_slot = match ctx.locals.get(&counter_id).cloned() {
        Some(slot) => slot,
        None if shared_counter_i32.is_some() && ctx.local_slot_reps.contains_key(&counter_id) => {
            // Unused: the shared branch returns before any counter load. The
            // sentinel register name makes any future misuse fail the LLVM
            // parser loudly instead of silently emitting an empty operand.
            "%repsel_canonical_counter_has_no_f64_slot".to_string()
        }
        None => return None,
    };
    let counter_is_private = shared_counter_i32.is_none();
    if counter_is_private
        && extra_body_increments.is_none()
        && !dynamic_bound_private_counter_is_safe(ctx, counter_id, update, body)
    {
        return None;
    }
    let counter_i32_slot = match shared_counter_i32 {
        Some(slot) => slot,
        None => ctx.func.alloca_entry(I32),
    };

    // `i <= n` bumps the counter one past the bound on the last iteration, so
    // the largest bound it can carry without overflowing is `INT32_MAX - 1`.
    let margin = extra_body_increments.unwrap_or(0) as i64
        + i64::from(matches!(op, perry_hir::CompareOp::Le));
    let max_bound = format!("{}.0", i32::MAX as i64 - margin);

    let flag_slot = ctx.func.alloca_entry(I1);
    let bound_i32_slot = ctx.func.alloca_entry(I32);
    ctx.block().store(I1, "false", &flag_slot);
    ctx.block().store(I32, "0", &bound_i32_slot);
    if counter_is_private {
        ctx.block().store(I32, "0", &counter_i32_slot);
    }

    let n_dbl = ctx.block().load(DOUBLE, &bound_slot);
    let is_number = emit_js_value_is_number(ctx, &n_dbl);

    let number_idx = ctx.new_block(&format!("{label_prefix}.bound_i32.number"));
    let convert_idx = ctx.new_block(&format!("{label_prefix}.bound_i32.convert"));
    let merge_idx = ctx.new_block(&format!("{label_prefix}.bound_i32.merge"));
    let number_label = ctx.block_label(number_idx);
    let convert_label = ctx.block_label(convert_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_number, &number_label, &merge_label);

    ctx.current_block = number_idx;
    let ge_min = ctx.block().fcmp("oge", &n_dbl, "-2147483648.0");
    let le_max = ctx.block().fcmp("ole", &n_dbl, &max_bound);
    let in_i32_range = ctx.block().and(I1, &ge_min, &le_max);
    ctx.block()
        .cond_br(&in_i32_range, &convert_label, &merge_label);

    ctx.current_block = convert_idx;
    let bound_i32 = ctx.block().fptosi(DOUBLE, &n_dbl, I32);
    let roundtrip = ctx.block().sitofp(I32, &bound_i32, DOUBLE);
    let is_integral = ctx.block().fcmp("oeq", &roundtrip, &n_dbl);
    ctx.block().store(I32, &bound_i32, &bound_i32_slot);
    if !counter_is_private {
        // The shared shadow was already seeded (and range-checked) at the
        // counter's `Let` site; only the bound needs proving here.
        ctx.block().store(I1, &is_integral, &flag_slot);
        ctx.block().br(&merge_label);
        ctx.current_block = merge_idx;
        return Some(DynamicI32Bound {
            op,
            flag_slot,
            bound_i32_slot,
            counter_i32_slot,
            counter_is_private,
        });
    }

    // A literal start needs no check: the init just stored it.
    if let Some(start) = known_start.filter(|s| extra_body_increments.is_none() || *s >= 0) {
        ctx.block()
            .store(I32, &start.to_string(), &counter_i32_slot);
        ctx.block().store(I1, &is_integral, &flag_slot);
        ctx.block().br(&merge_label);
        ctx.current_block = merge_idx;
        return Some(DynamicI32Bound {
            op,
            flag_slot,
            bound_i32_slot,
            counter_i32_slot,
            counter_is_private,
        });
    }
    // Private counter: seed it from the f64 slot, but only on a block the
    // range check dominates — `fptosi` of an out-of-range double is poison.
    // A non-number counter (every NaN-boxed tag is a NaN double) fails the
    // ordered compares below and takes the generic path.
    let counter_idx = ctx.new_block(&format!("{label_prefix}.counter_i32.range"));
    let counter_conv_idx = ctx.new_block(&format!("{label_prefix}.counter_i32.convert"));
    let counter_label = ctx.block_label(counter_idx);
    let counter_conv_label = ctx.block_label(counter_conv_idx);
    ctx.block()
        .cond_br(&is_integral, &counter_label, &merge_label);

    ctx.current_block = counter_idx;
    let c_dbl = ctx.block().load(DOUBLE, &counter_slot);
    let c_min = if extra_body_increments.is_some() {
        "0.0"
    } else {
        "-2147483648.0"
    };
    let c_ge_min = ctx.block().fcmp("oge", &c_dbl, c_min);
    let c_le_max = ctx.block().fcmp("ole", &c_dbl, "2147483647.0");
    let c_in_range = ctx.block().and(I1, &c_ge_min, &c_le_max);
    ctx.block()
        .cond_br(&c_in_range, &counter_conv_label, &merge_label);

    ctx.current_block = counter_conv_idx;
    let c_i32 = ctx.block().fptosi(DOUBLE, &c_dbl, I32);
    let c_roundtrip = ctx.block().sitofp(I32, &c_i32, DOUBLE);
    // Bit-exact, so -0 misses too: the i32 copy (`i32_counter`) makes this
    // slot the counter's only storage, and an i32 cannot hold -0 (an empty
    // loop would publish +0). A -0 start only costs the generic compare.
    let c_is_integral = ctx.block().fcmp("oeq", &c_roundtrip, &c_dbl);
    let bits = ctx.block().bitcast_double_to_i64(&c_dbl);
    let not_negative_zero = ctx.block().icmp_ne(I64, &bits, "9223372036854775808");
    let c_is_integral = ctx.block().and(I1, &c_is_integral, &not_negative_zero);
    ctx.block().store(I32, &c_i32, &counter_i32_slot);
    ctx.block().store(I1, &c_is_integral, &flag_slot);
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    Some(DynamicI32Bound {
        op,
        flag_slot,
        bound_i32_slot,
        counter_i32_slot,
        counter_is_private,
    })
}

/// Static preconditions for handing a dynamic-bound loop a *loop-private* i32
/// counter (#6072).
///
/// The private shadow is maintained by this loop alone — the update block bumps
/// it by hand, because the counter is not in `ctx.i32_counter_slots` and so the
/// generic `Update` / `LocalSet` lowerings never see it. That is only correct
/// when the loop's own `i++` is the *only* thing that ever advances the
/// counter, and when the counter lives in a plain f64 alloca (a boxed/captured
/// or module-global counter is read through a box/root helper, which a stack
/// shadow could not track).
pub(super) fn dynamic_bound_private_counter_is_safe(
    ctx: &crate::expr::FnCtx<'_>,
    counter_id: u32,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> bool {
    use perry_hir::{Expr, UpdateOp};
    if !ctx.locals.contains_key(&counter_id)
        || ctx.boxed_vars.contains(&counter_id)
        || ctx.module_globals.contains_key(&counter_id)
    {
        return false;
    }
    let advanced_by_increment = matches!(
        update,
        Some(Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        }) if *id == counter_id
    );
    advanced_by_increment && !stmts_mutate_local(body, counter_id)
}

pub(crate) fn emit_js_value_is_number(ctx: &mut FnCtx<'_>, value: &str) -> String {
    let n_bits = ctx.block().bitcast_double_to_i64(value);
    // Every boxed tag occupies the positive suffix [0x7FF9_0000_0000_0000,
    // 0x7FFF_FFFF_FFFF_FFFF].
    //
    // The test ignores the sign bit, so it also rejects the MIRROR of the tag
    // band (negative NaNs whose magnitude lies in it). A value that passes
    // flows into raw-double arithmetic and may become a Number local, which
    // owns no root slot (step5 DESIGN §3.4): `fneg`/`fabs`/`copysign` flip only
    // the sign, and an IEEE operation on a NaN keeps its payload, so an
    // admitted negative `0xFFFD_...` NaN would reach a local as the pointer
    // tag `0x7FFD_...`. The admitted set, {x : |x| below the band}, is closed
    // under those operations, and it contains both default NaNs
    // (`0x7FF8_0000_0000_0000`, x86's `0xFFF8_0000_0000_0000`).
    crate::codegen::emit_plain_number_bits_test(ctx.block(), &n_bits)
}

pub(in crate::stmt) fn loop_counter_bounds_are_safe(
    ctx: &crate::expr::FnCtx<'_>,
    counter_id: u32,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> bool {
    loop_counter_is_nonnegative_at_entry(ctx, counter_id)
        && update_is_absent_or_counter_increment(update, counter_id)
        && !stmts_mutate_local(body, counter_id)
}

pub(in crate::stmt) fn loop_counter_entry_i32_range_is_safe(
    init: Option<&perry_hir::Stmt>,
    counter_id: u32,
) -> bool {
    use perry_hir::{Expr, Stmt};
    let Some(Stmt::Let {
        id,
        init: Some(init),
        ..
    }) = init
    else {
        return false;
    };
    if *id != counter_id {
        return false;
    }
    match init {
        Expr::Integer(n) => (0..=i64::from(i32::MAX)).contains(n),
        Expr::Number(n) => {
            // `-0 >= 0` holds, but a `-0` counter is not an int32.
            n.is_finite()
                && n.fract() == 0.0
                && *n >= 0.0
                && n.is_sign_positive()
                && *n <= f64::from(i32::MAX)
        }
        _ => false,
    }
}

fn loop_counter_is_nonnegative_at_entry(ctx: &crate::expr::FnCtx<'_>, counter_id: u32) -> bool {
    ctx.nonnegative_integer_locals.contains(&counter_id)
        || crate::expr::int_range_expr(ctx, &perry_hir::Expr::LocalGet(counter_id))
            .is_some_and(|range| range.min >= 0)
}

fn update_is_absent_or_counter_increment(
    update: Option<&perry_hir::Expr>,
    counter_id: u32,
) -> bool {
    use perry_hir::{Expr, UpdateOp};
    update.is_none_or(|expr| {
        matches!(
            expr,
            Expr::Update {
                id,
                op: UpdateOp::Increment,
                ..
            } if *id == counter_id
        )
    })
}
