//! #11826: the Temporal Dead Zone check (`perry_hir::tdz_check`).
//!
//! A checked binding that a `PreallocateTdzBoxes` seeds lives in a cell, and
//! every read of such a cell tests for the sentinel: its check is that test
//! ([`lower_read_of_known_local`]).
//!
//! Any other checked binding is a module global; `module_globals_emit` seeds the
//! global of every binding a check names with `TAG_TDZ`, and the declarator's
//! store replaces it. The check is a load of the global's bits, one compare
//! and a cold call that raises the ReferenceError: no call, and so no
//! safepoint, on the path where the binding is initialized.
//!
//! The binding operand is never lowered as a read: constant folding would
//! turn it into the value the declarator installs later, which is exactly the
//! dead-zone read the check exists to catch.

use std::collections::{BTreeSet, HashSet};

use anyhow::{Result, anyhow};
use perry_hir::analysis::{collect_local_refs_expr, collect_local_refs_stmt};
use perry_hir::tdz_check::{TDZ_CHECK, TDZ_CHECK_THEN};
use perry_hir::{Expr, Stmt};

use super::FnCtx;
use crate::types::{DOUBLE, I1, I64};

/// A read of local `id` lowered here can throw: its cell is seeded with the
/// sentinel, and no declaration earlier in an enclosing statement list of this
/// function has replaced it. A closure and another `case` of a `switch` are
/// not behind the declaration.
pub(crate) fn read_can_throw(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.strings.tdz_seeded.contains(&id) && !ctx.initialized_lets.ready.is_ready(id)
}

/// Whether [`emit_is_declared`] can answer for `id` here.
pub(crate) fn declared_is_testable(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.strings.tdz_binding_names.contains_key(&id)
        && !ctx.module_globals.contains_key(&id)
        && (ctx.initialized_lets.flags.contains_key(&id)
            || ctx.trusted_box_capture_ptrs.contains_key(&id))
}

/// An `i1`: the declaration of `id` has run. The test never throws, so a loop
/// can make it once in front of its rounds: a declaration that has run stays so.
pub(crate) fn emit_is_declared(ctx: &mut FnCtx<'_>, id: u32) -> String {
    if let Some(flag) = ctx.initialized_lets.flags.get(&id).cloned() {
        return ctx.block().load(I1, &flag);
    }
    let cell = ctx.trusted_box_capture_ptrs[&id].ptr.clone();
    let bits = ctx.block().load(I64, &cell);
    ctx.block().icmp_ne(I64, &bits, crate::nanbox::TAG_TDZ_I64)
}

/// A fast copy of a loop can use the known value of `id` without a read of it:
/// the read cannot throw, or the entry of the copy can test the declaration
/// ([`undeclared_in_loop`]).
pub(crate) fn loop_can_skip_read(ctx: &FnCtx<'_>, id: u32) -> bool {
    !read_can_throw(ctx, id) || declared_is_testable(ctx, id)
}

/// The bindings that `body` and `head` name and whose read can throw. A fast
/// copy runs only where the declaration of each has run; the original loop
/// reads them. `None`: one of them has no test here.
pub(crate) fn undeclared_in_loop(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    head: [&Expr; 2],
) -> Option<BTreeSet<u32>> {
    let (mut refs, mut visited) = (Vec::new(), HashSet::new());
    for stmt in body {
        collect_local_refs_stmt(stmt, &mut refs, &mut visited);
    }
    for e in head {
        collect_local_refs_expr(e, &mut refs, &mut visited);
    }
    refs.retain(|id| read_can_throw(ctx, *id));
    refs.iter()
        .all(|id| declared_is_testable(ctx, *id))
        .then(|| refs.into_iter().collect())
}

/// The read of local `id` where a use takes the value that the declaration
/// gives it: only the throw of the read is left to emit. Nothing comes back
/// from the throw, so LLVM moves the test out of a loop.
pub(crate) fn lower_read_of_known_local(ctx: &mut FnCtx<'_>, id: u32) -> Result<()> {
    if !read_can_throw(ctx, id) {
        return Ok(());
    }
    if !declared_is_testable(ctx, id) {
        super::lower_expr(ctx, &Expr::LocalGet(id))?;
        return Ok(());
    }
    let declared = emit_is_declared(ctx, id);
    let throw_idx = ctx.new_cold_block("known_const.throw");
    let next_idx = ctx.new_block("known_const.declared");
    let (throw_label, next_label) = (ctx.block_label(throw_idx), ctx.block_label(next_idx));
    ctx.block().cond_br(&declared, &next_label, &throw_label);
    ctx.current_block = throw_idx;
    let name = ctx.strings.tdz_binding_names[&id].clone();
    emit_dead_zone_throw(ctx, &name);
    ctx.current_block = next_idx;
    Ok(())
}

/// The ReferenceError of a read of `binding` in its dead zone; ends the block.
fn emit_dead_zone_throw(ctx: &mut FnCtx<'_>, binding: &str) {
    // The throw allocates its error: a versioned-loop clone must poison its
    // caller first, as on any other cold call.
    crate::expr::emit_versioned_loop_callback_deopt(ctx);
    let interned = ctx.strings.intern(binding);
    let handle = format!("@{}", ctx.strings.entry(interned).handle_global);
    let name_value = ctx.block().load(DOUBLE, &handle);
    ctx.block().call(
        DOUBLE,
        perry_hir::tdz_check::TDZ_THROW,
        &[(DOUBLE, &name_value)],
    );
    // The throw does not return: nothing of the body is live after it, so
    // its statepoint carries no roots and no value crosses it.
    ctx.block().unreachable();
}

/// Lower `callee(args)` when it is a TDZ check; `None` for any other call.
pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Expr::ExternFuncRef { name, .. } = callee else {
        return Ok(None);
    };
    let then = match name.as_str() {
        TDZ_CHECK => false,
        TDZ_CHECK_THEN => true,
        _ => return Ok(None),
    };
    let (Some(Expr::LocalGet(id)), Some(Expr::String(binding))) = (args.first(), args.get(1))
    else {
        return Err(anyhow!("malformed module TDZ check: {args:?}"));
    };
    let id = *id;
    // `check_then` evaluates its value before the check, as PutValue orders
    // a write after its right-hand side.
    let value = if then {
        let value = args
            .get(2)
            .ok_or_else(|| anyhow!("module TDZ check_then without a value"))?;
        Some(super::lower_expr(ctx, value)?)
    } else {
        None
    };
    let result = value.unwrap_or_else(|| {
        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    });

    if ctx.strings.tdz_seeded.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && (ctx.closure_captures.contains_key(&id) || ctx.boxed_vars.contains(&id))
    {
        return crate::rooting::with_rooted_group(ctx, 1, |ctx, group| {
            // The read can collect, on its throwing path.
            let value = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &result, then);
            lower_read_of_known_local(ctx, id)?;
            Ok(Some(group.reread_emitted(ctx, value)))
        });
    }

    // Only a module global is seeded with the sentinel. A binding this
    // function holds in a frame slot was never in a dead zone it can observe.
    if ctx.locals.contains_key(&id) {
        return Ok(Some(result));
    }
    let Some(global_name) = ctx.module_globals.get(&id).cloned() else {
        return Ok(Some(result));
    };
    let current = crate::codegen::global_transfer::load_module_global(ctx, id, &global_name);
    let bits = ctx.block().bitcast_double_to_i64(&current);
    let is_tdz = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TDZ_I64);
    let throw_idx = ctx.new_block("module_tdz.throw");
    let merge_idx = ctx.new_block("module_tdz.ok");
    let throw_label = ctx.block_label(throw_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_tdz, &throw_label, &merge_label);

    ctx.current_block = throw_idx;
    emit_dead_zone_throw(ctx, binding);

    ctx.current_block = merge_idx;
    Ok(Some(result))
}
