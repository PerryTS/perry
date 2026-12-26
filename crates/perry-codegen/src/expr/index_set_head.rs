//! The array head an element store reports, back in the receiver's variable.
//!
//! `a[i] = v` reads `a` before it evaluates `i` and `v`, and a store past the
//! capacity gives the array a new head. The variable takes that head, unless
//! `i` or `v` assigned it another value: then the store is over and the
//! variable keeps what it was assigned (ECMA-262 13.15.2).
//!
//! [`may_assign`] decides at compile time whether that can happen. Where it
//! cannot, the head is written back without a test. Where it can, the variable
//! must still hold the array the store went to. A growth that leaves the
//! variable alone leaves a forwarding stub behind, as for every other name of
//! the array.

use anyhow::Result;
use perry_hir::Expr;

use super::{emit_root_nanbox_store_on_block, lower_expr, nanbox_pointer_inline, FnCtx};
use crate::types::{DOUBLE, I64};

/// Can evaluating `operands` assign variable `id`? A variable no other function
/// can write (not boxed, not a module variable) is assigned only by an
/// assignment written in them; any other one by whatever code they run.
pub(super) fn may_assign(ctx: &FnCtx<'_>, id: u32, operands: &[&Expr]) -> bool {
    let shared = ctx.boxed_vars.contains(&id) || ctx.module_globals.contains_key(&id);
    operands.iter().any(|operand| {
        assigns(operand, id) || shared && crate::expr::method_site::may_run_user_code(ctx, operand)
    })
}

/// An assignment to `id` in `e` itself. The body of a closure is not part of
/// it: a variable a closure assigns is boxed.
fn assigns(e: &Expr, id: u32) -> bool {
    if perry_hir::walker::expr_writes_local_itself(e, id)
        || crate::collectors::with_set_fallback_local(e) == Some(id)
    {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(e, &mut |child| found = found || assigns(child, id));
    found
}

/// Does variable `id` still hold `receiver`, the value read from it before the
/// operands? Both are read here, with no collection in between.
pub(super) fn still_holds(ctx: &mut FnCtx<'_>, id: u32, receiver: &str) -> Result<String> {
    let current = lower_expr(ctx, &Expr::LocalGet(id))?;
    let blk = ctx.block();
    let current_bits = blk.bitcast_double_to_i64(&current);
    let receiver_bits = blk.bitcast_double_to_i64(receiver);
    Ok(blk.icmp_eq(I64, &current_bits, &receiver_bits))
}

/// Write the live array head `new_handle` back to the binding of local `id`:
/// through its box, else its stack slot, else its module-global root. A
/// binding with none of these (a closure capture) is left alone and keeps
/// reaching the array through the forwarding stub. The exact store below and
/// the guarded tier's append grow (`index_set_guarded::AppendGrow::Local`)
/// share this chain.
///
/// `unchanged` is [`still_holds`] where the operands may have assigned the
/// binding: it then takes the head only if that is true.
pub(super) fn emit_local_head_writeback(
    ctx: &mut FnCtx<'_>,
    id: u32,
    unchanged: Option<&str>,
    new_handle: &str,
) -> Result<()> {
    if !(ctx.boxed_vars.contains(&id)
        || ctx.locals.contains_key(&id)
        || ctx.module_globals.contains_key(&id))
    {
        return Ok(());
    }
    let Some(unchanged) = unchanged else {
        let new_box = nanbox_pointer_inline(ctx.block(), new_handle);
        return emit_local_box_writeback(ctx, id, &new_box);
    };
    let write_idx = ctx.new_block("idxset.head.write");
    let done_idx = ctx.new_block("idxset.head.done");
    let (write_label, done_label) = (ctx.block_label(write_idx), ctx.block_label(done_idx));
    ctx.block().cond_br(unchanged, &write_label, &done_label);
    ctx.current_block = write_idx;
    let new_box = nanbox_pointer_inline(ctx.block(), new_handle);
    emit_local_box_writeback(ctx, id, &new_box)?;
    ctx.block().br(&done_label);
    ctx.current_block = done_idx;
    Ok(())
}

/// [`emit_local_head_writeback`] of a helper's result that is a value already.
pub(super) fn emit_local_box_writeback(ctx: &mut FnCtx<'_>, id: u32, new_box: &str) -> Result<()> {
    if ctx.boxed_vars.contains(&id) {
        // Through the box (or, for a boxed id with no box in this context,
        // the capture / slot / global it falls through to).
        super::array_push::emit_push_writeback(ctx, id, new_box, "IndexSet")?;
    } else if let Some(slot) = ctx.locals.get(&id).cloned() {
        ctx.block().store(DOUBLE, new_box, &slot);
    } else if let Some(global_name) = ctx.module_globals.get(&id).cloned() {
        let g_ref = format!("@{}", global_name);
        emit_root_nanbox_store_on_block(ctx.block(), new_box, &g_ref);
    }
    Ok(())
}

/// The runtime store `call` into `receiver`, which the operands may have
/// assigned to another value since: `call` returns the head and the value of
/// the assignment. The receiver is held in a root across it, and variable `id`
/// takes the head only while it still holds the receiver. Returns both.
pub(super) fn store_into_assignable(
    ctx: &mut FnCtx<'_>,
    id: u32,
    receiver: &str,
    call: impl FnOnce(&mut FnCtx<'_>) -> (String, String),
) -> Result<(String, String)> {
    let mut kept = String::new();
    let head = crate::lower_array_method::emit_mutator_with_writeback(
        ctx,
        &Expr::LocalGet(id),
        receiver,
        |ctx| {
            let (head, value) = call(ctx);
            kept = value;
            head
        },
    )?;
    Ok((head, kept))
}
