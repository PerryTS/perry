//! The source of a for-of loop over `x.entries()`, `x.keys()` or `x.values()`.
//!
//! The iterator that such a call returns belongs to the loop alone. When `x` is
//! a `Map`, a `Set` or an Array that has no member and no prototype of its own,
//! the method and every member that the loop reads from the iterator are the
//! built-in ones, which a program cannot replace (DEC 250). No iterator is made
//! then: the record holds `x`, and [`crate::collection_record`] steps it. For
//! every other `x` the call runs, and the record holds what it returned.

use anyhow::Result;
use perry_hir::Expr;

use crate::array_record_stack::Record;
use crate::collection_record::{KIND_ITERATOR, KIND_MAP, KIND_VIEWED_ARRAY, Slots, test_plain};
use crate::expr::array_proto_guard::emit_plain_array_method_branch;
use crate::expr::{FnCtx, lower_expr};
use crate::types::{DOUBLE, I16, I32, I64};

/// What the called method iterates, by its name.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum View {
    Entries,
    Keys,
    Values,
}

impl View {
    /// The view that `source` calls for, and the receiver of the call. Only a
    /// hint: the receiver's value decides.
    pub(crate) fn called_by(source: &Expr) -> Option<(Self, &Expr)> {
        let (view, receiver) = match source {
            Expr::ArrayEntries(array) => (Self::Entries, array.as_ref()),
            Expr::ArrayKeys(array) => (Self::Keys, array.as_ref()),
            Expr::ArrayValues(array) => (Self::Values, array.as_ref()),
            Expr::Call { callee, args, .. } if args.is_empty() => {
                let Expr::PropertyGet {
                    object, property, ..
                } = callee.as_ref()
                else {
                    return None;
                };
                let view = match property.as_str() {
                    "entries" => Self::Entries,
                    "keys" => Self::Keys,
                    "values" => Self::Values,
                    _ => return None,
                };
                (view, object.as_ref())
            }
            _ => return None,
        };
        // The lowering of a call takes any other receiver (a class, a
        // namespace, a native module's object) apart by its form.
        let is_value = matches!(
            receiver,
            Expr::LocalGet(_)
                | Expr::This
                | Expr::PropertyGet { .. }
                | Expr::IndexGet { .. }
                | Expr::Call { .. }
                | Expr::MapGet { .. }
        );
        is_value.then_some((view, receiver))
    }
}

/// Lower `call`, a call of `view` on `receiver`, into the record.
pub(crate) fn lower_source(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    slots: &Slots,
    (view, receiver): (View, &Expr),
    call: &Expr,
) -> Result<()> {
    let needs_pairs = view == View::Entries && slots.head.is_none();
    // A loop that holds an Array closes no iterator, so the program may write
    // none of the members that closing or stepping one reads.
    let takes_arrays = !needs_pairs
        && crate::expr::array_iteration_facts(&ctx.wpfacts) == 0
        && ctx.wpfacts.array_iterator_close_unwritten.get();
    let value = lower_expr(ctx, receiver)?;
    let array_idx = takes_arrays.then(|| ctx.new_block("view.source.array"));
    let call_idx = ctx.new_block("view.source.call");
    let done_idx = ctx.new_block("view.source.done");
    let call_label = ctx.block_label(call_idx);
    let done_label = ctx.block_label(done_idx);
    let other_label = array_idx.map_or_else(|| call_label.clone(), |idx| ctx.block_label(idx));

    let hold = |ctx: &mut FnCtx<'_>, kind: &str, value: &str| {
        let blk = ctx.block();
        blk.store(I32, kind, &slots.kind);
        blk.store_volatile(DOUBLE, value, &r.fields[0]);
        blk.br(&done_label);
    };

    let plain = test_plain(ctx, &value, &other_label, &call_label);
    if needs_pairs {
        // The dispatcher makes the pairs of a Map only.
        let map_idx = ctx.new_block("view.source.map");
        let map_label = ctx.block_label(map_idx);
        let is_map = ctx.block().icmp_eq(I32, &plain.kind, KIND_MAP);
        ctx.block().cond_br(&is_map, &map_label, &call_label);
        ctx.current_block = map_idx;
    }
    hold(ctx, &plain.kind, &value);

    if let Some(array_idx) = array_idx {
        ctx.current_block = array_idx;
        let plain_idx = ctx.new_block("view.source.plain_array");
        let held_idx = ctx.new_block("view.source.held_array");
        let plain_label = ctx.block_label(plain_idx);
        let held_label = ctx.block_label(held_idx);
        emit_plain_array_method_branch(ctx, &value, &plain_label, &call_label);
        ctx.current_block = plain_idx;
        // An arguments object is an array that has none of the three methods.
        let blk = ctx.block();
        let reserved_addr = blk.sub(I64, &plain.handle, "6");
        let reserved_ptr = blk.inttoptr(I64, &reserved_addr);
        let reserved = blk.load(I16, &reserved_ptr);
        let bit = perry_abi::GC_ARRAY_ARGUMENTS_OBJECT.to_string();
        let bit = blk.and(I16, &reserved, &bit);
        let has_methods = blk.icmp_eq(I16, &bit, "0");
        blk.cond_br(&has_methods, &held_label, &call_label);
        ctx.current_block = held_idx;
        hold(ctx, KIND_VIEWED_ARRAY, &value);
    }

    ctx.current_block = call_idx;
    let called = if matches!(receiver, Expr::LocalGet(_) | Expr::This) {
        lower_expr(ctx, call)?
    } else {
        let key = receiver as *const Expr as usize;
        crate::rooting::with_materialized_receiver(ctx, key, &value, |ctx| lower_expr(ctx, call))?
    };
    hold(ctx, KIND_ITERATOR, &called);
    ctx.current_block = done_idx;
    Ok(())
}
