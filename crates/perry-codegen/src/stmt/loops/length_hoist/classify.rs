//! Whether a `for` test's `a.length` may be read once before the loop.

use super::*;

#[derive(Clone, Copy)]
pub(in crate::stmt::loops) struct LengthHoist {
    pub(in crate::stmt::loops) arr_id: u32,
    pub(in crate::stmt::loops) counter_id: u32,
    pub(in crate::stmt::loops) op: perry_hir::CompareOp,
    pub(in crate::stmt::loops) lhs_addend: i32,
    pub(in crate::stmt::loops) buffer_bounds_width_units: Option<u32>,
    /// The walker kept the loop only with the facts' word that no store
    /// through another name reaches the receiver (`named_len`).
    pub(in crate::stmt::loops) named: bool,
    /// The walker asked the facts whether the loop's reads, stores and
    /// operators run program code (`crate::quiet`), and kept the loop.
    pub(in crate::stmt::loops) quiet: bool,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::stmt::loops) struct LengthHoistRejection {
    pub(in crate::stmt::loops) arr_id: u32,
    pub(in crate::stmt::loops) effect: LoopArrayLengthEffect,
}

/// Inspect a `for` loop's condition expression and body, and return
/// `Some(...)` if the loop is the well-known shape
/// `for (let i = ...; i < <arr>.length; ...) { body }` (or `<=`) AND the
/// body is provably free of operations that can change `arr.length`.
///
/// Also recognizes fixed-width native-buffer guards such as
/// `i + 4 <= buf.length`. The hoist descriptor keeps the LHS addend so the
/// fast condition remains `i + 4 <= len`, not `i <= len`.
///
/// The walker also accepts `arr[i] = expr` IndexSets where `i` is the
/// loop counter from a strict `<` condition — those are guaranteed
/// inbounds and therefore can't trigger the realloc slow path that would
/// extend `arr.length`. Under `<=`, `i == arr.length` is reachable, so
/// array writes must go through the normal extension-capable path.
///
/// The proof is intentionally disabled when the guarded array has a local alias
/// in scope, or when the loop/update creates one. The existing walker reasons
/// about one local id; accepting `const alias = arr; alias.push(...)` would let
/// a length mutation bypass both the cached-length slot and the derived
/// bounded-index facts.
///
/// `ask_quiet`: the walker asks of every read, store and operator whether
/// it runs program code (`crate::quiet`). Off for a versioned clone, whose
/// emitted blocks are scanned for calls instead.
pub(in crate::stmt::loops) fn classify_for_length_hoist_impl(
    ctx: &crate::expr::FnCtx<'_>,
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
    allow_materialization_hazard: bool,
    ask_quiet: bool,
) -> Option<LengthHoist> {
    use perry_hir::{BinaryOp, CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let arr_id = match right {
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => match object.as_ref() {
            Expr::LocalGet(id) => *id,
            _ => return None,
        },
        _ => return None,
    };
    let receiver_is_eligible = if allow_materialization_hazard {
        // Module globals qualify alongside plain locals: the storage is a
        // registered root cell read with one load (the same addressable set
        // `packed_loop_array_binding_storage_is_addressable` admits), the
        // matched body is call-free so nothing can rebind the global
        // mid-loop, and the entry guard revalidates the live array either
        // way. Excluding them silently kept every module-global receiver's
        // `i < g.length` loop off the versioned clones (probe: 8.1 ns/el
        // for a count loop the local-receiver twin runs at 1.6).
        let plain_local = ctx.locals.contains_key(&arr_id)
            && !ctx.boxed_vars.contains(&arr_id)
            && !ctx.module_globals.contains_key(&arr_id);
        let module_global =
            !ctx.locals.contains_key(&arr_id) && ctx.module_globals.contains_key(&arr_id);
        (plain_local || module_global) && !ctx.scalar_replaced_arrays.contains_key(&arr_id)
    } else {
        array_length_receiver_is_loop_local(ctx, arr_id)
    };
    if !receiver_is_eligible {
        return None;
    }
    let mut names = named_len::Names::new(
        ctx,
        arr_id,
        guarded_array_aliases_for_loop(ctx, arr_id, update, body),
        ask_quiet,
    );
    let (bounded_idx_id, lhs_addend) = match left {
        Expr::LocalGet(id) => (*id, 0),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(addend)) => {
                let addend = if matches!(op, BinaryOp::Sub) {
                    addend.checked_neg()?
                } else {
                    *addend
                };
                if !(0..=i32::MAX as i64).contains(&addend) {
                    return None;
                }
                (*id, addend as i32)
            }
            (Expr::Integer(addend), Expr::LocalGet(id)) if matches!(op, BinaryOp::Add) => {
                if !(0..=i32::MAX as i64).contains(addend) {
                    return None;
                }
                (*id, *addend as i32)
            }
            _ => return None,
        },
        _ => return None,
    };
    let has_strict_bound = matches!(op, CompareOp::Lt) && lhs_addend == 0;
    // The loop's test runs before every step. Its bound's read may run a
    // getter or a trap, and `<` / `<=` converts both operands (ECMA-262
    // 7.2.13 IsLessThan: ToPrimitive, then ToNumeric), as does the `+` / `-`
    // of the left one: a `valueOf` there may change the length as well.
    if names.quiet {
        if !crate::quiet::site(ctx, right) {
            named_len::quiet_diag(ctx, arr_id, "refused:length-read");
            return None;
        }
        // The kept length is compared as an `i32`: a data slot named
        // `length` may hold "3", 2.5, `true` or Infinity.
        if !crate::type_analysis::expression_has_numeric_length(ctx, &Expr::LocalGet(arr_id)) {
            named_len::quiet_diag(ctx, arr_id, "refused:length-value");
            return None;
        }
        if !crate::quiet::site(ctx, left) || !crate::quiet::site(ctx, cond) {
            named_len::quiet_diag(ctx, arr_id, "refused:test-operand");
            return None;
        }
    }
    let preserved = |names: &named_len::Names| {
        body.iter().all(|s| {
            stmt_preserves_array_length(ctx, s, arr_id, bounded_idx_id, has_strict_bound, names)
        }) && update
            .is_none_or(|e| expr_preserves_array_length(ctx, e, arr_id, u32::MAX, false, names))
    };
    // First with every other receiver feared; a loop refused that way is
    // asked again with the facts' word on them (`named_len`).
    let mut named = false;
    if !preserved(&names) {
        let cleared = names.ask(ctx, arr_id);
        if cleared.is_none() || !preserved(&names) {
            // A loop only its implicit-code sites refuse (`crate::quiet`).
            if names.quiet && named_len::diag_on() {
                names.quiet = false;
                if preserved(&names) {
                    named_len::quiet_diag(ctx, arr_id, "refused:site");
                }
            }
            return None;
        }
        let cleared = cleared?;
        if !cleared {
            named_len::diag(ctx, arr_id, "refused:no-fact");
            return None;
        }
        named_len::diag(ctx, arr_id, "named");
        named = true;
    }
    let buffer_bounds_width_units = match op {
        CompareOp::Lt => i64::from(lhs_addend).checked_add(1),
        CompareOp::Le => Some(i64::from(lhs_addend)),
        _ => None,
    }
    .filter(|width| *width >= 1 && *width <= u32::MAX as i64)
    .map(|width| width as u32);
    if names.quiet {
        named_len::quiet_diag(ctx, arr_id, "kept");
    }
    Some(LengthHoist {
        arr_id,
        counter_id: bounded_idx_id,
        op,
        lhs_addend,
        buffer_bounds_width_units,
        named,
        quiet: names.quiet,
    })
}

pub(in crate::stmt::loops) fn classify_for_length_hoist_rejection(
    ctx: &crate::expr::FnCtx<'_>,
    cond: &perry_hir::Expr,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> Option<LengthHoistRejection> {
    use perry_hir::{BinaryOp, CompareOp, Expr};
    let (op, left, right) = match cond {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return None,
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let arr_id = match right {
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => match object.as_ref() {
            Expr::LocalGet(id) => *id,
            _ => return None,
        },
        _ => return None,
    };
    let receiver_has_materialization_hazard = ctx.native_facts.has_materialization_hazard(arr_id);
    if !array_length_receiver_is_loop_local(ctx, arr_id) && !receiver_has_materialization_hazard {
        return None;
    }
    let (bounded_idx_id, lhs_addend) = match left {
        Expr::LocalGet(id) => (*id, 0),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(addend)) => {
                let addend = if matches!(op, BinaryOp::Sub) {
                    addend.checked_neg()?
                } else {
                    *addend
                };
                if !(0..=i32::MAX as i64).contains(&addend) {
                    return None;
                }
                (*id, addend as i32)
            }
            (Expr::Integer(addend), Expr::LocalGet(id)) if matches!(op, BinaryOp::Add) => {
                if !(0..=i32::MAX as i64).contains(addend) {
                    return None;
                }
                (*id, *addend as i32)
            }
            _ => return None,
        },
        _ => return None,
    };
    let has_strict_bound = matches!(op, CompareOp::Lt) && lhs_addend == 0;
    let guarded_aliases = named_len::Names::new(
        ctx,
        arr_id,
        guarded_array_aliases_for_loop(ctx, arr_id, update, body),
        true,
    )
    .asked(ctx, arr_id);
    let body_effect = stmts_array_length_effect(
        ctx,
        body,
        arr_id,
        bounded_idx_id,
        has_strict_bound,
        &guarded_aliases,
    );
    if body_effect != LoopArrayLengthEffect::Preserves {
        return Some(LengthHoistRejection {
            arr_id,
            effect: body_effect,
        });
    }
    if let Some(update) = update {
        let update_effect =
            expr_array_length_effect(ctx, update, arr_id, u32::MAX, false, &guarded_aliases);
        if update_effect != LoopArrayLengthEffect::Preserves {
            return Some(LengthHoistRejection {
                arr_id,
                effect: update_effect,
            });
        }
    }
    if receiver_has_materialization_hazard {
        return Some(LengthHoistRejection {
            arr_id,
            effect: LoopArrayLengthEffect::MaterializationHazard,
        });
    }
    None
}

fn array_length_receiver_is_loop_local(ctx: &crate::expr::FnCtx<'_>, arr_id: u32) -> bool {
    // A typed-array annotation can name a getter-bearing object. Only an
    // owned sealed binding or a proven native view licenses a header length;
    // the generic path must evaluate a possibly observable getter each time.
    let object = perry_hir::Expr::LocalGet(arr_id);
    if crate::type_analysis::is_typed_array_expr(ctx, &object)
        && !ctx.sealed_buffer_locals.contains(&arr_id)
        && crate::expr::proven_view_receiver(ctx, &object).is_none()
    {
        return false;
    }
    ctx.locals.contains_key(&arr_id)
        && !ctx.boxed_vars.contains(&arr_id)
        && !ctx.module_globals.contains_key(&arr_id)
        && !ctx.scalar_replaced_arrays.contains_key(&arr_id)
        && !ctx.native_facts.has_materialization_hazard(arr_id)
}
